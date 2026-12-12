<script lang="ts">
  import { onMount } from "svelte";
  import {
    AlertOctagon,
    ArrowLeft,
    Check,
    Download,
    History,
    KeyRound,
    Library,
    RefreshCw,
    Save,
    Trash2,
    Upload,
  } from "lucide-svelte";
  import type {
    AppSettings,
    AudioQuality,
    PlaybackState,
    UpdateInfo,
  } from "@tunify/shared-types";
  import { tunifyApi } from "../api";
  import { isMobileRuntime } from "../platform";
  import ConfirmDangerDialog from "./ConfirmDangerDialog.svelte";

  export type DeckTheme = "paper" | "crimson" | "noir";

  type DangerActionKind = "cache" | "history" | "library" | "factory" | null;

  interface Props {
    settings: AppSettings;
    deckTheme: DeckTheme;
    updateInfo?: UpdateInfo | null;
    onUpdateChecked?: (next: UpdateInfo) => void;
    onOpenUpdate?: () => void;
    onThemeChange: (next: DeckTheme) => void;
    onSaved: (next: AppSettings) => void;
    onLibraryChanged: () => Promise<void> | void;
    onFactoryReset?: (defaults: AppSettings, playback: PlaybackState) => Promise<void> | void;
    onBack?: () => void;
  }

  let {
    settings,
    deckTheme,
    updateInfo = null,
    onUpdateChecked,
    onOpenUpdate,
    onThemeChange,
    onSaved,
    onLibraryChanged,
    onFactoryReset,
    onBack,
  }: Props = $props();

  const DECK_THEMES: { id: DeckTheme; name: string; desc: string; left: string; right: string }[] = [
    {
      id: "paper",
      name: "Studio Paper",
      desc: "Matte obsidian & warm paper deck",
      left: "#121316",
      right: "#e5dec9",
    },
    {
      id: "crimson",
      name: "Signal Crimson",
      desc: "Obsidian chassis & vivid red stage",
      left: "#121316",
      right: "#eb2d1e",
    },
    {
      id: "noir",
      name: "Archival Noir",
      desc: "Full matte studio darkroom",
      left: "#0e0f12",
      right: "#16181e",
    },
  ];

  const QUALITY_OPTIONS: { id: AudioQuality; label: string; note: string }[] = [
    { id: "high", label: "High", note: "Best AAC/M4A" },
    { id: "medium", label: "Medium", note: "~128 kbps" },
    { id: "low", label: "Low", note: "Data saver" },
  ];

  const CACHE_PRESETS = [512, 1024, 4096];
  const isMobile = isMobileRuntime();

  let aiEnabled = $state(false);
  let aiModel = $state("minimaxai/minimax-m3.1-flash");
  let aiEndpoint = $state("https://integrate.api.nvidia.com/v1/chat/completions");
  let sponsorblock = $state(true);
  let quality = $state<AudioQuality>("high");
  let cacheMaxMb = $state(1024);
  let apiKeyInput = $state("");
  let statusMsg = $state("");
  let errorMsg = $state("");
  let busy = $state(false);

  let pendingDanger = $state<DangerActionKind>(null);
  let dangerBusy = $state(false);
  let appVersion = $state("0.1.0");
  let checkingUpdates = $state(false);
  let updateNote = $state("");

  onMount(() => {
    void tunifyApi
      .getAppVersion()
      .then((v) => {
        if (v) appVersion = v;
      })
      .catch(() => {});
  });

  async function checkUpdates() {
    checkingUpdates = true;
    updateNote = "";
    errorMsg = "";
    try {
      const next = await tunifyApi.checkForUpdate();
      appVersion = next.current_version;
      onUpdateChecked?.(next);
      if (next.update_available) {
        updateNote = `Update available: v${next.latest_version}`;
        onOpenUpdate?.();
      } else {
        updateNote = `Up to date (v${next.current_version}).`;
      }
    } catch (e) {
      errorMsg = String(e);
    } finally {
      checkingUpdates = false;
    }
  }

  let dangerConfig = $derived.by(() => {
    if (pendingDanger === "cache") {
      return {
        title: "Clear audio cache?",
        description: "Removes cached stream files from local storage. Liked songs, playlists, and settings stay untouched.",
        items: ["Cached M4A/Opus audio tracks"],
        confirmLabel: "Clear Cache",
        requirePhrase: undefined,
      };
    }
    if (pendingDanger === "history") {
      return {
        title: "Clear listening history?",
        description: "Removes every entry from your recent playback feed across Deck and Library.",
        items: ["All recently played track entries"],
        confirmLabel: "Clear History",
        requirePhrase: undefined,
      };
    }
    if (pendingDanger === "library") {
      return {
        title: "Erase entire music library?",
        description: "This permanently clears your local SQLite music collection. Your playback preferences and API key remain safe.",
        items: [
          "All saved playlists and track order",
          "All liked songs",
          "Listening history and cached lyrics",
        ],
        confirmLabel: "Erase Library",
        requirePhrase: undefined,
      };
    }
    return {
      title: "Reset all app data?",
      description: "Returns Tunify to a fresh local state and stops active playback. Export JSON first if you want a backup.",
      items: [
        "Playlists, liked songs, listening history, and cached lyrics",
        "Disk audio cache",
        "NVIDIA NIM API key, settings, and deck finish theme",
      ],
      confirmLabel: "Erase Everything",
      requirePhrase: "RESET",
    };
  });

  $effect(() => {
    aiEnabled = settings.ai_enabled;
    aiModel = settings.ai_model;
    aiEndpoint = settings.ai_endpoint;
    sponsorblock = settings.sponsorblock_enabled;
    quality = settings.preferred_audio_quality;
    cacheMaxMb = settings.cache_max_mb;
  });

  async function save() {
    busy = true;
    statusMsg = "";
    errorMsg = "";
    try {
      const updated = await tunifyApi.updateSettings(
        {
          ai_enabled: aiEnabled,
          nvidia_api_key_set: settings.nvidia_api_key_set,
          ai_model: aiModel.trim(),
          ai_endpoint: aiEndpoint.trim(),
          sponsorblock_enabled: sponsorblock,
          preferred_audio_quality: quality,
          cache_max_mb: Number(cacheMaxMb) || 1024,
        },
        apiKeyInput.trim() || undefined,
      );
      apiKeyInput = "";
      onSaved(updated);
      statusMsg = "Settings saved.";
    } catch (e) {
      errorMsg = String(e);
    } finally {
      busy = false;
    }
  }

  async function clearKey() {
    busy = true;
    errorMsg = "";
    try {
      const updated = await tunifyApi.clearNvidiaApiKey();
      onSaved(updated);
      statusMsg = "NVIDIA NIM API key cleared.";
    } catch (e) {
      errorMsg = String(e);
    } finally {
      busy = false;
    }
  }

  async function testAi() {
    busy = true;
    statusMsg = "";
    errorMsg = "";
    try {
      const reply = await tunifyApi.aiTestConnection();
      statusMsg = `NVIDIA NIM response: ${reply}`;
    } catch (e) {
      errorMsg = String(e);
    } finally {
      busy = false;
    }
  }

  async function exportLibrary() {
    const json = await tunifyApi.exportLibraryJson();
    const blob = new Blob([json], { type: "application/json" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = "tunify-library.json";
    a.click();
    URL.revokeObjectURL(url);
    statusMsg = "Exported tunify-library.json";
  }

  async function importLibrary(ev: Event) {
    const input = ev.target as HTMLInputElement;
    const file = input.files?.[0];
    if (!file) return;
    try {
      const text = await file.text();
      const count = await tunifyApi.importLibraryJson(text);
      await onLibraryChanged();
      statusMsg = `Imported ${count} items.`;
    } catch (e) {
      errorMsg = String(e);
    } finally {
      input.value = "";
    }
  }

  async function executeDangerAction() {
    if (!pendingDanger) return;
    dangerBusy = true;
    statusMsg = "";
    errorMsg = "";
    try {
      if (pendingDanger === "cache") {
        await tunifyApi.clearAudioCache();
        statusMsg = "Local audio cache purged.";
      } else if (pendingDanger === "history") {
        await tunifyApi.clearListeningHistory();
        await onLibraryChanged();
        statusMsg = "Listening history cleared.";
      } else if (pendingDanger === "library") {
        await tunifyApi.clearLibraryData();
        await onLibraryChanged();
        statusMsg = "Playlists, liked songs, and history erased.";
      } else if (pendingDanger === "factory") {
        const [defaults, pb] = await tunifyApi.factoryResetApp();
        if (onFactoryReset) {
          await onFactoryReset(defaults, pb);
        } else {
          onSaved(defaults);
          await onLibraryChanged();
        }
        statusMsg = "All local Tunify data has been reset.";
      }
      pendingDanger = null;
    } catch (e) {
      errorMsg = String(e);
    } finally {
      dangerBusy = false;
    }
  }
</script>

<section class="studio-settings">
  <div class="settings-banner">
    <div class="banner-wedge" aria-hidden="true"></div>
    <div class="banner-wm" aria-hidden="true">CONFIG</div>

    <div class="banner-row">
      <div class="banner-titles">
        <span class="eyebrow mono">STUDIO PREFERENCES</span>
        <h2>Settings</h2>
      </div>

      <div class="banner-actions">
        <button type="button" class="pill-save" disabled={busy} onclick={save}>
          <Save size={14} />
          <span>Save changes</span>
        </button>
        {#if onBack}
          <button type="button" class="pill-back" onclick={onBack}>
            <ArrowLeft size={13} />
            <span>Deck</span>
          </button>
        {/if}
      </div>
    </div>
  </div>

  {#if statusMsg}
    <p class="status-ok mono">{statusMsg}</p>
  {/if}
  {#if errorMsg}
    <p class="status-err mono">{errorMsg}</p>
  {/if}

  <div class="studio-section">
    <span class="sec-idx mono">01 // DECK FINISH</span>
    <div class="theme-grid">
      {#each DECK_THEMES as theme (theme.id)}
        <button
          type="button"
          class="theme-card"
          class:active={deckTheme === theme.id}
          onclick={() => onThemeChange(theme.id)}
        >
          <span
            class="theme-chip"
            style={`background: linear-gradient(112deg, ${theme.left} 48%, ${theme.right} 49%);`}
          >
            <span class="chip-disc"></span>
          </span>
          <span class="theme-meta">
            <strong>{theme.name}</strong>
            <small>{theme.desc}</small>
          </span>
        </button>
      {/each}
    </div>
  </div>

  <div class="studio-section">
    <span class="sec-idx mono">02 // AUDIO &amp; CACHE</span>

    <div class="control-block">
      <span class="ctrl-label">Stream quality target</span>
      <div class="seg-group" role="radiogroup" aria-label="Audio stream quality">
        {#each QUALITY_OPTIONS as opt (opt.id)}
          <button
            type="button"
            class="seg-opt"
            class:selected={quality === opt.id}
            onclick={() => (quality = opt.id)}
          >
            <strong>{opt.label}</strong>
            <small>{opt.note}</small>
          </button>
        {/each}
      </div>
    </div>

    <label class="switch-row">
      <span class="switch-copy">
        <strong>SponsorBlock skip</strong>
        <small>Automatically skip non-music intros, outros, and sponsor reads</small>
      </span>
      <input type="checkbox" class="studio-switch" bind:checked={sponsorblock} />
    </label>

    <div class="control-block">
      <div class="cache-head">
        <span class="ctrl-label">Audio cache limit (MB)</span>
        <div class="preset-chips">
          {#each CACHE_PRESETS as mb (mb)}
            <button
              type="button"
              class="preset-chip mono"
              class:selected={Number(cacheMaxMb) === mb}
              onclick={() => (cacheMaxMb = mb)}
            >
              {mb >= 1024 ? `${mb / 1024} GB` : `${mb} MB`}
            </button>
          {/each}
        </div>
      </div>
      <input type="number" class="studio-input mono" min="64" max="20480" bind:value={cacheMaxMb} />
    </div>
  </div>

  <div class="studio-section">
    <span class="sec-idx mono">03 // AI STUDIO (NVIDIA NIM)</span>

    <label class="switch-row">
      <span class="switch-copy">
        <strong>Enable NVIDIA NIM assistant</strong>
        <small>Unlocks natural-language playlist builder and optional lyric insights</small>
      </span>
      <input type="checkbox" class="studio-switch" bind:checked={aiEnabled} />
    </label>

    <div class="fields-grid">
      <label class="control-block">
        <span class="ctrl-label">Model ID</span>
        <input type="text" class="studio-input mono" bind:value={aiModel} />
      </label>

      <label class="control-block">
        <span class="ctrl-label">Endpoint URL</span>
        <input type="text" class="studio-input mono" bind:value={aiEndpoint} />
      </label>
    </div>

    <label class="control-block">
      <span class="ctrl-label">
        NVIDIA API Key
        {#if settings.nvidia_api_key_set}
          <em class="key-set mono">· stored locally</em>
        {/if}
      </span>
      <input
        type="password"
        class="studio-input mono"
        placeholder={settings.nvidia_api_key_set ? "Enter new key to replace" : "nvapi-..."}
        bind:value={apiKeyInput}
      />
    </label>

    <div class="row-actions">
      <button type="button" class="pill-btn" disabled={busy || !aiEnabled} onclick={testAi}>
        <Check size={13} />
        <span>Test connection</span>
      </button>
      {#if settings.nvidia_api_key_set}
        <button type="button" class="pill-btn" disabled={busy} onclick={clearKey}>
          <KeyRound size={13} />
          <span>Clear key</span>
        </button>
      {/if}
    </div>
  </div>

  <div class="studio-section">
    <span class="sec-idx mono">04 // LIBRARY BACKUP</span>
    <div class="row-actions">
      <button type="button" class="pill-btn" onclick={exportLibrary}>
        <Download size={13} />
        <span>Export JSON</span>
      </button>
      <label class="pill-btn upload-btn">
        <Upload size={13} />
        <span>Import JSON</span>
        <input type="file" accept=".json,application/json" onchange={importLibrary} hidden />
      </label>
    </div>
  </div>

  <div class="studio-section">
    <span class="sec-idx mono">05 // UPDATES</span>
    <div class="danger-row">
      <div class="danger-info">
        <strong>Tunify v{updateInfo?.current_version ?? appVersion}</strong>
        <span>
          {#if updateNote}
            {updateNote}
          {:else if updateInfo?.update_available}
            New release v{updateInfo.latest_version} is available on GitHub
          {:else}
            {isMobile
              ? "Checks GitHub Releases for new Android builds"
              : "Checks GitHub Releases for new desktop and Android builds"}
          {/if}
        </span>
      </div>
      <div class="row-actions">
        {#if updateInfo?.update_available && onOpenUpdate}
          <button type="button" class="pill-save" onclick={onOpenUpdate}>
            <Download size={13} />
            <span>Update to v{updateInfo.latest_version}</span>
          </button>
        {/if}
        <button type="button" class="pill-btn" disabled={checkingUpdates} onclick={checkUpdates}>
          <RefreshCw size={13} />
          <span>{checkingUpdates ? "Checking..." : "Check for updates"}</span>
        </button>
      </div>
    </div>
  </div>

  <div class="studio-section danger-zone">
    <span class="sec-idx danger mono">06 // DANGER ZONE</span>

    <div class="danger-rows">
      <div class="danger-row">
        <div class="danger-info">
          <strong>Clear audio cache</strong>
          <span>Deletes cached track files while keeping playlists and settings</span>
        </div>
        <button
          type="button"
          class="danger-outline"
          onclick={() => (pendingDanger = "cache")}
        >
          <Trash2 size={13} />
          <span>Clear cache</span>
        </button>
      </div>

      <div class="danger-row">
        <div class="danger-info">
          <strong>Clear listening history</strong>
          <span>Removes your recent tracks list cleanly</span>
        </div>
        <button
          type="button"
          class="danger-outline"
          onclick={() => (pendingDanger = "history")}
        >
          <History size={13} />
          <span>Clear history</span>
        </button>
      </div>

      <div class="danger-row">
        <div class="danger-info">
          <strong>Erase library &amp; playlists</strong>
          <span>Permanently deletes playlists, liked songs, history, and lyrics cache</span>
        </div>
        <button
          type="button"
          class="danger-outline"
          onclick={() => (pendingDanger = "library")}
        >
          <Library size={13} />
          <span>Erase library</span>
        </button>
      </div>

      <div class="danger-row">
        <div class="danger-info">
          <strong>Reset all app data</strong>
          <span>Wipes everything locally: library, audio cache, API key, and preferences</span>
        </div>
        <button
          type="button"
          class="danger-solid"
          onclick={() => (pendingDanger = "factory")}
        >
          <AlertOctagon size={13} />
          <span>Reset all data</span>
        </button>
      </div>
    </div>
  </div>
</section>

<ConfirmDangerDialog
  open={pendingDanger !== null}
  title={dangerConfig.title}
  description={dangerConfig.description}
  items={dangerConfig.items}
  confirmLabel={dangerConfig.confirmLabel}
  requirePhrase={dangerConfig.requirePhrase}
  busy={dangerBusy}
  onConfirm={executeDangerAction}
  onCancel={() => (pendingDanger = null)}
/>

<style>
  .studio-settings {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .settings-banner {
    position: relative;
    overflow: hidden;
    padding: 20px 22px;
    border-radius: 14px;
    background: linear-gradient(135deg, #16181e 0%, #101114 100%);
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

  h2 {
    margin: 0;
    font-family: var(--font-display);
    font-size: 24px;
    font-weight: 700;
    letter-spacing: -0.015em;
  }

  .banner-actions {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .pill-save {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 12.5px;
    font-weight: 600;
    padding: 8px 16px;
    border-radius: 999px;
    background: var(--accent);
    color: #fff;
    box-shadow: 0 8px 20px rgba(235, 50, 35, 0.35);
    transition: background-color 140ms ease, transform 120ms ease;
  }

  .pill-save:hover:not(:disabled) {
    background: var(--accent-hover);
    transform: translateY(-1px);
  }

  .pill-back,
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

  .pill-back:hover,
  .pill-btn:hover:not(:disabled) {
    background: rgba(255, 255, 255, 0.1);
    border-color: rgba(255, 255, 255, 0.28);
  }

  .pill-btn:disabled,
  .pill-save:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }

  .studio-section {
    background: #14161b;
    border: 1px solid var(--deck-border);
    border-radius: 12px;
    padding: 16px 18px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .sec-idx {
    font-size: 10.5px;
    font-weight: 700;
    letter-spacing: 0.1em;
    color: var(--accent);
  }

  .sec-idx.danger {
    color: #ff5b4d;
  }

  .theme-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(185px, 1fr));
    gap: 10px;
  }

  .theme-card {
    display: flex;
    align-items: center;
    gap: 11px;
    padding: 10px 12px;
    border-radius: 10px;
    background: #0f1014;
    border: 1px solid var(--deck-border);
    text-align: left;
    transition: border-color 140ms ease, transform 120ms ease;
  }

  .theme-card:hover {
    border-color: var(--deck-border-strong);
    transform: translateY(-1px);
  }

  .theme-card.active {
    border-color: var(--accent);
    box-shadow: 0 0 0 1px var(--accent);
  }

  .theme-chip {
    position: relative;
    width: 38px;
    height: 28px;
    border-radius: 6px;
    border: 1px solid rgba(255, 255, 255, 0.16);
    flex-shrink: 0;
    display: grid;
    place-items: center;
  }

  .chip-disc {
    width: 12px;
    height: 12px;
    border-radius: 50%;
    background: #0a0a0c;
    border: 2px solid var(--accent);
  }

  .theme-meta {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .theme-meta strong {
    font-size: 13px;
    font-weight: 600;
  }

  .theme-meta small {
    font-size: 11px;
    color: var(--deck-muted);
  }

  .control-block {
    display: flex;
    flex-direction: column;
    gap: 7px;
  }

  .ctrl-label {
    font-size: 12px;
    font-weight: 500;
    color: rgba(242, 239, 233, 0.88);
  }

  .seg-group {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 8px;
  }

  .seg-opt {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 2px;
    padding: 9px 11px;
    border-radius: 9px;
    background: #0f1014;
    border: 1px solid var(--deck-border);
    text-align: left;
    transition: border-color 140ms ease, background-color 140ms ease;
  }

  .seg-opt:hover {
    border-color: var(--deck-border-strong);
  }

  .seg-opt.selected {
    background: rgba(235, 50, 35, 0.12);
    border-color: rgba(235, 50, 35, 0.65);
  }

  .seg-opt strong {
    font-size: 12.5px;
    font-weight: 600;
  }

  .seg-opt small {
    font-size: 10.5px;
    color: var(--deck-muted);
  }

  .switch-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 14px;
    padding: 10px 12px;
    border-radius: 9px;
    background: #0f1014;
    border: 1px solid var(--deck-border);
    cursor: pointer;
  }

  .switch-copy {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .switch-copy strong {
    font-size: 12.5px;
    font-weight: 600;
  }

  .switch-copy small {
    font-size: 11px;
    color: var(--deck-muted);
  }

  .studio-switch {
    appearance: none;
    width: 38px;
    height: 22px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.14);
    position: relative;
    cursor: pointer;
    flex-shrink: 0;
    transition: background-color 160ms ease;
  }

  .studio-switch::after {
    content: "";
    position: absolute;
    top: 3px;
    left: 3px;
    width: 16px;
    height: 16px;
    border-radius: 50%;
    background: #f2efe9;
    transition: transform 160ms cubic-bezier(0.22, 1, 0.36, 1);
  }

  .studio-switch:checked {
    background: var(--accent);
  }

  .studio-switch:checked::after {
    transform: translateX(16px);
  }

  .cache-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: wrap;
  }

  .preset-chips {
    display: flex;
    gap: 6px;
  }

  .preset-chip {
    font-size: 10.5px;
    padding: 3px 9px;
    border-radius: 999px;
    border: 1px solid var(--deck-border);
    color: var(--deck-muted);
    background: rgba(255, 255, 255, 0.03);
  }

  .preset-chip.selected,
  .preset-chip:hover {
    color: var(--deck-text);
    border-color: var(--accent);
  }

  .fields-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(230px, 1fr));
    gap: 10px;
  }

  .studio-input {
    background: #0f1014;
    border: 1px solid var(--deck-border);
    border-radius: 8px;
    padding: 8px 11px;
    font-size: 12.5px;
    color: var(--deck-text);
  }

  .studio-input:focus {
    outline: none;
    border-color: var(--accent);
  }

  .key-set {
    color: var(--signal-ok);
    font-style: normal;
    font-size: 11px;
  }

  .row-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .upload-btn {
    cursor: pointer;
  }

  .danger-zone {
    border-color: rgba(235, 50, 35, 0.28);
    background: linear-gradient(180deg, rgba(235, 50, 35, 0.045) 0%, #14161b 100%);
  }

  .danger-rows {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .danger-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 14px;
    padding-top: 10px;
    border-top: 1px solid rgba(255, 255, 255, 0.06);
    flex-wrap: wrap;
  }

  .danger-row:first-child {
    padding-top: 0;
    border-top: none;
  }

  .danger-info {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .danger-info strong {
    font-size: 13px;
    font-weight: 600;
  }

  .danger-info span {
    font-size: 11.5px;
    color: var(--deck-muted);
  }

  .danger-outline {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    font-weight: 600;
    padding: 7px 13px;
    border-radius: 999px;
    border: 1px solid rgba(235, 50, 35, 0.45);
    color: #ff6255;
    background: rgba(235, 50, 35, 0.08);
    transition: background-color 140ms ease, border-color 140ms ease;
  }

  .danger-outline:hover {
    background: rgba(235, 50, 35, 0.18);
    border-color: rgba(235, 50, 35, 0.78);
  }

  .danger-solid {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    font-weight: 600;
    padding: 7px 14px;
    border-radius: 999px;
    background: #dc2626;
    color: #fff;
    box-shadow: 0 6px 16px rgba(220, 38, 38, 0.3);
    transition: background-color 140ms ease;
  }

  .danger-solid:hover {
    background: #ef4444;
  }

  .status-ok {
    margin: 0;
    font-size: 12px;
    color: var(--signal-ok);
    padding: 8px 12px;
    border-radius: 8px;
    background: var(--signal-ok-soft);
    border: 1px solid rgba(34, 197, 94, 0.3);
  }

  .status-err {
    margin: 0;
    font-size: 12px;
    color: #ff6b6b;
    padding: 8px 12px;
    border-radius: 8px;
    background: rgba(239, 68, 68, 0.12);
    border: 1px solid rgba(239, 68, 68, 0.35);
  }

  @media (max-width: 600px) {
    .settings-banner {
      padding: 16px;
    }

    .banner-wm {
      font-size: 46px;
    }

    .pill-save,
    .pill-back,
    .pill-btn {
      min-height: 38px;
    }

    .fields-grid {
      grid-template-columns: 1fr;
    }

    .seg-group {
      grid-template-columns: 1fr;
    }

    .danger-row {
      flex-direction: column;
      align-items: flex-start;
    }

    .danger-outline,
    .danger-solid {
      width: 100%;
      min-height: 40px;
      justify-content: center;
    }
  }
</style>
