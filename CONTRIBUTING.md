# Contributing to Tunify

Thanks for helping improve Tunify.

## Local setup

1. Fork and clone the repository:

```bash
git clone https://github.com/GokulAnand14/Tunify.git
cd Tunify
```

2. Install JS dependencies and build the frontend assets (needed by `tauri_build` when compiling `apps/tunify/src-tauri`):

```bash
pnpm install
pnpm build:web
```

3. Run all checks before opening a pull request:

```bash
pnpm -r check
cargo fmt --check
cargo clippy --workspace --all-targets
cargo test --workspace
```

## Code guidelines

- **Keep IPC types in sync.** If you add or modify a Tauri command payload in `apps/tunify/src-tauri/src/lib.rs` or `crates/tunify-core/src/models.rs`, update `packages/shared-types/src/index.ts` and `apps/tunify/src/lib/api.ts` in the same PR.
- **Format Rust code.** Run `cargo fmt` before committing.
- **Preserve privacy defaults.** Any optional external service (such as AI features) must remain opt-in and off by default.
- **Do not commit secrets or local databases.** Keep `.env` files, API keys, and `.db`/`.sqlite` files out of git.

## Pull requests

Keep pull requests focused on one change. Describe what changed, how you verified it, and any platform caveats (Windows, Linux, macOS, or Android).
