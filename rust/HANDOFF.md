# Handoff

**Where it stands (2026-12-03):** Wave S passed (GO, ADR-015); Wave 0 (`checksum`, `clip`) and Wave 1
(`rust/starport-core`: tools, media, download, preview) done, ADR-016 and ADR-017. Wave 2 `youtube-pot` done:
`starport-core::youtube` + Tauri adapter `rust/starport-webview`, live PASS. Decisions ADR-001 to ADR-014 accepted, research for
`electron` and `electron-updater` written, no unit ported, fallback rate 100% (everything still JS).

**Next:** Wave 3 built in `rust/starport-app` (see MAP.md for what ran). Person checks left: YouTube
sign-in, folder picker, open/reveal, notifications. Then Wave 4 (tests, GitHub Actions release per
ADR-019, 2.0.0 notes per ADR-020). Run the app on a throwaway profile: `$env:STARPORT_DATA=<temp>;
cargo run` in `rust/starport-app`; add `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9333`
to drive it over DevTools.

**Broken or in progress:** nothing.

Load the `rust-anything` skill and follow its `whole-app.md`.
