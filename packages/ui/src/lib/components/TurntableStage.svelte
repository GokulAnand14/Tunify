<script lang="ts">
  import { onMount } from "svelte";
  import {
    AlignLeft,
    Disc3,
    Heart,
    Moon,
    Pause,
    Play,
    Radio,
    Repeat,
    Repeat1,
    Shuffle,
    SkipBack,
    SkipForward,
  } from "lucide-svelte";
  import type { AudioLevel, LyricsResult, PlaybackState, Playlist, Track } from "@tunify/shared-types";
  import { formatArtists, formatDuration } from "../format";
  import { isTouchLayout } from "../platform";
  import DeckTrackList, { type DeckSource } from "./DeckTrackList.svelte";
  import LyricsPanel from "./LyricsPanel.svelte";
  import TrackArtwork from "./TrackArtwork.svelte";
  import WaveformScrubber from "./WaveformScrubber.svelte";

  interface Props {
    playback: PlaybackState;
    audioLevel?: AudioLevel;
    source: DeckSource;
    sourceTracks: Track[];
    likedIds: Set<string>;
    playlists: Playlist[];
    selectedPlaylistId?: string;
    lyrics?: LyricsResult;
    lyricsOpen?: boolean;
    lyricsLoading?: boolean;
    aiEnabled?: boolean;
    homeLoading?: boolean;
    libraryBusy?: boolean;
    sleepLabel?: string | null;
    sleepActive?: boolean;
    onSelectSource: (src: DeckSource) => void;
    onSelectPlaylist?: (playlistId: string) => void;
    onOpenLibrary?: () => void;
    onPlayFromList: (tracks: Track[], index: number) => void;
    onTogglePlayPause: () => void;
    onPrevious?: () => void;
    onNext?: () => void;
    onToggleShuffle?: () => void;
    onCycleRepeat?: () => void;
    onSeek: (secs: number) => void;
    onEnqueue: (track: Track, playNext: boolean) => void;
    onRemoveQueueItem?: (index: number) => void;
    onMoveQueueItem?: (fromIndex: number, toIndex: number) => void;
    onClearQueue?: () => void;
    onSaveQueueAsPlaylist?: (name: string) => Promise<void> | void;
    onToggleLike: (track: Track) => void;
    onStartRadio: (track: Track) => void;
    onAddToPlaylist: (playlistId: string, track: Track) => void;
    onToggleLyrics: () => void;
    onSelectSleepTimer?: (choice: number | "track" | "off") => void;
    onContextTrack?: (
      track: Track,
      list: Track[] | undefined,
      index: number | undefined,
      x: number,
      y: number,
    ) => void;
  }

  let {
    playback,
    audioLevel = { level: 0, bass: 0, peak: 0 },
    source,
    sourceTracks,
    likedIds,
    playlists,
    selectedPlaylistId,
    lyrics,
    lyricsOpen = false,
    lyricsLoading = false,
    aiEnabled = false,
    homeLoading = false,
    libraryBusy = false,
    sleepLabel = null,
    sleepActive = false,
    onSelectSource,
    onSelectPlaylist,
    onOpenLibrary,
    onPlayFromList,
    onTogglePlayPause,
    onPrevious,
    onNext,
    onToggleShuffle,
    onCycleRepeat,
    onSeek,
    onEnqueue,
    onRemoveQueueItem,
    onMoveQueueItem,
    onClearQueue,
    onSaveQueueAsPlaylist,
    onToggleLike,
    onStartRadio,
    onAddToPlaylist,
    onToggleLyrics,
    onSelectSleepTimer,
    onContextTrack,
  }: Props = $props();

  let track = $derived(playback.current_track);
  let isPlaying = $derived(playback.status === "playing");
  let isLoading = $derived(playback.status === "loading");
  let canSeek = $derived(Boolean(track) && playback.duration_secs > 0 && !isLoading);

  let platterAnchorEl = $state<HTMLDivElement | null>(null);
  let platterBtnEl = $state<HTMLButtonElement | null>(null);

  let isHovering = $state(false);
  let isFocused = $state(false);
  let hoverTipReady = $state(false);
  let isPointerDown = $state(false);
  let isScrubbing = $state(false);
  let scrubSecs = $state(0);
  let hoverTipTimer: ReturnType<typeof setTimeout> | null = null;
  let sleepMenuOpen = $state(false);
  let heartBurst = $state(false);
  let heartBurstTimer: ReturnType<typeof setTimeout> | null = null;
  let lastTapMs = 0;
  let singleTapTimer: ReturnType<typeof setTimeout> | null = null;
  let stageSwipeX = $state(0);
  let stageSwiping = $state(false);
  let stageTouchStart = {
    x: 0,
    y: 0,
    active: false,
    lock: "pending" as "pending" | "horizontal" | "vertical",
  };

  let vinylTooltipVisible = $derived(isScrubbing || hoverTipReady || isFocused);

  let displaySecs = $derived(isScrubbing ? scrubSecs : playback.position_secs);
  let progressRatio = $derived(
    playback.duration_secs > 0
      ? Math.min(Math.max(displaySecs / playback.duration_secs, 0), 1)
      : 0,
  );

  // Tonearm rests clear of right-stage artwork at -22deg, drops onto outer groove (2deg -> +16deg).
  let tonearmAngle = $derived(
    isScrubbing || isPlaying
      ? 2 + progressRatio * 14
      : isLoading
        ? -10
        : -22,
  );

  const GROOVE_RADIUS = 88;
  const GROOVE_CIRCUMFERENCE = 2 * Math.PI * GROOVE_RADIUS;
  let grooveDashOffset = $derived(GROOVE_CIRCUMFERENCE * (1 - progressRatio));

  // Non-reactive physics & meter smoothing updated in rAF to avoid per-frame Svelte reactivity churn.
  let spinDeg = 0;
  let angularVel = 0;
  let smoothLevel = 0;
  let smoothBass = 0;
  let smoothPeak = 0;
  let targetTiltX = 0;
  let targetTiltY = 0;
  let tiltX = 0;
  let tiltY = 0;
  let targetSheenRot = 35;
  let sheenRot = 35;
  let platterScale = 1;
  let lastFrameMs = 0;
  let rafId: number | null = null;
  let reducedMotion = false;

  let dragLastAngleDeg = 0;
  let dragCumAbsDeg = 0;
  let dragReleaseVel = 0;
  let dragLastMoveMs = 0;
  let dragStartPoint = { x: 0, y: 0, isTouch: false };
  let suppressNextClick = false;

  function applyPlatterVisuals() {
    if (!platterAnchorEl) return;
    platterAnchorEl.style.setProperty("--spin", `${spinDeg.toFixed(2)}deg`);
    platterAnchorEl.style.setProperty("--level", smoothLevel.toFixed(4));
    platterAnchorEl.style.setProperty("--bass", smoothBass.toFixed(4));
    platterAnchorEl.style.setProperty("--peak", smoothPeak.toFixed(4));
    platterAnchorEl.style.setProperty("--tilt-x", `${tiltX.toFixed(2)}deg`);
    platterAnchorEl.style.setProperty("--tilt-y", `${tiltY.toFixed(2)}deg`);
    platterAnchorEl.style.setProperty("--sheen-rot", `${sheenRot.toFixed(2)}deg`);
    platterAnchorEl.style.setProperty("--platter-scale", platterScale.toFixed(4));
  }

  function stepAnimation(nowMs: number) {
    if (typeof document !== "undefined" && document.hidden) {
      rafId = null;
      lastFrameMs = 0;
      return;
    }
    if (lastFrameMs === 0) lastFrameMs = nowMs;
    const dt = Math.min((nowMs - lastFrameMs) / 1000, 0.05);
    lastFrameMs = nowMs;

    const targetVel = reducedMotion
      ? 0
      : isScrubbing
        ? 0
        : isLoading
          ? 148
          : isPlaying
            ? 48
            : 0;

    if (!isScrubbing && !reducedMotion) {
      const accelRate = targetVel > angularVel ? 5.2 : 2.5;
      angularVel += (targetVel - angularVel) * (1 - Math.exp(-dt * accelRate));
      spinDeg = (spinDeg + angularVel * dt) % 36000;
    }

    const activeAudio = isPlaying && !isScrubbing;
    const tgtLevel = activeAudio ? audioLevel.level : 0;
    const tgtBass = activeAudio ? audioLevel.bass : 0;
    const tgtPeak = activeAudio ? audioLevel.peak : 0;

    smoothLevel += (tgtLevel - smoothLevel) * (1 - Math.exp(-dt * (tgtLevel > smoothLevel ? 24 : 9)));
    smoothBass += (tgtBass - smoothBass) * (1 - Math.exp(-dt * (tgtBass > smoothBass ? 28 : 11)));
    smoothPeak += (tgtPeak - smoothPeak) * (1 - Math.exp(-dt * (tgtPeak > smoothPeak ? 34 : 12)));

    const tiltGoalX = reducedMotion ? 0 : targetTiltX;
    const tiltGoalY = reducedMotion ? 0 : targetTiltY;
    const tiltLerp = 1 - Math.exp(-dt * 12);
    tiltX += (tiltGoalX - tiltX) * tiltLerp;
    tiltY += (tiltGoalY - tiltY) * tiltLerp;
    sheenRot += (targetSheenRot - sheenRot) * (1 - Math.exp(-dt * 10));

    const targetScale = isScrubbing ? 0.992 : isHovering ? 1.018 : 1;
    platterScale += (targetScale - platterScale) * (1 - Math.exp(-dt * 14));

    applyPlatterVisuals();

    const settled =
      !isPlaying &&
      !isLoading &&
      !isScrubbing &&
      !isHovering &&
      Math.abs(angularVel) < 0.08 &&
      smoothLevel < 0.002 &&
      smoothBass < 0.002 &&
      smoothPeak < 0.002 &&
      Math.abs(tiltX) < 0.03 &&
      Math.abs(tiltY) < 0.03 &&
      Math.abs(platterScale - 1) < 0.0005;

    if (settled) {
      angularVel = 0;
      smoothLevel = 0;
      smoothBass = 0;
      smoothPeak = 0;
      tiltX = 0;
      tiltY = 0;
      platterScale = 1;
      applyPlatterVisuals();
      rafId = null;
      lastFrameMs = 0;
      return;
    }

    rafId = requestAnimationFrame(stepAnimation);
  }

  function ensureAnimating() {
    if (typeof document !== "undefined" && document.hidden) return;
    if (rafId === null) {
      lastFrameMs = 0;
      rafId = requestAnimationFrame(stepAnimation);
    }
  }

  $effect(() => {
    void isPlaying;
    void isLoading;
    void isScrubbing;
    void isHovering;
    void audioLevel.level;
    void audioLevel.bass;
    void audioLevel.peak;
    ensureAnimating();
  });

  onMount(() => {
    const mq = window.matchMedia("(prefers-reduced-motion: reduce)");
    reducedMotion = mq.matches;
    const onMqChange = (e: MediaQueryListEvent) => {
      reducedMotion = e.matches;
      ensureAnimating();
    };
    mq.addEventListener("change", onMqChange);
    const onVisibility = () => {
      if (!document.hidden) ensureAnimating();
    };
    document.addEventListener("visibilitychange", onVisibility);
    applyPlatterVisuals();
    return () => {
      mq.removeEventListener("change", onMqChange);
      document.removeEventListener("visibilitychange", onVisibility);
      if (rafId !== null) cancelAnimationFrame(rafId);
      if (hoverTipTimer !== null) clearTimeout(hoverTipTimer);
      if (heartBurstTimer !== null) clearTimeout(heartBurstTimer);
      if (singleTapTimer !== null) clearTimeout(singleTapTimer);
    };
  });

  function pointerMetrics(clientX: number, clientY: number) {
    if (!platterBtnEl) return { angleDeg: 0, nx: 0, ny: 0 };
    const rect = platterBtnEl.getBoundingClientRect();
    const cx = rect.left + rect.width / 2;
    const cy = rect.top + rect.height / 2;
    const dx = clientX - cx;
    const dy = clientY - cy;
    const halfW = Math.max(rect.width / 2, 1);
    const halfH = Math.max(rect.height / 2, 1);
    return {
      angleDeg: (Math.atan2(dy, dx) * 180) / Math.PI,
      nx: Math.max(-1, Math.min(1, dx / halfW)),
      ny: Math.max(-1, Math.min(1, dy / halfH)),
    };
  }

  function wrapDeltaDeg(delta: number): number {
    if (delta > 180) return delta - 360;
    if (delta < -180) return delta + 360;
    return delta;
  }

  function handlePlatterPointerDown(e: PointerEvent) {
    if (e.button !== 0) return;
    const isTouch = e.pointerType === "touch";
    isPointerDown = true;
    isScrubbing = false;
    suppressNextClick = false;
    dragCumAbsDeg = 0;
    dragReleaseVel = 0;
    dragLastMoveMs = performance.now();
    dragStartPoint = { x: e.clientX, y: e.clientY, isTouch };
    scrubSecs = playback.position_secs;

    const { angleDeg, nx, ny } = pointerMetrics(e.clientX, e.clientY);
    dragLastAngleDeg = angleDeg;
    targetTiltX = isTouch ? 0 : -ny * 4.2;
    targetTiltY = isTouch ? 0 : nx * 4.2;
    if (!isTouch) {
      platterBtnEl?.setPointerCapture(e.pointerId);
    }
    ensureAnimating();
  }

  function handlePlatterPointerMove(e: PointerEvent) {
    const { angleDeg, nx, ny } = pointerMetrics(e.clientX, e.clientY);
    if (!dragStartPoint.isTouch) {
      targetTiltX = -ny * 4.2;
      targetTiltY = nx * 4.2;
      targetSheenRot = 35 + angleDeg * 0.25;
    }

    if (!isPointerDown) return;

    if (dragStartPoint.isTouch && !isScrubbing) {
      const dx = Math.abs(e.clientX - dragStartPoint.x);
      const dy = Math.abs(e.clientY - dragStartPoint.y);
      if (dy > 6 && dy >= dx * 0.9) {
        // Yield immediately to native vertical page scroll
        isPointerDown = false;
        return;
      }
    }

    const now = performance.now();
    const dAngle = wrapDeltaDeg(angleDeg - dragLastAngleDeg);
    dragLastAngleDeg = angleDeg;
    dragCumAbsDeg += Math.abs(dAngle);

    const scrubThreshold = dragStartPoint.isTouch ? 10 : 4.5;
    if (!isScrubbing && canSeek && dragCumAbsDeg > scrubThreshold) {
      isScrubbing = true;
      suppressNextClick = true;
      if (dragStartPoint.isTouch) {
        try {
          platterBtnEl?.setPointerCapture(e.pointerId);
        } catch {
          // ignore if pointer already released/cancelled
        }
      }
    }

    if (isScrubbing && canSeek) {
      spinDeg += dAngle;
      const secsPerRev = Math.min(28, Math.max(12, playback.duration_secs * 0.12));
      scrubSecs = Math.max(
        0,
        Math.min(playback.duration_secs, scrubSecs + (dAngle / 360) * secsPerRev),
      );
      const dtMs = Math.max(now - dragLastMoveMs, 4);
      dragReleaseVel = Math.max(-420, Math.min(420, (dAngle / dtMs) * 1000));
      dragLastMoveMs = now;
      applyPlatterVisuals();
    }
  }

  function finishPlatterDrag(commitSeek: boolean) {
    if (!isPointerDown) return;
    const wasScrubbing = isScrubbing;
    const targetSeek = scrubSecs;
    isPointerDown = false;
    isScrubbing = false;

    if (wasScrubbing) {
      angularVel = dragReleaseVel * 0.45;
      if (commitSeek && canSeek) {
        onSeek(targetSeek);
      }
      setTimeout(() => {
        suppressNextClick = false;
      }, 0);
    }
    ensureAnimating();
  }

  function handlePlatterClick() {
    if (suppressNextClick) {
      suppressNextClick = false;
      return;
    }
    if (isTouchLayout() && track) {
      const now = performance.now();
      if (now - lastTapMs < 280) {
        if (singleTapTimer !== null) {
          clearTimeout(singleTapTimer);
          singleTapTimer = null;
        }
        lastTapMs = 0;
        onToggleLike(track);
        heartBurst = true;
        if (heartBurstTimer !== null) clearTimeout(heartBurstTimer);
        heartBurstTimer = setTimeout(() => {
          heartBurst = false;
        }, 620);
        return;
      }
      lastTapMs = now;
      singleTapTimer = setTimeout(() => {
        singleTapTimer = null;
        onTogglePlayPause();
      }, 240);
      return;
    }
    onTogglePlayPause();
  }

  function handleStageTouchStart(e: TouchEvent) {
    if (!isTouchLayout() || lyricsOpen || e.touches.length !== 1) return;
    const target = e.target as HTMLElement | null;
    if (target?.closest(".vinyl-platter, .bars-track, button, input")) {
      stageTouchStart.active = false;
      return;
    }
    const t = e.touches[0];
    stageTouchStart = { x: t.clientX, y: t.clientY, active: true, lock: "pending" };
    stageSwipeX = 0;
    stageSwiping = false;
  }

  function handleStageTouchMove(e: TouchEvent) {
    if (!stageTouchStart.active || e.touches.length !== 1) return;
    const t = e.touches[0];
    const dx = t.clientX - stageTouchStart.x;
    const dy = t.clientY - stageTouchStart.y;
    if (stageTouchStart.lock === "pending") {
      if (Math.hypot(dx, dy) < 10) return;
      if (Math.abs(dy) >= Math.abs(dx) * 0.85) {
        stageTouchStart.lock = "vertical";
        stageTouchStart.active = false;
        stageSwipeX = 0;
        stageSwiping = false;
        return;
      }
      stageTouchStart.lock = "horizontal";
      stageSwiping = true;
    }
    if (stageTouchStart.lock === "horizontal") {
      stageSwipeX = Math.max(-32, Math.min(32, dx * 0.32));
    }
  }

  function handleStageTouchEnd(e: TouchEvent) {
    if (!stageTouchStart.active) {
      stageSwipeX = 0;
      stageSwiping = false;
      return;
    }
    const wasHorizontal = stageTouchStart.lock === "horizontal";
    stageTouchStart.active = false;
    stageTouchStart.lock = "pending";
    const touch = e.changedTouches[0];
    const dx = touch ? touch.clientX - stageTouchStart.x : 0;
    const dy = touch ? touch.clientY - stageTouchStart.y : 0;
    stageSwipeX = 0;
    stageSwiping = false;
    if (wasHorizontal && Math.abs(dx) > 56 && Math.abs(dx) > Math.abs(dy) * 1.35) {
      if (dx < 0) onNext?.();
      else onPrevious?.();
    }
  }

  function clearHoverTipTimer() {
    if (hoverTipTimer !== null) {
      clearTimeout(hoverTipTimer);
      hoverTipTimer = null;
    }
  }

  function handlePlatterPointerEnter(e: PointerEvent) {
    if (e.pointerType === "touch") return;
    isHovering = true;
    clearHoverTipTimer();
    hoverTipTimer = setTimeout(() => {
      if (isHovering) hoverTipReady = true;
    }, 150);
    ensureAnimating();
  }

  function handlePlatterPointerLeave() {
    isHovering = false;
    hoverTipReady = false;
    clearHoverTipTimer();
    if (!isPointerDown) {
      targetTiltX = 0;
      targetTiltY = 0;
      targetSheenRot = 35;
    }
    ensureAnimating();
  }

  let upNextCovers = $derived.by(() => {
    const q = playback.queue;
    if (q.length === 0) return sourceTracks.slice(0, 3);
    const start = playback.queue_index ?? 0;
    return [q[start], q[start + 1], q[start + 2]].filter(Boolean) as Track[];
  });

  let activeLyricSnippet = $derived.by(() => {
    if (!lyrics || lyrics.synced_lines.length === 0) return null;
    let idx = 0;
    for (let i = 0; i < lyrics.synced_lines.length; i++) {
      if (lyrics.synced_lines[i].time_secs <= playback.position_secs + 0.25) {
        idx = i;
      } else {
        break;
      }
    }
    return {
      current: lyrics.synced_lines[idx]?.text ?? "",
      next: lyrics.synced_lines[idx + 1]?.text ?? "",
    };
  });

  let queueIndexDisplay = $derived.by(() => {
    if (!track || playback.queue.length === 0) return "00 - 00";
    const cur = (playback.queue_index ?? 0) + 1;
    return `${cur} - ${playback.queue.length}`;
  });

  const EMPTY_BANDS = Array.from({ length: 16 }, () => 0);
  let spectrumBands = $derived.by(() => {
    if (!isPlaying) return EMPTY_BANDS;
    if (audioLevel.bands && audioLevel.bands.length === 16) {
      return audioLevel.bands;
    }
    return EMPTY_BANDS;
  });
</script>

<div class="turntable-shell">
  <div class="left-chassis">
    <DeckTrackList
      {source}
      tracks={sourceTracks}
      activeTrackId={track?.id}
      activeQueueIndex={playback.queue_index}
      {likedIds}
      {playlists}
      {selectedPlaylistId}
      loading={homeLoading}
      {libraryBusy}
      {onSelectSource}
      {onSelectPlaylist}
      {onOpenLibrary}
      onPlayTrack={onPlayFromList}
      {onEnqueue}
      {onRemoveQueueItem}
      {onMoveQueueItem}
      {onClearQueue}
      {onSaveQueueAsPlaylist}
      {onToggleLike}
      {onStartRadio}
      {onAddToPlaylist}
      {onContextTrack}
    />
  </div>

  <div
    class="right-stage"
    role="region"
    aria-label="Now playing stage"
    ontouchstart={handleStageTouchStart}
    ontouchmove={handleStageTouchMove}
    ontouchend={handleStageTouchEnd}
  >
    <div class="stage-watermark" aria-hidden="true">
      {track ? formatArtists(track.artists).split(",")[0] : "TUNIFY"}
    </div>

    <div
      class="stage-content"
      class:lyrics-mode={lyricsOpen && Boolean(track)}
      class:swiping={stageSwiping}
      style={stageSwipeX !== 0 ? `transform: translateX(${stageSwipeX}px);` : undefined}
    >
      {#if lyricsOpen && track}
        <div class="liner-header">
          <div class="liner-track">
            <TrackArtwork
              trackId={track.id}
              src={track.thumbnail_url}
              alt={track.title}
              size={44}
              rounded="6px"
            />
            <div class="liner-meta">
              <span class="liner-title">{track.title}</span>
              <span class="liner-artist">{formatArtists(track.artists)}</span>
            </div>
          </div>
          <div class="liner-controls">
            <button
              type="button"
              class="liner-circle"
              onclick={onTogglePlayPause}
              aria-label={isPlaying ? "Pause" : "Play"}
            >
              {#if isPlaying}
                <Pause size={13} fill="currentColor" />
              {:else}
                <Play size={13} fill="currentColor" />
              {/if}
            </button>
            <button
              type="button"
              class="stage-heart"
              class:liked={likedIds.has(track.id)}
              onclick={() => onToggleLike(track)}
              aria-label={likedIds.has(track.id) ? "Remove like" : "Like track"}
            >
              <Heart size={16} fill={likedIds.has(track.id) ? "currentColor" : "none"} />
            </button>
            <button type="button" class="pill-ghost small" onclick={onToggleLyrics}>
              <span>Overview</span>
              <span class="mono key-cap hide-touch">L</span>
            </button>
          </div>
        </div>

        <div class="liner-body">
          <LyricsPanel
            {track}
            {lyrics}
            positionSecs={playback.position_secs}
            {aiEnabled}
            loading={lyricsLoading}
            {onSeek}
          />
        </div>
      {:else}
        <div class="crate-peek">
          {#each upNextCovers as item, idx (`peek-${item.id}-${idx}`)}
            {@const qIdx = playback.queue.findIndex((q) => q.id === item.id)}
            <button
              type="button"
              class="peek-card"
              class:hero={idx === 0}
              onclick={() => {
                if (qIdx >= 0) onPlayFromList(playback.queue, qIdx);
                else onPlayFromList(sourceTracks, idx);
              }}
              oncontextmenu={(e) => {
                e.preventDefault();
                e.stopPropagation();
                onContextTrack?.(
                  item,
                  qIdx >= 0 ? playback.queue : sourceTracks,
                  qIdx >= 0 ? qIdx : idx,
                  e.clientX,
                  e.clientY,
                );
              }}
            >
              <TrackArtwork
                trackId={item.id}
                src={item.thumbnail_url}
                alt={item.title}
                size={idx === 0 ? 114 : 96}
                rounded="6px"
              />
            </button>
          {/each}
        </div>

        {#if track}
          <div class="editorial-head">
            <div class="title-block">
              <span class="artist-eyebrow">{formatArtists(track.artists)}</span>
              <div class="title-row">
                <h1>{track.title}</h1>
                <button
                  type="button"
                  class="stage-heart"
                  class:liked={likedIds.has(track.id)}
                  onclick={() => onToggleLike(track)}
                  aria-label={likedIds.has(track.id) ? "Remove like" : "Like track"}
                >
                  <Heart
                    size={18}
                    fill={likedIds.has(track.id) ? "currentColor" : "none"}
                  />
                </button>
              </div>
              {#if track.album?.title || playback.stream_info}
                <span class="sub-meta">
                  {#if track.album?.title}{track.album.title}{/if}
                  {#if track.album?.title && playback.stream_info} · {/if}
                  {#if playback.stream_info}
                    {playback.stream_info.codec.toUpperCase()} {playback.stream_info.bitrate_kbps} kbps
                  {/if}
                </span>
              {/if}
            </div>
            <span class="counter mono">{queueIndexDisplay}</span>
          </div>

          <div class="spectrum-strip" class:active={isPlaying} aria-hidden="true">
            {#each spectrumBands as mag, idx (idx)}
              <span
                class="spec-bar"
                style={`transform: scaleY(${Math.max(0.12, Math.min(1, mag)).toFixed(3)})`}
              ></span>
            {/each}
          </div>

          {#if isLoading || activeLyricSnippet}
            <button
              type="button"
              class="info-block"
              class:clickable={!isLoading}
              disabled={isLoading}
              onclick={() => !isLoading && onToggleLyrics()}
            >
              <span class="info-label">
                {isLoading ? "Buffering" : isTouchLayout() ? "Synced Lyrics · Tap to expand" : "Synced Lyrics · L to expand"}
              </span>
              <p class="info-copy">
                {#if isLoading}
                  Loading stream...
                {:else if activeLyricSnippet}
                  “{activeLyricSnippet.current}”
                  {#if activeLyricSnippet.next}
                    <br /><span class="next-line">{activeLyricSnippet.next}</span>
                  {/if}
                {/if}
              </p>
            </button>
          {/if}

          <div class="mobile-scrubber">
            <WaveformScrubber
              trackId={track.id}
              positionSecs={playback.position_secs}
              durationSecs={playback.duration_secs}
              disabled={!track}
              sponsorSegments={playback.stream_info?.sponsorblock_segments ?? []}
              {onSeek}
            />
          </div>

          <div class="mobile-transport-bar">
            <button
              type="button"
              class="mt-btn"
              class:active={playback.shuffle}
              onclick={() => onToggleShuffle?.()}
              aria-label="Toggle shuffle"
              aria-pressed={playback.shuffle}
            >
              <Shuffle size={16} />
            </button>
            <button
              type="button"
              class="mt-btn"
              onclick={() => onPrevious?.()}
              aria-label="Previous track"
            >
              <SkipBack size={19} />
            </button>
            <button
              type="button"
              class="mt-play"
              onclick={onTogglePlayPause}
              aria-label={isPlaying ? "Pause" : "Play"}
            >
              {#if isLoading}
                <Disc3 size={20} class="spin" />
              {:else if isPlaying}
                <Pause size={20} fill="currentColor" />
              {:else}
                <Play size={20} fill="currentColor" />
              {/if}
            </button>
            <button
              type="button"
              class="mt-btn"
              onclick={() => onNext?.()}
              aria-label="Next track"
            >
              <SkipForward size={19} />
            </button>
            <button
              type="button"
              class="mt-btn"
              class:active={playback.repeat !== "off"}
              onclick={() => onCycleRepeat?.()}
              aria-label={`Repeat: ${playback.repeat}`}
            >
              {#if playback.repeat === "one"}
                <Repeat1 size={16} />
              {:else}
                <Repeat size={16} />
              {/if}
            </button>
          </div>

          <div class="stage-actions">
            <button type="button" class="pill-main desktop-only" onclick={onTogglePlayPause}>
              {#if isLoading}
                <Disc3 size={15} class="spin" />
                <span>Buffering</span>
              {:else if isPlaying}
                <Pause size={15} fill="currentColor" />
                <span>Pause</span>
              {:else}
                <Play size={15} fill="currentColor" />
                <span>Play Track</span>
              {/if}
            </button>
            <button type="button" class="pill-ghost" onclick={() => onStartRadio(track)}>
              <Radio size={14} />
              <span>Start Radio</span>
            </button>
            {#if !activeLyricSnippet && !isLoading}
              <button type="button" class="text-link" onclick={onToggleLyrics}>
                <AlignLeft size={13} />
                <span>Lyrics</span>
              </button>
            {/if}
            {#if onSelectSleepTimer}
              <button
                type="button"
                class="pill-ghost sleep-btn"
                class:sleep-lit={sleepActive}
                onclick={() => (sleepMenuOpen = !sleepMenuOpen)}
                aria-expanded={sleepMenuOpen}
              >
                <Moon size={13} />
                <span>{sleepLabel ?? "Sleep"}</span>
              </button>
            {/if}
          </div>

          {#if sleepMenuOpen && onSelectSleepTimer}
            <div class="sleep-chips" role="group" aria-label="Sleep timer presets">
              {#each [15, 30, 45, 60] as mins (mins)}
                <button
                  type="button"
                  class="sleep-chip"
                  onclick={() => {
                    onSelectSleepTimer(mins);
                    sleepMenuOpen = false;
                  }}
                >
                  {mins}m
                </button>
              {/each}
              <button
                type="button"
                class="sleep-chip"
                onclick={() => {
                  onSelectSleepTimer("track");
                  sleepMenuOpen = false;
                }}
              >
                End of track
              </button>
              {#if sleepActive}
                <button
                  type="button"
                  class="sleep-chip off"
                  onclick={() => {
                    onSelectSleepTimer("off");
                    sleepMenuOpen = false;
                  }}
                >
                  Off
                </button>
              {/if}
            </div>
          {/if}
        {:else}
          <div class="editorial-head">
            <div class="title-block">
              <span class="artist-eyebrow">DECK STANDBY</span>
              <h1>Select a track</h1>
            </div>
          </div>
          <div class="info-block standby">
            <span class="info-label">Ready to spin</span>
            <p class="info-copy">
              {isTouchLayout()
                ? "Choose a track from the deck below or tap Search to play from YouTube Music."
                : "Choose a track from the deck on the left, or press / to search YouTube Music."}
            </p>
          </div>
          <div class="stage-actions">
            {#if sourceTracks.length > 0}
              <button
                type="button"
                class="pill-main"
                onclick={() => onPlayFromList(sourceTracks, 0)}
              >
                <Play size={15} fill="currentColor" />
                <span>Play First Track</span>
              </button>
            {/if}
          </div>
        {/if}
      {/if}
    </div>
  </div>

  <!-- Signature Vinyl Platter straddling the diagonal seam -->
  <div class="platter-anchor" bind:this={platterAnchorEl}>
    <div class="vinyl-aura" class:active={isPlaying} aria-hidden="true"></div>

    <div class="platter-stage">
      <button
        bind:this={platterBtnEl}
        type="button"
        class="vinyl-platter"
        class:spinning={isPlaying}
        class:buffering={isLoading}
        class:scrubbing={isScrubbing}
        class:can-seek={canSeek}
        onclick={handlePlatterClick}
        onpointerenter={handlePlatterPointerEnter}
        onpointerleave={handlePlatterPointerLeave}
        onpointerdown={handlePlatterPointerDown}
        onpointermove={handlePlatterPointerMove}
        onpointerup={() => finishPlatterDrag(true)}
        onpointercancel={() => finishPlatterDrag(false)}
        onfocus={(e) => {
          if (!isTouchLayout() && (e.currentTarget as HTMLElement).matches(":focus-visible")) {
            isFocused = true;
          }
        }}
        onblur={() => (isFocused = false)}
        oncontextmenu={(e) => {
          if (!track) return;
          e.preventDefault();
          e.stopPropagation();
          hoverTipReady = false;
          clearHoverTipTimer();
          onContextTrack?.(track, playback.queue, playback.queue_index, e.clientX, e.clientY);
        }}
        aria-label="Toggle playback or drag to scrub vinyl platter"
      >
        <div class="vinyl-grooves"></div>
        <div class="vinyl-label">
          <TrackArtwork
            trackId={track?.id}
            src={track?.thumbnail_url}
            alt={track?.title ?? "Vinyl label"}
            size={112}
            rounded="50%"
          />
          <div class="spindle"></div>
        </div>
      </button>

      {#if heartBurst}
        <div class="heart-burst" aria-hidden="true">
          <Heart size={40} fill="currentColor" />
        </div>
      {/if}

      <div class="vinyl-sheen" aria-hidden="true"></div>

      {#if track && playback.duration_secs > 0}
        <svg class="vinyl-progress-ring" viewBox="0 0 200 200" aria-hidden="true">
          <circle
            class="groove-track"
            cx="100"
            cy="100"
            r={GROOVE_RADIUS}
          />
          <circle
            class="groove-active"
            class:lit={isPlaying || isScrubbing}
            cx="100"
            cy="100"
            r={GROOVE_RADIUS}
            stroke-dasharray={GROOVE_CIRCUMFERENCE}
            stroke-dashoffset={grooveDashOffset}
          />
        </svg>
      {/if}
    </div>

    {#if vinylTooltipVisible}
      <div
        class="vinyl-hud"
        class:scrubbing={isScrubbing}
        role={isScrubbing ? "status" : "tooltip"}
        aria-live={isScrubbing ? "polite" : undefined}
      >
        <span
          class="hud-dot"
          class:lit={isPlaying || isScrubbing}
          class:loading={isLoading}
        ></span>
        {#if isScrubbing}
          <span class="hud-action">Scrub</span>
          <span class="hud-time mono">
            {formatDuration(scrubSecs)}<span class="hud-sep"> / {formatDuration(playback.duration_secs)}</span>
          </span>
        {:else if isLoading}
          <span class="hud-action">Buffering stream</span>
        {:else if track}
          <span class="hud-action">
            {isPlaying ? "Pause" : "Spin"}{#if canSeek}<span class="hud-sep"> · Drag to scrub</span>{/if}
          </span>
          {#if playback.duration_secs > 0}
            <span class="hud-divider" aria-hidden="true"></span>
            <span class="hud-time mono">
              {formatDuration(playback.position_secs)}<span class="hud-sep"> / {formatDuration(playback.duration_secs)}</span>
            </span>
          {/if}
        {:else}
          <span class="hud-action">Select a track to spin</span>
        {/if}
      </div>
    {/if}

    <div
      class="tonearm"
      class:scrubbing={isScrubbing}
      style={`transform: rotate(${tonearmAngle}deg);`}
      aria-hidden="true"
    >
      <div class="arm-pivot"></div>
      <div class="arm-rod"></div>
      <div class="arm-headshell">
        <span class="stylus-led" class:lit={isPlaying || isScrubbing}></span>
      </div>
    </div>
  </div>
</div>

<style>
  .turntable-shell {
    position: relative;
    display: grid;
    grid-template-columns: 1fr 1.12fr;
    height: 100%;
    width: 100%;
    overflow: hidden;
    background: var(--deck-bg);
  }

  .left-chassis {
    position: relative;
    z-index: 2;
    background: transparent;
    min-width: 0;
    min-height: 0;
    padding-right: clamp(165px, 16vw, 215px);
  }

  .right-stage {
    position: relative;
    z-index: 3;
    background: var(--stage-bg);
    color: var(--stage-text);
    min-width: 0;
    min-height: 0;
    overflow-x: hidden;
    overflow-y: auto;
    margin-left: -100px;
    clip-path: polygon(100px 0, 100% 0, 100% 100%, 0 100%);
    display: flex;
    align-items: center;
    padding: calc(56px + var(--banner-offset, 0px)) 32px 28px clamp(275px, 24vw, 370px);
    transition: background-color 280ms ease, color 280ms ease;
  }

  .right-stage :global(:focus-visible) {
    outline-color: var(--stage-accent, var(--accent));
  }

  .stage-watermark {
    position: absolute;
    right: -12px;
    bottom: 10px;
    font-family: var(--font-display);
    font-weight: 800;
    font-size: clamp(68px, 10vw, 132px);
    line-height: 0.85;
    color: var(--stage-watermark);
    pointer-events: none;
    white-space: nowrap;
    z-index: 1;
  }

  .stage-content {
    position: relative;
    z-index: 5;
    width: 100%;
    min-width: 0;
    max-width: 440px;
    display: flex;
    flex-direction: column;
    gap: 18px;
    transition: transform 140ms ease;
  }

  .stage-content.swiping {
    transition: none;
  }

  .mobile-scrubber,
  .mobile-transport-bar {
    display: none;
  }

  .sleep-btn.sleep-lit {
    border-color: var(--stage-accent);
    color: var(--stage-accent);
    background: var(--stage-accent-soft);
  }

  .sleep-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .sleep-chip {
    font-size: 11.5px;
    font-weight: 600;
    padding: 6px 11px;
    border-radius: 999px;
    border: 1px solid var(--stage-border);
    color: var(--stage-text);
    background: var(--stage-control-bg);
    transition: background-color 120ms ease, border-color 120ms ease;
  }

  .sleep-chip:hover {
    border-color: var(--stage-accent);
    background: var(--stage-control-hover);
  }

  .sleep-chip.off {
    color: var(--stage-accent);
    border-color: var(--stage-accent-border);
    background: var(--stage-accent-soft);
  }

  .heart-burst {
    position: absolute;
    left: 50%;
    top: 50%;
    transform: translate(-50%, -50%);
    color: var(--stage-accent);
    pointer-events: none;
    z-index: 10;
    filter: drop-shadow(0 6px 16px rgba(0, 0, 0, 0.55));
    animation: heart-pop 620ms cubic-bezier(0.22, 1, 0.36, 1) forwards;
  }

  @keyframes heart-pop {
    0% {
      opacity: 0;
      transform: translate(-50%, -50%) scale(0.45);
    }
    32% {
      opacity: 1;
      transform: translate(-50%, -50%) scale(1.16);
    }
    100% {
      opacity: 0;
      transform: translate(-50%, -62%) scale(0.92);
    }
  }

  .stage-content.lyrics-mode {
    max-width: 500px;
    height: min(490px, calc(100% - 28px));
    gap: 14px;
    padding-top: 22px;
  }

  .liner-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding-bottom: 12px;
    border-bottom: 1px solid var(--stage-border);
  }

  .liner-track {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
  }

  .liner-meta {
    min-width: 0;
    display: flex;
    flex-direction: column;
  }

  .liner-title {
    font-family: var(--font-display);
    font-size: 15px;
    font-weight: 700;
    color: var(--stage-text);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .liner-artist {
    font-size: 11.5px;
    color: var(--stage-muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .liner-controls {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-shrink: 0;
  }

  .liner-circle {
    width: 28px;
    height: 28px;
    border-radius: 50%;
    background: var(--stage-btn-bg);
    color: var(--stage-btn-text);
    display: grid;
    place-items: center;
  }

  .pill-ghost.small {
    padding: 5px 10px;
    font-size: 11.5px;
  }

  .key-cap {
    opacity: 0.65;
    font-size: 10px;
  }

  .liner-body {
    flex: 1;
    min-height: 0;
    overflow: hidden;
    display: flex;
    flex-direction: column;
  }

  .text-link {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: 12px;
    font-weight: 600;
    color: var(--stage-muted);
    padding: 6px 8px;
    transition: color 130ms ease;
  }

  .text-link:hover {
    color: var(--stage-text);
  }

  .crate-peek {
    display: flex;
    align-items: center;
    gap: 12px;
  }

  .peek-card {
    border-radius: 6px;
    box-shadow: 0 14px 30px rgba(0, 0, 0, 0.25);
    transition: transform 180ms ease, opacity 180ms ease;
    opacity: 0.72;
  }

  .peek-card.hero {
    opacity: 1;
    box-shadow: 0 18px 38px rgba(0, 0, 0, 0.36);
  }

  .peek-card:hover {
    transform: translateY(-4px);
    opacity: 1;
  }

  .editorial-head {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 14px;
  }

  .title-block {
    min-width: 0;
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 3px;
  }

  .artist-eyebrow {
    font-size: 12px;
    font-weight: 600;
    color: var(--stage-muted);
    letter-spacing: 0.02em;
    overflow-wrap: anywhere;
  }

  .title-row {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
  }

  h1 {
    margin: 0;
    font-family: var(--font-display);
    font-size: clamp(20px, 2.3vw, 28px);
    line-height: 1.15;
    letter-spacing: -0.015em;
    color: var(--stage-text);
    min-width: 0;
    overflow-wrap: anywhere;
    word-break: break-word;
  }

  .stage-heart {
    color: var(--stage-muted);
    flex-shrink: 0;
    transition: transform 140ms ease, color 140ms ease;
  }

  .stage-heart:hover {
    transform: scale(1.12);
    color: var(--stage-accent);
  }

  .stage-heart.liked {
    color: var(--stage-accent);
  }

  .sub-meta {
    font-size: 11.5px;
    color: var(--stage-muted);
  }

  .spectrum-strip {
    display: flex;
    align-items: flex-end;
    gap: 3px;
    height: 18px;
    width: min(220px, 100%);
    opacity: 0.35;
    transition: opacity 180ms ease;
  }

  .spectrum-strip.active {
    opacity: 0.92;
  }

  .spec-bar {
    flex: 1;
    height: 100%;
    border-radius: 2px;
    background: var(--stage-accent);
    transform-origin: bottom center;
    transition: transform 65ms linear;
  }

  .counter {
    font-size: 13px;
    font-weight: 600;
    color: var(--stage-muted);
    padding-top: 20px;
    flex-shrink: 0;
  }

  .info-block {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    text-align: left;
    gap: 5px;
    background: var(--stage-surface);
    border: 1px solid var(--stage-border);
    border-radius: 10px;
    padding: 11px 14px;
    width: 100%;
    transition: background-color 140ms ease, border-color 140ms ease;
  }

  .info-block.clickable {
    cursor: pointer;
  }

  .info-block.clickable:hover {
    background: var(--stage-surface-hover);
    border-color: var(--stage-accent-border);
  }

  .info-block.clickable:hover .info-label {
    color: var(--stage-accent);
  }

  .info-label {
    font-size: 10.5px;
    font-weight: 700;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--stage-muted);
  }

  .info-copy {
    margin: 0;
    font-size: 12.5px;
    line-height: 1.5;
    color: var(--stage-text);
  }

  .info-block.standby .info-copy {
    color: var(--stage-muted);
  }

  .next-line {
    color: var(--stage-muted);
  }

  .stage-actions {
    display: flex;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
  }

  .pill-main {
    background: var(--stage-btn-bg);
    color: var(--stage-btn-text);
    font-weight: 600;
    font-size: 12.5px;
    padding: 10px 22px;
    border-radius: 999px;
    display: inline-flex;
    align-items: center;
    gap: 8px;
    box-shadow: 0 10px 24px rgba(0, 0, 0, 0.16);
    transition: transform 140ms ease, box-shadow 140ms ease;
  }

  .pill-main:hover {
    transform: translateY(-2px);
    box-shadow: 0 14px 28px rgba(0, 0, 0, 0.24);
  }

  .pill-ghost {
    color: var(--stage-text);
    font-weight: 600;
    font-size: 12.5px;
    padding: 9px 15px;
    border-radius: 999px;
    border: 1px solid var(--stage-border);
    display: inline-flex;
    align-items: center;
    gap: 6px;
    transition: background-color 140ms ease;
  }

  .pill-ghost:hover {
    background: var(--stage-control-bg);
  }

  /* Center Vinyl Platter + Tonearm */
  .platter-anchor {
    --spin: 0deg;
    --level: 0;
    --bass: 0;
    --peak: 0;
    --tilt-x: 0deg;
    --tilt-y: 0deg;
    --sheen-rot: 35deg;
    --platter-scale: 1;
    position: absolute;
    left: 44.5%;
    top: 50%;
    transform: translate(-50%, -50%);
    width: clamp(244px, 26.5vw, 332px);
    height: clamp(244px, 26.5vw, 332px);
    z-index: 6;
    pointer-events: none;
  }

  .vinyl-aura {
    position: absolute;
    inset: -26px;
    border-radius: 50%;
    background: radial-gradient(circle, var(--accent) 0%, transparent 68%);
    filter: blur(26px);
    opacity: 0;
    transform: scale(0.94);
    transition: opacity 420ms ease;
    pointer-events: none;
    z-index: 0;
  }

  .vinyl-aura.active {
    opacity: calc(0.11 + var(--bass, 0) * 0.34 + var(--level, 0) * 0.14);
    transform: scale(calc(0.96 + var(--bass, 0) * 0.09));
    transition: opacity 160ms ease;
  }

  .platter-stage {
    position: relative;
    width: 100%;
    height: 100%;
    transform: perspective(900px) rotateX(var(--tilt-x, 0deg)) rotateY(var(--tilt-y, 0deg))
      scale(var(--platter-scale, 1));
    transform-style: preserve-3d;
    z-index: 2;
  }

  .vinyl-platter {
    pointer-events: auto;
    position: relative;
    width: 100%;
    height: 100%;
    border-radius: 50%;
    background: radial-gradient(circle at center, #111216 0%, #09090b 65%, #16181f 100%);
    box-shadow:
      0 26px 60px rgba(0, 0, 0, 0.62),
      0 0 0 10px rgba(0, 0, 0, 0.24),
      inset 0 0 0 2px rgba(255, 255, 255, calc(0.06 + var(--peak, 0) * 0.14));
    display: grid;
    place-items: center;
    transform: rotate(var(--spin, 0deg));
    will-change: transform;
    touch-action: none;
    cursor: pointer;
  }

  .vinyl-platter.can-seek {
    cursor: grab;
  }

  .vinyl-platter.scrubbing {
    cursor: grabbing;
  }

  .vinyl-grooves {
    position: absolute;
    inset: 12px;
    border-radius: 50%;
    background:
      conic-gradient(
        from 0deg,
        rgba(255, 255, 255, 0.045) 0deg 18deg,
        transparent 45deg 180deg,
        rgba(255, 255, 255, 0.035) 195deg 215deg,
        transparent 245deg 360deg
      ),
      repeating-radial-gradient(
        circle at center,
        rgba(255, 255, 255, 0.032) 0px,
        rgba(255, 255, 255, 0.032) 1px,
        transparent 2px,
        transparent 5px
      );
    pointer-events: none;
  }

  .vinyl-sheen {
    position: absolute;
    inset: 0;
    border-radius: 50%;
    background: conic-gradient(
      from 0deg,
      rgba(255, 255, 255, calc(0.15 + var(--peak, 0) * 0.14)) 0deg 26deg,
      transparent 52deg 188deg,
      rgba(255, 255, 255, calc(0.11 + var(--level, 0) * 0.10)) 205deg 232deg,
      transparent 258deg 360deg
    );
    transform: rotate(var(--sheen-rot, 35deg));
    pointer-events: none;
    z-index: 3;
  }

  .vinyl-progress-ring {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    transform: rotate(-90deg);
    pointer-events: none;
    z-index: 4;
  }

  .groove-track {
    fill: none;
    stroke: rgba(255, 255, 255, 0.06);
    stroke-width: 1.1;
  }

  .groove-active {
    fill: none;
    stroke: var(--accent);
    stroke-width: 1.45;
    stroke-linecap: round;
    opacity: 0.36;
    transition: opacity 220ms ease;
  }

  .groove-active.lit {
    opacity: calc(0.45 + var(--level, 0) * 0.42);
    filter: drop-shadow(0 0 3px var(--accent));
  }

  .vinyl-label {
    position: relative;
    z-index: 2;
    border-radius: 50%;
    padding: 7px;
    background: var(--accent);
    box-shadow:
      0 0 0 4px #0c0d10,
      0 0 calc(10px + var(--bass, 0) * 18px) rgba(0, 0, 0, 0.45);
    transform: scale(calc(1 + var(--bass, 0) * 0.022));
    display: grid;
    place-items: center;
  }

  .spindle {
    position: absolute;
    width: 14px;
    height: 14px;
    border-radius: 50%;
    background: radial-gradient(circle at 35% 35%, #2c2f36, #0f1013 72%);
    border: 2px solid rgba(255, 255, 255, calc(0.36 + var(--peak, 0) * 0.28));
    box-shadow: 0 2px 6px rgba(0, 0, 0, 0.55);
    z-index: 4;
  }

  .vinyl-hud {
    position: absolute;
    left: 50%;
    bottom: -18px;
    transform: translateX(-50%);
    padding: 5px 12px;
    border-radius: 999px;
    background: rgba(14, 15, 19, 0.92);
    backdrop-filter: blur(12px);
    border: 1px solid rgba(255, 255, 255, 0.14);
    box-shadow: 0 12px 28px rgba(0, 0, 0, 0.48);
    color: #f4f1ea;
    font-size: 11px;
    font-weight: 500;
    letter-spacing: 0.015em;
    display: inline-flex;
    align-items: center;
    gap: 7px;
    pointer-events: none;
    z-index: 9;
    white-space: nowrap;
    animation: hud-in 140ms cubic-bezier(0.22, 1, 0.36, 1);
  }

  .vinyl-hud.scrubbing {
    border-color: rgba(255, 255, 255, 0.24);
    box-shadow: 0 14px 30px rgba(0, 0, 0, 0.56);
  }

  .hud-dot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: #6b7280;
    flex-shrink: 0;
    transition: background-color 180ms ease, box-shadow 180ms ease;
  }

  .hud-dot.lit {
    background: var(--accent);
    box-shadow: 0 0 calc(6px + var(--level, 0) * 8px) var(--accent);
  }

  .hud-dot.loading {
    background: #f59e0b;
    box-shadow: 0 0 8px rgba(245, 158, 11, 0.7);
  }

  .hud-action {
    font-weight: 600;
  }

  .hud-sep {
    opacity: 0.62;
    font-weight: 500;
  }

  .hud-divider {
    width: 1px;
    height: 11px;
    background: rgba(255, 255, 255, 0.16);
    flex-shrink: 0;
  }

  .hud-time {
    font-size: 10.5px;
    font-weight: 600;
    letter-spacing: 0.02em;
  }

  @keyframes hud-in {
    from {
      opacity: 0;
      transform: translate(-50%, 4px);
    }
    to {
      opacity: 1;
      transform: translate(-50%, 0);
    }
  }

  .tonearm {
    position: absolute;
    top: -46px;
    right: 4px;
    width: 78px;
    height: 205px;
    transform-origin: 48px 26px;
    transition: transform 650ms cubic-bezier(0.22, 1, 0.36, 1), filter 180ms ease;
    pointer-events: none;
    z-index: 8;
  }

  .tonearm.scrubbing {
    transition: transform 45ms linear, filter 180ms ease;
    filter: drop-shadow(0 6px 12px rgba(0, 0, 0, 0.48));
  }

  .arm-pivot {
    position: absolute;
    top: 10px;
    left: 32px;
    width: 32px;
    height: 32px;
    border-radius: 50%;
    background: radial-gradient(circle at 35% 30%, #e5e7eb, #4b5563 65%, #111827);
    box-shadow: 0 8px 18px rgba(0, 0, 0, 0.5);
  }

  .arm-rod {
    position: absolute;
    top: 30px;
    left: 44px;
    width: 6px;
    height: 150px;
    border-radius: 999px;
    background: linear-gradient(90deg, #9ca3af, #f3f4f6 45%, #4b5563);
    transform: rotate(12deg);
    transform-origin: top center;
    box-shadow: 4px 10px 16px rgba(0, 0, 0, 0.45);
  }

  .arm-headshell {
    position: absolute;
    top: 165px;
    left: 4px;
    width: 24px;
    height: 40px;
    border-radius: 4px;
    background: linear-gradient(135deg, #27272a, #09090b);
    border: 1px solid rgba(255, 255, 255, 0.16);
    transform: rotate(28deg);
    box-shadow: 0 8px 14px rgba(0, 0, 0, 0.55);
  }

  .stylus-led {
    position: absolute;
    bottom: 6px;
    left: 50%;
    transform: translateX(-50%);
    width: 5px;
    height: 5px;
    border-radius: 50%;
    background: #52525b;
    transition: background-color 220ms ease;
  }

  .stylus-led.lit {
    background: var(--accent);
    box-shadow: 0 0 calc(6px + var(--level, 0) * 10px + var(--peak, 0) * 8px) var(--accent);
  }

  @media (hover: none), (max-width: 900px) {
    .vinyl-platter {
      touch-action: pan-y;
    }
  }

  @media (max-width: 900px) {
    .hide-touch {
      display: none;
    }

    .turntable-shell {
      display: flex;
      flex-direction: column;
      overflow-y: auto;
      overflow-x: hidden;
      overscroll-behavior-y: contain;
      -webkit-overflow-scrolling: touch;
      touch-action: pan-y;
    }

    .right-stage {
      order: 1;
      margin-left: 0;
      clip-path: none;
      overflow: visible;
      padding: calc(314px + env(safe-area-inset-top, 0px) + var(--banner-offset, 0px)) 18px 22px;
      align-items: flex-start;
      justify-content: center;
      flex-shrink: 0;
    }

    .right-stage::before {
      content: "";
      position: absolute;
      inset: 0 0 auto 0;
      height: calc(198px + env(safe-area-inset-top, 0px) + var(--banner-offset, 0px));
      background: var(--deck-bg);
      clip-path: polygon(0 0, 100% 0, 100% 62%, 0 100%);
      z-index: 1;
      pointer-events: none;
    }

    .right-stage :global(:focus-visible) {
    outline-color: var(--stage-accent, var(--accent));
  }

  .stage-watermark {
      font-size: 62px;
      bottom: 6px;
      right: 8px;
    }

    .stage-content {
      max-width: 540px;
      gap: 14px;
    }

    .stage-content.lyrics-mode {
      height: min(380px, 52dvh);
      max-height: 52dvh;
      padding-top: 0;
    }

    .crate-peek {
      display: none;
    }

    .platter-anchor {
      display: block;
      left: 50%;
      top: calc(184px + env(safe-area-inset-top, 0px) + var(--banner-offset, 0px));
      transform: translate(-50%, -50%);
      width: 224px;
      height: 224px;
      z-index: 7;
    }

    .vinyl-aura {
      inset: -22px;
      filter: blur(22px);
    }

    .vinyl-aura.active {
      opacity: calc(0.18 + var(--bass, 0) * 0.4 + var(--level, 0) * 0.16);
    }

    .vinyl-platter {
      box-shadow:
        0 22px 46px rgba(0, 0, 0, 0.68),
        0 0 0 2px rgba(255, 255, 255, 0.08),
        0 0 0 8px rgba(8, 9, 12, 0.88),
        0 0 0 9px rgba(255, 255, 255, 0.07),
        inset 0 0 0 2px rgba(255, 255, 255, calc(0.08 + var(--peak, 0) * 0.14));
    }

    .vinyl-grooves {
      inset: 10px;
    }

    .groove-active {
      stroke-width: 1.85;
    }

    .pill-main,
    .pill-ghost {
      min-height: 40px;
    }

    .desktop-only {
      display: none;
    }

    .mobile-scrubber {
      display: flex;
      width: 100%;
      padding: 2px 0;
    }

    .mobile-scrubber :global(.time) {
      color: var(--stage-muted);
    }

    .mobile-scrubber :global(.bar) {
      background: var(--stage-border);
    }

    .mobile-scrubber :global(.bar.hovered) {
      background: var(--stage-wave-hover);
    }

    .mobile-scrubber :global(.bar.played) {
      background: var(--stage-accent);
    }

    .mobile-transport-bar {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 8px;
      padding: 4px 2px;
    }

    .mt-btn {
      width: 42px;
      height: 42px;
      border-radius: 50%;
      display: grid;
      place-items: center;
      color: var(--stage-text);
      border: 1px solid var(--stage-border);
      background: var(--stage-control-bg);
      transition: transform 110ms ease, color 130ms ease, border-color 130ms ease;
    }

    .mt-btn:active {
      transform: scale(0.92);
    }

    .mt-btn.active {
      color: var(--stage-accent);
      border-color: var(--stage-accent);
      background: var(--stage-accent-soft);
    }

    .mt-play {
      width: 54px;
      height: 54px;
      border-radius: 50%;
      display: grid;
      place-items: center;
      background: var(--stage-btn-bg);
      color: var(--stage-btn-text);
      box-shadow: 0 10px 24px rgba(0, 0, 0, 0.22);
      transition: transform 110ms ease;
    }

    .mt-play:active {
      transform: scale(0.94);
    }

    .vinyl-label {
      padding: 6px;
      box-shadow:
        0 0 0 3px #0c0d10,
        0 0 calc(12px + var(--bass, 0) * 18px) rgba(0, 0, 0, 0.52);
    }

    .vinyl-label > :global(.art-box) {
      width: 92px !important;
      height: 92px !important;
    }

    .spindle {
      width: 12px;
      height: 12px;
    }

    .vinyl-hud {
      bottom: -16px;
      font-size: 10px;
      padding: 4px 10px;
    }

    .tonearm {
      top: -24px;
      right: -10px;
      width: 66px;
      height: 164px;
      transform-origin: 40px 22px;
    }

    .arm-pivot {
      top: 6px;
      left: 25px;
      width: 26px;
      height: 26px;
    }

    .arm-rod {
      top: 23px;
      left: 35px;
      width: 5px;
      height: 122px;
    }

    .arm-headshell {
      top: 132px;
      left: 4px;
      width: 21px;
      height: 34px;
    }

    .left-chassis {
      order: 2;
      flex: 0 0 auto;
      height: auto;
      padding-right: 0;
      min-height: 280px;
    }
  }
</style>
