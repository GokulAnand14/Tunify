<script lang="ts">
  import {
    AlertTriangle,
    ChevronLeft,
    ChevronRight,
    Disc3,
    Heart,
    Info,
    LayoutGrid,
    List,
    ListMusic,
    MoreHorizontal,
    Play,
    Plus,
    Radio,
    RefreshCw,
    Search,
    Shuffle,
    Trash2,
    Upload,
    X,
  } from "lucide-svelte";
  import type {
    Playlist,
    PlaylistDetail,
    SpotifyImportProgress,
    SpotifyImportResult,
    Track,
  } from "@tunify/shared-types";
  import { formatArtists, formatDuration } from "../format";
  import { isTouchLayout } from "../platform";
  import ConfirmDangerDialog from "./ConfirmDangerDialog.svelte";
  import TrackArtwork from "./TrackArtwork.svelte";

  export type CrateFilter = "playlists" | "liked" | "history";
  type ManageTab = "create" | "youtube" | "spotify";

  interface Props {
    filter: CrateFilter;
    tracks: Track[];
    activeTrackId?: string;
    likedIds: Set<string>;
    playlists: Playlist[];
    selectedPlaylist: PlaylistDetail | null;
    libraryBusy?: boolean;
    loading?: boolean;
    spotifyImportReport?: SpotifyImportResult | null;
    spotifyImportProgress?: SpotifyImportProgress | null;
    onChangeFilter: (f: CrateFilter) => void;
    onSelectPlaylist: (playlistId: string) => void;
    onCreatePlaylist: (name: string) => Promise<void> | void;
    onImportPlaylist: (urlOrId: string) => Promise<boolean>;
    onImportSpotifyCsv?: (csvContent: string, playlistName?: string) => Promise<boolean>;
    onSyncSpotifyPlaylist?: (playlistId: string) => Promise<void> | void;
    onReplacePlaylistTrack?: (
      playlistId: string,
      position: number,
      track: Track,
    ) => Promise<boolean>;
    onAddSkippedSpotifyTrack?: (
      playlistId: string,
      track: Track,
      sourceTitle: string,
    ) => Promise<boolean>;
    onSearchMatchCandidates?: (query: string) => Promise<Track[]>;
    onDismissSpotifyReport?: () => void;
    onDeletePlaylist: (playlistId: string) => Promise<void> | void;
    onRemovePlaylistTrack: (playlistId: string, index: number) => Promise<void> | void;
    onPlayFromList: (tracks: Track[], index: number) => void;
    onShufflePlay?: (tracks: Track[]) => void;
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
    spotifyImportReport = null,
    spotifyImportProgress = null,
    onChangeFilter,
    onSelectPlaylist,
    onCreatePlaylist,
    onImportPlaylist,
    onImportSpotifyCsv,
    onSyncSpotifyPlaylist,
    onReplacePlaylistTrack,
    onAddSkippedSpotifyTrack,
    onSearchMatchCandidates,
    onDismissSpotifyReport,
    onDeletePlaylist,
    onRemovePlaylistTrack,
    onPlayFromList,
    onShufflePlay,
    onToggleLike,
    onStartRadio,
    onContextTrack,
  }: Props = $props();

  let selectedIndex = $state(0);
  let hoveredIndex = $state<number | null>(null);
  let viewMode = $state<"shelf" | "list">("list");
  let manageOpen = $state(false);
  let manageTab = $state<ManageTab>("create");
  let newPlaylistName = $state("");
  let importUrl = $state("");
  let trackFilter = $state("");
  let showAllSkipped = $state(false);
  let reviewOpen = $state(false);
  let reviewAllMatches = $state(false);
  let csvInputEl = $state<HTMLInputElement | null>(null);
  let activeLookupKey = $state<string | null>(null);
  let lookupBusy = $state(false);
  let lookupResults = $state<Track[]>([]);
  let deleteTarget = $state<Playlist | null>(null);
  let deletingBusy = $state(false);
  let railEl = $state<HTMLDivElement | null>(null);

  function isSpotifyUrl(raw: string): boolean {
    const trimmed = raw.trim().toLowerCase();
    return (
      trimmed.startsWith("spotify:playlist:") ||
      trimmed.startsWith("spotify:album:") ||
      trimmed.startsWith("spotify:track:") ||
      trimmed.startsWith("spotify:artist:") ||
      trimmed.includes("open.spotify.com/") ||
      trimmed.includes("play.spotify.com/") ||
      trimmed.includes("spotify.link/") ||
      trimmed.includes("spoti.fi/")
    );
  }

  let isSpotifyInput = $derived(isSpotifyUrl(importUrl));

  let canSyncSelected = $derived.by(() => {
    const pl = selectedPlaylist?.playlist;
    if (!pl?.source_kind || !pl.source_id) return false;
    return (
      pl.source_kind === "spotify_playlist" ||
      pl.source_kind === "spotify_album" ||
      pl.source_kind === "spotify_artist"
    );
  });

  let progressPercent = $derived.by(() => {
    if (!spotifyImportProgress || spotifyImportProgress.total <= 0) return 0;
    return Math.min(
      100,
      Math.round((spotifyImportProgress.completed / spotifyImportProgress.total) * 100),
    );
  });

  let visibleMatches = $derived.by(() => {
    const list = spotifyImportReport?.matches ?? [];
    if (reviewAllMatches) return list;
    return list.filter((m) => m.confidence === "low" || m.confidence === "medium");
  });

  function formatLastSynced(unixSecs?: number): string {
    if (!unixSecs) return "";
    const diff = Math.max(0, Math.floor(Date.now() / 1000) - unixSecs);
    if (diff < 60) return "just now";
    if (diff < 3600) return `${Math.floor(diff / 60)}m ago`;
    if (diff < 86400) return `${Math.floor(diff / 3600)}h ago`;
    return `${Math.floor(diff / 86400)}d ago`;
  }

  async function handleCsvFileSelected(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = "";
    if (!file || !onImportSpotifyCsv || libraryBusy) return;
    if (file.size > 10 * 1024 * 1024) return;
    const text = await file.text();
    const baseName = file.name.replace(/\.csv$/i, "").trim() || undefined;
    const ok = await onImportSpotifyCsv(text, baseName);
    if (ok) {
      manageOpen = false;
    }
  }

  async function runMatchLookup(key: string, query: string) {
    if (!onSearchMatchCandidates) return;
    if (activeLookupKey === key) {
      activeLookupKey = null;
      lookupResults = [];
      return;
    }
    activeLookupKey = key;
    lookupBusy = true;
    lookupResults = [];
    try {
      const hits = await onSearchMatchCandidates(query);
      if (activeLookupKey === key) {
        lookupResults = hits.slice(0, 5);
      }
    } catch {
      if (activeLookupKey === key) lookupResults = [];
    } finally {
      if (activeLookupKey === key) lookupBusy = false;
    }
  }

  $effect(() => {
    if (isSpotifyInput && manageTab === "youtube") {
      manageTab = "spotify";
    }
  });

  $effect(() => {
    void filter;
    void selectedPlaylist?.playlist.id;
    hoveredIndex = null;
    trackFilter = "";
    selectedIndex = 0;
  });

  $effect(() => {
    void spotifyImportReport?.detail.playlist.id;
    showAllSkipped = false;
    reviewOpen = false;
    reviewAllMatches = false;
    activeLookupKey = null;
    lookupResults = [];
  });

  let filteredTracks = $derived.by(() => {
    const q = trackFilter.trim().toLowerCase();
    if (!q) return tracks;
    return tracks.filter((t) => {
      const title = t.title.toLowerCase();
      const artist = formatArtists(t.artists).toLowerCase();
      const album = (t.album?.title ?? "").toLowerCase();
      return title.includes(q) || artist.includes(q) || album.includes(q);
    });
  });

  $effect(() => {
    if (selectedIndex >= filteredTracks.length) {
      selectedIndex = 0;
    }
  });

  let activePreviewIdx = $derived(hoveredIndex ?? selectedIndex);
  let focusedTrack = $derived(filteredTracks[activePreviewIdx] ?? filteredTracks[0]);
  let shelfTracks = $derived(filteredTracks.slice(0, 28));

  let totalDurationSecs = $derived(
    tracks.reduce((acc, t) => acc + (t.duration_secs || 0), 0),
  );

  let heroCovers = $derived.by(() => {
    const seen = new Set<string>();
    const out: string[] = [];
    for (const t of tracks) {
      if (t.thumbnail_url && !seen.has(t.thumbnail_url)) {
        seen.add(t.thumbnail_url);
        out.push(t.thumbnail_url);
        if (out.length === 4) break;
      }
    }
    return out;
  });

  let collectionMeta = $derived.by(() => {
    if (filter === "playlists") {
      const pl = selectedPlaylist?.playlist;
      if (!pl) {
        return {
          eyebrow: "PLAYLISTS",
          title: "Select or create a playlist",
          subtitle: "Build custom crates or import public playlists from YouTube & Spotify.",
        };
      }
      const desc = pl.description ?? "";
      const eyebrow = desc.toLowerCase().includes("spotify")
        ? "SPOTIFY IMPORT"
        : desc.toLowerCase().includes("youtube")
          ? "YOUTUBE IMPORT"
          : "PLAYLIST";
      return {
        eyebrow,
        title: pl.name,
        subtitle: desc || "Local studio crate stored on this device.",
      };
    }
    if (filter === "liked") {
      return {
        eyebrow: "FAVORITES",
        title: "Liked Tracks",
        subtitle: "Tracks you've hearted across search, radio, and playlists.",
      };
    }
    return {
      eyebrow: "PLAYBACK LOG",
      title: "Listening History",
      subtitle: "Recently played sessions (paused while Incognito is on).",
    };
  });

  function formatTotalRuntime(secs: number): string {
    if (secs <= 0) return "0m";
    const hrs = Math.floor(secs / 3600);
    const mins = Math.round((secs % 3600) / 60);
    if (hrs > 0) return `${hrs}h ${mins}m`;
    return `${Math.max(1, mins)}m`;
  }

  function openManage(tab: ManageTab = "create") {
    manageTab = tab;
    manageOpen = true;
  }

  function scrollRail(direction: -1 | 1) {
    if (!railEl) {
      if (filteredTracks.length === 0) return;
      selectedIndex = (selectedIndex + direction + filteredTracks.length) % filteredTracks.length;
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
    const url = importUrl.trim();
    if (!url || libraryBusy) return;
    const ok = await onImportPlaylist(url);
    if (ok) {
      importUrl = "";
      manageOpen = false;
    }
  }

  async function confirmDeletePlaylist() {
    if (!deleteTarget || deletingBusy) return;
    deletingBusy = true;
    try {
      await onDeletePlaylist(deleteTarget.id);
      deleteTarget = null;
    } finally {
      deletingBusy = false;
    }
  }

  function originalTrackIndex(track: Track, fallbackIdx: number): number {
    if (!trackFilter.trim()) return fallbackIdx;
    const found = tracks.findIndex((t) => t.id === track.id);
    return found >= 0 ? found : fallbackIdx;
  }
</script>

<section class="crate-shell">
  <header class="crate-header">
    <div class="header-left">
      <span class="archive-tag mono">LIBRARY</span>
      <div class="filter-strip" role="tablist" aria-label="Library collections">
        <button
          type="button"
          role="tab"
          aria-selected={filter === "playlists"}
          class:active={filter === "playlists"}
          onclick={() => onChangeFilter("playlists")}
        >
          PLAYLISTS ({playlists.length})
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={filter === "liked"}
          class:active={filter === "liked"}
          onclick={() => onChangeFilter("liked")}
        >
          LIKED
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={filter === "history"}
          class:active={filter === "history"}
          onclick={() => onChangeFilter("history")}
        >
          HISTORY
        </button>
      </div>
    </div>

    <div class="header-right">
      {#if tracks.length > 0}
        <div class="track-filter-box">
          <Search size={13} />
          <input
            type="text"
            placeholder="Filter tracks..."
            bind:value={trackFilter}
            aria-label="Filter tracks in current view"
          />
          {#if trackFilter}
            <button
              type="button"
              class="filter-clear"
              onclick={() => (trackFilter = "")}
              aria-label="Clear filter"
            >
              <X size={12} />
            </button>
          {/if}
        </div>
      {/if}

      <div class="mode-toggle" role="group" aria-label="View layout">
        <button
          type="button"
          class:selected={viewMode === "list"}
          onclick={() => (viewMode = "list")}
          data-tip="Track list"
          aria-label="Track list view"
        >
          <List size={14} />
        </button>
        <button
          type="button"
          class:selected={viewMode === "shelf"}
          onclick={() => (viewMode = "shelf")}
          data-tip="Vinyl shelf"
          aria-label="Vinyl shelf view"
        >
          <LayoutGrid size={14} />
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
  </header>

  {#if manageOpen}
    <div class="manage-drawer">
      <div class="drawer-tabs" role="tablist" aria-label="Create or import playlist">
        <button
          type="button"
          role="tab"
          aria-selected={manageTab === "create"}
          class:active={manageTab === "create"}
          onclick={() => (manageTab = "create")}
        >
          New Playlist
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={manageTab === "youtube"}
          class:active={manageTab === "youtube"}
          onclick={() => (manageTab = "youtube")}
        >
          Import YouTube
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={manageTab === "spotify"}
          class:active={manageTab === "spotify"}
          onclick={() => (manageTab = "spotify")}
        >
          Import Spotify
        </button>
      </div>

      {#if manageTab === "create"}
        <form
          class="drawer-form"
          onsubmit={(e) => {
            e.preventDefault();
            void submitCreate();
          }}
        >
          <input
            type="text"
            placeholder="Playlist name (e.g. Late Night Vinyl)..."
            bind:value={newPlaylistName}
            disabled={libraryBusy}
          />
          <button type="submit" class="btn-primary" disabled={libraryBusy || !newPlaylistName.trim()}>
            Create Playlist
          </button>
        </form>
      {:else}
        <form
          class="drawer-form"
          onsubmit={(e) => {
            e.preventDefault();
            void submitImport();
          }}
        >
          <input
            type="text"
            placeholder={manageTab === "spotify"
              ? "Paste Spotify playlist, album, track, or artist URL..."
              : "Paste YouTube / YouTube Music playlist URL or ID..."}
            bind:value={importUrl}
            disabled={libraryBusy}
          />
          <button type="submit" class="btn-primary" disabled={libraryBusy || !importUrl.trim()}>
            {#if libraryBusy && (manageTab === "spotify" || isSpotifyInput)}
              Matching...
            {:else if libraryBusy}
              Importing...
            {:else if manageTab === "spotify" || isSpotifyInput}
              Import Spotify
            {:else}
              Import YouTube
            {/if}
          </button>
        </form>

        {#if manageTab === "spotify" || isSpotifyInput}
          <div class="csv-import-row">
            <input
              bind:this={csvInputEl}
              type="file"
              accept=".csv,text/csv"
              class="sr-file-input"
              onchange={handleCsvFileSelected}
            />
            <button
              type="button"
              class="btn-ghost"
              disabled={libraryBusy || !onImportSpotifyCsv}
              onclick={() => csvInputEl?.click()}
            >
              <Upload size={13} />
              <span>Import CSV (&gt;100 tracks)</span>
            </button>
            <span class="csv-hint">Supports Exportify &amp; Spotify CSV exports (up to 5,000 tracks)</span>
          </div>

          <div class="info-box import-limits-note warn">
            <span class="info-box-icon" aria-hidden="true">
              <Info size={14} />
            </span>
            <div class="info-box-body">
              <span class="info-box-title">
                {libraryBusy ? "Importing from Spotify" : "Spotify import notes"}
              </span>
              {#if libraryBusy}
                <div class="sp-progress-wrap">
                  <p class="info-box-copy mono">
                    {#if spotifyImportProgress?.phase === "matching"}
                      Matching {spotifyImportProgress.completed}/{spotifyImportProgress.total}
                      {#if spotifyImportProgress.label}
                        · {spotifyImportProgress.label}
                      {/if}
                    {:else if spotifyImportProgress?.phase === "saving"}
                      Saving matched playlist...
                    {:else}
                      Fetching Spotify metadata...
                    {/if}
                  </p>
                  <div class="sp-progress-bar">
                    <span
                      class="sp-progress-fill"
                      style={`width: ${progressPercent}%`}
                    ></span>
                  </div>
                </div>
              {:else}
                <ul class="limits-list">
                  <li><strong>Playlists, albums, tracks &amp; artists</strong> — paste any public Spotify share URL, URI, or short link.</li>
                  <li><strong>100-track embed cap</strong> — public playlist embeds expose the first 100 tracks; use <strong>Import CSV</strong> for larger playlists.</li>
                  <li><strong>YouTube Music playback</strong> — matched by title, artist, and duration; review or swap any match after import.</li>
                  <li><strong>Linked re-sync</strong> — imported playlists, albums, and artist top tracks can be re-synced anytime.</li>
                </ul>
              {/if}
            </div>
          </div>
        {/if}
      {/if}
    </div>
  {/if}

  {#if !manageOpen && libraryBusy && spotifyImportProgress}
    <div class="info-box import-report" role="status">
      <span class="info-box-icon" aria-hidden="true">
        <RefreshCw size={14} class="spin" />
      </span>
      <div class="info-box-body">
        <div class="sp-progress-wrap">
          <p class="info-box-copy mono">
            {#if spotifyImportProgress.phase === "matching"}
              Syncing {spotifyImportProgress.completed}/{spotifyImportProgress.total}
              {#if spotifyImportProgress.label}
                · {spotifyImportProgress.label}
              {/if}
            {:else if spotifyImportProgress.phase === "saving"}
              Updating playlist...
            {:else}
              Fetching Spotify metadata...
            {/if}
          </p>
          <div class="sp-progress-bar">
            <span class="sp-progress-fill" style={`width: ${progressPercent}%`}></span>
          </div>
        </div>
      </div>
    </div>
  {/if}

  {#if spotifyImportReport}
    {@const hasWarnings =
      spotifyImportReport.truncated_at_limit ||
      spotifyImportReport.skipped_tracks.length > 0 ||
      (spotifyImportReport.low_confidence_count ?? 0) > 0}
    <div class={`info-box import-report ${hasWarnings ? "warn" : "ok"}`} role="status">
      <span class="info-box-icon" aria-hidden="true">
        {#if hasWarnings}
          <AlertTriangle size={14} />
        {:else}
          <Info size={14} />
        {/if}
      </span>
      <div class="info-box-body">
        <div class="import-report-top">
          <span class="import-report-title">
            Imported <strong>{spotifyImportReport.detail.playlist.name}</strong>: matched
            <span class="mono">{spotifyImportReport.matched_count}/{spotifyImportReport.source_total}</span>
            Spotify tracks via YouTube Music.
            {#if (spotifyImportReport.low_confidence_count ?? 0) > 0}
              <span class="low-conf-chip mono">
                {spotifyImportReport.low_confidence_count} low-conf
              </span>
            {/if}
          </span>
          {#if (spotifyImportReport.matches?.length ?? 0) > 0}
            <button
              type="button"
              class="skipped-toggle"
              onclick={() => (reviewOpen = !reviewOpen)}
            >
              {reviewOpen ? "Hide match review" : "Review / swap matches"}
            </button>
          {/if}
        </div>

        {#if spotifyImportReport.truncated_at_limit}
          <p class="report-warn">
            Note: {spotifyImportReport.entity_kind === "csv"
              ? "CSV imports are capped at 5,000 tracks."
              : "Spotify’s public embed caps playlists at 100 tracks — use Import CSV for larger playlists."}
          </p>
        {/if}

        {#if reviewOpen && spotifyImportReport.matches && spotifyImportReport.matches.length > 0}
          <div class="review-panel">
            <div class="review-toolbar">
              <span class="mono review-count">
                Showing {visibleMatches.length} of {spotifyImportReport.matches.length} matches
              </span>
              <button
                type="button"
                class="skipped-toggle"
                onclick={() => (reviewAllMatches = !reviewAllMatches)}
              >
                {reviewAllMatches ? "Only medium/low" : "Show all matches"}
              </button>
            </div>
            {#if visibleMatches.length === 0}
              <p class="review-empty">All tracks matched with high confidence. Switch to "Show all matches" to swap any track.</p>
            {:else}
              <div class="review-list">
                {#each visibleMatches as entry (`rev-${entry.position}-${entry.matched_track.id}`)}
                  {@const lookupKey = `match-${entry.position}`}
                  <div class="review-row">
                    <div class="review-row-head">
                      <div class="review-copy">
                        <span class={`conf-pill mono ${entry.confidence}`}>
                          {entry.confidence.toUpperCase()} · {entry.score}
                        </span>
                        <span class="review-source">
                          {entry.source_title}
                          {#if entry.source_artists.length > 0}
                            <span class="review-muted"> — {entry.source_artists.join(", ")}</span>
                          {/if}
                        </span>
                        <span class="review-matched">
                          → {entry.matched_track.title} ({formatArtists(entry.matched_track.artists)}, {formatDuration(entry.matched_track.duration_secs)})
                        </span>
                      </div>
                      {#if onSearchMatchCandidates}
                        <button
                          type="button"
                          class="alt-chip"
                          onclick={() =>
                            runMatchLookup(
                              lookupKey,
                              `${entry.source_title} ${entry.source_artists[0] ?? ""}`.trim(),
                            )}
                        >
                          {activeLookupKey === lookupKey ? "Close" : "Search YT"}
                        </button>
                      {/if}
                    </div>
                    {#if entry.alternatives && entry.alternatives.length > 0}
                      <div class="alt-row">
                        <span class="alt-label mono">Swap:</span>
                        {#each entry.alternatives as alt (alt.id)}
                          <button
                            type="button"
                            class="alt-chip"
                            onclick={() =>
                              onReplacePlaylistTrack?.(
                                spotifyImportReport!.detail.playlist.id,
                                entry.position,
                                alt,
                              )}
                          >
                            {alt.title} · {formatArtists(alt.artists)} ({formatDuration(alt.duration_secs)})
                          </button>
                        {/each}
                      </div>
                    {/if}
                    {#if activeLookupKey === lookupKey}
                      <div class="alt-row">
                        {#if lookupBusy}
                          <span class="alt-label mono">Searching...</span>
                        {:else if lookupResults.length === 0}
                          <span class="alt-label mono">No results.</span>
                        {:else}
                          {#each lookupResults as hit (hit.id)}
                            <button
                              type="button"
                              class="alt-chip"
                              onclick={async () => {
                                const ok = await onReplacePlaylistTrack?.(
                                  spotifyImportReport!.detail.playlist.id,
                                  entry.position,
                                  hit,
                                );
                                if (ok) {
                                  activeLookupKey = null;
                                  lookupResults = [];
                                }
                              }}
                            >
                              {hit.title} · {formatArtists(hit.artists)} ({formatDuration(hit.duration_secs)})
                            </button>
                          {/each}
                        {/if}
                      </div>
                    {/if}
                  </div>
                {/each}
              </div>
            {/if}
          </div>
        {/if}

        {#if spotifyImportReport.skipped_tracks.length > 0}
          {@const hasRichSkipped = (spotifyImportReport.skipped_items?.length ?? 0) > 0}
          {@const visibleSkipped = showAllSkipped
            ? spotifyImportReport.skipped_tracks
            : spotifyImportReport.skipped_tracks.slice(0, 4)}
          <div class="report-skipped">
            <span class="skipped-label">
              Skipped ({spotifyImportReport.skipped_tracks.length} unmatched or non-track):
            </span>
            {#if hasRichSkipped && onSearchMatchCandidates && onAddSkippedSpotifyTrack}
              {@const shownItems = showAllSkipped
                ? spotifyImportReport.skipped_items!
                : spotifyImportReport.skipped_items!.slice(0, 4)}
              <div class="skipped-action-list">
                {#each shownItems as sk (`sk-${sk.title}-${sk.reason}`)}
                  {@const skKey = `skip-${sk.title}`}
                  <div class="skipped-item-row">
                    <span class="skipped-items">
                      {sk.title}{#if sk.artists?.length} — {sk.artists.join(", ")}{/if}
                      <span class="review-muted">({sk.reason})</span>
                    </span>
                    {#if sk.reason === "unmatched"}
                      <button
                        type="button"
                        class="alt-chip"
                        onclick={() =>
                          runMatchLookup(
                            skKey,
                            `${sk.title} ${sk.artists?.[0] ?? ""}`.trim(),
                          )}
                      >
                        {activeLookupKey === skKey ? "Close" : "Find & Add"}
                      </button>
                    {/if}
                    {#if activeLookupKey === skKey}
                      <div class="alt-row">
                        {#if lookupBusy}
                          <span class="alt-label mono">Searching...</span>
                        {:else if lookupResults.length === 0}
                          <span class="alt-label mono">No results.</span>
                        {:else}
                          {#each lookupResults as hit (hit.id)}
                            <button
                              type="button"
                              class="alt-chip"
                              onclick={async () => {
                                const ok = await onAddSkippedSpotifyTrack?.(
                                  spotifyImportReport!.detail.playlist.id,
                                  hit,
                                  sk.title,
                                );
                                if (ok) {
                                  activeLookupKey = null;
                                  lookupResults = [];
                                }
                              }}
                            >
                              + {hit.title} · {formatArtists(hit.artists)} ({formatDuration(hit.duration_secs)})
                            </button>
                          {/each}
                        {/if}
                      </div>
                    {/if}
                  </div>
                {/each}
              </div>
            {:else}
              <span class="skipped-items">{visibleSkipped.join(" · ")}</span>
            {/if}
            {#if spotifyImportReport.skipped_tracks.length > 4}
              <button
                type="button"
                class="skipped-toggle"
                onclick={() => (showAllSkipped = !showAllSkipped)}
              >
                {showAllSkipped
                  ? "Show less"
                  : `+${spotifyImportReport.skipped_tracks.length - 4} more`}
              </button>
            {/if}
          </div>
        {/if}
      </div>
      {#if onDismissSpotifyReport}
        <button
          type="button"
          class="info-box-close"
          onclick={onDismissSpotifyReport}
          aria-label="Dismiss Spotify import summary"
        >
          <X size={14} />
        </button>
      {/if}
    </div>
  {/if}

  <div class="crate-workspace" class:with-sidebar={filter === "playlists"}>
    {#if filter === "playlists"}
      <aside class="playlist-sidebar" aria-label="Your playlists">
        <div class="sidebar-head">
          <span class="mono">CRATES ({playlists.length})</span>
          <div class="sidebar-quick-actions">
            <button
              type="button"
              class="side-add-btn"
              onclick={() => openManage("create")}
              title="New playlist"
              aria-label="New playlist"
            >
              <Plus size={13} />
            </button>
          </div>
        </div>

        {#if playlists.length === 0}
          <div class="sidebar-empty">
            <p>No playlists yet.</p>
            <div class="sidebar-empty-btns">
              <button type="button" class="btn-primary" onclick={() => openManage("create")}>
                Create one
              </button>
              <button type="button" class="btn-ghost" onclick={() => openManage("spotify")}>
                Import Spotify
              </button>
            </div>
          </div>
        {:else}
          <div class="playlist-list">
            {#each playlists as pl (pl.id)}
              {@const isCurrent = selectedPlaylist?.playlist.id === pl.id}
              <button
                type="button"
                class="pl-item"
                class:active={isCurrent}
                onclick={() => onSelectPlaylist(pl.id)}
              >
                <span class="pl-badge" aria-hidden="true">
                  <ListMusic size={14} />
                </span>
                <span class="pl-item-meta">
                  <span class="pl-item-name">{pl.name}</span>
                  <span class="pl-item-count mono">{pl.track_count} tracks</span>
                </span>
              </button>
            {/each}
          </div>
        {/if}
      </aside>
    {/if}

    <div class="collection-stage">
      {#if !(filter === "playlists" && !selectedPlaylist)}
        <div class="collection-hero">
          <div class="hero-art" class:mosaic={heroCovers.length >= 4}>
            {#if heroCovers.length >= 4}
              {#each heroCovers as src, i (`mosaic-${i}`)}
                <img src={src} alt="" loading="lazy" />
              {/each}
            {:else if heroCovers.length > 0}
              <img class="hero-single" src={heroCovers[0]} alt="" loading="lazy" />
            {:else}
              <div class="hero-disc" aria-hidden="true">
                <Disc3 size={28} />
              </div>
            {/if}
          </div>

          <div class="hero-copy">
            <span class="hero-eyebrow mono">{collectionMeta.eyebrow}</span>
            <h1 class="hero-title">{collectionMeta.title}</h1>
            <p class="hero-sub">{collectionMeta.subtitle}</p>
            <div class="hero-stats mono">
              <span>{tracks.length} {tracks.length === 1 ? "track" : "tracks"}</span>
              {#if totalDurationSecs > 0}
                <span>·</span>
                <span>{formatTotalRuntime(totalDurationSecs)}</span>
              {/if}
              {#if trackFilter.trim() && filteredTracks.length !== tracks.length}
                <span>·</span>
                <span class="accent-stat">{filteredTracks.length} shown</span>
              {/if}
              {#if canSyncSelected && selectedPlaylist?.playlist.last_synced_at}
                <span>·</span>
                <span>Synced {formatLastSynced(selectedPlaylist.playlist.last_synced_at)}</span>
              {/if}
            </div>
          </div>

          <div class="hero-actions">
            {#if filteredTracks.length > 0}
              <button
                type="button"
                class="btn-primary"
                onclick={() => onPlayFromList(filteredTracks, 0)}
              >
                <Play size={14} fill="currentColor" />
                <span>Play all</span>
              </button>
              {#if onShufflePlay}
                <button
                  type="button"
                  class="btn-ghost"
                  onclick={() => onShufflePlay?.(filteredTracks)}
                >
                  <Shuffle size={14} />
                  <span>Shuffle</span>
                </button>
              {/if}
            {/if}
            {#if filter === "playlists" && selectedPlaylist && canSyncSelected && onSyncSpotifyPlaylist}
              <button
                type="button"
                class="btn-ghost"
                disabled={libraryBusy}
                onclick={() => onSyncSpotifyPlaylist?.(selectedPlaylist!.playlist.id)}
                aria-label={`Re-sync ${selectedPlaylist.playlist.name} from Spotify`}
              >
                <RefreshCw size={14} class={libraryBusy ? "spin" : ""} />
                <span class="hide-sm">{libraryBusy ? "Syncing..." : "Re-sync"}</span>
              </button>
            {/if}
            {#if filter === "playlists" && selectedPlaylist}
              <button
                type="button"
                class="btn-ghost btn-danger-ghost"
                onclick={() => (deleteTarget = selectedPlaylist!.playlist)}
                aria-label={`Delete ${selectedPlaylist.playlist.name}`}
              >
                <Trash2 size={14} />
                <span class="hide-sm">Delete</span>
              </button>
            {/if}
          </div>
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
      {:else if filteredTracks.length === 0}
        <div class="crate-empty">
          <div class="info-box crate-empty-box">
            <span class="info-box-icon" aria-hidden="true">
              <Info size={16} />
            </span>
            <div class="info-box-body">
              <span class="info-box-title">
                {#if trackFilter.trim()}
                  No matching tracks
                {:else if filter === "playlists"}
                  {playlists.length === 0 ? "No playlists yet" : "Playlist is empty"}
                {:else}
                  Collection is empty
                {/if}
              </span>
              <p class="info-box-copy">
                {#if trackFilter.trim()}
                  Try another search term or clear the filter.
                {:else if filter === "playlists"}
                  {playlists.length === 0
                    ? "Create a new playlist or import a public YouTube / Spotify playlist."
                    : "Add tracks from Search, the Deck, or right-click any song."}
                {:else}
                  Play or like tracks in Tunify to see them organized here.
                {/if}
              </p>
            </div>
          </div>
        </div>
      {:else if viewMode === "shelf"}
        {#if filteredTracks.length > 28}
          <div class="shelf-cap-note">
            <span class="mono">Showing first 28 of {filteredTracks.length} sleeves</span>
            <button type="button" onclick={() => (viewMode = "list")}>
              Switch to Track List
            </button>
          </div>
        {/if}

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
                  onContextTrack?.(item, filteredTracks, idx, e.clientX, e.clientY);
                }}
              >
                <button
                  type="button"
                  class="sleeve-hit"
                  onclick={() => {
                    if (isTouchLayout() && !isFocused) {
                      selectedIndex = idx;
                      return;
                    }
                    selectedIndex = idx;
                    onPlayFromList(filteredTracks, idx);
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
                onclick={() => onPlayFromList(filteredTracks, activePreviewIdx)}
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
        <div class="list-shell">
          <div class="list-head mono" aria-hidden="true">
            <span class="col-num">#</span>
            <span class="col-title">TITLE</span>
            <span class="col-album">ALBUM</span>
            <span class="col-actions"></span>
            <span class="col-dur">TIME</span>
          </div>
          <div class="list-view">
            {#each filteredTracks as item, idx (`list-${item.id}-${idx}`)}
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
                  onContextTrack?.(item, filteredTracks, idx, e.clientX, e.clientY);
                }}
              >
                <button
                  type="button"
                  class="lib-row-main"
                  onclick={() => onPlayFromList(filteredTracks, idx)}
                >
                  <span class="lib-num mono">
                    {#if isPlaying}
                      <span class="playing-bars" aria-label="Playing">
                        <span></span><span></span><span></span>
                      </span>
                    {:else}
                      {String(idx + 1).padStart(2, "0")}
                    {/if}
                  </span>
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

                <span class="lib-album">{item.album?.title ?? "—"}</span>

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
                    <button
                      type="button"
                      class="q-icon"
                      onclick={() => onStartRadio(item)}
                      aria-label="Start track radio"
                      title="Start radio"
                    >
                      <Radio size={14} />
                    </button>
                    {#if filter === "playlists" && selectedPlaylist}
                      <button
                        type="button"
                        class="q-icon"
                        onclick={() =>
                          onRemovePlaylistTrack(
                            selectedPlaylist!.playlist.id,
                            originalTrackIndex(item, idx),
                          )}
                        aria-label="Remove from playlist"
                        title="Remove from playlist"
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
                          onContextTrack(item, filteredTracks, idx, rect.left, rect.bottom + 4);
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
        </div>
      {/if}
    </div>
  </div>
</section>

<ConfirmDangerDialog
  open={deleteTarget !== null}
  title={`Delete "${deleteTarget?.name ?? ""}"?`}
  description="This permanently removes the playlist from your local library. Cached audio files are kept until cleared in Inspector."
  confirmLabel="Delete Playlist"
  busy={deletingBusy}
  onConfirm={confirmDeletePlaylist}
  onCancel={() => (deleteTarget = null)}
/>

<style>
  .crate-shell {
    height: 100%;
    width: 100%;
    min-width: 0;
    background: var(--deck-bg);
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: calc(64px + var(--banner-offset, 0px)) 26px 18px;
    overflow: hidden;
  }

  .crate-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
    flex-shrink: 0;
    min-width: 0;
    max-width: 100%;
  }

  .header-left,
  .header-right {
    display: flex;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
    min-width: 0;
    max-width: 100%;
  }

  .archive-tag {
    font-size: 11px;
    letter-spacing: 0.08em;
    color: var(--deck-muted);
  }

  .filter-strip {
    display: inline-flex;
    border: 1px solid var(--deck-border-strong);
    background: var(--deck-surface);
    border-radius: 7px;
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

  .track-filter-box {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 0 10px;
    height: 30px;
    border-radius: 999px;
    border: 1px solid var(--deck-border);
    background: var(--deck-surface);
    color: var(--deck-muted);
    width: 190px;
    transition: border-color 140ms ease;
  }

  .track-filter-box:focus-within {
    border-color: var(--accent);
    color: var(--deck-text);
  }

  .track-filter-box input {
    flex: 1;
    min-width: 0;
    background: transparent;
    border: none;
    padding: 0;
    font-size: 12px;
    color: var(--deck-text);
  }

  .track-filter-box input:focus {
    outline: none;
  }

  .filter-clear {
    color: var(--deck-muted);
    display: grid;
    place-items: center;
  }

  .filter-clear:hover {
    color: var(--deck-text);
  }

  .mini-pill {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: 11.5px;
    font-weight: 600;
    padding: 6px 12px;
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
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 12px;
    border-radius: var(--radius-md);
    background: var(--deck-surface);
    border: 1px solid var(--deck-border-strong);
    flex-shrink: 0;
  }

  .drawer-tabs {
    display: inline-flex;
    align-self: flex-start;
    gap: 4px;
    padding: 3px;
    border-radius: 8px;
    background: var(--deck-bg);
    border: 1px solid var(--deck-border);
  }

  .drawer-tabs button {
    font-size: 11.5px;
    font-weight: 600;
    padding: 5px 12px;
    border-radius: 6px;
    color: var(--deck-muted);
    transition: background-color 130ms ease, color 130ms ease;
  }

  .drawer-tabs button.active {
    background: var(--deck-surface-hi);
    color: var(--deck-text);
  }

  .drawer-form {
    display: flex;
    gap: 8px;
    align-items: center;
  }

  .drawer-form input {
    flex: 1;
    min-width: 0;
  }

  .import-limits-note {
    font-size: 11.5px;
    line-height: 1.45;
  }

  .limits-list {
    margin: 2px 0 0;
    padding-left: 16px;
    display: grid;
    gap: 2px;
    color: var(--deck-text);
    opacity: 0.9;
  }

  .limits-list strong {
    color: var(--deck-text);
    font-weight: 600;
  }

  .import-report {
    font-size: 12px;
    flex-shrink: 0;
  }

  .import-report-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
  }

  .import-report-title {
    color: var(--deck-text);
  }

  .report-warn {
    margin: 2px 0 0;
    font-size: 11.5px;
    color: var(--warn-text);
  }

  .report-skipped {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 6px;
    margin-top: 2px;
    font-size: 11.5px;
    color: var(--deck-muted);
  }

  .skipped-label {
    color: var(--deck-text);
    font-weight: 600;
  }

  .skipped-toggle {
    color: var(--accent);
    font-weight: 600;
    font-size: 11px;
  }

  .csv-import-row {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 10px;
    margin-top: 8px;
  }

  .sr-file-input {
    position: absolute;
    width: 1px;
    height: 1px;
    padding: 0;
    margin: -1px;
    overflow: hidden;
    clip: rect(0, 0, 0, 0);
    white-space: nowrap;
    border: 0;
  }

  .csv-hint {
    font-size: 11.5px;
    color: var(--deck-muted);
  }

  .sp-progress-wrap {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin-top: 2px;
  }

  .sp-progress-bar {
    height: 5px;
    width: 100%;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.1);
    overflow: hidden;
  }

  .sp-progress-fill {
    display: block;
    height: 100%;
    background: var(--accent);
    transition: width 160ms ease;
  }

  .low-conf-chip {
    display: inline-block;
    margin-left: 6px;
    padding: 1px 6px;
    border-radius: 999px;
    font-size: 10px;
    background: rgba(235, 162, 35, 0.18);
    color: var(--warn-text);
  }

  .review-panel {
    margin-top: 8px;
    padding-top: 8px;
    border-top: 1px solid var(--deck-border);
    display: flex;
    flex-direction: column;
    gap: 6px;
    max-height: 220px;
    overflow-y: auto;
  }

  .review-toolbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }

  .review-count,
  .review-empty,
  .review-muted {
    font-size: 11px;
    color: var(--deck-muted);
  }

  .review-empty {
    margin: 0;
  }

  .review-list {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .review-row {
    padding: 6px 8px;
    border-radius: 8px;
    background: rgba(0, 0, 0, 0.14);
    border: 1px solid var(--deck-border);
    display: flex;
    flex-direction: column;
    gap: 5px;
  }

  .review-row-head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 8px;
  }

  .review-copy {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    font-size: 11.5px;
  }

  .review-source {
    font-weight: 600;
    color: var(--deck-text);
  }

  .review-matched {
    color: var(--deck-muted);
    font-size: 11px;
  }

  .conf-pill {
    font-size: 9.5px;
    padding: 1px 5px;
    border-radius: 4px;
    letter-spacing: 0.04em;
  }

  .conf-pill.high {
    background: rgba(34, 197, 94, 0.18);
    color: #4ade80;
  }

  .conf-pill.medium {
    background: rgba(235, 162, 35, 0.18);
    color: var(--warn-text);
  }

  .conf-pill.low {
    background: rgba(235, 50, 35, 0.2);
    color: #ff6b61;
  }

  .alt-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 5px;
  }

  .alt-label {
    font-size: 10.5px;
    color: var(--deck-muted);
  }

  .alt-chip {
    font-size: 10.5px;
    padding: 2px 7px;
    border-radius: 6px;
    border: 1px solid var(--deck-border);
    background: rgba(255, 255, 255, 0.05);
    color: var(--deck-text);
    cursor: pointer;
    flex-shrink: 0;
  }

  .alt-chip:hover {
    border-color: var(--accent);
    color: var(--accent);
  }

  .skipped-action-list {
    width: 100%;
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin-top: 2px;
  }

  .skipped-item-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }

  :global(.spin) {
    animation: sp-spin 0.9s linear infinite;
  }

  @keyframes sp-spin {
    from {
      transform: rotate(0deg);
    }
    to {
      transform: rotate(360deg);
    }
  }

  /* Two-pane Studio Crate Workspace */
  .crate-workspace {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }

  .crate-workspace.with-sidebar {
    display: grid;
    grid-template-columns: 246px minmax(0, 1fr);
    gap: 16px;
  }

  .playlist-sidebar {
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 12px;
    border-radius: var(--radius-md);
    background: var(--deck-surface);
    border: 1px solid var(--deck-border);
    overflow: hidden;
  }

  .sidebar-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-size: 10.5px;
    letter-spacing: 0.08em;
    color: var(--deck-muted);
    padding: 0 2px 6px;
    border-bottom: 1px solid var(--deck-border);
  }

  .side-add-btn {
    width: 24px;
    height: 24px;
    border-radius: 6px;
    display: grid;
    place-items: center;
    color: var(--deck-text);
    background: rgba(255, 255, 255, 0.06);
    border: 1px solid var(--deck-border);
  }

  .side-add-btn:hover {
    border-color: var(--accent);
    color: var(--accent);
  }

  .sidebar-empty {
    margin: auto 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
    gap: 10px;
    padding: 14px 6px;
    color: var(--deck-muted);
    font-size: 12px;
  }

  .sidebar-empty p {
    margin: 0;
  }

  .sidebar-empty-btns {
    display: flex;
    flex-direction: column;
    gap: 6px;
    width: 100%;
  }

  .sidebar-empty-btns button {
    justify-content: center;
  }

  .playlist-list {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .pl-item {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    padding: 8px 9px;
    border-radius: 8px;
    text-align: left;
    border: 1px solid transparent;
    transition: background-color 120ms ease, border-color 120ms ease;
    position: relative;
  }

  .pl-item:hover {
    background: rgba(255, 255, 255, 0.05);
  }

  .pl-item.active {
    background: rgba(235, 50, 35, 0.13);
    border-color: rgba(235, 50, 35, 0.42);
  }

  .pl-badge {
    width: 32px;
    height: 32px;
    border-radius: 6px;
    background: var(--deck-surface-hi);
    border: 1px solid var(--deck-border);
    display: grid;
    place-items: center;
    color: var(--deck-muted);
    flex-shrink: 0;
  }

  .pl-item.active .pl-badge {
    background: var(--accent);
    border-color: var(--accent);
    color: #fff;
  }

  .pl-item-meta {
    min-width: 0;
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }

  .pl-item-name {
    font-size: 12.5px;
    font-weight: 600;
    color: var(--deck-text);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .pl-item-count {
    font-size: 10.5px;
    color: var(--deck-muted);
  }

  .collection-stage {
    flex: 1;
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 12px;
    overflow: hidden;
  }

  /* Collection / Playlist Hero Banner */
  .collection-hero {
    display: flex;
    align-items: center;
    gap: 16px;
    padding: 14px 16px;
    border-radius: var(--radius-md);
    background: linear-gradient(135deg, rgba(255, 255, 255, 0.05) 0%, rgba(255, 255, 255, 0.02) 100%);
    border: 1px solid var(--deck-border);
    flex-shrink: 0;
  }

  .hero-art {
    width: 76px;
    height: 76px;
    border-radius: 8px;
    overflow: hidden;
    background: var(--deck-surface-hi);
    border: 1px solid var(--deck-border-strong);
    flex-shrink: 0;
    display: grid;
    place-items: center;
    box-shadow: 0 10px 24px rgba(0, 0, 0, 0.42);
  }

  .hero-art.mosaic {
    display: grid;
    grid-template-columns: 1fr 1fr;
    grid-template-rows: 1fr 1fr;
  }

  .hero-art img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }

  .hero-disc {
    color: var(--deck-muted);
    display: grid;
    place-items: center;
  }

  .hero-copy {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 3px;
  }

  .hero-eyebrow {
    font-size: 10px;
    letter-spacing: 0.1em;
    color: var(--accent);
    font-weight: 700;
  }

  .hero-title {
    margin: 0;
    font-family: var(--font-display);
    font-size: 22px;
    font-weight: 700;
    letter-spacing: -0.015em;
    line-height: 1.15;
    color: var(--deck-text);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .hero-sub {
    margin: 0;
    font-size: 12px;
    color: var(--deck-muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .hero-stats {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 11px;
    color: var(--deck-muted);
    margin-top: 2px;
  }

  .accent-stat {
    color: var(--accent);
  }

  .hero-actions {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-shrink: 0;
  }

  .btn-danger-ghost:hover:not(:disabled) {
    border-color: var(--danger-border);
    color: var(--danger-text);
    background: var(--danger-soft);
  }

  .crate-empty {
    flex: 1;
    display: grid;
    place-items: center;
    padding: 20px;
  }

  .crate-empty-box {
    max-width: 440px;
  }

  .shelf-cap-note {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 6px 11px;
    border-radius: 7px;
    background: rgba(255, 255, 255, 0.035);
    border: 1px solid var(--deck-border);
    font-size: 11px;
    color: var(--deck-muted);
    flex-shrink: 0;
  }

  .shelf-cap-note button {
    color: var(--accent);
    font-weight: 600;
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

  /* Tabular Track List */
  .list-shell {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    border-radius: var(--radius-md);
    border: 1px solid var(--deck-border);
    background: rgba(255, 255, 255, 0.018);
    overflow: hidden;
  }

  .list-head {
    display: grid;
    grid-template-columns: 36px minmax(0, 1.8fr) minmax(0, 1fr) auto 52px;
    align-items: center;
    gap: 12px;
    padding: 8px 14px;
    font-size: 10px;
    letter-spacing: 0.09em;
    color: var(--deck-muted);
    border-bottom: 1px solid var(--deck-border);
    background: var(--deck-surface);
    flex-shrink: 0;
  }

  .list-head .col-dur {
    text-align: right;
  }

  .list-view {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    padding: 4px 6px;
    gap: 2px;
  }

  .lib-row {
    display: grid;
    grid-template-columns: minmax(0, 1.8fr) minmax(0, 1fr) auto;
    align-items: center;
    gap: 12px;
    padding: 6px 8px;
    border-radius: 7px;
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
    display: inline-flex;
    justify-content: center;
  }

  .playing-bars {
    display: inline-flex;
    align-items: flex-end;
    gap: 2px;
    height: 12px;
  }

  .playing-bars span {
    width: 2.5px;
    border-radius: 1px;
    background: var(--accent);
    animation: eq-bounce 0.9s ease-in-out infinite;
  }

  .playing-bars span:nth-child(1) {
    height: 6px;
  }
  .playing-bars span:nth-child(2) {
    height: 12px;
    animation-delay: 0.2s;
  }
  .playing-bars span:nth-child(3) {
    height: 8px;
    animation-delay: 0.4s;
  }

  @keyframes eq-bounce {
    0%,
    100% {
      transform: scaleY(0.45);
    }
    50% {
      transform: scaleY(1);
    }
  }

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

  .lib-album {
    min-width: 0;
    font-size: 12px;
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
    min-width: 42px;
    text-align: right;
  }

  /* Skeletons */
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

  @media (max-width: 920px) {
    .list-head {
      grid-template-columns: 32px minmax(0, 1fr) auto 48px;
    }

    .list-head .col-album,
    .lib-album {
      display: none;
    }

    .lib-row {
      grid-template-columns: minmax(0, 1fr) auto;
    }
  }

  @media (hover: none), (max-width: 860px) {
    .crate-shell {
      padding: calc(64px + env(safe-area-inset-top, 0px) + var(--banner-offset, 0px)) 14px 14px;
      gap: 10px;
    }

    .crate-workspace.with-sidebar {
      display: flex;
      flex-direction: column;
      gap: 10px;
    }

    .playlist-sidebar {
      flex-shrink: 0;
      padding: 8px 10px;
      gap: 6px;
    }

    .sidebar-head {
      padding-bottom: 4px;
    }

    .playlist-list {
      flex-direction: row;
      overflow-x: auto;
      overflow-y: hidden;
      gap: 6px;
      padding-bottom: 2px;
    }

    .pl-item {
      width: auto;
      flex: 0 0 auto;
      padding: 6px 10px;
    }

    .pl-badge {
      width: 26px;
      height: 26px;
    }

    .collection-hero {
      padding: 10px 12px;
      gap: 10px;
      flex-wrap: wrap;
    }

    .hero-art {
      width: 52px;
      height: 52px;
    }

    .hero-title {
      font-size: 17px;
    }

    .hero-sub {
      display: none;
    }

    .hero-actions {
      width: 100%;
    }

    .hero-actions .btn-primary {
      flex: 1;
      justify-content: center;
    }
  }

  @media (hover: none), (max-width: 720px) {
    .hide-sm {
      display: none;
    }

    .crate-header {
      gap: 8px;
    }

    .header-left {
      width: 100%;
      justify-content: space-between;
      gap: 8px;
    }

    .header-right {
      width: 100%;
      justify-content: space-between;
      gap: 6px;
    }

    .track-filter-box {
      flex: 1 1 110px;
      min-width: 0;
      width: auto;
    }

    .mini-pill {
      min-height: 34px;
      padding: 6px 10px;
      white-space: nowrap;
    }

    .mode-toggle button {
      width: 34px;
      height: 32px;
    }

    .drawer-tabs {
      width: 100%;
      display: grid;
      grid-template-columns: repeat(3, 1fr);
    }

    .drawer-tabs button {
      text-align: center;
      padding: 6px 6px;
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
