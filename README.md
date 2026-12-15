# Tunify

**Current version:** v1.0.0 (Beta) (`1.0.0-beta` across desktop, Android, and web)

Tunify is an open, ad-free, local-first music player for desktop, Android, and the web built with Rust, Tauri v2, Capacitor, and Svelte 5.

## What it does

- **Direct streaming and disk caching.** Resolves YouTube and YouTube Music metadata and streams via `rustypipe` and a client-side SABR and Innertube fallback (`youtubei.js`, `googlevideo`, and `bgutils-js`), then caches audio on disk behind a localhost HTTP range proxy (`127.0.0.1`). Recent playback fixes move PO-token minting to `bgutils-js` `BotGuardClient` and `WebPoMinter`, add 12-second stall detection with automatic retries, and stream SABR chunks progressively into MediaSource Extensions on the web.
- **Desktop, Android, and web playback.** Uses `symphonia` and `rodio` on desktop with OS media keys via `souvlaki` and real-time level metering. Uses `androidx.media3` ExoPlayer (`TunifyMediaService`) over a Rust JNI and localhost WebSocket RPC bridge on Android, paired with a WebView `BotGuardWorker`. Runs in desktop and mobile browsers at `/play` with Web Audio API and MSE playback, a YouTube IFrame fallback, IndexedDB storage, and an `/api/yt-proxy` endpoint.
- **Playlists, library views, and Spotify import.** Organizes Playlists, Liked tracks, and Listening History with live track filtering, Track list and Vinyl shelf layouts, runtime totals, and JSON export or import. Imports public playlists from YouTube, YouTube Music, and Spotify (`open.spotify.com/playlist/...`, `spotify.link/...`, `spoti.fi/...`, `spotify:playlist:...`, or a playlist ID). Spotify imports read the public embed payload (up to 100 tracks, skipping non-track entries such as podcast episodes), score YouTube Music matches by title, artist, duration, and filter terms, and display a summary of matched and skipped tracks.
- **In-app auto-updater.** Checks `GokulAnand14/Tunify` GitHub Releases on launch, on a background interval, and in **Settings -> Updates**. Desktop downloads and installs signed Tauri updater bundles (`latest.json`) with progress reporting and automatic relaunch. Android downloads the release `.apk` over HTTPS from GitHub into cache, verifies the APK ZIP header, requests install-unknown-apps permission if needed, and opens the Android package installer in-app.
- **Android Auto support.** `TunifyMediaService` implements `MediaLibraryService` and `MediaBrowserService` to expose Home, Liked tracks, Playlists, and the Queue in Android Auto, with custom like, shuffle, repeat, and radio actions plus rendered vinyl platter artwork (`VinylArtworkRenderer`).
- **Incognito mode.** Stops recording listening history and skips disk or IndexedDB audio caching while enabled.
- **Synced lyrics, SponsorBlock, and sleep timer.** Fetches time-synced LRC lyrics from LRCLIB with a YouTube captions fallback, skips SponsorBlock segments during playback with segment markers and hover tooltips on the waveform scrubber, and includes a sleep timer.
- **Three deck themes and inspector.** Ships with Studio Paper, Signal Crimson, and Archival Noir themes plus an inspector panel showing active stream codecs, bitrates, cache paths, and proxy status.
- **Opt-in AI features.** Integrates NVIDIA NIM (`minimaxai/minimax-m3.1-flash`) for smart queue radio suggestions, playlist generation, and lyric translation or summaries. AI stays disabled by default until you turn it on and supply your own API key in Settings.

## Monorepo layout

| Path | Responsibility |
| --- | --- |
| `apps/tunify` | Desktop Tauri v2 shell (`@tunify/app`) wrapping the shared UI and desktop updater |
| `apps/mobile` | Capacitor Android app (`@tunify/mobile`, `dev.tunify.app`) with Media3, Android Auto, BotGuard WebView worker, and in-app APK updater |
| `apps/web` | Landing site, `/play` browser player, GitHub Releases download links, and `/api/yt-proxy` handler (`@tunify/web`) |
| `packages/ui` | Shared Svelte 5 UI (`@tunify/ui`), transport bridge, web IndexedDB/audio transport, and SABR client |
| `packages/shared-types` | Shared TypeScript IPC and RPC payload types |
| `crates/tunify-backend` | Shared `TunifyEngine`, localhost HTTP/WebSocket RPC server, and GitHub Releases update checker |
| `crates/tunify-android` | Rust JNI library (`libtunify_android.so`) embedding `TunifyEngine` for Android |
| `crates/tunify-core` | Domain models, queue engine, and SQLite database |
| `crates/tunify-yt` | YouTube and YouTube Music resolution, SponsorBlock lookups, and Spotify playlist matcher |
| `crates/tunify-audio` | Disk cache, localhost HTTP range proxy, and desktop `rodio`/`symphonia` audio engine |
| `crates/tunify-lyrics` | LRCLIB synced and plain lyrics client |
| `crates/tunify-ai` | Opt-in NVIDIA NIM client and request log |

## Prerequisites

- **Rust** (stable toolchain, edition 2024)
- **Node.js** 22+ and **pnpm** 11 (`corepack enable` or `npm i -g pnpm`)
- **Tauri v2 system dependencies** (Linux: `libwebkit2gtk-4.1-dev`, `build-essential`, `libxdo-dev`, `libssl-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`, `libasound2-dev`, `pkg-config`; Windows: Visual Studio C++ Build Tools and WebView2; macOS: Xcode Command Line Tools)
- **Android toolchain** (for mobile builds): Java 21, Android SDK (`minSdk` 26, `compileSdk` 36), Android NDK (`27.3.13750724` in CI), and `clang` / `libclang-dev` on Linux hosts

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

Install the Android SDK and NDK, set `ANDROID_HOME` and `ANDROID_NDK_HOME` (or `NDK_HOME`), and add the Android Rust targets:

```bash
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
```

On Windows, build the Rust JNI libraries, sync Capacitor assets, and assemble the debug APK or run it on a connected device:

```bash
pnpm android:build
pnpm android:run
```

On Linux or macOS, run the shell build script before syncing Capacitor and Gradle:

```bash
bash apps/mobile/scripts/build-rust-android.sh
pnpm --filter @tunify/mobile cap:sync
cd apps/mobile/android && ./gradlew assembleDebug
```

Set `TUNIFY_ANDROID_ABIS=arm64-v8a` to build a single ABI during local development, or `TUNIFY_RUST_PROFILE=release` for release native libraries. Release APK signing reads `TUNIFY_ANDROID_KEYSTORE_PATH`, `TUNIFY_ANDROID_KEYSTORE_PASSWORD`, `TUNIFY_ANDROID_KEY_ALIAS`, and `TUNIFY_ANDROID_KEY_PASSWORD` in `apps/mobile/android/app/build.gradle`.

## Running the website and web player

```bash
pnpm dev:site
pnpm build:site
```

The landing page serves at `/` and the browser player serves at `/play` (`apps/web/play.html`). Upstream YouTube, LRCLIB, SponsorBlock, Spotify embed, and NVIDIA NIM requests are proxied through `/api/yt-proxy` in both Vite dev/preview (`apps/web/server/ytProxyHandler.ts`) and Vercel (`apps/web/api/yt-proxy.ts`, `apps/web/vercel.json`).

## Updates and releases

Tunify checks `GokulAnand14/Tunify` GitHub Releases on launch and from **Settings -> Updates**. Desktop builds can install signed updates in-place via `tauri-plugin-updater`, and Android builds can download and launch the release `.apk` installer directly inside the app.

To publish a new release across desktop, Android, and web:

1. Bump the version in `Cargo.toml`, `package.json`, `apps/tunify/package.json`, `apps/tunify/src-tauri/tauri.conf.json` (also update `bundle.windows.wix.version` to a numeric `major.minor.patch` value when using a pre-release suffix such as `-beta`), `apps/mobile/package.json`, `apps/mobile/android/app/build.gradle` (fallback values if needed; `versionName` and `versionCode` are derived from `apps/mobile/package.json`), `apps/web/package.json`, `apps/web/src/lib/releases.ts` (`DEFAULT_RELEASE_LINKS`), and `packages/ui/src/lib/web/webTransport.ts` (`WEB_APP_VERSION`).
2. Commit the version bump, then tag and push:

```bash
git tag v1.0.0-beta
git push origin main --tags
```

The [release workflow](.github/workflows/release.yml) builds signed desktop installers and updater metadata (`TAURI_SIGNING_PRIVATE_KEY` / `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`), builds a signed Android release APK when `ANDROID_KEYSTORE_BASE64` and keystore secrets are set (falling back to a debug APK otherwise), and uploads the artifacts to the GitHub Release.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) for development workflow, formatting, and pull request checks.

## Security

See [SECURITY.md](SECURITY.md) for vulnerability reporting and local security boundaries.

## License

GNU GPL-3.0-only. See [LICENSE](LICENSE).
