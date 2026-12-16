# ChatJimmy Tray — Project Rules

## Project Manifest
- Tier: t1b (GUI/tray utility)
- Prompt in force: Elite Software Master Prompt v1.1 + Adaptive Engineering Contract V4.0
- Stack: Rust, windows-sys 0.59 only (no `windows` crate), hand-rolled Direct2D/DirectWrite COM vtables in `src/renderer.rs`, ureq/rustls
- Build: `cargo build --release --target x86_64-pc-windows-msvc` with `RUSTFLAGS="-C target-feature=+crt-static"` (release route: `scripts/build-release.ps1` on Windows/CI; on this Linux VM the link/verify target is `x86_64-pc-windows-gnu`)
- Full gate: `cargo test` (host) + `cargo check --target x86_64-pc-windows-gnu` + `cargo clippy --target x86_64-pc-windows-gnu -- -D warnings`
- Release shape: exactly one Setup.exe (per-user CrimsonInstall, `packaging/installer.toml`) + one Portable zip + SHA256SUMS.txt; no GitHub Release/tag without SEAN's say-so (first release approved by SEAN and shipped 2026-12-01; v0.1.1 tray-freeze fix + log + icon built at SEAN's direction 2026-12-01, release pending his tap)
- Special rules: zero telemetry, portable-first `data/` storage with atomic writes, single-instance mutex, no new external dependencies without SEAN's explicit approval

<!-- toolbox-contract:begin -->
## Toolbox handoff

Use the [shared Toolbox guide](https://github.com/SeanShaffer88/aitools/blob/main/docs/LOCAL-TOOLBOX.md) before planning a build, test, package check, or release check. Use the project's own instructions and pinned tool versions first.

- On a configured Windows workbench, run the local Toolbox status check and use the relevant Headroom preflight before a large job. For GateRunner, preview the project gate, review its commands and checkout, then run the reviewed gate. Without the workbench, use the same repository-native commands and report which Toolbox checks were not run.
- Delegate only named, reviewed checks. Pass the checkout and revision, the files or fixture, the expected result, and the evidence to return. Use Toolbox handoff for supported offline evidence checks. Do not give another worker release, publish, credential, or cleanup authority through a handoff.
- Reuse PublishPilot for release-file verification, PortableProfiles for portable launcher checks, and the project's documented tools for native tests. A helper result is evidence for that check only; it cannot waive any required project or release gate.
<!-- toolbox-contract:end -->
