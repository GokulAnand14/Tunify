import type {
  AppSettings,
  AudioLevel,
  LyricsResult,
  PlaybackDispatch,
  PlaybackState,
  Playlist,
  PlaylistDetail,
  SponsorSegment,
  Track,
  TransparencySnapshot,
  UpdateInfo,
} from "@tunify/shared-types";
import type { TunifyTransport } from "../bridge";
import { mintMobilePoToken } from "../mobilePoToken";
import { WebAiClient } from "./webAi";
import { WebAudioPlayer } from "./webAudio";
import { DEFAULT_WEB_SETTINGS, WebDatabase } from "./webDb";
import { WebQueueManager } from "./webQueue";
import { WebYouTubeClient } from "./webYt";
import { WebYtIframePlayer } from "./webYtIframe";

const WEB_APP_VERSION = "1.0.0-beta";

function u8ToBase64(u8: Uint8Array): string {
  let bin = "";
  const chunk = 0x8000;
  for (let i = 0; i < u8.length; i += chunk) {
    bin += String.fromCharCode(...u8.subarray(i, i + chunk));
  }
  return btoa(bin);
}

export function createWebTransport(): TunifyTransport {
  const db = new WebDatabase();
  const queue = new WebQueueManager();
  const yt = new WebYouTubeClient();
  const ai = new WebAiClient();

  const listeners = new Map<string, Set<(payload: unknown) => void>>();
  const ephemeralAudio = new Map<string, { ext: string; mime: string; blob: Blob }>();

  let settingsCache: AppSettings = { ...DEFAULT_WEB_SETTINGS };
  let sponsorSkippedCount = 0;
  let pendingResumeSeek: { trackId: string; positionSecs: number } | null = null;
  let activeSponsorSegments: SponsorSegment[] = [];
  let lastSkippedSegmentKey = "";
  let activeMseVideoId: string | null = null;
  let lastSessionSaveAt = 0;
  let pendingRecordPlay: Promise<void> | null = null;
  let isIframeActive = false;
  let sabrBlockedOnHost = false;

  let playback: PlaybackState = {
    status: "stopped",
    position_secs: 0,
    duration_secs: 0,
    volume: 0.85,
    repeat: "off",
    shuffle: false,
    incognito: false,
    queue: [],
  };

  function emit(event: string, payload: unknown): void {
    const set = listeners.get(event);
    if (!set) return;
    for (const cb of set) {
      cb(payload);
    }
  }

  function snapshotPlayback(): PlaybackState {
    return {
      ...playback,
      queue: [...playback.queue],
      current_track: playback.current_track ? { ...playback.current_track } : undefined,
      stream_info: playback.stream_info ? { ...playback.stream_info } : undefined,
    };
  }

  function emitPlayback(): void {
    emit("tunify://playback-state", snapshotPlayback());
  }

  async function persistSession(): Promise<void> {
    if (playback.incognito || playback.queue.length === 0) return;
    await db.savePlaybackSession({
      queue: playback.queue,
      queue_index: playback.queue_index,
      position_secs: playback.position_secs,
      repeat: playback.repeat,
      shuffle: playback.shuffle,
      volume: playback.volume,
    });
  }

  function handleSharedPositionTick(
    pos: number,
    dur: number,
    seekFn: (secs: number) => void,
  ): void {
    playback.position_secs = pos;
    if (dur > 0 && Math.abs(playback.duration_secs - dur) > 1.0) {
      playback.duration_secs = dur;
    }

    if (Date.now() - lastSessionSaveAt > 4000) {
      lastSessionSaveAt = Date.now();
      void persistSession();
    }

    if (settingsCache.sponsorblock_enabled && activeSponsorSegments.length > 0) {
      for (const seg of activeSponsorSegments) {
        const segKey = `${seg.start_secs}:${seg.end_secs}`;
        if (
          pos >= seg.start_secs &&
          pos < seg.end_secs - 0.3 &&
          lastSkippedSegmentKey !== segKey
        ) {
          lastSkippedSegmentKey = segKey;
          sponsorSkippedCount += 1;
          seekFn(seg.end_secs);
          playback.position_secs = seg.end_secs;
          break;
        }
      }
    }

    emitPlayback();
  }

  const audio = new WebAudioPlayer({
    onPositionTick(pos, dur) {
      if (isIframeActive) return;
      handleSharedPositionTick(pos, dur, (secs) => audio.seek(secs));
    },
    onAudioLevel(lvl: AudioLevel) {
      if (!isIframeActive) emit("tunify://audio-level", lvl);
    },
    onEnded() {
      if (!isIframeActive) void advanceQueue(false);
    },
    onError(message: string) {
      if (isIframeActive) return;
      playback.status = "error";
      playback.error = message;
      emitPlayback();
    },
    onPlayCommand() {
      if (playback.status === "paused") void togglePlayPause();
    },
    onPauseCommand() {
      if (playback.status === "playing") void togglePlayPause();
    },
    onNextCommand() {
      void nextTrack();
    },
    onPrevCommand() {
      void previousTrack();
    },
    onSeekCommand(secs: number) {
      void seekTo(secs);
    },
  });

  const ytIframe = new WebYtIframePlayer({
    onPlaying(dur) {
      if (!isIframeActive) return;
      playback.status = "playing";
      if (dur > 0) playback.duration_secs = dur;
      emitPlayback();
    },
    onPaused() {
      if (!isIframeActive) return;
      playback.status = "paused";
      void persistSession();
      emitPlayback();
    },
    onPositionTick(pos, dur) {
      if (!isIframeActive) return;
      handleSharedPositionTick(pos, dur, (secs) => ytIframe.seek(secs));
    },
    onAudioLevel(lvl) {
      if (isIframeActive) emit("tunify://audio-level", lvl);
    },
    onEnded() {
      if (isIframeActive) void advanceQueue(false);
    },
    onError(message) {
      if (!isIframeActive) return;
      playback.status = "error";
      playback.error = message;
      emitPlayback();
    },
  });

  const initPromise = (async () => {
    settingsCache = await db.loadSettings();
    const sess = await db.loadPlaybackSession();
    if (sess && sess.queue.length > 0) {
      queue.restore(sess.queue, sess.queue_index, sess.shuffle, sess.repeat);
      const cur = queue.currentTrack();
      const dur = cur?.duration_secs ?? 0;
      playback = {
        status: cur ? "paused" : "stopped",
        current_track: cur,
        stream_info: undefined,
        position_secs: dur > 0 ? Math.min(sess.position_secs, dur) : Math.max(0, sess.position_secs),
        duration_secs: dur,
        volume: Math.max(0, Math.min(1, sess.volume)),
        repeat: queue.repeat(),
        shuffle: queue.shuffle(),
        incognito: false,
        queue: queue.tracks(),
        queue_index: queue.currentIndex(),
      };
      audio.setVolume(playback.volume);
      audio.syncMediaMetadata(cur);
    }
  })();

  async function startBlobPlayback(
    track: Track,
    blob: Blob,
    codec: string,
    bitrateKbps: number,
    sourceHost: string,
    cached: boolean,
  ): Promise<PlaybackState> {
    const resumePos =
      pendingResumeSeek?.trackId === track.id ? pendingResumeSeek.positionSecs : undefined;
    pendingResumeSeek = null;

    const segments = settingsCache.sponsorblock_enabled
      ? await yt.fetchSponsorBlockSegments(track.id)
      : [];
    activeSponsorSegments = segments;
    lastSkippedSegmentKey = "";

    const decodedDur = await audio.loadAndPlay(blob, playback.volume, resumePos);
    const finalDur = decodedDur > 0 ? decodedDur : track.duration_secs;

    playback.status = "playing";
    playback.current_track = track;
    playback.position_secs = resumePos ?? 0;
    playback.duration_secs = finalDur;
    playback.error = undefined;
    playback.stream_info = {
      video_id: track.id,
      codec,
      bitrate_kbps: bitrateKbps,
      sample_rate_hz: 44_100,
      source_host: sourceHost,
      proxy_url: "/api/yt-proxy",
      cached,
      cache_path: cached ? `indexeddb://audioCache/${track.id}` : "memory://incognito",
      sponsorblock_segments: segments,
    };
    audio.syncMediaMetadata(track);

    if (!playback.incognito) {
      await db.recordPlay(track);
    }
    await persistSession();
    emitPlayback();
    return snapshotPlayback();
  }

  async function startIframeFallback(track: Track): Promise<PlaybackState | null> {
    const resumePos =
      pendingResumeSeek?.trackId === track.id ? pendingResumeSeek.positionSecs : 0;
    pendingResumeSeek = null;

    activeMseVideoId = null;
    audio.stop();
    isIframeActive = true;
    activeSponsorSegments = [];
    lastSkippedSegmentKey = "";

    const dur = await ytIframe.loadAndPlay(track.id, playback.volume, resumePos);
    if (playback.current_track?.id !== track.id) {
      return snapshotPlayback();
    }

    if (settingsCache.sponsorblock_enabled) {
      void yt
        .fetchSponsorBlockSegments(track.id)
        .then((segs) => {
          if (playback.current_track?.id !== track.id || !isIframeActive) return;
          activeSponsorSegments = segs;
          if (playback.stream_info) {
            playback.stream_info.sponsorblock_segments = segs;
            emitPlayback();
          }
        })
        .catch(() => {});
    }

    const finalDur = dur > 0 ? dur : track.duration_secs;
    playback.status = "playing";
    playback.current_track = track;
    playback.position_secs = resumePos;
    playback.duration_secs = finalDur;
    playback.error = undefined;
    playback.stream_info = {
      video_id: track.id,
      codec: "youtube-embed",
      bitrate_kbps: 128,
      sample_rate_hz: 44_100,
      source_host: "youtube.com",
      proxy_url: "direct-embed",
      cached: false,
      cache_path: "Web Embed (Install Tunify app for offline cache)",
      sponsorblock_segments: [],
    };
    audio.syncMediaMetadata(track);

    if (!playback.incognito) {
      await db.recordPlay(track);
    }
    await persistSession();
    emitPlayback();
    return snapshotPlayback();
  }

  async function playTrackInternal(track: Track): Promise<PlaybackDispatch> {
    settingsCache = await db.loadSettings();
    activeMseVideoId = null;
    isIframeActive = false;
    ephemeralAudio.clear();
    ytIframe.stop();

    const cached = await db.getCachedAudio(track.id);
    if (cached && cached.sizeBytes > 0) {
      const blob = new Blob([cached.bytes], { type: cached.mime });
      const codec = cached.ext === "webm" ? "opus" : "mp4a.40.2 (AAC)";
      const snap = await startBlobPlayback(track, blob, codec, 128, "browser-cache", true);
      return {
        state: snap,
        needs_sabr: false,
        proxy_base_url: "/api",
        quality: settingsCache.preferred_audio_quality,
      };
    }

    audio.stop();
    activeSponsorSegments = [];
    playback = {
      ...playback,
      status: "loading",
      current_track: track,
      stream_info: undefined,
      position_secs: 0,
      duration_secs: track.duration_secs,
      error: undefined,
      queue: queue.tracks(),
      queue_index: queue.currentIndex(),
    };
    audio.syncMediaMetadata(track);
    emitPlayback();

    if (sabrBlockedOnHost) {
      const snap = await startIframeFallback(track);
      return {
        state: snap ?? snapshotPlayback(),
        needs_sabr: false,
        proxy_base_url: "/api",
        quality: settingsCache.preferred_audio_quality,
      };
    }

    return {
      state: snapshotPlayback(),
      needs_sabr: true,
      proxy_base_url: "/api",
      quality: settingsCache.preferred_audio_quality,
    };
  }

  async function advanceQueue(manualSkip: boolean): Promise<PlaybackDispatch> {
    const next = queue.next(manualSkip);
    if (next) {
      const dispatch = await playTrackInternal(next);
      if (dispatch.needs_sabr) {
        emit("tunify://sabr-required", {
          track: next,
          proxy_base_url: dispatch.proxy_base_url,
          quality: dispatch.quality,
        });
      }
      return dispatch;
    }

    isIframeActive = false;
    ytIframe.stop();
    audio.stop();
    playback = {
      ...playback,
      status: "stopped",
      position_secs: 0,
      queue_index: undefined,
    };
    emitPlayback();
    return {
      state: snapshotPlayback(),
      needs_sabr: false,
      proxy_base_url: "/api",
      quality: settingsCache.preferred_audio_quality,
    };
  }

  async function togglePlayPause(): Promise<PlaybackState> {
    if (playback.status === "paused" && !playback.stream_info && playback.current_track) {
      pendingResumeSeek = {
        trackId: playback.current_track.id,
        positionSecs: playback.position_secs,
      };
      const dispatch = await playTrackInternal(playback.current_track);
      if (dispatch.needs_sabr) {
        emit("tunify://sabr-required", {
          track: playback.current_track,
          proxy_base_url: dispatch.proxy_base_url,
          quality: dispatch.quality,
        });
      }
      return dispatch.state;
    }

    if (playback.status === "playing") {
      if (isIframeActive) ytIframe.pause();
      else audio.pause();
      playback.status = "paused";
      await persistSession();
    } else if (playback.status === "paused") {
      if (isIframeActive) ytIframe.play();
      else audio.play();
      playback.status = "playing";
    }
    emitPlayback();
    return snapshotPlayback();
  }

  async function nextTrack(): Promise<PlaybackDispatch> {
    pendingResumeSeek = null;
    return advanceQueue(true);
  }

  async function previousTrack(): Promise<PlaybackDispatch> {
    pendingResumeSeek = null;
    const prev = queue.previous();
    if (prev) {
      const dispatch = await playTrackInternal(prev);
      if (dispatch.needs_sabr) {
        emit("tunify://sabr-required", {
          track: prev,
          proxy_base_url: dispatch.proxy_base_url,
          quality: dispatch.quality,
        });
      }
      return dispatch;
    }
    return {
      state: snapshotPlayback(),
      needs_sabr: false,
      proxy_base_url: "/api",
      quality: settingsCache.preferred_audio_quality,
    };
  }

  async function seekTo(positionSecs: number): Promise<PlaybackState> {
    const clamped = Math.max(0, positionSecs);
    if (playback.stream_info) {
      if (isIframeActive) ytIframe.seek(clamped);
      else audio.seek(clamped);
    }
    playback.position_secs = clamped;
    await persistSession();
    emitPlayback();
    return snapshotPlayback();
  }

  async function dispatchCommand(
    command: string,
    args: Record<string, unknown> = {},
  ): Promise<unknown> {
    await initPromise;

    switch (command) {
      case "search_music":
        return yt.searchMusic(String(args.query ?? ""));
      case "get_search_suggestions":
        return yt.getSearchSuggestions(String(args.query ?? ""));
      case "get_proxy_base_url":
        return "/api";
      case "mint_po_token": {
        const token = await mintMobilePoToken("/api", String(args.videoId ?? ""));
        return u8ToBase64(token);
      }
      case "extract_watch_sabr":
        throw new Error("Watch SABR extraction not supported on web");
      case "sabr_fetch":
        throw new Error("SABR WebView fetch not supported on web");
      case "get_home_recommendations":
        return yt.getHomeRecommendations();
      case "get_track_radio":
        return yt.getTrackRadio(String(args.videoId ?? ""));
      case "import_youtube_playlist": {
        const imported = await yt.importYoutubePlaylist(String(args.urlOrId ?? ""));
        const created = await db.createPlaylist(
          String(args.playlistName ?? "").trim() || imported.name,
        );
        for (const t of imported.tracks) {
          await db.addTrackToPlaylist(created.id, t);
        }
        return db.getPlaylistDetail(created.id);
      }
      case "import_spotify_playlist": {
        const imported = await yt.importSpotifyPlaylist(String(args.urlOrId ?? ""));
        const created = await db.createPlaylist(
          String(args.playlistName ?? "").trim() || imported.name,
          "Imported from Spotify (matched via YouTube Music)",
        );
        for (const t of imported.tracks) {
          await db.addTrackToPlaylist(created.id, t);
        }
        const detail = await db.getPlaylistDetail(created.id);
        return {
          detail,
          source_total: imported.sourceTotal,
          matched_count: detail.tracks.length,
          skipped_tracks: imported.skippedTracks,
          truncated_at_limit: imported.truncatedAtLimit,
        };
      }

      case "play_track": {
        pendingResumeSeek = null;
        const track = args.track as Track;
        const queueTracks = args.queue as Track[] | undefined;
        const startIndex = (args.startIndex as number | undefined) ?? 0;
        queue.setQueue(queueTracks && queueTracks.length > 0 ? queueTracks : [track], startIndex);
        return playTrackInternal(track);
      }
      case "replace_queue_preserving_current": {
        const track = args.track as Track;
        const upcoming = (args.upcoming as Track[] | undefined) ?? [];
        const items = [track, ...upcoming.filter((t) => t.id !== track.id)];
        queue.setQueue(items, 0);
        playback.queue = queue.tracks();
        playback.queue_index = queue.currentIndex();
        await persistSession();
        emitPlayback();
        return snapshotPlayback();
      }
      case "commit_ingested_track": {
        const track = args.track as Track;
        if (playback.current_track?.id !== track.id) {
          return snapshotPlayback();
        }
        if (activeMseVideoId === track.id) {
          activeMseVideoId = null;
          if (pendingRecordPlay) {
            await pendingRecordPlay.catch(() => {});
            pendingRecordPlay = null;
          }
          if (playback.stream_info && !playback.incognito) {
            playback.stream_info.cached = true;
            playback.stream_info.cache_path = `indexeddb://audioCache/${track.id}`;
          }
          await persistSession();
          emitPlayback();
          return snapshotPlayback();
        }
        const eph = ephemeralAudio.get(track.id);
        let blob: Blob | null = eph?.blob ?? null;
        let cached = false;
        if (!blob) {
          const stored = await db.getCachedAudio(track.id);
          if (stored && stored.sizeBytes > 0) {
            blob = new Blob([stored.bytes], { type: stored.mime });
            cached = true;
          }
        }
        if (!blob) {
          playback.status = "error";
          playback.error = "Audio download did not reach browser cache";
          emitPlayback();
          return snapshotPlayback();
        }
        ephemeralAudio.delete(track.id);
        return startBlobPlayback(
          track,
          blob,
          String(args.codec ?? "aac"),
          Number(args.bitrateKbps ?? 128),
          String(args.sourceHost ?? "googlevideo.com"),
          cached,
        );
      }
      case "report_playback_error": {
        const trackId = String(args.trackId ?? "");
        if (playback.current_track?.id === trackId) {
          playback.status = "error";
          playback.error = String(args.message ?? "Playback failed");
          emitPlayback();
        }
        return snapshotPlayback();
      }
      case "toggle_play_pause":
        return togglePlayPause();
      case "next_track":
        return nextTrack();
      case "previous_track":
        return previousTrack();
      case "seek_to":
        return seekTo(Number(args.positionSecs ?? 0));
      case "set_volume": {
        const vol = Math.max(0, Math.min(1, Number(args.volume ?? 0.85)));
        audio.setVolume(vol);
        ytIframe.setVolume(vol);
        playback.volume = vol;
        await persistSession();
        emitPlayback();
        return snapshotPlayback();
      }
      case "toggle_shuffle": {
        playback.shuffle = queue.toggleShuffle();
        playback.queue = queue.tracks();
        playback.queue_index = queue.currentIndex();
        await persistSession();
        emitPlayback();
        return snapshotPlayback();
      }
      case "cycle_repeat": {
        playback.repeat = queue.cycleRepeat();
        await persistSession();
        emitPlayback();
        return snapshotPlayback();
      }
      case "enqueue_track": {
        const track = args.track as Track;
        if (args.playNext) queue.enqueueNext(track);
        else queue.enqueue(track);
        playback.queue = queue.tracks();
        playback.queue_index = queue.currentIndex();
        await persistSession();
        emitPlayback();
        return snapshotPlayback();
      }
      case "remove_from_queue": {
        queue.removeAt(Number(args.index ?? -1));
        playback.queue = queue.tracks();
        playback.queue_index = queue.currentIndex();
        await persistSession();
        emitPlayback();
        return snapshotPlayback();
      }
      case "move_queue_item": {
        queue.moveTrack(Number(args.fromIndex ?? -1), Number(args.toIndex ?? -1));
        playback.queue = queue.tracks();
        playback.queue_index = queue.currentIndex();
        await persistSession();
        emitPlayback();
        return snapshotPlayback();
      }
      case "clear_queue": {
        pendingResumeSeek = null;
        activeMseVideoId = null;
        isIframeActive = false;
        ytIframe.stop();
        audio.stop();
        queue.clear();
        playback = {
          ...playback,
          status: "stopped",
          current_track: undefined,
          stream_info: undefined,
          position_secs: 0,
          duration_secs: 0,
          queue: [],
          queue_index: undefined,
          error: undefined,
        };
        await persistSession();
        emitPlayback();
        return snapshotPlayback();
      }
      case "get_playback_state":
        return snapshotPlayback();
      case "set_incognito_mode": {
        const enabled = Boolean(args.enabled);
        playback.incognito = enabled;
        if (!enabled) ephemeralAudio.clear();
        emitPlayback();
        return snapshotPlayback();
      }
      case "mobile_sync_audio":
        return snapshotPlayback();

      case "toggle_like":
        return db.toggleLike(args.track as Track);
      case "list_liked_tracks":
        return db.listLikedTracks();
      case "list_history":
        return db.listHistory(Number(args.limit ?? 40));

      case "list_playlists":
        return db.listPlaylists();
      case "create_playlist":
        return db.createPlaylist(
          String(args.name ?? ""),
          args.description as string | undefined,
        );
      case "delete_playlist":
        return db.deletePlaylist(String(args.playlistId ?? ""));
      case "get_playlist_detail":
        return db.getPlaylistDetail(String(args.playlistId ?? ""));
      case "add_track_to_playlist":
        return db.addTrackToPlaylist(String(args.playlistId ?? ""), args.track as Track);
      case "remove_track_from_playlist":
        return db.removeTrackFromPlaylist(
          String(args.playlistId ?? ""),
          Number(args.position ?? -1),
        );

      case "export_library_json":
        return db.exportLibraryJson();
      case "import_library_json":
        return db.importLibraryJson(String(args.json ?? "{}"));

      case "fetch_lyrics": {
        const track = args.track as Track;
        const cached = await db.getCachedLyrics(track.id);
        if (cached) return cached;
        const res = await yt.fetchLyricsForTrack(track);
        if (!playback.incognito && res.source !== "none") {
          await db.saveCachedLyrics(res);
        }
        return res;
      }

      case "get_settings":
        settingsCache = await db.loadSettings();
        return settingsCache;
      case "update_settings": {
        settingsCache = await db.saveSettings(
          args.settings as AppSettings,
          args.nvidiaApiKey as string | undefined,
        );
        return settingsCache;
      }
      case "clear_nvidia_api_key":
        settingsCache = await db.clearNvidiaApiKey();
        return settingsCache;

      case "get_transparency_snapshot": {
        const stats = await db.getAudioCacheStats();
        const snap: TransparencySnapshot = {
          active_stream: playback.stream_info,
          cache_bytes: stats.totalBytes,
          cached_tracks: stats.count,
          sponsor_segments_skipped: sponsorSkippedCount,
          ai_enabled: settingsCache.ai_enabled,
          ai_logs: ai.getLogs(),
          network_policy:
            "Browser IndexedDB local library & audio cache · YouTube/Lyrics/AI proxied via /api/yt-proxy",
        };
        return snap;
      }
      case "clear_audio_cache":
        ephemeralAudio.clear();
        await db.clearAudioCache();
        return undefined;
      case "clear_listening_history":
        await db.clearHistory();
        return undefined;
      case "clear_library_data":
        await db.clearLibrary();
        return undefined;
      case "factory_reset_app": {
        pendingResumeSeek = null;
        activeMseVideoId = null;
        isIframeActive = false;
        ytIframe.stop();
        audio.stop();
        ephemeralAudio.clear();
        queue.clear();
        ai.clearLogs();
        settingsCache = await db.factoryReset();
        playback = {
          status: "stopped",
          position_secs: 0,
          duration_secs: 0,
          volume: 0.85,
          repeat: "off",
          shuffle: false,
          incognito: false,
          queue: [],
        };
        emitPlayback();
        return [settingsCache, snapshotPlayback()];
      }

      case "ai_test_connection": {
        const key = await db.getNvidiaApiKey();
        return ai.testConnection(settingsCache, key);
      }
      case "ai_generate_playlist": {
        const key = await db.getNvidiaApiKey();
        const suggestion = await ai.generatePlaylistIdeas(
          settingsCache,
          key,
          String(args.prompt ?? ""),
        );
        const found: Track[] = [];
        const seen = new Set<string>();
        for (const q of suggestion.search_queries.slice(0, 8)) {
          try {
            const hits = await yt.searchMusic(q);
            const first = hits[0];
            if (first && !seen.has(first.id)) {
              seen.add(first.id);
              found.push(first);
            }
          } catch {
            // skip individual query failure
          }
        }
        return { suggestion, tracks: found };
      }
      case "ai_suggest_next": {
        const key = await db.getNvidiaApiKey();
        const count = Math.max(1, Math.min(10, Number(args.count ?? 5)));
        const recent = await db.listHistory(15);
        const queries = await ai.suggestNextQueries(
          settingsCache,
          key,
          playback.current_track,
          recent,
          count,
        );
        const out: Track[] = [];
        const seen = new Set<string>(playback.queue.map((t) => t.id));
        for (const q of queries) {
          try {
            const hits = await yt.searchMusic(q);
            const pick = hits.find((h) => !seen.has(h.id));
            if (pick) {
              seen.add(pick.id);
              out.push(pick);
            }
          } catch {
            // skip query failure
          }
        }
        return out;
      }
      case "ai_analyze_lyrics": {
        const key = await db.getNvidiaApiKey();
        return ai.analyzeLyrics(
          settingsCache,
          key,
          args.track as Track,
          String(args.lyrics ?? ""),
          args.targetLanguage as string | undefined,
        );
      }

      case "get_app_version":
        return WEB_APP_VERSION;
      case "check_for_update": {
        const info: UpdateInfo = {
          current_version: WEB_APP_VERSION,
          latest_version: WEB_APP_VERSION,
          update_available: false,
          release_name: "Tunify Web v1.0.0 (Beta)",
          release_notes: "",
          release_url: "https://github.com/GokulAnand14/Tunify/releases",
          download_url: "https://github.com/GokulAnand14/Tunify/releases",
          platform: "web",
        };
        return info;
      }

      default:
        throw new Error(`Unsupported Tunify web command: ${command}`);
    }
  }

  return {
    kind: "web",
    invoke<T>(command: string, args?: Record<string, unknown>): Promise<T> {
      return dispatchCommand(command, args) as Promise<T>;
    },
    async listen<T>(event: string, cb: (payload: T) => void): Promise<() => void> {
      let set = listeners.get(event);
      if (!set) {
        set = new Set();
        listeners.set(event, set);
      }
      const wrapped = cb as (payload: unknown) => void;
      set.add(wrapped);
      return () => {
        set?.delete(wrapped);
      };
    },
    async openExternalUrl(url: string): Promise<void> {
      window.open(url, "_blank", "noopener,noreferrer");
    },
    async isAudioCached(videoId: string): Promise<boolean> {
      if (ephemeralAudio.has(videoId)) return true;
      return db.hasCachedAudio(videoId);
    },
    async ingestAudioBytes(videoId: string, ext: string, bytes: Uint8Array): Promise<void> {
      const mime = ext === "webm" ? "audio/webm" : "audio/mp4";
      if (playback.incognito) {
        const copy = new Uint8Array(bytes.byteLength);
        copy.set(bytes);
        ephemeralAudio.clear();
        ephemeralAudio.set(videoId, {
          ext,
          mime,
          blob: new Blob([copy.buffer], { type: mime }),
        });
        return;
      }
      await db.storeCachedAudio(videoId, ext, bytes, settingsCache.cache_max_mb);
    },
    beginStreamSession(
      videoId: string,
      mimeCodec: string,
      meta: { codec: string; bitrateKbps: number; sourceHost: string },
    ): boolean {
      const curTrack = playback.current_track;
      if (!curTrack || curTrack.id !== videoId) return false;
      const resumePos =
        pendingResumeSeek?.trackId === videoId ? pendingResumeSeek.positionSecs : undefined;
      const started = audio.startMseStream(
        mimeCodec,
        playback.volume,
        curTrack.duration_secs || undefined,
        resumePos,
      );
      if (!started) return false;

      pendingResumeSeek = null;
      activeMseVideoId = videoId;
      activeSponsorSegments = [];
      lastSkippedSegmentKey = "";

      if (settingsCache.sponsorblock_enabled) {
        void yt
          .fetchSponsorBlockSegments(videoId)
          .then((segs) => {
            if (playback.current_track?.id !== videoId) return;
            activeSponsorSegments = segs;
            if (playback.stream_info) {
              playback.stream_info.sponsorblock_segments = segs;
              emitPlayback();
            }
          })
          .catch(() => {});
      }

      playback.status = "playing";
      playback.position_secs = resumePos ?? 0;
      playback.duration_secs = curTrack.duration_secs;
      playback.error = undefined;
      playback.stream_info = {
        video_id: videoId,
        codec: meta.codec,
        bitrate_kbps: meta.bitrateKbps,
        sample_rate_hz: 44_100,
        source_host: meta.sourceHost,
        proxy_url: "/api/yt-proxy",
        cached: false,
        cache_path: "streaming (MSE)",
        sponsorblock_segments: [],
      };
      audio.syncMediaMetadata(curTrack);
      if (!playback.incognito) {
        pendingRecordPlay = db.recordPlay(curTrack).catch(() => {});
      }
      emitPlayback();
      return true;
    },
    pushStreamChunk(videoId: string, chunk: Uint8Array): void {
      if (activeMseVideoId !== videoId) return;
      audio.appendMseChunk(chunk);
    },
    async finishStreamSession(
      videoId: string,
      fullBytes: Uint8Array,
      ext: string,
    ): Promise<void> {
      if (activeMseVideoId === videoId) {
        await audio.finishMseStream();
      }
      if (!playback.incognito) {
        await db.storeCachedAudio(videoId, ext, fullBytes, settingsCache.cache_max_mb);
      }
    },
    abortStreamSession(videoId: string): void {
      if (activeMseVideoId !== videoId) return;
      activeMseVideoId = null;
      audio.abortMseStream();
    },
    async fallbackPlayTrack(track: Track): Promise<PlaybackState | null> {
      sabrBlockedOnHost = true;
      return startIframeFallback(track);
    },
  };
}
