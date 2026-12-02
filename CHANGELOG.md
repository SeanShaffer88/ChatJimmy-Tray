# Changelog

## 0.1.7 — 2026-12-01

* **Field diagnosis from the v0.1.6 `run.log` (+ SEAN's report "it didn't let me type"):** the popup provably holds foreground + keyboard focus at show time and at every click (`click focus grab` lines: before/after foreground and focus all true), the mouse path works, and Send fires (`submit: ignored (input empty)`) — but **zero `WM_KEYDOWN`/`WM_CHAR` messages ever reach the app** (both handlers log unconditionally; the shipped exe was string-verified to contain the logging; the logger flushes per write). Keystrokes are lost before the app's message queue despite proven focus. Compounding it, clicks gave zero visual feedback — no hover/pressed states, a static caret, and an empty submit showed nothing — so the window read as frozen.
* **Added: low-level keyboard hook — diagnostic + fallback input (GUI only).** A `WH_KEYBOARD_LL` hook is installed after window creation (`llhook: installed ok` is logged; install failure logs the `GetLastError`). The proc does the minimum an LL hook may do: when a key-down arrives while the popup is the foreground window and visible, it posts the key (vk + scan code + extended flag) to the popup as `WM_LLKEY` and always calls the next hook. The `WM_LLKEY` handler logs `llkey: vk=...` and dedupes against real `WM_KEYDOWN` deliveries: if the same vk arrived through the normal path within the last 120 ms, nothing more happens. Otherwise it logs `llkey fallback: synthesizing ...` and synthesizes the key's effect with the same semantics as the normal path — Esc hides, Ctrl+L clears, Enter submits (Shift+Enter newline), Backspace deletes, and other keys are translated to characters with `ToUnicodeEx` against the current keyboard layout/state and appended to the input (`llkey fallback: char ...` per character, codepoint only). The hook is removed best-effort before exit. All v0.1.5/v0.1.6 diagnostic logging is retained.
* **Added: pointer + caret feedback.** Hover is now tracked (`WM_MOUSEMOVE` hit-testing + `TrackMouseEvent` leave): Send fills with a brighter crimson (`#E84A5C`) while hovered or pressed, the input border brightens while hovered (focused crimson stays strongest), and the collapse chevron brightens while hovered. Send shows a pressed state between mouse-down and mouse-up. The caret now blinks (530 ms timer while the popup is visible and focused) in both the empty and non-empty focused input. An empty submit now also shows a visible **"Type a message first"** status in the popup, not just a log line.

## 0.1.6 — 2026-12-01

* **Field diagnosis from the v0.1.5 `run.log`:** the mouse path is fully proven (mousemove delivered, hit tests return `HTCLIENT`, clicks arrive with correct hit verdicts) and show-time activation is proven (`SetForegroundWindow` succeeded, the popup owned foreground and focus, no focus loss during interaction) — but **zero `WM_KEYDOWN`/`WM_CHAR` messages ever arrived** while the popup was being used, so typing could not work. Two feedback failures compounded it: clicking the input box changed nothing visible (the input was already flagged focused and the empty state drew no caret), and clicking Send with an empty input silently did nothing.
* **Fixed: every popup click now grabs keyboard focus.** Except for the collapse button (which hides), each click first calls `SetForegroundWindow` + `SetFocus`, marks the input focused, and logs the before/after foreground/focus proof (`click focus grab: ...`), so focus is re-established at the moment of interaction instead of relying on show-time focus alone.
* **Fixed: visible caret in the empty input.** When the input is empty and focused, the paint path now draws a `|` caret with the placeholder shifted right beside it; unfocused still shows the placeholder alone.
* **Added: submit verdict logging.** `submit_current_input` now logs `submit: ignored (already sending)`, `submit: ignored (input empty)`, or `submit: sending len={n}` (character count only, never content), so a Send click always leaves a trace. All v0.1.5 diagnostic logging is retained to verify this fix in the field.

## 0.1.5 — 2026-12-01

* **Diagnostic build for the "popup does not respond to interaction" field report on v0.1.4.** v0.1.4's rendering is field-verified (full UI drawn, first paint presented), but clicks and typing did nothing even though the popup held keyboard focus. A static audit of the input path found no defect, so this build instruments it — the next `run.log` will show exactly which input messages arrive and what they do:
  * Every popup click is logged with its coordinates, the client size, and the hit verdict (`collapse` / `send` / `input` / `no hitbox`), logged before acting.
  * Every key press is logged: `WM_KEYDOWN` by virtual-key code, and `WM_CHAR` by codepoint only (accepted and rejected) — the composed input text is never logged, per the standing no-chat-content-in-log rule.
  * `WM_NCHITTEST` return values are logged for the first 20 invocations (bounded), showing whether points are classified `HTCLIENT` or unexpectedly `HTCAPTION`/`HTTRANSPARENT`.
  * Each popup show logs the `SetForegroundWindow`/`SetFocus` results and whether the window actually owns the foreground and the focus afterwards.
  * The first `WM_MOUSEMOVE` delivered to the popup window itself is logged once, proving mouse delivery to the window (separate from tray callbacks).
* **Changed: clicks explicitly activate the popup.** A new `WM_MOUSEACTIVATE` handler returns `MA_ACTIVATE`, so a mouse click activates the window instead of relying on the show path alone.

## 0.1.4 — 2026-12-01

* **Fixed: crash at first frame (field report on v0.1.3).** The `ID2D1RenderTarget` vtable map was re-counted directly from the SDK header (`d2d1.h`, `ID2D1RenderTargetVtbl`): both earlier maps missed `PushAxisAlignedClip` (45) and `PopAxisAlignedClip` (46) between `RestoreDrawingState` and `Clear`, shifting everything after them by one. Corrected slots: DrawText 28 → 27, Clear 46 → 47, BeginDraw 47 → 48, EndDraw 48 → 49. (v0.1.1 was black because its EndDraw slot was really Clear; v0.1.3 crashed because its DrawText slot was really DrawTextLayout.) The full verified map is now written out in the `src/renderer.rs` header comment.

## 0.1.3 — 2026-12-01

* **Session logger: `data\run.log`, with redaction.** The diagnostic log (introduced in v0.1.1 as `chatjimmy.log`) is now the session log `data\run.log` — same timestamped actions/errors, 512 KB rotation (to `run.log.old`), and the tray `Open Log File` item, `--help`, and docs point at the new name; an old `chatjimmy.log` is left untouched. Every line now passes through a hand-rolled redactor in the write path (no new dependencies): values of sensitive keys (`password`, `token`, `api_key`, `secret`, `authorization`, `cookie`, `session`, and similar) in `key=value` / `key: value` pairs and URL query parameters, plus `Bearer` / `Basic` credentials anywhere in a line, are replaced with `***`. Chat content is still never logged (lengths only); redaction is defence-in-depth.
* **Added: crash / error exit handler (GUI only).** A panic hook and a `SetUnhandledExceptionFilter` handler (which logs the exception code, then returns `EXCEPTION_CONTINUE_SEARCH`) flag the run as fatal, as do window-creation failure, tray-icon registration failure, and renderer initialisation failure. When the run is flagged fatal, the app automatically opens `run.log` in the default text editor — from the panic hook / exception filter themselves (the release profile is `panic = abort`, so waiting for `main` to return would be too late), or at the end of `main` for error exits that shut down normally — at most once per process. A clean exit via the tray menu never opens the editor, and the headless/CLI paths never install the handlers.

## 0.1.2 — 2026-12-01

*Note: v0.1.2 was not separately released — v0.1.3 supersedes it.*

* **Fixed: popup rendered solid black (field report on v0.1.1).** Four hand-rolled `ID2D1RenderTarget` vtable slots in the renderer were off by one against the real `d2d1.h` layout: DrawText was calling a DrawBitmap overload (27 → 28), Clear was calling RestoreDrawingState (45 → 46), BeginDraw was calling Clear (46 → 47), and EndDraw was calling BeginDraw (47 → 48) — so no frame was ever presented. All slots re-verified against the SDK header map.
* **Added: renderer logging.** Renderer creation (success, or the failing step + HRESULT), render-target creation/recreation, the first presented frame, and every EndDraw failure are now written to `data\chatjimmy.log`; a renderer that fails to initialise in the paint handler logs there too instead of failing silently.
* **Fixed: log flooding.** Tray `WM_MOUSEMOVE` hover callbacks are no longer logged line-by-line (they filled v0.1.1 field logs); all other tray callbacks, including the first-callback heartbeat, are still logged.

## 0.1.1 — 2026-12-01

* **Fixed: tray icon appeared but the app was frozen (field report).** Root cause: the UI thread held the app-state mutex across Win32 calls that synchronously re-enter the window procedure (`ShowWindow`/`SetFocus` at launch, `TrackPopupMenu` for the tray menu), whose handlers tried to lock the same non-reentrant mutex — a self-deadlock. All handlers now follow a strict lock discipline: lock briefly, update plain state, drop the lock, then make Win32 calls. The tray icon, popup toggle, and context menu work again.
* **Added: diagnostic log file.** Everything important is logged with timestamps to `data\chatjimmy.log` next to the executable (startup/config, tray registration, every tray callback and menu command, popup show/hide with reason, focus changes, chat send/reply lengths — never message content). The file rotates to `chatjimmy.log.old` past 512 KB. Local only, no telemetry. New tray menu item: `Open Log File`. If something misbehaves, attach this file to the report.
* **Added: application icon.** The exe now carries a charcoal/crimson `J` icon (same artwork as the tray icon) for Explorer, the taskbar, and Alt-Tab, and the window class uses it too.

## 0.1.0 — 2026-12-01

* Initial release: minimalist charcoal-and-crimson Windows tray client for chatjimmy.ai.
* Borderless rounded popup anchored above the taskbar work area, Per-Monitor V2 DPI aware, DWM dark mode + rounded corners.
* Programmatic charcoal/crimson `J` tray icon with `TaskbarCreated` re-registration; left-click toggles the popup, right-click opens the native menu (Show / Hide, Clear Chat, Open Config, Exit).
* Direct2D/DirectWrite notification-card UI: header, right/left crimson-bordered bubbles with wheel scrolling, inline status notice, auto-focus input (`Enter` send, `Shift+Enter` newline, `Esc` hide, `Ctrl+L` clear) and crimson Send button.
* ChatJimmy HTTP client (`ureq`/`rustls`): `<|stats|>` stripping, plain-text and SSE response parsing, worker-thread requests with UI-thread completion, draft preserved on failure.
* Portable-first storage: `data\config.toml` (+ optional `data\history.json`) with atomic writes; single-instance mutex; `--headless`, `--help`, `--clean`/`--uninstall` CLI.
* Release assets: `ChatJimmyTray-v0.1.0-x64-Setup.exe` (per-user NSIS installer; uninstaller preserves `data\`) + `ChatJimmyTray-v0.1.0-x64-Portable.zip` + `SHA256SUMS.txt`.
* Windows runtime: Unverified (built/linked and gated on a Linux host for the windows-gnu target; not yet run on a physical Windows machine).
