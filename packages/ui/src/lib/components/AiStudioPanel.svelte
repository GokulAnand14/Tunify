<script lang="ts">
  import {
    AlertTriangle,
    ArrowLeft,
    CheckCircle2,
    Info,
    ListPlus,
    Play,
    Sparkles,
    X,
  } from "lucide-svelte";
  import type { AiPlaylistSuggestion, Track } from "@tunify/shared-types";
  import { tunifyApi } from "../api";
  import TrackRow from "./TrackRow.svelte";

  interface Props {
    likedIds: Set<string>;
    modelName?: string;
    onPlayList: (tracks: Track[], startIndex: number) => void;
    onEnqueue: (track: Track, playNext: boolean) => void;
    onToggleLike: (track: Track) => void;
    onStartRadio: (track: Track) => void;
    onPlaylistCreated: () => Promise<void> | void;
    onBack?: () => void;
  }

  let {
    likedIds,
    modelName = "",
    onPlayList,
    onEnqueue,
    onToggleLike,
    onStartRadio,
    onPlaylistCreated,
    onBack,
  }: Props = $props();

  let prompt = $state("");
  let suggestion = $state<AiPlaylistSuggestion | null>(null);
  let generatedTracks = $state<Track[]>([]);
  let smartQueueTracks = $state<Track[]>([]);
  let busy = $state(false);
  let error = $state("");
  let statusMsg = $state("");

  async function generatePlaylist() {
    if (!prompt.trim()) return;
    busy = true;
    error = "";
    statusMsg = "";
    try {
      const res = await tunifyApi.aiGeneratePlaylist(prompt.trim());
      suggestion = res.suggestion;
      generatedTracks = res.tracks;
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  async function saveGeneratedPlaylist() {
    if (!suggestion || generatedTracks.length === 0) return;
    busy = true;
    error = "";
    statusMsg = "";
    try {
      const pl = await tunifyApi.createPlaylist(
        suggestion.playlist_name,
        suggestion.description,
      );
      for (const t of generatedTracks) {
        await tunifyApi.addTrackToPlaylist(pl.id, t);
      }
      await onPlaylistCreated();
      statusMsg = `Saved "${suggestion.playlist_name}" (${generatedTracks.length} tracks) to Library.`;
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  async function runSmartQueue() {
    busy = true;
    error = "";
    statusMsg = "";
    try {
      smartQueueTracks = await tunifyApi.aiSuggestNext(6);
      if (smartQueueTracks.length === 0) {
        statusMsg = "No queue suggestions returned. Play a track first so AI has context.";
      }
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }
</script>

<section class="ai-studio">
  <div class="ai-banner">
    <div class="banner-wedge" aria-hidden="true"></div>
    <div class="banner-wm" aria-hidden="true">NIM AI</div>

    <div class="banner-row">
      <div class="banner-titles">
        <span class="eyebrow mono">NVIDIA NIM ASSISTANT</span>
        <h2>AI Studio</h2>
      </div>

      <div class="banner-actions">
        <button type="button" class="pill-btn" disabled={busy} onclick={runSmartQueue}>
          <Sparkles size={13} />
          <span>Suggest next from queue</span>
        </button>
        {#if onBack}
          <button type="button" class="pill-btn" onclick={onBack}>
            <ArrowLeft size={13} />
            <span>Deck</span>
          </button>
        {/if}
      </div>
    </div>
  </div>

  <form
    class="prompt-box card"
    onsubmit={(e) => {
      e.preventDefault();
      generatePlaylist();
    }}
  >
    <input
      type="text"
      placeholder="Describe a mood, tempo, or scene (e.g. rainy Tokyo night drive synthwave)..."
      bind:value={prompt}
    />
    <button class="btn-primary" type="submit" disabled={busy || !prompt.trim()}>
      <Sparkles size={14} />
      {busy ? "Generating..." : "Build playlist"}
    </button>
  </form>

  {#if error}
    <div class="info-box err" role="alert">
      <span class="info-box-icon" aria-hidden="true">
        <AlertTriangle size={15} />
      </span>
      <div class="info-box-body">
        <span class="info-box-title">AI request failed</span>
        <p class="info-box-copy">{error}</p>
      </div>
      <button
        type="button"
        class="info-box-close"
        onclick={() => (error = "")}
        aria-label="Dismiss error"
      >
        <X size={14} />
      </button>
    </div>
  {/if}

  {#if statusMsg}
    <div class="info-box ok" role="status">
      <span class="info-box-icon" aria-hidden="true">
        <CheckCircle2 size={15} />
      </span>
      <div class="info-box-body">
        <p class="info-box-copy">{statusMsg}</p>
      </div>
      <button
        type="button"
        class="info-box-close"
        onclick={() => (statusMsg = "")}
        aria-label="Dismiss notice"
      >
        <X size={14} />
      </button>
    </div>
  {/if}

  {#if !suggestion && smartQueueTracks.length === 0 && !busy}
    <div class="info-box info">
      <span class="info-box-icon" aria-hidden="true">
        <Info size={15} />
      </span>
      <div class="info-box-body">
        <span class="info-box-title">
          Ready with {modelName || "NVIDIA NIM"}
        </span>
        <p class="info-box-copy">
          Describe a vibe above to build a matched YouTube Music playlist, or use "Suggest next from queue" to extend what is currently spinning. All requests are logged in Signal Inspector.
        </p>
      </div>
    </div>
  {/if}

  {#if suggestion}
    <div class="card result-box">
      <div class="res-head">
        <div>
          <h3>{suggestion.playlist_name}</h3>
          <p class="sub">{suggestion.description}</p>
        </div>
        <div class="res-actions">
          <button
            class="btn-primary"
            disabled={generatedTracks.length === 0}
            onclick={() => onPlayList(generatedTracks, 0)}
          >
            <Play size={14} fill="currentColor" />
            Play all
          </button>
          <button
            class="btn-ghost"
            disabled={busy || generatedTracks.length === 0}
            onclick={saveGeneratedPlaylist}
          >
            <ListPlus size={14} />
            Save to library
          </button>
        </div>
      </div>

      <div class="track-list">
        {#each generatedTracks as track, idx (track.id)}
          <TrackRow
            {track}
            liked={likedIds.has(track.id)}
            onPlay={() => onPlayList(generatedTracks, idx)}
            {onEnqueue}
            {onToggleLike}
            {onStartRadio}
          />
        {/each}
      </div>
    </div>
  {/if}

  {#if smartQueueTracks.length > 0}
    <div class="card result-box">
      <h3>Smart Up Next suggestions</h3>
      <div class="track-list">
        {#each smartQueueTracks as track, idx (track.id)}
          <TrackRow
            {track}
            liked={likedIds.has(track.id)}
            onPlay={() => onPlayList(smartQueueTracks, idx)}
            {onEnqueue}
            {onToggleLike}
            {onStartRadio}
          />
        {/each}
      </div>
    </div>
  {/if}
</section>

<style>
  .ai-studio {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .ai-banner {
    position: relative;
    overflow: hidden;
    padding: 20px 22px;
    border-radius: 14px;
    background: linear-gradient(135deg, var(--deck-surface) 0%, var(--deck-bg) 100%);
    border: 1px solid var(--deck-border-strong);
  }

  .banner-wedge {
    position: absolute;
    top: 0;
    right: -24px;
    width: 190px;
    height: 100%;
    background: linear-gradient(155deg, rgba(235, 50, 35, 0.13), transparent 70%);
    clip-path: polygon(36% 0, 100% 0, 100% 100%, 0 100%);
    pointer-events: none;
  }

  .banner-wm {
    position: absolute;
    right: 14px;
    bottom: -6px;
    font-family: var(--font-display);
    font-weight: 800;
    font-size: 68px;
    line-height: 0.85;
    letter-spacing: -0.02em;
    color: rgba(255, 255, 255, 0.03);
    pointer-events: none;
    user-select: none;
  }

  .banner-row {
    position: relative;
    z-index: 2;
    display: flex;
    align-items: flex-end;
    justify-content: space-between;
    gap: 14px;
    flex-wrap: wrap;
  }

  .banner-titles {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .eyebrow {
    font-size: 10px;
    font-weight: 700;
    letter-spacing: 0.12em;
    color: var(--accent);
  }

  h2,
  h3 {
    margin: 0;
  }

  h2 {
    font-family: var(--font-display);
    font-size: 24px;
    font-weight: 700;
    letter-spacing: -0.015em;
  }

  .banner-actions {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }

  .pill-btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    font-weight: 500;
    padding: 7px 13px;
    border-radius: 999px;
    border: 1px solid var(--deck-border-strong);
    background: rgba(255, 255, 255, 0.04);
    color: var(--deck-text);
    transition: border-color 140ms ease, background-color 140ms ease;
  }

  .pill-btn:hover:not(:disabled) {
    background: rgba(255, 255, 255, 0.1);
    border-color: rgba(255, 255, 255, 0.28);
  }

  .pill-btn:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }

  .sub {
    margin: 4px 0 0;
    color: var(--deck-muted);
    font-size: 13px;
  }

  .prompt-box {
    display: flex;
    gap: 10px;
    padding: 10px;
  }

  .prompt-box input {
    flex: 1;
    min-width: 0;
    background: var(--deck-bg);
    border: 1px solid var(--deck-border);
    border-radius: var(--radius-sm);
    padding: 9px 12px;
  }

  .result-box {
    padding: 14px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .res-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    flex-wrap: wrap;
    gap: 10px;
  }

  .res-actions {
    display: flex;
    gap: 8px;
  }

  .track-list {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  @media (max-width: 600px) {
    .ai-banner {
      padding: 16px;
    }

    .banner-wm {
      font-size: 46px;
    }

    .pill-btn {
      min-height: 38px;
    }

    .prompt-box {
      flex-direction: column;
      align-items: stretch;
    }

    .prompt-box .btn-primary {
      justify-content: center;
      min-height: 40px;
    }

    .res-actions {
      width: 100%;
      flex-wrap: wrap;
    }

    .res-actions > button {
      flex: 1;
      justify-content: center;
      min-height: 38px;
    }
  }
</style>
