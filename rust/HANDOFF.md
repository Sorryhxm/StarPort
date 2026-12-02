# Handoff

**Where it stands (2026-12-03):** Wave S passed (GO, ADR-015); Wave 0 (`checksum`, `clip`) and Wave 1
(`rust/starport-core`: tools, media, download, preview) done, ADR-016 and ADR-017. Wave 2 `youtube-pot` done:
`starport-core::youtube` + Tauri adapter `rust/starport-webview`, live PASS. Decisions ADR-001 to ADR-014 accepted, research for
`electron` and `electron-updater` written, no unit ported, fallback rate 100% (everything still JS).

**Next:** JS runtime decided (ADR-018, `tools::install_deno`). Updater key ready (ADR-019) and no bridge (ADR-020): all open questions in [MAP.md](MAP.md) answered;
then Wave 3 (shell, youtube-signin, migration, updater) after the user's go-ahead. The shell must
prevent `ExitRequested { code: None }` exits caused by hidden YouTube pages closing (see
`starport-webview/src/bin/live_pot.rs`). Live checks: `cd rust/starport-core; $env:STARPORT_YTDLP=...;
cargo test -- --ignored` and `cd rust/starport-webview; cargo run --bin live_pot`.

**Broken or in progress:** nothing.

Load the `rust-anything` skill and follow its `whole-app.md`.
