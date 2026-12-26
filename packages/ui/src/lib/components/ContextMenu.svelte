<script lang="ts">
  import {
    Activity,
    ChevronRight,
    Copy,
    Disc3,
    Heart,
    Library,
    ListMusic,
    ListPlus,
    Mic2,
    Pause,
    Play,
    Plus,
    Radio,
    Search,
    Settings,
  } from "lucide-svelte";
  import type { PlaybackStatus, Playlist, Track } from "@tunify/shared-types";
  import { formatArtists } from "../format";
  import TrackArtwork from "./TrackArtwork.svelte";

  export type ContextMenuState =
    | {
        kind: "track";
        x: number;
        y: number;
        track: Track;
        list?: Track[];
        index?: number;
      }
    | {
        kind: "surface";
        x: number;
        y: number;
      }
    | null;

  interface Props {
    menu: ContextMenuState;
    playbackStatus: PlaybackStatus;
    hasCurrentTrack: boolean;
    likedIds: Set<string>;
    playlists: Playlist[];
    onClose: () => void;
    onPlayTrack: (track: Track, list?: Track[], index?: number) => void;
    onEnqueue: (track: Track, playNext: boolean) => void;
    onStartRadio: (track: Track) => void;
    onToggleLike: (track: Track) => void;
    onAddToPlaylist: (playlistId: string, track: Track) => void;
    onTogglePlayPause: () => void;
    onOpenSearch: () => void;
    onNavigate: (tab: "deck" | "library" | "lyrics" | "inspector" | "settings") => void;
  }

  let {
    menu,
    playbackStatus,
    hasCurrentTrack,
    likedIds,
    playlists,
    onClose,
    onPlayTrack,
    onEnqueue,
    onStartRadio,
    onToggleLike,
    onAddToPlaylist,
    onTogglePlayPause,
    onOpenSearch,
    onNavigate,
  }: Props = $props();

  let menuEl = $state<HTMLDivElement | null>(null);
  let showPlaylists = $state(false);
  let clampedPos = $state({ left: 0, top: 0 });

  function clampToViewport() {
    if (!menu) return;
    queueMicrotask(() => {
      const w = menuEl?.offsetWidth ?? 232;
      const h = menuEl?.offsetHeight ?? 280;
      const pad = 10;
      const left = Math.max(pad, Math.min(menu.x, window.innerWidth - w - pad));
      const top = Math.max(pad, Math.min(menu.y, window.innerHeight - h - pad));
      clampedPos = { left, top };
    });
  }

  $effect(() => {
    menu;
    showPlaylists = false;
    clampToViewport();
    if (menu) {
      queueMicrotask(() => {
        const first = menuEl?.querySelector<HTMLButtonElement>('[role="menuitem"]');
        first?.focus();
      });
    }
  });

  function handleMenuKeydown(e: KeyboardEvent) {
    if (!menuEl) return;
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onClose();
      return;
    }
    const items = Array.from(menuEl.querySelectorAll<HTMLButtonElement>('[role="menuitem"]'));
    if (items.length === 0) return;
    const curIdx = items.indexOf(document.activeElement as HTMLButtonElement);
    if (e.key === "ArrowDown") {
      e.preventDefault();
      items[(curIdx + 1) % items.length]?.focus();
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      items[curIdx <= 0 ? items.length - 1 : curIdx - 1]?.focus();
    } else if (e.key === "Home") {
      e.preventDefault();
      items[0]?.focus();
    } else if (e.key === "End") {
      e.preventDefault();
      items[items.length - 1]?.focus();
    }
  }

  $effect(() => {
    void showPlaylists;
    if (menu) clampToViewport();
  });

  async function copyTrackInfo(track: Track) {
    try {
      await navigator.clipboard.writeText(`${track.title} — ${formatArtists(track.artists)}`);
    } catch {
      // ignore clipboard denial
    }
    onClose();
  }
</script>

{#if menu}
  <div
    class="ctx-backdrop"
    role="presentation"
    onpointerdown={(e) => {
      if (e.target === e.currentTarget) onClose();
    }}
    oncontextmenu={(e) => {
      e.preventDefault();
      if (e.target === e.currentTarget) onClose();
    }}
  >
    <div
      bind:this={menuEl}
      class="ctx-menu"
      role="menu"
      tabindex="-1"
      onkeydown={handleMenuKeydown}
      style={`left:${clampedPos.left}px;top:${clampedPos.top}px;`}
    >
      <div class="ctx-sheet-handle" aria-hidden="true"></div>
      {#if menu.kind === "track"}
        {@const track = menu.track}
        {@const trackList = menu.list}
        {@const trackIndex = menu.index}
        {@const isLiked = likedIds.has(track.id)}
        <div class="ctx-header">
          <TrackArtwork
            trackId={track.id}
            src={track.thumbnail_url}
            alt={track.title}
            size={32}
            rounded="5px"
          />
          <div class="ctx-meta">
            <span class="ctx-title">{track.title}</span>
            <span class="ctx-sub">{formatArtists(track.artists)}</span>
          </div>
        </div>

        <button
          type="button"
          role="menuitem"
          class="ctx-item"
          onclick={() => {
            onPlayTrack(track, trackList, trackIndex);
            onClose();
          }}
        >
          <Play size={13} />
          <span>Play now</span>
        </button>

        <button
          type="button"
          role="menuitem"
          class="ctx-item"
          onclick={() => {
            onEnqueue(track, true);
            onClose();
          }}
        >
          <ListPlus size={13} />
          <span>Play next</span>
        </button>

        <button
          type="button"
          role="menuitem"
          class="ctx-item"
          onclick={() => {
            onEnqueue(track, false);
            onClose();
          }}
        >
          <Plus size={13} />
          <span>Add to queue</span>
        </button>

        <button
          type="button"
          role="menuitem"
          class="ctx-item"
          onclick={() => {
            onStartRadio(track);
            onClose();
          }}
        >
          <Radio size={13} />
          <span>Start track radio</span>
        </button>

        <div class="ctx-sep"></div>

        <button
          type="button"
          role="menuitem"
          class="ctx-item"
          onclick={() => {
            onToggleLike(track);
            onClose();
          }}
        >
          <Heart
            size={13}
            fill={isLiked ? "#eb3223" : "none"}
            color={isLiked ? "#eb3223" : "currentColor"}
          />
          <span>{isLiked ? "Remove from liked" : "Save to liked"}</span>
        </button>

        {#if playlists.length > 0}
          <div class="ctx-subwrap">
            <button
              type="button"
              class="ctx-item split"
              onclick={() => (showPlaylists = !showPlaylists)}
            >
              <span class="ctx-left">
                <ListMusic size={13} />
                <span>Add to playlist</span>
              </span>
              <ChevronRight size={13} />
            </button>
            {#if showPlaylists}
              <div class="ctx-sublist">
                {#each playlists as pl (pl.id)}
                  <button
                    type="button"
                    role="menuitem"
                    class="ctx-item"
                    onclick={() => {
                      onAddToPlaylist(pl.id, track);
                      onClose();
                    }}
                  >
                    <span>{pl.name}</span>
                  </button>
                {/each}
              </div>
            {/if}
          </div>
        {/if}

        <button
          type="button"
          role="menuitem"
          class="ctx-item"
          onclick={() => copyTrackInfo(track)}
        >
          <Copy size={13} />
          <span>Copy track name</span>
        </button>
      {:else}
        {#if hasCurrentTrack}
          <button
            type="button"
            class="ctx-item"
            onclick={() => {
              onTogglePlayPause();
              onClose();
            }}
          >
            {#if playbackStatus === "playing"}
              <Pause size={13} />
              <span>Pause deck</span>
            {:else}
              <Play size={13} />
              <span>Resume deck</span>
            {/if}
          </button>
          <div class="ctx-sep"></div>
        {/if}

        <button
          type="button"
          role="menuitem"
          class="ctx-item"
          onclick={() => {
            onOpenSearch();
            onClose();
          }}
        >
          <Search size={13} />
          <span>Search music</span>
          <span class="ctx-kbd mono">/</span>
        </button>

        <button
          type="button"
          role="menuitem"
          class="ctx-item"
          onclick={() => {
            onNavigate("deck");
            onClose();
          }}
        >
          <Disc3 size={13} />
          <span>Turntable deck</span>
        </button>

        <button
          type="button"
          role="menuitem"
          class="ctx-item"
          onclick={() => {
            onNavigate("library");
            onClose();
          }}
        >
          <Library size={13} />
          <span>Library crate</span>
        </button>

        <button
          type="button"
          role="menuitem"
          class="ctx-item"
          onclick={() => {
            onNavigate("lyrics");
            onClose();
          }}
        >
          <Mic2 size={13} />
          <span>Toggle lyrics</span>
        </button>

        <div class="ctx-sep"></div>

        <button
          type="button"
          role="menuitem"
          class="ctx-item"
          onclick={() => {
            onNavigate("inspector");
            onClose();
          }}
        >
          <Activity size={13} />
          <span>Signal inspector</span>
        </button>

        <button
          type="button"
          role="menuitem"
          class="ctx-item"
          onclick={() => {
            onNavigate("settings");
            onClose();
          }}
        >
          <Settings size={13} />
          <span>Settings</span>
        </button>
      {/if}
    </div>
  </div>
{/if}

<style>
  .ctx-backdrop {
    position: fixed;
    inset: 0;
    z-index: 90;
  }

  .ctx-menu {
    position: fixed;
    width: 228px;
    max-height: calc(100dvh - 20px);
    overflow-y: auto;
    padding: 6px;
    border-radius: 12px;
    background: rgba(15, 16, 20, 0.96);
    backdrop-filter: blur(18px);
    border: 1px solid var(--deck-border-strong);
    box-shadow: 0 22px 54px rgba(0, 0, 0, 0.65);
    display: flex;
    flex-direction: column;
    gap: 2px;
    animation: ctx-in 110ms cubic-bezier(0.22, 1, 0.36, 1);
  }

  @keyframes ctx-in {
    from {
      opacity: 0;
      transform: scale(0.96) translateY(-3px);
    }
    to {
      opacity: 1;
      transform: scale(1) translateY(0);
    }
  }

  .ctx-header {
    display: flex;
    align-items: center;
    gap: 9px;
    padding: 6px 7px 8px;
    margin-bottom: 3px;
    border-bottom: 1px solid rgba(255, 255, 255, 0.08);
  }

  .ctx-meta {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }

  .ctx-title {
    font-size: 12px;
    font-weight: 600;
    color: var(--deck-text);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .ctx-sub {
    font-size: 10.5px;
    color: var(--deck-muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .ctx-item {
    display: flex;
    align-items: center;
    gap: 9px;
    width: 100%;
    padding: 7px 9px;
    border-radius: 7px;
    font-size: 12.5px;
    color: #e6e3dc;
    text-align: left;
    transition: background-color 100ms ease, color 100ms ease;
  }

  .ctx-item:hover {
    background: rgba(235, 50, 35, 0.18);
    color: #ffffff;
  }

  .ctx-item.split {
    justify-content: space-between;
  }

  .ctx-left {
    display: inline-flex;
    align-items: center;
    gap: 9px;
  }

  .ctx-kbd {
    margin-left: auto;
    font-size: 10px;
    padding: 1px 5px;
    border-radius: 4px;
    color: var(--deck-muted);
    background: rgba(255, 255, 255, 0.07);
  }

  .ctx-sep {
    height: 1px;
    background: rgba(255, 255, 255, 0.075);
    margin: 3px 4px;
  }

  .ctx-subwrap {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .ctx-sheet-handle {
    display: none;
  }

  .ctx-sublist {
    display: flex;
    flex-direction: column;
    gap: 1px;
    padding-left: 18px;
    max-height: 130px;
    overflow-y: auto;
  }

  @media (hover: none), (max-width: 900px) {
    .ctx-backdrop {
      background: rgba(6, 7, 10, 0.58);
      backdrop-filter: blur(4px);
    }

    .ctx-menu {
      left: 0 !important;
      right: 0;
      top: auto !important;
      bottom: 0;
      width: 100%;
      max-height: 78dvh;
      overflow-y: auto;
      padding: 8px 14px max(18px, env(safe-area-inset-bottom, 0px));
      border-radius: 18px 18px 0 0;
      border-bottom: none;
      animation: ctx-sheet-in 160ms cubic-bezier(0.22, 1, 0.36, 1);
    }

    @keyframes ctx-sheet-in {
      from {
        opacity: 0;
        transform: translateY(20px);
      }
      to {
        opacity: 1;
        transform: translateY(0);
      }
    }

    .ctx-sheet-handle {
      display: block;
      width: 36px;
      height: 4px;
      border-radius: 999px;
      background: rgba(255, 255, 255, 0.22);
      margin: 2px auto 8px;
    }

    .ctx-item {
      min-height: 42px;
      padding: 10px 12px;
      font-size: 13.5px;
      border-radius: 10px;
    }

    .ctx-kbd {
      display: none;
    }
  }
</style>
