# Handoff

**Where it stands (2026-12-03):** Wave S passed (GO, ADR-015); Wave 0 (`checksum`, `clip`) and Wave 1
(`rust/starport-core`: tools, media, download, preview) done, ADR-016 and ADR-017. Wave 2 `youtube-pot` done:
`starport-core::youtube` + Tauri adapter `rust/starport-webview`, live PASS. Decisions ADR-001 to ADR-014 accepted, research for
`electron` and `electron-updater` written, no unit ported, fallback rate 100% (everything still JS).

**Next:** All waves built. To release: merge `rust` into `main`, push, then push tag `v2.0.0`;
`release.yml` makes a signed DRAFT release; check it, then publish. Person checks still open: YouTube
sign-in, folder picker, open/reveal, notifications, Electron data import on a real 1.x install.
Run the app on a throwaway profile: `$env:STARPORT_DATA=<temp>; cargo run` in `rust/starport-app`.

**Broken or in progress:** nothing.

Load the `rust-anything` skill and follow its `whole-app.md`.
