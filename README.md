# ChatJimmy Tray

Open ChatJimmy from the Windows 11 tray without keeping a browser tab in view.

**On this page:** [Start here](#start-here) · [Guide](#help-and-reference)

## Start here

Download the installer or portable ZIP. This independent client connects to ChatJimmy; it does not run the service offline.

[Downloads](https://github.com/SeanShaffer88/ChatJimmy-Tray/releases)

## Help and reference

<details>
<summary>Usage and troubleshooting</summary>

## TL;DR

Minimalist charcoal-and-crimson Windows 11 x64 system-tray popup client for https://chatjimmy.ai/ , built in 100% custom Rust with `windows-sys` (Win32 + hand-rolled Direct2D/DirectWrite COM vtables) and static CRT linking (`+crt-static`). Click the `J` tray icon, type, press Enter. Portable-first, zero telemetry, zero web runtimes.

**Windows runtime: Partially verified** — v0.1.0 was field-run by the user (which caught the tray freeze fixed in v0.1.1), and v0.1.1 was field-run (tray, menu, and logging verified working; its popup painted solid black — the renderer vtable fix landed in v0.1.2, which was built but not separately released). v0.1.3 was field-run (session logger and crash auto-open verified working) but crashed at the first frame: its render-target vtable map was still off by one past `PushAxisAlignedClip`/`PopAxisAlignedClip`. v0.1.4 corrects the slots against the SDK header map (DrawText 27, Clear 47, BeginDraw 48, EndDraw 49) and was field-run: rendering verified (full UI drawn, first paint presented), but the popup did not respond to clicks or typing despite holding keyboard focus. v0.1.5 is a diagnostic build for that report: it logs every click (coords + hit verdict), every keydown (vk code) and char (codepoint only, never the composed input), the first 20 hit-test results, per-show foreground/focus proof, and the first window mousemove, and it makes clicks explicitly activate the window (`WM_MOUSEACTIVATE` → `MA_ACTIVATE`). It was field-run: the log proved the mouse path end to end (clicks arrive with correct hit verdicts, show-time foreground/focus ownership confirmed) but showed zero `WM_KEYDOWN`/`WM_CHAR` messages ever arriving, and that input clicks gave no visible feedback and empty-input Send clicks silently no-opped. v0.1.6 answers that diagnosis: every non-collapse click explicitly grabs keyboard focus (`SetForegroundWindow` + `SetFocus`, with before/after proof logged), the empty focused input now draws a visible caret next to the placeholder, and every submit attempt logs its verdict (ignored-sending / ignored-empty / sending with length only). All v0.1.5 diagnostic logging is retained. v0.1.6 was field-run: its log proved the popup holds foreground + keyboard focus at show time and at every click (`click focus grab`: before/after all true), the mouse path works, and Send fires — yet still zero `WM_KEYDOWN`/`WM_CHAR` messages ever arrived, so keystrokes are lost before the app's message queue despite proven focus; clicks also gave zero visual feedback, so the window read as frozen. v0.1.7 answers both: a `WH_KEYBOARD_LL` low-level keyboard hook (diagnostic + fallback input — it posts each physical key press to the popup, which dedupes against real `WM_KEYDOWN` deliveries within 120 ms and synthesizes the key's effect, including `ToUnicodeEx` character translation, only when the normal path demonstrably did not fire), and pointer feedback (hover states on Send / input / collapse, a Send pressed state, a blinking caret, and a visible "Type a message first" status on empty submits). All diagnostic logging is retained. It was field-run: typing worked — the hook fallback delivered the keys — but every letter arrived twice ("HHeelllloo"), because the fallback dedupe ran at `WM_LLKEY` time while the hook fires before the real key is even posted, so the matching `WM_KEYDOWN` had usually not been dispatched yet. v0.1.8 makes the fallback **delayed**: presses are queued and a 60 ms timer drain synthesizes only those with no real `WM_KEYDOWN` recorded in the meantime. v0.1.8 also gives the (NSIS) installer the app icon and a "Startup options" page, and adds **Start with Windows** / **Start minimized** toggles to the tray menu plus matching `--set-autostart` / `--set-start-minimized` CLI flags. It was field-run: typing verified (each letter arrives once, no fallback synthesis for letters) and the chat round-trip verified (`chat reply delivered to UI`), but neither the sent message nor the reply appeared in the window. v0.1.9 fixes that: the paint scroll-to-bottom sentinel anchored every fitting conversation ~1e6 px above the clip test, so nothing drew; the sentinel now anchors only on overflow, wheel scrolling converts the sentinel to the effective scroll, the LL-hook drain skips pure modifier keys, and each paint logs the message count it draws. v0.1.9 was field-run and verified end to end: the full conversation renders, typing works, and the chat round trip works. One cosmetic defect remained: the mouse cursor showed the busy cursor over every part of the popup, because the window class was registered with a null `hCursor` and no `WM_SETCURSOR` handler ever replaced the app-starting cursor Windows shows at launch. v0.1.10 fixes that by registering the class with the standard arrow cursor (`LoadCursorW(NULL, IDC_ARROW)`). It was built and linked on a Linux host for the `x86_64-pc-windows-gnu` target and gated there, and awaits a field run. v0.2.0 is a directed cleanup release: the `WH_KEYBOARD_LL` hook and its delayed-fallback machinery are **removed entirely** — typing is now plain Win32 keyboard input (`WM_KEYDOWN`/`WM_SYSKEYDOWN` + `WM_CHAR` on the popup, which every show and every click explicitly activates and focuses) — bubble heights are measured with real DirectWrite text layout (no 260 px cap, exact wheel scrolling, a clipped chat region, the input tail kept visible, brushes cached instead of recreated per paint), in-flight requests carry monotonic ids so a late reply or error can never resurrect a cleared conversation (and error payloads are typed structs that preserve a draft typed over), the HTTP agent is shared across sends, atomic writes use unique temp files, log redaction understands escaped quotes, the manifest/installer versions flow from `Cargo.toml`, and `main.rs` is split into `window` / `autostart` / `cli` modules.

# ChatJimmy Tray (`chatjimmy-tray`)

A small, fast Windows system-tray chat client for `https://chatjimmy.ai/`. Clicking the tray icon opens a sleek notification-style popup anchored above the taskbar with immediate focus on the text input. Pressing `Enter` sends the message (or `Shift+Enter` inserts a newline) and displays alternating user/assistant bubbles.

## Shortcuts & Tray

* **Tray Left-Click:** Toggle popup and focus the text input.
* **Tray Right-Click:** Native menu — `Show / Hide`, `Clear Chat`, `Open Config`, `Open Log File`, `Start with Windows` (checkmark = the HKCU Run entry is set), `Start minimized` (checkmark = launch into the tray without showing the popup), `Exit`. The two toggles flip the setting immediately.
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
start_minimized = false
popup_width = 390
popup_height = 520
```

When `save_history = true`, the conversation is also kept in `data\history.json`.

Both files are protected against corruption: every save first snapshots the previous valid file to `config.toml.bak` / `history.json.bak`. If the main file is ever corrupt or missing, the backup is restored automatically. If no valid backup exists, the corrupt file is moved to `config.toml.bad` / `history.json.bad` (never silently overwritten) and defaults are used. A config that is only missing some fields keeps the fields it has — the rest fill in from defaults. Sends to chatjimmy.ai retry up to 3 times with backoff on transient failures (timeouts, 429, 5xx); other errors fail at once.

## Troubleshooting

The app keeps a session log at **`data\run.log`** next to the executable (the tray menu's `Open Log File` opens it; `--help` also prints the path). Every run appends timestamped actions and errors: startup and config values, tray-icon registration, tray callbacks and menu commands (mouse-move hover events are not logged — they flood the file), popup show/hide with the reason, focus changes, renderer creation and first presented frame, and chat send/reply *lengths* — never message content. It is local-only (no telemetry, nothing is sent anywhere) and rotates to `run.log.old` once it passes 512 KB. (Builds before v0.1.3 wrote `data\chatjimmy.log`; that file is left untouched.)

**Redaction:** every line passes through a redactor before it is written, so secrets cannot reach the file even if one is formatted into a message by mistake: values of `password`, `token`, `api_key`, `secret`, `authorization`, `cookie`, `session`, and similar keys (in `key=value` / `key: value` pairs and URL query parameters), and `Bearer` / `Basic` credentials, are replaced with `***`.

**Crash / error auto-open:** if the app exits because of an error or an unhandled crash — a panic, an unhandled Windows exception (its code is logged), a failed window or tray-icon creation, or a renderer that cannot initialise — it automatically opens `run.log` in your default text editor on the way out. A clean exit from the tray menu never opens it, and the `--headless` / CLI paths never open an editor.

**If something goes wrong, attach `data\run.log` to your problem report** — it is designed to show exactly where things stopped (for example, whether a tray click was ever delivered to the app).

## Protocol

`POST https://chatjimmy.ai/api/chat` with `Content-Type: application/json`, body `{ "messages": [...], "chatOptions": { "selectedModel": "llama3.1-8B", "systemPrompt": "", "topK": 8 }, "attachment": null }`. Responses have any `<|stats|>...` suffix stripped and both plain-text and `data:` SSE chunks are handled. HTTP runs on a below-normal-priority worker thread; the result is posted back to the UI thread, and on failure the draft text is restored with an inline status notice.

## Notes

* Single instance via the named mutex `Global\ChatJimmyTray_SingleInstance_v1`.
* No telemetry, no external runtime DLLs — only Windows system DLLs.
* License: MIT (see `LICENSE`).

</details>

<details>
<summary>Build, tests and automation</summary>

## Build & Run

1. Install Rust (`rustup target add x86_64-pc-windows-msvc`) and Visual Studio Build Tools (MSVC).
2. Run `cargo check` and `cargo test`, or run `.\scripts\build-release.ps1` for a release build and portable zip + `SHA256SUMS.txt`.

The release script targets `x86_64-pc-windows-msvc` with `RUSTFLAGS="-C target-feature=+crt-static"` and packages `ChatJimmyTray-v0.1.10-x64-Setup.exe` (per-user installer packed with CrimsonInstall from `packaging\installer.toml` — superseding the NSIS script, which is kept in `installer\` for reference; the installer is stamped with the app icon and offers startup options — start with Windows / start minimized, both off by default) and `ChatJimmyTray-v0.1.10-x64-Portable.zip` (exe only), plus `SHA256SUMS.txt` covering both, into `dist\`. The application icon (`assets\icon.ico`) is generated by `scripts\make-icon.py` from the same artwork as the tray icon.

## CLI

```
chatjimmy-tray.exe                     Run tray popup client
chatjimmy-tray.exe --headless "..."    Send single prompt via CLI (also -p)
chatjimmy-tray.exe --help              Show usage (also -h)
chatjimmy-tray.exe --clean             Remove local data/ directory (also --uninstall)
chatjimmy-tray.exe --set-autostart on|off        Start with Windows (HKCU Run key)
chatjimmy-tray.exe --set-start-minimized on|off  Start minimized in the tray
```

The two `--set-*` flags are settings-only: no GUI, no single-instance lock, each prints the resulting state (`autostart=on`, `start_minimized=off`, …) and exits 0. They may be combined in one invocation, and the installer uses them to apply its Startup options page.

</details>
