<script lang="ts">
  import { Heart, MoreHorizontal } from "lucide-svelte";
  import type { Playlist, Track } from "@tunify/shared-types";
  import { formatArtists, formatDuration } from "../format";
  import { isTouchLayout } from "../platform";
  import TrackArtwork from "./TrackArtwork.svelte";

  export type DeckSource = "queue" | "charts" | "history" | "liked";

  interface Props {
    source: DeckSource;
    tracks: Track[];
    activeTrackId?: string;
    activeQueueIndex?: number;
    likedIds: Set<string>;
    playlists?: Playlist[];
    loading?: boolean;
    onSelectSource: (src: DeckSource) => void;
    onPlayTrack: (tracks: Track[], index: number) => void;
    onEnqueue?: (track: Track, playNext: boolean) => void;
    onToggleLike: (track: Track) => void;
    onStartRadio?: (track: Track) => void;
    onAddToPlaylist?: (playlistId: string, track: Track) => void;
    onContextTrack?: (
      track: Track,
      list: Track[],
      index: number,
      x: number,
      y: number,
    ) => void;
  }

  let {
    source,
    tracks,
    activeTrackId,
    activeQueueIndex,
    likedIds,
    loading = false,
    onSelectSource,
    onPlayTrack,
    onToggleLike,
    onContextTrack,
  }: Props = $props();

  const WATERMARKS: Record<DeckSource, string> = {
    queue: "A SIDE",
    charts: "CHARTS",
    history: "RECENT",
    liked: "FAVORITES",
  };
</script>

<div class="deck-list-pane">
  <div class="deck-tabs">
    <button class:selected={source === "queue"} onclick={() => onSelectSource("queue")}>
      {isTouchLayout() ? "Queue" : "A Side / Queue"}
    </button>
    <button class:selected={source === "charts"} onclick={() => onSelectSource("charts")}>
      Top Charts
    </button>
    <button class:selected={source === "history"} onclick={() => onSelectSource("history")}>
      Recent
    </button>
    <button class:selected={source === "liked"} onclick={() => onSelectSource("liked")}>
      Liked
    </button>
  </div>

  <div class="list-stage">
    <div class="watermark" aria-hidden="true">{WATERMARKS[source]}</div>

    {#if loading && tracks.length === 0}
      <div class="empty-deck">
        <span>Loading tracks...</span>
      </div>
    {:else if tracks.length === 0}
      <div class="empty-deck">
        <span>
          {source === "queue"
            ? isTouchLayout()
              ? "Pick a song from Top Charts or tap Search."
              : "Pick a song from Charts or press / to search."
            : "No tracks in this deck yet."}
        </span>
      </div>
    {:else}
      <div class="rows-scroll">
        {#each tracks as track, idx (`${source}-${track.id}-${idx}`)}
          {@const isActive =
            source === "queue" && activeQueueIndex !== undefined
              ? idx === activeQueueIndex
              : activeTrackId === track.id}
          {@const isLiked = likedIds.has(track.id)}
          <div
            class="deck-row"
            class:active={isActive}
            role="group"
            aria-label={track.title}
            oncontextmenu={(e) => {
              e.preventDefault();
              e.stopPropagation();
              onContextTrack?.(track, tracks, idx, e.clientX, e.clientY);
            }}
          >
            <button
              type="button"
              class="row-main"
              onclick={() => onPlayTrack(tracks, idx)}
            >
              <span class="idx mono">{String(idx + 1).padStart(2, "0")}</span>
              <TrackArtwork
                trackId={track.id}
                src={track.thumbnail_url}
                alt={track.title}
                size={34}
                rounded="5px"
              />
              <div class="meta">
                <span class="title">{track.title}</span>
                <span class="artist">{formatArtists(track.artists)}</span>
              </div>
            </button>

            <div class="row-right">
              <div class="quick-actions">
                <button
                  type="button"
                  class="q-btn"
                  class:liked={isLiked}
                  onclick={() => onToggleLike(track)}
                  aria-label={isLiked ? "Remove like" : "Like"}
                >
                  <Heart size={13} fill={isLiked ? "currentColor" : "none"} />
                </button>
                {#if onContextTrack}
                  <button
                    type="button"
                    class="q-btn"
                    onclick={(e) => {
                      const rect = e.currentTarget.getBoundingClientRect();
                      onContextTrack(track, tracks, idx, rect.left, rect.bottom + 4);
                    }}
                    aria-label="Track options"
                  >
                    <MoreHorizontal size={14} />
                  </button>
                {/if}
              </div>
              <span class="dur mono">{formatDuration(track.duration_secs)}</span>
            </div>
          </div>
        {/each}
      </div>
    {/if}
  </div>
</div>

<style>
  .deck-list-pane {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
    padding: 64px 24px 18px 24px;
    position: relative;
    z-index: 4;
  }

  .deck-tabs {
    display: flex;
    gap: 18px;
    padding-bottom: 14px;
    border-bottom: 1px solid var(--deck-border);
    flex-wrap: wrap;
  }

  .deck-tabs button {
    font-size: 12px;
    font-weight: 500;
    color: var(--deck-muted);
    padding: 4px 0;
    position: relative;
    transition: color 130ms ease;
  }

  .deck-tabs button:hover,
  .deck-tabs button.selected {
    color: var(--deck-text);
  }

  .deck-tabs button.selected::after {
    content: "";
    position: absolute;
    left: 0;
    right: 0;
    bottom: -15px;
    height: 2px;
    background: var(--accent);
  }

  .list-stage {
    position: relative;
    flex: 1;
    min-height: 0;
    margin-top: 16px;
  }

  .watermark {
    position: absolute;
    top: -10px;
    left: -4px;
    font-family: var(--font-display);
    font-weight: 800;
    font-size: clamp(46px, 6.2vw, 76px);
    letter-spacing: -0.02em;
    line-height: 0.9;
    color: rgba(255, 255, 255, 0.035);
    pointer-events: none;
    user-select: none;
    z-index: 0;
  }

  .empty-deck {
    position: relative;
    z-index: 1;
    padding: 36px 8px;
    color: var(--deck-muted);
    font-size: 13px;
  }

  .rows-scroll {
    position: relative;
    z-index: 1;
    height: 100%;
    overflow-y: auto;
    padding-right: 6px;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .deck-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 7px 14px 7px 10px;
    border-radius: 6px;
    transition: background-color 140ms ease, transform 140ms ease;
    position: relative;
  }

  .deck-row:hover {
    background: rgba(255, 255, 255, 0.045);
  }

  .deck-row.active {
    background: linear-gradient(90deg, rgba(255, 255, 255, 0.1), rgba(255, 255, 255, 0.04));
    clip-path: polygon(0 0, 100% 0, 96.5% 100%, 0 100%);
    padding-right: 22px;
  }

  .deck-row.active .idx {
    color: var(--accent);
  }

  .row-main {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 11px;
    text-align: left;
  }

  .idx {
    font-size: 11.5px;
    color: var(--deck-muted);
    width: 22px;
    flex-shrink: 0;
  }

  .meta {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }

  .title {
    font-size: 13.5px;
    font-weight: 500;
    color: var(--deck-text);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .artist {
    font-size: 11.5px;
    color: var(--deck-muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .row-right {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-shrink: 0;
  }

  .quick-actions {
    display: flex;
    align-items: center;
    gap: 2px;
    opacity: 0;
    transition: opacity 120ms ease;
  }

  .deck-row:hover .quick-actions,
  .deck-row.active .quick-actions {
    opacity: 1;
  }

  .q-btn {
    width: 24px;
    height: 24px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    color: var(--deck-muted);
  }

  .q-btn:hover {
    color: var(--deck-text);
    background: rgba(255, 255, 255, 0.08);
  }

  .q-btn.liked {
    color: var(--accent);
    opacity: 1;
  }

  .dur {
    font-size: 11.5px;
    color: var(--deck-muted);
    min-width: 38px;
    text-align: right;
  }

  @media (hover: none), (max-width: 900px) {
    .deck-list-pane {
      padding: 18px 16px 20px;
    }

    .deck-tabs {
      flex-wrap: nowrap;
      overflow-x: auto;
      scrollbar-width: none;
      gap: 16px;
    }

    .deck-tabs::-webkit-scrollbar {
      display: none;
    }

    .deck-tabs button {
      flex-shrink: 0;
      padding: 6px 2px;
      font-size: 12.5px;
    }

    .deck-row {
      padding: 9px 12px 9px 10px;
    }

    .quick-actions {
      opacity: 0.9;
    }

    .q-btn {
      width: 34px;
      height: 34px;
    }
  }
</style>
