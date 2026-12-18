# Changelog

## [Unreleased]

### Added
-

### Changed
- Setup is now built with CrimsonInstall 0.17.0.

- **Releases are tag-only now.** Pushing a version tag runs the
  release workflow: it checks the tag against the Cargo.toml
  version, downloads the pinned CrimsonInstall packager, runs
  `scripts/build-release.ps1`, and creates the release with this
  version's changelog section as the notes. Nothing is built or
  uploaded by hand.

### Deprecated
-

### Removed
-

### Fixed
-

### Security
-

## [0.2.3] - 2026-12-02

### Added
-

### Changed
- Installer-only release: the app is unchanged from 0.2.2. The setup is re-packed with CrimsonInstall v0.7.1, which fixes three installer bugs found by running the 0.2.2 setup:
- **Welcome screen cleaned up.** The tagline sits under the program name in smaller text and wraps instead of running off the edge; the version is on its own line; the "View License Agreement" link is gone and the button is now called **Read License**; the crimson is darker.

### Deprecated
-

### Removed
-

### Fixed
- **Installer options work now.** The scope radios and checkboxes (Desktop shortcut, Start Menu shortcut, auto-start, tray options) never held a checked state, so the installer showed no marks and silently ignored the choices at install time. Choices now register and show bold marks — a solid dot in the chosen radio, a white check on crimson in a ticked box.
- **The installer shows the ChatJimmy icon** in its title bar and the taskbar (the packed icon was previously hidden from Windows by a resource-ordering bug in the packer).

### Security
-

## [0.2.2] - 2026-12-02

### Added
-

### Changed
- Redundancy pass, matched to a local tray app — no cloud, no new dependencies.

### Deprecated
-

### Removed
-

### Fixed
- **Corrupt config/history no longer lose data.** Every save snapshots the previous *valid* file to `config.toml.bak` / `history.json.bak`. On load, a corrupt or missing main file is recovered from the backup; with no valid backup, the corrupt bytes are quarantined to `.bad` instead of being silently overwritten, and a warning is logged.
- **Partial configs keep their settings.** `AppConfig` now defaults field-by-field: a config missing one field fills it from defaults instead of failing the whole parse and resetting everything.
- **Atomic writes harden on Windows.** The rename step retries briefly when the target is momentarily locked (antivirus, second instance), and temp files left by a crashed run are swept on load.
- **Transient send failures retry.** `send_chat` makes up to 3 attempts with backoff (400 ms, then 1.2 s + jitter) on transport errors, HTTP 429/5xx, and empty 200 bodies. Other HTTP errors fail immediately. Each retry is logged (lengths/metadata only, as always).

  Test the fallbacks: corrupt `data\config.toml` while a `.bak` exists → the backup settings come back; corrupt both → `config.toml.bad` holds the bad bytes and defaults load; stop the network mid-send → the send retries before failing.

### Security
-

## [0.2.1] - 2026-12-01

### Added
-

### Changed
- **Setup packager switched from NSIS to CrimsonInstall.** `scripts/build-release.ps1` now packs `ChatJimmyTray-v<Version>-x64-Setup.exe` with CrimsonInstall (`packaging/installer.toml`) instead of `makensis`: the project's VERSIONINFO and `assets/icon.ico` are stamped into the installer, the payload bundle is appended, and the script inspect-verifies the stamped identity (program name, version, publisher) before writing `SHA256SUMS.txt`. The installer offers the same startup options as before (start with Windows / run in tray / start minimized, all off by default). Release shape is unchanged: Setup.exe + Portable.zip + SHA256SUMS.txt. `installer/ChatJimmyTray-Setup.nsi` is kept in the tree, superseded, for reference. Proof pack + inspect output from the v0.2.0 portable payload lives in `packaging/proof/`. No application code changes.

### Deprecated
-

### Removed
-

### Fixed
-

### Security
-

## [0.2.0] - 2026-12-01

### Added
-

### Changed
- A directed cleanup/architecture release: no new features; the keyboard
  workaround is removed, text layout becomes exact, request races are
  closed, file/log/build hardening lands, and `main.rs` is modularized.
- **Real DirectWrite text layout.** Bubble heights are measured with
  `IDWriteFactory::CreateTextLayout` (vtable slot 18) +
  `IDWriteTextLayout::GetMetrics` (slot 60, both re-counted from the
  SDK headers) using the same formats paint draws with. The 260 px
  bubble cap is gone, and `paint` and `WM_MOUSEWHEEL` share one
  measuring path (`Renderer::content_height`), so scroll bounds are
  exact. The chat region and the input text are clipped with
  `PushAxisAlignedClip` / `PopAxisAlignedClip` (slots 45/46); long
  input keeps its tail (and the caret) visible by shifting the draw
  rect by the measured overflow. The seven solid-color brushes are
  cached on the renderer — created with the render target, released
  before it — instead of being created and released on every paint.
- **Modularized `main.rs`.** Windowing/message loop moved to
  `src/window.rs` (owns `AppState`), HKCU Run autostart to
  `src/autostart.rs`, and CLI parsing/dispatch to `src/cli.rs`;
  `main.rs` is now entry + module wiring. All CLI flags
  (`--headless`, `--set-autostart`, `--set-start-minimized`,
  `--clean`, `--help`), single-instance behavior, lock discipline,
  and the redacting `data/run.log` logger are unchanged.

### Deprecated
-

### Removed
- **Removed the `WH_KEYBOARD_LL` hook workaround.** The low-level
  keyboard hook, `WM_LLKEY`, the 60 ms `TIMER_LLFALLBACK` drain,
  `pending_ll` / `recent_real_keys`, and `synthesize_ll_key` (with its
  scan-code packing and `ToUnicodeEx` thread-state mutation) are gone.
  Typing relies on the standard `WM_KEYDOWN` / `WM_SYSKEYDOWN` +
  `WM_CHAR` path on the popup, which every show and every
  `WM_LBUTTONDOWN` explicitly activates and focuses
  (`SetForegroundWindow` + `SetFocus`, never with the state lock held).

### Fixed
- **Focus-loss hide race guarded.** Opening the tray context menu or
  an external editor (Open Log File / Open Config) no longer races the
  120 ms focus-loss hide: new `suppress_focus_hide` / `menu_open`
  state makes `WM_KILLFOCUS` and the `TIMER_HIDE_DEBOUNCE` fire skip
  (and consume) a hide caused by our own menu/editor.
- **`WM_DPICHANGED` handled.** The window applies the system-suggested
  rect from `lparam` via `SetWindowPos` and drops the render target,
  so moving the popup across monitors with different DPI scales
  cleanly.
- **Async request races closed.** `send_chat` reuses one shared
  `ureq::Agent` (`OnceLock`) and no longer serializes a null
  `attachment`. Every submit and every Clear Chat bumps a monotonic
  `request_id`; `WM_CHAT_REPLY` / `WM_CHAT_ERROR` carry it in
  `wparam` and stale deliveries are freed, logged
  (`chat reply ignored (stale id)` / `chat error ignored (stale id)`),
  and dropped — a late answer can no longer append to a cleared
  conversation. The error payload is a typed `ChatErrorMsg` struct
  instead of a separator-packed string, and when the user typed new
  text while waiting, the failed draft is prepended to it instead of
  being discarded.

### Security
- **Hardening.** `write_atomic` uses a unique temp file per write
  (`<name>.<pid>.<counter>.tmp`, same directory) instead of a fixed
  `.tmp` name. The log redactor treats a quote preceded by an odd run
  of backslashes as escaped, so escaped quotes inside JSON/key-value
  secrets no longer truncate the redaction (unit-tested).
  `ShellExecuteW("open", ...)` is consolidated into one shared helper
  (`log::open_with_default_app`). `build.rs` formats the manifest
  version from `CARGO_PKG_VERSION`; `scripts/build-release.ps1` reads
  the version from `Cargo.toml`, passes `/DVERSION` to makensis, and
  restores the caller's `$env:RUSTFLAGS` after building.

## [0.1.10] - 2026-12-01

### Added
-

### Changed
-

### Deprecated
-

### Removed
-

### Fixed
- **Fixed: busy cursor over the whole popup (field report on v0.1.9).** The mouse cursor showed the busy (app-starting) cursor over every part of the window. Root cause: the window class was registered with `hCursor: null_mut()` and the app has no `WM_SETCURSOR` handler, so the busy cursor Windows shows while an app launches was never replaced over this window. **Fix:** the class is now registered with the standard arrow cursor — `hCursor: LoadCursorW(null_mut(), IDC_ARROW)` — a one-line change; no other behavior changes.

### Security
-

## [0.1.9] - 2026-12-01

### Added
- **Paint proof log.** Each `WM_PAINT` that sees a changed message count logs `paint: drawing {n} message(s)` (once per change), so the next field log proves the bubbles are actually being painted.

### Changed
-

### Deprecated
-

### Removed
-

### Fixed
- **Fixed: sent message and reply never appeared in the window (field report on v0.1.8).** The v0.1.8 field log proved the round trip works end to end — `submit: sending len=5`, `chat reply: len=32`, `chat reply delivered to UI: len=32` — yet the chat area stayed blank. Root cause: submit and the reply handler set `scroll_offset = 1e6` as a scroll-to-bottom sentinel, and `paint` started the history at `y = chat_area.top + 6 - scroll_offset` (≈ −999,948), re-anchoring only when the estimated content height overflowed the view. Any conversation that fits the view therefore painted every bubble ~1e6 px above the manual clip test, so nothing drew — and the placeholder only draws when there are no messages, so the area went blank from the first send onward. **Fix:** the per-message height estimate is now `renderer::estimate_content_height` (shared with the wheel handler), and the sentinel anchors to the bottom only on overflow; when the content fits, the history draws from the top exactly like offset 0.
- **Fixed: mouse wheel was dead after a send.** From the 1e6 sentinel, any wheel step stayed ≥ 1e5 and paint stayed bottom-anchored. The `WM_MOUSEWHEEL` handler now converts the sentinel to the effective scroll (overflow = total − view height, floored at 0) before applying the delta, and clamps to that maximum.
- **LL-hook drain skips pure modifiers.** The drain no longer tries to synthesize Shift / Control / Alt presses (vk 0x10, 0x11, 0x12, 0xA0–0xA5): the hook reports e.g. left Shift as 0xA0 while `WM_KEYDOWN` reports 0x10, so the delivered check missed and Shift "synthesized" to `no char` log noise. Modifiers have no standalone effect in the normal key path, and combos still work because synthesizing the real key reads live keyboard state.

### Security
-

## [0.1.8] - 2026-12-01

### Added
- **Installer: new "Startup options" page** (nsDialogs, after the directory page) with two unchecked-by-default checkboxes — "Start ChatJimmy Tray when I sign in to Windows" and "Start minimized in the system tray". Only checked options are applied, by running the freshly installed exe's own CLI (`--set-autostart on` / `--set-start-minimized on`), so upgrades with both unchecked keep existing settings and no settings logic lives in the installer. The uninstaller now also removes the `ChatJimmy Tray` HKCU Run value if present (the `data\` folder is still preserved).
- **Tray menu: "Start with Windows" and "Start minimized" toggles.** The right-click menu gains two checkable items reflecting live state: autostart is read from the HKCU `...\CurrentVersion\Run` value `ChatJimmy Tray` (never cached in config), and start-minimized is the new `start_minimized` config flag (default `false`, persisted atomically; older config files without the field still parse). With start-minimized on, the app launches into the tray without showing the popup (`startup: start_minimized=true, staying in tray`).
- **CLI parity: `--set-autostart on|off` and `--set-start-minimized on|off`.** Each works alone or combined in one invocation, prints the resulting state, and exits 0 — settings-only, with no GUI and no single-instance lock, so they are safe to run while the tray app is open (and are exactly what the installer calls).

### Changed
- **Installer: the Setup executable now carries the app icon.** The NSIS script (NSIS, as before) sets `Icon` / `UninstallIcon` from `assets/icon.ico`, so both the installer and the uninstaller show the charcoal/crimson J.

### Deprecated
-

### Removed
-

### Fixed
- **Fixed: every letter typed twice (field report on v0.1.7).** Typing works in v0.1.7 — but each key landed twice ("HHeelllloo"), once via the real `WM_KEYDOWN`/`WM_CHAR` path and once via the LL-hook fallback. Root cause: the v0.1.7 fallback deduped at `WM_LLKEY` handling time, but the low-level hook fires *before* the real key is even posted to the message queue, so the matching real `WM_KEYDOWN` usually had not been dispatched yet when the check ran. **The fallback is now delayed:** `WM_LLKEY` only queues the press; a 60 ms timer (`TIMER_LLFALLBACK`) drains the queue and synthesizes solely for presses with no real `WM_KEYDOWN` (same vk, timestamped at or after the press) recorded in the meantime. Real deliveries are now tracked as a small timestamped list (`recent_real_keys`, pruned to 500 ms). If the popup hides before the drain, queued presses are dropped. All hook logging is retained (`llkey: ... (queued for delayed fallback check)`, `llkey fallback: synthesizing ...`).

### Security
-

## [0.1.7] - 2026-12-01

### Added
- **Added: low-level keyboard hook — diagnostic + fallback input (GUI only).** A `WH_KEYBOARD_LL` hook is installed after window creation (`llhook: installed ok` is logged; install failure logs the `GetLastError`). The proc does the minimum an LL hook may do: when a key-down arrives while the popup is the foreground window and visible, it posts the key (vk + scan code + extended flag) to the popup as `WM_LLKEY` and always calls the next hook. The `WM_LLKEY` handler logs `llkey: vk=...` and dedupes against real `WM_KEYDOWN` deliveries: if the same vk arrived through the normal path within the last 120 ms, nothing more happens. Otherwise it logs `llkey fallback: synthesizing ...` and synthesizes the key's effect with the same semantics as the normal path — Esc hides, Ctrl+L clears, Enter submits (Shift+Enter newline), Backspace deletes, and other keys are translated to characters with `ToUnicodeEx` against the current keyboard layout/state and appended to the input (`llkey fallback: char ...` per character, codepoint only). The hook is removed best-effort before exit. All v0.1.5/v0.1.6 diagnostic logging is retained.
- **Added: pointer + caret feedback.** Hover is now tracked (`WM_MOUSEMOVE` hit-testing + `TrackMouseEvent` leave): Send fills with a brighter crimson (`#E84A5C`) while hovered or pressed, the input border brightens while hovered (focused crimson stays strongest), and the collapse chevron brightens while hovered. Send shows a pressed state between mouse-down and mouse-up. The caret now blinks (530 ms timer while the popup is visible and focused) in both the empty and non-empty focused input. An empty submit now also shows a visible **"Type a message first"** status in the popup, not just a log line.

### Changed
- **Field diagnosis from the v0.1.6 `run.log` (+ SEAN's report "it didn't let me type"):** the popup provably holds foreground + keyboard focus at show time and at every click (`click focus grab` lines: before/after foreground and focus all true), the mouse path works, and Send fires (`submit: ignored (input empty)`) — but **zero `WM_KEYDOWN`/`WM_CHAR` messages ever reach the app** (both handlers log unconditionally; the shipped exe was string-verified to contain the logging; the logger flushes per write). Keystrokes are lost before the app's message queue despite proven focus. Compounding it, clicks gave zero visual feedback — no hover/pressed states, a static caret, and an empty submit showed nothing — so the window read as frozen.

### Deprecated
-

### Removed
-

### Fixed
-

### Security
-

## [0.1.6] - 2026-12-01

### Added
- **Added: submit verdict logging.** `submit_current_input` now logs `submit: ignored (already sending)`, `submit: ignored (input empty)`, or `submit: sending len={n}` (character count only, never content), so a Send click always leaves a trace. All v0.1.5 diagnostic logging is retained to verify this fix in the field.

### Changed
- **Field diagnosis from the v0.1.5 `run.log`:** the mouse path is fully proven (mousemove delivered, hit tests return `HTCLIENT`, clicks arrive with correct hit verdicts) and show-time activation is proven (`SetForegroundWindow` succeeded, the popup owned foreground and focus, no focus loss during interaction) — but **zero `WM_KEYDOWN`/`WM_CHAR` messages ever arrived** while the popup was being used, so typing could not work. Two feedback failures compounded it: clicking the input box changed nothing visible (the input was already flagged focused and the empty state drew no caret), and clicking Send with an empty input silently did nothing.

### Deprecated
-

### Removed
-

### Fixed
- **Fixed: every popup click now grabs keyboard focus.** Except for the collapse button (which hides), each click first calls `SetForegroundWindow` + `SetFocus`, marks the input focused, and logs the before/after foreground/focus proof (`click focus grab: ...`), so focus is re-established at the moment of interaction instead of relying on show-time focus alone.
- **Fixed: visible caret in the empty input.** When the input is empty and focused, the paint path now draws a `|` caret with the placeholder shifted right beside it; unfocused still shows the placeholder alone.

### Security
-

## [0.1.5] - 2026-12-01

### Added
- **Diagnostic build for the "popup does not respond to interaction" field report on v0.1.4.** v0.1.4's rendering is field-verified (full UI drawn, first paint presented), but clicks and typing did nothing even though the popup held keyboard focus. A static audit of the input path found no defect, so this build instruments it — the next `run.log` will show exactly which input messages arrive and what they do:
  * Every popup click is logged with its coordinates, the client size, and the hit verdict (`collapse` / `send` / `input` / `no hitbox`), logged before acting.
  * Every key press is logged: `WM_KEYDOWN` by virtual-key code, and `WM_CHAR` by codepoint only (accepted and rejected) — the composed input text is never logged, per the standing no-chat-content-in-log rule.
  * `WM_NCHITTEST` return values are logged for the first 20 invocations (bounded), showing whether points are classified `HTCLIENT` or unexpectedly `HTCAPTION`/`HTTRANSPARENT`.
  * Each popup show logs the `SetForegroundWindow`/`SetFocus` results and whether the window actually owns the foreground and the focus afterwards.
  * The first `WM_MOUSEMOVE` delivered to the popup window itself is logged once, proving mouse delivery to the window (separate from tray callbacks).

### Changed
- **Changed: clicks explicitly activate the popup.** A new `WM_MOUSEACTIVATE` handler returns `MA_ACTIVATE`, so a mouse click activates the window instead of relying on the show path alone.

### Deprecated
-

### Removed
-

### Fixed
-

### Security
-

## [0.1.4] - 2026-12-01

### Added
-

### Changed
-

### Deprecated
-

### Removed
-

### Fixed
- **Fixed: crash at first frame (field report on v0.1.3).** The `ID2D1RenderTarget` vtable map was re-counted directly from the SDK header (`d2d1.h`, `ID2D1RenderTargetVtbl`): both earlier maps missed `PushAxisAlignedClip` (45) and `PopAxisAlignedClip` (46) between `RestoreDrawingState` and `Clear`, shifting everything after them by one. Corrected slots: DrawText 28 → 27, Clear 46 → 47, BeginDraw 47 → 48, EndDraw 48 → 49. (v0.1.1 was black because its EndDraw slot was really Clear; v0.1.3 crashed because its DrawText slot was really DrawTextLayout.) The full verified map is now written out in the `src/renderer.rs` header comment.

### Security
-

## [0.1.3] - 2026-12-01

### Added
- **Added: crash / error exit handler (GUI only).** A panic hook and a `SetUnhandledExceptionFilter` handler (which logs the exception code, then returns `EXCEPTION_CONTINUE_SEARCH`) flag the run as fatal, as do window-creation failure, tray-icon registration failure, and renderer initialisation failure. When the run is flagged fatal, the app automatically opens `run.log` in the default text editor — from the panic hook / exception filter themselves (the release profile is `panic = abort`, so waiting for `main` to return would be too late), or at the end of `main` for error exits that shut down normally — at most once per process. A clean exit via the tray menu never opens the editor, and the headless/CLI paths never install the handlers.

### Changed
-

### Deprecated
-

### Removed
-

### Fixed
-

### Security
- **Session logger: `data\run.log`, with redaction.** The diagnostic log (introduced in v0.1.1 as `chatjimmy.log`) is now the session log `data\run.log` — same timestamped actions/errors, 512 KB rotation (to `run.log.old`), and the tray `Open Log File` item, `--help`, and docs point at the new name; an old `chatjimmy.log` is left untouched. Every line now passes through a hand-rolled redactor in the write path (no new dependencies): values of sensitive keys (`password`, `token`, `api_key`, `secret`, `authorization`, `cookie`, `session`, and similar) in `key=value` / `key: value` pairs and URL query parameters, plus `Bearer` / `Basic` credentials anywhere in a line, are replaced with `***`. Chat content is still never logged (lengths only); redaction is defence-in-depth.

## [0.1.2] - 2026-12-01

### Added
- **Added: renderer logging.** Renderer creation (success, or the failing step + HRESULT), render-target creation/recreation, the first presented frame, and every EndDraw failure are now written to `data\chatjimmy.log`; a renderer that fails to initialise in the paint handler logs there too instead of failing silently.

### Changed
- *Note: v0.1.2 was not separately released — v0.1.3 supersedes it.*

### Deprecated
-

### Removed
-

### Fixed
- **Fixed: popup rendered solid black (field report on v0.1.1).** Four hand-rolled `ID2D1RenderTarget` vtable slots in the renderer were off by one against the real `d2d1.h` layout: DrawText was calling a DrawBitmap overload (27 → 28), Clear was calling RestoreDrawingState (45 → 46), BeginDraw was calling Clear (46 → 47), and EndDraw was calling BeginDraw (47 → 48) — so no frame was ever presented. All slots re-verified against the SDK header map.
- **Fixed: log flooding.** Tray `WM_MOUSEMOVE` hover callbacks are no longer logged line-by-line (they filled v0.1.1 field logs); all other tray callbacks, including the first-callback heartbeat, are still logged.

### Security
-

## [0.1.1] - 2026-12-01

### Added
- **Added: diagnostic log file.** Everything important is logged with timestamps to `data\chatjimmy.log` next to the executable (startup/config, tray registration, every tray callback and menu command, popup show/hide with reason, focus changes, chat send/reply lengths — never message content). The file rotates to `chatjimmy.log.old` past 512 KB. Local only, no telemetry. New tray menu item: `Open Log File`. If something misbehaves, attach this file to the report.
- **Added: application icon.** The exe now carries a charcoal/crimson `J` icon (same artwork as the tray icon) for Explorer, the taskbar, and Alt-Tab, and the window class uses it too.

### Changed
-

### Deprecated
-

### Removed
-

### Fixed
- **Fixed: tray icon appeared but the app was frozen (field report).** Root cause: the UI thread held the app-state mutex across Win32 calls that synchronously re-enter the window procedure (`ShowWindow`/`SetFocus` at launch, `TrackPopupMenu` for the tray menu), whose handlers tried to lock the same non-reentrant mutex — a self-deadlock. All handlers now follow a strict lock discipline: lock briefly, update plain state, drop the lock, then make Win32 calls. The tray icon, popup toggle, and context menu work again.

### Security
-

## [0.1.0] - 2026-12-01

### Added
- Initial release: minimalist charcoal-and-crimson Windows tray client for chatjimmy.ai.
- Borderless rounded popup anchored above the taskbar work area, Per-Monitor V2 DPI aware, DWM dark mode + rounded corners.
- Programmatic charcoal/crimson `J` tray icon with `TaskbarCreated` re-registration; left-click toggles the popup, right-click opens the native menu (Show / Hide, Clear Chat, Open Config, Exit).
- Direct2D/DirectWrite notification-card UI: header, right/left crimson-bordered bubbles with wheel scrolling, inline status notice, auto-focus input (`Enter` send, `Shift+Enter` newline, `Esc` hide, `Ctrl+L` clear) and crimson Send button.
- ChatJimmy HTTP client (`ureq`/`rustls`): `<|stats|>` stripping, plain-text and SSE response parsing, worker-thread requests with UI-thread completion, draft preserved on failure.
- Portable-first storage: `data\config.toml` (+ optional `data\history.json`) with atomic writes; single-instance mutex; `--headless`, `--help`, `--clean`/`--uninstall` CLI.
- Release assets: `ChatJimmyTray-v0.1.0-x64-Setup.exe` (per-user NSIS installer; uninstaller preserves `data\`) + `ChatJimmyTray-v0.1.0-x64-Portable.zip` + `SHA256SUMS.txt`.

### Changed
- Windows runtime: Unverified (built/linked and gated on a Linux host for the windows-gnu target; not yet run on a physical Windows machine).

### Deprecated
-

### Removed
-

### Fixed
-

### Security
-
