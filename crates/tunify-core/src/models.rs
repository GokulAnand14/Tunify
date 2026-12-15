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
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaylistDetail {
    pub playlist: Playlist,
    pub tracks: Vec<Track>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpotifyImportResult {
    pub detail: PlaylistDetail,
    pub source_total: usize,
    pub matched_count: usize,
    pub skipped_tracks: Vec<String>,
    pub truncated_at_limit: bool,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppSettings {
    pub ai_enabled: bool,
    pub nvidia_api_key_set: bool,
    pub ai_model: String,
    pub ai_endpoint: String,
    pub sponsorblock_enabled: bool,
    pub preferred_audio_quality: AudioQuality,
    pub cache_max_mb: u64,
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
