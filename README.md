# Tunify

Tunify is an open, ad-free, local-first music player for desktop and mobile built with Rust, Tauri v2, and Svelte 5.

## What it does

- **Direct streaming and disk caching.** Resolves YouTube and YouTube Music metadata and streams via `rustypipe` and a client-side SABR/Innertube path, then caches audio on disk behind a localhost HTTP range proxy (`127.0.0.1`).
- **Native playback.** Uses `symphonia` and `rodio` on desktop (with OS media keys via `souvlaki` and real-time level metering) and `tauri-plugin-native-audio` bindings on Android and iOS.
- **Local SQLite library.** Stores playlists, liked tracks, listening history, settings, and cached lyrics in a local SQLite database with JSON export and import.
- **Synced lyrics and SponsorBlock.** Fetches time-synced LRC lyrics from LRCLIB and optionally skips SponsorBlock segments during playback.
- **Three deck themes and inspector.** Ships with Studio Paper, Signal Crimson, and Archival Noir themes plus an inspector panel showing active stream codecs, bitrates, cache paths, and proxy status.
- **Opt-in AI features.** Integrates NVIDIA NIM (`minimaxai/minimax-m3.1-flash`) for radio suggestions and playlist generation. AI stays disabled by default until you turn it on and supply your own API key in Settings.

## Monorepo layout

| Path | Responsibility |
| --- | --- |
| `apps/tunify` | Svelte 5 frontend and Tauri v2 desktop and mobile shell |
| `crates/tunify-core` | Domain models, queue engine, and SQLite database |
| `crates/tunify-yt` | YouTube and YouTube Music resolution plus SponsorBlock lookups |
| `crates/tunify-audio` | Disk cache, localhost HTTP range proxy, desktop audio engine, mobile bridge |
| `crates/tunify-lyrics` | LRCLIB synced and plain lyrics client |
| `crates/tunify-ai` | Opt-in NVIDIA NIM client and request log |
| `packages/shared-types` | Shared TypeScript IPC types for the frontend |

## Prerequisites

- **Rust** (stable toolchain, edition 2024)
- **Node.js** 22+ and **pnpm** 11 (`corepack enable` or `npm i -g pnpm`)
- **Tauri v2 system dependencies** (required on Linux: `libwebkit2gtk-4.1-dev`, `build-essential`, `libxdo-dev`, `libssl-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`, `libasound2-dev`; on Windows: Visual Studio C++ Build Tools and WebView2; on macOS: Xcode Command Line Tools)

## Running on desktop

```bash
pnpm install
pnpm check
pnpm test
pnpm build:web
pnpm dev
```

To produce a release desktop bundle:

```bash
pnpm build
```

## Running on Android

Install Android Studio, SDK, and NDK, set `ANDROID_HOME` and `NDK_HOME`, then add the Android Rust targets and start the Tauri Android target:

```bash
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
pnpm --filter @tunify/app tauri android init
pnpm --filter @tunify/app tauri android dev
```

## Updates and releases

Tunify checks `GokulAnand14/Tunify` GitHub Releases on launch (and from **Settings -> Updates**) and prompts when a newer version is available with a direct download link for your platform (`.exe`/`.msi`, `.dmg`, `.AppImage`/`.deb`, or `.apk`).

To publish a new release across desktop and Android:

1. Bump the version in `Cargo.toml`, `package.json`, `apps/tunify/package.json`, and `apps/tunify/src-tauri/tauri.conf.json`.
2. Commit the version bump, then tag and push:

```bash
git tag v0.2.0
git push origin main --tags
```

The [release workflow](.github/workflows/release.yml) builds desktop installers and an Android APK and attaches them to the GitHub Release.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) for development workflow, formatting, and pull request checks.

## Security

See [SECURITY.md](SECURITY.md) for vulnerability reporting and local security boundaries.

## License

GNU GPL-3.0-only. See [LICENSE](LICENSE).
