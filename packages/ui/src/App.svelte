<script lang="ts">
  import { onMount } from "svelte";
  import {
    Activity,
    AlertTriangle,
    Disc3,
    Download,
    Info,
    Library,
    Minus,
    Pause,
    Play,
    Repeat,
    Repeat1,
    Search,
    Settings,
    Shuffle,
    SkipBack,
    SkipForward,
    Sparkles,
    Square,
    VenetianMask,
    Volume2,
    X,
  } from "lucide-svelte";
  import type {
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
    UpdateInfo,
  } from "@tunify/shared-types";
  import { tunifyApi } from "./lib/api";
  import { getTunifyTransport, type MobileAudioController } from "./lib/bridge";
  import { dedupeTracks, formatArtists } from "./lib/format";
  import { isMobileRuntime, isTouchLayout } from "./lib/platform";
  import {
    cancelSabrPrefetch,
    downloadAndIngestSabrTrack,
    prefetchSabrTrack,
    warmSabrSession,
  } from "./lib/sabrClient";
  import AiStudioPanel from "./lib/components/AiStudioPanel.svelte";
  import CommandSearch from "./lib/components/CommandSearch.svelte";
  import ContextMenu, { type ContextMenuState } from "./lib/components/ContextMenu.svelte";
  import CrateShelf, { type CrateFilter } from "./lib/components/CrateShelf.svelte";
  import CustomTooltip from "./lib/components/CustomTooltip.svelte";
  import { type DeckSource } from "./lib/components/DeckTrackList.svelte";
  import InspectorPanel from "./lib/components/InspectorPanel.svelte";
  import SettingsPanel, { type DeckTheme } from "./lib/components/SettingsPanel.svelte";
  import TrackArtwork from "./lib/components/TrackArtwork.svelte";
  import TurntableStage from "./lib/components/TurntableStage.svelte";
  import UpdateDialog from "./lib/components/UpdateDialog.svelte";
  import WaveformScrubber from "./lib/components/WaveformScrubber.svelte";

  type NavTab = "deck" | "library" | "ai" | "inspector" | "settings";

  const THEME_STORAGE_KEY = "tunify.deckTheme";
  const TAB_STORAGE_KEY = "tunify.activeTab";
  const CRATE_FILTER_KEY = "tunify.crateFilter";
  const SKIPPED_UPDATE_KEY = "tunify.skippedUpdateVersion";
  const WEB_NOTICE_DISMISSED_KEY = "tunify.web.appBannerDismissed";

  type SleepTimerState =
    | { kind: "off" }
    | { kind: "timer"; endsAtMs: number }
    | { kind: "end_of_track" };

  interface ToastState {
    id: number;
    message: string;
    actionLabel?: string;
    onAction?: () => void;
  }

  let activeTab = $state<NavTab>("deck");
  let deckTheme = $state<DeckTheme>("paper");
  let deckSource = $state<DeckSource>("queue");
  let deckLyricsOpen = $state(false);
  let crateFilter = $state<CrateFilter>("playlists");
  let searchOpen = $state(false);
  let contextMenu = $state<ContextMenuState>(null);

  let toast = $state<ToastState | null>(null);
  let toastSeq = 0;
  let toastTimer: ReturnType<typeof setTimeout> | null = null;

  let sleepTimer = $state<SleepTimerState>({ kind: "off" });
  let sleepRemainingSecs = $state(0);
  let sleepTrackId = $state<string | undefined>(undefined);

  let miniDismissed = $state(false);
  let miniDragX = $state(0);
  let lastSeenTrackId = $state<string | undefined>(undefined);
  let miniTouchStart = { x: 0, y: 0, active: false };
  let consoleEl = $state<HTMLElement | null>(null);
  let prefsLoaded = $state(false);
  let updateInstalling = $state(false);
  let likeSeq = 0;

  let playback = $state<PlaybackState>({
    status: "stopped",
    position_secs: 0,
    duration_secs: 0,
    volume: 0.85,
    repeat: "off",
    shuffle: false,
    incognito: false,
    queue: [],
  });

  let settings = $state<AppSettings>({
    ai_enabled: false,
    nvidia_api_key_set: false,
    ai_model: "minimaxai/minimax-m3.1-flash",
    ai_endpoint: "https://integrate.api.nvidia.com/v1/chat/completions",
    sponsorblock_enabled: true,
    preferred_audio_quality: "high",
    cache_max_mb: 1024,
    update_channel: "beta",
  });

  let searchQuery = $state("");
  let searchResults = $state<Track[]>([]);
  let searchSuggestions = $state<SearchSuggestions>({ terms: [], tracks: [] });
  let searchLoading = $state(false);
  let searchRequestSeq = 0;
  let suggestRequestSeq = 0;
  let searchDebounceTimer: ReturnType<typeof setTimeout> | null = null;
  let suggestDebounceTimer: ReturnType<typeof setTimeout> | null = null;
  let prefetchTimer: ReturnType<typeof setTimeout> | null = null;
  let sabrSequence = 0;
  let cachedProxyUrl = "";
  const clientSearchCache = new Map<string, Track[]>();
  const clientSuggestCache = new Map<string, SearchSuggestions>();

  let historyTracks = $state<Track[]>([]);
  let likedTracks = $state<Track[]>([]);
  let playlists = $state<Playlist[]>([]);
  let selectedPlaylist = $state<PlaylistDetail | null>(null);

  let libraryBusy = $state(false);
  let spotifyImportReport = $state<SpotifyImportResult | null>(null);
  let spotifyImportProgress = $state<SpotifyImportProgress | null>(null);
  let globalError = $state("");

  let lyrics = $state<LyricsResult | undefined>(undefined);
  let lyricsLoading = $state(false);
  let lastLyricsTrackId = "";

  let snapshot = $state<TransparencySnapshot | undefined>(undefined);
  let inspectorError = $state("");
  let audioLevel = $state<AudioLevel>({ level: 0, bass: 0, peak: 0 });
  let mobileAudio = $state<MobileAudioController | null>(null);
  let updateInfo = $state<UpdateInfo | null>(null);
  let updateDialogOpen = $state(false);
  const isWebRuntime = getTunifyTransport().kind === "web";
  let webAppNoticeOpen = $state(false);
  let bannerHeight = $state(0);

  let hasTopBanner = $derived(Boolean(globalError) || (isWebRuntime && webAppNoticeOpen));
  let bannerOffsetPx = $derived(hasTopBanner && bannerHeight > 0 ? bannerHeight + 10 : 0);

  function dismissWebNotice() {
    webAppNoticeOpen = false;
    try {
      localStorage.setItem(WEB_NOTICE_DISMISSED_KEY, "1");
    } catch {
      // ignore
    }
  }

  let likedIds = $derived(new Set(likedTracks.map((t) => t.id)));

  let sleepLabel = $derived.by(() => {
    if (sleepTimer.kind === "off") return null;
    if (sleepTimer.kind === "end_of_track") return "End of track";
    const mins = Math.floor(sleepRemainingSecs / 60);
    const secs = sleepRemainingSecs % 60;
    return `${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}`;
  });

  function showToast(
    message: string,
    opts?: { actionLabel?: string; onAction?: () => void; durationMs?: number },
  ) {
    if (toastTimer) clearTimeout(toastTimer);
    const id = ++toastSeq;
    toast = {
      id,
      message,
      actionLabel: opts?.actionLabel,
      onAction: opts?.onAction,
    };
    toastTimer = setTimeout(() => {
      if (toast?.id === id) toast = null;
    }, opts?.durationMs ?? 3800);
  }

  function dismissToast() {
    if (toastTimer) {
      clearTimeout(toastTimer);
      toastTimer = null;
    }
    toast = null;
  }

  function setSleepTimer(choice: number | "track" | "off") {
    getTunifyTransport().triggerHaptic?.("selection");
    if (choice === "off") {
      sleepTimer = { kind: "off" };
      sleepRemainingSecs = 0;
      sleepTrackId = undefined;
      showToast("Sleep timer turned off");
      return;
    }
    if (choice === "track") {
      sleepTimer = { kind: "end_of_track" };
      sleepTrackId = playback.current_track?.id;
      showToast("Stopping after current track");
      return;
    }
    const endsAtMs = Date.now() + choice * 60_000;
    sleepTimer = { kind: "timer", endsAtMs };
    sleepRemainingSecs = choice * 60;
    sleepTrackId = undefined;
    showToast(`Sleep timer set for ${choice}m`);
  }

  let deckTracks = $derived.by(() => {
    if (deckSource === "queue") return dedupeTracks(playback.queue);
    if (deckSource === "playlists") return dedupeTracks(selectedPlaylist?.tracks ?? []);
    if (deckSource === "history") return dedupeTracks(historyTracks);
    return dedupeTracks(likedTracks);
  });

  let crateTracks = $derived.by(() => {
    if (crateFilter === "history") return dedupeTracks(historyTracks);
    if (crateFilter === "liked") return dedupeTracks(likedTracks);
    return dedupeTracks(selectedPlaylist?.tracks ?? []);
  });

  $effect(() => {
    if (
      (crateFilter === "playlists" || deckSource === "playlists") &&
      !selectedPlaylist &&
      playlists.length > 0
    ) {
      void tunifyApi
        .getPlaylistDetail(playlists[0].id)
        .then((detail) => {
          if ((crateFilter === "playlists" || deckSource === "playlists") && !selectedPlaylist) {
            selectedPlaylist = detail;
          }
        })
        .catch(() => {});
    }
  });

  $effect(() => {
    const theme = deckTheme;
    document.documentElement.setAttribute("data-deck-theme", theme);
    if (!prefsLoaded) return;
    try {
      localStorage.setItem(THEME_STORAGE_KEY, theme);
    } catch {
      // ignore storage failure
    }
    void getTunifyTransport().onThemeChange?.(theme);
  });

  $effect(() => {
    const tab = activeTab;
    if (!prefsLoaded) return;
    try {
      localStorage.setItem(TAB_STORAGE_KEY, tab);
    } catch {
      // ignore
    }
  });

  $effect(() => {
    const filter = crateFilter;
    if (!prefsLoaded) return;
    try {
      localStorage.setItem(CRATE_FILTER_KEY, filter);
    } catch {
      // ignore
    }
  });

  $effect(() => {
    const curId = playback.current_track?.id;
    if (curId && curId !== lastSeenTrackId) {
      if (lastSeenTrackId !== undefined && playback.status === "playing") {
        miniDismissed = false;
      }
      lastSeenTrackId = curId;
    }
  });

  $effect(() => {
    if (sleepTimer.kind !== "timer") return;
    const endsAt = sleepTimer.endsAtMs;
    const tick = () => {
      const rem = Math.max(0, Math.ceil((endsAt - Date.now()) / 1000));
      sleepRemainingSecs = rem;
      if (rem <= 0) {
        sleepTimer = { kind: "off" };
        if (playback.status === "playing") {
          void tunifyApi.togglePlayPause().then((s) => (playback = s));
        }
        getTunifyTransport().triggerHaptic?.("medium");
        showToast("Sleep timer paused playback");
      }
    };
    tick();
    const id = setInterval(tick, 1000);
    return () => clearInterval(id);
  });

  $effect(() => {
    if (sleepTimer.kind !== "end_of_track") return;
    const curId = playback.current_track?.id;
    if (!sleepTrackId && curId) {
      sleepTrackId = curId;
      return;
    }
    if (
      (sleepTrackId && curId && curId !== sleepTrackId) ||
      playback.status === "stopped"
    ) {
      sleepTimer = { kind: "off" };
      sleepTrackId = undefined;
      if (playback.status === "playing" || playback.status === "loading") {
        void tunifyApi.togglePlayPause().then((s) => (playback = s));
      }
      getTunifyTransport().triggerHaptic?.("medium");
      showToast("Stopped after track");
    }
  });

  onMount(() => {
    try {
      const savedTheme = localStorage.getItem(THEME_STORAGE_KEY) as DeckTheme | null;
      if (savedTheme === "paper" || savedTheme === "crimson" || savedTheme === "noir") {
        deckTheme = savedTheme;
      }
      const savedTab = localStorage.getItem(TAB_STORAGE_KEY) as NavTab | null;
      if (
        savedTab === "deck" ||
        savedTab === "library" ||
        savedTab === "ai" ||
        savedTab === "inspector" ||
        savedTab === "settings"
      ) {
        activeTab = savedTab;
      }
      const savedCrate = localStorage.getItem(CRATE_FILTER_KEY) as string | null;
      if (
        savedCrate === "playlists" ||
        savedCrate === "liked" ||
        savedCrate === "history"
      ) {
        crateFilter = savedCrate;
      } else if (savedCrate === "charts") {
        crateFilter = "playlists";
      }
      if (isWebRuntime && !localStorage.getItem(WEB_NOTICE_DISMISSED_KEY)) {
        webAppNoticeOpen = true;
      }
    } catch {
      // ignore
    } finally {
      prefsLoaded = true;
    }

    let disposed = false;
    let unlisten: (() => void) | undefined;
    let unlistenSabr: (() => void) | undefined;
    let unlistenAudioLevel: (() => void) | undefined;
    let unlistenSpotifyProgress: (() => void) | undefined;
    const transport = getTunifyTransport();

    if (isMobileRuntime() && transport.setupMobileAudio) {
      mobileAudio = transport.setupMobileAudio({
        onPlaybackSync: (next) => (playback = next),
        onAudioLevel: (lvl) => {
          if (activeTab === "deck" && !document.hidden) audioLevel = lvl;
        },
        onEndedNext: () => void handleNextTrack(),
        onPrevious: () => void handlePreviousTrack(),
        onSeek: (secs) => void tunifyApi.seekTo(secs).then((s) => (playback = s)),
        onTogglePlayPause: () => void tunifyApi.togglePlayPause().then((s) => (playback = s)),
        onError: (trackId, msg) => {
          globalError = msg;
          void tunifyApi.reportPlaybackError(trackId, msg).then((s) => (playback = s)).catch(() => {});
        },
      });
    }

    const unregisterBack = transport.registerBackHandler?.(() => {
      if (contextMenu) {
        contextMenu = null;
        return true;
      }
      if (searchOpen) {
        searchOpen = false;
        return true;
      }
      if (updateDialogOpen) {
        if (updateInstalling) return true;
        updateDialogOpen = false;
        return true;
      }
      if (activeTab === "deck" && deckLyricsOpen) {
        deckLyricsOpen = false;
        return true;
      }
      if (activeTab !== "deck") {
        activeTab = "deck";
        return true;
      }
      return false;
    });

    let updateTimer: ReturnType<typeof setInterval> | null = null;
    const runUpdateCheck = () => {
      void tunifyApi
        .checkForUpdate()
        .then((info) => {
          updateInfo = info;
          if (!info.update_available) return;
          let skipped = "";
          try {
            skipped = localStorage.getItem(SKIPPED_UPDATE_KEY) ?? "";
          } catch {
            // ignore storage failure
          }
          if (skipped !== info.latest_version && !updateDialogOpen) {
            updateDialogOpen = true;
          }
        })
        .catch(() => {});
    };

    const onWebUpdate = () => runUpdateCheck();
    if (isWebRuntime) {
      window.addEventListener("tunify:web-update", onWebUpdate);
    }

    (async () => {
      try {
        const [pb, cfg, liked, pls, hist, proxyBaseUrl] = await Promise.all([
          tunifyApi.getPlaybackState(),
          tunifyApi.getSettings(),
          tunifyApi.listLikedTracks(),
          tunifyApi.listPlaylists(),
          tunifyApi.listHistory(30),
          tunifyApi.getProxyBaseUrl(),
        ]);
        if (disposed) return;
        playback = pb;
        settings = cfg;
        if (activeTab === "ai" && !cfg.ai_enabled) {
          activeTab = "deck";
        } else if (activeTab === "inspector") {
          void refreshInspector();
        }
        likedTracks = liked;
        playlists = pls;
        historyTracks = hist;
        cachedProxyUrl = proxyBaseUrl;
        if (pb.queue.length > 0) deckSource = "queue";
        if (pb.current_track && pb.current_track.id !== lastLyricsTrackId) {
          lastLyricsTrackId = pb.current_track.id;
          void loadLyrics(pb.current_track);
        }
        void warmSabrSession(proxyBaseUrl).catch(() => {});
      } catch (e) {
        if (!disposed) globalError = String(e);
      }

      if (disposed) return;
      runUpdateCheck();
      updateTimer = setInterval(runUpdateCheck, 4 * 60 * 60 * 1000);

      const uPlayback = await tunifyApi.onPlaybackState((nextState) => {
        const prevTrackId = playback.current_track?.id;
        playback = nextState;
        if (nextState.status === "error" && nextState.error) {
          globalError = nextState.error;
        } else if (
          nextState.current_track &&
          nextState.current_track.id !== prevTrackId &&
          (nextState.status === "playing" || nextState.status === "loading")
        ) {
          globalError = "";
        }
        mobileAudio?.syncMetadata(nextState);
        if (nextState.current_track && nextState.current_track.id !== lastLyricsTrackId) {
          lastLyricsTrackId = nextState.current_track.id;
          void loadLyrics(nextState.current_track);
        }
      });
      if (disposed) {
        uPlayback();
        return;
      }
      unlisten = uPlayback;

      const uSabr = await tunifyApi.onSabrRequired((payload) => {
        void runSabrPlayback(payload.track, payload.proxy_base_url, payload.quality);
      });
      if (disposed) {
        uSabr();
        return;
      }
      unlistenSabr = uSabr;

      const uLevel = await tunifyApi.onAudioLevel((lvl) => {
        if (activeTab === "deck" && !document.hidden) {
          audioLevel = lvl;
        }
      });
      if (disposed) {
        uLevel();
        return;
      }
      unlistenAudioLevel = uLevel;

      const uSpotifyProgress = await tunifyApi.onSpotifyImportProgress((progress) => {
        if (progress.phase === "done") {
          spotifyImportProgress = null;
        } else {
          spotifyImportProgress = progress;
        }
      });
      if (disposed) {
        uSpotifyProgress();
        return;
      }
      unlistenSpotifyProgress = uSpotifyProgress;
    })();

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && contextMenu) {
        contextMenu = null;
        return;
      }
      const tag = (e.target as HTMLElement | null)?.tagName;
      const inField = tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT";

      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        searchOpen = true;
        return;
      }
      if (!inField && e.key === "/") {
        e.preventDefault();
        searchOpen = true;
        return;
      }
      if (searchOpen) return;

      if (!inField && e.code === "Space") {
        e.preventDefault();
        void tunifyApi.togglePlayPause().then((s) => (playback = s));
      } else if (!inField && e.key === "ArrowRight" && playback.duration_secs > 0) {
        e.preventDefault();
        void tunifyApi
          .seekTo(Math.min(playback.duration_secs, playback.position_secs + 5))
          .then((s) => (playback = s));
      } else if (!inField && e.key === "ArrowLeft" && playback.duration_secs > 0) {
        e.preventDefault();
        void tunifyApi
          .seekTo(Math.max(0, playback.position_secs - 5))
          .then((s) => (playback = s));
      } else if (!inField && e.key.toLowerCase() === "l") {
        e.preventDefault();
        if (activeTab !== "deck") {
          activeTab = "deck";
          deckLyricsOpen = true;
        } else {
          deckLyricsOpen = !deckLyricsOpen;
        }
      } else if (!inField && e.key.toLowerCase() === "m") {
        e.preventDefault();
        const nextVol = playback.volume > 0.01 ? 0 : 0.85;
        void tunifyApi.setVolume(nextVol).then((s) => (playback = s));
      } else if (!inField && e.key.toLowerCase() === "s") {
        e.preventDefault();
        void handleToggleShuffle();
      } else if (!inField && e.key.toLowerCase() === "r") {
        e.preventDefault();
        void handleCycleRepeat();
      } else if (!inField && e.key === "ArrowUp") {
        e.preventDefault();
        const nextVol = Math.min(1, Math.round((playback.volume + 0.05) * 100) / 100);
        void tunifyApi.setVolume(nextVol).then((s) => (playback = s));
      } else if (!inField && e.key === "ArrowDown") {
        e.preventDefault();
        const nextVol = Math.max(0, Math.round((playback.volume - 0.05) * 100) / 100);
        void tunifyApi.setVolume(nextVol).then((s) => (playback = s));
      }
    };

    const onContextMenu = (e: MouseEvent) => {
      const target = e.target as HTMLElement | null;
      const tag = target?.tagName;
      if (tag === "INPUT" || tag === "TEXTAREA" || target?.isContentEditable) return;
      e.preventDefault();
      if (isTouchLayout()) return;
      contextMenu = { kind: "surface", x: e.clientX, y: e.clientY };
    };

    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("contextmenu", onContextMenu);

    return () => {
      disposed = true;
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("contextmenu", onContextMenu);
      if (isWebRuntime) {
        window.removeEventListener("tunify:web-update", onWebUpdate);
      }
      unregisterBack?.();
      unlisten?.();
      unlistenSabr?.();
      unlistenAudioLevel?.();
      unlistenSpotifyProgress?.();
      mobileAudio?.destroy();
      mobileAudio = null;
      if (searchDebounceTimer) clearTimeout(searchDebounceTimer);
      if (suggestDebounceTimer) clearTimeout(suggestDebounceTimer);
      if (prefetchTimer) clearTimeout(prefetchTimer);
      if (toastTimer) clearTimeout(toastTimer);
      if (updateTimer) clearInterval(updateTimer);
    };
  });

  async function refreshLibrary() {
    const [liked, pls, hist] = await Promise.all([
      tunifyApi.listLikedTracks(),
      tunifyApi.listPlaylists(),
      tunifyApi.listHistory(30),
    ]);
    likedTracks = liked;
    playlists = pls;
    historyTracks = hist;
    if (selectedPlaylist) {
      try {
        selectedPlaylist = await tunifyApi.getPlaylistDetail(selectedPlaylist.playlist.id);
      } catch {
        selectedPlaylist = null;
      }
    }
  }

  function scheduleNextPrefetch(state: PlaybackState) {
    if (prefetchTimer) clearTimeout(prefetchTimer);
    if (state.incognito || !cachedProxyUrl || state.queue_index === undefined) return;
    const nextTrack = state.queue[state.queue_index + 1];
    if (!nextTrack || nextTrack.id === state.current_track?.id) return;
    prefetchTimer = setTimeout(() => {
      void prefetchSabrTrack(cachedProxyUrl, nextTrack.id, settings.preferred_audio_quality);
    }, 150);
  }

  async function runSabrPlayback(track: Track, proxyBaseUrl: string, quality: AudioQuality) {
    cachedProxyUrl = proxyBaseUrl;
    const seq = ++sabrSequence;
    try {
      const meta = await downloadAndIngestSabrTrack(proxyBaseUrl, track.id, quality);
      if (seq !== sabrSequence) return;
      playback = await tunifyApi.commitIngestedTrack(
        track,
        meta.codec,
        meta.bitrate_kbps,
        meta.source_host,
      );
      scheduleNextPrefetch(playback);
      if (!playback.incognito) {
        void tunifyApi
          .listHistory(30)
          .then((rows) => {
            historyTracks = rows;
          })
          .catch(() => {});
      }
    } catch (e) {
      if (e instanceof DOMException && e.name === "AbortError") return;
      if (seq !== sabrSequence) return;
      const fallback = getTunifyTransport().fallbackPlayTrack;
      if (fallback) {
        try {
          const nextState = await fallback(track);
          if (seq !== sabrSequence) return;
          if (nextState) {
            playback = nextState;
            globalError = "";
            if (!nextState.incognito) {
              historyTracks = await tunifyApi.listHistory(30);
            }
            return;
          }
        } catch (fbErr) {
          const fbMsg = fbErr instanceof Error ? fbErr.message : String(fbErr);
          globalError = fbMsg;
          try {
            playback = await tunifyApi.reportPlaybackError(track.id, fbMsg);
          } catch {
            // ignore secondary reporting failure
          }
          return;
        }
      }
      const msg = e instanceof Error ? e.message : String(e);
      globalError = msg;
      try {
        playback = await tunifyApi.reportPlaybackError(track.id, msg);
      } catch {
        // ignore secondary reporting failure
      }
    }
  }

  function applyDispatch(dispatch: PlaybackDispatch, fallbackTrack?: Track) {
    cachedProxyUrl = dispatch.proxy_base_url;
    playback = dispatch.state;
    mobileAudio?.syncMetadata(dispatch.state);
    const track = dispatch.state.current_track ?? fallbackTrack;
    if (dispatch.needs_sabr && track) {
      void runSabrPlayback(track, dispatch.proxy_base_url, dispatch.quality);
    } else if (!dispatch.needs_sabr) {
      sabrSequence++;
      scheduleNextPrefetch(dispatch.state);
    }
  }

  async function runSearch() {
    const q = searchQuery.trim();
    if (!q) return;
    const cacheKey = q.toLowerCase();
    const cached = clientSearchCache.get(cacheKey);
    if (cached) {
      searchResults = cached;
      searchLoading = false;
      return;
    }
    const seq = ++searchRequestSeq;
    searchLoading = true;
    globalError = "";
    try {
      const rows = await tunifyApi.searchMusic(q);
      clientSearchCache.set(cacheKey, rows);
      if (clientSearchCache.size > 40) {
        const oldest = clientSearchCache.keys().next().value;
        if (oldest) clientSearchCache.delete(oldest);
      }
      if (seq === searchRequestSeq) searchResults = rows;
    } catch (e) {
      if (seq === searchRequestSeq) globalError = String(e);
    } finally {
      if (seq === searchRequestSeq) searchLoading = false;
    }
  }

  function handleSearchInput(nextVal: string) {
    searchQuery = nextVal;
    const q = nextVal.trim();
    if (suggestDebounceTimer) clearTimeout(suggestDebounceTimer);
    if (searchDebounceTimer) clearTimeout(searchDebounceTimer);

    if (!q) {
      suggestRequestSeq++;
      searchRequestSeq++;
      searchResults = [];
      searchSuggestions = { terms: [], tracks: [] };
      searchLoading = false;
      return;
    }

    if (q.length < 2) {
      suggestRequestSeq++;
      searchSuggestions = { terms: [], tracks: [] };
      return;
    }

    const cacheKey = q.toLowerCase();
    const cachedSuggest = clientSuggestCache.get(cacheKey);
    if (cachedSuggest) {
      searchSuggestions = cachedSuggest;
    } else {
      const suggestSeq = ++suggestRequestSeq;
      suggestDebounceTimer = setTimeout(async () => {
        try {
          const res = await tunifyApi.getSearchSuggestions(q);
          clientSuggestCache.set(cacheKey, res);
          if (clientSuggestCache.size > 60) {
            const oldest = clientSuggestCache.keys().next().value;
            if (oldest) clientSuggestCache.delete(oldest);
          }
          if (suggestSeq === suggestRequestSeq) searchSuggestions = res;
        } catch {
          // ignore transient errors
        }
      }, 55);
    }

    const cachedSearch = clientSearchCache.get(cacheKey);
    if (cachedSearch) {
      searchResults = cachedSearch;
      searchLoading = false;
    } else {
      searchDebounceTimer = setTimeout(() => {
        void runSearch();
      }, 100);
    }
  }

  let playActionSeq = 0;

  async function playFromList(tracks: Track[], index: number) {
    const target = tracks[index];
    if (!target) return;
    const uniqueTracks = dedupeTracks(tracks);
    const uniqueIndex = Math.max(
      0,
      uniqueTracks.findIndex((t) => t.id === target.id),
    );
    const seq = ++playActionSeq;
    globalError = "";
    playback = {
      ...playback,
      status: "loading",
      current_track: target,
      position_secs: 0,
      duration_secs: target.duration_secs,
      queue: uniqueTracks,
      queue_index: uniqueIndex,
      stream_info: undefined,
      error: undefined,
    };
    mobileAudio?.syncMetadata(playback);
    try {
      const dispatch = await tunifyApi.playTrack(target, uniqueTracks, uniqueIndex);
      if (seq !== playActionSeq) return;
      applyDispatch(dispatch, target);
      if (!dispatch.needs_sabr && !dispatch.state.incognito) {
        void tunifyApi
          .listHistory(30)
          .then((rows) => {
            historyTracks = rows;
          })
          .catch(() => {});
      }
    } catch (e) {
      if (seq === playActionSeq) globalError = String(e);
    }
  }

  async function playShuffledList(tracks: Track[]) {
    if (tracks.length === 0) return;
    const shuffled = [...tracks];
    for (let i = shuffled.length - 1; i > 0; i--) {
      const j = Math.floor(Math.random() * (i + 1));
      [shuffled[i], shuffled[j]] = [shuffled[j], shuffled[i]];
    }
    await playFromList(shuffled, 0);
  }

  async function handleStartRadio(track: Track) {
    globalError = "";
    try {
      const radioTracks = await tunifyApi.getTrackRadio(track.id);
      if (playback.current_track?.id === track.id) {
        playback = await tunifyApi.replaceQueuePreservingCurrent(track, radioTracks);
        deckSource = "queue";
        scheduleNextPrefetch(playback);
        return;
      }
      const fullQueue = [track, ...radioTracks.filter((t) => t.id !== track.id)];
      const dispatch = await tunifyApi.playTrack(track, fullQueue, 0);
      deckSource = "queue";
      applyDispatch(dispatch, track);
    } catch (e) {
      globalError = String(e);
    }
  }

  async function handlePreviousTrack() {
    getTunifyTransport().triggerHaptic?.("light");
    const seq = ++playActionSeq;
    globalError = "";
    if (
      playback.queue_index !== undefined &&
      playback.queue_index > 0 &&
      playback.position_secs < 4
    ) {
      const prevIdx = playback.queue_index - 1;
      const prevTrack = playback.queue[prevIdx];
      if (prevTrack) {
        playback = {
          ...playback,
          status: "loading",
          current_track: prevTrack,
          position_secs: 0,
          duration_secs: prevTrack.duration_secs,
          queue_index: prevIdx,
          stream_info: undefined,
          error: undefined,
        };
        mobileAudio?.syncMetadata(playback);
      }
    }
    try {
      const dispatch = await tunifyApi.previousTrack();
      if (seq === playActionSeq) applyDispatch(dispatch);
    } catch (e) {
      if (seq === playActionSeq) globalError = String(e);
    }
  }

  async function handleNextTrack() {
    getTunifyTransport().triggerHaptic?.("light");
    const seq = ++playActionSeq;
    globalError = "";
    if (
      playback.queue_index !== undefined &&
      playback.queue_index + 1 < playback.queue.length
    ) {
      const nextIdx = playback.queue_index + 1;
      const nextTrack = playback.queue[nextIdx];
      if (nextTrack) {
        playback = {
          ...playback,
          status: "loading",
          current_track: nextTrack,
          position_secs: 0,
          duration_secs: nextTrack.duration_secs,
          queue_index: nextIdx,
          stream_info: undefined,
          error: undefined,
        };
        mobileAudio?.syncMetadata(playback);
      }
    }
    try {
      const dispatch = await tunifyApi.nextTrack();
      if (seq === playActionSeq) applyDispatch(dispatch);
    } catch (e) {
      if (seq === playActionSeq) globalError = String(e);
    }
  }

  async function handleToggleIncognito() {
    const next = !playback.incognito;
    if (next) {
      if (prefetchTimer) {
        clearTimeout(prefetchTimer);
        prefetchTimer = null;
      }
      cancelSabrPrefetch();
    }
    globalError = "";
    try {
      playback = await tunifyApi.setIncognitoMode(next);
    } catch (e) {
      globalError = String(e);
    }
  }

  async function handleToggleLike(track: Track) {
    getTunifyTransport().triggerHaptic?.("selection");
    const seq = ++likeSeq;
    // Optimistic UI toggle for instant feedback
    const wasLiked = likedIds.has(track.id);
    if (wasLiked) {
      likedTracks = likedTracks.filter((t) => t.id !== track.id);
    } else {
      likedTracks = [track, ...likedTracks];
    }
    try {
      await tunifyApi.toggleLike(track);
      const fresh = await tunifyApi.listLikedTracks();
      if (seq !== likeSeq) return;
      likedTracks = fresh;
      showToast(wasLiked ? "Removed from Liked" : "Added to Liked", {
        actionLabel: "Undo",
        onAction: () => void handleToggleLike(track),
      });
    } catch (e) {
      if (seq !== likeSeq) return;
      const fresh = await tunifyApi.listLikedTracks().catch(() => null);
      if (seq === likeSeq && fresh) likedTracks = fresh;
      globalError = String(e);
    }
  }

  async function handleTogglePlayPause() {
    getTunifyTransport().triggerHaptic?.("medium");
    if (playback.status === "stopped" && !playback.current_track && deckTracks.length > 0) {
      await playFromList(deckTracks, 0);
      return;
    }
    const prevStatus = playback.status;
    if (playback.status === "playing") {
      playback = { ...playback, status: "paused" };
    } else if (playback.status === "paused") {
      playback = { ...playback, status: "playing" };
    }
    try {
      playback = await tunifyApi.togglePlayPause();
    } catch (e) {
      playback = { ...playback, status: prevStatus };
      globalError = String(e);
    }
  }

  async function handleToggleShuffle() {
    getTunifyTransport().triggerHaptic?.("selection");
    const prev = playback.shuffle;
    playback = { ...playback, shuffle: !prev };
    try {
      playback = await tunifyApi.toggleShuffle();
    } catch (e) {
      playback = { ...playback, shuffle: prev };
      globalError = String(e);
    }
  }

  async function handleCycleRepeat() {
    getTunifyTransport().triggerHaptic?.("selection");
    const prev = playback.repeat;
    const order: PlaybackState["repeat"][] = ["off", "all", "one"];
    const next = order[(order.indexOf(prev) + 1) % order.length];
    playback = { ...playback, repeat: next };
    try {
      playback = await tunifyApi.cycleRepeat();
    } catch (e) {
      playback = { ...playback, repeat: prev };
      globalError = String(e);
    }
  }

  async function handleEnqueueTrack(track: Track, playNext: boolean) {
    getTunifyTransport().triggerHaptic?.("selection");
    try {
      playback = await tunifyApi.enqueueTrack(track, playNext);
      showToast(playNext ? "Playing next in queue" : "Added to queue");
    } catch (e) {
      globalError = String(e);
    }
  }

  async function handleAddToPlaylist(playlistId: string, track: Track) {
    getTunifyTransport().triggerHaptic?.("selection");
    try {
      await tunifyApi.addTrackToPlaylist(playlistId, track);
      await refreshLibrary();
      const plName = playlists.find((p) => p.id === playlistId)?.name ?? "playlist";
      showToast(`Added to ${plName}`);
    } catch (e) {
      globalError = String(e);
    }
  }

  async function handleRemovePlaylistTrack(playlistId: string, pos: number) {
    const removed =
      selectedPlaylist?.playlist.id === playlistId
        ? selectedPlaylist.tracks[pos]
        : undefined;
    try {
      await tunifyApi.removeTrackFromPlaylist(playlistId, pos);
      await refreshLibrary();
      showToast("Removed from playlist", {
        actionLabel: removed ? "Undo" : undefined,
        onAction: removed
          ? () => {
              void tunifyApi
                .addTrackToPlaylist(playlistId, removed)
                .then(refreshLibrary)
                .catch((err) => (globalError = String(err)));
            }
          : undefined,
      });
    } catch (e) {
      globalError = String(e);
    }
  }

  async function handleRemoveFromQueue(index: number) {
    const removed = playback.queue[index];
    getTunifyTransport().triggerHaptic?.("selection");
    try {
      playback = await tunifyApi.removeFromQueue(index);
      showToast("Removed from queue", {
        actionLabel: removed ? "Undo" : undefined,
        onAction: removed
          ? () => {
              void tunifyApi
                .enqueueTrack(removed, false)
                .then((s) => (playback = s))
                .catch((err) => (globalError = String(err)));
            }
          : undefined,
      });
    } catch (e) {
      globalError = String(e);
    }
  }

  async function handleMoveQueueItem(fromIndex: number, toIndex: number) {
    getTunifyTransport().triggerHaptic?.("selection");
    try {
      playback = await tunifyApi.moveQueueItem(fromIndex, toIndex);
    } catch (e) {
      globalError = String(e);
    }
  }

  async function handleClearQueue() {
    const snapshotQueue = [...playback.queue];
    getTunifyTransport().triggerHaptic?.("medium");
    try {
      playback = await tunifyApi.clearQueue();
      showToast("Queue cleared", {
        actionLabel: snapshotQueue.length > 0 ? "Undo" : undefined,
        onAction:
          snapshotQueue.length > 0
            ? () => {
                void (async () => {
                  for (const t of snapshotQueue) {
                    playback = await tunifyApi.enqueueTrack(t, false);
                  }
                })().catch((err) => (globalError = String(err)));
              }
            : undefined,
      });
    } catch (e) {
      globalError = String(e);
    }
  }

  async function handleSaveQueueAsPlaylist(name: string) {
    const trimmed = name.trim();
    if (!trimmed || playback.queue.length === 0) return;
    libraryBusy = true;
    try {
      const created = await tunifyApi.createPlaylist(trimmed, "Saved from active queue");
      for (const t of playback.queue) {
        await tunifyApi.addTrackToPlaylist(created.id, t);
      }
      await refreshLibrary();
      getTunifyTransport().triggerHaptic?.("medium");
      showToast(`Saved ${playback.queue.length} tracks to ${created.name}`);
    } catch (e) {
      globalError = String(e);
    } finally {
      libraryBusy = false;
    }
  }

  function handleMiniTouchStart(e: TouchEvent) {
    if (!isTouchLayout() || activeTab === "deck" || e.touches.length !== 1) return;
    const t = e.touches[0];
    miniTouchStart = { x: t.clientX, y: t.clientY, active: true };
    miniDragX = 0;
  }

  function handleMiniTouchMove(e: TouchEvent) {
    if (!miniTouchStart.active || e.touches.length !== 1) return;
    const t = e.touches[0];
    const dx = t.clientX - miniTouchStart.x;
    const dy = t.clientY - miniTouchStart.y;
    if (Math.abs(dx) > Math.abs(dy) && Math.abs(dx) > 8) {
      if (e.cancelable) e.preventDefault();
      miniDragX = Math.max(-140, Math.min(140, dx));
    }
  }

  $effect(() => {
    const el = consoleEl;
    if (!el) return;
    const onTouchMove = (e: TouchEvent) => handleMiniTouchMove(e);
    el.addEventListener("touchmove", onTouchMove, { passive: false });
    return () => {
      el.removeEventListener("touchmove", onTouchMove);
    };
  });

  function handleMiniTouchEnd(e: TouchEvent) {
    if (!miniTouchStart.active) return;
    miniTouchStart.active = false;
    const touch = e.changedTouches[0];
    const dx = touch ? touch.clientX - miniTouchStart.x : miniDragX;
    const dy = touch ? touch.clientY - miniTouchStart.y : 0;
    miniDragX = 0;
    if (Math.abs(dx) > 74 || dy > 44) {
      miniDismissed = true;
      getTunifyTransport().triggerHaptic?.("light");
      showToast("Mini-player hidden · Audio still playing");
    }
  }

  async function handleCreatePlaylist(name: string) {
    if (!name.trim()) return;
    libraryBusy = true;
    try {
      const created = await tunifyApi.createPlaylist(name.trim());
      playlists = await tunifyApi.listPlaylists();
      selectedPlaylist = await tunifyApi.getPlaylistDetail(created.id);
      crateFilter = "playlists";
    } catch (e) {
      globalError = String(e);
    } finally {
      libraryBusy = false;
    }
  }

  function isSpotifyPlaylistInput(raw: string): boolean {
    const trimmed = raw.trim().toLowerCase();
    return (
      trimmed.startsWith("spotify:playlist:") ||
      trimmed.startsWith("spotify:album:") ||
      trimmed.startsWith("spotify:track:") ||
      trimmed.startsWith("spotify:artist:") ||
      trimmed.includes("open.spotify.com/") ||
      trimmed.includes("play.spotify.com/") ||
      trimmed.includes("spotify.link/") ||
      trimmed.includes("spoti.fi/")
    );
  }

  async function handleImportPlaylist(urlOrId: string): Promise<boolean> {
    const trimmed = urlOrId.trim();
    if (!trimmed) return false;
    libraryBusy = true;
    spotifyImportProgress = null;
    globalError = "";
    try {
      if (isSpotifyPlaylistInput(trimmed)) {
        const result = await tunifyApi.importSpotifyPlaylist(trimmed);
        playlists = await tunifyApi.listPlaylists();
        selectedPlaylist = result.detail;
        crateFilter = "playlists";
        spotifyImportReport = result;
        const lowNote =
          result.low_confidence_count && result.low_confidence_count > 0
            ? ` · ${result.low_confidence_count} low-confidence`
            : "";
        showToast(
          `Imported ${result.matched_count}/${result.source_total} Spotify tracks${lowNote}`,
        );
      } else {
        const detail = await tunifyApi.importYoutubePlaylist(trimmed);
        playlists = await tunifyApi.listPlaylists();
        selectedPlaylist = detail;
        crateFilter = "playlists";
        spotifyImportReport = null;
      }
      return true;
    } catch (e) {
      globalError = String(e);
      return false;
    } finally {
      libraryBusy = false;
      spotifyImportProgress = null;
    }
  }

  async function handleImportSpotifyCsv(csvContent: string, playlistName?: string): Promise<boolean> {
    if (!csvContent.trim()) return false;
    libraryBusy = true;
    spotifyImportProgress = null;
    globalError = "";
    try {
      const result = await tunifyApi.importSpotifyCsv(csvContent, playlistName);
      playlists = await tunifyApi.listPlaylists();
      selectedPlaylist = result.detail;
      crateFilter = "playlists";
      spotifyImportReport = result;
      showToast(`Imported ${result.matched_count}/${result.source_total} tracks from CSV`);
      return true;
    } catch (e) {
      globalError = String(e);
      return false;
    } finally {
      libraryBusy = false;
      spotifyImportProgress = null;
    }
  }

  async function handleSyncSpotifyPlaylist(playlistId: string): Promise<void> {
    if (!playlistId) return;
    libraryBusy = true;
    spotifyImportProgress = null;
    globalError = "";
    try {
      const result = await tunifyApi.syncSpotifyPlaylist(playlistId);
      playlists = await tunifyApi.listPlaylists();
      selectedPlaylist = result.detail;
      spotifyImportReport = result;
      showToast(`Synced ${result.matched_count}/${result.source_total} Spotify tracks`);
    } catch (e) {
      globalError = String(e);
    } finally {
      libraryBusy = false;
      spotifyImportProgress = null;
    }
  }

  async function handleReplacePlaylistTrack(
    playlistId: string,
    position: number,
    track: Track,
  ): Promise<boolean> {
    globalError = "";
    try {
      const updated = await tunifyApi.replacePlaylistTrack(playlistId, position, track);
      if (selectedPlaylist?.playlist.id === playlistId) {
        selectedPlaylist = updated;
      }
      if (spotifyImportReport && spotifyImportReport.detail.playlist.id === playlistId) {
        const nextMatches = (spotifyImportReport.matches ?? []).map((m) => {
          if (m.position !== position) return m;
          const prevTrack = m.matched_track;
          const nextAlts = [
            prevTrack,
            ...(m.alternatives ?? []).filter((a) => a.id !== track.id && a.id !== prevTrack.id),
          ].slice(0, 4);
          return {
            ...m,
            matched_track: track,
            confidence: "high" as const,
            alternatives: nextAlts,
          };
        });
        const lowConfidenceCount = nextMatches.filter((m) => m.confidence === "low").length;
        spotifyImportReport = {
          ...spotifyImportReport,
          detail: updated,
          matches: nextMatches,
          low_confidence_count: lowConfidenceCount,
        };
      }
      playlists = await tunifyApi.listPlaylists();
      showToast(`Swapped track to "${track.title}"`);
      return true;
    } catch (e) {
      globalError = String(e);
      return false;
    }
  }

  async function handleAddSkippedSpotifyTrack(
    playlistId: string,
    track: Track,
    sourceTitle: string,
  ): Promise<boolean> {
    globalError = "";
    try {
      await tunifyApi.addTrackToPlaylist(playlistId, track);
      const updated = await tunifyApi.getPlaylistDetail(playlistId);
      if (selectedPlaylist?.playlist.id === playlistId) {
        selectedPlaylist = updated;
      }
      playlists = await tunifyApi.listPlaylists();
      if (spotifyImportReport && spotifyImportReport.detail.playlist.id === playlistId) {
        const remainingItems = (spotifyImportReport.skipped_items ?? []).filter(
          (item) => item.title !== sourceTitle,
        );
        const remainingLabels = spotifyImportReport.skipped_tracks.filter(
          (lbl) => !lbl.startsWith(sourceTitle),
        );
        spotifyImportReport = {
          ...spotifyImportReport,
          detail: updated,
          matched_count: updated.tracks.length,
          skipped_items: remainingItems,
          skipped_tracks: remainingLabels,
        };
      }
      showToast(`Added "${track.title}" to playlist`);
      return true;
    } catch (e) {
      globalError = String(e);
      return false;
    }
  }

  async function loadLyrics(track: Track) {
    lyricsLoading = true;
    try {
      lyrics = await tunifyApi.fetchLyrics(track);
    } catch {
      lyrics = { track_id: track.id, synced_lines: [], source: "none" };
    } finally {
      lyricsLoading = false;
    }
  }

  async function refreshInspector() {
    inspectorError = "";
    try {
      snapshot = await tunifyApi.getTransparencySnapshot();
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      inspectorError = msg;
      globalError = msg;
    }
  }

  function openInspector() {
    if (activeTab === "inspector") {
      activeTab = "deck";
      return;
    }
    activeTab = "inspector";
    refreshInspector();
  }

  function openTrackContext(
    track: Track,
    list: Track[] | undefined,
    index: number | undefined,
    x: number,
    y: number,
  ) {
    contextMenu = { kind: "track", track, list, index, x, y };
  }

  const isDesktopWindow = getTunifyTransport().kind === "tauri";

  function triggerWindowAction(action: "minimize" | "toggleMaximize" | "close") {
    void getTunifyTransport().windowAction?.(action);
  }
</script>

<div
  class="studio-shell"
  style={bannerOffsetPx > 0 ? `--banner-offset: ${bannerOffsetPx}px;` : undefined}
>
  <header class="studio-bar" data-tauri-drag-region>
    <button
      type="button"
      class="brand-pill"
      onclick={() => (activeTab = "deck")}
      aria-label="Tunify Deck"
    >
      <span class="mini-disc" class:spinning={playback.status === "playing"}>
        <Disc3 size={16} color="#eb3223" />
      </span>
      <span class="wordmark">tunify</span>
    </button>

    <nav class="studio-nav hide-sm" aria-label="Primary views">
      <button class:active={activeTab === "deck"} onclick={() => (activeTab = "deck")}>
        Deck
      </button>
      <button class:active={activeTab === "library"} onclick={() => (activeTab = "library")}>
        Library
      </button>
      {#if settings.ai_enabled}
        <button class:active={activeTab === "ai"} onclick={() => (activeTab = "ai")}>
          <Sparkles size={13} />
          AI Studio
        </button>
      {/if}
    </nav>

    <div class="bar-right">
      <button
        type="button"
        class="incog-toggle"
        class:active={playback.incognito}
        onclick={handleToggleIncognito}
        aria-pressed={playback.incognito}
        aria-label={playback.incognito ? "Disable Incognito mode" : "Enable Incognito mode"}
        data-tip={playback.incognito
          ? "Incognito active · History & disk cache paused"
          : "Incognito mode · Pause history & disk cache"}
      >
        <VenetianMask size={14} />
        {#if playback.incognito}
          <span class="incog-label mono">INCOGNITO</span>
        {/if}
      </button>

      <button
        type="button"
        class="search-trigger"
        onclick={() => (searchOpen = true)}
      >
        <Search size={14} />
        <span>Search</span>
        <span class="kbd-hint mono hide-sm">/</span>
      </button>

      <button
        type="button"
        class="icon-nav hide-sm"
        class:active={activeTab === "settings"}
        onclick={() => (activeTab = "settings")}
        data-tip="Settings"
        aria-label="Settings"
      >
        <Settings size={15} />
      </button>

      {#if isDesktopWindow}
        <span class="win-sep hide-sm" aria-hidden="true"></span>

        <div class="win-controls hide-sm">
          <button
            type="button"
            class="win-btn"
            onclick={() => triggerWindowAction("minimize")}
            aria-label="Minimize window"
          >
            <Minus size={13} />
          </button>
          <button
            type="button"
            class="win-btn"
            onclick={() => triggerWindowAction("toggleMaximize")}
            aria-label="Toggle maximize window"
          >
            <Square size={11} />
          </button>
          <button
            type="button"
            class="win-btn win-close"
            onclick={() => triggerWindowAction("close")}
            aria-label="Close window"
          >
            <X size={13} />
          </button>
        </div>
      {/if}
    </div>
  </header>

  {#if globalError}
    <div class="banner-wrap" bind:clientHeight={bannerHeight}>
      <div class="banner-err" role="alert" aria-live="assertive">
        <span class="banner-icon" aria-hidden="true">
          <AlertTriangle size={14} />
        </span>
        <span class="banner-msg">{globalError}</span>
        {#if isWebRuntime}
          <a class="banner-dl-link" href="/#download">
            <Download size={12} />
            <span>Get App</span>
          </a>
        {/if}
        <button
          type="button"
          class="notice-close"
          onclick={() => (globalError = "")}
          aria-label="Dismiss error"
        >
          <X size={14} />
        </button>
      </div>
    </div>
  {:else if isWebRuntime && webAppNoticeOpen}
    <div class="banner-wrap" bind:clientHeight={bannerHeight}>
      <div class="banner-notice" role="status">
        <span class="banner-icon info" aria-hidden="true">
          <Info size={14} />
        </span>
        <span class="notice-text">
          Web preview uses YouTube embed limits. Download the Tunify app for unlimited plays &amp; offline cache.
        </span>
        <a class="banner-dl-link" href="/#download">
          <Download size={12} />
          <span>Download App</span>
        </a>
        <button
          type="button"
          class="notice-close"
          onclick={dismissWebNotice}
          aria-label="Dismiss web app notice"
        >
          <X size={13} />
        </button>
      </div>
    </div>
  {/if}

  {#snippet deckStage()}
    <TurntableStage
      {playback}
      {audioLevel}
      source={deckSource}
      sourceTracks={deckTracks}
      {likedIds}
      {playlists}
      selectedPlaylistId={selectedPlaylist?.playlist.id}
      {lyrics}
      lyricsOpen={deckLyricsOpen}
      {lyricsLoading}
      aiEnabled={settings.ai_enabled}
      {libraryBusy}
      {sleepLabel}
      sleepActive={sleepTimer.kind !== "off"}
      onSelectSource={(s) => {
        getTunifyTransport().triggerHaptic?.("selection");
        deckSource = s;
      }}
      onSelectPlaylist={async (pid) => {
        try {
          selectedPlaylist = await tunifyApi.getPlaylistDetail(pid);
        } catch (e) {
          globalError = String(e);
        }
      }}
      onOpenLibrary={() => {
        crateFilter = "playlists";
        activeTab = "library";
      }}
      onPlayFromList={playFromList}
      onTogglePlayPause={handleTogglePlayPause}
      onPrevious={handlePreviousTrack}
      onNext={handleNextTrack}
      onToggleShuffle={handleToggleShuffle}
      onCycleRepeat={handleCycleRepeat}
      onSeek={(secs: number) => tunifyApi.seekTo(secs).then((s) => (playback = s))}
      onEnqueue={handleEnqueueTrack}
      onRemoveQueueItem={handleRemoveFromQueue}
      onMoveQueueItem={handleMoveQueueItem}
      onClearQueue={handleClearQueue}
      onSaveQueueAsPlaylist={handleSaveQueueAsPlaylist}
      onToggleLike={handleToggleLike}
      onStartRadio={handleStartRadio}
      onAddToPlaylist={handleAddToPlaylist}
      onToggleLyrics={() => {
        getTunifyTransport().triggerHaptic?.("selection");
        deckLyricsOpen = !deckLyricsOpen;
      }}
      onSelectSleepTimer={setSleepTimer}
      onContextTrack={openTrackContext}
    />
  {/snippet}

  <main class="stage-viewport">
    {#if activeTab === "deck"}
      {@render deckStage()}
    {:else if activeTab === "library"}
      <CrateShelf
        filter={crateFilter}
        tracks={crateTracks}
        activeTrackId={playback.current_track?.id}
        {likedIds}
        {playlists}
        {selectedPlaylist}
        {libraryBusy}
        {spotifyImportReport}
        {spotifyImportProgress}
        onChangeFilter={(f) => (crateFilter = f)}
        onSelectPlaylist={async (pid) => {
          try {
            selectedPlaylist = await tunifyApi.getPlaylistDetail(pid);
          } catch (e) {
            globalError = String(e);
          }
        }}
        onCreatePlaylist={handleCreatePlaylist}
        onImportPlaylist={handleImportPlaylist}
        onImportSpotifyCsv={handleImportSpotifyCsv}
        onSyncSpotifyPlaylist={handleSyncSpotifyPlaylist}
        onReplacePlaylistTrack={handleReplacePlaylistTrack}
        onAddSkippedSpotifyTrack={handleAddSkippedSpotifyTrack}
        onSearchMatchCandidates={(q) => tunifyApi.searchMusic(q)}
        onDismissSpotifyReport={() => (spotifyImportReport = null)}
        onDeletePlaylist={async (pid) => {
          try {
            await tunifyApi.deletePlaylist(pid);
            if (selectedPlaylist?.playlist.id === pid) selectedPlaylist = null;
            await refreshLibrary();
            showToast("Playlist deleted");
          } catch (e) {
            globalError = String(e);
          }
        }}
        onRemovePlaylistTrack={handleRemovePlaylistTrack}
        onPlayFromList={playFromList}
        onShufflePlay={playShuffledList}
        onToggleLike={handleToggleLike}
        onStartRadio={handleStartRadio}
        onContextTrack={(t, list, idx, x, y) => openTrackContext(t, list, idx, x, y)}
      />
    {:else if activeTab === "ai" && settings.ai_enabled}
      <div class="panel-scroll">
        <div class="panel-container narrow">
          <AiStudioPanel
            {likedIds}
            modelName={settings.ai_model}
            onPlayList={playFromList}
            onEnqueue={(t, next) => tunifyApi.enqueueTrack(t, next).then((s) => (playback = s))}
            onToggleLike={handleToggleLike}
            onStartRadio={handleStartRadio}
            onPlaylistCreated={async () => {
              await refreshLibrary();
              showToast("Saved AI playlist to library");
            }}
            onBack={() => (activeTab = "deck")}
          />
        </div>
      </div>
    {:else if activeTab === "inspector"}
      <div class="panel-scroll">
        <div class="panel-container narrow">
          <InspectorPanel
            {snapshot}
            error={inspectorError}
            cacheMaxMb={settings.cache_max_mb}
            onRefresh={refreshInspector}
            onClearCache={async () => {
              await tunifyApi.clearAudioCache();
              await refreshInspector();
              showToast("Audio cache purged");
            }}
            onBack={() => (activeTab = "deck")}
          />
        </div>
      </div>
    {:else if activeTab === "settings"}
      <div class="panel-scroll">
        <div class="panel-container narrow">
          <SettingsPanel
            {settings}
            {deckTheme}
            {updateInfo}
            onUpdateChecked={(next) => (updateInfo = next)}
            onOpenUpdate={() => (updateDialogOpen = true)}
            onThemeChange={(next) => (deckTheme = next)}
            onSaved={(next) => {
              settings = next;
            }}
            onNotify={(msg) => showToast(msg)}
            onLibraryChanged={refreshLibrary}
            onFactoryReset={async (defaults, pb) => {
              sabrSequence++;
              settings = defaults;
              playback = pb;
              deckTheme = "paper";
              try {
                localStorage.removeItem(THEME_STORAGE_KEY);
                localStorage.removeItem(SKIPPED_UPDATE_KEY);
              } catch {
                // ignore storage failure
              }
              lyrics = undefined;
              lastLyricsTrackId = "";
              deckLyricsOpen = false;
              clientSearchCache.clear();
              clientSuggestCache.clear();
              searchResults = [];
              searchSuggestions = { terms: [], tracks: [] };
              await refreshLibrary();
            }}
            onBack={() => (activeTab = "deck")}
          />
        </div>
      </div>
    {:else}
      {@render deckStage()}
    {/if}
  </main>

  <footer
    bind:this={consoleEl}
    class="analog-console"
    class:deck-hidden-sm={activeTab === "deck"}
    class:mini-dismissed={miniDismissed && activeTab !== "deck"}
    style={miniDragX !== 0
      ? `transform: translateX(${miniDragX}px); opacity: ${Math.max(0.35, 1 - Math.abs(miniDragX) / 160)};`
      : undefined}
    ontouchstart={handleMiniTouchStart}
    ontouchend={handleMiniTouchEnd}
  >
    <div class="console-left">
      <button
        type="button"
        class="np-mini"
        aria-label="Open turntable deck"
        onclick={() => (activeTab = "deck")}
        oncontextmenu={(e) => {
          if (!playback.current_track) return;
          e.preventDefault();
          e.stopPropagation();
          openTrackContext(
            playback.current_track,
            playback.queue,
            playback.queue_index,
            e.clientX,
            e.clientY,
          );
        }}
      >
        {#if playback.current_track}
          <TrackArtwork
            trackId={playback.current_track.id}
            src={playback.current_track.thumbnail_url}
            alt={playback.current_track.title}
            size={42}
            rounded="5px"
          />
          <div class="np-text">
            <span class="np-title">{playback.current_track.title}</span>
            <span class="np-sub">
              {#if playback.status === "loading"}
                Buffering stream...
              {:else}
                {formatArtists(playback.current_track.artists)}
              {/if}
            </span>
          </div>
        {:else}
          <div class="np-text">
            <span class="np-title">Nothing playing</span>
          </div>
        {/if}
      </button>

      <div class="transport-cluster">
        <button
          type="button"
          class="t-btn hide-sm"
          class:t-active={playback.shuffle}
          onclick={handleToggleShuffle}
          aria-label={playback.shuffle ? "Disable shuffle" : "Enable shuffle"}
          aria-pressed={playback.shuffle}
          data-tip="Shuffle"
        >
          <Shuffle size={14} />
        </button>
        <button type="button" class="t-btn" onclick={handlePreviousTrack} aria-label="Previous">
          <SkipBack size={16} />
        </button>
        <button
          type="button"
          class="play-trigger"
          onclick={handleTogglePlayPause}
          aria-label="Play or pause"
        >
          {#if playback.status === "loading"}
            <Disc3 size={17} class="spin" />
          {:else if playback.status === "playing"}
            <Pause size={16} fill="currentColor" />
          {:else}
            <Play size={16} fill="currentColor" />
          {/if}
        </button>
        <button type="button" class="t-btn" onclick={handleNextTrack} aria-label="Next">
          <SkipForward size={16} />
        </button>
        <button
          type="button"
          class="t-btn hide-sm"
          class:t-active={playback.repeat !== "off"}
          onclick={handleCycleRepeat}
          aria-label={`Repeat mode: ${playback.repeat}`}
          aria-pressed={playback.repeat !== "off"}
          data-tip={`Repeat: ${playback.repeat}`}
        >
          {#if playback.repeat === "one"}
            <Repeat1 size={14} />
          {:else}
            <Repeat size={14} />
          {/if}
        </button>
      </div>
    </div>

    <div class="console-center">
      <WaveformScrubber
        trackId={playback.current_track?.id}
        positionSecs={playback.position_secs}
        durationSecs={playback.duration_secs}
        disabled={!playback.current_track}
        sponsorSegments={playback.stream_info?.sponsorblock_segments ?? []}
        onSeek={(secs) => tunifyApi.seekTo(secs).then((s) => (playback = s))}
      />
    </div>

    <div class="console-right">
      <div class="vol-wrap hide-sm">
        <Volume2 size={14} />
        <input
          type="range"
          class="tunify-slider vol-slider"
          aria-label="Volume"
          min="0"
          max="1"
          step="0.02"
          value={playback.volume}
          oninput={async (e) => {
            const v = Number((e.target as HTMLInputElement).value);
            playback = await tunifyApi.setVolume(v);
          }}
        />
      </div>

      <button
        type="button"
        class="power-dial"
        class:lit={playback.status === "playing"}
        class:active={activeTab === "inspector"}
        onclick={openInspector}
        data-tip="Signal Inspector"
        aria-label="Signal Inspector"
        aria-pressed={activeTab === "inspector"}
      >
        <Activity size={13} />
      </button>
    </div>
  </footer>

  {#if miniDismissed && activeTab !== "deck" && playback.current_track}
    <button
      type="button"
      class="mini-reopen-pill"
      onclick={() => {
        getTunifyTransport().triggerHaptic?.("selection");
        miniDismissed = false;
      }}
      aria-label="Restore mini-player"
    >
      <Disc3 size={14} class={playback.status === "playing" ? "spin" : ""} color="#eb3223" />
      <span class="reopen-label">{playback.current_track.title}</span>
    </button>
  {/if}

  {#if toast}
    <div
      class="studio-toast"
      class:above-mini={activeTab !== "deck" && !miniDismissed}
      role="status"
      aria-live="polite"
    >
      <span class="toast-msg">{toast.message}</span>
      {#if toast.actionLabel && toast.onAction}
        <button
          type="button"
          class="toast-action mono"
          onclick={() => {
            const fn = toast?.onAction;
            dismissToast();
            fn?.();
          }}
        >
          {toast.actionLabel}
        </button>
      {/if}
      <button
        type="button"
        class="toast-close"
        onclick={dismissToast}
        aria-label="Dismiss notification"
      >
        <X size={12} />
      </button>
    </div>
  {/if}

  <nav class="mobile-nav" aria-label="Mobile navigation">
    <button
      type="button"
      class="m-nav-btn"
      class:active={activeTab === "deck"}
      onclick={() => {
        getTunifyTransport().triggerHaptic?.("selection");
        activeTab = "deck";
      }}
    >
      <Disc3 size={18} />
      <span>Deck</span>
    </button>
    <button
      type="button"
      class="m-nav-btn"
      class:active={activeTab === "library"}
      onclick={() => {
        getTunifyTransport().triggerHaptic?.("selection");
        activeTab = "library";
      }}
    >
      <Library size={18} />
      <span>Library</span>
    </button>
    {#if settings.ai_enabled}
      <button
        type="button"
        class="m-nav-btn"
        class:active={activeTab === "ai"}
        onclick={() => {
          getTunifyTransport().triggerHaptic?.("selection");
          activeTab = "ai";
        }}
      >
        <Sparkles size={18} />
        <span>AI</span>
      </button>
    {/if}
    <button
      type="button"
      class="m-nav-btn"
      class:active={activeTab === "inspector"}
      onclick={() => {
        getTunifyTransport().triggerHaptic?.("selection");
        openInspector();
      }}
    >
      <Activity size={18} />
      <span>Signal</span>
    </button>
    <button
      type="button"
      class="m-nav-btn"
      class:active={activeTab === "settings"}
      onclick={() => {
        getTunifyTransport().triggerHaptic?.("selection");
        activeTab = "settings";
      }}
    >
      <Settings size={18} />
      <span>Settings</span>
    </button>
  </nav>

  <CommandSearch
    open={searchOpen}
    query={searchQuery}
    results={searchResults}
    suggestions={searchSuggestions}
    loading={searchLoading}
    activeTrackId={playback.current_track?.id}
    {likedIds}
    onClose={() => (searchOpen = false)}
    onQueryChange={handleSearchInput}
    onSubmit={runSearch}
    onPickTerm={(term) => {
      searchQuery = term;
      void runSearch();
    }}
    onPlayFromList={playFromList}
    onToggleLike={handleToggleLike}
    onContextTrack={(t, list, idx, x, y) => openTrackContext(t, list, idx, x, y)}
  />

  <ContextMenu
    menu={contextMenu}
    playbackStatus={playback.status}
    hasCurrentTrack={Boolean(playback.current_track)}
    {likedIds}
    {playlists}
    onClose={() => (contextMenu = null)}
    onPlayTrack={(t, list, idx) => {
      if (list && idx !== undefined) void playFromList(list, idx);
      else void playFromList([t], 0);
    }}
    onEnqueue={handleEnqueueTrack}
    onStartRadio={(t) => void handleStartRadio(t)}
    onToggleLike={(t) => void handleToggleLike(t)}
    onAddToPlaylist={(pid, t) => void handleAddToPlaylist(pid, t)}
    onTogglePlayPause={handleTogglePlayPause}
    onOpenSearch={() => (searchOpen = true)}
    onNavigate={(tab) => {
      if (tab === "inspector") {
        openInspector();
      } else if (tab === "lyrics") {
        activeTab = "deck";
        deckLyricsOpen = !deckLyricsOpen;
      } else {
        activeTab = tab;
      }
    }}
  />

  <UpdateDialog
    open={updateDialogOpen}
    info={updateInfo}
    onInstallingChange={(v) => (updateInstalling = v)}
    onClose={() => (updateDialogOpen = false)}
    onSkip={(version) => {
      try {
        localStorage.setItem(SKIPPED_UPDATE_KEY, version);
      } catch {
        // ignore storage failure
      }
    }}
  />

  <CustomTooltip />
</div>

<style>
  .studio-shell {
    position: relative;
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: 1fr var(--player-h);
    height: 100%;
    width: 100%;
    max-width: 100%;
    overflow: hidden;
    background: var(--deck-bg);
  }

  .mobile-nav {
    display: none;
  }

  .studio-bar {
    position: absolute;
    top: max(10px, env(safe-area-inset-top));
    left: max(14px, env(safe-area-inset-left));
    right: max(14px, env(safe-area-inset-right));
    height: 42px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    z-index: 30;
  }

  .brand-pill {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    height: 36px;
    padding: 0 14px 0 10px;
    border-radius: 999px;
    background: rgba(16, 17, 20, 0.84);
    backdrop-filter: blur(14px);
    border: 1px solid rgba(255, 255, 255, 0.08);
    box-shadow: 0 8px 22px rgba(0, 0, 0, 0.28);
  }

  .mini-disc {
    display: grid;
    place-items: center;
  }

  .mini-disc.spinning {
    animation: spin 4s linear infinite;
  }

  .wordmark {
    font-family: var(--font-display);
    font-size: 15px;
    font-weight: 700;
    letter-spacing: 0.04em;
    color: var(--deck-text);
  }

  .studio-nav {
    display: flex;
    align-items: center;
    gap: 2px;
    height: 36px;
    padding: 4px;
    border-radius: 999px;
    background: rgba(16, 17, 20, 0.84);
    backdrop-filter: blur(14px);
    border: 1px solid rgba(255, 255, 255, 0.08);
    box-shadow: 0 8px 22px rgba(0, 0, 0, 0.28);
  }

  .studio-nav button {
    height: 28px;
    padding: 0 12px;
    border-radius: 999px;
    font-size: 12px;
    font-weight: 500;
    color: var(--deck-muted);
    display: inline-flex;
    align-items: center;
    gap: 5px;
    transition: color 130ms ease, background-color 130ms ease;
  }

  .studio-nav button:hover {
    color: var(--deck-text);
    background: rgba(255, 255, 255, 0.06);
  }

  .studio-nav button.active {
    color: #ffffff;
    background: rgba(255, 255, 255, 0.14);
  }

  .bar-right {
    display: flex;
    align-items: center;
    gap: 6px;
    height: 36px;
    padding: 4px 6px 4px 4px;
    border-radius: 999px;
    background: rgba(16, 17, 20, 0.84);
    backdrop-filter: blur(14px);
    border: 1px solid rgba(255, 255, 255, 0.08);
    box-shadow: 0 8px 22px rgba(0, 0, 0, 0.28);
  }

  .search-trigger {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    height: 28px;
    padding: 0 11px;
    border-radius: 999px;
    color: var(--deck-text);
    font-size: 12px;
    transition: background-color 140ms ease, color 140ms ease;
  }

  .search-trigger:hover {
    background: rgba(255, 255, 255, 0.08);
    color: #ffffff;
  }

  .kbd-hint {
    font-size: 10px;
    padding: 1px 5px;
    border-radius: 4px;
    color: var(--deck-muted);
    background: rgba(255, 255, 255, 0.08);
  }

  .icon-nav {
    width: 28px;
    height: 28px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    color: var(--deck-muted);
    transition: color 130ms ease, background-color 130ms ease;
  }

  .icon-nav:hover,
  .icon-nav.active {
    color: #ffffff;
    background: rgba(255, 255, 255, 0.12);
  }

  .incog-toggle {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    height: 28px;
    min-width: 28px;
    padding: 0 7px;
    border-radius: 999px;
    color: var(--deck-muted);
    border: 1px solid transparent;
    transition:
      color 140ms ease,
      background-color 140ms ease,
      border-color 140ms ease,
      box-shadow 140ms ease;
  }

  .incog-toggle:hover {
    color: #ffffff;
    background: rgba(255, 255, 255, 0.08);
  }

  .incog-toggle.active {
    padding: 0 10px;
    color: #e9d5ff;
    background: rgba(139, 92, 246, 0.22);
    border-color: rgba(167, 139, 250, 0.45);
    box-shadow: 0 0 14px rgba(139, 92, 246, 0.22);
  }

  .incog-label {
    font-size: 10px;
    font-weight: 700;
    letter-spacing: 0.08em;
    line-height: 1;
  }

  .win-sep {
    width: 1px;
    height: 16px;
    background: rgba(255, 255, 255, 0.12);
    margin: 0 2px;
  }

  .win-controls {
    display: flex;
    align-items: center;
    gap: 2px;
  }

  .win-btn {
    width: 26px;
    height: 26px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    color: var(--deck-muted);
    transition: background-color 120ms ease, color 120ms ease;
  }

  .win-btn:hover {
    background: rgba(255, 255, 255, 0.1);
    color: #ffffff;
  }

  .win-btn.win-close:hover {
    background: var(--accent);
    color: #ffffff;
  }

  .banner-wrap {
    position: absolute;
    top: calc(56px + env(safe-area-inset-top, 0px));
    left: 50%;
    transform: translateX(-50%);
    width: min(720px, calc(100vw - 24px));
    z-index: 35;
    display: flex;
    justify-content: center;
    pointer-events: none;
  }

  .banner-err,
  .banner-notice {
    pointer-events: auto;
    width: fit-content;
    max-width: 100%;
    border-radius: 12px;
    backdrop-filter: blur(14px);
    padding: 7px 10px 7px 12px;
    display: flex;
    flex-wrap: wrap;
    gap: 8px 10px;
    align-items: center;
    font-size: 12px;
    line-height: 1.4;
    box-shadow: 0 12px 28px rgba(0, 0, 0, 0.48);
  }

  .banner-err {
    background: rgba(28, 13, 15, 0.96);
    border: 1px solid var(--danger-border);
    color: var(--danger-text);
  }

  .banner-notice {
    background: rgba(18, 20, 26, 0.96);
    border: 1px solid var(--info-border);
    color: var(--deck-text);
  }

  .banner-icon {
    flex-shrink: 0;
    display: grid;
    place-items: center;
    color: var(--danger);
  }

  .banner-icon.info {
    color: var(--info);
  }

  .banner-msg,
  .notice-text {
    flex: 1 1 200px;
    min-width: 0;
    word-break: break-word;
  }

  .banner-dl-link {
    flex-shrink: 0;
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 4px 10px;
    border-radius: 999px;
    background: var(--accent);
    color: #ffffff;
    font-size: 11px;
    font-weight: 600;
    text-decoration: none;
    transition: background-color 140ms ease;
  }

  .banner-dl-link:hover {
    background: var(--accent-hover);
  }

  .notice-close {
    flex-shrink: 0;
    width: 24px;
    height: 24px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    color: inherit;
    opacity: 0.72;
    transition: opacity 120ms ease, background-color 120ms ease;
  }

  .notice-close:hover {
    opacity: 1;
    background: rgba(255, 255, 255, 0.1);
  }

  .stage-viewport {
    grid-row: 1;
    min-width: 0;
    min-height: 0;
    overflow: hidden;
  }

  .panel-scroll {
    height: 100%;
    width: 100%;
    min-width: 0;
    overflow-y: auto;
    overflow-x: hidden;
    padding: calc(68px + var(--banner-offset, 0px)) 28px 26px;
  }

  .panel-container {
    width: 100%;
    min-width: 0;
    max-width: 1060px;
    margin: 0 auto;
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .panel-container.narrow {
    max-width: 780px;
  }

  /* Bottom Analog Console */
  .analog-console {
    grid-row: 2;
    min-width: 0;
    width: 100%;
    max-width: 100%;
    overflow: hidden;
    background: var(--deck-bg);
    border-top: 1px solid var(--deck-border);
    display: flex;
    align-items: center;
    gap: 20px;
    padding: 0 18px;
    z-index: 25;
  }

  .console-left {
    display: flex;
    align-items: center;
    gap: 16px;
    min-width: 0;
  }

  .np-mini {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 210px;
    min-width: 0;
    overflow: hidden;
    text-align: left;
  }

  .np-text {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-width: 0;
    overflow: hidden;
  }

  .np-title {
    font-size: 12.5px;
    font-weight: 600;
    color: var(--deck-text);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .np-sub {
    font-size: 11px;
    color: var(--deck-muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .transport-cluster {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-shrink: 0;
  }

  .t-btn {
    color: var(--deck-muted);
    width: 28px;
    height: 28px;
    border-radius: 50%;
    display: grid;
    place-items: center;
  }

  .t-btn:hover,
  .t-btn.t-active {
    color: var(--accent);
  }

  .play-trigger {
    width: 38px;
    height: 38px;
    border-radius: 50%;
    background: var(--accent);
    color: #ffffff;
    display: grid;
    place-items: center;
    box-shadow: 0 6px 18px rgba(235, 50, 35, 0.4);
    transition: transform 120ms ease, background-color 140ms ease;
  }

  .play-trigger:hover {
    transform: scale(1.06);
    background: var(--accent-hover);
  }

  .console-center {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
  }

  .console-right {
    display: flex;
    align-items: center;
    gap: 14px;
    flex-shrink: 0;
  }

  .vol-wrap {
    display: flex;
    align-items: center;
    gap: 7px;
    color: var(--deck-muted);
  }

  .vol-slider {
    width: 78px;
  }

  .power-dial {
    width: 34px;
    height: 34px;
    border-radius: 50%;
    background: radial-gradient(circle at 35% 30%, #23262e, #0a0b0d);
    border: 1px solid rgba(255, 255, 255, 0.14);
    color: var(--deck-muted);
    display: grid;
    place-items: center;
    box-shadow: inset 0 1px 2px rgba(255, 255, 255, 0.08);
    transition: color 200ms ease, border-color 200ms ease, box-shadow 200ms ease;
  }

  .power-dial.lit {
    color: var(--accent);
    border-color: rgba(235, 50, 35, 0.6);
    box-shadow:
      0 0 14px rgba(235, 50, 35, 0.35),
      inset 0 1px 2px rgba(255, 255, 255, 0.12);
  }

  .power-dial.active {
    color: #ffffff;
    border-color: var(--accent);
    background: radial-gradient(circle at 35% 30%, rgba(235, 50, 35, 0.42), #181014);
    box-shadow:
      0 0 16px rgba(235, 50, 35, 0.45),
      inset 0 1px 2px rgba(255, 255, 255, 0.16);
  }

  :global(.spin) {
    animation: spin 1s linear infinite;
  }

  @keyframes spin {
    from {
      transform: rotate(0deg);
    }
    to {
      transform: rotate(360deg);
    }
  }

  .mini-reopen-pill {
    display: none;
  }

  .studio-toast {
    position: fixed;
    left: 50%;
    bottom: calc(var(--player-h) + 14px);
    transform: translateX(-50%);
    z-index: 95;
    display: inline-flex;
    align-items: center;
    gap: 10px;
    max-width: min(460px, calc(100vw - 24px));
    padding: 8px 10px 8px 14px;
    border-radius: 999px;
    background: rgba(16, 17, 22, 0.96);
    backdrop-filter: blur(14px);
    border: 1px solid var(--deck-border-strong);
    box-shadow: 0 14px 32px rgba(0, 0, 0, 0.54);
    color: var(--deck-text);
    font-size: 12px;
    font-weight: 500;
    animation: toast-in 150ms cubic-bezier(0.22, 1, 0.36, 1);
  }

  .toast-msg {
    min-width: 0;
    line-height: 1.35;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }

  .toast-action {
    flex-shrink: 0;
    color: var(--accent);
    font-size: 11px;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    padding: 2px 7px;
    border-radius: 999px;
    background: var(--accent-soft);
  }

  .toast-close {
    flex-shrink: 0;
    width: 22px;
    height: 22px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    color: var(--deck-muted);
    transition: color 120ms ease, background-color 120ms ease;
  }

  .toast-close:hover {
    color: var(--deck-text);
    background: rgba(255, 255, 255, 0.1);
  }

  @keyframes toast-in {
    from {
      opacity: 0;
      transform: translate(-50%, 6px);
    }
    to {
      opacity: 1;
      transform: translate(-50%, 0);
    }
  }

  @media (max-width: 900px) {
    .studio-shell {
      grid-template-rows: 1fr auto auto;
    }

    .studio-bar {
      gap: 8px;
      min-width: 0;
    }

    .brand-pill {
      height: 36px;
      padding: 0 12px 0 9px;
      gap: 7px;
      flex-shrink: 0;
    }

    .wordmark {
      font-size: 14px;
    }

    .bar-right {
      padding: 4px;
      min-width: 0;
      flex-shrink: 1;
    }

    .incog-label {
      display: none;
    }

    .incog-toggle.active {
      padding: 0 8px;
    }

    .search-trigger {
      height: 28px;
      padding: 0 12px;
      font-size: 12.5px;
      font-weight: 500;
    }

    .hide-sm {
      display: none !important;
    }

    .panel-scroll {
      padding: calc(64px + env(safe-area-inset-top, 0px) + var(--banner-offset, 0px)) 14px 20px;
      overflow-x: hidden;
      overscroll-behavior: contain;
    }

    .analog-console {
      grid-row: 2;
      flex-wrap: wrap;
      padding: 10px 14px 8px;
      gap: 7px;
      background: rgba(14, 15, 19, 0.96);
      backdrop-filter: blur(18px);
      border-top: 1px solid rgba(255, 255, 255, 0.08);
      transition: transform 150ms ease, opacity 150ms ease;
    }

    .analog-console.deck-hidden-sm,
    .analog-console.mini-dismissed {
      display: none;
    }

    .mini-reopen-pill {
      position: fixed;
      right: 14px;
      bottom: calc(74px + env(safe-area-inset-bottom, 0px));
      z-index: 28;
      display: inline-flex;
      align-items: center;
      gap: 7px;
      max-width: min(220px, 64vw);
      height: 36px;
      padding: 0 12px 0 10px;
      border-radius: 999px;
      background: rgba(16, 17, 22, 0.94);
      backdrop-filter: blur(14px);
      border: 1px solid var(--deck-border-strong);
      color: var(--deck-text);
      font-size: 12px;
      font-weight: 600;
      box-shadow: 0 10px 26px rgba(0, 0, 0, 0.52);
    }

    .reopen-label {
      white-space: nowrap;
      overflow: hidden;
      text-overflow: ellipsis;
    }

    .studio-toast {
      bottom: calc(76px + env(safe-area-inset-bottom, 0px));
    }

    .studio-toast.above-mini {
      bottom: calc(174px + env(safe-area-inset-bottom, 0px));
    }

    .console-left {
      width: 100%;
      min-width: 0;
      max-width: 100%;
      overflow: hidden;
      justify-content: space-between;
      gap: 8px;
    }

    .np-mini {
      flex: 1 1 0%;
      width: 0;
      min-width: 0;
      overflow: hidden;
    }

    .transport-cluster {
      gap: 3px;
      flex-shrink: 0;
    }

    .t-btn {
      width: 32px;
      height: 32px;
    }

    .play-trigger {
      width: 36px;
      height: 36px;
    }

    .console-center {
      width: 100%;
      min-width: 0;
    }

    .console-right {
      display: none;
    }

    .mobile-nav {
      grid-row: 3;
      min-width: 0;
      width: 100%;
      max-width: 100%;
      display: flex;
      align-items: stretch;
      justify-content: space-around;
      gap: 4px;
      padding: 6px 8px max(8px, env(safe-area-inset-bottom, 0px));
      background: var(--deck-bg);
      border-top: 1px solid var(--deck-border);
      z-index: 26;
    }

    .m-nav-btn {
      flex: 1;
      min-width: 0;
      min-height: 46px;
      padding: 4px 2px;
      border-radius: 10px;
      display: flex;
      flex-direction: column;
      align-items: center;
      justify-content: center;
      gap: 3px;
      font-size: 10.5px;
      font-weight: 600;
      letter-spacing: 0.02em;
      color: var(--deck-muted);
      transition: color 130ms ease, background-color 130ms ease;
    }

    .m-nav-btn.active {
      color: var(--accent);
      background: rgba(235, 50, 35, 0.11);
    }
  }
</style>
