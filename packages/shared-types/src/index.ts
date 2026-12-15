export interface ArtistRef {
  id?: string;
  name: string;
}

export interface AlbumRef {
  id?: string;
  title: string;
}

export type TrackSource = "yt_music" | "youtube" | "local";

export interface Track {
  id: string;
  title: string;
  artists: ArtistRef[];
  album?: AlbumRef;
  duration_secs: number;
  thumbnail_url?: string;
  source: TrackSource;
}

export interface SponsorSegment {
  start_secs: number;
  end_secs: number;
  category: string;
}

export interface StreamInfo {
  video_id: string;
  codec: string;
  bitrate_kbps: number;
  sample_rate_hz?: number;
  source_host: string;
  proxy_url: string;
  cached: boolean;
  cache_path?: string;
  sponsorblock_segments: SponsorSegment[];
}

export type PlaybackStatus = "stopped" | "loading" | "playing" | "paused" | "error";
export type RepeatMode = "off" | "all" | "one";
export type AudioQuality = "high" | "medium" | "low";

export interface PlaybackState {
  status: PlaybackStatus;
  current_track?: Track;
  stream_info?: StreamInfo;
  position_secs: number;
  duration_secs: number;
  volume: number;
  repeat: RepeatMode;
  shuffle: boolean;
  incognito: boolean;
  queue: Track[];
  queue_index?: number;
  error?: string;
}

export interface Playlist {
  id: string;
  name: string;
  description?: string;
  track_count: number;
  created_at: number;
  updated_at: number;
}

export interface PlaylistDetail {
  playlist: Playlist;
  tracks: Track[];
}

export interface SpotifyImportResult {
  detail: PlaylistDetail;
  source_total: number;
  matched_count: number;
  skipped_tracks: string[];
  truncated_at_limit: boolean;
}

export interface LyricLine {
  time_secs: number;
  text: string;
}

export interface LyricsResult {
  track_id: string;
  synced_lines: LyricLine[];
  plain_lyrics?: string;
  source: "lrclib" | "yt_captions" | "none";
}

export interface AppSettings {
  ai_enabled: boolean;
  nvidia_api_key_set: boolean;
  ai_model: string;
  ai_endpoint: string;
  sponsorblock_enabled: boolean;
  preferred_audio_quality: AudioQuality;
  cache_max_mb: number;
}

export interface AiLogEntry {
  id: string;
  timestamp: number;
  model: string;
  feature: string;
  prompt_preview: string;
  status: string;
  latency_ms: number;
  tokens_used?: number;
}

export interface TransparencySnapshot {
  active_stream?: StreamInfo;
  cache_bytes: number;
  cached_tracks: number;
  sponsor_segments_skipped: number;
  ai_enabled: boolean;
  ai_logs: AiLogEntry[];
  network_policy: string;
}

export interface AiPlaylistSuggestion {
  playlist_name: string;
  description: string;
  search_queries: string[];
}

export interface SearchSuggestions {
  terms: string[];
  tracks: Track[];
}

export interface PlaybackDispatch {
  state: PlaybackState;
  needs_sabr: boolean;
  proxy_base_url: string;
  quality: AudioQuality;
}

export interface AudioLevel {
  level: number;
  bass: number;
  peak: number;
}

export interface UpdateInfo {
  current_version: string;
  latest_version: string;
  update_available: boolean;
  release_name: string;
  release_notes: string;
  release_url: string;
  download_url: string;
  asset_name?: string;
  published_at?: string;
  platform: string;
  can_auto_install?: boolean;
}

export interface UpdateDownloadProgress {
  phase: "downloading" | "installing" | "restarting" | "prompted" | "permission_required";
  downloadedBytes: number;
  totalBytes?: number;
  message?: string;
}
