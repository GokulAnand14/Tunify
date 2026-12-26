<script lang="ts">
  import type { SponsorSegment } from "@tunify/shared-types";
  import { formatDuration } from "../format";

  interface Props {
    trackId?: string;
    positionSecs: number;
    durationSecs: number;
    disabled?: boolean;
    sponsorSegments?: SponsorSegment[];
    onSeek: (secs: number) => void;
  }

  let {
    trackId = "",
    positionSecs,
    durationSecs,
    disabled = false,
    sponsorSegments = [],
    onSeek,
  }: Props = $props();

  const BAR_COUNT = 68;

  let containerEl = $state<HTMLDivElement | null>(null);
  let dragging = $state(false);
  let hoverRatio = $state<number | null>(null);
  let dragRatio = $state(0);

  let bars = $derived.by(() => {
    let seed = 2166136261;
    const key = trackId || "tunify-idle-deck";
    for (let i = 0; i < key.length; i++) {
      seed ^= key.charCodeAt(i);
      seed = Math.imul(seed, 16777619);
    }
    const out: number[] = [];
    for (let i = 0; i < BAR_COUNT; i++) {
      seed ^= seed << 13;
      seed ^= seed >>> 17;
      seed ^= seed << 5;
      const raw = ((seed >>> 0) % 100) / 100;
      const env = Math.sin(((i + 2) / (BAR_COUNT + 3)) * Math.PI);
      out.push(Math.round((0.18 + raw * 0.62) * (0.55 + env * 0.55) * 100));
    }
    return out;
  });

  let hoveredSegment = $derived.by(() => {
    if (hoverRatio === null || durationSecs <= 0 || sponsorSegments.length === 0) return null;
    const secs = hoverRatio * durationSecs;
    return sponsorSegments.find((seg) => secs >= seg.start_secs && secs <= seg.end_secs) ?? null;
  });
  let safeDuration = $derived(Math.max(durationSecs, 1));
  let activeRatio = $derived(
    dragging ? dragRatio : Math.min(Math.max(positionSecs / safeDuration, 0), 1),
  );

  function ratioFromPointer(clientX: number): number {
    if (!containerEl) return 0;
    const rect = containerEl.getBoundingClientRect();
    if (rect.width <= 0) return 0;
    return Math.min(Math.max((clientX - rect.left) / rect.width, 0), 1);
  }

  function handlePointerDown(e: PointerEvent) {
    if (disabled || durationSecs <= 0) return;
    dragging = true;
    dragRatio = ratioFromPointer(e.clientX);
    if (e.pointerType !== "touch") hoverRatio = dragRatio;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }

  function handlePointerMove(e: PointerEvent) {
    const r = ratioFromPointer(e.clientX);
    if (e.pointerType !== "touch") hoverRatio = r;
    if (dragging) dragRatio = r;
  }

  function handlePointerUp(e: PointerEvent) {
    if (!dragging) return;
    const finalRatio = ratioFromPointer(e.clientX);
    dragging = false;
    if (e.pointerType === "touch") hoverRatio = null;
    onSeek(finalRatio * durationSecs);
  }

  function handlePointerCancel() {
    dragging = false;
    hoverRatio = null;
  }
</script>

<div class="wave-wrap" class:disabled>
  <span class="time mono">{formatDuration(dragging ? dragRatio * durationSecs : positionSecs)}</span>

  <div
    bind:this={containerEl}
    class="bars-track"
    role="slider"
    tabindex={disabled ? -1 : 0}
    aria-label="Track progress"
    aria-valuemin={0}
    aria-valuemax={Math.round(durationSecs)}
    aria-valuenow={Math.round(positionSecs)}
    onpointerdown={handlePointerDown}
    onpointermove={handlePointerMove}
    onpointerleave={() => (hoverRatio = null)}
    onpointerup={handlePointerUp}
    onpointercancel={handlePointerCancel}
    onkeydown={(e) => {
      if (disabled || durationSecs <= 0) return;
      if (e.key === "ArrowRight") {
        e.preventDefault();
        e.stopPropagation();
        onSeek(Math.min(durationSecs, positionSecs + 5));
      }
      if (e.key === "ArrowLeft") {
        e.preventDefault();
        e.stopPropagation();
        onSeek(Math.max(0, positionSecs - 5));
      }
    }}
  >
    {#each bars as heightPct, i (i)}
      {@const barRatio = (i + 0.5) / BAR_COUNT}
      {@const isPlayed = barRatio <= activeRatio}
      {@const isHovered = hoverRatio !== null && barRatio <= hoverRatio && !isPlayed}
      <span
        class="bar"
        class:played={isPlayed}
        class:hovered={isHovered}
        style={`height:${Math.max(14, Math.min(100, heightPct))}%`}
      ></span>
    {/each}

    {#if sponsorSegments.length > 0 && durationSecs > 0}
      <div class="sb-overlay">
        {#each sponsorSegments as seg}
          {@const leftPct = Math.max(0, (seg.start_secs / durationSecs) * 100)}
          {@const widthPct = Math.max(1, ((seg.end_secs - seg.start_secs) / durationSecs) * 100)}
          <span
            class="sb-mark"
            data-tip={`Auto-skip [${seg.category}]`}
            style={`left:${leftPct}%;width:${widthPct}%;`}
          ></span>
        {/each}
      </div>
    {/if}

    {#if hoverRatio !== null && !disabled && durationSecs > 0}
      <span
        class="hover-tip mono"
        class:has-sb={Boolean(hoveredSegment)}
        style={`left: clamp(32px, ${hoverRatio * 100}%, calc(100% - 32px));`}
      >
        {formatDuration(hoverRatio * durationSecs)}{#if hoveredSegment} · skip [{hoveredSegment.category}]{/if}
      </span>
    {/if}
  </div>

  <span class="time mono">{formatDuration(durationSecs)}</span>
</div>

<style>
  .wave-wrap {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 10px;
  }

  .wave-wrap.disabled {
    opacity: 0.45;
  }

  .time {
    font-size: 11px;
    color: var(--deck-muted);
    min-width: 36px;
    text-align: center;
  }

  .bars-track {
    position: relative;
    flex: 1;
    height: 30px;
    display: flex;
    align-items: flex-end;
    gap: 2px;
    cursor: pointer;
    padding-bottom: 2px;
    touch-action: none;
  }

  .bar {
    flex: 1;
    min-width: 2px;
    border-radius: 1.5px 1.5px 0 0;
    background: rgba(242, 239, 233, 0.16);
    transition: background-color 80ms linear, transform 120ms ease;
  }

  .bar.hovered {
    background: rgba(235, 50, 35, 0.45);
  }

  .bar.played {
    background: var(--accent);
  }

  .bars-track:hover .bar {
    transform: scaleY(1.04);
  }

  .sb-overlay {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    height: 2px;
    pointer-events: none;
  }

  .sb-mark {
    position: absolute;
    height: 2px;
    background: #fbbf24;
    opacity: 0.85;
  }

  .hover-tip {
    position: absolute;
    bottom: 34px;
    transform: translateX(-50%);
    background: rgba(14, 15, 19, 0.96);
    color: var(--deck-text);
    border: 1px solid var(--deck-border-strong);
    border-radius: 6px;
    padding: 3px 7px;
    font-size: 10.5px;
    pointer-events: none;
    white-space: nowrap;
    z-index: 6;
    box-shadow: 0 8px 20px rgba(0, 0, 0, 0.45);
  }

  .hover-tip.has-sb {
    border-color: rgba(251, 191, 36, 0.55);
    color: #fde68a;
  }

  @media (hover: none), (max-width: 900px) {
    .wave-wrap {
      gap: 8px;
    }

    .time {
      font-size: 10.5px;
      min-width: 32px;
    }

    .bars-track {
      height: 22px;
    }

    .hover-tip {
      bottom: 28px;
    }
  }
</style>
