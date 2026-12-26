import type {
  AiPlaylistSuggestion,
  AppSettings,
  AudioLevel,
  AudioQuality,
  LyricsResult,
  PlaybackDispatch,
  PlaybackState,
  Playlist,
  PlaylistDetail,
  SearchSuggestions,
  SpotifyImportProgress,
  SpotifyImportResult,
  Track,
  TransparencySnapshot,
  UpdateDownloadProgress,
  UpdateInfo,
} from "@tunify/shared-types";
import { getTunifyTransport, isSafeExternalUrl } from "./bridge";

function normalizeVersionStr(raw: string): string {
  return raw.trim().replace(/^[vV]/, "").split("+")[0] ?? "";
}

export async function openExternalUrl(url: string): Promise<void> {
  if (!isSafeExternalUrl(url)) {
    throw new Error("Blocked unsafe external URL");
  }
  return getTunifyTransport().openExternalUrl(url);
}

function invoke<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  return getTunifyTransport().invoke<T>(command, args);
}

function listen<T>(event: string, cb: (payload: T) => void): Promise<() => void> {
  return getTunifyTransport().listen<T>(event, cb);
}

export interface AiPlaylistResult {
  suggestion: AiPlaylistSuggestion;
  tracks: Track[];
}

export interface SabrRequiredPayload {
  track: Track;
  proxy_base_url: string;
  quality: AudioQuality;
}

export const tunifyApi = {
  searchMusic: (query: string) => invoke<Track[]>("search_music", { query }),
  getSearchSuggestions: (query: string) =>
    invoke<SearchSuggestions>("get_search_suggestions", { query }),
  getProxyBaseUrl: () => invoke<string>("get_proxy_base_url"),
  mintPoToken: (videoId: string) => invoke<string>("mint_po_token", { videoId }),
  extractWatchSabr: (videoId: string) => invoke<string>("extract_watch_sabr", { videoId }),
  sabrFetch: (payloadJson: string) => invoke<string>("sabr_fetch", { payloadJson }),
  getHomeRecommendations: () => invoke<Track[]>("get_home_recommendations"),
  getTrackRadio: (videoId: string) => invoke<Track[]>("get_track_radio", { videoId }),
  importYoutubePlaylist: (urlOrId: string, playlistName?: string) =>
    invoke<PlaylistDetail>("import_youtube_playlist", { urlOrId, playlistName }),
  importSpotifyPlaylist: (urlOrId: string, playlistName?: string) =>
    invoke<SpotifyImportResult>("import_spotify_playlist", { urlOrId, playlistName }),
  importSpotifyCsv: (csvContent: string, playlistName?: string) =>
    invoke<SpotifyImportResult>("import_spotify_csv", { csvContent, playlistName }),
  syncSpotifyPlaylist: (playlistId: string) =>
    invoke<SpotifyImportResult>("sync_spotify_playlist", { playlistId }),

  playTrack: (track: Track, queue?: Track[], startIndex?: number) =>
    invoke<PlaybackDispatch>("play_track", { track, queue, startIndex }),
  replaceQueuePreservingCurrent: (track: Track, upcoming: Track[]) =>
    invoke<PlaybackState>("replace_queue_preserving_current", { track, upcoming }),
  commitIngestedTrack: (
    track: Track,
    codec: string,
    bitrateKbps: number,
    sourceHost: string,
    loudnessDb?: number,
  ) =>
    invoke<PlaybackState>("commit_ingested_track", {
      track,
      codec,
      bitrateKbps,
      sourceHost,
      loudnessDb,
    }),
  reportPlaybackError: (trackId: string, message: string) =>
    invoke<PlaybackState>("report_playback_error", { trackId, message }),
  togglePlayPause: () => invoke<PlaybackState>("toggle_play_pause"),
  nextTrack: () => invoke<PlaybackDispatch>("next_track"),
  previousTrack: () => invoke<PlaybackDispatch>("previous_track"),
  seekTo: (positionSecs: number) => invoke<PlaybackState>("seek_to", { positionSecs }),
  setVolume: (volume: number) => invoke<PlaybackState>("set_volume", { volume }),
  toggleShuffle: () => invoke<PlaybackState>("toggle_shuffle"),
  cycleRepeat: () => invoke<PlaybackState>("cycle_repeat"),
  enqueueTrack: (track: Track, playNext = false) =>
    invoke<PlaybackState>("enqueue_track", { track, playNext }),
  removeFromQueue: (index: number) => invoke<PlaybackState>("remove_from_queue", { index }),
  moveQueueItem: (fromIndex: number, toIndex: number) =>
    invoke<PlaybackState>("move_queue_item", { fromIndex, toIndex }),
  clearQueue: () => invoke<PlaybackState>("clear_queue"),
  getPlaybackState: () => invoke<PlaybackState>("get_playback_state"),
  setIncognitoMode: (enabled: boolean) =>
    invoke<PlaybackState>("set_incognito_mode", { enabled }),
  mobileSyncAudio: (positionSecs?: number, durationSecs?: number, ended?: boolean) =>
    invoke<PlaybackState>("mobile_sync_audio", { positionSecs, durationSecs, ended }),

  toggleLike: (track: Track) => invoke<boolean>("toggle_like", { track }),
  listLikedTracks: () => invoke<Track[]>("list_liked_tracks"),
  listHistory: (limit = 40) => invoke<Track[]>("list_history", { limit }),

  listPlaylists: () => invoke<Playlist[]>("list_playlists"),
  createPlaylist: (name: string, description?: string) =>
    invoke<Playlist>("create_playlist", { name, description }),
  deletePlaylist: (playlistId: string) => invoke<void>("delete_playlist", { playlistId }),
  getPlaylistDetail: (playlistId: string) =>
    invoke<PlaylistDetail>("get_playlist_detail", { playlistId }),
  addTrackToPlaylist: (playlistId: string, track: Track) =>
    invoke<void>("add_track_to_playlist", { playlistId, track }),
  removeTrackFromPlaylist: (playlistId: string, position: number) =>
    invoke<void>("remove_track_from_playlist", { playlistId, position }),
  replacePlaylistTrack: (playlistId: string, position: number, track: Track) =>
    invoke<PlaylistDetail>("replace_playlist_track", { playlistId, position, track }),

  exportLibraryJson: () => invoke<string>("export_library_json"),
  importLibraryJson: (json: string) => invoke<number>("import_library_json", { json }),

  fetchLyrics: (track: Track) => invoke<LyricsResult>("fetch_lyrics", { track }),

  getSettings: () => invoke<AppSettings>("get_settings"),
  updateSettings: (settings: AppSettings, nvidiaApiKey?: string) =>
    invoke<AppSettings>("update_settings", { settings, nvidiaApiKey }),
  clearNvidiaApiKey: () => invoke<AppSettings>("clear_nvidia_api_key"),

  getTransparencySnapshot: () => invoke<TransparencySnapshot>("get_transparency_snapshot"),
  clearAudioCache: () => invoke<void>("clear_audio_cache"),
  clearListeningHistory: () => invoke<void>("clear_listening_history"),
  clearLibraryData: () => invoke<void>("clear_library_data"),
  factoryResetApp: () => invoke<[AppSettings, PlaybackState]>("factory_reset_app"),

  aiTestConnection: () => invoke<string>("ai_test_connection"),
  aiGeneratePlaylist: (prompt: string) =>
    invoke<AiPlaylistResult>("ai_generate_playlist", { prompt }),
  aiSuggestNext: (count = 5) => invoke<Track[]>("ai_suggest_next", { count }),
  aiAnalyzeLyrics: (track: Track, lyrics: string, targetLanguage?: string) =>
    invoke<string>("ai_analyze_lyrics", { track, lyrics, targetLanguage }),

  getAppVersion: () => invoke<string>("get_app_version"),
  checkForUpdate: async (): Promise<UpdateInfo> => {
    const transport = getTunifyTransport();
    let info: UpdateInfo | null = null;
    let apiErr: unknown = null;
    try {
      info = await invoke<UpdateInfo>("check_for_update");
    } catch (err) {
      apiErr = err;
    }

    if (transport.checkForDesktopUpdate) {
      if (!info) {
        // Fallback when GitHub API is rate-limited or unreachable: hit CDN latest.json directly.
        const desktopUpdate = await transport.checkForDesktopUpdate();
        if (desktopUpdate) {
          let preferredChannel = desktopUpdate.channel;
          try {
            const cfg = await invoke<AppSettings>("get_settings");
            preferredChannel = cfg.update_channel;
          } catch {
            preferredChannel = desktopUpdate.current_version.includes("-") ? "beta" : "stable";
          }
          // Do not surface a beta prerelease to users on the stable channel during CDN fallback.
          if (preferredChannel === "stable" && desktopUpdate.is_prerelease) {
            return {
              ...desktopUpdate,
              update_available: false,
              can_auto_install: false,
              channel: "stable",
            };
          }
          // Do not surface a stable downgrade/older mismatch if channel is beta without checking prerelease semantics.
          return {
            ...desktopUpdate,
            channel: preferredChannel,
          };
        }
        if (apiErr) throw apiErr;
      } else if (info.update_available && info.manifest_url) {
        try {
          const desktopUpdate = await transport.checkForDesktopUpdate(info.manifest_url);
          if (
            desktopUpdate &&
            normalizeVersionStr(desktopUpdate.latest_version) ===
              normalizeVersionStr(info.latest_version)
          ) {
            return {
              ...info,
              release_notes: info.release_notes || desktopUpdate.release_notes,
              manifest_url: info.manifest_url,
              sha256: info.sha256 ?? desktopUpdate.sha256,
              can_auto_install: true,
            };
          }
        } catch {
          // Keep info with can_auto_install false so manual download remains available.
        }
      }
    }

    if (!info) {
      throw apiErr instanceof Error ? apiErr : new Error("Failed to check for updates");
    }

    if (
      transport.kind === "web" &&
      info.platform === "web" &&
      info.update_available &&
      (transport.applyWebUpdate || transport.installAppUpdate)
    ) {
      return { ...info, can_auto_install: true };
    }

    if (
      transport.kind === "capacitor" &&
      transport.installAppUpdate &&
      info.platform === "android" &&
      Boolean(info.asset_name?.toLowerCase().endsWith(".apk")) &&
      isSafeExternalUrl(info.download_url) &&
      info.download_url.startsWith("https://")
    ) {
      return { ...info, sha256: info.sha256 ?? null, can_auto_install: true };
    }
    return info;
  },
  installUpdate: async (
    onProgress?: (progress: UpdateDownloadProgress) => void,
    info?: UpdateInfo | null,
  ): Promise<void> => {
    const transport = getTunifyTransport();
    if (info && transport.kind === "web" && info.platform === "web" && transport.applyWebUpdate) {
      onProgress?.({ phase: "installing", downloadedBytes: 0, message: "Applying web update..." });
      await transport.applyWebUpdate();
      onProgress?.({ phase: "restarting", downloadedBytes: 0, message: "Reloading Tunify Web..." });
      return;
    }
    if (info && transport.installAppUpdate) {
      await transport.installAppUpdate(info, onProgress);
      return;
    }
    if (!transport.installDesktopUpdate) {
      throw new Error("In-app auto-update is not supported on this platform.");
    }
    await transport.installDesktopUpdate(onProgress, info);
  },

  onPlaybackState: (cb: (state: PlaybackState) => void): Promise<() => void> =>
    listen<PlaybackState>("tunify://playback-state", cb),
  onSabrRequired: (cb: (payload: SabrRequiredPayload) => void): Promise<() => void> =>
    listen<SabrRequiredPayload>("tunify://sabr-required", cb),
  onAudioLevel: (cb: (level: AudioLevel) => void): Promise<() => void> =>
    listen<AudioLevel>("tunify://audio-level", cb),
  onSpotifyImportProgress: (
    cb: (progress: SpotifyImportProgress) => void,
  ): Promise<() => void> => listen<SpotifyImportProgress>("tunify://spotify-import-progress", cb),
};
