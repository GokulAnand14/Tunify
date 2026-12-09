import { base64ToU8, USER_AGENT } from "bgutils-js/utils";
import { SabrStream } from "googlevideo/sabr-stream";
import type { SabrFormat } from "googlevideo/shared-types";
import { buildSabrFormat, EnabledTrackTypes } from "googlevideo/utils";
import type { AudioQuality } from "@tunify/shared-types";
import { Constants, Innertube, Platform, YTNodes } from "youtubei.js/web";
import { tunifyApi } from "./api";
import { mintMobilePoToken } from "./mobilePoToken";

Platform.shim.eval = async (data) => {
  const fn = new Function(`"use strict"; ${data.output}`);
  return fn();
};

export interface SabrIngestMetadata {
  codec: string;
  bitrate_kbps: number;
  source_host: string;
  format: string;
}

interface WarmedContext {
  innertube: Innertube;
  proxyFetch: typeof fetch;
  proxyBaseUrl: string;
  createdAt: number;
}

let warmPromise: Promise<WarmedContext> | null = null;
let activeAbort: AbortController | null = null;
let prefetchAbort: AbortController | null = null;
let prefetchingVideoId: string | null = null;

function withTimeout<T>(promise: Promise<T>, ms: number, label: string): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`${label} timed out`)), ms);
    promise.then(
      (val) => {
        clearTimeout(timer);
        resolve(val);
      },
      (err) => {
        clearTimeout(timer);
        reject(err);
      },
    );
  });
}

function createProxyFetch(proxyBaseUrl: string): typeof fetch {
  return async (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
    const rawUrl =
      typeof input === "string"
        ? input
        : input instanceof URL
          ? input.toString()
          : input.url;

    const method = (init?.method ?? (input instanceof Request ? input.method : "GET")).toUpperCase();
    const hdrObj: Record<string, string> = {};

    const srcHeaders = new Headers(
      init?.headers ?? (input instanceof Request ? input.headers : undefined),
    );
    srcHeaders.forEach((value, key) => {
      hdrObj[key] = value;
    });
    if (!hdrObj["user-agent"] && !hdrObj["User-Agent"]) {
      hdrObj["user-agent"] = USER_AGENT;
    }

    let body: BodyInit | undefined = init?.body ?? undefined;
    if (body === undefined && input instanceof Request && method !== "GET" && method !== "HEAD") {
      body = await input.clone().arrayBuffer();
    }

    return fetch(`${proxyBaseUrl}/yt-proxy`, {
      method: "POST",
      headers: {
        "x-target-url": rawUrl,
        "x-target-method": method,
        "x-target-headers": JSON.stringify(hdrObj),
      },
      body,
      signal: init?.signal,
    });
  };
}

async function initWarmedContext(proxyBaseUrl: string): Promise<WarmedContext> {
  const proxyFetch = createProxyFetch(proxyBaseUrl);
  const innertube = await Innertube.create({
    fetch: proxyFetch,
    generate_session_locally: false,
  });

  return {
    innertube,
    proxyFetch,
    proxyBaseUrl,
    createdAt: Date.now(),
  };
}

export function warmSabrSession(proxyBaseUrl: string): Promise<WarmedContext> {
  if (!warmPromise) {
    warmPromise = initWarmedContext(proxyBaseUrl).catch((err) => {
      warmPromise = null;
      throw err;
    });
  }
  return warmPromise;
}

function pickFormatForQuality(formats: SabrFormat[], quality: AudioQuality): SabrFormat | undefined {
  const audioOnly = formats.filter((f) => f.hasAudio && !f.hasVideo);
  if (audioOnly.length === 0) return undefined;

  const mp4 = audioOnly.filter((f) => f.mimeType?.includes("audio/mp4"));
  const pool = mp4.length > 0 ? mp4 : audioOnly;
  const sorted = [...pool].sort((a, b) => a.bitrate - b.bitrate);

  if (quality === "low") return sorted[0];
  if (quality === "medium") {
    return sorted.reduce((best, cur) =>
      Math.abs(cur.bitrate - 128_000) < Math.abs(best.bitrate - 128_000) ? cur : best,
    );
  }
  return sorted[sorted.length - 1];
}

const PLAYER_CACHE_TTL_MS = 10 * 60 * 1000;
const playerResponseCache = new Map<string, { at: number; response: unknown }>();

export async function downloadAndIngestSabrTrack(
  proxyBaseUrl: string,
  videoId: string,
  quality: AudioQuality,
): Promise<SabrIngestMetadata> {
  // Yield bandwidth immediately to the actively selected track.
  prefetchAbort?.abort();
  prefetchAbort = null;
  prefetchingVideoId = null;

  activeAbort?.abort();
  const controller = new AbortController();
  activeAbort = controller;

  return runSabrIngest(proxyBaseUrl, videoId, quality, controller);
}

export function cancelSabrPrefetch(): void {
  prefetchAbort?.abort();
  prefetchAbort = null;
  prefetchingVideoId = null;
}

export async function prefetchSabrTrack(
  proxyBaseUrl: string,
  videoId: string,
  quality: AudioQuality,
): Promise<void> {
  if (!videoId || prefetchingVideoId === videoId) return;
  try {
    const check = await fetch(`${proxyBaseUrl}/cached/${videoId}`);
    if (check.status === 204) return;
  } catch {
    return;
  }

  prefetchAbort?.abort();
  const controller = new AbortController();
  prefetchAbort = controller;
  prefetchingVideoId = videoId;

  try {
    await runSabrIngest(proxyBaseUrl, videoId, quality, controller);
  } catch {
    // Best-effort background cache warmup
  } finally {
    if (prefetchAbort === controller) {
      prefetchAbort = null;
      prefetchingVideoId = null;
    }
  }
}

async function runSabrIngest(
  proxyBaseUrl: string,
  videoId: string,
  quality: AudioQuality,
  controller: AbortController,
): Promise<SabrIngestMetadata> {

  let ctx = await withTimeout(warmSabrSession(proxyBaseUrl), 15_000, "YouTube session init");
  // Refresh Innertube player session if older than 45 minutes.
  if (Date.now() - ctx.createdAt > 45 * 60 * 1000) {
    warmPromise = null;
    playerResponseCache.clear();
    ctx = await withTimeout(warmSabrSession(proxyBaseUrl), 15_000, "YouTube session refresh");
  }

  const { innertube, proxyFetch } = ctx;

  const callPlayer = async (reloadPlaybackContext?: unknown) => {
    if (!reloadPlaybackContext) {
      const cached = playerResponseCache.get(videoId);
      if (cached && Date.now() - cached.at < PLAYER_CACHE_TTL_MS) {
        return cached.response;
      }
    }
    const watchEndpoint = new YTNodes.NavigationEndpoint({ watchEndpoint: { videoId } });
    const args: Record<string, unknown> = {
      playbackContext: {
        contentPlaybackContext: {
          vis: 0,
          splay: false,
          signatureTimestamp: innertube.session.player?.signature_timestamp,
        },
        ...(reloadPlaybackContext ? { reloadPlaybackContext } : {}),
      },
      contentCheckOk: true,
      racyCheckOk: true,
      client: "WEB",
      parse: true,
    };
    const response = await watchEndpoint.call(innertube.actions, args as never);
    if (!reloadPlaybackContext) {
      playerResponseCache.set(videoId, { at: Date.now(), response });
      if (playerResponseCache.size > 60) {
        const oldestKey = playerResponseCache.keys().next().value;
        if (oldestKey) playerResponseCache.delete(oldestKey);
      }
    }
    return response;
  };

  const playerResponse = (await withTimeout(callPlayer(), 12_000, "Player info request")) as {
    playability_status?: { status?: string; reason?: string };
    streaming_data?: {
      server_abr_streaming_url?: string;
      adaptive_formats?: unknown[];
    };
    player_config?: {
      media_common_config?: {
        media_ustreamer_request_config?: {
          video_playback_ustreamer_config?: string;
        };
      };
    };
    heartbeat_params?: {
      heartbeat_token?: string;
      heartbeat_server_data?: string;
      interval_milliseconds?: string;
    };
  };

  if (playerResponse.playability_status?.status !== "OK") {
    throw new Error(
      playerResponse.playability_status?.reason ??
        `Track not playable (${playerResponse.playability_status?.status ?? "unknown"})`,
    );
  }

  const rawAbrUrl = playerResponse.streaming_data?.server_abr_streaming_url;
  const ustreamerConfig =
    playerResponse.player_config?.media_common_config?.media_ustreamer_request_config
      ?.video_playback_ustreamer_config;

  if (!rawAbrUrl || !ustreamerConfig || !innertube.session.player) {
    throw new Error("Missing SABR streaming configuration from YouTube");
  }

  const serverAbrStreamingUrl = await innertube.session.player.decipher(rawAbrUrl);
  const formats = (playerResponse.streaming_data?.adaptive_formats ?? []).map((f) =>
    buildSabrFormat(f as never),
  );

  const clientNameId = parseInt(
    Constants.CLIENT_NAME_IDS[
      innertube.session.context.client.clientName as keyof typeof Constants.CLIENT_NAME_IDS
    ],
    10,
  );

  const sabr = new SabrStream({
    videoId,
    formats,
    serverAbrStreamingUrl,
    videoPlaybackUstreamerConfig: ustreamerConfig,
    fetchFunction: proxyFetch,
    heartbeatParams: {
      heartbeatToken: playerResponse.heartbeat_params?.heartbeat_token,
      heartbeatServerData: playerResponse.heartbeat_params?.heartbeat_server_data,
      intervalMilliseconds: playerResponse.heartbeat_params?.interval_milliseconds,
    },
    clientInfo: {
      clientName: clientNameId,
      clientVersion: innertube.session.context.client.clientVersion,
    },
    callbacks: {
      onMintPoToken: async () => {
        try {
          return base64ToU8(await tunifyApi.mintPoToken(videoId));
        } catch (err) {
          const msg = err instanceof Error ? err.message : String(err);
          if (msg.includes("not yet implemented on mobile")) {
            return mintMobilePoToken(proxyBaseUrl, videoId);
          }
          throw err;
        }
      },
      onReloadPlayerResponse: async (reloadCtx) => {
        const refreshed = (await callPlayer(reloadCtx)) as typeof playerResponse;
        const nextUrl = refreshed.streaming_data?.server_abr_streaming_url;
        const nextCfg =
          refreshed.player_config?.media_common_config?.media_ustreamer_request_config
            ?.video_playback_ustreamer_config;
        if (!nextUrl || !nextCfg || !innertube.session.player) {
          throw new Error("Failed to refresh SABR streaming URL");
        }
        return {
          serverAbrStreamingUrl: await innertube.session.player.decipher(nextUrl),
          videoPlaybackUstreamerConfig: nextCfg,
        };
      },
    },
  });

  const sabrState: { lastError: Error | null } = { lastError: null };
  sabr.on("error", (err) => {
    sabrState.lastError = err instanceof Error ? err : new Error(String(err));
  });

  if (controller.signal.aborted) {
    throw new DOMException("Superseded by newer track", "AbortError");
  }

  const { audioStream, selectedFormats } = sabr.start({
    enabledTrackTypes: EnabledTrackTypes.AUDIO_ONLY,
    audioPreferences: { container: "mp4", preferredAudioCodec: "aac" },
    audioFormat: (available) => pickFormatForQuality(available, quality),
    isPostLiveDvr: false,
  });

  const abortHandler = () => {
    void sabr.abort();
  };
  controller.signal.addEventListener("abort", abortHandler, { once: true });

  const chunks: Uint8Array[] = [];
  let totalBytes = 0;
  const reader = audioStream.getReader();
  try {
    while (true) {
      if (controller.signal.aborted) {
        throw new DOMException("Superseded by newer track", "AbortError");
      }
      const { done, value } = await withTimeout(
        reader.read(),
        15_000,
        sabrState.lastError ? `Audio stream error (${sabrState.lastError.message})` : "Audio stream download",
      );
      if (done) break;
      const copy = new Uint8Array(value.buffer, value.byteOffset, value.byteLength).slice();
      chunks.push(copy);
      totalBytes += copy.byteLength;
    }
  } catch (err) {
    void sabr.abort();
    if (
      sabrState.lastError &&
      totalBytes === 0 &&
      !(err instanceof DOMException && err.name === "AbortError")
    ) {
      throw sabrState.lastError;
    }
    throw err;
  } finally {
    controller.signal.removeEventListener("abort", abortHandler);
    reader.releaseLock();
  }

  if (totalBytes === 0) {
    throw sabrState.lastError ?? new Error("SABR download produced 0 audio bytes");
  }

  const merged = new Uint8Array(totalBytes);
  let offset = 0;
  for (const chunk of chunks) {
    merged.set(chunk, offset);
    offset += chunk.byteLength;
  }

  const mime = selectedFormats.audioFormat.mimeType ?? "audio/mp4";
  const isWebm = mime.includes("webm");
  const ext = isWebm ? "webm" : "m4a";
  const codec = isWebm ? "opus" : "aac";

  const ingestResp = await fetch(`${proxyBaseUrl}/ingest/${videoId}?ext=${ext}`, {
    method: "POST",
    body: merged,
    signal: controller.signal,
  });
  if (!ingestResp.ok) {
    throw new Error(`Cache ingest failed: ${ingestResp.status}`);
  }

  let sourceHost = "googlevideo.com";
  try {
    sourceHost = new URL(serverAbrStreamingUrl).hostname;
  } catch {
    // keep default
  }

  return {
    codec,
    bitrate_kbps: Math.round((selectedFormats.audioFormat.averageBitrate ?? selectedFormats.audioFormat.bitrate) / 1000),
    source_host: sourceHost,
    format: ext,
  };
}
