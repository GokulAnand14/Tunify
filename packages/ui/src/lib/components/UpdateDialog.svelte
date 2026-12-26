<script lang="ts">
  import { onDestroy } from "svelte";
  import {
    AlertTriangle,
    ArrowUpRight,
    Download,
    LoaderCircle,
    RefreshCw,
    Sparkles,
    X,
  } from "lucide-svelte";
  import type { UpdateDownloadProgress, UpdateInfo } from "@tunify/shared-types";
  import { openExternalUrl, tunifyApi } from "../api";
  import { isSafeExternalUrl } from "../bridge";

  interface Props {
    open: boolean;
    info: UpdateInfo | null;
    onClose: () => void;
    onSkip: (version: string) => void;
    onInstallingChange?: (installing: boolean) => void;
  }

  type NoteBlock =
    | { kind: "heading"; text: string }
    | { kind: "bullet"; text: string }
    | { kind: "paragraph"; text: string };

  let { open, info, onClose, onSkip, onInstallingChange }: Props = $props();

  let installing = $state(false);
  let progress = $state<UpdateDownloadProgress | null>(null);
  let installError = $state("");
  let stalled = $state(false);
  let modalEl = $state<HTMLDivElement | null>(null);
  let stallTimer: ReturnType<typeof setTimeout> | null = null;
  let previouslyFocused: HTMLElement | null = null;
  let wasOpen = false;

  function parseReleaseNotes(raw: string): NoteBlock[] {
    const blocks: NoteBlock[] = [];
    for (const rawLine of raw.split(/\r?\n/)) {
      const line = rawLine.trim();
      if (!line) continue;
      if (/^#{1,6}\s+/.test(line)) {
        blocks.push({ kind: "heading", text: line.replace(/^#{1,6}\s+/, "").trim() });
      } else if (/^[-*•]\s+/.test(line)) {
        blocks.push({ kind: "bullet", text: line.replace(/^[-*•]\s+/, "").trim() });
      } else {
        blocks.push({ kind: "paragraph", text: line });
      }
    }
    return blocks;
  }

  let noteBlocks = $derived(info?.release_notes ? parseReleaseNotes(info.release_notes) : []);
  let hasSafeReleaseUrl = $derived(Boolean(info?.release_url && isSafeExternalUrl(info.release_url)));
  let hasSafeDownloadUrl = $derived(Boolean(info?.download_url && isSafeExternalUrl(info.download_url)));

  function clearStallTimer() {
    if (stallTimer !== null) {
      clearTimeout(stallTimer);
      stallTimer = null;
    }
  }

  function armStallTimer() {
    clearStallTimer();
    stalled = false;
    stallTimer = setTimeout(() => {
      if (installing && progress?.phase === "downloading") {
        stalled = true;
      }
    }, 15_000);
  }

  onDestroy(() => {
    clearStallTimer();
  });

  $effect(() => {
    onInstallingChange?.(installing);
  });

  $effect(() => {
    if (open && info && info.update_available) {
      if (!wasOpen) {
        wasOpen = true;
        previouslyFocused =
          document.activeElement instanceof HTMLElement ? document.activeElement : null;
        queueMicrotask(() => {
          const first = modalEl?.querySelector<HTMLElement>(
            "button:not([disabled]), a[href], [tabindex]:not([tabindex='-1'])",
          );
          first?.focus();
        });
      }
    } else if (wasOpen) {
      wasOpen = false;
      clearStallTimer();
      stalled = false;
      installing = false;
      progress = null;
      installError = "";
      const prev = previouslyFocused;
      previouslyFocused = null;
      queueMicrotask(() => prev?.focus());
    }
  });

  function trapTab(e: KeyboardEvent) {
    if (e.key !== "Tab" || !modalEl) return;
    const focusables = Array.from(
      modalEl.querySelectorAll<HTMLElement>(
        "button:not([disabled]), a[href], input:not([disabled]), [tabindex]:not([tabindex='-1'])",
      ),
    );
    if (focusables.length === 0) return;
    const first = focusables[0];
    const last = focusables[focusables.length - 1];
    if (e.shiftKey && document.activeElement === first) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && document.activeElement === last) {
      e.preventDefault();
      first.focus();
    }
  }

  function formatMb(bytes: number): string {
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  }

  let progressPct = $derived.by(() => {
    if (!progress) return 0;
    if (
      progress.phase === "installing" ||
      progress.phase === "restarting" ||
      progress.phase === "prompted" ||
      progress.phase === "permission_required"
    ) {
      return 100;
    }
    if (!progress.totalBytes || progress.totalBytes <= 0) return null;
    return Math.min(100, Math.max(0, Math.round((progress.downloadedBytes / progress.totalBytes) * 100)));
  });

  let progressText = $derived.by(() => {
    if (!progress) return "";
    if (progress.message) return progress.message;
    if (progress.phase === "restarting") return "Restarting Tunify...";
    if (progress.phase === "installing") return "Installing update...";
    if (progress.phase === "prompted") return "Installer opened — confirm Update on your device.";
    if (progress.phase === "permission_required") {
      return "Enable 'Allow from this source' in Android Settings — install starts when you return.";
    }
    if (progress.totalBytes && progress.totalBytes > 0) {
      const pct = Math.min(100, Math.round((progress.downloadedBytes / progress.totalBytes) * 100));
      return `Downloading update... ${pct}% (${formatMb(progress.downloadedBytes)} / ${formatMb(progress.totalBytes)})`;
    }
    if (progress.downloadedBytes > 0) {
      return `Downloading update... ${formatMb(progress.downloadedBytes)}`;
    }
    return "Preparing download...";
  });

  let actionLabel = $derived.by(() => {
    if (!info) return "View release";
    if (info.can_auto_install) {
      if (installing) {
        return progress?.phase === "installing"
          ? "Installing..."
          : progress?.phase === "restarting"
            ? "Restarting..."
            : "Downloading...";
      }
      if (progress?.phase === "prompted") return "Open installer";
      if (progress?.phase === "permission_required") return "Install update";
      return installError ? "Retry update" : "Update now";
    }
    if (info.asset_name) {
      return info.platform === "android" ? "Download APK" : "Download update";
    }
    return "View release";
  });

  async function handlePrimaryAction() {
    if (!info || installing) return;
    if (!info.can_auto_install) {
      if (!isSafeExternalUrl(info.download_url)) {
        installError = "Release download link failed URL safety check.";
        return;
      }
      await openExternalUrl(info.download_url);
      onClose();
      return;
    }

    installing = true;
    installError = "";
    stalled = false;
    progress = { phase: "downloading", downloadedBytes: 0 };
    armStallTimer();
    try {
      await tunifyApi.installUpdate((next) => {
        progress = next;
        if (next.phase === "downloading") {
          armStallTimer();
        } else {
          clearStallTimer();
          stalled = false;
        }
        if (next.phase === "prompted" || next.phase === "permission_required") {
          installing = false;
        }
      }, info);
      clearStallTimer();
      if (info.platform === "android") {
        installing = false;
      }
    } catch (err) {
      clearStallTimer();
      stalled = false;
      installError = err instanceof Error ? err.message : String(err);
      installing = false;
    }
  }

  async function handleManualDownload() {
    if (!info) return;
    if (!isSafeExternalUrl(info.download_url)) {
      installError = "Manual download link failed URL safety check.";
      return;
    }
    await openExternalUrl(info.download_url);
    if (!installing) onClose();
  }

  async function handleOpenReleasePage() {
    if (!info) return;
    if (!isSafeExternalUrl(info.release_url)) {
      installError = "Release notes link failed URL safety check.";
      return;
    }
    await openExternalUrl(info.release_url);
  }
</script>

{#if open && info && info.update_available}
  <div
    class="update-backdrop"
    role="dialog"
    aria-modal="true"
    aria-labelledby="update-dialog-title"
    tabindex="-1"
    onclick={(e) => {
      if (e.target === e.currentTarget && !installing) onClose();
    }}
    onkeydown={(e) => {
      if (e.key === "Escape" && !installing) {
        e.preventDefault();
        onClose();
        return;
      }
      trapTab(e);
    }}
  >
    <div class="update-modal" bind:this={modalEl}>
      <div class="update-wedge" aria-hidden="true"></div>
      <div class="update-wm mono" aria-hidden="true">UPDATE</div>

      <div class="update-head">
        <div class="update-badge">
          <Sparkles size={17} />
        </div>
        <div class="update-titles">
          <span class="update-eyebrow mono">NEW RELEASE AVAILABLE</span>
          <h3 id="update-dialog-title">{info.release_name}</h3>
        </div>
        <button
          type="button"
          class="update-close"
          disabled={installing}
          onclick={onClose}
          aria-label="Close"
        >
          <X size={15} />
        </button>
      </div>

      <div class="version-strip mono">
        <span>v{info.current_version}</span>
        <span class="arrow">-&gt;</span>
        <strong class="next-ver">v{info.latest_version}</strong>
        {#if info.is_prerelease}
          <span class="beta-pill">BETA</span>
        {/if}
        {#if info.asset_name}
          <span class="asset-pill">{info.asset_name}</span>
        {:else if info.can_auto_install}
          <span class="asset-pill">Auto-update ready</span>
        {/if}
      </div>

      {#if noteBlocks.length > 0}
        <div class="release-notes">
          {#each noteBlocks as block, i (i)}
            {#if block.kind === "heading"}
              <h4 class="rn-heading">{block.text}</h4>
            {:else if block.kind === "bullet"}
              <div class="rn-bullet">
                <span class="rn-dot" aria-hidden="true">•</span>
                <span>{block.text}</span>
              </div>
            {:else}
              <p class="rn-para">{block.text}</p>
            {/if}
          {/each}
        </div>
      {:else}
        <p class="empty-notes">
          A new version of Tunify is available on GitHub Releases.
        </p>
      {/if}

      {#if progress}
        <div class="progress-card" role="status" aria-live="polite">
          <div class="progress-meta mono">
            <span>{progressText}</span>
          </div>
          <div class="progress-track">
            {#if progressPct === null}
              <div class="progress-fill indeterminate"></div>
            {:else}
              <div class="progress-fill" style={`width: ${progressPct}%;`}></div>
            {/if}
          </div>
        </div>
      {/if}

      {#if stalled}
        <div class="info-box warn update-err" role="status">
          <span class="info-box-icon" aria-hidden="true">
            <AlertTriangle size={14} />
          </span>
          <div class="info-box-body">
            <p class="info-box-copy">Download seems slow or stalled. You can also download manually from GitHub.</p>
          </div>
        </div>
      {/if}

      {#if installError}
        <div class="info-box err update-err" role="alert">
          <span class="info-box-icon" aria-hidden="true">
            <AlertTriangle size={14} />
          </span>
          <div class="info-box-body">
            <p class="info-box-copy">{installError}</p>
          </div>
        </div>
      {/if}

      <div class="update-actions">
        <button
          type="button"
          class="btn-muted"
          disabled={installing}
          onclick={() => {
            onSkip(info.latest_version);
            onClose();
          }}
        >
          Skip v{info.latest_version}
        </button>
        <div class="right-actions">
          {#if hasSafeReleaseUrl}
            <button
              type="button"
              class="btn-secondary"
              disabled={installing}
              onclick={() => void handleOpenReleasePage()}
            >
              <span>Release notes</span>
              <ArrowUpRight size={13} />
            </button>
          {/if}
          {#if (installError || stalled) && info.can_auto_install && hasSafeDownloadUrl}
            <button
              type="button"
              class="btn-secondary"
              onclick={() => void handleManualDownload()}
            >
              <span>Manual download</span>
              <ArrowUpRight size={13} />
            </button>
          {/if}
          <button type="button" class="btn-secondary" disabled={installing} onclick={onClose}>
            Later
          </button>
          <button
            type="button"
            class="btn-primary"
            disabled={installing}
            onclick={() => void handlePrimaryAction()}
          >
            {#if installing}
              <LoaderCircle size={14} class="spin" />
            {:else if installError}
              <RefreshCw size={14} />
            {:else}
              <Download size={14} />
            {/if}
            <span>{actionLabel}</span>
          </button>
        </div>
      </div>
    </div>
  </div>
{/if}

<style>
  .update-backdrop {
    position: fixed;
    inset: 0;
    background: rgba(6, 7, 10, 0.78);
    backdrop-filter: blur(14px);
    display: grid;
    place-items: center;
    padding: 20px;
    z-index: 120;
  }

  .update-modal {
    position: relative;
    overflow-x: hidden;
    overflow-y: auto;
    width: min(500px, 100%);
    max-height: 90dvh;
    background: var(--deck-surface);
    border: 1px solid var(--deck-border-strong);
    border-radius: 14px;
    padding: 22px;
    display: flex;
    flex-direction: column;
    gap: 14px;
    box-shadow: 0 30px 80px rgba(0, 0, 0, 0.72);
    color: var(--deck-text);
  }

  .update-wedge {
    position: absolute;
    top: 0;
    right: -30px;
    width: 160px;
    height: 100%;
    background: linear-gradient(155deg, rgba(235, 50, 35, 0.14), transparent 65%);
    clip-path: polygon(35% 0, 100% 0, 100% 100%, 0 100%);
    pointer-events: none;
  }

  .update-wm {
    position: absolute;
    right: 14px;
    bottom: 6px;
    font-size: 52px;
    font-weight: 800;
    line-height: 0.85;
    letter-spacing: -0.02em;
    color: rgba(255, 255, 255, 0.03);
    pointer-events: none;
    user-select: none;
  }

  .update-head,
  .version-strip,
  .release-notes,
  .empty-notes,
  .update-actions {
    position: relative;
    z-index: 2;
  }

  .update-head {
    display: flex;
    align-items: center;
    gap: 12px;
  }

  .update-badge {
    width: 36px;
    height: 36px;
    border-radius: 10px;
    background: rgba(235, 50, 35, 0.14);
    border: 1px solid rgba(235, 50, 35, 0.42);
    color: var(--accent);
    display: grid;
    place-items: center;
    flex-shrink: 0;
  }

  .update-titles {
    flex: 1;
    min-width: 0;
  }

  .update-eyebrow {
    display: block;
    font-size: 9.5px;
    font-weight: 700;
    letter-spacing: 0.12em;
    color: var(--accent);
  }

  h3 {
    margin: 2px 0 0;
    font-family: var(--font-display);
    font-size: 18px;
    font-weight: 700;
    letter-spacing: -0.01em;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .update-close {
    width: 28px;
    height: 28px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    color: var(--deck-muted);
  }

  .update-close:hover {
    color: var(--deck-text);
    background: rgba(255, 255, 255, 0.08);
  }

  .version-strip {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
    padding: 8px 12px;
    border-radius: 8px;
    background: rgba(255, 255, 255, 0.035);
    border: 1px solid rgba(255, 255, 255, 0.08);
    font-size: 12px;
    color: var(--deck-muted);
  }

  .arrow {
    opacity: 0.5;
  }

  .next-ver {
    color: var(--signal-ok);
  }

  .beta-pill {
    font-size: 10px;
    font-weight: 700;
    letter-spacing: 0.08em;
    padding: 2px 7px;
    border-radius: 999px;
    background: rgba(235, 50, 35, 0.16);
    border: 1px solid rgba(235, 50, 35, 0.45);
    color: var(--accent);
  }

  .asset-pill {
    margin-left: auto;
    font-size: 11px;
    padding: 2px 8px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.06);
    color: var(--deck-text);
  }

  .release-notes {
    margin: 0;
    padding: 12px 14px;
    max-height: 220px;
    overflow-y: auto;
    border-radius: 8px;
    background: var(--deck-bg);
    border: 1px solid var(--deck-border);
    font-family: inherit;
    font-size: 12.5px;
    line-height: 1.5;
    color: rgba(242, 239, 233, 0.88);
    display: flex;
    flex-direction: column;
    gap: 6px;
    word-break: break-word;
    user-select: text;
  }

  .rn-heading {
    margin: 4px 0 0;
    font-size: 12px;
    font-weight: 700;
    letter-spacing: 0.03em;
    color: var(--deck-text);
  }

  .rn-heading:first-child {
    margin-top: 0;
  }

  .rn-bullet {
    display: flex;
    align-items: flex-start;
    gap: 7px;
  }

  .rn-dot {
    color: var(--accent);
    font-weight: 700;
    line-height: 1.4;
    flex-shrink: 0;
  }

  .rn-para {
    margin: 0;
  }

  .empty-notes {
    margin: 0;
    font-size: 13px;
    color: var(--deck-muted);
  }

  .progress-card {
    position: relative;
    z-index: 2;
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px 12px;
    border-radius: 8px;
    background: rgba(255, 255, 255, 0.035);
    border: 1px solid rgba(255, 255, 255, 0.1);
  }

  .progress-meta {
    font-size: 11.5px;
    color: var(--deck-text);
  }

  .progress-track {
    position: relative;
    height: 6px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.08);
    overflow: hidden;
  }

  .progress-fill {
    height: 100%;
    border-radius: 999px;
    background: var(--accent);
    transition: width 150ms ease;
  }

  .progress-fill.indeterminate {
    width: 38%;
    animation: update-slide 1.15s ease-in-out infinite;
  }

  @keyframes update-slide {
    0% {
      transform: translateX(-100%);
    }
    100% {
      transform: translateX(300%);
    }
  }

  .update-err {
    position: relative;
    z-index: 2;
  }

  button:disabled {
    opacity: 0.52;
    cursor: not-allowed;
    transform: none;
  }

  .update-actions {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    flex-wrap: wrap;
    margin-top: 4px;
  }

  .right-actions {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }

  .btn-muted {
    font-size: 12px;
    color: var(--deck-muted);
    padding: 6px 8px;
    border-radius: 8px;
  }

  .btn-muted:hover {
    color: var(--deck-text);
    background: rgba(255, 255, 255, 0.05);
  }

  .btn-secondary {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 8px 14px;
    border-radius: 999px;
    font-size: 12.5px;
    font-weight: 500;
    border: 1px solid rgba(255, 255, 255, 0.14);
    color: var(--deck-text);
    background: rgba(255, 255, 255, 0.04);
  }

  .btn-secondary:hover {
    background: rgba(255, 255, 255, 0.1);
  }

  .btn-primary {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 8px 16px;
    border-radius: 999px;
    font-size: 12.5px;
    font-weight: 600;
    background: var(--accent);
    color: #fff;
    box-shadow: 0 8px 20px rgba(235, 50, 35, 0.35);
    transition: background-color 140ms ease, transform 120ms ease;
  }

  .btn-primary:hover {
    background: var(--accent-hover);
    transform: translateY(-1px);
  }

  @media (max-width: 560px) {
    .update-backdrop {
      padding: max(16px, env(safe-area-inset-top, 0px)) 14px max(16px, env(safe-area-inset-bottom, 0px));
    }

    .update-modal {
      padding: 18px;
    }

    .update-actions {
      flex-direction: column;
      align-items: stretch;
    }

    .right-actions {
      justify-content: stretch;
      flex-wrap: wrap;
    }

    .right-actions > button {
      flex: 1 1 120px;
      justify-content: center;
      min-height: 40px;
    }
  }
</style>
