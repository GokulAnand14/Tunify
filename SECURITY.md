# Security policy

## Supported versions

| Version | Supported |
| --- | --- |
| 0.1.x | Yes |

## Reporting a vulnerability

If you find a security issue, please do not open a public GitHub issue.

Use GitHub private vulnerability reporting on [GokulAnand14/Tunify/security/advisories/new](https://github.com/GokulAnand14/Tunify/security/advisories/new) with:

- A description of the issue and affected crate or file
- Steps to reproduce or a minimal proof of concept
- Potential impact

## Design boundaries

- **Local-only storage.** Library data, playback history, and settings stay in a local SQLite database on the user's device.
- **Opt-in AI.** NVIDIA NIM calls are disabled by default and require explicit user opt-in plus a user-provided API key. Settings IPC responses mask stored keys.
- **Localhost audio proxy.** The proxy binds to `127.0.0.1`, validates video IDs against path traversal, and restricts proxied requests to an explicit host allowlist.
- **Tauri CSP and capabilities.** Window permissions are scoped in `apps/tunify/src-tauri/capabilities/` and `apps/tunify/src-tauri/tauri.conf.json`.
