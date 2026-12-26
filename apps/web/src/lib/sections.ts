export type DeckTheme = "paper" | "noir" | "crimson";

export interface TrackSection {
  index: number;
  code: string;
  id: string;
  navLabel: string;
  discLabel: string;
  watermark: string;
  eyebrow: string;
  durationHint: string;
}

export const TRACK_SECTIONS: TrackSection[] = [
  {
    index: 0,
    code: "01",
    id: "intro",
    navLabel: "Intro",
    discLabel: "01. TUNIFY",
    watermark: "TUNIFY",
    eyebrow: "SIDE A · LOCAL-FIRST AUDIO DECK",
    durationHint: "00:00",
  },
  {
    index: 1,
    code: "02",
    id: "download",
    navLabel: "Download",
    discLabel: "02. PRESSINGS",
    watermark: "INSTALL",
    eyebrow: "SIDE A · WINDOWS & ANDROID",
    durationHint: "01:12",
  },
  {
    index: 2,
    code: "03",
    id: "opensource",
    navLabel: "Open Source",
    discLabel: "03. GPL-3.0",
    watermark: "SOURCE",
    eyebrow: "SIDE B · OPEN CODEBASE",
    durationHint: "02:24",
  },
  {
    index: 3,
    code: "04",
    id: "how-it-works",
    navLabel: "How It Works",
    discLabel: "04. SIGNAL",
    watermark: "ENGINE",
    eyebrow: "SIDE B · SIGNAL PIPELINE",
    durationHint: "03:36",
  },
  {
    index: 4,
    code: "05",
    id: "credits",
    navLabel: "Liner Notes",
    discLabel: "05. @NOT_GALLIUM",
    watermark: "GOKUL",
    eyebrow: "LINER NOTES · CREDITS",
    durationHint: "04:48",
  },
];

export interface CrateModule {
  name: string;
  lang: string;
  role: string;
}

export const WORKSPACE_CRATES: CrateModule[] = [
  {
    name: "crates/tunify-core",
    lang: "Rust",
    role: "Domain models, queue engine, and local SQLite persistence with JSON export/import.",
  },
  {
    name: "crates/tunify-yt",
    lang: "Rust",
    role: "Resolves tracks & metadata via rustypipe + SABR/Innertube and SponsorBlock segments.",
  },
  {
    name: "crates/tunify-audio",
    lang: "Rust",
    role: "Disk audio cache, 127.0.0.1 HTTP range proxy, and symphonia + rodio native engine.",
  },
  {
    name: "crates/tunify-ai",
    lang: "Rust",
    role: "Opt-in NVIDIA NIM assistant for playlist curation and listening insights (off by default).",
  },
  {
    name: "crates/tunify-lyrics",
    lang: "Rust",
    role: "Time-synced LRC & plain lyrics fetcher backed by LRCLIB and cached locally.",
  },
  {
    name: "crates/tunify-backend",
    lang: "Rust",
    role: "Shared command/service layer orchestrating playback, library, search, and updates.",
  },
  {
    name: "crates/tunify-android",
    lang: "Rust",
    role: "JNI bridge exposing native Rust audio, caching, and metadata APIs to Android.",
  },
  {
    name: "apps/tunify · mobile · web",
    lang: "Svelte 5",
    role: "Shared Turntable Stage UI wrapped in Tauri v2 (desktop), Capacitor (Android), and browser PWA (web).",
  },
];
