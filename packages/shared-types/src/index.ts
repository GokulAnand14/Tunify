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
export type UpdateChannel = "stable" | "beta";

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
  source_kind?: string;
  source_id?: string;
  last_synced_at?: number;
}

export interface PlaylistDetail {
  playlist: Playlist;
  tracks: Track[];
}

export type SpotifyEntityKind = "playlist" | "album" | "track" | "artist" | "csv";
export type MatchConfidence = "high" | "medium" | "low";

export interface SpotifyMatchEntry {
  position: number;
  source_title: string;
  source_artists: string[];
  source_duration_secs: number;
  matched_track: Track;
  score: number;
  confidence: MatchConfidence;
  alternatives?: Track[];
}

export interface SpotifySkippedItem {
  title: string;
  artists?: string[];
  duration_secs?: number;
  reason: string;
}

export interface SpotifyImportProgress {
  phase: string;
  completed: number;
  total: number;
  label?: string;
  playlist_name?: string;
}

export interface SpotifyImportResult {
  detail: PlaylistDetail;
  source_total: number;
  matched_count: number;
  skipped_tracks: string[];
  truncated_at_limit: boolean;
  entity_kind?: SpotifyEntityKind;
  matches?: SpotifyMatchEntry[];
  low_confidence_count?: number;
  skipped_items?: SpotifySkippedItem[];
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

export interface EqSettings {
  enabled: boolean;
  preamp_db: number;
  bands_db: number[];
  balance: number;
  mono: boolean;
  preset?: string;
}

export interface AppSettings {
  ai_enabled: boolean;
  nvidia_api_key_set: boolean;
  ai_model: string;
  ai_endpoint: string;
  sponsorblock_enabled: boolean;
  preferred_audio_quality: AudioQuality;
  cache_max_mb: number;
  update_channel: UpdateChannel;
  eq?: EqSettings;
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
  bands?: number[];
}

export interface UpdateInfo {
  current_version: string;
  latest_version: string;
  update_available: boolean;
  release_name: string;
  release_notes: string;
  release_url: string;
  download_url: string;
  asset_name?: string | null;
  manifest_url?: string | null;
  published_at?: string | null;
  sha256?: string | null;
  platform: string;
  is_prerelease: boolean;
  channel: UpdateChannel;
  can_auto_install?: boolean;
}

export interface WebUpdateHook {
  newVersion: string | null;
  apply: () => Promise<void>;
}

export interface UpdateDownloadProgress {
  phase: "downloading" | "installing" | "restarting" | "prompted" | "permission_required";
  downloadedBytes: number;
  totalBytes?: number;
  message?: string;
}
