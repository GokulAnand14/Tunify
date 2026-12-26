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
import { isSafeExternalUrl, type TunifyTransport } from "../bridge";
import { u8ToBase64 } from "../format";
import { mintMobilePoToken } from "../mobilePoToken";
import { WebAiClient } from "./webAi";
import { WebAudioPlayer } from "./webAudio";
import { DEFAULT_WEB_SETTINGS, WebDatabase, defaultUpdateChannel } from "./webDb";
import { WebQueueManager } from "./webQueue";
import { WebYouTubeClient } from "./webYt";
import { WebYtIframePlayer } from "./webYtIframe";

const WEB_APP_VERSION = "1.5.0-beta";
const SABR_COOLDOWN_MS = 5 * 60 * 1000;

interface PendingWebUpdate {
  newVersion: string | null;
  apply: () => Promise<void>;
}

let pendingWebUpdate: PendingWebUpdate | null = null;
const webUpdateListeners = new Set<(info: PendingWebUpdate | null) => void>();

export function notifyWebUpdateAvailable(
  newVersion: string | null,
  applyFn: () => Promise<void>,
): void {
  pendingWebUpdate = { newVersion, apply: applyFn };
  for (const cb of webUpdateListeners) {
    cb(pendingWebUpdate);
  }
  if (typeof window !== "undefined") {
    window.dispatchEvent(new CustomEvent("tunify:web-update"));
  }
}

export function clearWebUpdateAvailable(): void {
  pendingWebUpdate = null;
  for (const cb of webUpdateListeners) {
    cb(null);
  }
}

export function registerWebUpdateNotifier(
  cb: (info: PendingWebUpdate | null) => void,
): () => void {
  webUpdateListeners.add(cb);
  if (pendingWebUpdate) cb(pendingWebUpdate);
  return () => {
    webUpdateListeners.delete(cb);
  };
}

export function setPendingWebUpdate(
  update: PendingWebUpdate | null,
): void {
  if (update) {
    notifyWebUpdateAvailable(update.newVersion, update.apply);
  } else {
    clearWebUpdateAvailable();
  }
}

export function createWebTransport(): TunifyTransport {
  const db = new WebDatabase();
  const queue = new WebQueueManager();
  const yt = new WebYouTubeClient();
  const ai = new WebAiClient();

  const listeners = new Map<string, Set<(payload: unknown) => void>>();
  const ephemeralAudio = new Map<string, { ext: string; mime: string; blob: Blob }>();

  let settingsCache: AppSettings = {
    ...DEFAULT_WEB_SETTINGS,
    update_channel: defaultUpdateChannel(WEB_APP_VERSION),
  };
  let sponsorSkippedCount = 0;
  let pendingResumeSeek: { trackId: string; positionSecs: number } | null = null;
  let activeSponsorSegments: SponsorSegment[] = [];
  let lastSkippedSegmentKey = "";
  let activeMseVideoId: string | null = null;
  let lastSessionSaveAt = 0;
  let pendingRecordPlay: Promise<void> | null = null;
  let isIframeActive = false;
  let sabrBlockedUntil = 0;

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
    onPlaying() {
      if (isIframeActive) return;
      if (playback.current_track && playback.status !== "playing") {
        playback.status = "playing";
        playback.error = undefined;
        emitPlayback();
      }
    },
    onPaused() {
      if (isIframeActive) return;
      if (playback.status === "playing") {
        playback.status = "paused";
        void persistSession();
        emitPlayback();
      }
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
    settingsCache = await db.loadSettings(WEB_APP_VERSION);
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
    settingsCache = await db.loadSettings(WEB_APP_VERSION);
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

    if (sabrBlockedUntil > Date.now()) {
      const snap = await startIframeFallback(track);
      return {
        state: snap ?? snapshotPlayback(),
        needs_sabr: false,
        proxy_base_url: "/api",
        quality: settingsCache.preferred_audio_quality,
      };
    }
    if (sabrBlockedUntil > 0 && Date.now() >= sabrBlockedUntil) {
      sabrBlockedUntil = 0;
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
      case "import_spotify_playlist":
      case "import_spotify_csv":
      case "sync_spotify_playlist": {
        const onProgress = (progress: unknown) =>
          emit("tunify://spotify-import-progress", progress);
        const buildResult = (
          detail: Awaited<ReturnType<typeof db.getPlaylistDetail>>,
          imported: Awaited<ReturnType<typeof yt.importSpotifyPlaylist>>,
        ) => {
          const posById = new Map<string, number>();
          detail.tracks.forEach((t, idx) => posById.set(t.id, idx));
          const seenPos = new Set<number>();
          let lowConfidenceCount = 0;
          const matches = imported.matchedItems
            .map((item) => {
              const position = posById.get(item.track.id);
              if (position === undefined || seenPos.has(position)) return null;
              seenPos.add(position);
              if (item.confidence === "low") lowConfidenceCount += 1;
              return {
                position,
                source_title: item.source.title,
                source_artists: item.source.artists,
                source_duration_secs: item.source.durationSecs,
                matched_track: item.track,
                score: item.score,
                confidence: item.confidence,
                alternatives: item.alternatives,
              };
            })
            .filter((x): x is NonNullable<typeof x> => x !== null)
            .sort((a, b) => a.position - b.position);
          const result = {
            detail,
            source_total: imported.sourceTotal,
            matched_count: detail.tracks.length,
            skipped_tracks: imported.skippedTracks,
            truncated_at_limit: imported.truncatedAtLimit,
            entity_kind: imported.kind,
            matches,
            low_confidence_count: lowConfidenceCount,
            skipped_items: imported.skippedItems,
          };
          onProgress({
            phase: "done",
            completed: result.source_total,
            total: result.source_total,
            playlist_name: detail.playlist.name,
          });
          return result;
        };

        const descForKind = (kind: string) =>
          kind === "album"
            ? "Imported Spotify album (matched via YouTube Music)"
            : kind === "artist"
              ? "Imported Spotify artist top tracks (matched via YouTube Music)"
              : kind === "track"
                ? "Imported Spotify track (matched via YouTube Music)"
                : kind === "csv"
                  ? "Imported from Spotify CSV (matched via YouTube Music)"
                  : "Imported from Spotify (matched via YouTube Music)";

        if (command === "sync_spotify_playlist") {
          const playlistId = String(args.playlistId ?? "");
          const existing = await db.getPlaylistDetail(playlistId);
          const sk = existing.playlist.source_kind;
          const sid = existing.playlist.source_id;
          const entityKind =
            sk === "spotify_playlist"
              ? "playlist"
              : sk === "spotify_album"
                ? "album"
                : sk === "spotify_artist"
                  ? "artist"
                  : null;
          if (!entityKind || !sid) {
            throw new Error("This playlist is not linked to a re-syncable Spotify source.");
          }
          const imported = await yt.importSpotifyTarget(entityKind, sid, onProgress);
          const syncedAt = Math.floor(Date.now() / 1000);
          await db.replacePlaylistTracks(playlistId, imported.tracks, syncedAt);
          const detail = await db.getPlaylistDetail(playlistId);
          return buildResult(detail, imported);
        }

        const imported =
          command === "import_spotify_csv"
            ? await yt.importSpotifyCsv(
                String(args.csvContent ?? ""),
                args.playlistName as string | undefined,
                onProgress,
              )
            : await yt.importSpotifyPlaylist(String(args.urlOrId ?? ""), onProgress);

        const created = await db.createPlaylist(
          String(args.playlistName ?? "").trim() || imported.name,
          descForKind(imported.kind),
        );
        const syncedAt = Math.floor(Date.now() / 1000);
        if (
          imported.sourceId &&
          (imported.kind === "playlist" ||
            imported.kind === "album" ||
            imported.kind === "artist")
        ) {
          await db.setPlaylistSource(
            created.id,
            `spotify_${imported.kind}`,
            imported.sourceId,
            syncedAt,
          );
        }
        await db.replacePlaylistTracks(
          created.id,
          imported.tracks,
          imported.sourceId ? syncedAt : undefined,
        );
        const detail = await db.getPlaylistDetail(created.id);
        return buildResult(detail, imported);
      }

      case "play_track": {
        pendingResumeSeek = null;
        if (sabrBlockedUntil > 0 && Date.now() >= sabrBlockedUntil) {
          sabrBlockedUntil = 0;
        }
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
        const removeIdx = Number(args.index ?? -1);
        const curIdx = queue.currentIndex();
        const removingCurrent = curIdx !== undefined && removeIdx === curIdx;
        queue.removeAt(removeIdx);
        playback.queue = queue.tracks();
        playback.queue_index = queue.currentIndex();
        if (removingCurrent) {
          activeMseVideoId = null;
          isIframeActive = false;
          pendingResumeSeek = null;
          ytIframe.stop();
          audio.stop();
          const nextCurrent = queue.currentTrack();
          if (nextCurrent) {
            playback.current_track = nextCurrent;
            playback.position_secs = 0;
            playback.duration_secs = nextCurrent.duration_secs;
            playback.stream_info = undefined;
            if (playback.status === "playing" || playback.status === "loading") {
              const dispatch = await playTrackInternal(nextCurrent);
              if (dispatch.needs_sabr) {
                emit("tunify://sabr-required", {
                  track: nextCurrent,
                  proxy_base_url: dispatch.proxy_base_url,
                  quality: dispatch.quality,
                });
              }
              return dispatch.state;
            }
          } else {
            playback.status = "stopped";
            playback.current_track = undefined;
            playback.stream_info = undefined;
            playback.position_secs = 0;
            playback.duration_secs = 0;
            playback.error = undefined;
          }
        }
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
      case "replace_playlist_track": {
        const playlistId = String(args.playlistId ?? "");
        await db.replacePlaylistTrackAt(
          playlistId,
          Number(args.position ?? -1),
          args.track as Track,
        );
        return db.getPlaylistDetail(playlistId);
      }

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
        settingsCache = await db.loadSettings(WEB_APP_VERSION);
        audio.setEq(settingsCache.eq);
        return settingsCache;
      case "update_settings": {
        settingsCache = await db.saveSettings(
          args.settings as AppSettings,
          args.nvidiaApiKey as string | undefined,
        );
        audio.setEq(settingsCache.eq);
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
        audio.setEq(settingsCache.eq);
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
        const channel = settingsCache.update_channel ?? defaultUpdateChannel(WEB_APP_VERSION);
        const hasPending = Boolean(pendingWebUpdate);
        const latestVer = pendingWebUpdate?.newVersion?.trim() || WEB_APP_VERSION;
        const info: UpdateInfo = {
          current_version: WEB_APP_VERSION,
          latest_version: hasPending ? latestVer : WEB_APP_VERSION,
          update_available: hasPending,
          release_name: hasPending
            ? `Tunify Web v${latestVer} ready`
            : `Tunify Web v${WEB_APP_VERSION}`,
          release_notes: hasPending
            ? "A new version of Tunify Web has been downloaded by the Service Worker. Reload to activate."
            : "",
          release_url: "https://github.com/GokulAnand14/Tunify/releases",
          download_url: "https://github.com/GokulAnand14/Tunify/releases",
          platform: "web",
          is_prerelease: latestVer.includes("-"),
          channel,
          can_auto_install: hasPending,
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
      if (!isSafeExternalUrl(url)) {
        throw new Error(`Blocked unsafe external URL: ${url}`);
      }
      window.open(url, "_blank", "noopener,noreferrer");
    },
    async applyWebUpdate(): Promise<void> {
      if (!pendingWebUpdate) {
        throw new Error("No web update is waiting to install.");
      }
      const fn = pendingWebUpdate.apply;
      pendingWebUpdate = null;
      await fn();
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

      playback.status = "loading";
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
      sabrBlockedUntil = Date.now() + SABR_COOLDOWN_MS;
      return startIframeFallback(track);
    },
  };
}
