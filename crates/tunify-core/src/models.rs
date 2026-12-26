use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtistRef {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlbumRef {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub title: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackSource {
    YtMusic,
    Youtube,
    Local,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: String,
    pub title: String,
    pub artists: Vec<ArtistRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub album: Option<AlbumRef>,
    pub duration_secs: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thumbnail_url: Option<String>,
    pub source: TrackSource,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SponsorSegment {
    pub start_secs: f64,
    pub end_secs: f64,
    pub category: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StreamInfo {
    pub video_id: String,
    pub codec: String,
    pub bitrate_kbps: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sample_rate_hz: Option<u32>,
    pub source_host: String,
    pub proxy_url: String,
    pub cached: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_path: Option<String>,
    pub sponsorblock_segments: Vec<SponsorSegment>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackStatus {
    Stopped,
    Loading,
    Playing,
    Paused,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RepeatMode {
    #[default]
    Off,
    All,
    One,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AudioQuality {
    #[default]
    High,
    Medium,
    Low,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaybackState {
    pub status: PlaybackStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_track: Option<Track>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stream_info: Option<StreamInfo>,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub volume: f32,
    pub repeat: RepeatMode,
    pub shuffle: bool,
    #[serde(default)]
    pub incognito: bool,
    pub queue: Vec<Track>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub queue_index: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl Default for PlaybackState {
    fn default() -> Self {
        Self {
            status: PlaybackStatus::Stopped,
            current_track: None,
            stream_info: None,
            position_secs: 0.0,
            duration_secs: 0.0,
            volume: 0.85,
            repeat: RepeatMode::Off,
            shuffle: false,
            incognito: false,
            queue: Vec::new(),
            queue_index: None,
            error: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Playlist {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub track_count: usize,
    pub created_at: i64,
    pub updated_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_synced_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaylistDetail {
    pub playlist: Playlist,
    pub tracks: Vec<Track>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SpotifyEntityKind {
    #[default]
    Playlist,
    Album,
    Track,
    Artist,
    Csv,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchConfidence {
    High,
    Medium,
    Low,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpotifyMatchEntry {
    pub position: usize,
    pub source_title: String,
    pub source_artists: Vec<String>,
    pub source_duration_secs: u64,
    pub matched_track: Track,
    pub score: i32,
    pub confidence: MatchConfidence,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alternatives: Vec<Track>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpotifySkippedItem {
    pub title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artists: Vec<String>,
    #[serde(default)]
    pub duration_secs: u64,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpotifyImportProgress {
    pub phase: String,
    pub completed: usize,
    pub total: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playlist_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpotifyImportResult {
    pub detail: PlaylistDetail,
    pub source_total: usize,
    pub matched_count: usize,
    pub skipped_tracks: Vec<String>,
    pub truncated_at_limit: bool,
    #[serde(default)]
    pub entity_kind: SpotifyEntityKind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub matches: Vec<SpotifyMatchEntry>,
    #[serde(default)]
    pub low_confidence_count: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped_items: Vec<SpotifySkippedItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LyricLine {
    pub time_secs: f64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LyricsSource {
    Lrclib,
    YtCaptions,
    None,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LyricsResult {
    pub track_id: String,
    pub synced_lines: Vec<LyricLine>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plain_lyrics: Option<String>,
    pub source: LyricsSource,
}

pub const DEFAULT_AI_MODEL: &str = "minimaxai/minimax-m3.1-flash";
pub const DEFAULT_AI_ENDPOINT: &str = "https://integrate.api.nvidia.com/v1/chat/completions";
pub const MIN_CACHE_MAX_MB: u64 = 64;
pub const MAX_CACHE_MAX_MB: u64 = 16_384;

pub fn clamp_cache_max_mb(mb: u64) -> u64 {
    mb.clamp(MIN_CACHE_MAX_MB, MAX_CACHE_MAX_MB)
}

/// Validates an AI endpoint URL: must be `https://` or loopback `http://`
/// (`localhost`, `127.0.0.1`, `[::1]`) with no userinfo or control chars.
pub fn validate_ai_endpoint(raw: &str) -> crate::Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(crate::CoreError::InvalidInput(
            "AI endpoint cannot be empty".to_string(),
        ));
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(crate::CoreError::InvalidInput(
            "AI endpoint contains invalid whitespace or control characters".to_string(),
        ));
    }

    let (is_https, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(crate::CoreError::InvalidInput(
            "AI endpoint must use https:// (or http://localhost / http://127.0.0.1)".to_string(),
        ));
    };

    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() {
        return Err(crate::CoreError::InvalidInput(
            "AI endpoint is missing a host".to_string(),
        ));
    }
    if authority.contains('@') {
        return Err(crate::CoreError::InvalidInput(
            "AI endpoint must not contain credentials/userinfo".to_string(),
        ));
    }

    let (host, port_part) = if let Some(bracket_rest) = authority.strip_prefix('[') {
        let Some(close) = bracket_rest.find(']') else {
            return Err(crate::CoreError::InvalidInput(
                "AI endpoint has malformed IPv6 host".to_string(),
            ));
        };
        let host = &authority[..=close + 1];
        let after = &bracket_rest[close + 1..];
        let port = if after.is_empty() {
            None
        } else if let Some(p) = after.strip_prefix(':') {
            Some(p)
        } else {
            return Err(crate::CoreError::InvalidInput(
                "AI endpoint has malformed port".to_string(),
            ));
        };
        (host, port)
    } else if let Some((h, p)) = authority.split_once(':') {
        if p.contains(':') {
            return Err(crate::CoreError::InvalidInput(
                "AI endpoint has malformed IPv6 host (wrap in brackets)".to_string(),
            ));
        }
        (h, Some(p))
    } else {
        (authority, None)
    };

    if host.is_empty() {
        return Err(crate::CoreError::InvalidInput(
            "AI endpoint host cannot be empty".to_string(),
        ));
    }
    if let Some(p) = port_part {
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) || p.parse::<u16>().is_err() {
            return Err(crate::CoreError::InvalidInput(
                "AI endpoint port is invalid".to_string(),
            ));
        }
    }

    if !is_https {
        let lower_host = host.to_ascii_lowercase();
        let is_loopback =
            lower_host == "localhost" || lower_host == "127.0.0.1" || lower_host == "[::1]";
        if !is_loopback {
            return Err(crate::CoreError::InvalidInput(
                "AI endpoint must use https:// (http:// is only allowed for localhost/127.0.0.1/[::1])"
                    .to_string(),
            ));
        }
    }

    Ok(trimmed.to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateChannel {
    Stable,
    Beta,
}

impl Default for UpdateChannel {
    fn default() -> Self {
        if env!("CARGO_PKG_VERSION").contains('-') {
            Self::Beta
        } else {
            Self::Stable
        }
    }
}

pub const EQ_BANDS_HZ: [f32; 10] = [
    60.0, 170.0, 310.0, 600.0, 1000.0, 3000.0, 6000.0, 12000.0, 14000.0, 16000.0,
];
pub const EQ_RANGE_DB: f32 = 12.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EqSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub preamp_db: f32,
    #[serde(default)]
    pub bands_db: [f32; 10],
    #[serde(default)]
    pub balance: f32,
    #[serde(default)]
    pub mono: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
}

impl Default for EqSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            preamp_db: 0.0,
            bands_db: [0.0; 10],
            balance: 0.0,
            mono: false,
            preset: None,
        }
    }
}

impl EqSettings {
    pub fn clamped(mut self) -> Self {
        self.preamp_db = if self.preamp_db.is_finite() {
            self.preamp_db.clamp(-EQ_RANGE_DB, EQ_RANGE_DB)
        } else {
            0.0
        };
        for band in &mut self.bands_db {
            *band = if band.is_finite() {
                band.clamp(-EQ_RANGE_DB, EQ_RANGE_DB)
            } else {
                0.0
            };
        }
        self.balance = if self.balance.is_finite() {
            self.balance.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        self
    }

    pub fn channel_gains(&self) -> [f64; 2] {
        let b = f64::from(self.balance.clamp(-1.0, 1.0));
        [(1.0 - b).min(1.0), (1.0 + b).min(1.0)]
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppSettings {
    pub ai_enabled: bool,
    pub nvidia_api_key_set: bool,
    pub ai_model: String,
    pub ai_endpoint: String,
    pub sponsorblock_enabled: bool,
    pub preferred_audio_quality: AudioQuality,
    pub cache_max_mb: u64,
    #[serde(default)]
    pub update_channel: UpdateChannel,
    #[serde(default)]
    pub eq: EqSettings,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            ai_enabled: false,
            nvidia_api_key_set: false,
            ai_model: DEFAULT_AI_MODEL.to_string(),
            ai_endpoint: DEFAULT_AI_ENDPOINT.to_string(),
            sponsorblock_enabled: true,
            preferred_audio_quality: AudioQuality::High,
            cache_max_mb: 1024,
            update_channel: UpdateChannel::default(),
            eq: EqSettings::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiLogEntry {
    pub id: String,
    pub timestamp: i64,
    pub model: String,
    pub feature: String,
    pub prompt_preview: String,
    pub status: String,
    pub latency_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tokens_used: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TransparencySnapshot {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_stream: Option<StreamInfo>,
    pub cache_bytes: u64,
    pub cached_tracks: usize,
    pub sponsor_segments_skipped: u64,
    pub ai_enabled: bool,
    pub ai_logs: Vec<AiLogEntry>,
    pub network_policy: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiPlaylistSuggestion {
    pub playlist_name: String,
    pub description: String,
    pub search_queries: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchSuggestions {
    pub terms: Vec<String>,
    pub tracks: Vec<Track>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaybackDispatch {
    pub state: PlaybackState,
    pub needs_sabr: bool,
    pub proxy_base_url: String,
    pub quality: AudioQuality,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryExport {
    pub version: u32,
    pub exported_at: i64,
    pub liked_tracks: Vec<Track>,
    pub playlists: Vec<PlaylistDetail>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PersistedPlaybackSession {
    pub queue: Vec<Track>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub queue_index: Option<usize>,
    pub position_secs: f64,
    pub repeat: RepeatMode,
    pub shuffle: bool,
    pub volume: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_ai_endpoint_scheme_loopback_and_userinfo() {
        assert!(validate_ai_endpoint(DEFAULT_AI_ENDPOINT).is_ok());
        assert!(validate_ai_endpoint("http://localhost:11434/v1/chat/completions").is_ok());
        assert!(validate_ai_endpoint("http://127.0.0.1:8000/v1/chat/completions").is_ok());
        assert!(validate_ai_endpoint("http://[::1]:11434/v1/chat").is_ok());
        assert!(validate_ai_endpoint("http://example.com/v1/chat").is_err());
        assert!(validate_ai_endpoint("https://user:pass@example.com/v1/chat").is_err());
        assert!(validate_ai_endpoint("ftp://example.com/v1/chat").is_err());
        assert!(validate_ai_endpoint("http://localhost.evil.com/v1/chat").is_err());
        assert!(validate_ai_endpoint("https://example.com:99999/v1/chat").is_err());
    }

    #[test]
    fn clamps_cache_max_mb() {
        assert_eq!(clamp_cache_max_mb(0), MIN_CACHE_MAX_MB);
        assert_eq!(clamp_cache_max_mb(512), 512);
        assert_eq!(clamp_cache_max_mb(u64::MAX), MAX_CACHE_MAX_MB);
    }
}
