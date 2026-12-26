<script lang="ts">
  import { onMount } from "svelte";
  import { animate, createAnimatable, createTimeline, createTimer, spring, stagger } from "animejs";
  import { TRACK_SECTIONS } from "../sections";

  interface Props {
    scrollProgress: number; // 0..1 across page
    activeIndex: number;
    isSpinning: boolean;
    onToggleSpin: () => void;
    onSelectSection: (index: number) => void;
  }

  let { scrollProgress, activeIndex, isSpinning, onToggleSpin, onSelectSection }: Props = $props();

  let deckEl = $state<HTMLElement | null>(null);
  let platterEl = $state<HTMLButtonElement | null>(null);
  let labelEl = $state<HTMLDivElement | null>(null);
  let tonearmEl = $state<HTMLDivElement | null>(null);
  let sheenEl = $state<HTMLDivElement | null>(null);

  // Arc geometry in SVG viewBox 0 0 600 600 (center 300,300, radius 276)
  const CX = 300;
  const CY = 300;
  const ARC_R = 276;
  const START_DEG = -54;
  const END_DEG = 54;
  const TOTAL_TICKS = 48;

  // Per-section custom vinyl pressing art & label palette
  const PRESSINGS = [
    {
      ring: "#eb3223",
      face: "#f2efe9",
      ink: "#141518",
      accent: "#eb3223",
      rimText: "TUNIFY · LOCAL-FIRST AUDIO DECK · 33⅓ RPM · STEREO ·",
      side: "SIDE A · 01",
      title: "TUNIFY",
      sub: "48KHZ · LOSSLESS",
      waxTint: "rgba(235, 50, 35, 0.14)",
    },
    {
      ring: "#181a1f",
      face: "#eb3223",
      ink: "#ffffff",
      accent: "#f2efe9",
      rimText: "MASTER PRESSING · WINDOWS .EXE · ANDROID .APK · V1.5.0 BETA ·",
      side: "SIDE A · 02",
      title: "PRESSINGS",
      sub: "TNF-150 // EXE + APK + WEB",
      waxTint: "rgba(242, 239, 233, 0.13)",
    },
    {
      ring: "#242730",
      face: "#121316",
      ink: "#f2efe9",
      accent: "#eb3223",
      rimText: "GNU GPL-3.0-ONLY · ZERO TELEMETRY · OPEN SOURCE ARCHIVE ·",
      side: "SIDE B · 03",
      title: "GPL-3.0",
      sub: "RUST + SVELTE 5",
      waxTint: "rgba(235, 50, 35, 0.18)",
    },
    {
      ring: "#eb3223",
      face: "#16181e",
      ink: "#f2efe9",
      accent: "#eb3223",
      rimText: "RUSTYPIPE · 127.0.0.1 RANGE PROXY · SYMPHONIA + RODIO ·",
      side: "SIDE B · 04",
      title: "SIGNAL",
      sub: "RESOLVE -> CACHE -> PLAY",
      waxTint: "rgba(56, 189, 248, 0.12)",
    },
    {
      ring: "#d9b978",
      face: "#e5dec9",
      ink: "#141518",
      accent: "#eb3223",
      rimText: "PRESSED & MASTERED BY GOKUL ANAND · @NOT_GALLIUM ·",
      side: "LINER · 05",
      title: "GOKUL",
      sub: "IG // @NOT_GALLIUM",
      waxTint: "rgba(217, 185, 120, 0.18)",
    },
  ];

  // Concentric LP track bands on the vinyl surface (viewBox 0 0 600 600)
  const LP_GROOVE_RINGS = [
    { r: 282, w: 1.5, op: 0.12 },
    { r: 266, w: 0.7, op: 0.06 },
    { r: 252, w: 0.7, op: 0.05 },
    { r: 238, w: 2.0, op: 0.18 }, // Track 1 -> 2 land gap
    { r: 222, w: 0.7, op: 0.06 },
    { r: 204, w: 2.0, op: 0.18 }, // Track 2 -> 3 land gap
    { r: 188, w: 0.7, op: 0.06 },
    { r: 170, w: 2.0, op: 0.18 }, // Track 3 -> 4 land gap
    { r: 154, w: 0.7, op: 0.06 },
    { r: 138, w: 2.2, op: 0.2 }, // Track 4 -> 5 / run-out gap
    { r: 124, w: 0.8, op: 0.09 },
  ];

  function polarPoint(radius: number, deg: number) {
    const rad = (deg * Math.PI) / 180;
    return {
      x: CX + radius * Math.cos(rad),
      y: CY + radius * Math.sin(rad),
    };
  }

  function describeArc(radius: number, startDeg: number, endDeg: number) {
    const start = polarPoint(radius, startDeg);
    const end = polarPoint(radius, endDeg);
    const largeArc = endDeg - startDeg <= 180 ? "0" : "1";
    return `M ${start.x.toFixed(2)} ${start.y.toFixed(2)} A ${radius} ${radius} 0 ${largeArc} 1 ${end.x.toFixed(2)} ${end.y.toFixed(2)}`;
  }

  const FULL_ARC_PATH = describeArc(ARC_R, START_DEG, END_DEG);
  const ARC_LENGTH = (ARC_R * Math.PI * (END_DEG - START_DEG)) / 180;

  const TICKS = Array.from({ length: TOTAL_TICKS + 1 }, (_, idx) => {
    const ratio = idx / TOTAL_TICKS;
    const deg = START_DEG + ratio * (END_DEG - START_DEG);
    const isMajor = idx % 12 === 0;
    const inner = polarPoint(ARC_R - (isMajor ? 13 : 8), deg);
    const outer = polarPoint(ARC_R - 2, deg);
    return { idx, ratio, deg, isMajor, inner, outer };
  });

  const CHAPTER_PIPS = TRACK_SECTIONS.map((sec, i) => {
    const ratio = i / (TRACK_SECTIONS.length - 1);
    const deg = START_DEG + ratio * (END_DEG - START_DEG);
    const pt = polarPoint(ARC_R + 15, deg);
    return { ...sec, ratio, deg, x: pt.x, y: pt.y };
  });

  let pressing = $derived(PRESSINGS[activeIndex] ?? PRESSINGS[0]);
  let clampedProgress = $derived(Math.min(Math.max(scrollProgress, 0), 1));
  let activeDotDeg = $derived(START_DEG + clampedProgress * (END_DEG - START_DEG));
  let dotPoint = $derived(polarPoint(ARC_R, activeDotDeg));
  let arcDashOffset = $derived(ARC_LENGTH * (1 - clampedProgress));

  // Pure 2D flat Z-axis rotation driven by Anime.js
  let ambientSpinDeg = 0;
  let scrollDrivenDeg = 0;
  let reducedMotion = false;
  let mounted = false;
  let prevSectionIdx = -1;

  const animState = {
    scrollDeg: 0,
    armDeg: -22,
  };

  let stateAnimatable: ReturnType<typeof createAnimatable> | null = null;
  let ambientTimer: ReturnType<typeof createTimer> | null = null;
  let lastAmbientMs = 0;
  let docHidden = false;

  function syncAmbientTimerState() {
    if (!ambientTimer) return;
    if (isSpinning && !reducedMotion && !docHidden) {
      lastAmbientMs = performance.now();
      ambientTimer.play();
    } else {
      ambientTimer.pause();
    }
  }

  function syncTransforms() {
    if (!platterEl || !tonearmEl || !sheenEl) return;
    const totalSpin = animState.scrollDeg + ambientSpinDeg;
    platterEl.style.transform = `rotate(${totalSpin.toFixed(2)}deg)`;
    sheenEl.style.transform = `rotate(${(32 + totalSpin * 0.14).toFixed(2)}deg)`;
    tonearmEl.style.transform = `rotate(${animState.armDeg.toFixed(2)}deg)`;
  }

  $effect(() => {
    const targetScrollDeg = reducedMotion ? 0 : clampedProgress * 720;
    const targetArmDeg = 4 + clampedProgress * 15;
    scrollDrivenDeg = targetScrollDeg;

    if (!mounted || !stateAnimatable) {
      animState.scrollDeg = targetScrollDeg;
      animState.armDeg = targetArmDeg;
      syncTransforms();
      return;
    }

    (stateAnimatable as unknown as Record<string, (v: number) => void>).scrollDeg(scrollDrivenDeg);
    (stateAnimatable as unknown as Record<string, (v: number) => void>).armDeg(targetArmDeg);
  });

  $effect(() => {
    void isSpinning;
    syncAmbientTimerState();
  });

  // Subtle physical label pulse when switching between sections 01..05
  $effect(() => {
    const idx = activeIndex;
    if (!mounted || reducedMotion || !labelEl || idx === prevSectionIdx) {
      prevSectionIdx = idx;
      return;
    }
    prevSectionIdx = idx;
    animate(labelEl, {
      scale: [0.94, 1],
      duration: 460,
      ease: spring({ stiffness: 260, damping: 18 }),
    });
  });

  function handleDiscClick() {
    if (platterEl && !reducedMotion) {
      animate(platterEl, {
        scale: [0.985, 1],
        duration: 420,
        ease: spring({ stiffness: 260, damping: 18 }),
      });
    }
    onToggleSpin();
  }

  onMount(() => {
    const mq = window.matchMedia("(prefers-reduced-motion: reduce)");
    reducedMotion = mq.matches;
    docHidden = document.hidden;
    const onMq = (e: MediaQueryListEvent) => {
      reducedMotion = e.matches;
      syncAmbientTimerState();
    };
    const onVisibilityChange = () => {
      docHidden = document.hidden;
      syncAmbientTimerState();
    };
    mq.addEventListener("change", onMq);
    document.addEventListener("visibilitychange", onVisibilityChange);

    stateAnimatable = createAnimatable(animState, {
      scrollDeg: { duration: 420, ease: "out(3)" },
      armDeg: { duration: 560, ease: "out(3)" },
      onUpdate: syncTransforms,
    });

    if (!reducedMotion && deckEl) {
      const platterFrame = deckEl.querySelector<HTMLElement>(".platter-frame");
      const tl = createTimeline({ defaults: { ease: "out(3)" } });
      if (platterFrame) {
        tl.add(platterFrame, {
          scale: [0.9, 1],
          opacity: [0, 1],
          duration: 820,
        });
      }
      tl.add(
        deckEl.querySelectorAll(".dial-tick"),
        {
          opacity: [0, 1],
          duration: 360,
          delay: stagger(9),
        },
        platterFrame ? "-=520" : 0,
      ).add(
        animState,
        {
          armDeg: [-22, 4 + clampedProgress * 15],
          duration: 780,
          ease: spring({ stiffness: 110, damping: 15 }),
          onUpdate: syncTransforms,
        },
        "-=440",
      );
    }

    lastAmbientMs = performance.now();
    ambientTimer = createTimer({
      loop: true,
      autoplay: false,
      onUpdate: () => {
        const now = performance.now();
        const dt = Math.min((now - lastAmbientMs) / 1000, 0.05);
        lastAmbientMs = now;
        if (isSpinning && !reducedMotion && !docHidden) {
          ambientSpinDeg = (ambientSpinDeg + 34 * dt) % 36000;
          syncTransforms();
        }
      },
    });
    syncAmbientTimerState();

    mounted = true;
    prevSectionIdx = activeIndex;
    syncTransforms();

    return () => {
      mq.removeEventListener("change", onMq);
      document.removeEventListener("visibilitychange", onVisibilityChange);
      stateAnimatable?.revert();
      ambientTimer?.pause();
    };
  });
</script>

<aside class="turntable-pane" bind:this={deckEl} aria-label="Interactive Tunify turntable">
  <!-- Signature Tunify Diagonal Chassis Seam + Parallel Accent Slant -->
  <div class="chassis-wedge" aria-hidden="true"></div>
  <div class="chassis-slant-line" aria-hidden="true"></div>

  <div class="platter-frame">
    <div
      class="vinyl-aura"
      class:active={isSpinning}
      style={`--wax-tint: ${pressing.waxTint};`}
      aria-hidden="true"
    ></div>

    <div class="platter-stage">
      <button
        type="button"
        class="vinyl-platter"
        bind:this={platterEl}
        onclick={handleDiscClick}
        aria-label={isSpinning ? "Pause turntable ambient spin" : "Spin turntable"}
      >
        <!-- Layered High-Definition Vinyl Surface + Track Bands -->
        <div class="vinyl-grooves"></div>
        <svg class="vinyl-bands-svg" viewBox="0 0 600 600" aria-hidden="true">
          <defs>
            <radialGradient id="deadWaxGrad" cx="50%" cy="50%" r="50%">
              <stop offset="32%" stop-color="#0a0b0e" stop-opacity="0.95" />
              <stop offset="46%" stop-color="#171920" stop-opacity="0.35" />
              <stop offset="100%" stop-color="#050608" stop-opacity="0" />
            </radialGradient>
          </defs>
          <circle cx="300" cy="300" r="292" fill="none" stroke="rgba(255,255,255,0.08)" stroke-width="1.5" />
          <circle cx="300" cy="300" r="287" fill="none" stroke={pressing.waxTint} stroke-width="5" />
          <circle cx="300" cy="300" r="150" fill="url(#deadWaxGrad)" />
          {#each LP_GROOVE_RINGS as ring (ring.r)}
            <circle
              cx="300"
              cy="300"
              r={ring.r}
              fill="none"
              stroke="rgba(255, 255, 255, 1)"
              stroke-opacity={ring.op}
              stroke-width={ring.w}
            />
          {/each}
        </svg>

        <!-- Custom Per-Section Center Record Pressing Label -->
        <div
          class="vinyl-label"
          bind:this={labelEl}
          style={`background:${pressing.ring};`}
        >
          <div
            class="label-face"
            style={`background:${pressing.face}; color:${pressing.ink}; --lbl-accent:${pressing.accent};`}
          >
            <!-- Curved Circular Label Rim Text -->
            <svg class="label-rim-svg" viewBox="0 0 220 220" aria-hidden="true">
              <defs>
                <path
                  id="labelRimPath"
                  d="M 110, 110 m -92, 0 a 92,92 0 1,1 184,0 a 92,92 0 1,1 -184,0"
                />
              </defs>
              <circle
                cx="110"
                cy="110"
                r="102"
                fill="none"
                stroke={pressing.ink}
                stroke-opacity="0.18"
                stroke-width="1"
              />
              <circle
                cx="110"
                cy="110"
                r="76"
                fill="none"
                stroke={pressing.accent}
                stroke-opacity="0.4"
                stroke-width="1"
                stroke-dasharray={activeIndex === 3 ? "4 3" : undefined}
              />
              <text
                class="rim-svg-text mono"
                fill={pressing.ink}
                fill-opacity="0.68"
              >
                <textPath href="#labelRimPath" startOffset="2%">
                  {pressing.rimText}
                </textPath>
              </text>
            </svg>

            <!-- Custom Center Artwork Per Section (top & bottom around spindle) -->
            <div class="label-art">
              <div class="label-top-slot">
                {#if activeIndex === 0}
                  <div class="eq-bars" class:active={isSpinning} aria-hidden="true">
                    <span></span><span></span><span></span><span></span><span></span>
                  </div>
                {:else if activeIndex === 1}
                  <div class="pressing-stamp mono" style={`border-color:${pressing.accent}; color:${pressing.accent};`}>
                    <span>EXE</span>
                    <span class="stamp-slash">//</span>
                    <span>APK</span>
                  </div>
                {:else if activeIndex === 2}
                  <div class="gpl-emblem mono" style={`border-color:${pressing.accent};`}>
                    <span>OPEN</span>
                    <span style={`color:${pressing.accent};`}>SRC</span>
                  </div>
                {:else if activeIndex === 3}
                  <div class="radar-emblem" aria-hidden="true">
                    <span class="radar-ring r1" style={`border-color:${pressing.accent};`}></span>
                    <span class="radar-ring r2" style={`border-color:${pressing.accent};`}></span>
                    <span class="radar-core" style={`background:${pressing.accent};`}></span>
                  </div>
                {:else}
                  <div class="liner-monogram" style={`color:${pressing.accent};`}>
                    <span>GA</span>
                  </div>
                {/if}
              </div>

              <div class="label-bottom-slot">
                <span class="label-side mono" style={`color:${pressing.accent};`}>{pressing.side}</span>
                <span class="label-title">{pressing.title}</span>
                <span class="label-sub mono">{pressing.sub}</span>
              </div>
            </div>
          </div>

          <div class="spindle-collar">
            <div class="spindle"></div>
          </div>
        </div>
      </button>

      <!-- Dual-pass Studio Anisotropic Sheen -->
      <div class="vinyl-sheen" bind:this={sheenEl} aria-hidden="true"></div>

      <!-- Outer Telemetry Dial + Crimson Progress Arc + Chapter Pips -->
      <svg class="dial-svg" viewBox="0 0 600 600" aria-hidden="false">
        <g class="dial-ticks">
          {#each TICKS as tick (tick.idx)}
            <line
              class="dial-tick"
              class:major={tick.isMajor}
              class:lit={tick.ratio <= clampedProgress + 0.005}
              x1={tick.inner.x}
              y1={tick.inner.y}
              x2={tick.outer.x}
              y2={tick.outer.y}
            />
          {/each}
        </g>

        <path class="arc-track" d={FULL_ARC_PATH} />
        <path
          class="arc-active"
          d={FULL_ARC_PATH}
          stroke-dasharray={ARC_LENGTH}
          stroke-dashoffset={arcDashOffset}
        />

        <!-- Active Glowing Indicator Dot -->
        <circle class="arc-dot-halo" cx={dotPoint.x} cy={dotPoint.y} r="9" />
        <circle class="arc-dot" cx={dotPoint.x} cy={dotPoint.y} r="4.5" />

        <!-- Clickable Chapter Pips along the perimeter -->
        {#each CHAPTER_PIPS as pip (pip.id)}
          <g
            class="chapter-pip"
            class:active={activeIndex === pip.index}
            role="button"
            tabindex="0"
            aria-label={`Jump to ${pip.code} ${pip.navLabel}`}
            onclick={() => onSelectSection(pip.index)}
            onkeydown={(e) => {
              if (e.key === "Enter" || e.key === " ") {
                e.preventDefault();
                onSelectSection(pip.index);
              }
            }}
          >
            <circle cx={pip.x} cy={pip.y} r="14" class="pip-hit" />
            <text x={pip.x + 8} y={pip.y + 4} class="pip-label mono">
              {pip.code}
            </text>
          </g>
        {/each}
      </svg>

      <!-- Articulated Metallic Tonearm -->
      <div class="tonearm" bind:this={tonearmEl} aria-hidden="true">
        <div class="arm-pivot-base"></div>
        <div class="arm-pivot"></div>
        <div class="arm-counterweight"></div>
        <div class="arm-rod"></div>
        <div class="arm-headshell">
          <span class="stylus-led" class:lit={isSpinning || clampedProgress > 0.01}></span>
        </div>
      </div>
    </div>
  </div>
</aside>

<style>
  .turntable-pane {
    position: sticky;
    top: 0;
    height: 100vh;
    width: 100%;
    overflow: hidden;
    display: flex;
    align-items: center;
    justify-content: flex-start;
    user-select: none;
  }

  .chassis-wedge {
    position: absolute;
    inset: 0;
    background: var(--deck-bg);
    clip-path: polygon(0 0, 50% 0, 24% 100%, 0 100%);
    z-index: 1;
    pointer-events: none;
  }

  .chassis-slant-line {
    position: absolute;
    inset: 0;
    background: var(--accent);
    opacity: 0.45;
    clip-path: polygon(51.4% 0, 51.9% 0, 25.9% 100%, 25.4% 100%);
    z-index: 2;
    pointer-events: none;
  }

  .platter-frame {
    position: relative;
    z-index: 4;
    width: clamp(680px, 56vw, 880px);
    height: clamp(680px, 56vw, 880px);
    margin-left: clamp(-390px, -24vw, -260px);
    flex-shrink: 0;
  }

  .vinyl-aura {
    position: absolute;
    inset: -26px;
    border-radius: 50%;
    background: radial-gradient(circle, var(--wax-tint, rgba(235, 50, 35, 0.2)) 0%, transparent 66%);
    filter: blur(42px);
    opacity: 0.72;
    transition: opacity 420ms ease, transform 420ms ease, background 420ms ease;
    pointer-events: none;
  }

  .vinyl-aura.active {
    opacity: 1;
    transform: scale(1.03);
  }

  .platter-stage {
    position: relative;
    width: 100%;
    height: 100%;
  }

  .vinyl-platter {
    position: relative;
    width: 100%;
    height: 100%;
    border-radius: 50%;
    background:
      radial-gradient(
        circle at center,
        #0f1014 0%,
        #07080b 44%,
        #12141a 56%,
        #090a0d 76%,
        #171920 96%,
        #090a0d 100%
      );
    box-shadow:
      0 38px 88px rgba(0, 0, 0, 0.65),
      0 0 0 12px rgba(0, 0, 0, 0.28),
      inset 0 0 0 2px rgba(255, 255, 255, 0.09);
    display: grid;
    place-items: center;
    cursor: pointer;
    will-change: transform;
    outline: none;
  }

  .vinyl-platter:focus {
    outline: none;
  }

  .vinyl-grooves {
    position: absolute;
    inset: 16px;
    border-radius: 50%;
    background:
      conic-gradient(
        from 12deg,
        rgba(255, 255, 255, 0.065) 0deg 18deg,
        transparent 48deg 178deg,
        rgba(255, 255, 255, 0.05) 196deg 218deg,
        transparent 252deg 360deg
      ),
      repeating-radial-gradient(
        circle at center,
        rgba(255, 255, 255, 0.048) 0px,
        rgba(255, 255, 255, 0.048) 0.8px,
        rgba(0, 0, 0, 0.35) 1.4px,
        transparent 3.6px
      );
    pointer-events: none;
  }

  .vinyl-bands-svg {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    pointer-events: none;
  }

  .vinyl-sheen {
    position: absolute;
    inset: 0;
    border-radius: 50%;
    background: conic-gradient(
      from 0deg,
      rgba(255, 255, 255, 0.19) 0deg 20deg,
      rgba(255, 255, 255, 0.04) 24deg 36deg,
      transparent 58deg 182deg,
      rgba(255, 255, 255, 0.14) 200deg 224deg,
      rgba(255, 255, 255, 0.03) 228deg 244deg,
      transparent 266deg 360deg
    );
    pointer-events: none;
    z-index: 3;
    mix-blend-mode: screen;
  }

  /* Custom Center Pressing Label */
  .vinyl-label {
    position: relative;
    z-index: 2;
    width: 39%;
    height: 39%;
    border-radius: 50%;
    padding: 13px;
    box-shadow:
      0 0 0 10px #0a0b0e,
      inset 0 0 0 2px rgba(255, 255, 255, 0.2),
      0 18px 40px rgba(0, 0, 0, 0.62);
    display: grid;
    place-items: center;
    transition: background-color 320ms ease;
  }

  .label-face {
    position: relative;
    width: 100%;
    height: 100%;
    border-radius: 50%;
    display: grid;
    place-items: center;
    overflow: hidden;
    box-shadow: inset 0 0 0 1.5px rgba(0, 0, 0, 0.14);
    transition: background-color 320ms ease, color 320ms ease;
  }

  .label-rim-svg {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    pointer-events: none;
  }

  .rim-svg-text {
    font-size: 7.4px;
    font-weight: 700;
    letter-spacing: 0.17em;
  }

  .label-art {
    position: relative;
    z-index: 2;
    width: 100%;
    height: 76%;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: space-between;
    text-align: center;
    padding: 8px 20px;
  }

  .label-top-slot {
    height: 36%;
    display: flex;
    align-items: center;
    justify-content: center;
  }

  .label-bottom-slot {
    height: 44%;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: flex-start;
    gap: 2px;
  }

  .eq-bars {
    display: flex;
    align-items: flex-end;
    gap: 3px;
    height: 16px;
  }

  .eq-bars span {
    width: 3px;
    border-radius: 2px;
    background: var(--lbl-accent);
    height: 6px;
  }

  .eq-bars span:nth-child(2) { height: 14px; }
  .eq-bars span:nth-child(3) { height: 9px; }
  .eq-bars span:nth-child(4) { height: 16px; }
  .eq-bars span:nth-child(5) { height: 11px; }

  .eq-bars.active span {
    animation: eq-bounce 0.85s ease-in-out infinite alternate;
  }
  .eq-bars.active span:nth-child(2) { animation-delay: 0.14s; }
  .eq-bars.active span:nth-child(3) { animation-delay: 0.28s; }
  .eq-bars.active span:nth-child(4) { animation-delay: 0.42s; }
  .eq-bars.active span:nth-child(5) { animation-delay: 0.56s; }

  @keyframes eq-bounce {
    from { transform: scaleY(0.38); }
    to { transform: scaleY(1.05); }
  }

  .pressing-stamp {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 3px 9px;
    border: 1.5px solid;
    border-radius: 999px;
    font-size: 9.5px;
    font-weight: 700;
    letter-spacing: 0.1em;
  }

  .stamp-slash { opacity: 0.6; }

  .gpl-emblem {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 3px 9px;
    border: 1px dashed;
    border-radius: 6px;
    font-size: 9.5px;
    font-weight: 700;
    letter-spacing: 0.12em;
  }

  .radar-emblem {
    position: relative;
    width: 24px;
    height: 24px;
    display: grid;
    place-items: center;
  }

  .radar-ring {
    position: absolute;
    border-radius: 50%;
    border: 1.25px solid;
    opacity: 0.65;
  }

  .radar-ring.r1 { width: 24px; height: 24px; }
  .radar-ring.r2 { width: 15px; height: 15px; }

  .radar-core {
    width: 6px;
    height: 6px;
    border-radius: 50%;
  }

  .liner-monogram {
    font-family: var(--font-display);
    font-size: 16px;
    font-weight: 700;
    letter-spacing: 0.08em;
  }

  .label-side {
    font-size: 10px;
    font-weight: 700;
    letter-spacing: 0.14em;
  }

  .label-title {
    font-family: var(--font-display);
    font-size: clamp(16px, 1.4vw, 22px);
    font-weight: 700;
    letter-spacing: 0.04em;
    line-height: 1.05;
  }

  .label-sub {
    font-size: 8.5px;
    letter-spacing: 0.12em;
    opacity: 0.72;
  }

  .spindle-collar {
    position: absolute;
    width: 34px;
    height: 34px;
    border-radius: 50%;
    background: radial-gradient(circle at 35% 35%, rgba(255, 255, 255, 0.22), rgba(0, 0, 0, 0.55));
    display: grid;
    place-items: center;
    z-index: 4;
    box-shadow: 0 2px 8px rgba(0, 0, 0, 0.45);
  }

  .spindle {
    width: 20px;
    height: 20px;
    border-radius: 50%;
    background: radial-gradient(circle at 35% 30%, #e5e7eb, #4b5563 45%, #111216 80%);
    border: 2px solid rgba(255, 255, 255, 0.5);
    box-shadow: inset 0 2px 4px rgba(0, 0, 0, 0.55);
  }

  /* Outer SVG Arc & Radial Ticks */
  .dial-svg {
    position: absolute;
    inset: -9.5%;
    width: 119%;
    height: 119%;
    overflow: visible;
    pointer-events: none;
    z-index: 5;
  }

  .dial-tick {
    stroke: var(--stage-tick);
    stroke-width: 1.25;
    stroke-linecap: round;
    transition: stroke 180ms ease;
  }

  .dial-tick.major {
    stroke-width: 2;
  }

  .dial-tick.lit {
    stroke: var(--accent);
  }

  .arc-track {
    fill: none;
    stroke: var(--stage-border);
    stroke-width: 1.5;
    stroke-linecap: round;
  }

  .arc-active {
    fill: none;
    stroke: var(--accent);
    stroke-width: 2.4;
    stroke-linecap: round;
    filter: drop-shadow(0 0 6px rgba(235, 50, 35, 0.45));
  }

  .arc-dot-halo {
    fill: var(--accent);
    opacity: 0.24;
  }

  .arc-dot {
    fill: var(--accent);
    stroke: var(--stage-bg);
    stroke-width: 2;
  }

  .chapter-pip {
    pointer-events: auto;
    cursor: pointer;
    outline: none;
  }

  .chapter-pip:focus-visible {
    outline: none;
  }

  .chapter-pip:focus-visible .pip-hit {
    stroke: var(--accent);
    stroke-width: 2;
  }

  .chapter-pip:focus-visible .pip-label {
    fill: var(--accent);
    font-weight: 700;
    text-decoration: underline;
  }

  .pip-hit {
    fill: transparent;
  }

  .pip-label {
    font-size: 11px;
    font-weight: 600;
    fill: var(--stage-muted);
    transition: fill 160ms ease;
  }

  .chapter-pip:hover .pip-label,
  .chapter-pip.active .pip-label {
    fill: var(--accent);
    font-weight: 700;
  }

  /* Articulated Metallic Tonearm */
  .tonearm {
    position: absolute;
    top: 12px;
    right: 48px;
    width: 124px;
    height: 390px;
    transform-origin: 72px 44px;
    pointer-events: none;
    z-index: 9;
    will-change: transform;
  }

  .arm-pivot-base {
    position: absolute;
    top: 10px;
    left: 38px;
    width: 68px;
    height: 68px;
    border-radius: 50%;
    background: radial-gradient(circle at 30% 30%, #2b2f38, #101216 74%);
    border: 1px solid rgba(255, 255, 255, 0.14);
    box-shadow: 0 14px 30px rgba(0, 0, 0, 0.5);
  }

  .arm-pivot {
    position: absolute;
    top: 23px;
    left: 51px;
    width: 42px;
    height: 42px;
    border-radius: 50%;
    background: radial-gradient(circle at 35% 30%, #f3f4f6, #6b7280 65%, #111827);
    box-shadow: 0 6px 14px rgba(0, 0, 0, 0.5);
  }

  .arm-counterweight {
    position: absolute;
    top: -12px;
    left: 58px;
    width: 28px;
    height: 22px;
    border-radius: 4px;
    background: linear-gradient(90deg, #4b5563, #d1d5db 50%, #374151);
    transform: rotate(11deg);
  }

  .arm-rod {
    position: absolute;
    top: 50px;
    left: 68px;
    width: 9px;
    height: 274px;
    border-radius: 999px;
    background: linear-gradient(90deg, #9ca3af, #f9fafb 44%, #4b5563);
    transform: rotate(11deg);
    transform-origin: top center;
    box-shadow: 6px 14px 24px rgba(0, 0, 0, 0.44);
  }

  .arm-headshell {
    position: absolute;
    top: 306px;
    left: 2px;
    width: 34px;
    height: 56px;
    border-radius: 6px;
    background: linear-gradient(135deg, #27272a, #09090b);
    border: 1px solid rgba(255, 255, 255, 0.22);
    transform: rotate(28deg);
    box-shadow: 0 10px 22px rgba(0, 0, 0, 0.56);
  }

  .stylus-led {
    position: absolute;
    bottom: 9px;
    left: 50%;
    transform: translateX(-50%);
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: #52525b;
    transition: background-color 220ms ease, box-shadow 220ms ease;
  }

  .stylus-led.lit {
    background: #eb3223;
    box-shadow: 0 0 11px #eb3223;
  }

  @media (max-width: 900px) {
    .turntable-pane {
      position: relative;
      height: 100%;
      width: 100%;
      align-items: flex-end;
      justify-content: center;
      pointer-events: none;
    }

    .turntable-pane::before {
      content: "";
      position: absolute;
      inset: 0 0 auto 0;
      height: 64px;
      background: linear-gradient(180deg, transparent 0%, var(--stage-bg) 92%);
      opacity: 0.88;
      z-index: 1;
      pointer-events: none;
    }

    .chassis-wedge {
      clip-path: polygon(0 48%, 100% 24%, 100% 100%, 0 100%);
      z-index: 2;
    }

    .chassis-slant-line {
      clip-path: polygon(0 45%, 100% 21%, 100% 22.8%, 0 46.8%);
      z-index: 3;
    }

    .platter-frame {
      width: clamp(240px, 66vw, 310px);
      height: clamp(240px, 66vw, 310px);
      margin-left: 0;
      margin-bottom: clamp(-162px, -40vw, -132px);
      z-index: 5;
    }

    .vinyl-platter {
      pointer-events: auto;
      box-shadow:
        0 -14px 44px rgba(0, 0, 0, 0.48),
        0 0 0 8px rgba(0, 0, 0, 0.25),
        inset 0 0 0 1.5px rgba(255, 255, 255, 0.08);
    }

    .vinyl-label {
      padding: 8px;
      box-shadow:
        0 0 0 6px #0a0b0e,
        inset 0 0 0 1.5px rgba(255, 255, 255, 0.2);
    }

    .label-art {
      height: 78%;
      padding: 4px 10px;
    }

    .eq-bars {
      height: 12px;
    }

    .eq-bars span {
      width: 2.5px;
    }

    .pressing-stamp,
    .gpl-emblem {
      font-size: 8px;
      padding: 2px 6px;
    }

    .label-side,
    .label-sub {
      font-size: 7.5px;
    }

    .label-title {
      font-size: 13px;
    }

    .spindle-collar {
      width: 24px;
      height: 24px;
    }

    .spindle {
      width: 14px;
      height: 14px;
    }

    /* Rotate arc -90deg so ticks + crimson dot sweep left-to-right across the top arch */
    .dial-svg {
      inset: -9%;
      width: 118%;
      height: 118%;
      transform: rotate(-90deg);
    }

    .pip-label {
      display: none;
    }

    .tonearm {
      top: -8px;
      right: 12px;
      width: 58px;
      height: 168px;
      transform-origin: 34px 20px;
    }

    .arm-pivot-base {
      top: 5px;
      left: 17px;
      width: 32px;
      height: 32px;
    }

    .arm-pivot {
      top: 11px;
      left: 23px;
      width: 20px;
      height: 20px;
    }

    .arm-counterweight {
      top: -5px;
      left: 26px;
      width: 14px;
      height: 10px;
    }

    .arm-rod {
      top: 24px;
      left: 31px;
      width: 4.5px;
      height: 116px;
    }

    .arm-headshell {
      top: 130px;
      left: 2px;
      width: 16px;
      height: 26px;
    }

    .stylus-led {
      bottom: 5px;
      width: 4.5px;
      height: 4.5px;
    }
  }
</style>
