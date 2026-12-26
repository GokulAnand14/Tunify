<script lang="ts">
  import { AtSign, Code2, Disc3, Download, Github, Play, Radio } from "lucide-svelte";
  import { TRACK_SECTIONS, type DeckTheme } from "../sections";
  import { GITHUB_REPO_URL } from "../releases";

  interface Props {
    activeIndex: number;
    theme: DeckTheme;
    isSpinning: boolean;
    onSelectSection: (index: number) => void;
    onChangeTheme: (theme: DeckTheme) => void;
  }

  let { activeIndex, theme, isSpinning, onSelectSection, onChangeTheme }: Props = $props();

  const THEMES: { id: DeckTheme; label: string; dot: string }[] = [
    { id: "paper", label: "Studio Paper", dot: "#e5dec9" },
    { id: "noir", label: "Archival Noir", dot: "#16181e" },
    { id: "crimson", label: "Signal Crimson", dot: "#eb2d1e" },
  ];

  const SECTION_ICONS = [Disc3, Download, Code2, Radio, AtSign];
</script>

<header class="studio-bar">
  <button
    type="button"
    class="brand-pill"
    onclick={() => onSelectSection(0)}
    aria-label="Back to top"
  >
    <span class="mini-disc" class:spinning={isSpinning} aria-hidden="true">
      <Disc3 size={16} color="#eb3223" />
    </span>
    <span class="wordmark">TUNIFY</span>
  </button>

  <nav class="studio-nav" aria-label="Track sections">
    {#each TRACK_SECTIONS as sec (sec.id)}
      {@const Icon = SECTION_ICONS[sec.index]}
      <button
        type="button"
        class="nav-marker"
        class:active={activeIndex === sec.index}
        onclick={() => onSelectSection(sec.index)}
        aria-current={activeIndex === sec.index ? "step" : undefined}
        aria-label={`${sec.code} ${sec.navLabel}`}
        title={`${sec.code} · ${sec.navLabel}`}
      >
        <Icon size={14} />
        <span class="marker-tooltip mono" aria-hidden="true">{sec.code} · {sec.navLabel}</span>
      </button>
    {/each}
  </nav>

  <div class="bar-right">
    <a class="try-web-pill mono" href="/play" title="Launch Tunify Web Player">
      <Play size={12} />
      <span>Try Web</span>
    </a>

    <span class="bar-divider" aria-hidden="true"></span>

    <div class="theme-switch" role="group" aria-label="Deck theme">
      {#each THEMES as t (t.id)}
        <button
          type="button"
          class="theme-swatch"
          class:active={theme === t.id}
          onclick={() => onChangeTheme(t.id)}
          aria-pressed={theme === t.id}
          aria-label={t.label}
          title={t.label}
        >
          <span class="swatch-dot" style={`background:${t.dot};`}></span>
        </button>
      {/each}
    </div>

    <span class="bar-divider" aria-hidden="true"></span>

    <a
      class="repo-link"
      href={GITHUB_REPO_URL}
      target="_blank"
      rel="noreferrer"
      aria-label="Tunify on GitHub"
      title="GitHub Repository"
    >
      <Github size={15} />
    </a>
  </div>
</header>

<style>
  .studio-bar {
    position: fixed;
    top: 18px;
    left: 26px;
    right: 26px;
    height: 40px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    z-index: 60;
    pointer-events: none;
  }

  .brand-pill,
  .studio-nav,
  .bar-right {
    pointer-events: auto;
    height: 36px;
    border-radius: 999px;
    background: rgba(14, 15, 18, 0.84);
    backdrop-filter: blur(14px);
    border: 1px solid rgba(255, 255, 255, 0.11);
    box-shadow: 0 10px 28px rgba(0, 0, 0, 0.28);
    color: #f2efe9;
  }

  .brand-pill {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    padding: 0 14px 0 10px;
    transition: border-color 150ms ease, transform 150ms ease;
  }

  .brand-pill:hover {
    border-color: rgba(255, 255, 255, 0.24);
    transform: translateY(-1px);
  }

  .mini-disc {
    display: grid;
    place-items: center;
  }

  .mini-disc.spinning {
    animation: mini-spin 3.8s linear infinite;
  }

  @keyframes mini-spin {
    to {
      transform: rotate(360deg);
    }
  }

  .wordmark {
    font-family: var(--font-display);
    font-size: 14px;
    font-weight: 700;
    letter-spacing: 0.08em;
  }

  /* Compact Icon Markers */
  .studio-nav {
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 3px 5px;
  }

  .nav-marker {
    position: relative;
    width: 30px;
    height: 28px;
    border-radius: 999px;
    color: rgba(242, 239, 233, 0.58);
    display: grid;
    place-items: center;
    transition: color 140ms ease, background-color 160ms ease, width 180ms ease;
  }

  .nav-marker:hover {
    color: #ffffff;
    background: rgba(255, 255, 255, 0.1);
  }

  .nav-marker.active {
    width: 36px;
    color: #ffffff;
    background: #eb3223;
    box-shadow: 0 4px 14px rgba(235, 50, 35, 0.42);
  }

  .marker-tooltip {
    position: absolute;
    top: calc(100% + 9px);
    left: 50%;
    transform: translate(-50%, -4px);
    padding: 4px 9px;
    border-radius: 999px;
    background: rgba(14, 15, 18, 0.94);
    border: 1px solid rgba(255, 255, 255, 0.14);
    color: #f2efe9;
    font-size: 10px;
    font-weight: 600;
    letter-spacing: 0.06em;
    white-space: nowrap;
    opacity: 0;
    pointer-events: none;
    transition: opacity 140ms ease, transform 140ms ease;
  }

  .nav-marker:hover .marker-tooltip,
  .nav-marker:focus-visible .marker-tooltip {
    opacity: 1;
    transform: translate(-50%, 0);
  }

  /* Single-circle Theme Swatches + GitHub Icon */
  .bar-right {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 0 6px 0 8px;
  }

  .try-web-pill {
    height: 24px;
    padding: 0 10px;
    border-radius: 999px;
    background: #eb3223;
    color: #ffffff;
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.04em;
    display: inline-flex;
    align-items: center;
    gap: 5px;
    transition: background-color 140ms ease, transform 140ms ease;
  }

  .try-web-pill:hover {
    background: #ff4738;
    transform: translateY(-1px);
  }

  .theme-switch {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }

  .theme-swatch {
    width: 22px;
    height: 22px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    border: 1.5px solid transparent;
    transition: transform 140ms ease, border-color 160ms ease;
  }

  .theme-swatch:hover {
    transform: scale(1.12);
  }

  .theme-swatch.active {
    border-color: rgba(255, 255, 255, 0.9);
  }

  .swatch-dot {
    width: 13px;
    height: 13px;
    border-radius: 50%;
    border: 1px solid rgba(255, 255, 255, 0.28);
    box-shadow: inset 0 1px 2px rgba(0, 0, 0, 0.25);
  }

  .bar-divider {
    width: 1px;
    height: 14px;
    background: rgba(255, 255, 255, 0.14);
  }

  .repo-link {
    width: 26px;
    height: 26px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    color: rgba(242, 239, 233, 0.78);
    transition: color 140ms ease, background-color 140ms ease;
  }

  .repo-link:hover {
    color: #ffffff;
    background: rgba(255, 255, 255, 0.12);
  }

  @media (max-width: 900px) {
    .studio-bar {
      top: max(12px, env(safe-area-inset-top));
      left: 14px;
      right: 14px;
      gap: 6px;
    }

    .brand-pill {
      padding: 0 10px 0 8px;
      gap: 6px;
    }

    .wordmark {
      font-size: 12.5px;
      letter-spacing: 0.06em;
    }

    .studio-nav {
      gap: 2px;
      padding: 3px 4px;
    }

    .nav-marker {
      width: 26px;
      height: 26px;
    }

    .nav-marker.active {
      width: 32px;
    }

    .marker-tooltip {
      display: none;
    }

    .bar-right {
      gap: 5px;
      padding: 0 5px 0 7px;
    }

    .try-web-pill {
      padding: 0 8px;
      font-size: 10px;
    }

    .theme-switch {
      gap: 3px;
    }

    .theme-swatch {
      width: 20px;
      height: 20px;
    }

    .swatch-dot {
      width: 11px;
      height: 11px;
    }
  }

  @media (max-width: 600px) {
    .studio-bar {
      top: max(10px, env(safe-area-inset-top));
      left: 12px;
      right: 12px;
      gap: 8px;
    }

    .studio-nav {
      display: none;
    }

    .brand-pill {
      padding: 0 11px 0 8px;
      gap: 6px;
      flex-shrink: 0;
    }

    .wordmark {
      font-size: 12.5px;
      letter-spacing: 0.06em;
    }

    .bar-right {
      padding: 0 6px;
      gap: 6px;
      flex-shrink: 0;
    }

    .bar-divider,
    .repo-link {
      display: none;
    }

    .try-web-pill {
      padding: 0 9px;
      font-size: 10.5px;
    }

    .theme-swatch {
      width: 20px;
      height: 20px;
    }

    .swatch-dot {
      width: 12px;
      height: 12px;
    }
  }

  @media (max-width: 350px) {
    .wordmark {
      display: none;
    }

    .brand-pill {
      padding: 0 9px;
    }
  }
</style>
