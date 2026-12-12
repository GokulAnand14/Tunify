<script lang="ts">
  import {
    ChevronLeft,
    ChevronRight,
    Heart,
    LayoutGrid,
    List,
    MoreHorizontal,
    Play,
    Plus,
    Radio,
    Trash2,
    X,
  } from "lucide-svelte";
  import type { Playlist, PlaylistDetail, Track } from "@tunify/shared-types";
  import { formatArtists, formatDuration } from "../format";
  import TrackArtwork from "./TrackArtwork.svelte";

  export type CrateFilter = "charts" | "liked" | "history" | "playlists";

  interface Props {
    filter: CrateFilter;
    tracks: Track[];
    activeTrackId?: string;
    likedIds: Set<string>;
    playlists: Playlist[];
    selectedPlaylist: PlaylistDetail | null;
    libraryBusy?: boolean;
    loading?: boolean;
    onChangeFilter: (f: CrateFilter) => void;
    onSelectPlaylist: (playlistId: string) => void;
    onCreatePlaylist: (name: string) => Promise<void> | void;
    onImportYoutubePlaylist: (urlOrId: string) => Promise<void> | void;
    onDeletePlaylist: (playlistId: string) => Promise<void> | void;
    onRemovePlaylistTrack: (playlistId: string, index: number) => Promise<void> | void;
    onPlayFromList: (tracks: Track[], index: number) => void;
    onToggleLike: (track: Track) => void;
    onStartRadio: (track: Track) => void;
    onContextTrack?: (
      track: Track,
      list: Track[],
      index: number,
      x: number,
      y: number,
    ) => void;
  }

  let {
    filter,
    tracks,
    activeTrackId,
    likedIds,
    playlists,
    selectedPlaylist,
    libraryBusy = false,
    loading = false,
    onChangeFilter,
    onSelectPlaylist,
    onCreatePlaylist,
    onImportYoutubePlaylist,
    onDeletePlaylist,
    onRemovePlaylistTrack,
    onPlayFromList,
    onToggleLike,
    onStartRadio,
    onContextTrack,
  }: Props = $props();

  let selectedIndex = $state(0);
  let hoveredIndex = $state<number | null>(null);
  let viewMode = $state<"shelf" | "list">("shelf");
  let manageOpen = $state(false);
  let newPlaylistName = $state("");
  let ytImportUrl = $state("");
  let railEl = $state<HTMLDivElement | null>(null);

  $effect(() => {
    void filter;
    void selectedPlaylist?.playlist.id;
    hoveredIndex = null;
    if (selectedIndex >= tracks.length) selectedIndex = 0;
  });

  let activePreviewIdx = $derived(hoveredIndex ?? selectedIndex);
  let focusedTrack = $derived(tracks[activePreviewIdx] ?? tracks[0]);
  let shelfTracks = $derived(tracks.slice(0, 28));

  function scrollRail(direction: -1 | 1) {
    if (!railEl) {
      if (tracks.length === 0) return;
      selectedIndex = (selectedIndex + direction + tracks.length) % tracks.length;
      return;
    }
    railEl.scrollBy({ left: direction * 340, behavior: "smooth" });
  }

  async function submitCreate() {
    const name = newPlaylistName.trim();
    if (!name || libraryBusy) return;
    await onCreatePlaylist(name);
    newPlaylistName = "";
    manageOpen = false;
  }

  async function submitImport() {
    const url = ytImportUrl.trim();
    if (!url || libraryBusy) return;
    await onImportYoutubePlaylist(url);
    ytImportUrl = "";
    manageOpen = false;
  }
</script>

<section class="crate-shell">
  <div class="crate-header">
    <div class="header-left">
      <span class="archive-tag mono">LIBRARY</span>
      <div class="filter-strip" role="tablist" aria-label="Library collections">
        <button
          type="button"
          class:active={filter === "charts"}
          onclick={() => onChangeFilter("charts")}
        >
          CHARTS
        </button>
        <button
          type="button"
          class:active={filter === "liked"}
          onclick={() => onChangeFilter("liked")}
        >
          LIKED
        </button>
        <button
          type="button"
          class:active={filter === "history"}
          onclick={() => onChangeFilter("history")}
        >
          HISTORY
        </button>
        <button
          type="button"
          class:active={filter === "playlists"}
          onclick={() => onChangeFilter("playlists")}
        >
          PLAYLISTS ({playlists.length})
        </button>
      </div>
    </div>

    <div class="header-right">
      <span class="archive-tag mono hide-sm">{tracks.length} TRACKS</span>

      {#if tracks.length > 0}
        <button
          type="button"
          class="mini-pill accent"
          onclick={() => onPlayFromList(tracks, 0)}
        >
          <Play size={12} fill="currentColor" />
          <span>Play all</span>
        </button>
      {/if}

      <div class="mode-toggle" role="group" aria-label="View layout">
        <button
          type="button"
          class:selected={viewMode === "shelf"}
          onclick={() => (viewMode = "shelf")}
          data-tip="Vinyl shelf"
          aria-label="Vinyl shelf view"
        >
          <LayoutGrid size={14} />
        </button>
        <button
          type="button"
          class:selected={viewMode === "list"}
          onclick={() => (viewMode = "list")}
          data-tip="Track list"
          aria-label="Track list view"
        >
          <List size={14} />
        </button>
      </div>

      <button
        type="button"
        class="mini-pill"
        class:open={manageOpen}
        onclick={() => (manageOpen = !manageOpen)}
      >
        {#if manageOpen}
          <X size={13} />
          <span>Close</span>
        {:else}
          <Plus size={13} />
          <span>New / Import</span>
        {/if}
      </button>
    </div>
  </div>

  {#if manageOpen}
    <div class="manage-drawer">
      <form
        class="drawer-form"
        onsubmit={(e) => {
          e.preventDefault();
          void submitCreate();
        }}
      >
        <input
          type="text"
          placeholder="New playlist name..."
          bind:value={newPlaylistName}
        />
        <button type="submit" class="btn-primary" disabled={libraryBusy || !newPlaylistName.trim()}>
          Create
        </button>
      </form>
      <form
        class="drawer-form"
        onsubmit={(e) => {
          e.preventDefault();
          void submitImport();
        }}
      >
        <input
          type="text"
          placeholder="Paste YouTube / YTM playlist URL or ID..."
          bind:value={ytImportUrl}
        />
        <button type="submit" class="btn-ghost" disabled={libraryBusy || !ytImportUrl.trim()}>
          Import YT
        </button>
      </form>
    </div>
  {/if}

  {#if filter === "playlists"}
    <div class="playlist-rail">
      {#if playlists.length === 0}
        <span class="pl-empty-note">No playlists yet. Use "+ New / Import" to create one.</span>
      {:else}
        {#each playlists as pl (pl.id)}
          {@const isCurrentPl = selectedPlaylist?.playlist.id === pl.id}
          <div class="pl-chip" class:active={isCurrentPl}>
            <button
              type="button"
              class="pl-chip-main"
              onclick={() => onSelectPlaylist(pl.id)}
            >
              <span class="pl-name">{pl.name}</span>
              <span class="pl-count mono">{pl.track_count}</span>
            </button>
            <button
              type="button"
              class="pl-chip-del"
              onclick={() => onDeletePlaylist(pl.id)}
              aria-label={`Delete ${pl.name}`}
            >
              <Trash2 size={12} />
            </button>
          </div>
        {/each}
      {/if}
    </div>
  {/if}

  {#if loading && tracks.length === 0}
    {#if viewMode === "shelf"}
      <div class="sk-shelf" aria-label="Loading collection">
        <span class="skeleton-shimmer sk-cover"></span>
        <span class="skeleton-shimmer sk-spine"></span>
        <span class="skeleton-shimmer sk-spine"></span>
        <span class="skeleton-shimmer sk-spine"></span>
        <span class="skeleton-shimmer sk-spine"></span>
      </div>
    {:else}
      <div class="sk-lib-list" aria-label="Loading collection">
        {#each [0, 1, 2, 3, 4, 5] as i (i)}
          <div class="sk-lib-row">
            <span class="skeleton-shimmer sk-lib-num"></span>
            <span class="skeleton-shimmer sk-lib-art"></span>
            <div class="sk-lib-meta">
              <span class="skeleton-shimmer sk-lib-title"></span>
              <span class="skeleton-shimmer sk-lib-sub"></span>
            </div>
            <span class="skeleton-shimmer sk-lib-dur"></span>
          </div>
        {/each}
      </div>
    {/if}
  {:else if tracks.length === 0}
    <div class="crate-empty">
      {filter === "playlists"
        ? playlists.length === 0
          ? "Create or import a playlist to spin it here."
          : "This playlist has no tracks yet."
        : "No tracks in this collection yet."}
    </div>
  {:else if viewMode === "shelf"}
    <div class="spine-stage">
      <button
        type="button"
        class="nav-arrow"
        onclick={() => scrollRail(-1)}
        aria-label="Scroll shelf left"
      >
        <ChevronLeft size={19} />
      </button>

      <div
        class="sleeves-rail"
        role="region"
        aria-label="Vinyl shelf"
        bind:this={railEl}
        onmouseleave={() => (hoveredIndex = null)}
        onwheel={(e) => {
          if (Math.abs(e.deltaY) > Math.abs(e.deltaX) && railEl) {
            railEl.scrollLeft += e.deltaY * 1.1;
          }
        }}
      >
        {#each shelfTracks as item, idx (`crate-${item.id}-${idx}`)}
          {@const isFocused = idx === selectedIndex}
          {@const isPlaying = item.id === activeTrackId}
          <div
            class="sleeve-item"
            class:focused={isFocused}
            class:playing={isPlaying}
            role="group"
            aria-label={item.title}
            onmouseenter={() => (hoveredIndex = idx)}
            oncontextmenu={(e) => {
              e.preventDefault();
              e.stopPropagation();
              onContextTrack?.(item, tracks, idx, e.clientX, e.clientY);
            }}
          >
            <button
              type="button"
              class="sleeve-hit"
              onclick={() => {
                if (
                  typeof window !== "undefined" &&
                  window.matchMedia("(hover: none)").matches &&
                  !isFocused
                ) {
                  selectedIndex = idx;
                  return;
                }
                selectedIndex = idx;
                onPlayFromList(tracks, idx);
              }}
            >
              <div class="spine-face">
                <TrackArtwork
                  trackId={item.id}
                  src={item.thumbnail_url}
                  alt={item.title}
                  size={38}
                  rounded="4px"
                />
                <span class="spine-title">{item.title}</span>
                <span class="spine-idx mono">{String(idx + 1).padStart(2, "0")}</span>
              </div>

              <div class="cover-face">
                <span class="vinyl-peek" aria-hidden="true">
                  <span class="vinyl-label"></span>
                </span>
                <div class="cover-frame">
                  <TrackArtwork
                    trackId={item.id}
                    src={item.thumbnail_url}
                    alt={item.title}
                    size={196}
                    rounded="6px"
                  />
                  <span class="play-badge">
                    <Play size={15} fill="currentColor" />
                  </span>
                </div>
              </div>
            </button>
          </div>
        {/each}
      </div>

      <button
        type="button"
        class="nav-arrow"
        onclick={() => scrollRail(1)}
        aria-label="Scroll shelf right"
      >
        <ChevronRight size={19} />
      </button>
    </div>

    {#if focusedTrack}
      <div class="spotlight-footer">
        <div class="spotlight-copy">
          <h2>{focusedTrack.title}</h2>
          <span class="spotlight-artist">{formatArtists(focusedTrack.artists)}</span>
          <span class="spotlight-meta mono">
            {focusedTrack.album?.title ?? "YouTube Music"} · {formatDuration(focusedTrack.duration_secs)}
          </span>
        </div>
        <div class="spotlight-btns">
          <button
            type="button"
            class="btn-primary"
            onclick={() => onPlayFromList(tracks, activePreviewIdx)}
          >
            <Play size={14} fill="currentColor" />
            Play
          </button>
          <button type="button" class="btn-ghost" onclick={() => onStartRadio(focusedTrack)}>
            <Radio size={14} />
            Radio
          </button>
          <button
            type="button"
            class="btn-ghost"
            onclick={() => onToggleLike(focusedTrack)}
          >
            <Heart
              size={14}
              fill={likedIds.has(focusedTrack.id) ? "#eb3223" : "none"}
              color={likedIds.has(focusedTrack.id) ? "#eb3223" : "currentColor"}
            />
            {likedIds.has(focusedTrack.id) ? "Liked" : "Like"}
          </button>
        </div>
      </div>
    {/if}
  {:else}
    <div class="list-view">
      {#each tracks as item, idx (`list-${item.id}-${idx}`)}
        {@const isPlaying = item.id === activeTrackId}
        {@const isLiked = likedIds.has(item.id)}
        <div
          class="lib-row"
          class:active={isPlaying}
          role="group"
          aria-label={item.title}
          oncontextmenu={(e) => {
            e.preventDefault();
            e.stopPropagation();
            onContextTrack?.(item, tracks, idx, e.clientX, e.clientY);
          }}
        >
          <button
            type="button"
            class="lib-row-main"
            onclick={() => onPlayFromList(tracks, idx)}
          >
            <span class="lib-num mono">{String(idx + 1).padStart(2, "0")}</span>
            <TrackArtwork
              trackId={item.id}
              src={item.thumbnail_url}
              alt={item.title}
              size={40}
              rounded="6px"
            />
            <div class="lib-meta">
              <span class="lib-title">{item.title}</span>
              <span class="lib-artist">{formatArtists(item.artists)}</span>
            </div>
          </button>
          <div class="lib-tail">
            <div class="lib-hover-tools">
              <button
                type="button"
                class="q-icon"
                class:liked={isLiked}
                onclick={() => onToggleLike(item)}
                aria-label={isLiked ? "Remove like" : "Like"}
              >
                <Heart size={14} fill={isLiked ? "currentColor" : "none"} />
              </button>
              {#if filter === "playlists" && selectedPlaylist}
                <button
                  type="button"
                  class="q-icon"
                  onclick={() => onRemovePlaylistTrack(selectedPlaylist!.playlist.id, idx)}
                  aria-label="Remove from playlist"
                >
                  <Trash2 size={14} />
                </button>
              {/if}
              {#if onContextTrack}
                <button
                  type="button"
                  class="q-icon"
                  onclick={(e) => {
                    const rect = e.currentTarget.getBoundingClientRect();
                    onContextTrack(item, tracks, idx, rect.left, rect.bottom + 4);
                  }}
                  aria-label="Track options"
                >
                  <MoreHorizontal size={15} />
                </button>
              {/if}
            </div>
            <span class="lib-dur mono">{formatDuration(item.duration_secs)}</span>
          </div>
        </div>
      {/each}
    </div>
  {/if}
</section>

<style>
  .crate-shell {
    height: 100%;
    width: 100%;
    background: #101114;
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    gap: 12px;
    padding: 66px 28px 20px;
    overflow: hidden;
  }

  .crate-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
    flex-shrink: 0;
  }

  .header-left,
  .header-right {
    display: flex;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
  }

  .archive-tag {
    font-size: 11px;
    letter-spacing: 0.08em;
    color: var(--deck-muted);
  }

  .filter-strip {
    display: inline-flex;
    border: 1px solid var(--deck-border-strong);
    background: #14161b;
    border-radius: 6px;
    overflow: hidden;
  }

  .filter-strip button {
    font-size: 11px;
    font-family: var(--font-mono);
    letter-spacing: 0.06em;
    padding: 6px 13px;
    color: var(--deck-muted);
    border-right: 1px solid var(--deck-border);
    transition: background-color 140ms ease, color 140ms ease;
  }

  .filter-strip button:last-child {
    border-right: none;
  }

  .filter-strip button.active {
    background: #f2efe9;
    color: #101114;
    font-weight: 700;
  }

  .mini-pill {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: 11.5px;
    font-weight: 600;
    padding: 6px 11px;
    border-radius: 999px;
    border: 1px solid var(--deck-border-strong);
    color: var(--deck-text);
    background: rgba(255, 255, 255, 0.04);
    transition: border-color 140ms ease, background-color 140ms ease;
  }

  .mini-pill:hover,
  .mini-pill.open {
    border-color: rgba(255, 255, 255, 0.28);
    background: rgba(255, 255, 255, 0.09);
  }

  .mini-pill.accent {
    background: var(--accent);
    border-color: var(--accent);
    color: #fff;
  }

  .mode-toggle {
    display: inline-flex;
    padding: 2px;
    border-radius: 8px;
    background: rgba(255, 255, 255, 0.05);
    border: 1px solid var(--deck-border);
  }

  .mode-toggle button {
    width: 28px;
    height: 26px;
    border-radius: 6px;
    display: grid;
    place-items: center;
    color: var(--deck-muted);
  }

  .mode-toggle button.selected {
    background: rgba(255, 255, 255, 0.14);
    color: var(--deck-text);
  }

  .manage-drawer {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(250px, 1fr));
    gap: 10px;
    padding: 10px;
    border-radius: 10px;
    background: rgba(255, 255, 255, 0.035);
    border: 1px solid var(--deck-border);
    flex-shrink: 0;
  }

  .drawer-form {
    display: flex;
    gap: 8px;
  }

  .drawer-form input {
    flex: 1;
    min-width: 0;
  }

  .playlist-rail {
    display: flex;
    align-items: center;
    gap: 8px;
    overflow-x: auto;
    padding-bottom: 2px;
    flex-shrink: 0;
  }

  .pl-empty-note {
    font-size: 12px;
    color: var(--deck-muted);
  }

  .pl-chip {
    display: inline-flex;
    align-items: center;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.045);
    border: 1px solid var(--deck-border);
    padding: 2px 6px 2px 12px;
    gap: 6px;
    flex-shrink: 0;
    transition: border-color 140ms ease, background-color 140ms ease;
  }

  .pl-chip.active {
    background: rgba(235, 50, 35, 0.14);
    border-color: rgba(235, 50, 35, 0.55);
  }

  .pl-chip-main {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    font-size: 12px;
    font-weight: 500;
    color: var(--deck-text);
    padding: 4px 0;
  }

  .pl-count {
    font-size: 10.5px;
    color: var(--deck-muted);
  }

  .pl-chip-del {
    width: 22px;
    height: 22px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    color: var(--deck-muted);
    opacity: 0.6;
  }

  .pl-chip-del:hover {
    opacity: 1;
    color: var(--accent);
    background: rgba(255, 255, 255, 0.08);
  }

  .crate-empty {
    flex: 1;
    display: grid;
    place-items: center;
    color: var(--deck-muted);
    font-size: 13px;
  }

  /* Hover-Expanding Accordion Vinyl Shelf */
  .spine-stage {
    flex: 1;
    min-height: 0;
    display: flex;
    align-items: center;
    gap: 12px;
  }

  .nav-arrow {
    width: 36px;
    height: 36px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    color: var(--deck-muted);
    border: 1px solid var(--deck-border);
    flex-shrink: 0;
    transition: color 140ms ease, border-color 140ms ease, transform 140ms ease;
  }

  .nav-arrow:hover {
    color: var(--deck-text);
    border-color: var(--deck-border-strong);
    transform: scale(1.06);
  }

  .sleeves-rail {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 7px;
    overflow-x: auto;
    padding: 22px 12px;
    scrollbar-width: none;
  }

  .sleeves-rail::-webkit-scrollbar {
    display: none;
  }

  .sleeve-item {
    position: relative;
    flex: 0 0 auto;
    width: 52px;
    height: 218px;
    border-radius: 6px;
    transition:
      width 260ms cubic-bezier(0.22, 1, 0.36, 1),
      transform 240ms cubic-bezier(0.22, 1, 0.36, 1);
    will-change: width, transform;
  }

  .sleeve-item.focused,
  .sleeve-item:hover {
    width: 236px;
    transform: translateY(-6px) rotate(-1.4deg);
    z-index: 4;
  }

  /* When cursor sweeps the rail, collapse pinned item smoothly so only the hovered sleeve expands */
  .sleeves-rail:has(.sleeve-item:hover) .sleeve-item.focused:not(:hover) {
    width: 52px;
    transform: none;
    z-index: 1;
  }

  .sleeve-hit {
    position: relative;
    width: 100%;
    height: 100%;
    display: block;
    overflow: hidden;
    border-radius: 6px;
  }

  .spine-face {
    position: absolute;
    inset: 0;
    width: 52px;
    background: linear-gradient(180deg, #1f222a 0%, #14161b 100%);
    border: 1px solid rgba(255, 255, 255, 0.11);
    border-radius: 5px;
    padding: 7px 2px;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: space-between;
    box-shadow: 0 12px 24px rgba(0, 0, 0, 0.45);
    opacity: 1;
    transition: opacity 150ms ease, border-color 140ms ease;
  }

  .sleeve-item.playing .spine-face {
    border-color: var(--accent);
  }

  .sleeve-item.focused .spine-face,
  .sleeve-item:hover .spine-face {
    opacity: 0;
    pointer-events: none;
  }

  .sleeves-rail:has(.sleeve-item:hover) .sleeve-item.focused:not(:hover) .spine-face {
    opacity: 1;
  }

  .spine-title {
    writing-mode: vertical-rl;
    transform: rotate(180deg);
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.04em;
    color: rgba(242, 239, 233, 0.84);
    max-height: 126px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .spine-idx {
    font-size: 10px;
    color: var(--deck-muted);
  }

  .cover-face {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    padding: 6px 4px;
    opacity: 0;
    transform: scale(0.92);
    transition:
      opacity 180ms ease 40ms,
      transform 260ms cubic-bezier(0.22, 1, 0.36, 1);
    pointer-events: none;
  }

  .sleeve-item.focused .cover-face,
  .sleeve-item:hover .cover-face {
    opacity: 1;
    transform: scale(1);
    pointer-events: auto;
  }

  .sleeves-rail:has(.sleeve-item:hover) .sleeve-item.focused:not(:hover) .cover-face {
    opacity: 0;
    transform: scale(0.92);
  }

  .vinyl-peek {
    position: absolute;
    right: 6px;
    top: 23px;
    width: 170px;
    height: 170px;
    border-radius: 50%;
    background:
      repeating-radial-gradient(
        circle at center,
        rgba(255, 255, 255, 0.045) 0 1px,
        transparent 1px 4px
      ),
      radial-gradient(circle at center, #111216 0%, #050507 100%);
    box-shadow: 0 10px 28px rgba(0, 0, 0, 0.7);
    display: grid;
    place-items: center;
    transform: translateX(-28px) rotate(-18deg);
    transition: transform 280ms cubic-bezier(0.22, 1, 0.36, 1) 40ms;
  }

  .sleeve-item.focused .vinyl-peek,
  .sleeve-item:hover .vinyl-peek {
    transform: translateX(0px) rotate(12deg);
  }

  .vinyl-label {
    width: 52px;
    height: 52px;
    border-radius: 50%;
    background: var(--accent);
    box-shadow: inset 0 0 0 18px var(--accent), inset 0 0 0 22px #09090b;
  }

  .cover-frame {
    position: relative;
    width: 204px;
    height: 204px;
    padding: 4px;
    border-radius: 8px;
    background: #1a1c22;
    border: 1px solid rgba(255, 255, 255, 0.18);
    box-shadow: 0 20px 44px rgba(0, 0, 0, 0.65);
    z-index: 2;
  }

  .sleeve-item.playing .cover-frame {
    border-color: var(--accent);
  }

  .play-badge {
    position: absolute;
    right: 12px;
    bottom: 12px;
    width: 36px;
    height: 36px;
    border-radius: 50%;
    background: var(--accent);
    color: #fff;
    display: grid;
    place-items: center;
    box-shadow: 0 8px 20px rgba(235, 50, 35, 0.55);
    transition: transform 140ms ease;
  }

  .sleeve-item:hover .play-badge {
    transform: scale(1.1);
  }

  .spotlight-footer {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    padding-top: 8px;
    border-top: 1px solid var(--deck-border);
    flex-wrap: wrap;
    flex-shrink: 0;
  }

  .spotlight-copy {
    min-width: 0;
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  h2 {
    margin: 0;
    font-family: var(--font-display);
    font-size: 20px;
    font-weight: 600;
    letter-spacing: -0.01em;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .spotlight-artist {
    font-size: 12px;
    color: var(--accent);
    letter-spacing: 0.04em;
    text-transform: uppercase;
  }

  .spotlight-meta {
    font-size: 11px;
    color: var(--deck-muted);
  }

  .spotlight-btns {
    display: flex;
    gap: 8px;
    flex-shrink: 0;
  }

  /* Compact List View inside unified Library */
  .list-view {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding-right: 4px;
  }

  .lib-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 7px 10px;
    border-radius: 8px;
    border: 1px solid transparent;
    transition: background-color 120ms ease, border-color 120ms ease;
  }

  .lib-row:hover {
    background: rgba(255, 255, 255, 0.05);
  }

  .lib-row.active {
    background: rgba(235, 50, 35, 0.11);
    border-color: rgba(235, 50, 35, 0.34);
  }

  .lib-row-main {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 12px;
    text-align: left;
  }

  .lib-num {
    width: 24px;
    font-size: 11px;
    color: var(--deck-muted);
    flex-shrink: 0;
  }

  .lib-row.active .lib-num,
  .lib-row.active .lib-title {
    color: var(--accent);
  }

  .lib-meta {
    min-width: 0;
    display: flex;
    flex-direction: column;
  }

  .lib-title {
    font-size: 13px;
    font-weight: 500;
    color: var(--deck-text);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .lib-artist {
    font-size: 11.5px;
    color: var(--deck-muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .lib-tail {
    display: flex;
    align-items: center;
    gap: 10px;
    flex-shrink: 0;
  }

  .lib-hover-tools {
    display: flex;
    align-items: center;
    gap: 2px;
    opacity: 0;
    transition: opacity 120ms ease;
  }

  .lib-row:hover .lib-hover-tools,
  .lib-row.active .lib-hover-tools {
    opacity: 1;
  }

  .q-icon {
    width: 26px;
    height: 26px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    color: var(--deck-muted);
  }

  .q-icon:hover {
    color: var(--deck-text);
    background: rgba(255, 255, 255, 0.1);
  }

  .q-icon.liked {
    color: var(--accent);
  }

  .lib-dur {
    font-size: 11.5px;
    color: var(--deck-muted);
    min-width: 40px;
    text-align: right;
  }

  .sk-shelf {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 24px 8px;
    overflow: hidden;
  }

  .sk-cover {
    width: 196px;
    height: 196px;
    border-radius: 6px;
    flex-shrink: 0;
  }

  .sk-spine {
    width: 44px;
    height: 196px;
    border-radius: 6px;
    flex-shrink: 0;
  }

  .sk-lib-list {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 8px 0;
  }

  .sk-lib-row {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 8px 10px;
  }

  .sk-lib-num {
    width: 18px;
    height: 11px;
  }

  .sk-lib-art {
    width: 40px;
    height: 40px;
    border-radius: 6px;
    flex-shrink: 0;
  }

  .sk-lib-meta {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .sk-lib-title {
    width: 52%;
    height: 13px;
  }

  .sk-lib-sub {
    width: 32%;
    height: 10px;
  }

  .sk-lib-dur {
    width: 34px;
    height: 11px;
  }

  @media (hover: none), (max-width: 720px) {
    .hide-sm {
      display: none;
    }

    .crate-shell {
      padding: calc(64px + env(safe-area-inset-top, 0px)) 14px 14px;
      gap: 12px;
    }

    .crate-header {
      gap: 10px;
    }

    .header-right {
      width: 100%;
      justify-content: space-between;
    }

    .mini-pill {
      min-height: 34px;
      padding: 6px 12px;
    }

    .mode-toggle button {
      width: 34px;
      height: 32px;
    }

    .drawer-form {
      flex-direction: column;
      align-items: stretch;
    }

    .filter-strip {
      max-width: 100%;
      overflow-x: auto;
      scrollbar-width: none;
    }

    .filter-strip::-webkit-scrollbar {
      display: none;
    }

    .filter-strip button {
      padding: 6px 10px;
      flex-shrink: 0;
    }

    .nav-arrow {
      display: none;
    }

    .sleeves-rail {
      padding: 16px 4px;
      scroll-snap-type: x proximity;
    }

    .sleeve-item {
      width: 44px;
      height: 186px;
      scroll-snap-align: center;
    }

    .sleeve-item.focused,
    .sleeve-item:hover {
      width: 198px;
    }

    .spine-face {
      width: 44px;
    }

    .cover-frame {
      width: 160px;
      height: 160px;
    }

    .cover-frame > :global(.art-box) {
      width: 100% !important;
      height: 100% !important;
    }

    .play-badge {
      z-index: 4;
    }

    .vinyl-peek {
      width: 138px;
      height: 138px;
      top: 24px;
    }

    .spotlight-footer {
      gap: 10px;
    }

    h2 {
      font-size: 17px;
    }

    .lib-hover-tools {
      opacity: 0.92;
    }

    .q-icon {
      width: 30px;
      height: 30px;
    }
  }
</style>
