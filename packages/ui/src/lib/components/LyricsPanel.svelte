<script lang="ts">
  import { onDestroy } from "svelte";
  import { AlertTriangle, Info, Sparkles, X } from "lucide-svelte";
  import type { LyricsResult, Track } from "@tunify/shared-types";
  import { tunifyApi } from "../api";

  interface Props {
    track?: Track;
    lyrics?: LyricsResult;
    positionSecs: number;
    aiEnabled: boolean;
    loading: boolean;
    onSeek: (secs: number) => void;
  }

  let { track, lyrics, positionSecs, aiEnabled, loading, onSeek }: Props = $props();

  let targetLang = $state("");
  let aiNotes = $state("");
  let aiBusy = $state(false);
  let aiError = $state("");
  let panelEl = $state<HTMLDivElement | null>(null);
  let linesEl = $state<HTMLDivElement | null>(null);
  let hoveringLines = $state(false);
  let userScrolling = $state(false);
  let userScrollTimer: ReturnType<typeof setTimeout> | null = null;

  function handleUserScrollInteraction() {
    userScrolling = true;
    if (userScrollTimer !== null) clearTimeout(userScrollTimer);
    userScrollTimer = setTimeout(() => {
      userScrolling = false;
      userScrollTimer = null;
    }, 2600);
  }

  onDestroy(() => {
    if (userScrollTimer !== null) clearTimeout(userScrollTimer);
  });

  let activeIndex = $derived.by(() => {
    if (!lyrics || lyrics.synced_lines.length === 0) return -1;
    let idx = -1;
    for (let i = 0; i < lyrics.synced_lines.length; i++) {
      if (lyrics.synced_lines[i].time_secs <= positionSecs + 0.25) {
        idx = i;
      } else {
        break;
      }
    }
    return idx;
  });

  $effect(() => {
    track?.id;
    aiNotes = "";
    aiError = "";
  });

  $effect(() => {
    const idx = activeIndex;
    if (idx < 0 || hoveringLines || userScrolling || !linesEl || !panelEl) return;
    const row = linesEl.querySelector<HTMLElement>(`[data-line-idx="${idx}"]`);
    if (!row) return;
    const panelRect = panelEl.getBoundingClientRect();
    const rowRect = row.getBoundingClientRect();
    const delta = rowRect.top - panelRect.top - (panelEl.clientHeight / 2 - row.clientHeight / 2);
    const targetTop = Math.max(0, panelEl.scrollTop + delta);
    panelEl.scrollTo({ top: targetTop, behavior: "smooth" });
  });

  async function runLyricsAi() {
    if (!track || !lyrics) return;
    const rawText =
      lyrics.synced_lines.length > 0
        ? lyrics.synced_lines.map((l) => l.text).join("\n")
        : (lyrics.plain_lyrics ?? "");
    if (!rawText) return;
    aiBusy = true;
    aiError = "";
    try {
      aiNotes = await tunifyApi.aiAnalyzeLyrics(
        track,
        rawText,
        targetLang.trim() || undefined,
      );
    } catch (e) {
      aiError = String(e);
    } finally {
      aiBusy = false;
    }
  }
</script>

<div
  class="lyrics-panel"
  role="region"
  aria-label="Lyrics panel"
  bind:this={panelEl}
  ontouchstart={handleUserScrollInteraction}
  onpointerdown={handleUserScrollInteraction}
  onwheel={handleUserScrollInteraction}
>
  {#if !track}
    <div class="stage-empty-box">
      <Info size={15} />
      <span>No track playing. Pick a track to view synced lyrics.</span>
    </div>
  {:else if loading}
    <div class="stage-empty-box">
      <Info size={15} />
      <span>Fetching lyrics...</span>
    </div>
  {:else if !lyrics || lyrics.source === "none"}
    <div class="stage-empty-box">
      <Info size={15} />
      <span>No lyrics found for {track.title}.</span>
    </div>
  {:else}
    <div class="source-bar">
      <span class="badge-ok">Source: {lyrics.source}</span>
      {#if aiEnabled}
        <div class="ai-tools">
          <input
            type="text"
            placeholder="Language (blank = summary)"
            bind:value={targetLang}
          />
          <button class="btn-ghost" disabled={aiBusy} onclick={runLyricsAi}>
            <Sparkles size={13} />
            {aiBusy ? "Running..." : "AI Insights"}
          </button>
        </div>
      {/if}
    </div>

    {#if aiError}
      <div class="stage-err-box" role="alert">
        <AlertTriangle size={14} />
        <span class="stage-err-text">{aiError}</span>
        <button
          type="button"
          class="stage-box-close"
          onclick={() => (aiError = "")}
          aria-label="Dismiss lyrics error"
        >
          <X size={13} />
        </button>
      </div>
    {/if}
    {#if aiNotes}
      <div class="ai-notes">
        <div class="ai-notes-head">
          <span class="ai-notes-title mono">
            <Sparkles size={12} />
            <span>AI LYRIC INSIGHTS</span>
          </span>
          <button
            type="button"
            class="stage-box-close"
            onclick={() => (aiNotes = "")}
            aria-label="Close AI insights"
          >
            <X size={13} />
          </button>
        </div>
        <div class="ai-notes-body">{aiNotes}</div>
      </div>
    {/if}

    {#if lyrics.synced_lines.length > 0}
      <div
        class="lines"
        role="region"
        aria-label="Synced lyrics"
        bind:this={linesEl}
        onmouseenter={() => (hoveringLines = true)}
        onmouseleave={() => (hoveringLines = false)}
      >
        {#each lyrics.synced_lines as line, i (i)}
          <button
            type="button"
            class="line"
            class:current={i === activeIndex}
            class:past={i < activeIndex}
            aria-current={i === activeIndex ? "true" : undefined}
            data-line-idx={i}
            onclick={() => onSeek(line.time_secs)}
          >
            {line.text}
          </button>
        {/each}
      </div>
    {:else if lyrics.plain_lyrics}
      <pre class="plain">{lyrics.plain_lyrics}</pre>
    {/if}
  {/if}
</div>

<style>
  .lyrics-panel {
    display: flex;
    flex-direction: column;
    gap: 12px;
    height: 100%;
    overflow-y: auto;
    overscroll-behavior: auto;
    -webkit-overflow-scrolling: touch;
    padding: 4px 6px 24px 2px;
  }

  .lyrics-panel::-webkit-scrollbar-thumb {
    background: var(--stage-border, rgba(242, 239, 233, 0.14));
  }

  .stage-empty-box {
    display: flex;
    align-items: center;
    gap: 9px;
    padding: 13px 14px;
    border-radius: var(--radius-md);
    background: var(--stage-surface);
    border: 1px solid var(--stage-border);
    color: var(--stage-muted);
    font-size: 13px;
    line-height: 1.45;
  }

  .source-bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }

  .source-bar .badge-ok {
    background: var(--stage-badge-ok-bg, var(--signal-ok-soft));
    color: var(--stage-badge-ok-text, var(--signal-ok));
  }

  .ai-tools {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    align-items: center;
  }

  .ai-tools input {
    background: var(--stage-input-bg, rgba(128, 128, 128, 0.12));
    border: 1px solid var(--stage-border, var(--border-subtle));
    color: var(--stage-text, var(--text-primary));
    border-radius: var(--radius-sm);
    padding: 5px 8px;
    font-size: 12px;
    width: 168px;
    min-width: 120px;
  }

  .ai-tools input::placeholder {
    color: var(--stage-muted, var(--text-muted));
    opacity: 0.9;
  }

  .ai-tools input:focus {
    border-color: var(--stage-accent, var(--accent));
  }

  .ai-tools .btn-ghost {
    background: var(--stage-control-bg, var(--deck-surface-hi));
    color: var(--stage-text, var(--deck-text));
    border-color: var(--stage-border, var(--deck-border));
  }

  .ai-tools .btn-ghost:hover:not(:disabled) {
    background: var(--stage-control-hover, rgba(242, 239, 233, 0.12));
    border-color: var(--stage-accent, var(--deck-border-strong));
  }

  .ai-tools .btn-ghost:disabled {
    opacity: 0.55;
    cursor: not-allowed;
  }

  .ai-notes {
    display: flex;
    flex-direction: column;
    gap: 7px;
    padding: 11px 13px;
    border-radius: var(--radius-md);
    background: var(--stage-surface);
    border: 1px solid var(--stage-border);
    color: var(--stage-text);
  }

  .ai-notes-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }

  .ai-notes-title {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 10px;
    font-weight: 700;
    letter-spacing: 0.09em;
    color: var(--stage-accent);
  }

  .ai-notes-body {
    font-size: 12.5px;
    line-height: 1.55;
    white-space: pre-wrap;
    word-break: break-word;
  }

  .stage-err-box {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    padding: 9px 12px;
    border-radius: var(--radius-md);
    background: var(--stage-danger-bg);
    border: 1px solid var(--stage-danger-border, var(--stage-border));
    color: var(--stage-danger);
    font-size: 12px;
    line-height: 1.45;
  }

  .stage-err-text {
    flex: 1;
    min-width: 0;
    word-break: break-word;
  }

  .stage-box-close {
    flex-shrink: 0;
    width: 22px;
    height: 22px;
    border-radius: 6px;
    display: grid;
    place-items: center;
    color: inherit;
    opacity: 0.75;
  }

  .stage-box-close:hover {
    opacity: 1;
    background: var(--stage-control-bg);
  }

  .lines {
    display: flex;
    flex-direction: column;
    gap: 7px;
  }

  .line {
    text-align: left;
    font-size: 15px;
    line-height: 1.5;
    color: var(--stage-muted, var(--text-muted));
    transition: color 160ms ease, transform 160ms ease, opacity 160ms ease, background-color 160ms ease;
    padding: 3px 6px;
    border-radius: 6px;
  }

  .line:hover {
    color: var(--stage-text, var(--text-primary));
    background: var(--stage-line-hover, rgba(128, 128, 128, 0.08));
  }

  .line.current {
    color: var(--stage-accent, var(--accent));
    background: var(--stage-line-active-bg, transparent);
    font-weight: 700;
    transform: translateX(3px);
  }

  .line.current:hover {
    color: var(--stage-accent, var(--accent));
    background: var(--stage-line-active-bg, rgba(128, 128, 128, 0.08));
  }

  .line.past {
    opacity: 0.68;
  }

  .plain {
    white-space: pre-wrap;
    font-family: inherit;
    color: var(--stage-text, var(--text-primary));
    margin: 0;
    line-height: 1.6;
    font-size: 13.5px;
  }
</style>
