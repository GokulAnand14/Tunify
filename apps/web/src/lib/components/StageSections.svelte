<script lang="ts">
  import { onMount } from "svelte";
  import {
    animate,
    createTimeline,
    onScroll,
    scrambleText,
    splitText,
    spring,
    stagger,
    svg,
  } from "animejs";
  import {
    ArrowDown,
    ArrowUp,
    ArrowUpRight,
    Check,
    Copy,
    Disc3,
    Download,
    GitBranch,
    Globe,
    Instagram,
    Monitor,
    Play,
    Radio,
    ShieldCheck,
    Smartphone,
    Terminal,
  } from "lucide-svelte";
  import { TRACK_SECTIONS, WORKSPACE_CRATES } from "../sections";
  import { GITHUB_REPO_URL, type ReleaseLinks } from "../releases";

  interface Props {
    activeIndex: number;
    isSpinning: boolean;
    releases: ReleaseLinks;
    onSelectSection: (index: number) => void;
    onToggleSpin: () => void;
  }

  let { activeIndex, isSpinning, releases, onSelectSection, onToggleSpin }: Props = $props();

  let stageRootEl = $state<HTMLDivElement | null>(null);
  let heroTitleEl = $state<HTMLHeadingElement | null>(null);
  let heroEyebrowEl = $state<HTMLSpanElement | null>(null);
  let heroTaglineEl = $state<HTMLParagraphElement | null>(null);
  let crateRoleEl = $state<HTMLParagraphElement | null>(null);

  let selectedCrateIndex = $state(0);
  let copyState = $state<"idle" | "copied" | "failed">("idle");
  let copyResetTimer: ReturnType<typeof setTimeout> | null = null;
  let waveAnim: ReturnType<typeof animate> | null = null;
  let reducedMotion = false;
  let docHidden = false;

  const CLONE_CMD = "git clone https://github.com/GokulAnand14/Tunify.git";

  const PIPELINE_STEPS = [
    {
      step: "01",
      title: "Resolve",
      spec: "rustypipe · SABR / Innertube · SponsorBlock",
      copy: "Fetches clean track metadata and audio streams directly from YouTube & YouTube Music — skipping SponsorBlock segments automatically.",
    },
    {
      step: "02",
      title: "Proxy & Cache",
      spec: "127.0.0.1 HTTP Range Proxy · Disk Cache · SQLite",
      copy: "Streams chunks through a localhost range proxy, caches audio on disk for instant replay, and stores playlists, history, and lyrics in SQLite.",
    },
    {
      step: "03",
      title: "Play Native",
      spec: "symphonia + rodio · Native Android Bridge · LRCLIB",
      copy: "Decodes natively with real-time level metering, OS media keys, and time-synced LRC lyrics — no browser wrapper bloat, no ads.",
    },
  ];

  function syncWaveAnim() {
    if (!waveAnim) return;
    if (isSpinning && !reducedMotion && !docHidden) {
      waveAnim.play();
    } else {
      waveAnim.pause();
    }
  }

  $effect(() => {
    void isSpinning;
    syncWaveAnim();
  });

  function selectCrate(index: number) {
    const clamped = Math.max(0, Math.min(WORKSPACE_CRATES.length - 1, index));
    selectedCrateIndex = clamped;
    const role = WORKSPACE_CRATES[clamped]?.role ?? "";
    if (crateRoleEl && !reducedMotion) {
      animate(crateRoleEl, {
        textContent: scrambleText({
          text: role,
          chars: "lowercase",
          duration: 340,
          revealRate: 90,
        }),
      });
    }
  }

  function handleCrateTabKeyDown(e: KeyboardEvent, idx: number) {
    let nextIdx: number | null = null;
    if (e.key === "ArrowRight") {
      nextIdx = (idx + 1) % WORKSPACE_CRATES.length;
    } else if (e.key === "ArrowLeft") {
      nextIdx = (idx - 1 + WORKSPACE_CRATES.length) % WORKSPACE_CRATES.length;
    } else if (e.key === "Home") {
      nextIdx = 0;
    } else if (e.key === "End") {
      nextIdx = WORKSPACE_CRATES.length - 1;
    }
    if (nextIdx === null) return;
    e.preventDefault();
    selectCrate(nextIdx);
    const tabBtn = document.getElementById(`crate-tab-${nextIdx}`);
    tabBtn?.focus();
  }

  async function copyCloneCommand() {
    if (copyResetTimer !== null) clearTimeout(copyResetTimer);
    try {
      await navigator.clipboard.writeText(CLONE_CMD);
      copyState = "copied";
    } catch {
      copyState = "failed";
    }
    copyResetTimer = setTimeout(() => {
      copyState = "idle";
      copyResetTimer = null;
    }, 2200);
  }

  function handleCardHover(el: EventTarget | null, entering: boolean) {
    if (!(el instanceof HTMLElement)) return;
    animate(el, {
      y: entering ? -4 : 0,
      scale: entering ? 1.012 : 1,
      duration: 260,
      ease: spring({ stiffness: 280, damping: 20 }),
    });
  }

  onMount(() => {
    reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    docHidden = document.hidden;
    if (reducedMotion || !stageRootEl) return;

    const cleanups: Array<() => void> = [];

    const onVisibilityChange = () => {
      docHidden = document.hidden;
      syncWaveAnim();
    };
    document.addEventListener("visibilitychange", onVisibilityChange);
    cleanups.push(() => document.removeEventListener("visibilitychange", onVisibilityChange));

    // 1. Hero kinetic entrance (splitText + scrambleText + staggered wave)
    if (heroTitleEl && heroEyebrowEl && heroTaglineEl) {
      const splitTitle = splitText(heroTitleEl, { chars: { wrap: "clip" } });
      const tl = createTimeline({ defaults: { ease: "out(3)" } });

      tl.add(heroEyebrowEl, {
        textContent: scrambleText({
          chars: "uppercase",
          cursor: "_",
          duration: 620,
        }),
      })
        .add(
          splitTitle.chars,
          {
            y: ["110%", "0%"],
            opacity: [0, 1],
            duration: 600,
            delay: stagger(34),
          },
          80,
        )
        .add(
          heroTaglineEl,
          {
            opacity: [0, 1],
            y: [18, 0],
            duration: 520,
          },
          "-=300",
        )
        .add(
          stageRootEl.querySelectorAll(".hero-reveal"),
          {
            opacity: [0, 1],
            y: [16, 0],
            duration: 480,
            delay: stagger(70),
          },
          "-=340",
        );

      cleanups.push(() => splitTitle.revert());
    }

    // 2. Ambient EQ waveform animation on Hero
    const waveBars = stageRootEl.querySelectorAll(".eq-strip-bar");
    if (waveBars.length > 0) {
      waveAnim = animate(waveBars, {
        scaleY: [
          { to: () => 0.25 + Math.random() * 0.85, duration: 420 },
          { to: 0.2, duration: 420 },
        ],
        delay: stagger(55, { from: "center" }),
        loop: true,
        alternate: true,
        ease: "inOut(2)",
      });
      syncWaveAnim();
      cleanups.push(() => {
        waveAnim?.pause();
        waveAnim = null;
      });
    }

    // 3. Scroll-snapping reveals + dual slant divider slices for sections 02..05
    const scrollSections = stageRootEl.querySelectorAll<HTMLElement>("[data-reveal-section]");
    const revealedSections = new WeakSet<HTMLElement>();
    const revealTargets = new Map<
      HTMLElement,
      { items: NodeListOf<HTMLElement>; slants: NodeListOf<HTMLElement> }
    >();

    const triggerSectionReveal = (sec: HTMLElement) => {
      if (revealedSections.has(sec)) return;
      revealedSections.add(sec);
      const group = revealTargets.get(sec);
      if (!group) return;
      const { items, slants } = group;

      if (slants.length > 0) {
        animate(slants, {
          scaleX: [0, 1],
          duration: 540,
          delay: stagger(90),
          ease: "out(3)",
        });
      }

      animate(items, {
        opacity: [0, 1],
        y: [32, 0],
        duration: 580,
        delay: stagger(68),
        ease: spring({ stiffness: 200, damping: 23 }),
      });

      const scrambleTarget = sec.querySelector<HTMLElement>("[data-scramble]");
      if (scrambleTarget) {
        animate(scrambleTarget, {
          textContent: scrambleText({
            chars: "uppercase",
            cursor: "_",
            duration: 480,
          }),
        });
      }
    };

    const io = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          if (entry.isIntersecting && entry.target instanceof HTMLElement) {
            triggerSectionReveal(entry.target);
            io.unobserve(entry.target);
          }
        }
      },
      { threshold: 0.08 },
    );
    cleanups.push(() => io.disconnect());

    for (const sec of scrollSections) {
      const items = sec.querySelectorAll<HTMLElement>("[data-reveal]");
      const slants = sec.querySelectorAll<HTMLElement>(".slant-bar");
      if (items.length === 0) continue;

      revealTargets.set(sec, { items, slants });

      const rect = sec.getBoundingClientRect();
      if (rect.top < window.innerHeight * 0.95 && rect.bottom > 0) {
        revealedSections.add(sec);
        continue;
      }

      for (const item of items) {
        item.style.opacity = "0";
        item.style.transform = "translateY(32px)";
      }
      for (const slant of slants) {
        slant.style.transform = "scaleX(0)";
      }

      io.observe(sec);

      const observer = onScroll({
        target: sec,
        enter: "bottom-=20% top",
        onEnter: () => triggerSectionReveal(sec),
      });
      cleanups.push(() => observer.revert());
    }

    const fallbackTimer = setTimeout(() => {
      for (const sec of scrollSections) {
        const rect = sec.getBoundingClientRect();
        if (rect.top < window.innerHeight) {
          triggerSectionReveal(sec);
        }
      }
    }, 1200);
    cleanups.push(() => clearTimeout(fallbackTimer));

    // 4. How It Works SVG signal line draw animation on scroll
    const signalPath = stageRootEl.querySelector<SVGPathElement>(".signal-trace-path");
    const howSection = stageRootEl.querySelector<HTMLElement>("#how-it-works");
    if (signalPath && howSection) {
      const [drawable] = svg.createDrawable(signalPath);
      const drawObs = onScroll({
        target: howSection,
        enter: "bottom-=25% top",
        onEnter: () => {
          animate(drawable, {
            draw: ["0 0", "0 1"],
            duration: 980,
            ease: "inOut(3)",
          });
        },
      });
      cleanups.push(() => drawObs.revert());
    }

    return () => {
      if (copyResetTimer !== null) clearTimeout(copyResetTimer);
      for (const fn of cleanups) fn();
    };
  });
</script>

<div class="stage-root" bind:this={stageRootEl}>
  <!-- Oversized Dynamic Watermark synced to active section -->
  <div class="stage-watermark" aria-hidden="true">
    {TRACK_SECTIONS[activeIndex]?.watermark ?? "TUNIFY"}
  </div>

  <!-- =========================================================
       01 · INTRO
       ========================================================= -->
  <section id="intro" class="track-section" data-section-index="0">
    <div class="section-meta mono">
      <span class="eyebrow" aria-label="SIDE A · LOCAL-FIRST AUDIO DECK" bind:this={heroEyebrowEl}>SIDE A · LOCAL-FIRST AUDIO DECK</span>
      <span class="counter">01 / 05</span>
    </div>

    <div class="hero-stack">
      <h1 class="hero-title" bind:this={heroTitleEl}>TUNIFY</h1>
      <p class="hero-tagline" bind:this={heroTaglineEl}>
        Drop the needle on your own terms.
      </p>
    </div>

    <p class="lead-copy hero-reveal">
      An open, ad-free, local-first music player that resolves streams straight to your disk cache,
      spins synced lyrics on a tactile turntable stage, and leaves subscriptions and tracking behind.
    </p>

    <div class="eq-strip hero-reveal" aria-hidden="true">
      {#each Array(24) as _, idx (idx)}
        <span class="eq-strip-bar" class:boosted={isSpinning}></span>
      {/each}
    </div>

    <div class="cta-row hero-reveal">
      <a class="btn-stage-primary" href="/play">
        <Play size={16} />
        <span>Try in Web Now</span>
      </a>

      <button type="button" class="btn-stage-ghost" onclick={() => onSelectSection(1)}>
        <Download size={15} />
        <span>Download App</span>
      </button>

      <button type="button" class="btn-stage-ghost" onclick={onToggleSpin}>
        <Disc3 size={15} />
        <span>{isSpinning ? "Pause Vinyl" : "Spin Vinyl"}</span>
      </button>

      <button type="button" class="scroll-cue mono" onclick={() => onSelectSection(1)}>
        <span>Scroll to snap</span>
        <ArrowDown size={14} />
      </button>
    </div>

    <div class="slant-divider" aria-hidden="true">
      <span class="slant-bar primary"></span>
      <span class="slant-bar secondary"></span>
    </div>
  </section>

  <!-- =========================================================
       02 · DOWNLOAD (.EXE & .APK)
       ========================================================= -->
  <section id="download" class="track-section" data-section-index="1" data-reveal-section>
    <div class="section-meta mono" data-reveal>
      <span class="eyebrow" aria-label="SIDE A · WINDOWS & ANDROID" data-scramble>SIDE A · WINDOWS & ANDROID</span>
      <span class="counter">02 / 05</span>
    </div>

    <div class="section-head" data-reveal>
      <h2>GET THE PRESSINGS</h2>
      <p class="section-sub">
        Native builds compiled straight from Rust &amp; Svelte 5. Pick your deck and hit play.
      </p>
    </div>

    <div class="download-grid">
      <a
        class="pressing-card"
        href={releases.windowsUrl}
        target="_blank"
        rel="noreferrer"
        data-reveal
        onpointerenter={(e) => handleCardHover(e.currentTarget, true)}
        onpointerleave={(e) => handleCardHover(e.currentTarget, false)}
      >
        <div class="pressing-top">
          <span class="platform-badge">
            <Monitor size={16} />
            <span>WINDOWS</span>
          </span>
          <span class="ext-pill mono">.EXE</span>
        </div>

        <div class="pressing-body">
          <h3>Desktop Installer</h3>
          <p>
            Tauri v2 shell backed by <code>symphonia</code> &amp; <code>rodio</code>, hardware media
            keys, and local SQLite library.
          </p>
        </div>

        <div class="pressing-foot">
          <span class="asset-meta mono">
            {releases.version} · {releases.windowsAssetName}
          </span>
          <span class="dl-action">
            <Download size={14} />
            <span>Download .exe</span>
          </span>
        </div>
      </a>

      <a
        class="pressing-card"
        href={releases.androidUrl}
        target="_blank"
        rel="noreferrer"
        data-reveal
        onpointerenter={(e) => handleCardHover(e.currentTarget, true)}
        onpointerleave={(e) => handleCardHover(e.currentTarget, false)}
      >
        <div class="pressing-top">
          <span class="platform-badge">
            <Smartphone size={16} />
            <span>ANDROID</span>
          </span>
          <span class="ext-pill mono">.APK</span>
        </div>

        <div class="pressing-body">
          <h3>Mobile Deck</h3>
          <p>
            Capacitor + Rust native audio bridge with background playback, lock-screen controls, and
            synced lyrics on the move.
          </p>
        </div>

        <div class="pressing-foot">
          <span class="asset-meta mono">
            {releases.version} · {releases.androidAssetName}
          </span>
          <span class="dl-action">
            <Download size={14} />
            <span>{releases.androidLive ? "Download .apk" : "View .apk on Releases"}</span>
          </span>
        </div>
      </a>

      <a
        class="pressing-card wide"
        href="/play"
        data-reveal
        onpointerenter={(e) => handleCardHover(e.currentTarget, true)}
        onpointerleave={(e) => handleCardHover(e.currentTarget, false)}
      >
        <div class="pressing-top">
          <span class="platform-badge">
            <Globe size={16} />
            <span>WEB PLAYER</span>
          </span>
          <span class="ext-pill mono">BROWSER</span>
        </div>

        <div class="pressing-body">
          <h3>Try Tunify in Web Now</h3>
          <p>
            Full Svelte 5 turntable deck running directly in your browser with IndexedDB playlists
            &amp; audio cache, synced LRCLIB lyrics, SponsorBlock skipping, and opt-in AI Studio.
          </p>
        </div>

        <div class="pressing-foot">
          <span class="asset-meta mono">{releases.version} · No install required · Desktop &amp; mobile browsers</span>
          <span class="dl-action">
            <Play size={14} />
            <span>Launch Web Player</span>
          </span>
        </div>
      </a>
    </div>

    <div class="release-footnote mono" data-reveal>
      <span>
        {releases.androidLive
          ? `GitHub Release ${releases.version} live · Windows .exe & Android .apk ready`
          : `GitHub Release ${releases.version} live (.exe ready · upload APK to ${releases.version} for direct link)`}
      </span>
      <a href={releases.releaseUrl} target="_blank" rel="noreferrer" class="inline-link">
        <span>All releases</span>
        <ArrowUpRight size={13} />
      </a>
    </div>

    <div class="slant-divider" aria-hidden="true">
      <span class="slant-bar primary"></span>
      <span class="slant-bar secondary"></span>
    </div>
  </section>

  <!-- =========================================================
       03 · OPEN SOURCE
       ========================================================= -->
  <section id="opensource" class="track-section" data-section-index="2" data-reveal-section>
    <div class="section-meta mono" data-reveal>
      <span class="eyebrow" aria-label="SIDE B · OPEN CODEBASE" data-scramble>SIDE B · OPEN CODEBASE</span>
      <span class="counter">03 / 05</span>
    </div>

    <div class="section-head" data-reveal>
      <h2>OPEN SOURCE.<br />ZERO BLACK BOX.</h2>
      <p class="section-sub">
        Licensed under <strong>GNU GPL-3.0-only</strong>. Every audio proxy, SQLite query, and UI
        component lives in the open — no ads, no analytics SDKs, no hidden paywalls.
      </p>
    </div>

    <div class="pill-facts" data-reveal>
      <span class="fact-chip">
        <ShieldCheck size={14} />
        <span>GPL-3.0-only License</span>
      </span>
      <span class="fact-chip">
        <Radio size={14} />
        <span>Localhost 127.0.0.1 Proxy</span>
      </span>
      <span class="fact-chip">
        <GitBranch size={14} />
        <span>Opt-in AI (Off by Default)</span>
      </span>
    </div>

    <div class="crate-explorer" data-reveal>
      <div class="crate-tabs" role="tablist" aria-label="Workspace crates">
        {#each WORKSPACE_CRATES as crate, idx (crate.name)}
          <button
            type="button"
            role="tab"
            id={`crate-tab-${idx}`}
            aria-controls={`crate-panel-${idx}`}
            aria-selected={selectedCrateIndex === idx}
            tabindex={selectedCrateIndex === idx ? 0 : -1}
            class="crate-tab mono"
            class:active={selectedCrateIndex === idx}
            onclick={() => selectCrate(idx)}
            onkeydown={(e) => handleCrateTabKeyDown(e, idx)}
          >
            <span>{crate.name}</span>
            <span class="crate-lang">{crate.lang}</span>
          </button>
        {/each}
      </div>
      <div
        class="crate-detail"
        role="tabpanel"
        id={`crate-panel-${selectedCrateIndex}`}
        aria-labelledby={`crate-tab-${selectedCrateIndex}`}
      >
        <p bind:this={crateRoleEl}>{WORKSPACE_CRATES[selectedCrateIndex].role}</p>
      </div>
    </div>

    <div class="clone-bar" data-reveal>
      <div class="clone-cmd mono">
        <Terminal size={14} />
        <span>{CLONE_CMD}</span>
      </div>
      <div class="clone-actions">
        <button
          type="button"
          class="copy-btn mono"
          aria-live="polite"
          onclick={copyCloneCommand}
        >
          {#if copyState === "copied"}
            <Check size={13} />
            <span>COPIED</span>
          {:else if copyState === "failed"}
            <Copy size={13} />
            <span>COPY FAILED</span>
          {:else}
            <Copy size={13} />
            <span>COPY</span>
          {/if}
        </button>
        <a class="btn-stage-primary small" href={GITHUB_REPO_URL} target="_blank" rel="noreferrer">
          <span>View Source</span>
          <ArrowUpRight size={14} />
        </a>
      </div>
    </div>

    <div class="slant-divider" aria-hidden="true">
      <span class="slant-bar primary"></span>
      <span class="slant-bar secondary"></span>
    </div>
  </section>

  <!-- =========================================================
       04 · HOW IT WORKS
       ========================================================= -->
  <section id="how-it-works" class="track-section" data-section-index="3" data-reveal-section>
    <div class="section-meta mono" data-reveal>
      <span class="eyebrow" aria-label="SIDE B · SIGNAL PIPELINE" data-scramble>SIDE B · SIGNAL PIPELINE</span>
      <span class="counter">04 / 05</span>
    </div>

    <div class="section-head" data-reveal>
      <h2>HOW THE SIGNAL FLOWS</h2>
      <p class="section-sub">
        Three clean stages from search query to native speaker output — cached locally so replays
        cost zero bandwidth.
      </p>
    </div>

    <div class="pipeline-wrap">
      <svg class="signal-trace-svg" viewBox="0 0 24 320" preserveAspectRatio="none" aria-hidden="true">
        <path class="signal-trace-bg" d="M 12 12 L 12 308" />
        <path class="signal-trace-path" d="M 12 12 L 12 308" />
      </svg>

      <div class="pipeline-list">
        {#each PIPELINE_STEPS as item (item.step)}
          <div class="pipeline-step" data-reveal>
            <div class="step-node mono">{item.step}</div>
            <div class="step-content">
              <div class="step-head">
                <h3>{item.title}</h3>
                <span class="step-spec mono">{item.spec}</span>
              </div>
              <p>{item.copy}</p>
            </div>
          </div>
        {/each}
      </div>
    </div>

    <div class="slant-divider" aria-hidden="true">
      <span class="slant-bar primary"></span>
      <span class="slant-bar secondary"></span>
    </div>
  </section>

  <!-- =========================================================
       05 · LINER NOTES / CREDITS
       ========================================================= -->
  <section id="credits" class="track-section credits-section" data-section-index="4" data-reveal-section>
    <div class="section-meta mono" data-reveal>
      <span class="eyebrow" aria-label="LINER NOTES · CREDITS" data-scramble>LINER NOTES · CREDITS</span>
      <span class="counter">05 / 05</span>
    </div>

    <div class="liner-card" data-reveal>
      <span class="liner-kicker mono">PRESSED, CODED &amp; DESIGNED BY</span>
      <h2 class="creator-name">GOKUL ANAND</h2>
      <p class="creator-note">
        Built with Rust, Tauri v2, Svelte 5, and a love for physical turntables. No corporate
        roadmap — just a fast, honest music player made to sound and feel right.
      </p>

      <div class="social-row">
        <a
          class="insta-pill"
          href="https://instagram.com/not_gallium"
          target="_blank"
          rel="noreferrer"
          onpointerenter={(e) => handleCardHover(e.currentTarget, true)}
          onpointerleave={(e) => handleCardHover(e.currentTarget, false)}
        >
          <span class="insta-icon">
            <Instagram size={18} />
          </span>
          <span class="insta-meta">
            <span class="insta-label mono">INSTAGRAM</span>
            <span class="insta-handle">@not_gallium</span>
          </span>
          <ArrowUpRight size={16} />
        </a>

        <a
          class="gh-pill"
          href={GITHUB_REPO_URL}
          target="_blank"
          rel="noreferrer"
          onpointerenter={(e) => handleCardHover(e.currentTarget, true)}
          onpointerleave={(e) => handleCardHover(e.currentTarget, false)}
        >
          <span class="insta-meta">
            <span class="insta-label mono">GITHUB REPOSITORY</span>
            <span class="insta-handle">GokulAnand14 / Tunify</span>
          </span>
          <ArrowUpRight size={16} />
        </a>
      </div>
    </div>

    <div class="credits-footer" data-reveal>
      <span class="mono footer-copy">TUNIFY · GNU GPL-3.0-ONLY · LOCAL-FIRST AUDIO</span>
      <button type="button" class="btn-stage-ghost" onclick={() => onSelectSection(0)}>
        <ArrowUp size={14} />
        <span>Rewind to Track 01</span>
      </button>
    </div>
  </section>
</div>

<style>
  .stage-root {
    position: relative;
    padding: 0 clamp(40px, 4.5vw, 84px) 0 clamp(24px, 3vw, 56px);
  }

  .stage-watermark {
    position: fixed;
    right: -18px;
    bottom: -8px;
    font-family: var(--font-display);
    font-weight: 700;
    font-size: clamp(110px, 14vw, 210px);
    line-height: 0.82;
    letter-spacing: -0.04em;
    color: var(--stage-watermark);
    pointer-events: none;
    user-select: none;
    z-index: 0;
  }

  .track-section {
    position: relative;
    z-index: 2;
    height: 100vh;
    min-height: 640px;
    display: flex;
    flex-direction: column;
    justify-content: center;
    gap: 20px;
    padding: 76px 0 56px;
    max-width: 670px;
  }

  /* Dual Parallel Slant Lines Separating Snapped Sections */
  .slant-divider {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 22px;
    display: flex;
    flex-direction: column;
    gap: 5px;
    pointer-events: none;
  }

  .slant-bar {
    display: block;
    height: 2px;
    transform-origin: left center;
  }

  .slant-bar.primary {
    width: 100%;
    background: var(--stage-border-strong);
    clip-path: polygon(10px 0, 100% 0, calc(100% - 10px) 100%, 0 100%);
  }

  .slant-bar.secondary {
    width: 38%;
    height: 2.5px;
    background: var(--accent);
    clip-path: polygon(8px 0, 100% 0, calc(100% - 8px) 100%, 0 100%);
  }

  .section-meta {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    padding-bottom: 10px;
    border-bottom: 1px solid var(--stage-border);
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.1em;
    color: var(--stage-muted);
  }

  .counter {
    color: var(--stage-highlight);
    font-weight: 700;
  }

  /* 01 · Hero */
  .hero-stack {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .hero-title {
    margin: 0;
    font-family: var(--font-display);
    font-size: clamp(72px, 8vw, 128px);
    font-weight: 700;
    line-height: 0.88;
    letter-spacing: -0.04em;
    color: var(--stage-text);
  }

  .hero-tagline {
    margin: 0;
    font-family: var(--font-display);
    font-size: clamp(21px, 2.1vw, 29px);
    font-weight: 600;
    letter-spacing: -0.02em;
    color: var(--stage-highlight);
  }

  .lead-copy {
    margin: 0;
    font-size: 15.5px;
    line-height: 1.6;
    color: var(--stage-muted);
    max-width: 56ch;
  }

  .eq-strip {
    display: flex;
    align-items: flex-end;
    gap: 5px;
    height: 32px;
    padding: 2px 0;
  }

  .eq-strip-bar {
    width: 4px;
    height: 100%;
    border-radius: 999px;
    background: var(--stage-border-strong);
    transform-origin: bottom center;
    transform: scaleY(0.32);
    transition: background-color 220ms ease;
  }

  .eq-strip-bar.boosted {
    background: var(--accent);
  }

  .cta-row {
    display: flex;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
    padding-top: 4px;
  }

  .btn-stage-primary {
    background: var(--stage-btn-bg);
    color: var(--stage-btn-text);
    font-weight: 600;
    font-size: 13.5px;
    padding: 12px 22px;
    border-radius: 999px;
    display: inline-flex;
    align-items: center;
    gap: 8px;
    box-shadow: 0 14px 30px rgba(0, 0, 0, 0.16);
    transition: transform 150ms ease, box-shadow 150ms ease;
  }

  .btn-stage-primary.small {
    padding: 9px 16px;
    font-size: 12.5px;
  }

  .btn-stage-primary:hover {
    transform: translateY(-2px);
    box-shadow: 0 18px 36px rgba(0, 0, 0, 0.22);
  }

  .btn-stage-ghost {
    border: 1px solid var(--stage-border-strong);
    color: var(--stage-text);
    font-weight: 600;
    font-size: 13.5px;
    padding: 11px 19px;
    border-radius: 999px;
    display: inline-flex;
    align-items: center;
    gap: 8px;
    transition: background-color 140ms ease, border-color 140ms ease;
  }

  .btn-stage-ghost:hover {
    background: var(--stage-card);
    border-color: var(--stage-text);
  }

  .scroll-cue {
    margin-left: auto;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 11px;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--stage-muted);
    padding: 8px 4px;
  }

  .scroll-cue:hover {
    color: var(--accent);
  }

  /* Section Headings */
  .section-head {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  h2 {
    margin: 0;
    font-family: var(--font-display);
    font-size: clamp(34px, 3.8vw, 54px);
    font-weight: 700;
    line-height: 0.96;
    letter-spacing: -0.035em;
    color: var(--stage-text);
  }

  .section-sub {
    margin: 0;
    font-size: 15px;
    line-height: 1.55;
    color: var(--stage-muted);
    max-width: 54ch;
  }

  /* 02 · Download Cards */
  .download-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 16px;
  }

  .pressing-card {
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    gap: 16px;
    padding: 20px;
    min-width: 0;
    max-width: 100%;
    border-radius: 14px;
    background: var(--stage-card);
    border: 1px solid var(--stage-border);
    backdrop-filter: blur(8px);
    transition: border-color 160ms ease, background-color 160ms ease;
  }

  .pressing-card:hover {
    background: var(--stage-card-hover);
    border-color: var(--accent);
  }

  .pressing-card.wide {
    grid-column: 1 / -1;
  }

  .pressing-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }

  .platform-badge {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    font-family: var(--font-mono);
    font-size: 11px;
    font-weight: 700;
    letter-spacing: 0.08em;
    color: var(--stage-text);
  }

  .ext-pill {
    font-size: 11px;
    font-weight: 700;
    padding: 3px 9px;
    border-radius: 999px;
    background: var(--accent);
    color: #ffffff;
  }

  .pressing-body h3 {
    margin: 0 0 6px;
    font-family: var(--font-display);
    font-size: 20px;
    font-weight: 700;
    letter-spacing: -0.02em;
  }

  .pressing-body p {
    margin: 0;
    font-size: 13.5px;
    line-height: 1.5;
    color: var(--stage-muted);
  }

  .pressing-body code {
    font-family: var(--font-mono);
    font-size: 12px;
    padding: 1px 5px;
    border-radius: 4px;
    background: var(--stage-bg-deep);
    color: var(--stage-text);
  }

  .pressing-foot {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding-top: 10px;
    border-top: 1px solid var(--stage-border);
  }

  .asset-meta {
    font-size: 11px;
    color: var(--stage-muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .dl-action {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    font-weight: 700;
    font-size: 13px;
    color: var(--stage-highlight);
  }

  .release-footnote {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    font-size: 11.5px;
    color: var(--stage-muted);
  }

  .inline-link {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-weight: 700;
    color: var(--stage-text);
    border-bottom: 1px solid var(--stage-border-strong);
    padding-bottom: 1px;
  }

  .inline-link:hover {
    color: var(--accent);
    border-color: var(--accent);
  }

  /* 03 · Open Source */
  .pill-facts {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .fact-chip {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    padding: 6px 12px;
    border-radius: 999px;
    background: var(--stage-card);
    border: 1px solid var(--stage-border);
    font-size: 12.5px;
    font-weight: 600;
  }

  .crate-explorer {
    border-radius: 14px;
    background: var(--stage-card);
    border: 1px solid var(--stage-border);
    overflow: hidden;
  }

  .crate-tabs {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    padding: 10px 12px;
    border-bottom: 1px solid var(--stage-border);
  }

  .crate-tab {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    padding: 5px 10px;
    border-radius: 8px;
    font-size: 11.5px;
    color: var(--stage-muted);
    border: 1px solid transparent;
    transition: background-color 140ms ease, color 140ms ease, border-color 140ms ease;
  }

  .crate-tab:hover {
    color: var(--stage-text);
    background: var(--stage-card-hover);
  }

  .crate-tab.active {
    background: var(--stage-btn-bg);
    color: var(--stage-btn-text);
    font-weight: 600;
  }

  .crate-lang {
    font-size: 10px;
    opacity: 0.7;
  }

  .crate-detail {
    padding: 14px 18px;
    min-height: 62px;
    display: flex;
    align-items: center;
  }

  .crate-detail p {
    margin: 0;
    font-size: 13.5px;
    line-height: 1.5;
    color: var(--stage-text);
  }

  .clone-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    min-width: 0;
    max-width: 100%;
    padding: 9px 11px 9px 15px;
    border-radius: 12px;
    background: #121316;
    color: #f2efe9;
    border: 1px solid rgba(255, 255, 255, 0.12);
  }

  .clone-cmd {
    display: flex;
    align-items: center;
    gap: 9px;
    min-width: 0;
    flex: 1;
    font-size: 12px;
    overflow: hidden;
    color: rgba(242, 239, 233, 0.9);
  }

  .clone-cmd span {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .clone-actions {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-shrink: 0;
  }

  .copy-btn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 7px 11px;
    border-radius: 999px;
    font-size: 11px;
    font-weight: 600;
    color: #f2efe9;
    background: rgba(255, 255, 255, 0.08);
    border: 1px solid rgba(255, 255, 255, 0.14);
  }

  .copy-btn:hover {
    background: rgba(255, 255, 255, 0.16);
  }

  /* 04 · How It Works */
  .pipeline-wrap {
    position: relative;
    display: grid;
    grid-template-columns: 24px 1fr;
    gap: 16px;
    align-items: stretch;
  }

  .signal-trace-svg {
    width: 24px;
    height: 100%;
  }

  .signal-trace-bg {
    fill: none;
    stroke: var(--stage-border);
    stroke-width: 2;
  }

  .signal-trace-path {
    fill: none;
    stroke: var(--accent);
    stroke-width: 2.5;
    stroke-linecap: round;
  }

  .pipeline-list {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .pipeline-step {
    display: flex;
    align-items: flex-start;
    gap: 14px;
    padding: 15px 18px;
    border-radius: 14px;
    background: var(--stage-card);
    border: 1px solid var(--stage-border);
  }

  .step-node {
    flex-shrink: 0;
    width: 32px;
    height: 32px;
    border-radius: 50%;
    background: var(--accent);
    color: #ffffff;
    display: grid;
    place-items: center;
    font-size: 11.5px;
    font-weight: 700;
  }

  .step-content {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
  }

  .step-head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
  }

  .step-head h3 {
    margin: 0;
    font-family: var(--font-display);
    font-size: 18px;
    font-weight: 700;
    letter-spacing: -0.02em;
  }

  .step-spec {
    font-size: 11px;
    color: var(--stage-highlight);
    font-weight: 600;
  }

  .step-content p {
    margin: 0;
    font-size: 13px;
    line-height: 1.5;
    color: var(--stage-muted);
  }

  /* 05 · Liner Notes / Credits */
  .liner-card {
    padding: 26px;
    border-radius: 16px;
    background: var(--stage-card);
    border: 1px solid var(--stage-border);
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .liner-kicker {
    font-size: 11px;
    font-weight: 700;
    letter-spacing: 0.12em;
    color: var(--stage-highlight);
  }

  .creator-name {
    font-size: clamp(38px, 4.1vw, 58px);
  }

  .creator-note {
    margin: 0;
    font-size: 14.5px;
    line-height: 1.55;
    color: var(--stage-muted);
    max-width: 52ch;
  }

  .social-row {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 12px;
    margin-top: 4px;
  }

  .insta-pill,
  .gh-pill {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 13px 15px;
    border-radius: 12px;
    background: #121316;
    color: #f2efe9;
    border: 1px solid rgba(255, 255, 255, 0.12);
    transition: border-color 150ms ease;
  }

  .insta-pill:hover,
  .gh-pill:hover {
    border-color: var(--accent);
  }

  .insta-icon {
    width: 36px;
    height: 36px;
    border-radius: 10px;
    background: linear-gradient(135deg, #eb3223, #f59e0b);
    color: #ffffff;
    display: grid;
    place-items: center;
    flex-shrink: 0;
  }

  .insta-meta {
    display: flex;
    flex-direction: column;
    min-width: 0;
    flex: 1;
  }

  .insta-label {
    font-size: 9.5px;
    letter-spacing: 0.1em;
    color: rgba(242, 239, 233, 0.6);
  }

  .insta-handle {
    font-family: var(--font-display);
    font-size: 15.5px;
    font-weight: 700;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .credits-footer {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 14px;
    padding-top: 4px;
  }

  .footer-copy {
    font-size: 11px;
    letter-spacing: 0.08em;
    color: var(--stage-muted);
  }

  @media (max-width: 900px) {
    .stage-root {
      padding: 0 18px calc(204px + env(safe-area-inset-bottom));
      width: 100%;
      max-width: 100%;
      overflow-x: clip;
    }

    .stage-watermark {
      font-size: clamp(64px, 20vw, 112px);
      bottom: 138px;
      right: -4px;
    }

    .track-section {
      height: auto;
      min-height: auto;
      padding: 56px 0 46px;
      gap: 16px;
      max-width: 100%;
      scroll-margin-top: 60px;
    }

    #intro.track-section {
      min-height: calc(100svh - 148px);
      padding: 78px 0 44px;
    }

    .slant-divider {
      bottom: 14px;
    }

    .hero-title {
      font-size: clamp(54px, 15vw, 84px);
    }

    .hero-tagline {
      font-size: clamp(19px, 5vw, 24px);
    }

    .lead-copy {
      font-size: 14.5px;
    }

    .eq-strip {
      gap: 4px;
      height: 26px;
    }

    .cta-row {
      gap: 10px;
    }

    .btn-stage-primary,
    .btn-stage-ghost {
      padding: 10px 18px;
      font-size: 13px;
    }

    .scroll-cue {
      display: none;
    }

    h2 {
      font-size: clamp(30px, 8.5vw, 42px);
    }

    .section-sub {
      font-size: 14px;
    }

    .download-grid,
    .social-row {
      grid-template-columns: minmax(0, 1fr);
      gap: 12px;
    }

    .pressing-card {
      padding: 16px;
      gap: 12px;
    }

    .release-footnote {
      flex-direction: column;
      align-items: flex-start;
      gap: 6px;
    }

    .clone-bar {
      flex-direction: column;
      align-items: stretch;
      padding: 10px 12px;
      gap: 10px;
    }

    .clone-actions {
      justify-content: space-between;
    }

    .pipeline-wrap {
      grid-template-columns: 18px minmax(0, 1fr);
      gap: 12px;
    }

    .signal-trace-svg {
      width: 18px;
    }

    .pipeline-step {
      padding: 14px;
      gap: 12px;
    }

    .liner-card {
      padding: 18px;
    }

    .credits-footer {
      flex-direction: column;
      align-items: flex-start;
      gap: 12px;
    }
  }
</style>
