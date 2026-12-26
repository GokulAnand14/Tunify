<script lang="ts">
  import { AlertTriangle, X } from "lucide-svelte";

  interface Props {
    open: boolean;
    title: string;
    description: string;
    items?: string[];
    confirmLabel: string;
    requirePhrase?: string;
    busy?: boolean;
    onConfirm: () => Promise<void> | void;
    onCancel: () => void;
  }

  let {
    open,
    title,
    description,
    items = [],
    confirmLabel,
    requirePhrase,
    busy = false,
    onConfirm,
    onCancel,
  }: Props = $props();

  let phraseInput = $state("");
  let cancelBtn = $state<HTMLButtonElement | null>(null);
  let modalEl = $state<HTMLDivElement | null>(null);
  let previouslyFocused: HTMLElement | null = null;
  let wasOpen = false;

  let phraseValid = $derived(
    !requirePhrase || phraseInput.trim().toUpperCase() === requirePhrase.toUpperCase(),
  );

  $effect(() => {
    if (open) {
      if (!wasOpen) {
        wasOpen = true;
        previouslyFocused =
          document.activeElement instanceof HTMLElement ? document.activeElement : null;
      }
      phraseInput = "";
      queueMicrotask(() => cancelBtn?.focus());
    } else if (wasOpen) {
      wasOpen = false;
      const prev = previouslyFocused;
      previouslyFocused = null;
      queueMicrotask(() => prev?.focus());
    }
  });

  function trapTab(e: KeyboardEvent) {
    if (e.key !== "Tab" || !modalEl) return;
    const focusables = Array.from(
      modalEl.querySelectorAll<HTMLElement>(
        "button:not([disabled]), input:not([disabled]), [tabindex]:not([tabindex='-1'])",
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
</script>

{#if open}
  <div
    class="danger-backdrop"
    role="alertdialog"
    aria-modal="true"
    aria-labelledby="danger-dialog-title"
    aria-describedby="danger-dialog-desc"
    tabindex="-1"
    onclick={(e) => {
      if (e.target === e.currentTarget && !busy) onCancel();
    }}
    onkeydown={(e) => {
      if (e.key === "Escape" && !busy) {
        e.preventDefault();
        onCancel();
        return;
      }
      trapTab(e);
    }}
  >
    <div class="danger-modal" bind:this={modalEl}>
      <div class="danger-wedge" aria-hidden="true"></div>
      <div class="danger-wm mono" aria-hidden="true">DANGER</div>

      <div class="danger-head">
        <div class="danger-badge">
          <AlertTriangle size={17} />
        </div>
        <div class="danger-titles">
          <span class="danger-eyebrow mono">DESTRUCTIVE ACTION</span>
          <h3 id="danger-dialog-title">{title}</h3>
        </div>
        <button
          type="button"
          class="danger-close"
          disabled={busy}
          onclick={onCancel}
          aria-label="Cancel"
        >
          <X size={15} />
        </button>
      </div>

      <p id="danger-dialog-desc" class="danger-desc">{description}</p>

      {#if items.length > 0}
        <ul class="danger-list">
          {#each items as item (item)}
            <li>{item}</li>
          {/each}
        </ul>
      {/if}

      {#if requirePhrase}
        <label class="phrase-box">
          <span class="phrase-label">
            Type <strong class="mono">{requirePhrase}</strong> to unlock deletion
          </span>
          <input
            type="text"
            class="mono"
            placeholder={requirePhrase}
            bind:value={phraseInput}
            disabled={busy}
          />
        </label>
      {/if}

      <div class="danger-actions">
        <button
          type="button"
          class="btn-cancel"
          bind:this={cancelBtn}
          disabled={busy}
          onclick={onCancel}
        >
          Cancel
        </button>
        <button
          type="button"
          class="btn-danger"
          disabled={busy || !phraseValid}
          onclick={() => void onConfirm()}
        >
          {busy ? "Clearing..." : confirmLabel}
        </button>
      </div>
    </div>
  </div>
{/if}

<style>
  .danger-backdrop {
    position: fixed;
    inset: 0;
    background: rgba(6, 7, 10, 0.78);
    backdrop-filter: blur(14px);
    display: grid;
    place-items: center;
    padding: 20px;
    z-index: 120;
  }

  .danger-modal {
    position: relative;
    overflow-x: hidden;
    overflow-y: auto;
    width: min(460px, 100%);
    max-height: 90dvh;
    background: var(--deck-surface);
    border: 1px solid var(--danger-border);
    border-radius: 14px;
    padding: 22px;
    display: flex;
    flex-direction: column;
    gap: 14px;
    box-shadow: 0 30px 80px rgba(0, 0, 0, 0.72);
    color: var(--deck-text);
  }

  .danger-wedge {
    position: absolute;
    top: 0;
    right: -30px;
    width: 150px;
    height: 100%;
    background: linear-gradient(155deg, rgba(235, 50, 35, 0.14), transparent 65%);
    clip-path: polygon(35% 0, 100% 0, 100% 100%, 0 100%);
    pointer-events: none;
  }

  .danger-wm {
    position: absolute;
    right: 14px;
    bottom: 6px;
    font-size: 54px;
    font-weight: 800;
    line-height: 0.85;
    letter-spacing: -0.02em;
    color: rgba(235, 50, 35, 0.045);
    pointer-events: none;
    user-select: none;
  }

  .danger-head {
    position: relative;
    z-index: 2;
    display: flex;
    align-items: center;
    gap: 12px;
  }

  .danger-badge {
    width: 36px;
    height: 36px;
    border-radius: 10px;
    background: rgba(235, 50, 35, 0.16);
    border: 1px solid rgba(235, 50, 35, 0.45);
    color: #ff4d3e;
    display: grid;
    place-items: center;
    flex-shrink: 0;
  }

  .danger-titles {
    flex: 1;
    min-width: 0;
  }

  .danger-eyebrow {
    display: block;
    font-size: 9.5px;
    font-weight: 700;
    letter-spacing: 0.12em;
    color: #ff5b4d;
  }

  h3 {
    margin: 2px 0 0;
    font-family: var(--font-display);
    font-size: 18px;
    font-weight: 700;
    letter-spacing: -0.01em;
  }

  .danger-close {
    width: 28px;
    height: 28px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    color: var(--deck-muted);
  }

  .danger-close:hover {
    color: var(--deck-text);
    background: rgba(255, 255, 255, 0.08);
  }

  .danger-desc {
    position: relative;
    z-index: 2;
    margin: 0;
    font-size: 13px;
    color: rgba(242, 239, 233, 0.82);
    line-height: 1.5;
  }

  .danger-list {
    position: relative;
    z-index: 2;
    margin: 0;
    padding: 10px 14px 10px 28px;
    background: rgba(255, 255, 255, 0.03);
    border: 1px solid rgba(255, 255, 255, 0.07);
    border-radius: 8px;
    font-size: 12px;
    color: var(--deck-muted);
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .phrase-box {
    position: relative;
    z-index: 2;
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 12px;
  }

  .phrase-label {
    color: var(--deck-muted);
  }

  .phrase-label strong {
    color: #ff5b4d;
  }

  .phrase-box input {
    background: var(--deck-bg);
    border: 1px solid var(--danger-border);
    border-radius: 8px;
    padding: 8px 10px;
    font-size: 13px;
    color: var(--deck-text);
  }

  .danger-actions {
    position: relative;
    z-index: 2;
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 4px;
  }

  .btn-cancel {
    padding: 8px 15px;
    border-radius: 999px;
    font-size: 12.5px;
    font-weight: 500;
    border: 1px solid rgba(255, 255, 255, 0.14);
    color: var(--deck-text);
    background: rgba(255, 255, 255, 0.04);
  }

  .btn-cancel:hover:not(:disabled) {
    background: rgba(255, 255, 255, 0.1);
  }

  .btn-danger {
    padding: 8px 18px;
    border-radius: 999px;
    font-size: 12.5px;
    font-weight: 600;
    background: #dc2626;
    color: #fff;
    box-shadow: 0 8px 20px rgba(220, 38, 38, 0.35);
    transition: background-color 140ms ease, opacity 140ms ease;
  }

  .btn-danger:hover:not(:disabled) {
    background: #ef4444;
  }

  .btn-danger:disabled,
  .btn-cancel:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }

  @media (max-width: 560px) {
    .danger-backdrop {
      padding: max(16px, env(safe-area-inset-top, 0px)) 14px max(16px, env(safe-area-inset-bottom, 0px));
    }

    .danger-modal {
      padding: 18px;
    }

    .danger-actions {
      flex-direction: column-reverse;
    }

    .btn-cancel,
    .btn-danger {
      width: 100%;
      min-height: 42px;
      text-align: center;
    }
  }
</style>
