# ChatJimmy Tray — Project Rules

## Project Manifest
- Tier: t1b (GUI/tray utility)
- Prompt in force: Elite Software Master Prompt v1.1 + Adaptive Engineering Contract V4.0
- Stack: Rust, windows-sys 0.59 only (no `windows` crate), hand-rolled Direct2D/DirectWrite COM vtables in `src/renderer.rs`, ureq/rustls
- Build: `cargo build --release --target x86_64-pc-windows-msvc` with `RUSTFLAGS="-C target-feature=+crt-static"` (release route: `scripts/build-release.ps1` on Windows/CI; on this Linux VM the link/verify target is `x86_64-pc-windows-gnu`)
- Full gate: `cargo test` (host) + `cargo check --target x86_64-pc-windows-gnu` + `cargo clippy --target x86_64-pc-windows-gnu -- -D warnings`
- Release shape: exactly one Setup.exe (per-user CrimsonInstall, `packaging/installer.toml`) + one Portable zip + SHA256SUMS.txt; no GitHub Release/tag without SEAN's say-so (first release approved by SEAN and shipped 2026-12-01; v0.1.1 tray-freeze fix + log + icon built at SEAN's direction 2026-12-01, release pending his tap)
- Special rules: zero telemetry, portable-first `data/` storage with atomic writes, single-instance mutex, no new external dependencies without SEAN's explicit approval
