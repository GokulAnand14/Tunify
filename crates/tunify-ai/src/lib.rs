use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use reqwest::Client;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tunify_core::{
    AiLogEntry, AiPlaylistSuggestion, AppSettings, Track, validate_ai_endpoint,
};
use uuid::Uuid;

const MAX_LOG_ENTRIES: usize = 100;
const MAX_ERROR_BODY_BYTES: usize = 2048;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(45);

#[derive(Debug, Error)]
pub enum AiError {
    #[error("AI features are turned off in Settings")]
    Disabled,

    #[error("NVIDIA NIM API key is not configured")]
    MissingApiKey,

    #[error("HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),

    #[error("NVIDIA NIM returned status {status}: {body}")]
    ApiStatus { status: u16, body: String },

    #[error("unexpected model response format: {0}")]
    InvalidResponse(String),
}

pub type Result<T> = std::result::Result<T, AiError>;

#[derive(Debug, Serialize)]
struct ChatRequest<'a> {
    model: &'a str,
    messages: Vec<ChatMessage<'a>>,
    temperature: f32,
    max_tokens: u32,
    stream: bool,
}

#[derive(Debug, Serialize)]
struct ChatMessage<'a> {
    role: &'a str,
    content: &'a str,
}

#[derive(Debug, Deserialize)]
struct ChatResponse {
    choices: Vec<ChatChoice>,
    usage: Option<ChatUsage>,
}

#[derive(Debug, Deserialize)]
struct ChatChoice {
    message: ChatChoiceMessage,
}

#[derive(Debug, Deserialize)]
struct ChatChoiceMessage {
    content: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ChatUsage {
    total_tokens: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct NextQueriesPayload {
    search_queries: Vec<String>,
}

pub struct NvidiaNimClient {
    http: Client,
    logs: Mutex<VecDeque<AiLogEntry>>,
}

impl Default for NvidiaNimClient {
    fn default() -> Self {
        Self::new()
    }
}

impl NvidiaNimClient {
    pub fn new() -> Self {
        let http = Client::builder()
            .user_agent("Tunify/1.5")
            .timeout(REQUEST_TIMEOUT)
            .build()
            .expect("reqwest client build failed");
        Self {
            http,
            logs: Mutex::new(VecDeque::with_capacity(MAX_LOG_ENTRIES)),
        }
    }

    pub fn logs(&self) -> Vec<AiLogEntry> {
        self.logs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .cloned()
            .collect()
    }

    pub fn clear_logs(&self) {
        self.logs.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    pub async fn test_connection(
        &self,
        settings: &AppSettings,
        api_key: Option<&str>,
    ) -> Result<String> {
        let raw = self
            .complete(
                settings,
                api_key,
                "connection_test",
                "Reply with exactly: OK",
                "Ping",
                0.0,
                32,
            )
            .await?;
        Ok(strip_reasoning(&raw))
    }

    pub async fn generate_playlist_ideas(
        &self,
        settings: &AppSettings,
        api_key: Option<&str>,
        user_prompt: &str,
    ) -> Result<AiPlaylistSuggestion> {
        let system = "You are a music curator for Tunify. Return valid JSON only with keys \
            \"playlist_name\" (string), \"description\" (short string), and \
            \"search_queries\" (array of 8 strings in \"Artist - Track Title\" format). \
            Do not include markdown or commentary outside JSON.";
        let raw = self
            .complete(
                settings,
                api_key,
                "playlist_generator",
                system,
                user_prompt,
                0.5,
                900,
            )
            .await?;
        let json_str = extract_json_object(&raw)?;
        serde_json::from_str::<AiPlaylistSuggestion>(json_str)
            .map_err(|e| AiError::InvalidResponse(format!("JSON parse failed: {e}")))
    }

    pub async fn suggest_next_queries(
        &self,
        settings: &AppSettings,
        api_key: Option<&str>,
        recent_tracks: &[Track],
        count: usize,
    ) -> Result<Vec<String>> {
        let track_list = recent_tracks
            .iter()
            .take(8)
            .map(|t| {
                let artists = t
                    .artists
                    .iter()
                    .map(|a| a.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("{artists} - {}", t.title)
            })
            .collect::<Vec<_>>()
            .join("\n");

        let system = "You are a music recommendation engine. Return valid JSON only with key \
            \"search_queries\" containing an array of \"Artist - Track Title\" strings that match \
            the sonic vibe without repeating the input tracks.";
        let user_msg = format!(
            "Recent tracks:\n{track_list}\n\nSuggest {} complementary tracks.",
            count.clamp(1, 10)
        );
        let raw = self
            .complete(
                settings,
                api_key,
                "smart_queue",
                system,
                &user_msg,
                0.6,
                600,
            )
            .await?;
        let json_str = extract_json_object(&raw)?;
        let parsed: NextQueriesPayload = serde_json::from_str(json_str)
            .map_err(|e| AiError::InvalidResponse(format!("JSON parse failed: {e}")))?;
        Ok(parsed.search_queries)
    }

    pub async fn analyze_or_translate_lyrics(
        &self,
        settings: &AppSettings,
        api_key: Option<&str>,
        track: &Track,
        lyrics: &str,
        target_language: Option<&str>,
    ) -> Result<String> {
        let system = match target_language.map(str::trim).filter(|s| !s.is_empty()) {
            Some(lang) => format!(
                "Translate the following song lyrics into {lang} naturally, preserving line breaks, \
                 then add a 2-sentence summary of the mood and theme."
            ),
            None => "Summarize the mood, musical vibe, and lyrical themes of this track in 3 concise sentences.".to_string(),
        };
        let excerpt: String = lyrics.chars().take(3500).collect();
        let user_msg = format!("Track: {}\n\nLyrics:\n{excerpt}", track.title);
        let raw = self
            .complete(
                settings,
                api_key,
                "lyrics_assistant",
                &system,
                &user_msg,
                0.4,
                900,
            )
            .await?;
        Ok(strip_reasoning(&raw))
    }

    #[allow(clippy::too_many_arguments)]
    async fn complete(
        &self,
        settings: &AppSettings,
        api_key: Option<&str>,
        feature: &str,
        system: &str,
        user_prompt: &str,
        temperature: f32,
        max_tokens: u32,
    ) -> Result<String> {
        if !settings.ai_enabled {
            return Err(AiError::Disabled);
        }
        let key = api_key
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or(AiError::MissingApiKey)?;
        let endpoint = validate_ai_endpoint(&settings.ai_endpoint)
            .map_err(|e| AiError::InvalidResponse(format!("invalid AI endpoint: {e}")))?;

        let started = Instant::now();
        let preview = truncate_preview(user_prompt, 120);
        let payload = ChatRequest {
            model: &settings.ai_model,
            messages: vec![
                ChatMessage {
                    role: "system",
                    content: system,
                },
                ChatMessage {
                    role: "user",
                    content: user_prompt,
                },
            ],
            temperature,
            max_tokens,
            stream: false,
        };

        let response = self
            .http
            .post(&endpoint)
            .bearer_auth(key)
            .json(&payload)
            .send()
            .await;

        let latency_ms = started.elapsed().as_millis() as u64;

        match response {
            Ok(resp) => {
                let status = resp.status();
                if !status.is_success() {
                    let body = read_capped_error_body(resp, MAX_ERROR_BODY_BYTES).await;
                    self.push_log(
                        &settings.ai_model,
                        feature,
                        &preview,
                        format!("http_{}", status.as_u16()),
                        latency_ms,
                        None,
                    );
                    return Err(AiError::ApiStatus {
                        status: status.as_u16(),
                        body,
                    });
                }

                let parsed: ChatResponse = resp.json().await?;
                let tokens = parsed.usage.and_then(|u| u.total_tokens);
                let content = parsed
                    .choices
                    .into_iter()
                    .next()
                    .and_then(|c| c.message.content)
                    .ok_or_else(|| AiError::InvalidResponse("empty choices".to_string()))?;

                self.push_log(
                    &settings.ai_model,
                    feature,
                    &preview,
                    "ok".to_string(),
                    latency_ms,
                    tokens,
                );
                Ok(content)
            }
            Err(err) => {
                self.push_log(
                    &settings.ai_model,
                    feature,
                    &preview,
                    "network_error".to_string(),
                    latency_ms,
                    None,
                );
                Err(AiError::Http(err))
            }
        }
    }

    fn push_log(
        &self,
        model: &str,
        feature: &str,
        prompt_preview: &str,
        status: String,
        latency_ms: u64,
        tokens_used: Option<u64>,
    ) {
        let mut logs = self.logs.lock().unwrap_or_else(|e| e.into_inner());
        if logs.len() >= MAX_LOG_ENTRIES {
            logs.pop_front();
        }
        logs.push_back(AiLogEntry {
            id: Uuid::new_v4().to_string(),
            timestamp: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0),
            model: model.to_string(),
            feature: feature.to_string(),
            prompt_preview: prompt_preview.to_string(),
            status,
            latency_ms,
            tokens_used,
        });
    }
}

async fn read_capped_error_body(mut resp: reqwest::Response, max_bytes: usize) -> String {
    let mut buf = Vec::new();
    while let Ok(Some(chunk)) = resp.chunk().await {
        let remaining = max_bytes.saturating_sub(buf.len());
        if remaining == 0 {
            break;
        }
        let take = chunk.len().min(remaining);
        buf.extend_from_slice(&chunk[..take]);
        if buf.len() >= max_bytes {
            break;
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

fn truncate_preview(input: &str, max_chars: usize) -> String {
    let clean = input.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: String = clean.chars().take(max_chars).collect();
    if clean.chars().count() > max_chars {
        out.push_str("...");
    }
    out
}

pub fn strip_reasoning(raw: &str) -> String {
    let mut text = raw.trim().to_string();
    while let Some(start) = text.find("<think>") {
        if let Some(end) = text[start..].find("</think>") {
            text.replace_range(start..start + end + "</think>".len(), "");
        } else {
            text.truncate(start);
            break;
        }
    }
    text.trim().to_string()
}

pub fn extract_json_object(raw: &str) -> Result<&str> {
    let cleaned = raw.trim();
    let search_slice = if let Some(end_think) = cleaned.rfind("</think>") {
        cleaned[end_think + "</think>".len()..].trim()
    } else if let Some(open_think) = cleaned.find("<think>") {
        cleaned[..open_think].trim()
    } else {
        cleaned
    };

    let start = search_slice
        .find('{')
        .ok_or_else(|| AiError::InvalidResponse("no JSON object found".to_string()))?;

    let mut depth = 0usize;
    let mut in_string = false;
    let mut escape = false;
    for (rel_idx, ch) in search_slice[start..].char_indices() {
        if in_string {
            if escape {
                escape = false;
            } else if ch == '\\' {
                escape = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' => depth += 1,
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    let end = start + rel_idx + ch.len_utf8();
                    return Ok(&search_slice[start..end]);
                }
            }
            _ => {}
        }
    }

    Err(AiError::InvalidResponse(
        "unterminated JSON object".to_string(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn disabled_settings_block_all_ai_calls() {
        let client = NvidiaNimClient::new();
        let settings = AppSettings::default();
        assert!(!settings.ai_enabled);
        let err = client
            .generate_playlist_ideas(&settings, Some("nvapi-fake"), "chill lo-fi")
            .await
            .unwrap_err();
        assert!(matches!(err, AiError::Disabled));
        assert!(client.logs().is_empty());
    }

    #[test]
    fn extracts_json_after_reasoning_and_fences() {
        let sample = "<think>planning</think>\n```json\n{\"playlist_name\":\"Late Rain\",\"description\":\"Ambient\",\"search_queries\":[\"Nils Frahm - Says\"]}\n```";
        let slice = extract_json_object(sample).unwrap();
        let parsed: AiPlaylistSuggestion = serde_json::from_str(slice).unwrap();
        assert_eq!(parsed.playlist_name, "Late Rain");
        assert_eq!(parsed.search_queries.len(), 1);
    }

    #[test]
    fn strip_reasoning_handles_unclosed_think_tag() {
        assert_eq!(
            strip_reasoning("Answer: OK <think>internal chain of thought"),
            "Answer: OK"
        );
        assert_eq!(strip_reasoning("<think>unterminated"), "");
        assert_eq!(strip_reasoning("<think>a</think> hi <think>b"), "hi");
    }

    #[test]
    fn extract_json_handles_trailing_braces_and_string_braces() {
        let sample = "Here is the JSON: {\"playlist_name\":\"Late } Rain \\\"Mix\\\"\",\"description\":\"Calm {vibes}\",\"search_queries\":[\"Artist - Song\"]} Hope this helps }";
        let slice = extract_json_object(sample).unwrap();
        let parsed: AiPlaylistSuggestion = serde_json::from_str(slice).unwrap();
        assert_eq!(parsed.playlist_name, "Late } Rain \"Mix\"");
        assert_eq!(parsed.description, "Calm {vibes}");
    }

    #[tokio::test]
    async fn rejects_insecure_ai_endpoint_before_sending_key() {
        let client = NvidiaNimClient::new();
        let mut settings = AppSettings::default();
        settings.ai_enabled = true;
        settings.ai_endpoint = "http://attacker.example.com/v1/chat".to_string();
        let err = client
            .test_connection(&settings, Some("nvapi-secret"))
            .await
            .unwrap_err();
        assert!(matches!(err, AiError::InvalidResponse(_)));
        assert!(client.logs().is_empty());
    }
}
