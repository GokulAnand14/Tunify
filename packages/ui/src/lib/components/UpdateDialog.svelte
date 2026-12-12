<script lang="ts">
  import { ArrowUpRight, Download, Sparkles, X } from "lucide-svelte";
  import type { UpdateInfo } from "@tunify/shared-types";
  import { openExternalUrl } from "../api";

  interface Props {
    open: boolean;
    info: UpdateInfo | null;
    onClose: () => void;
    onSkip: (version: string) => void;
  }

  let { open, info, onClose, onSkip }: Props = $props();

  let actionLabel = $derived.by(() => {
    if (!info) return "View release";
    if (info.asset_name) {
      return info.platform === "android" ? "Download APK" : "Download update";
    }
    return "View release";
  });

  async function handleDownload() {
    if (!info) return;
    await openExternalUrl(info.download_url);
    onClose();
  }

  async function handleOpenReleasePage() {
    if (!info) return;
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
      if (e.target === e.currentTarget) onClose();
    }}
    onkeydown={(e) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
      }
    }}
  >
    <div class="update-modal">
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
        <button type="button" class="update-close" onclick={onClose} aria-label="Close">
          <X size={15} />
        </button>
      </div>

      <div class="version-strip mono">
        <span>v{info.current_version}</span>
        <span class="arrow">-&gt;</span>
        <strong class="next-ver">v{info.latest_version}</strong>
        {#if info.asset_name}
          <span class="asset-pill">{info.asset_name}</span>
        {/if}
      </div>

      {#if info.release_notes}
        <pre class="release-notes">{info.release_notes}</pre>
      {:else}
        <p class="empty-notes">
          A new version of Tunify is available on GitHub Releases.
        </p>
      {/if}

      <div class="update-actions">
        <button
          type="button"
          class="btn-muted"
          onclick={() => {
            onSkip(info.latest_version);
            onClose();
          }}
        >
          Skip v{info.latest_version}
        </button>
        <div class="right-actions">
          {#if info.download_url !== info.release_url}
            <button type="button" class="btn-secondary" onclick={() => void handleOpenReleasePage()}>
              <span>Release notes</span>
              <ArrowUpRight size={13} />
            </button>
          {/if}
          <button type="button" class="btn-secondary" onclick={onClose}>Later</button>
          <button type="button" class="btn-primary" onclick={() => void handleDownload()}>
            <Download size={14} />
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
    overflow: hidden;
    width: min(500px, 100%);
    background: #111216;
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
    padding: 10px 12px;
    max-height: 200px;
    overflow-y: auto;
    border-radius: 8px;
    background: #0a0b0e;
    border: 1px solid rgba(255, 255, 255, 0.08);
    font-family: inherit;
    font-size: 12.5px;
    line-height: 1.5;
    color: rgba(242, 239, 233, 0.86);
    white-space: pre-wrap;
    word-break: break-word;
  }

  .empty-notes {
    margin: 0;
    font-size: 13px;
    color: var(--deck-muted);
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
    }

    .right-actions > button {
      flex: 1;
      justify-content: center;
      min-height: 40px;
    }
  }
</style>
