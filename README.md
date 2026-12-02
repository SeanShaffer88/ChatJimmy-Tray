## TL;DR

Minimalist charcoal-and-crimson Windows 11 x64 system-tray popup client for https://chatjimmy.ai/ , built in 100% custom Rust with `windows-sys` (Win32 + hand-rolled Direct2D/DirectWrite COM vtables) and static CRT linking (`+crt-static`). Click the `J` tray icon, type, press Enter. Portable-first, zero telemetry, zero web runtimes.

**Windows runtime: Unverified** — v0.1.0 was built and linked on a Linux host for the `x86_64-pc-windows-gnu` target and gated there; it has not yet been run on a physical Windows machine.

# ChatJimmy Tray (`chatjimmy-tray`)

A small, fast Windows system-tray chat client for `https://chatjimmy.ai/`. Clicking the tray icon opens a sleek notification-style popup anchored above the taskbar with immediate focus on the text input. Pressing `Enter` sends the message (or `Shift+Enter` inserts a newline) and displays alternating user/assistant bubbles.

## Build & Run

1. Install Rust (`rustup target add x86_64-pc-windows-msvc`) and Visual Studio Build Tools (MSVC).
2. Run `cargo check` and `cargo test`, or run `.\scripts\build-release.ps1` for a release build and portable zip + `SHA256SUMS.txt`.

The release script targets `x86_64-pc-windows-msvc` with `RUSTFLAGS="-C target-feature=+crt-static"` and packages `ChatJimmyTray-v0.1.0-x64-Setup.exe` (per-user NSIS installer built from `installer\ChatJimmyTray-Setup.nsi`; its uninstaller preserves the `data\` folder) and `ChatJimmyTray-v0.1.0-x64-Portable.zip` (exe only), plus `SHA256SUMS.txt` covering both, into `dist\`.

## Shortcuts & Tray

* **Tray Left-Click:** Toggle popup and focus the text input.
* **Tray Right-Click:** Native menu — `Show / Hide`, `Clear Chat`, `Open Config`, `Exit`.
* **Enter:** Send message (`Shift+Enter` for newline).
* **Esc / Top-Right `^` / Click Outside:** Hide popup to tray.
* **Ctrl+L or Tray -> Clear Chat:** Reset active conversation.
* The tray icon re-registers itself if Explorer restarts (`TaskbarCreated`).

## Config

Stored locally in `data\config.toml` next to the executable (portable-first; writes are atomic temp-file + `sync_all` + rename). Created with defaults on first run:

```toml
endpoint = "https://chatjimmy.ai/api/chat"
model = "llama3.1-8B"
system_prompt = ""
top_k = 8
save_history = false
hide_on_focus_loss = true
popup_width = 390
popup_height = 520
```

When `save_history = true`, the conversation is also kept in `data\history.json`.

## CLI

```
chatjimmy-tray.exe                     Run tray popup client
chatjimmy-tray.exe --headless "..."    Send single prompt via CLI (also -p)
chatjimmy-tray.exe --help              Show usage (also -h)
chatjimmy-tray.exe --clean             Remove local data/ directory (also --uninstall)
```

## Protocol

`POST https://chatjimmy.ai/api/chat` with `Content-Type: application/json`, body `{ "messages": [...], "chatOptions": { "selectedModel": "llama3.1-8B", "systemPrompt": "", "topK": 8 }, "attachment": null }`. Responses have any `<|stats|>...` suffix stripped and both plain-text and `data:` SSE chunks are handled. HTTP runs on a below-normal-priority worker thread; the result is posted back to the UI thread, and on failure the draft text is restored with an inline status notice.

## Notes

* Single instance via the named mutex `Global\ChatJimmyTray_SingleInstance_v1`.
* No telemetry, no external runtime DLLs — only Windows system DLLs.
* License: MIT (see `LICENSE`).
