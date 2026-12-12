<script lang="ts">
  import { Heart, MoreHorizontal, Play } from "lucide-svelte";
  import type { Playlist, Track } from "@tunify/shared-types";
  import { formatArtists, formatDuration } from "../format";
  import TrackArtwork from "./TrackArtwork.svelte";

  interface Props {
    track: Track;
    active?: boolean;
    liked?: boolean;
    playlists?: Playlist[];
    onPlay: (track: Track) => void;
    onEnqueue?: (track: Track, playNext: boolean) => void;
    onToggleLike: (track: Track) => void;
    onStartRadio?: (track: Track) => void;
    onAddToPlaylist?: (playlistId: string, track: Track) => void;
    onContextTrack?: (track: Track, x: number, y: number) => void;
  }

  let {
    track,
    active = false,
    liked = false,
    onPlay,
    onToggleLike,
    onContextTrack,
  }: Props = $props();
</script>

<div
  class="track-row"
  class:active
  role="group"
  aria-label={track.title}
  oncontextmenu={(e) => {
    e.preventDefault();
    e.stopPropagation();
    onContextTrack?.(track, e.clientX, e.clientY);
  }}
>
  <button class="play-area" onclick={() => onPlay(track)}>
    <div class="thumb-wrap">
      <TrackArtwork
        trackId={track.id}
        src={track.thumbnail_url}
        alt={track.title}
        size={44}
        rounded="6px"
      />
      <span class="play-overlay">
        <Play size={15} fill="currentColor" />
      </span>
    </div>
    <div class="meta">
      <span class="title">{track.title}</span>
      <span class="sub">
        {formatArtists(track.artists)}
        {#if track.album}
          · {track.album.title}
        {/if}
      </span>
    </div>
  </button>

  <div class="actions">
    <span class="dur mono">{formatDuration(track.duration_secs)}</span>
    <button
      class="icon-btn"
      class:liked
      onclick={() => onToggleLike(track)}
      aria-label="Toggle like"
    >
      <Heart size={15} fill={liked ? "currentColor" : "none"} />
    </button>
    {#if onContextTrack}
      <button
        class="icon-btn"
        onclick={(e) => {
          const rect = e.currentTarget.getBoundingClientRect();
          onContextTrack(track, rect.left, rect.bottom + 4);
        }}
        aria-label="Track options"
      >
        <MoreHorizontal size={15} />
      </button>
    {/if}
  </div>
</div>

<style>
  .track-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 8px 10px;
    border-radius: var(--radius-sm);
    border: 1px solid transparent;
    transition: background 120ms ease, border-color 120ms ease;
  }

  .track-row:hover {
    background: var(--bg-interactive);
  }

  .track-row.active {
    background: var(--accent-soft);
    border-color: rgba(235, 50, 35, 0.35);
  }

  .play-area {
    display: flex;
    align-items: center;
    gap: 12px;
    flex: 1;
    min-width: 0;
    text-align: left;
  }

  .thumb-wrap {
    position: relative;
    width: 44px;
    height: 44px;
    border-radius: var(--radius-sm);
    overflow: hidden;
    flex-shrink: 0;
    background: var(--bg-elevated);
  }

  .play-overlay {
    position: absolute;
    inset: 0;
    background: rgba(11, 13, 16, 0.65);
    display: grid;
    place-items: center;
    opacity: 0;
    color: var(--accent);
    transition: opacity 120ms ease;
  }

  .track-row:hover .play-overlay,
  .track-row.active .play-overlay {
    opacity: 1;
  }

  .meta {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .title {
    font-weight: 500;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .track-row.active .title {
    color: var(--accent);
  }

  .sub {
    color: var(--text-muted);
    font-size: 12px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .actions {
    display: flex;
    align-items: center;
    gap: 4px;
    flex-shrink: 0;
  }

  .dur {
    color: var(--text-muted);
    font-size: 12px;
    margin-right: 6px;
  }

  .icon-btn {
    width: 30px;
    height: 30px;
    border-radius: var(--radius-sm);
    display: grid;
    place-items: center;
    color: var(--text-muted);
  }

  .icon-btn:hover {
    color: var(--text-primary);
    background: rgba(238, 242, 246, 0.08);
  }

  .icon-btn.liked {
    color: var(--accent);
  }

  @media (max-width: 640px) {
    .dur {
      display: none;
    }
  }
</style>
