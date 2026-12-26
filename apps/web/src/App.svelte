<script lang="ts">
  import { onMount } from "svelte";
  import { animate } from "animejs";
  import StudioBar from "./lib/components/StudioBar.svelte";
  import VinylTurntable from "./lib/components/VinylTurntable.svelte";
  import StageSections from "./lib/components/StageSections.svelte";
  import { TRACK_SECTIONS, type DeckTheme } from "./lib/sections";
  import { DEFAULT_RELEASE_LINKS, fetchLatestReleaseLinks, type ReleaseLinks } from "./lib/releases";

  let theme = $state<DeckTheme>("paper");
  let scrollProgress = $state(0);
  let activeIndex = $state(0);
  let isSpinning = $state(true);

  let releases = $state<ReleaseLinks>({ ...DEFAULT_RELEASE_LINKS });

  let snapTimer: ReturnType<typeof setTimeout> | null = null;
  let scrollRafId: number | null = null;
  let activeScrollAnim: ReturnType<typeof animate> | null = null;
  let isProgrammaticScroll = false;
  let wheelAccum = 0;
  let wheelResetTimer: ReturnType<typeof setTimeout> | null = null;
  let lastStepAt = 0;
  let targetSectionIndex = 0;

  function applyTheme(next: DeckTheme) {
    theme = next;
    document.documentElement.setAttribute("data-deck-theme", next);
    const meta = document.querySelector('meta[name="theme-color"]');
    if (meta) {
      meta.setAttribute("content", next === "noir" ? "#16181e" : next === "crimson" ? "#eb2d1e" : "#e5dec9");
    }
    try {
      localStorage.setItem("tunify.siteTheme", next);
    } catch {
      // ignore storage errors
    }
  }

  function stopScrollAnim() {
    if (snapTimer !== null) {
      clearTimeout(snapTimer);
      snapTimer = null;
    }
    if (activeScrollAnim) {
      activeScrollAnim.pause();
      activeScrollAnim = null;
    }
    isProgrammaticScroll = false;
  }

  function findClosestSectionIndex(): number {
    const viewportMid = window.innerHeight * 0.48;
    let closestIdx = 0;
    let closestDist = Number.POSITIVE_INFINITY;

    for (const sec of TRACK_SECTIONS) {
      const el = document.getElementById(sec.id);
      if (!el) continue;
      const rect = el.getBoundingClientRect();
      const center = rect.top + rect.height / 2;
      const dist = Math.abs(center - viewportMid);
      if (dist < closestDist) {
        closestDist = dist;
        closestIdx = sec.index;
      }
    }

    return closestIdx;
  }

  function glideToY(targetY: number, duration = 680) {
    const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    if (reduced) {
      window.scrollTo(0, targetY);
      return;
    }

    stopScrollAnim();
    isProgrammaticScroll = true;
    const proxy = { y: window.scrollY };
    activeScrollAnim = animate(proxy, {
      y: targetY,
      duration,
      ease: "out(4)",
      onUpdate: () => window.scrollTo(0, proxy.y),
      onComplete: () => {
        activeScrollAnim = null;
        isProgrammaticScroll = false;
      },
    });
  }

  function scrollToSection(index: number) {
    const clamped = Math.max(0, Math.min(TRACK_SECTIONS.length - 1, index));
    const sec = TRACK_SECTIONS[clamped];
    if (!sec) return;
    const el = document.getElementById(sec.id);
    if (!el) return;
    targetSectionIndex = clamped;
    const targetY = Math.max(0, el.getBoundingClientRect().top + window.scrollY);
    glideToY(targetY, 700);
  }

  function isDesktopViewport(): boolean {
    return window.innerWidth > 900;
  }

  function updateScrollState() {
    const maxScroll = Math.max(document.documentElement.scrollHeight - window.innerHeight, 1);
    const ratio = Math.min(Math.max(window.scrollY / maxScroll, 0), 1);
    scrollProgress = ratio;
    const closest = findClosestSectionIndex();
    activeIndex = closest;

    // Fallback gentle alignment when user drags scrollbar manually (desktop only)
    if (!isProgrammaticScroll && isDesktopViewport()) {
      targetSectionIndex = closest;
      if (snapTimer !== null) clearTimeout(snapTimer);
      snapTimer = setTimeout(() => {
        snapTimer = null;
        const targetEl = document.getElementById(TRACK_SECTIONS[closest]?.id ?? "intro");
        if (!targetEl) return;
        const targetY = Math.max(0, targetEl.getBoundingClientRect().top + window.scrollY);
        if (Math.abs(targetY - window.scrollY) > 10) {
          glideToY(targetY, 520);
        }
      }, 220);
    }
  }

  function getSectionOffsetTop(index: number): number {
    const sec = TRACK_SECTIONS[index];
    if (!sec) return 0;
    const el = document.getElementById(sec.id);
    return el ? Math.max(0, el.offsetTop) : 0;
  }

  function scheduleScrollStateUpdate() {
    if (scrollRafId !== null) return;
    scrollRafId = requestAnimationFrame(() => {
      scrollRafId = null;
      updateScrollState();
    });
  }

  function handleWheel(e: WheelEvent) {
    if (!isDesktopViewport()) return;
    // Allow horizontal scroll or zoom gestures untouched
    if (e.ctrlKey || Math.abs(e.deltaX) > Math.abs(e.deltaY)) return;
    e.preventDefault();

    const now = performance.now();
    if (now - lastStepAt < 620) {
      return;
    }

    wheelAccum += e.deltaY;
    if (wheelResetTimer !== null) clearTimeout(wheelResetTimer);
    wheelResetTimer = setTimeout(() => {
      wheelAccum = 0;
    }, 120);

    if (Math.abs(wheelAccum) >= 28) {
      const dir = wheelAccum > 0 ? 1 : -1;
      wheelAccum = 0;
      const nextIndex = Math.max(0, Math.min(TRACK_SECTIONS.length - 1, targetSectionIndex + dir));
      const nextOffset = getSectionOffsetTop(nextIndex);
      if (nextIndex !== targetSectionIndex || Math.abs(window.scrollY - nextOffset) > 8) {
        lastStepAt = now;
        scrollToSection(nextIndex);
      }
    }
  }

  function handleKeyDown(e: KeyboardEvent) {
    if (!isDesktopViewport()) return;
    if (e.metaKey || e.ctrlKey || e.altKey || e.shiftKey) return;
    const target = e.target as HTMLElement | null;
    if (
      target instanceof HTMLInputElement ||
      target instanceof HTMLTextAreaElement ||
      target instanceof HTMLSelectElement ||
      target?.isContentEditable ||
      target?.closest('[role="tablist"]')
    ) {
      return;
    }
    if (e.key === "ArrowDown" || e.key === "PageDown") {
      e.preventDefault();
      scrollToSection(targetSectionIndex + 1);
    } else if (e.key === "ArrowUp" || e.key === "PageUp") {
      e.preventDefault();
      scrollToSection(targetSectionIndex - 1);
    }
  }

  onMount(() => {
    try {
      const saved = localStorage.getItem("tunify.siteTheme");
      if (saved === "paper" || saved === "noir" || saved === "crimson") {
        applyTheme(saved);
      } else {
        applyTheme("paper");
      }
    } catch {
      applyTheme("paper");
    }

    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
      isSpinning = false;
    }

    updateScrollState();
    window.addEventListener("scroll", scheduleScrollStateUpdate, { passive: true });
    window.addEventListener("resize", scheduleScrollStateUpdate, { passive: true });
    window.addEventListener("wheel", handleWheel, { passive: false });
    window.addEventListener("keydown", handleKeyDown);

    void fetchLatestReleaseLinks().then((res) => {
      releases = res;
    });

    return () => {
      stopScrollAnim();
      if (scrollRafId !== null) {
        cancelAnimationFrame(scrollRafId);
        scrollRafId = null;
      }
      if (wheelResetTimer !== null) clearTimeout(wheelResetTimer);
      window.removeEventListener("scroll", scheduleScrollStateUpdate);
      window.removeEventListener("resize", scheduleScrollStateUpdate);
      window.removeEventListener("wheel", handleWheel);
      window.removeEventListener("keydown", handleKeyDown);
    };
  });
</script>

<StudioBar
  {activeIndex}
  {theme}
  {isSpinning}
  onSelectSection={scrollToSection}
  onChangeTheme={applyTheme}
/>

<div class="stage-vignette" aria-hidden="true"></div>

<main class="deck-layout">
  <div class="deck-left">
    <VinylTurntable
      {scrollProgress}
      {activeIndex}
      {isSpinning}
      onToggleSpin={() => (isSpinning = !isSpinning)}
      onSelectSection={scrollToSection}
    />
  </div>

  <div class="deck-right">
    <StageSections
      {activeIndex}
      {isSpinning}
      {releases}
      onSelectSection={scrollToSection}
      onToggleSpin={() => (isSpinning = !isSpinning)}
    />
  </div>
</main>

<style>
  .stage-vignette {
    position: fixed;
    inset: 0;
    background: var(--vignette);
    pointer-events: none;
    z-index: 45;
    transition: background 320ms ease;
  }

  .deck-layout {
    display: grid;
    grid-template-columns: 47% 53%;
    min-height: 100vh;
    width: 100%;
    max-width: 100%;
    overflow-x: clip;
    background: var(--stage-bg);
    color: var(--stage-text);
    transition: background-color 320ms ease, color 320ms ease;
  }

  .deck-left {
    position: relative;
    min-width: 0;
  }

  .deck-right {
    position: relative;
    min-width: 0;
    max-width: 100%;
    overflow-x: clip;
  }

  @media (max-width: 900px) {
    .deck-layout {
      display: block;
    }

    .deck-left {
      position: fixed;
      left: 0;
      right: 0;
      bottom: 0;
      height: 148px;
      z-index: 40;
      pointer-events: none;
      overflow: hidden;
    }

    .deck-right {
      width: 100%;
    }

    .stage-vignette {
      background: radial-gradient(
        ellipse 95% 65% at 50% 42%,
        transparent 52%,
        rgba(10, 11, 14, 0.28) 100%
      );
    }
  }
</style>
