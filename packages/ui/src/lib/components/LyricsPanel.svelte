<script lang="ts">
  import { onDestroy } from "svelte";
  import { Sparkles } from "lucide-svelte";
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
  onwheel={handleUserScrollInteraction}
>
  {#if !track}
    <p class="empty">No track playing.</p>
  {:else if loading}
    <p class="empty">Fetching lyrics...</p>
  {:else if !lyrics || lyrics.source === "none"}
    <p class="empty">No lyrics found for {track.title}.</p>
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
      <p class="err">{aiError}</p>
    {/if}
    {#if aiNotes}
      <div class="ai-notes card">{aiNotes}</div>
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
    overscroll-behavior: contain;
    padding: 4px 6px 24px 2px;
  }

  .empty {
    color: var(--stage-muted, var(--text-muted));
    font-size: 13px;
  }

  .source-bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }

  .ai-tools {
    display: flex;
    gap: 6px;
    align-items: center;
  }

  .ai-tools input {
    background: rgba(128, 128, 128, 0.12);
    border: 1px solid var(--stage-border, var(--border-subtle));
    color: var(--stage-text, var(--text-primary));
    border-radius: var(--radius-sm);
    padding: 5px 8px;
    font-size: 12px;
    width: 170px;
  }

  .ai-notes {
    padding: 10px 12px;
    font-size: 13px;
    white-space: pre-wrap;
    border-color: rgba(245, 158, 11, 0.35);
    color: var(--stage-text, var(--text-primary));
  }

  .err {
    color: var(--danger);
    font-size: 12px;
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
    transition: color 160ms ease, transform 160ms ease, opacity 160ms ease;
    padding: 3px 6px;
    border-radius: 6px;
  }

  .line:hover {
    color: var(--stage-text, var(--text-primary));
    background: rgba(128, 128, 128, 0.08);
  }

  .line.current {
    color: var(--accent);
    font-weight: 700;
    transform: translateX(3px);
  }

  .line.past {
    opacity: 0.56;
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
