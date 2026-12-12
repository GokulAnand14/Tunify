<script lang="ts">
  import { ListPlus, Play, Sparkles } from "lucide-svelte";
  import type { AiPlaylistSuggestion, Track } from "@tunify/shared-types";
  import { tunifyApi } from "../api";
  import TrackRow from "./TrackRow.svelte";

  interface Props {
    likedIds: Set<string>;
    onPlayList: (tracks: Track[], startIndex: number) => void;
    onEnqueue: (track: Track, playNext: boolean) => void;
    onToggleLike: (track: Track) => void;
    onStartRadio: (track: Track) => void;
    onPlaylistCreated: () => void;
  }

  let {
    likedIds,
    onPlayList,
    onEnqueue,
    onToggleLike,
    onStartRadio,
    onPlaylistCreated,
  }: Props = $props();

  let prompt = $state("");
  let suggestion = $state<AiPlaylistSuggestion | null>(null);
  let generatedTracks = $state<Track[]>([]);
  let smartQueueTracks = $state<Track[]>([]);
  let busy = $state(false);
  let error = $state("");

  async function generatePlaylist() {
    if (!prompt.trim()) return;
    busy = true;
    error = "";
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
    try {
      const pl = await tunifyApi.createPlaylist(
        suggestion.playlist_name,
        suggestion.description,
      );
      for (const t of generatedTracks) {
        await tunifyApi.addTrackToPlaylist(pl.id, t);
      }
      onPlaylistCreated();
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  async function runSmartQueue() {
    busy = true;
    error = "";
    try {
      smartQueueTracks = await tunifyApi.aiSuggestNext(6);
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }
</script>

<section class="ai-studio">
  <div class="head">
    <h2>AI Studio</h2>
    <button class="btn-ghost" disabled={busy} onclick={runSmartQueue}>
      <Sparkles size={14} />
      Suggest next from queue
    </button>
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
    <p class="err">{error}</p>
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

  .head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    flex-wrap: wrap;
    gap: 10px;
  }

  h2,
  h3 {
    margin: 0;
  }

  .sub {
    margin: 4px 0 0;
    color: var(--text-muted);
    font-size: 13px;
  }

  .prompt-box {
    display: flex;
    gap: 10px;
    padding: 10px;
  }

  .prompt-box input {
    flex: 1;
    background: var(--bg-base);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    padding: 9px 12px;
  }

  .err {
    color: var(--danger);
    margin: 0;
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
