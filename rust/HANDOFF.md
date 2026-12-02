# Handoff

**Where it stands (2026-12-03):** Wave S passed (GO, ADR-015); Wave 0 (`checksum`, `clip`) and Wave 1
(`rust/starport-core`: tools, media, download, preview) done, ADR-016 and ADR-017. Decisions ADR-001 to ADR-014 accepted, research for
`electron` and `electron-updater` written, no unit ported, fallback rate 100% (everything still JS).

**Next:** Wave 2 `youtube-pot` in [MAP.md](MAP.md), after the user's go-ahead: implement
`download::Youtube` (PO Token server + guest cookies) using the Wave S store-and-poll pattern.
Live tests: `cd rust/starport-core; $env:STARPORT_YTDLP=...; cargo test -- --ignored`.

**Broken or in progress:** nothing.

Load the `rust-anything` skill and follow its `whole-app.md`.
