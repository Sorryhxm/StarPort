# StarPort Rust port: decisions

Architecture decision records for moving StarPort from Electron to Tauri 2 + Rust.
Numbered in order and never renumbered. A changed decision gets a new ADR that supersedes the old one.

## ADR-001: Tauri 2 with the existing web UI
Status: accepted (2026-12-03)
Context: StarPort's UI is plain HTML/CSS/JS (`index.html`, `renderer.js`) talking to `main.js` through
`preload.js`. rust-anything checks logic units by recorded cases; UI code is a `keep` unit.
Decision: Move the backend to Rust on Tauri 2. Keep the UI files; only the `window.api` bridge in
`preload.js` is replaced by Tauri `invoke`/events with the same method names and payloads.
Consequences: Same look; exe around 10 MB instead of about 100 MB. Native Rust UI (egui/iced) is ruled out.

## ADR-002: Keep every feature
Status: accepted (2026-12-03)
Context: The YouTube PO Token runs Google's BotGuard in a hidden Chromium window (`youtube-pot.js`).
Decision: Port every feature. Research PO Token in a hidden WebView2 window before porting that unit;
if it cannot work, the user decides again in a new ADR before anything is dropped.
Consequences: `youtube-pot` is a high-risk unit and waits for its research file.

## ADR-003: Equivalence bar
Status: accepted (2026-12-03)
Context: Video encoders are not byte-stable between builds.
Decision: Each IPC command and logic unit returns the same values as the JS original. Downloaded files
match in container, codecs and duration within 0.1 s, not byte for byte.
Consequences: Logic units use recorded cases; media checks use ffprobe.

## ADR-004: Keep user data
Status: accepted (2026-12-03)
Context: Users have tools in `%APPDATA%/StarPort/bin`, a cookie file, and history/settings in
Electron localStorage.
Decision: Keep the same data folder, tools and cookie file. On first launch, import history and
settings from the Electron localStorage once.
Consequences: Nobody reinstalls yt-dlp/FFmpeg or loses history.

## ADR-005: Release as 2.0.0 with Tauri's updater
Status: accepted (2026-12-03)
Context: electron-updater (`latest.yml`) and the Tauri updater (`latest.json` plus a signing key)
are not compatible.
Decision: Ship the Rust version as 2.0.0 with the Tauri updater. Electron 1.1.x users install 2.0.0
once by hand, guided by the existing "new version" button.
Consequences: A Tauri updater signing key is needed; the user keeps its private half.

## ADR-006: Windows x64 only
Status: accepted (2026-12-03)
Decision: Build and test Windows x64 only. macOS is out of scope for this port.

## ADR-007: Build on branch `rust`, switch when everything passes
Status: accepted (2026-12-03)
Decision: All port work lives in `rust/` on branch `rust`. `main` keeps shipping Electron releases
until the Rust app passes every check and the user approves the switch.

## ADR-008: Checkpoint after each wave
Status: accepted (2026-12-03)
Decision: Stop for the user's go-ahead after each wave of units in `MAP.md`.
