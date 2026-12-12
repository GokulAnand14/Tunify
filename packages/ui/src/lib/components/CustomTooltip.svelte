<script lang="ts">
  import { onMount } from "svelte";

  let tipText = $state("");
  let visible = $state(false);
  let pos = $state({ x: 0, y: 0, above: true });

  let showTimer: ReturnType<typeof setTimeout> | null = null;
  let activeTarget: HTMLElement | null = null;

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
      const above = rect.top > 42;
      const x = Math.max(14, Math.min(centerX, window.innerWidth - 14));
      const y = above ? rect.top - 8 : rect.bottom + 8;
      pos = { x, y, above };
    };

    const onPointerOver = (e: PointerEvent) => {
      if (e.pointerType === "touch") return;
      const el = (e.target as HTMLElement | null)?.closest<HTMLElement>("[data-tip]");
      if (!el) {
        if (activeTarget) hide();
        return;
      }
      const text = el.getAttribute("data-tip")?.trim();
      if (!text) return;
      if (el === activeTarget) return;

      clearPending();
      activeTarget = el;
      tipText = text;
      const delay = visible ? 60 : 420;
      showTimer = setTimeout(() => {
        if (!activeTarget || !document.contains(activeTarget)) return;
        positionNear(activeTarget);
        visible = true;
      }, delay);
    };

    const onPointerOut = (e: PointerEvent) => {
      if (!activeTarget) return;
      const related = e.relatedTarget as HTMLElement | null;
      if (related && activeTarget.contains(related)) return;
      const next = related?.closest?.("[data-tip]");
      if (!next) hide();
    };

    document.addEventListener("pointerover", onPointerOver, true);
    document.addEventListener("pointerout", onPointerOut, true);
    document.addEventListener("pointerdown", hide, true);
    window.addEventListener("blur", hide);

    return () => {
      clearPending();
      document.removeEventListener("pointerover", onPointerOver, true);
      document.removeEventListener("pointerout", onPointerOut, true);
      document.removeEventListener("pointerdown", hide, true);
      window.removeEventListener("blur", hide);
    };
  });
</script>

{#if visible && tipText}
  <div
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
    padding: 4px 9px;
    border-radius: 999px;
    background: rgba(14, 15, 19, 0.94);
    backdrop-filter: blur(12px);
    border: 1px solid rgba(255, 255, 255, 0.14);
    color: #f2efe9;
    font-size: 11px;
    font-weight: 500;
    white-space: nowrap;
    max-width: 280px;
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
    background: #eb3223;
    flex-shrink: 0;
  }
</style>
