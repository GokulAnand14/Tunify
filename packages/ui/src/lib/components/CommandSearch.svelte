<script lang="ts">
  import { onMount } from "svelte";
  import { Clock, Disc3, Heart, Info, MoreHorizontal, Play, Search, X } from "lucide-svelte";
  import type { SearchSuggestions, Track } from "@tunify/shared-types";
  import { formatArtists, formatDuration } from "../format";
  import TrackArtwork from "./TrackArtwork.svelte";

  interface Props {
    open: boolean;
    query: string;
    results: Track[];
    suggestions: SearchSuggestions;
    loading: boolean;
    activeTrackId?: string;
    likedIds: Set<string>;
    onClose: () => void;
    onQueryChange: (next: string) => void;
    onSubmit: () => void;
    onPickTerm: (term: string) => void;
    onPlayFromList: (tracks: Track[], index: number) => void;
    onToggleLike: (track: Track) => void;
    onContextTrack?: (
      track: Track,
      list: Track[],
      index: number,
      x: number,
      y: number,
    ) => void;
  }

  let {
    open,
    query,
    results,
    suggestions,
    loading,
    activeTrackId,
    likedIds,
    onClose,
    onQueryChange,
    onSubmit,
    onPickTerm,
    onPlayFromList,
    onToggleLike,
    onContextTrack,
  }: Props = $props();

  const RECENT_SEARCHES_KEY = "tunify.recentSearches";

  type NavItem =
    | { kind: "term"; term: string }
    | { kind: "suggestion_track"; index: number; track: Track }
    | { kind: "result"; index: number; track: Track };

  let inputEl = $state<HTMLInputElement | null>(null);
  let selectedIdx = $state(-1);
  let bodyEl = $state<HTMLDivElement | null>(null);
  let recentSearches = $state<string[]>([]);
  let previouslyFocused: HTMLElement | null = null;
  let wasOpen = false;

  let visibleTerms = $derived(suggestions.terms.slice(0, 6));
  let navItems = $derived.by<NavItem[]>(() => {
    const items: NavItem[] = [];
    for (const term of visibleTerms) {
      items.push({ kind: "term", term });
    }
    suggestions.tracks.forEach((track, index) => {
      items.push({ kind: "suggestion_track", index, track });
    });
    results.forEach((track, index) => {
      items.push({ kind: "result", index, track });
    });
    return items;
  });

  onMount(() => {
    try {
      const raw = localStorage.getItem(RECENT_SEARCHES_KEY);
      if (raw) {
        const parsed = JSON.parse(raw);
        if (Array.isArray(parsed)) {
          recentSearches = parsed.filter((x): x is string => typeof x === "string").slice(0, 6);
        }
      }
    } catch {
      // ignore storage errors
    }
  });

  function saveRecent(list: string[]) {
    recentSearches = list;
    try {
      localStorage.setItem(RECENT_SEARCHES_KEY, JSON.stringify(list));
    } catch {
      // ignore
    }
  }

  function recordRecent(term: string) {
    const clean = term.trim();
    if (clean.length < 2) return;
    const next = [clean, ...recentSearches.filter((t) => t.toLowerCase() !== clean.toLowerCase())].slice(0, 6);
    saveRecent(next);
  }

  function removeRecent(term: string) {
    saveRecent(recentSearches.filter((t) => t !== term));
  }

  $effect(() => {
    if (open) {
      if (!wasOpen) {
        wasOpen = true;
        previouslyFocused =
          document.activeElement instanceof HTMLElement ? document.activeElement : null;
      }
      selectedIdx = -1;
      queueMicrotask(() => inputEl?.focus());
    } else if (wasOpen) {
      wasOpen = false;
      const prev = previouslyFocused;
      previouslyFocused = null;
      queueMicrotask(() => prev?.focus());
    }
  });

  $effect(() => {
    void results;
    void suggestions;
    void query;
    selectedIdx = -1;
  });

  function scrollSelectedIntoView(navIndex: number) {
    if (!bodyEl || navIndex < 0) return;
    const item = navItems[navIndex];
    if (!item) return;
    let selector = "";
    if (item.kind === "suggestion_track") selector = `[data-sg-idx="${item.index}"]`;
    else if (item.kind === "result") selector = `[data-row-idx="${item.index}"]`;
    if (!selector) return;
    const el = bodyEl.querySelector<HTMLElement>(selector);
    el?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }

  function activateNavItem(navIndex: number): boolean {
    const item = navItems[navIndex];
    if (!item) return false;
    if (item.kind === "term") {
      recordRecent(item.term);
      onPickTerm(item.term);
      return true;
    }
    if (item.kind === "suggestion_track") {
      recordRecent(query);
      onPlayFromList(suggestions.tracks, item.index);
      onClose();
      return true;
    }
    recordRecent(query);
    onPlayFromList(results, item.index);
    onClose();
    return true;
  }

  function handleKeydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      onClose();
      return;
    }
    if (navItems.length === 0) return;

    if (e.key === "ArrowDown") {
      e.preventDefault();
      selectedIdx = (selectedIdx + 1) % navItems.length;
      scrollSelectedIntoView(selectedIdx);
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      selectedIdx = selectedIdx <= 0 ? navItems.length - 1 : selectedIdx - 1;
      scrollSelectedIntoView(selectedIdx);
    } else if (e.key === "Enter" && selectedIdx >= 0) {
      if (activateNavItem(selectedIdx)) {
        e.preventDefault();
      }
    }
  }
</script>

{#if open}
  <div
    class="crate-backdrop"
    role="dialog"
    aria-modal="true"
    aria-label="Studio Crate Finder"
    tabindex="-1"
    onclick={(e) => {
      if (e.target === e.currentTarget) onClose();
    }}
    onkeydown={handleKeydown}
  >
    <div class="crate-finder">
      <div class="diagonal-edge" aria-hidden="true"></div>
      <div class="crate-watermark" aria-hidden="true">
        {results.length > 0 ? "PRESSINGS" : "DIG THE CRATE"}
      </div>

      <form
        class="finder-bar"
        onsubmit={(e) => {
          e.preventDefault();
          if (selectedIdx >= 0 && activateNavItem(selectedIdx)) {
            return;
          }
          recordRecent(query);
          onSubmit();
        }}
      >
        <div class="finder-glyph" class:pulsing={loading}>
          {#if loading}
            <Disc3 size={18} class="spin" />
          {:else}
            <Search size={17} />
          {/if}
        </div>
        <input
          bind:this={inputEl}
          type="search"
          placeholder="Spin a track, artist, or mood..."
          value={query}
          oninput={(e) => onQueryChange((e.currentTarget as HTMLInputElement).value)}
        />
        {#if query}
          <button
            type="button"
            class="clear-btn"
            onclick={() => onQueryChange("")}
            aria-label="Clear search"
          >
            <X size={14} />
          </button>
        {/if}
        <span class="kbd-hint mono">↑↓ · ↵ · ESC</span>
        <button
          type="button"
          class="mobile-close mono"
          onclick={onClose}
          aria-label="Close search"
        >
          Done
        </button>
      </form>

      {#if visibleTerms.length > 0}
        <div class="stamp-row">
          {#each visibleTerms as term, idx (term)}
            <button
              type="button"
              class="stamp-chip"
              class:selected={selectedIdx === idx}
              onmouseenter={() => (selectedIdx = idx)}
              onclick={() => {
                recordRecent(term);
                onPickTerm(term);
              }}
            >
              <span class="hash">#</span>
              {term}
            </button>
          {/each}
        </div>
      {/if}

      <div class="finder-body" bind:this={bodyEl}>
        {#if suggestions.tracks.length > 0}
          <section class="sleeve-strip-section">
            <header class="section-cap">
              <span class="eyebrow mono">INSTANT SLEEVES</span>
              <span class="cap-note mono">{suggestions.tracks.length} matches</span>
            </header>
            <div class="sleeve-strip">
              {#each suggestions.tracks as track, idx (`sg-${track.id}`)}
                {@const navPos = visibleTerms.length + idx}
                <div
                  class="sleeve-card"
                  class:selected={selectedIdx === navPos}
                  data-sg-idx={idx}
                  role="group"
                  aria-label={track.title}
                  onmouseenter={() => (selectedIdx = navPos)}
                  oncontextmenu={(e) => {
                    e.preventDefault();
                    e.stopPropagation();
                    onContextTrack?.(track, suggestions.tracks, idx, e.clientX, e.clientY);
                  }}
                >
                  <button
                    type="button"
                    class="sleeve-btn"
                    onclick={() => {
                      onPlayFromList(suggestions.tracks, idx);
                      onClose();
                    }}
                  >
                    <div class="sleeve-art-stage">
                      <span class="vinyl-peek" aria-hidden="true">
                        <span class="vinyl-core"></span>
                      </span>
                      <div class="sleeve-cover">
                        <TrackArtwork
                          trackId={track.id}
                          src={track.thumbnail_url}
                          alt={track.title}
                          size={86}
                          rounded="6px"
                        />
                        <span class="sleeve-play">
                          <Play size={14} fill="currentColor" />
                        </span>
                      </div>
                      <span class="sleeve-num mono">{String(idx + 1).padStart(2, "0")}</span>
                    </div>
                    <span class="sleeve-title">{track.title}</span>
                    <span class="sleeve-artist">{formatArtists(track.artists)}</span>
                  </button>
                </div>
              {/each}
            </div>
          </section>
        {/if}

        {#if loading && results.length === 0 && suggestions.tracks.length === 0}
          <div class="sk-search-list" aria-label="Searching stacks">
            {#each [0, 1, 2, 3, 4] as i (i)}
              <div class="sk-search-row">
                <span class="skeleton-shimmer sk-s-num"></span>
                <span class="skeleton-shimmer sk-s-art"></span>
                <div class="sk-s-meta">
                  <span class="skeleton-shimmer sk-s-title"></span>
                  <span class="skeleton-shimmer sk-s-sub"></span>
                </div>
                <span class="skeleton-shimmer sk-s-dur"></span>
              </div>
            {/each}
          </div>
        {:else if results.length > 0}
          <section class="deck-results-section">
            <header class="section-cap">
              <span class="eyebrow mono">TRACK PRESSINGS</span>
              <span class="cap-note mono">{results.length} found</span>
            </header>
            <div class="finder-deck">
              {#each results as track, idx (`res-${track.id}-${idx}`)}
                {@const isPlaying = track.id === activeTrackId}
                {@const navPos = visibleTerms.length + suggestions.tracks.length + idx}
                {@const isSelected = navPos === selectedIdx}
                {@const isLiked = likedIds.has(track.id)}
                <div
                  class="finder-row"
                  class:active={isPlaying}
                  class:selected={isSelected}
                  data-row-idx={idx}
                  role="group"
                  aria-label={track.title}
                  onmouseenter={() => (selectedIdx = navPos)}
                  oncontextmenu={(e) => {
                    e.preventDefault();
                    e.stopPropagation();
                    onContextTrack?.(track, results, idx, e.clientX, e.clientY);
                  }}
                >
                  <button
                    type="button"
                    class="row-hit"
                    onclick={() => {
                      recordRecent(query);
                      onPlayFromList(results, idx);
                      onClose();
                    }}
                  >
                    <span class="row-num mono">{String(idx + 1).padStart(2, "0")}</span>
                    <TrackArtwork
                      trackId={track.id}
                      src={track.thumbnail_url}
                      alt={track.title}
                      size={38}
                      rounded="6px"
                    />
                    <div class="row-meta">
                      <span class="row-title">{track.title}</span>
                      <span class="row-sub">
                        {formatArtists(track.artists)}
                        {#if track.album}
                          · {track.album.title}
                        {/if}
                      </span>
                    </div>
                  </button>

                  <div class="row-tail">
                    <div class="row-tools">
                      <button
                        type="button"
                        class="tool-btn"
                        class:liked={isLiked}
                        onclick={() => onToggleLike(track)}
                        aria-label={isLiked ? "Remove like" : "Like"}
                      >
                        <Heart size={13} fill={isLiked ? "currentColor" : "none"} />
                      </button>
                      {#if onContextTrack}
                        <button
                          type="button"
                          class="tool-btn"
                          onclick={(e) => {
                            const rect = e.currentTarget.getBoundingClientRect();
                            onContextTrack(track, results, idx, rect.left, rect.bottom + 4);
                          }}
                          aria-label="Track options"
                        >
                          <MoreHorizontal size={14} />
                        </button>
                      {/if}
                    </div>
                    <span class="row-dur mono">{formatDuration(track.duration_secs)}</span>
                  </div>
                </div>
              {/each}
            </div>
          </section>
        {:else if !query.trim()}
          {#if recentSearches.length > 0}
            <section class="recent-section">
              <header class="section-cap">
                <span class="eyebrow mono">RECENT SEARCHES</span>
                <button
                  type="button"
                  class="recent-clear mono"
                  onclick={() => saveRecent([])}
                >
                  Clear
                </button>
              </header>
              <div class="recent-chips">
                {#each recentSearches as term (term)}
                  <div class="recent-pill">
                    <button
                      type="button"
                      class="recent-hit"
                      onclick={() => {
                        recordRecent(term);
                        onPickTerm(term);
                      }}
                    >
                      <Clock size={12} />
                      <span>{term}</span>
                    </button>
                    <button
                      type="button"
                      class="recent-del"
                      onclick={() => removeRecent(term)}
                      aria-label={`Remove ${term}`}
                    >
                      <X size={11} />
                    </button>
                  </div>
                {/each}
              </div>
            </section>
          {/if}
          <div class="crate-empty idle">
            <div class="info-box idle-box">
              <span class="info-box-icon" aria-hidden="true">
                <Info size={15} />
              </span>
              <div class="info-box-body">
                <span class="info-box-title">Start typing for instant YouTube Music pressings</span>
                <div class="idle-keys mono">
                  <span><strong>/</strong> Finder</span>
                  <span><strong>Space</strong> Drop / Lift Needle</span>
                  <span><strong>L</strong> Synced Lyrics</span>
                </div>
              </div>
            </div>
          </div>
        {:else if !loading}
          <div class="crate-empty">
            <div class="info-box idle-box">
              <span class="info-box-icon" aria-hidden="true">
                <Info size={15} />
              </span>
              <div class="info-box-body">
                <span class="info-box-title">Nothing matched "{query}"</span>
                <p class="info-box-copy">Try another artist, track title, or search phrase.</p>
              </div>
            </div>
          </div>
        {/if}
      </div>
    </div>
  </div>
{/if}

<style>
  .crate-backdrop {
    position: fixed;
    inset: 0;
    background: rgba(6, 7, 10, 0.72);
    backdrop-filter: blur(18px);
    display: flex;
    justify-content: center;
    align-items: flex-start;
    padding: max(58px, env(safe-area-inset-top, 0px)) 20px 24px;
    z-index: 90;
  }

  .crate-finder {
    position: relative;
    overflow: hidden;
    width: min(820px, 100%);
    max-height: min(760px, 84dvh);
    display: flex;
    flex-direction: column;
    background: rgba(13, 14, 18, 0.96);
    border: 1px solid rgba(255, 255, 255, 0.11);
    border-radius: 16px;
    box-shadow: 0 34px 90px rgba(0, 0, 0, 0.68);
    color: var(--deck-text);
  }

  .diagonal-edge {
    position: absolute;
    top: 0;
    right: -40px;
    width: 190px;
    height: 100%;
    background: linear-gradient(155deg, rgba(235, 50, 35, 0.11), transparent 62%);
    clip-path: polygon(36% 0, 100% 0, 100% 100%, 0 100%);
    pointer-events: none;
    z-index: 0;
  }

  .crate-watermark {
    position: absolute;
    right: 18px;
    bottom: 8px;
    font-family: var(--font-display);
    font-weight: 800;
    font-size: clamp(46px, 7vw, 84px);
    line-height: 0.85;
    letter-spacing: -0.025em;
    color: rgba(255, 255, 255, 0.03);
    pointer-events: none;
    user-select: none;
    z-index: 0;
  }

  .finder-bar {
    position: relative;
    z-index: 2;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 16px 20px;
    border-bottom: 1px solid rgba(255, 255, 255, 0.08);
  }

  .finder-glyph {
    color: var(--accent);
    display: grid;
    place-items: center;
    flex-shrink: 0;
  }

  .finder-bar input {
    flex: 1;
    border: none;
    background: transparent;
    padding: 4px 0;
    font-size: 16px;
    font-weight: 500;
    color: #f4f2ec;
  }

  .finder-bar input::placeholder {
    color: rgba(244, 242, 236, 0.38);
  }

  .finder-bar input:focus {
    outline: none;
  }

  .clear-btn {
    width: 24px;
    height: 24px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    color: var(--deck-muted);
    background: rgba(255, 255, 255, 0.06);
  }

  .clear-btn:hover {
    color: var(--deck-text);
    background: rgba(255, 255, 255, 0.14);
  }

  .kbd-hint {
    font-size: 10.5px;
    padding: 4px 8px;
    border-radius: 6px;
    border: 1px solid rgba(255, 255, 255, 0.1);
    color: var(--deck-muted);
    letter-spacing: 0.04em;
    flex-shrink: 0;
  }

  .mobile-close {
    display: none;
    font-size: 11.5px;
    font-weight: 600;
    color: var(--accent);
    padding: 4px 8px;
    flex-shrink: 0;
  }

  .stamp-row {
    position: relative;
    z-index: 2;
    display: flex;
    gap: 7px;
    padding: 10px 20px;
    flex-wrap: wrap;
    border-bottom: 1px solid rgba(255, 255, 255, 0.06);
  }

  .stamp-chip {
    font-size: 11.5px;
    font-weight: 500;
    padding: 4px 11px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.05);
    border: 1px solid rgba(255, 255, 255, 0.09);
    color: rgba(244, 242, 236, 0.85);
    display: inline-flex;
    align-items: center;
    gap: 4px;
    transition: border-color 120ms ease, background 120ms ease, transform 120ms ease;
  }

  .stamp-chip .hash {
    color: var(--accent);
    font-weight: 700;
  }

  .stamp-chip:hover,
  .stamp-chip.selected {
    background: rgba(235, 50, 35, 0.14);
    border-color: rgba(235, 50, 35, 0.45);
    color: #fff;
    transform: translateY(-1px);
  }

  .finder-body {
    position: relative;
    z-index: 2;
    overflow-y: auto;
    padding: 14px 20px 20px;
    display: flex;
    flex-direction: column;
    gap: 18px;
  }

  .section-cap {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    margin-bottom: 10px;
  }

  .eyebrow {
    font-size: 10px;
    font-weight: 700;
    letter-spacing: 0.12em;
    color: var(--accent);
  }

  .cap-note {
    font-size: 10.5px;
    color: var(--deck-muted);
  }

  .sleeve-strip {
    display: flex;
    gap: 14px;
    overflow-x: auto;
    padding: 4px 2px 6px;
  }

  .sleeve-card {
    flex: 0 0 112px;
  }

  .sleeve-btn {
    width: 100%;
    text-align: left;
    display: flex;
    flex-direction: column;
    gap: 5px;
  }

  .sleeve-art-stage {
    position: relative;
    width: 104px;
    height: 86px;
  }

  .vinyl-peek {
    position: absolute;
    top: 4px;
    left: 16px;
    width: 78px;
    height: 78px;
    border-radius: 50%;
    background:
      radial-gradient(circle at center, rgba(255, 255, 255, 0.12) 0 42%, transparent 43%),
      radial-gradient(circle at center, #08080a 0 100%);
    box-shadow: 0 6px 14px rgba(0, 0, 0, 0.55);
    display: grid;
    place-items: center;
    transition: transform 220ms cubic-bezier(0.22, 1, 0.36, 1);
  }

  .vinyl-core {
    width: 24px;
    height: 24px;
    border-radius: 50%;
    background: var(--accent);
    box-shadow: inset 0 0 0 8px var(--accent), inset 0 0 0 11px #0c0c0f;
  }

  .sleeve-card:hover .vinyl-peek,
  .sleeve-card.selected .vinyl-peek {
    transform: translateX(18px) rotate(28deg);
  }

  .sleeve-cover {
    position: relative;
    width: 86px;
    height: 86px;
    border-radius: 6px;
    overflow: hidden;
    box-shadow: 0 10px 22px rgba(0, 0, 0, 0.48);
    z-index: 2;
  }

  .sleeve-play {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    background: rgba(10, 10, 14, 0.56);
    color: #fff;
    opacity: 0;
    transition: opacity 130ms ease;
  }

  .sleeve-card:hover .sleeve-play,
  .sleeve-card.selected .sleeve-play {
    opacity: 1;
  }

  .sleeve-num {
    position: absolute;
    top: 5px;
    left: 6px;
    z-index: 3;
    font-size: 9.5px;
    font-weight: 700;
    padding: 2px 5px;
    border-radius: 4px;
    background: rgba(12, 13, 16, 0.78);
    color: rgba(255, 255, 255, 0.9);
  }

  .sleeve-title {
    font-size: 12px;
    font-weight: 600;
    color: var(--deck-text);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .sleeve-artist {
    font-size: 11px;
    color: var(--deck-muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .finder-deck {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .finder-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 7px 10px;
    border-radius: 8px;
    border: 1px solid transparent;
    transition: background 120ms ease, border-color 120ms ease;
  }

  .finder-row:hover,
  .finder-row.selected {
    background: rgba(255, 255, 255, 0.055);
  }

  .finder-row.selected {
    border-color: rgba(255, 255, 255, 0.14);
  }

  .finder-row.active {
    background: rgba(235, 50, 35, 0.12);
    border-color: rgba(235, 50, 35, 0.34);
  }

  .row-hit {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 11px;
    text-align: left;
  }

  .row-num {
    width: 22px;
    font-size: 11px;
    color: var(--deck-muted);
    flex-shrink: 0;
  }

  .finder-row.active .row-num,
  .finder-row.active .row-title {
    color: var(--accent);
  }

  .row-meta {
    min-width: 0;
    display: flex;
    flex-direction: column;
  }

  .row-title {
    font-size: 13px;
    font-weight: 500;
    color: var(--deck-text);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .row-sub {
    font-size: 11.5px;
    color: var(--deck-muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .row-tail {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-shrink: 0;
  }

  .row-tools {
    display: flex;
    align-items: center;
    gap: 2px;
    opacity: 0;
    transition: opacity 120ms ease;
  }

  .finder-row:hover .row-tools,
  .finder-row.selected .row-tools,
  .finder-row.active .row-tools {
    opacity: 1;
  }

  .tool-btn {
    width: 26px;
    height: 26px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    color: var(--deck-muted);
  }

  .tool-btn:hover {
    color: var(--deck-text);
    background: rgba(255, 255, 255, 0.1);
  }

  .tool-btn.liked {
    color: var(--accent);
  }

  .row-dur {
    font-size: 11.5px;
    color: var(--deck-muted);
    min-width: 38px;
    text-align: right;
  }

  .crate-empty {
    padding: 20px 8px;
    display: flex;
    justify-content: center;
  }

  .idle-box {
    max-width: 460px;
    width: 100%;
  }

  .idle-keys {
    display: flex;
    gap: 12px;
    flex-wrap: wrap;
    font-size: 11px;
    color: var(--deck-muted);
    margin-top: 2px;
  }

  .idle-keys strong {
    color: var(--accent);
  }

  .recent-section {
    display: flex;
    flex-direction: column;
    gap: 10px;
    margin-bottom: 12px;
  }

  .recent-clear {
    font-size: 10.5px;
    color: var(--deck-muted);
    padding: 2px 6px;
  }

  .recent-clear:hover {
    color: var(--accent);
  }

  .recent-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .recent-pill {
    display: inline-flex;
    align-items: center;
    background: rgba(255, 255, 255, 0.05);
    border: 1px solid rgba(255, 255, 255, 0.09);
    border-radius: 999px;
    padding: 3px 6px 3px 10px;
    gap: 4px;
  }

  .recent-hit {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    color: var(--deck-text);
  }

  .recent-del {
    width: 20px;
    height: 20px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    color: var(--deck-muted);
  }

  .recent-del:hover {
    color: var(--accent);
    background: rgba(255, 255, 255, 0.08);
  }

  .sk-search-list {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .sk-search-row {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 8px 10px;
  }

  .sk-s-num {
    width: 18px;
    height: 11px;
  }

  .sk-s-art {
    width: 38px;
    height: 38px;
    border-radius: 6px;
    flex-shrink: 0;
  }

  .sk-s-meta {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .sk-s-title {
    width: 56%;
    height: 13px;
  }

  .sk-s-sub {
    width: 34%;
    height: 10px;
  }

  .sk-s-dur {
    width: 34px;
    height: 11px;
  }

  @media (hover: none), (max-width: 900px) {
    .crate-backdrop {
      padding: max(10px, env(safe-area-inset-top)) 10px max(10px, env(safe-area-inset-bottom));
      align-items: stretch;
    }

    .crate-finder {
      max-height: 100%;
      border-radius: 14px;
    }

    .finder-bar {
      padding: 12px 14px;
    }

    .finder-bar input {
      font-size: 15px;
    }

    .kbd-hint,
    .idle-keys {
      display: none;
    }

    .mobile-close {
      display: inline-flex;
    }

    .stamp-row {
      padding: 8px 14px;
      flex-wrap: nowrap;
      overflow-x: auto;
      scrollbar-width: none;
    }

    .stamp-row::-webkit-scrollbar {
      display: none;
    }

    .stamp-chip {
      flex-shrink: 0;
    }

    .finder-body {
      padding: 12px 14px 16px;
    }

    .finder-row {
      padding: 8px 10px;
    }

    .row-tools {
      opacity: 0.92;
    }

    .tool-btn {
      width: 34px;
      height: 34px;
    }
  }
</style>
