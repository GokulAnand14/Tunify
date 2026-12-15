<script lang="ts">
  import { onMount } from "svelte";

  let tipText = $state("");
  let visible = $state(false);
  let pos = $state({ x: 0, y: 0, above: true });
  let tipEl = $state<HTMLDivElement | null>(null);

  let showTimer: ReturnType<typeof setTimeout> | null = null;
  let activeTarget: HTMLElement | null = null;

  function clampTooltipX(targetX: number) {
    if (!tipEl) return targetX;
    const halfW = tipEl.offsetWidth / 2;
    const pad = 10;
    const minX = pad + halfW;
    const maxX = Math.max(minX, window.innerWidth - pad - halfW);
    return Math.max(minX, Math.min(targetX, maxX));
  }

  $effect(() => {
    if (!visible || !tipEl) return;
    const clamped = clampTooltipX(pos.x);
    if (Math.abs(clamped - pos.x) > 0.5) {
      pos = { ...pos, x: clamped };
    }
  });

  onMount(() => {
    const clearPending = () => {
      if (showTimer) {
        clearTimeout(showTimer);
        showTimer = null;
      }
    };

    const hide = () => {
      clearPending();
      visible = false;
      activeTarget = null;
    };

    const positionNear = (el: HTMLElement) => {
      const rect = el.getBoundingClientRect();
      const centerX = rect.left + rect.width / 2;
      const above = rect.top > 48;
      const x = Math.max(14, Math.min(centerX, window.innerWidth - 14));
      const y = above ? rect.top - 8 : rect.bottom + 8;
      pos = { x, y, above };
    };

    const showFor = (el: HTMLElement, immediate = false) => {
      const text = el.getAttribute("data-tip")?.trim();
      if (!text) return;
      if (el === activeTarget && visible) return;

      clearPending();
      activeTarget = el;
      tipText = text;
      const delay = immediate || visible ? 60 : 420;
      showTimer = setTimeout(() => {
        if (!activeTarget || !document.contains(activeTarget)) return;
        positionNear(activeTarget);
        visible = true;
      }, delay);
    };

    const onPointerOver = (e: PointerEvent) => {
      if (e.pointerType === "touch") return;
      const el = (e.target as HTMLElement | null)?.closest<HTMLElement>("[data-tip]");
      if (!el) {
        if (activeTarget) hide();
        return;
      }
      showFor(el);
    };

    const onPointerOut = (e: PointerEvent) => {
      if (!activeTarget) return;
      const related = e.relatedTarget as HTMLElement | null;
      if (related && activeTarget.contains(related)) return;
      const next = related?.closest?.("[data-tip]");
      if (!next) hide();
    };

    const onFocusIn = (e: FocusEvent) => {
      const target = e.target as HTMLElement | null;
      if (!target || !target.matches?.(":focus-visible")) return;
      const el = target.closest<HTMLElement>("[data-tip]");
      if (el) showFor(el, true);
    };

    const onFocusOut = () => {
      if (activeTarget) hide();
    };

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && visible) hide();
    };

    document.addEventListener("pointerover", onPointerOver, true);
    document.addEventListener("pointerout", onPointerOut, true);
    document.addEventListener("pointerdown", hide, true);
    document.addEventListener("focusin", onFocusIn, true);
    document.addEventListener("focusout", onFocusOut, true);
    document.addEventListener("scroll", hide, true);
    document.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("blur", hide);

    return () => {
      clearPending();
      document.removeEventListener("pointerover", onPointerOver, true);
      document.removeEventListener("pointerout", onPointerOut, true);
      document.removeEventListener("pointerdown", hide, true);
      document.removeEventListener("focusin", onFocusIn, true);
      document.removeEventListener("focusout", onFocusOut, true);
      document.removeEventListener("scroll", hide, true);
      document.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("blur", hide);
    };
  });
</script>

{#if visible && tipText}
  <div
    bind:this={tipEl}
    class="tunify-tip"
    class:above={pos.above}
    class:below={!pos.above}
    style={`left:${pos.x}px;top:${pos.y}px;`}
    role="tooltip"
  >
    <span class="tip-dot"></span>
    <span>{tipText}</span>
  </div>
{/if}

<style>
  .tunify-tip {
    position: fixed;
    z-index: 95;
    pointer-events: none;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 4px 10px;
    border-radius: 999px;
    background: rgba(14, 15, 19, 0.96);
    backdrop-filter: blur(12px);
    border: 1px solid var(--deck-border-strong);
    color: var(--deck-text);
    font-size: 11px;
    font-weight: 500;
    white-space: nowrap;
    max-width: min(280px, calc(100vw - 20px));
    overflow: hidden;
    text-overflow: ellipsis;
    box-shadow: 0 10px 26px rgba(0, 0, 0, 0.52);
  }

  .tunify-tip.above {
    transform: translate(-50%, -100%);
  }

  .tunify-tip.below {
    transform: translate(-50%, 0);
  }

  .tip-dot {
    width: 5px;
    height: 5px;
    border-radius: 50%;
    background: var(--accent);
    flex-shrink: 0;
  }
</style>
