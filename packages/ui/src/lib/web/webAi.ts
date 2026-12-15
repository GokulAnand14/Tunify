import type {
  AiLogEntry,
  AiPlaylistSuggestion,
  AppSettings,
  Track,
} from "@tunify/shared-types";

const MAX_LOGS = 100;

export class WebAiClient {
  private logs: AiLogEntry[] = [];

  getLogs(): AiLogEntry[] {
    return [...this.logs];
  }

  clearLogs(): void {
    this.logs = [];
  }

  async testConnection(settings: AppSettings, apiKey?: string): Promise<string> {
    const raw = await this.complete(
      settings,
      apiKey,
      "connection_test",
      "Reply with exactly: OK",
      "Ping",
      0.0,
      32,
    );
    return stripReasoning(raw);
  }

  async generatePlaylistIdeas(
    settings: AppSettings,
    apiKey: string | undefined,
    userPrompt: string,
  ): Promise<AiPlaylistSuggestion> {
    const system =
      'You are a music curator for Tunify. Return valid JSON only with keys "playlist_name" (string), "description" (short string), and "search_queries" (array of 8 strings in "Artist - Track Title" format). Do not include markdown or commentary outside JSON.';
    const raw = await this.complete(
      settings,
      apiKey,
      "playlist_generator",
      system,
      userPrompt,
      0.5,
      900,
    );
    const jsonStr = extractJsonObject(raw);
    const parsed = JSON.parse(jsonStr) as Partial<AiPlaylistSuggestion>;
    if (!parsed.playlist_name || !Array.isArray(parsed.search_queries)) {
      throw new Error("Unexpected AI playlist JSON format");
    }
    return {
      playlist_name: parsed.playlist_name,
      description: parsed.description ?? "",
      search_queries: parsed.search_queries.filter((q): q is string => typeof q === "string"),
    };
  }

  async suggestNextQueries(
    settings: AppSettings,
    apiKey: string | undefined,
    currentTrack: Track | undefined,
    recentTracks: Track[],
    count: number,
  ): Promise<string[]> {
    const system = `You are a DJ assistant for Tunify. Return valid JSON only with key "search_queries" containing ${count} strings in "Artist - Track Title" format that flow naturally from the listener's recent tracks. Avoid repeating exact tracks already listed.`;
    const curDesc = currentTrack
      ? `${currentTrack.artists.map((a) => a.name).join(", ")} - ${currentTrack.title}`
      : "None";
    const recentDesc = recentTracks
      .slice(0, 12)
      .map((t) => `${t.artists.map((a) => a.name).join(", ")} - ${t.title}`)
      .join("\n");
    const prompt = `Current track: ${curDesc}\nRecent history:\n${recentDesc}`;
    const raw = await this.complete(settings, apiKey, "smart_queue", system, prompt, 0.7, 500);
    const jsonStr = extractJsonObject(raw);
    const parsed = JSON.parse(jsonStr) as { search_queries?: unknown };
    if (!Array.isArray(parsed.search_queries)) {
      throw new Error("Unexpected AI smart queue JSON format");
    }
    return parsed.search_queries.filter((q): q is string => typeof q === "string");
  }

  async analyzeLyrics(
    settings: AppSettings,
    apiKey: string | undefined,
    track: Track,
    lyrics: string,
    targetLanguage?: string,
  ): Promise<string> {
    const artist = track.artists.map((a) => a.name).join(", ");
    const system = targetLanguage?.trim()
      ? `Translate and briefly explain these song lyrics into ${targetLanguage.trim()}. Keep formatting crisp and readable.`
      : "Provide a concise thematic breakdown and key motifs for these song lyrics.";
    const prompt = `Track: ${artist} - ${track.title}\n\nLyrics:\n${lyrics.slice(0, 6000)}`;
    const raw = await this.complete(settings, apiKey, "lyrics_insights", system, prompt, 0.4, 900);
    return stripReasoning(raw);
  }

  private async complete(
    settings: AppSettings,
    apiKey: string | undefined,
    feature: string,
    system: string,
    userPrompt: string,
    temperature: number,
    maxTokens: number,
  ): Promise<string> {
    if (!settings.ai_enabled) {
      throw new Error("AI features are turned off in Settings");
    }
    const key = apiKey?.trim();
    if (!key) {
      throw new Error("NVIDIA NIM API key is not configured");
    }

    const endpoint = settings.ai_endpoint.trim();
    const model = settings.ai_model.trim();
    const started = performance.now();
    const headers: Record<string, string> = {
      "content-type": "application/json",
      authorization: `Bearer ${key}`,
    };
    const body = JSON.stringify({
      model,
      messages: [
        { role: "system", content: system },
        { role: "user", content: userPrompt },
      ],
      temperature,
      max_tokens: maxTokens,
      stream: false,
    });

    let resp: Response;
    try {
      resp = await fetch("/api/yt-proxy", {
        method: "POST",
        headers: {
          "x-target-url": endpoint,
          "x-target-method": "POST",
          "x-target-headers": JSON.stringify(headers),
        },
        body,
      });
    } catch (err) {
      this.pushLog(model, feature, userPrompt, `network_error: ${String(err)}`, started);
      throw err;
    }

    const text = await resp.text();
    if (!resp.ok) {
      this.pushLog(model, feature, userPrompt, `http_${resp.status}`, started);
      throw new Error(`NVIDIA NIM returned status ${resp.status}: ${text.slice(0, 240)}`);
    }

    const parsed = JSON.parse(text) as {
      choices?: Array<{ message?: { content?: string } }>;
      usage?: { total_tokens?: number };
    };
    const content = parsed.choices?.[0]?.message?.content;
    if (!content) {
      this.pushLog(model, feature, userPrompt, "empty_response", started);
      throw new Error("Unexpected model response format");
    }
    this.pushLog(model, feature, userPrompt, "ok", started, parsed.usage?.total_tokens);
    return content;
  }

  private pushLog(
    model: string,
    feature: string,
    prompt: string,
    status: string,
    startedMs: number,
    tokensUsed?: number,
  ): void {
    const entry: AiLogEntry = {
      id: `${Date.now()}-${Math.random().toString(36).slice(2, 7)}`,
      timestamp: Math.floor(Date.now() / 1000),
      model,
      feature,
      prompt_preview: prompt.slice(0, 96),
      status,
      latency_ms: Math.max(1, Math.round(performance.now() - startedMs)),
      tokens_used: tokensUsed,
    };
    this.logs.unshift(entry);
    if (this.logs.length > MAX_LOGS) {
      this.logs.length = MAX_LOGS;
    }
  }
}

function stripReasoning(raw: string): string {
  return raw.replace(/<think>[\s\S]*?<\/think>/gi, "").trim();
}

function extractJsonObject(raw: string): string {
  const cleaned = stripReasoning(raw);
  const start = cleaned.indexOf("{");
  const end = cleaned.lastIndexOf("}");
  if (start < 0 || end <= start) {
    throw new Error("Model did not return a JSON object");
  }
  return cleaned.slice(start, end + 1);
}
