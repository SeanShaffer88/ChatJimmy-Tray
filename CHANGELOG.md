# Changelog

## 0.1.0 — 2026-12-01

* Initial release: minimalist charcoal-and-crimson Windows tray client for chatjimmy.ai.
* Borderless rounded popup anchored above the taskbar work area, Per-Monitor V2 DPI aware, DWM dark mode + rounded corners.
* Programmatic charcoal/crimson `J` tray icon with `TaskbarCreated` re-registration; left-click toggles the popup, right-click opens the native menu (Show / Hide, Clear Chat, Open Config, Exit).
* Direct2D/DirectWrite notification-card UI: header, right/left crimson-bordered bubbles with wheel scrolling, inline status notice, auto-focus input (`Enter` send, `Shift+Enter` newline, `Esc` hide, `Ctrl+L` clear) and crimson Send button.
* ChatJimmy HTTP client (`ureq`/`rustls`): `<|stats|>` stripping, plain-text and SSE response parsing, worker-thread requests with UI-thread completion, draft preserved on failure.
* Portable-first storage: `data\config.toml` (+ optional `data\history.json`) with atomic writes; single-instance mutex; `--headless`, `--help`, `--clean`/`--uninstall` CLI.
* Release assets: `ChatJimmyTray-v0.1.0-x64-Setup.exe` (per-user NSIS installer; uninstaller preserves `data\`) + `ChatJimmyTray-v0.1.0-x64-Portable.zip` + `SHA256SUMS.txt`.
* Windows runtime: Unverified (built/linked and gated on a Linux host for the windows-gnu target; not yet run on a physical Windows machine).
