<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import {
    AlertOctagon,
    AlertTriangle,
    ArrowLeft,
    Check,
    CheckCircle2,
    ChevronDown,
    ChevronUp,
    Download,
    Eye,
    EyeOff,
    History,
    Info,
    KeyRound,
    Library,
    LoaderCircle,
    RefreshCw,
    RotateCcw,
    Trash2,
    Upload,
    X,
  } from "lucide-svelte";
  import type {
    AppSettings,
    AudioQuality,
    EqSettings,
    PlaybackState,
    UpdateChannel,
    UpdateInfo,
  } from "@tunify/shared-types";
  import { tunifyApi } from "../api";
  import { getTunifyTransport } from "../bridge";
  import { isMobileRuntime } from "../platform";
  import ConfirmDangerDialog from "./ConfirmDangerDialog.svelte";
  import EqualizerPanel from "./EqualizerPanel.svelte";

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
    onNotify?: (message: string) => void;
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
    onNotify,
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

  const CACHE_PRESETS = [512, 1024, 2048, 4096];
  const DEFAULT_AI_MODEL = "minimaxai/minimax-m3.1-flash";
  const DEFAULT_AI_ENDPOINT = "https://integrate.api.nvidia.com/v1/chat/completions";
  const isMobile = isMobileRuntime();
  const isWeb = getTunifyTransport().kind === "web";

  let aiEnabled = $state(false);
  let aiModel = $state(DEFAULT_AI_MODEL);
  let aiEndpoint = $state(DEFAULT_AI_ENDPOINT);
  let sponsorblock = $state(true);
  let quality = $state<AudioQuality>("high");
  let cacheMaxMb = $state(1024);
  let updateChannel = $state<UpdateChannel>("beta");
  let eqSettings = $state<EqSettings>({
    enabled: false,
    preamp_db: 0,
    bands_db: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    balance: 0,
    mono: false,
  });
  let apiKeyInput = $state("");
  let showApiKey = $state(false);
  let showAiAdvanced = $state(false);

  let statusMsg = $state("");
  let errorMsg = $state("");
  let busy = $state(false);
  let syncState = $state<"saved" | "saving" | "error">("saved");

  let pendingDanger = $state<DangerActionKind>(null);
  let dangerBusy = $state(false);
  let appVersion = $state("0.1.0");
  let checkingUpdates = $state(false);
  let updateNote = $state("");

  let saveSeq = 0;
  let debounceTimer: ReturnType<typeof setTimeout> | null = null;
  let lastSyncedKey = "";

  function settingsFingerprint(s: AppSettings): string {
    return JSON.stringify([
      s.ai_enabled,
      s.nvidia_api_key_set,
      s.ai_model,
      s.ai_endpoint,
      s.sponsorblock_enabled,
      s.preferred_audio_quality,
      s.cache_max_mb,
      s.update_channel ?? "beta",
      s.eq ?? null,
    ]);
  }

  onMount(() => {
    void tunifyApi
      .getAppVersion()
      .then((v) => {
        if (v) appVersion = v;
      })
      .catch(() => {});
  });

  onDestroy(() => {
    if (debounceTimer) {
      clearTimeout(debounceTimer);
      debounceTimer = null;
      void persistSettings();
    }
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
        description: `This permanently clears your local ${isWeb ? "IndexedDB" : "SQLite"} music collection. Your playback preferences and API key remain safe.`,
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
    const incomingKey = settingsFingerprint(settings);
    if (incomingKey === lastSyncedKey) return;
    lastSyncedKey = incomingKey;
    aiEnabled = settings.ai_enabled;
    aiModel = settings.ai_model || DEFAULT_AI_MODEL;
    aiEndpoint = settings.ai_endpoint || DEFAULT_AI_ENDPOINT;
    sponsorblock = settings.sponsorblock_enabled;
    quality = settings.preferred_audio_quality;
    cacheMaxMb = settings.cache_max_mb;
    updateChannel = settings.update_channel ?? "beta";
    updateNote = "";
    if (settings.eq) {
      eqSettings = {
        ...settings.eq,
        bands_db: [...(settings.eq.bands_db ?? [0, 0, 0, 0, 0, 0, 0, 0, 0, 0])],
      };
    }
  });

  async function persistSettings(opts?: {
    apiKey?: string;
    toast?: string;
    status?: string;
  }): Promise<boolean> {
    if (debounceTimer) {
      clearTimeout(debounceTimer);
      debounceTimer = null;
    }

    const clampedCache = Math.max(64, Math.min(20480, Math.round(Number(cacheMaxMb) || 1024)));
    cacheMaxMb = clampedCache;
    const cleanModel = aiModel.trim() || DEFAULT_AI_MODEL;
    const cleanEndpoint = aiEndpoint.trim() || DEFAULT_AI_ENDPOINT;
    aiModel = cleanModel;
    aiEndpoint = cleanEndpoint;

    const payload: AppSettings = {
      ai_enabled: aiEnabled,
      nvidia_api_key_set: settings.nvidia_api_key_set,
      ai_model: cleanModel,
      ai_endpoint: cleanEndpoint,
      sponsorblock_enabled: sponsorblock,
      preferred_audio_quality: quality,
      cache_max_mb: clampedCache,
      update_channel: updateChannel,
      eq: eqSettings,
    };

    const keyToSave = opts?.apiKey?.trim() || undefined;
    const seq = ++saveSeq;
    syncState = "saving";
    errorMsg = "";

    try {
      const updated = await tunifyApi.updateSettings(payload, keyToSave);
      if (seq !== saveSeq) return false;
      lastSyncedKey = settingsFingerprint(updated);
      if (keyToSave) apiKeyInput = "";
      onSaved(updated);
      syncState = "saved";
      if (opts?.status) statusMsg = opts.status;
      if (opts?.toast) onNotify?.(opts.toast);
      return true;
    } catch (e) {
      if (seq !== saveSeq) return false;
      syncState = "error";
      errorMsg = String(e);
      return false;
    }
  }

  function scheduleTextAutoSave() {
    if (debounceTimer) clearTimeout(debounceTimer);
    syncState = "saving";
    debounceTimer = setTimeout(() => {
      debounceTimer = null;
      void persistSettings();
    }, 550);
  }

  async function applyApiKey() {
    const trimmed = apiKeyInput.trim();
    if (!trimmed || busy) return;
    busy = true;
    try {
      await persistSettings({
        apiKey: trimmed,
        status: "NVIDIA API key saved locally.",
        toast: "API key saved",
      });
    } finally {
      busy = false;
    }
  }

  async function resetAiDefaults() {
    aiModel = DEFAULT_AI_MODEL;
    aiEndpoint = DEFAULT_AI_ENDPOINT;
    await persistSettings({
      status: "AI model & endpoint reset to defaults.",
      toast: "AI defaults restored",
    });
  }

  async function clearKey() {
    busy = true;
    errorMsg = "";
    try {
      const updated = await tunifyApi.clearNvidiaApiKey();
      lastSyncedKey = settingsFingerprint(updated);
      onSaved(updated);
      statusMsg = "NVIDIA NIM API key cleared.";
      onNotify?.("NVIDIA NIM API key cleared");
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
      if (apiKeyInput.trim()) {
        await persistSettings({ apiKey: apiKeyInput.trim() });
      }
      const reply = await tunifyApi.aiTestConnection();
      statusMsg = `NVIDIA NIM response: ${reply}`;
      onNotify?.("NVIDIA NIM connection verified");
    } catch (e) {
      errorMsg = String(e);
    } finally {
      busy = false;
    }
  }

  async function exportLibrary() {
    errorMsg = "";
    try {
      const json = await tunifyApi.exportLibraryJson();
      const blob = new Blob([json], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = "tunify-library.json";
      a.click();
      URL.revokeObjectURL(url);
      statusMsg = "Exported tunify-library.json";
      onNotify?.("Exported tunify-library.json");
    } catch (e) {
      errorMsg = String(e);
    }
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
      onNotify?.(`Imported ${count} items`);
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
      onNotify?.(statusMsg);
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
        {#if syncState === "saving"}
          <span class="sync-pill saving mono">
            <LoaderCircle size={12} class="spin" />
            <span>SAVING</span>
          </span>
        {:else if syncState === "error"}
          <button
            type="button"
            class="sync-pill err mono"
            onclick={() => void persistSettings({ toast: "Settings saved" })}
          >
            <AlertTriangle size={12} />
            <span>RETRY SAVE</span>
          </button>
        {:else}
          <span class="sync-pill ok mono">
            <Check size={12} />
            <span>AUTO-SAVED</span>
          </span>
        {/if}
        {#if onBack}
          <button type="button" class="pill-back" onclick={onBack}>
            <ArrowLeft size={13} />
            <span>Deck</span>
          </button>
        {/if}
      </div>
    </div>
  </div>

  {#if statusMsg || errorMsg}
    <div class="sticky-feedback">
      {#if statusMsg}
        <div class="info-box ok" role="status">
          <span class="info-box-icon" aria-hidden="true">
            <CheckCircle2 size={15} />
          </span>
          <div class="info-box-body">
            <p class="info-box-copy mono">{statusMsg}</p>
          </div>
          <button
            type="button"
            class="info-box-close"
            onclick={() => (statusMsg = "")}
            aria-label="Dismiss status"
          >
            <X size={14} />
          </button>
        </div>
      {/if}
      {#if errorMsg}
        <div class="info-box err" role="alert">
          <span class="info-box-icon" aria-hidden="true">
            <AlertTriangle size={15} />
          </span>
          <div class="info-box-body">
            <p class="info-box-copy mono">{errorMsg}</p>
          </div>
          <button
            type="button"
            class="info-box-close"
            onclick={() => (errorMsg = "")}
            aria-label="Dismiss error"
          >
            <X size={14} />
          </button>
        </div>
      {/if}
    </div>
  {/if}

  <div class="studio-section">
    <div class="sec-head">
      <span class="sec-idx mono">01 // APPEARANCE</span>
      <span class="sec-hint">Applies instantly</span>
    </div>
    <div class="theme-grid">
      {#each DECK_THEMES as theme (theme.id)}
        <button
          type="button"
          class="theme-card"
          class:active={deckTheme === theme.id}
          onclick={() => {
            onThemeChange(theme.id);
            onNotify?.(`Theme: ${theme.name}`);
          }}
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
    <div class="sec-head">
      <span class="sec-idx mono">02 // PLAYBACK &amp; STORAGE</span>
      <span class="sec-hint">Auto-saved</span>
    </div>

    <div class="control-block">
      <span class="ctrl-label">Audio stream quality</span>
      <div class="seg-group" role="radiogroup" aria-label="Audio stream quality">
        {#each QUALITY_OPTIONS as opt (opt.id)}
          <button
            type="button"
            role="radio"
            aria-checked={quality === opt.id}
            class="seg-opt"
            class:selected={quality === opt.id}
            onclick={() => {
              if (quality === opt.id) return;
              quality = opt.id;
              void persistSettings({ toast: `Stream quality: ${opt.label}` });
            }}
          >
            <strong>{opt.label}</strong>
            <small>{opt.note}</small>
          </button>
        {/each}
      </div>
    </div>

    <label class="switch-row">
      <span class="switch-copy">
        <strong>Skip non-music segments (SponsorBlock)</strong>
        <small>Automatically skips spoken intros, outros, and sponsor reads during playback</small>
      </span>
      <input
        type="checkbox"
        class="studio-switch"
        bind:checked={sponsorblock}
        onchange={() =>
          void persistSettings({
            toast: sponsorblock ? "SponsorBlock enabled" : "SponsorBlock paused",
          })}
      />
    </label>

    <div class="control-block">
      <div class="cache-head">
        <span class="ctrl-label">Offline audio cache limit</span>
        <div class="preset-chips">
          {#each CACHE_PRESETS as mb (mb)}
            {@const label = mb >= 1024 ? `${mb / 1024} GB` : `${mb} MB`}
            <button
              type="button"
              class="preset-chip mono"
              class:selected={Number(cacheMaxMb) === mb}
              onclick={() => {
                cacheMaxMb = mb;
                void persistSettings({ toast: `Cache limit: ${label}` });
              }}
            >
              {label}
            </button>
          {/each}
        </div>
      </div>
      <div class="input-unit-row">
        <input
          type="number"
          class="studio-input mono"
          min="64"
          max="20480"
          bind:value={cacheMaxMb}
          oninput={scheduleTextAutoSave}
          onblur={() => void persistSettings()}
          onkeydown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              void persistSettings({ toast: `Cache limit: ${cacheMaxMb} MB` });
            }
          }}
        />
        <span class="unit-tag mono">MB (64–20,480)</span>
      </div>
    </div>

    {#if !isMobile}
      <div class="control-block">
        <span class="ctrl-label">Audio DSP &amp; Equalizer (Desktop &amp; Web)</span>
        <EqualizerPanel
          value={eqSettings}
          onChange={(next) => {
            eqSettings = next;
            void persistSettings();
          }}
        />
      </div>
    {/if}
  </div>

  <div class="studio-section">
    <div class="sec-head">
      <span class="sec-idx mono">03 // AI STUDIO (OPTIONAL)</span>
      <span class="sec-hint">{aiEnabled ? "Active" : "Off by default"}</span>
    </div>

    <label class="switch-row">
      <span class="switch-copy">
        <strong>Enable AI playlist &amp; lyric assistant</strong>
        <small>Unlocks AI Studio and lyric insights using your own NVIDIA NIM API key</small>
      </span>
      <input
        type="checkbox"
        class="studio-switch"
        bind:checked={aiEnabled}
        onchange={() =>
          void persistSettings({
            toast: aiEnabled ? "AI Studio enabled" : "AI Studio disabled",
          })}
      />
    </label>

    {#if aiEnabled}
      <div class="control-block">
        <span class="ctrl-label">
          NVIDIA API Key
          {#if settings.nvidia_api_key_set}
            <em class="key-set mono">· stored locally</em>
          {/if}
        </span>
        <form
          class="key-row"
          onsubmit={(e) => {
            e.preventDefault();
            void applyApiKey();
          }}
        >
          <div class="key-input-wrap">
            <input
              type={showApiKey ? "text" : "password"}
              class="studio-input mono key-input"
              placeholder={settings.nvidia_api_key_set ? "Enter new key to replace" : "Paste nvapi-... key"}
              bind:value={apiKeyInput}
              onblur={() => {
                if (apiKeyInput.trim()) void applyApiKey();
              }}
            />
            <button
              type="button"
              class="eye-btn"
              onclick={() => (showApiKey = !showApiKey)}
              aria-label={showApiKey ? "Hide API key" : "Show API key"}
            >
              {#if showApiKey}
                <EyeOff size={14} />
              {:else}
                <Eye size={14} />
              {/if}
            </button>
          </div>
          <button
            type="submit"
            class="pill-apply"
            disabled={busy || !apiKeyInput.trim()}
          >
            <Check size={13} />
            <span>Apply key</span>
          </button>
        </form>
      </div>

      <div class="row-actions">
        <button
          type="button"
          class="pill-btn"
          disabled={busy || (!settings.nvidia_api_key_set && !apiKeyInput.trim())}
          onclick={testAi}
        >
          <Check size={13} />
          <span>Test connection</span>
        </button>
        {#if settings.nvidia_api_key_set}
          <button type="button" class="pill-btn" disabled={busy} onclick={clearKey}>
            <KeyRound size={13} />
            <span>Clear key</span>
          </button>
        {/if}
        <button
          type="button"
          class="pill-btn adv-toggle"
          aria-expanded={showAiAdvanced}
          onclick={() => (showAiAdvanced = !showAiAdvanced)}
        >
          {#if showAiAdvanced}
            <ChevronUp size={13} />
          {:else}
            <ChevronDown size={13} />
          {/if}
          <span>Model &amp; endpoint</span>
        </button>
      </div>

      {#if showAiAdvanced}
        <div class="advanced-box">
          <div class="fields-grid">
            <label class="control-block">
              <span class="ctrl-label">Model ID</span>
              <input
                type="text"
                class="studio-input mono"
                bind:value={aiModel}
                oninput={scheduleTextAutoSave}
                onblur={() => void persistSettings()}
              />
            </label>

            <label class="control-block">
              <span class="ctrl-label">Endpoint URL</span>
              <input
                type="url"
                class="studio-input mono"
                bind:value={aiEndpoint}
                oninput={scheduleTextAutoSave}
                onblur={() => void persistSettings()}
              />
            </label>
          </div>
          <div class="adv-foot">
            <button
              type="button"
              class="pill-btn"
              onclick={() => void resetAiDefaults()}
            >
              <RotateCcw size={12} />
              <span>Reset defaults</span>
            </button>
          </div>
        </div>
      {/if}

      <div class="info-box info">
        <span class="info-box-icon" aria-hidden="true">
          <Info size={14} />
        </span>
        <div class="info-box-body">
          <p class="info-box-copy">
            Your API key stays on this device and is only sent to your configured endpoint when you run AI Studio or Lyric Insights.
          </p>
        </div>
      </div>
    {:else}
      <div class="info-box">
        <span class="info-box-icon" aria-hidden="true">
          <Info size={14} />
        </span>
        <div class="info-box-body">
          <p class="info-box-copy">
            Tunify sends zero AI requests while disabled. Turn this on whenever you want to add an NVIDIA NIM key.
          </p>
        </div>
      </div>
    {/if}
  </div>

  <div class="studio-section">
    <div class="sec-head">
      <span class="sec-idx mono">04 // BACKUP &amp; UPDATES</span>
      <span class="sec-hint mono">v{updateInfo?.current_version ?? appVersion}</span>
    </div>

    <div class="danger-row">
      <div class="danger-info">
        <strong>Library backup (JSON)</strong>
        <span>Export or restore playlists, liked songs, and settings</span>
      </div>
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

    <div class="danger-row">
      <div class="danger-info">
        <strong>Update channel</strong>
        <span>Choose Stable releases or include Beta pre-releases</span>
      </div>
      <div class="row-actions" role="radiogroup" aria-label="Update channel">
        <button
          type="button"
          role="radio"
          aria-checked={updateChannel === "stable"}
          class="preset-chip mono"
          class:selected={updateChannel === "stable"}
          onclick={() => {
            updateChannel = "stable";
            updateNote = "";
            void persistSettings({ toast: "Update channel: Stable" }).then((ok) => {
              if (ok) void checkUpdates();
            });
          }}
        >
          Stable
        </button>
        <button
          type="button"
          role="radio"
          aria-checked={updateChannel === "beta"}
          class="preset-chip mono"
          class:selected={updateChannel === "beta"}
          onclick={() => {
            updateChannel = "beta";
            updateNote = "";
            void persistSettings({ toast: "Update channel: Beta" }).then((ok) => {
              if (ok) void checkUpdates();
            });
          }}
        >
          Beta
        </button>
      </div>
    </div>

    <div class="danger-row">
      <div class="danger-info">
        <strong>App updates</strong>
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
    <span class="sec-idx danger mono">05 // DANGER ZONE</span>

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
    flex-wrap: wrap;
    gap: 8px;
  }

  .sync-pill {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: 10.5px;
    font-weight: 700;
    letter-spacing: 0.08em;
    padding: 5px 11px;
    border-radius: 999px;
    border: 1px solid var(--deck-border);
  }

  .sync-pill.ok {
    background: var(--signal-ok-soft);
    border-color: var(--signal-ok-border);
    color: var(--signal-ok-text);
  }

  .sync-pill.saving {
    background: var(--info-soft);
    border-color: var(--info-border);
    color: var(--info-text);
  }

  .sync-pill.err {
    background: var(--danger-soft);
    border-color: var(--danger-border);
    color: var(--danger-text);
  }

  .sec-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: wrap;
    min-width: 0;
  }

  .sec-hint {
    font-size: 11px;
    color: var(--deck-muted);
  }

  .input-unit-row {
    display: flex;
    align-items: center;
    gap: 10px;
  }

  .input-unit-row .studio-input {
    width: 140px;
  }

  .unit-tag {
    font-size: 11px;
    color: var(--deck-muted);
  }

  .key-row {
    display: flex;
    gap: 8px;
    align-items: center;
  }

  .key-input-wrap {
    position: relative;
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
  }

  .key-input {
    width: 100%;
    padding-right: 36px;
  }

  .eye-btn {
    position: absolute;
    right: 6px;
    width: 26px;
    height: 26px;
    border-radius: 6px;
    display: grid;
    place-items: center;
    color: var(--deck-muted);
  }

  .eye-btn:hover {
    color: var(--deck-text);
    background: rgba(255, 255, 255, 0.08);
  }

  .pill-apply {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: 12px;
    font-weight: 600;
    padding: 8px 14px;
    border-radius: 999px;
    background: var(--accent);
    color: #ffffff;
    flex-shrink: 0;
    transition: background-color 140ms ease;
  }

  .pill-apply:hover:not(:disabled) {
    background: var(--accent-hover);
  }

  .pill-apply:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }

  .adv-toggle {
    margin-left: auto;
  }

  .advanced-box {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 12px;
    border-radius: 10px;
    background: rgba(255, 255, 255, 0.025);
    border: 1px solid var(--deck-border);
  }

  .adv-foot {
    display: flex;
    justify-content: flex-end;
  }

  .sticky-feedback {
    position: sticky;
    top: 8px;
    z-index: 6;
    display: flex;
    flex-direction: column;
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
    background: var(--deck-surface);
    border: 1px solid var(--deck-border);
    border-radius: 12px;
    padding: 16px 18px;
    display: flex;
    flex-direction: column;
    gap: 14px;
    min-width: 0;
    max-width: 100%;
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
    background: var(--deck-bg);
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
    background: var(--deck-bg);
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
    background: var(--deck-bg);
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
    background: var(--deck-bg);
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
    border-color: var(--danger-border);
    background: linear-gradient(180deg, rgba(235, 50, 35, 0.045) 0%, var(--deck-surface) 100%);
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

  @media (max-width: 600px) {
    .settings-banner {
      padding: 16px;
    }

    .banner-wm {
      font-size: 46px;
    }

    .pill-save,
    .pill-back,
    .pill-btn,
    .pill-apply {
      min-height: 38px;
    }

    .key-row {
      flex-direction: column;
      align-items: stretch;
    }

    .pill-apply {
      justify-content: center;
    }

    .adv-toggle {
      margin-left: 0;
    }

    .input-unit-row .studio-input {
      flex: 1;
      width: auto;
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
