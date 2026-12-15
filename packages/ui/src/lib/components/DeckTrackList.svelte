<script lang="ts">
  import {
    ArrowUpDown,
    BookmarkPlus,
    ChevronDown,
    ChevronUp,
    Heart,
    Info,
    MoreHorizontal,
    Trash2,
    X,
  } from "lucide-svelte";
  import type { Playlist, Track } from "@tunify/shared-types";
  import { getTunifyTransport } from "../bridge";
  import { formatArtists, formatDuration } from "../format";
  import { isTouchLayout } from "../platform";
  import TrackArtwork from "./TrackArtwork.svelte";

  export type DeckSource = "queue" | "playlists" | "liked" | "history";

  interface Props {
    source: DeckSource;
    tracks: Track[];
    activeTrackId?: string;
    activeQueueIndex?: number;
    likedIds: Set<string>;
    playlists?: Playlist[];
    selectedPlaylistId?: string;
    loading?: boolean;
    libraryBusy?: boolean;
    onSelectSource: (src: DeckSource) => void;
    onSelectPlaylist?: (playlistId: string) => void;
    onOpenLibrary?: () => void;
    onPlayTrack: (tracks: Track[], index: number) => void;
    onEnqueue?: (track: Track, playNext: boolean) => void;
    onRemoveQueueItem?: (index: number) => void;
    onMoveQueueItem?: (fromIndex: number, toIndex: number) => void;
    onClearQueue?: () => void;
    onSaveQueueAsPlaylist?: (name: string) => Promise<void> | void;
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
    playlists = [],
    selectedPlaylistId,
    loading = false,
    libraryBusy = false,
    onSelectSource,
    onSelectPlaylist,
    onOpenLibrary,
    onPlayTrack,
    onRemoveQueueItem,
    onMoveQueueItem,
    onClearQueue,
    onSaveQueueAsPlaylist,
    onToggleLike,
    onContextTrack,
  }: Props = $props();

  let editingQueue = $state(false);
  let saveOpen = $state(false);
  let saveName = $state("");
  let longPressTimer: ReturnType<typeof setTimeout> | null = null;
  let longPressOrigin = { x: 0, y: 0 };
  let suppressRowClick = false;

  function cancelLongPress() {
    if (longPressTimer !== null) {
      clearTimeout(longPressTimer);
      longPressTimer = null;
    }
  }

  function startRowLongPress(e: PointerEvent, track: Track, idx: number) {
    if (e.pointerType !== "touch" || !onContextTrack) return;
    cancelLongPress();
    suppressRowClick = false;
    longPressOrigin = { x: e.clientX, y: e.clientY };
    const cx = e.clientX;
    const cy = e.clientY;
    longPressTimer = setTimeout(() => {
      longPressTimer = null;
      suppressRowClick = true;
      getTunifyTransport().triggerHaptic?.("medium");
      onContextTrack(track, tracks, idx, cx, cy);
    }, 460);
  }

  function moveRowLongPress(e: PointerEvent) {
    if (longPressTimer === null) return;
    const dx = e.clientX - longPressOrigin.x;
    const dy = e.clientY - longPressOrigin.y;
    if (dx * dx + dy * dy > 64) cancelLongPress();
  }

  $effect(() => {
    if (source !== "queue" || tracks.length === 0) {
      editingQueue = false;
      saveOpen = false;
    }
  });

  function openSavePrompt() {
    saveOpen = !saveOpen;
    if (saveOpen && !saveName.trim()) {
      const now = new Date();
      saveName = `Queue · ${now.toLocaleDateString(undefined, { month: "short", day: "numeric" })}`;
    }
  }

  async function submitSaveQueue() {
    const trimmed = saveName.trim();
    if (!trimmed || libraryBusy || !onSaveQueueAsPlaylist) return;
    await onSaveQueueAsPlaylist(trimmed);
    saveName = "";
    saveOpen = false;
  }

  const WATERMARKS: Record<DeckSource, string> = {
    queue: "A SIDE",
    playlists: "CRATES",
    liked: "FAVORITES",
    history: "RECENT",
  };
</script>

<div class="deck-list-pane">
  <div class="deck-tabs">
    <button class:selected={source === "queue"} onclick={() => onSelectSource("queue")}>
      {isTouchLayout() ? "Queue" : "A Side / Queue"}
    </button>
    <button class:selected={source === "playlists"} onclick={() => onSelectSource("playlists")}>
      Playlists
    </button>
    <button class:selected={source === "liked"} onclick={() => onSelectSource("liked")}>
      Liked
    </button>
    <button class:selected={source === "history"} onclick={() => onSelectSource("history")}>
      Recent
    </button>
  </div>

  <div class="list-stage">
    <div class="watermark" aria-hidden="true">{WATERMARKS[source]}</div>

    {#if source === "playlists"}
      {#if playlists.length > 0}
        <div class="deck-pl-strip" role="region" aria-label="Select playlist">
          {#each playlists as pl (pl.id)}
            <button
              type="button"
              class="q-pill deck-pl-pill"
              class:active={pl.id === selectedPlaylistId}
              onclick={() => onSelectPlaylist?.(pl.id)}
            >
              <span class="deck-pl-name">{pl.name}</span>
              <span class="deck-pl-count mono">{pl.track_count}</span>
            </button>
          {/each}
        </div>
        <p class="deck-pl-hint">
          Import public Spotify or YouTube playlists from the
          {#if onOpenLibrary}
            <button type="button" class="deck-pl-link" onclick={onOpenLibrary}>Library</button>
          {:else}
            Library
          {/if}
          tab.
        </p>
      {/if}
    {/if}

    {#if source === "queue" && tracks.length > 0}
      <div class="queue-bar">
        <span class="q-count mono">{tracks.length} IN QUEUE</span>
        <div class="q-tools">
          {#if onMoveQueueItem || onRemoveQueueItem}
            <button
              type="button"
              class="q-pill"
              class:active={editingQueue}
              onclick={() => (editingQueue = !editingQueue)}
            >
              <ArrowUpDown size={12} />
              <span>{editingQueue ? "Done" : "Reorder"}</span>
            </button>
          {/if}
          {#if onSaveQueueAsPlaylist}
            <button
              type="button"
              class="q-pill"
              class:active={saveOpen}
              onclick={openSavePrompt}
            >
              <BookmarkPlus size={12} />
              <span>Save</span>
            </button>
          {/if}
          {#if onClearQueue}
            <button
              type="button"
              class="q-pill danger"
              onclick={() => onClearQueue?.()}
              aria-label="Clear queue"
            >
              <Trash2 size={12} />
              <span>Clear</span>
            </button>
          {/if}
        </div>
      </div>

      {#if saveOpen}
        <form
          class="queue-save-form"
          onsubmit={(e) => {
            e.preventDefault();
            void submitSaveQueue();
          }}
        >
          <input
            type="text"
            placeholder="Playlist name..."
            bind:value={saveName}
          />
          <button type="submit" class="q-save-btn" disabled={libraryBusy || !saveName.trim()}>
            {libraryBusy ? "Saving..." : "Create"}
          </button>
        </form>
      {/if}
    {/if}

    {#if loading && tracks.length === 0}
      <div class="skeleton-list" aria-label="Loading tracks">
        {#each [0, 1, 2, 3, 4, 5] as i (i)}
          <div class="skeleton-row">
            <span class="skeleton-shimmer sk-idx"></span>
            <span class="skeleton-shimmer sk-art"></span>
            <div class="sk-meta">
              <span class="skeleton-shimmer sk-title"></span>
              <span class="skeleton-shimmer sk-sub"></span>
            </div>
            <span class="skeleton-shimmer sk-dur"></span>
          </div>
        {/each}
      </div>
    {:else if tracks.length === 0}
      <div class="empty-deck">
        <div class="info-box">
          <span class="info-box-icon" aria-hidden="true">
            <Info size={15} />
          </span>
          <div class="info-box-body">
            <span class="info-box-title">
              {source === "queue"
                ? "Queue is empty"
                : source === "playlists"
                  ? playlists.length === 0
                    ? "No playlists yet"
                    : "Playlist is empty"
                  : "No tracks yet"}
            </span>
            <p class="info-box-copy">
              {source === "queue"
                ? isTouchLayout()
                  ? "Tap Search to find a song."
                  : "Press / or click Search to play a track."
                : source === "playlists"
                  ? playlists.length === 0
                    ? "Import a public Spotify or YouTube playlist from the Library tab."
                    : "Add tracks from Search or right-click any song."
                  : "Tracks you play or like will appear here."}
            </p>
            {#if source === "playlists" && playlists.length === 0 && onOpenLibrary}
              <button type="button" class="empty-lib-btn" onclick={onOpenLibrary}>
                Open Library
              </button>
            {/if}
          </div>
        </div>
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
            onpointerdown={(e) => startRowLongPress(e, track, idx)}
            onpointermove={moveRowLongPress}
            onpointerup={cancelLongPress}
            onpointercancel={cancelLongPress}
            oncontextmenu={(e) => {
              e.preventDefault();
              e.stopPropagation();
              onContextTrack?.(track, tracks, idx, e.clientX, e.clientY);
            }}
          >
            <button
              type="button"
              class="row-main"
              onclick={() => {
                if (suppressRowClick) {
                  suppressRowClick = false;
                  return;
                }
                onPlayTrack(tracks, idx);
              }}
            >
              <span class="idx mono">{String(idx + 1).padStart(2, "0")}</span>
              <TrackArtwork
                trackId={track.id}
                src={track.thumbnail_url}
                alt={track.title}
                size={40}
                rounded="6px"
              />
              <div class="meta">
                <span class="title">{track.title}</span>
                <span class="artist">{formatArtists(track.artists)}</span>
              </div>
            </button>

            <div class="row-right">
              {#if source === "queue" && editingQueue}
                <div class="queue-edit-actions">
                  {#if onMoveQueueItem}
                    <button
                      type="button"
                      class="q-btn"
                      disabled={idx === 0}
                      onclick={() => onMoveQueueItem?.(idx, idx - 1)}
                      aria-label="Move up"
                    >
                      <ChevronUp size={15} />
                    </button>
                    <button
                      type="button"
                      class="q-btn"
                      disabled={idx === tracks.length - 1}
                      onclick={() => onMoveQueueItem?.(idx, idx + 1)}
                      aria-label="Move down"
                    >
                      <ChevronDown size={15} />
                    </button>
                  {/if}
                  {#if onRemoveQueueItem}
                    <button
                      type="button"
                      class="q-btn remove"
                      onclick={() => onRemoveQueueItem?.(idx)}
                      aria-label="Remove from queue"
                    >
                      <X size={14} />
                    </button>
                  {/if}
                </div>
              {:else}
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
              {/if}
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
    min-width: 0;
    overflow: hidden;
    padding: calc(60px + var(--banner-offset, 0px)) 14px 16px 24px;
    position: relative;
    z-index: 4;
  }

  .deck-tabs {
    display: flex;
    gap: 18px;
    border-bottom: 1px solid var(--deck-border);
    flex-wrap: wrap;
  }

  .deck-tabs button {
    font-size: 13px;
    font-weight: 600;
    color: var(--deck-muted);
    padding: 4px 0 12px;
    margin-bottom: -1px;
    border-bottom: 2px solid transparent;
    position: relative;
    transition: color 130ms ease, border-color 130ms ease;
  }

  .deck-tabs button:hover,
  .deck-tabs button.selected {
    color: var(--deck-text);
  }

  .deck-tabs button.selected {
    border-bottom-color: var(--accent);
  }

  .list-stage {
    position: relative;
    flex: 1;
    min-height: 0;
    margin-top: 16px;
    display: flex;
    flex-direction: column;
  }

  .queue-bar {
    position: relative;
    z-index: 2;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    margin-bottom: 10px;
  }

  .q-count {
    font-size: 10.5px;
    letter-spacing: 0.08em;
    color: var(--deck-muted);
  }

  .q-tools {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .q-pill {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    height: 26px;
    padding: 0 9px;
    border-radius: 999px;
    font-size: 11px;
    font-weight: 600;
    color: var(--deck-muted);
    background: rgba(255, 255, 255, 0.04);
    border: 1px solid var(--deck-border);
    transition: color 120ms ease, border-color 120ms ease, background-color 120ms ease;
  }

  .q-pill:hover,
  .q-pill.active {
    color: var(--deck-text);
    border-color: var(--accent);
    background: var(--accent-soft);
  }

  .q-pill.danger:hover {
    color: var(--danger-text);
    border-color: var(--danger-border);
  }

  .deck-pl-strip {
    position: relative;
    z-index: 2;
    display: flex;
    align-items: center;
    gap: 6px;
    overflow-x: auto;
    padding-bottom: 4px;
    margin-bottom: 8px;
    scrollbar-width: none;
    flex-shrink: 0;
  }

  .deck-pl-strip::-webkit-scrollbar {
    display: none;
  }

  .deck-pl-pill {
    flex-shrink: 0;
    max-width: 180px;
  }

  .deck-pl-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .deck-pl-count {
    font-size: 10px;
    opacity: 0.72;
  }

  .deck-pl-hint {
    position: relative;
    z-index: 2;
    margin: -2px 0 8px;
    font-size: 11px;
    color: var(--deck-muted);
    opacity: 0.85;
    flex-shrink: 0;
  }

  .deck-pl-link {
    color: var(--deck-text);
    text-decoration: underline;
    text-underline-offset: 2px;
    font-weight: 500;
  }

  .deck-pl-link:hover {
    color: var(--accent);
  }

  .empty-lib-btn {
    align-self: flex-start;
    margin-top: 6px;
    padding: 5px 12px;
    border-radius: 999px;
    background: var(--accent);
    color: #fff;
    font-size: 11.5px;
    font-weight: 600;
  }

  .queue-save-form {
    position: relative;
    z-index: 2;
    display: flex;
    gap: 8px;
    margin-bottom: 10px;
  }

  .queue-save-form input {
    flex: 1;
    min-width: 0;
    font-size: 12.5px;
    padding: 6px 10px;
  }

  .q-save-btn {
    padding: 0 14px;
    border-radius: 999px;
    background: var(--accent);
    color: #ffffff;
    font-size: 12px;
    font-weight: 600;
    flex-shrink: 0;
  }

  .q-save-btn:disabled {
    opacity: 0.45;
  }

  .skeleton-list {
    position: relative;
    z-index: 1;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .skeleton-row {
    display: flex;
    align-items: center;
    gap: 11px;
    padding: 8px 12px 8px 10px;
  }

  .sk-idx {
    width: 18px;
    height: 11px;
  }

  .sk-art {
    width: 34px;
    height: 34px;
    border-radius: 5px;
    flex-shrink: 0;
  }

  .sk-meta {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .sk-title {
    width: 62%;
    height: 12px;
  }

  .sk-sub {
    width: 38%;
    height: 10px;
  }

  .sk-dur {
    width: 32px;
    height: 11px;
  }

  .queue-edit-actions {
    display: flex;
    align-items: center;
    gap: 2px;
  }

  .q-btn:disabled {
    opacity: 0.3;
    pointer-events: none;
  }

  .q-btn.remove:hover {
    color: var(--danger);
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
    padding: 20px 0;
    max-width: 360px;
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
    gap: 10px;
    padding: 9px 14px 9px 10px;
    border-radius: 8px;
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
    font-size: 14px;
    font-weight: 500;
    color: var(--deck-text);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .artist {
    font-size: 12px;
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
    .quick-actions {
      opacity: 0.9;
    }

    .q-btn {
      width: 34px;
      height: 34px;
    }
  }

  @media (max-width: 900px) {
    .deck-list-pane {
      height: auto;
      overflow: visible;
      padding: 18px 16px 24px;
    }

    .list-stage {
      flex: 0 0 auto;
      overflow: visible;
    }

    .rows-scroll {
      height: auto;
      overflow: visible;
      padding-right: 0;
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
      padding: 6px 2px 12px;
      font-size: 12.5px;
    }

    .deck-row {
      padding: 9px 12px 9px 10px;
    }
  }
</style>
