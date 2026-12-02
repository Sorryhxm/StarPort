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

## ADR-009: StarPort is a desktop app
Status: accepted (2026-12-03)
Context: `analyze --whole-app` reported shape "server" because of the PO Token HTTP server on
127.0.0.1 and HTTP servers in test scripts.
Decision: Treat StarPort as a desktop app. The PO Token server is one unit inside the app.
Consequences: The axum front door (`app front-door`) is not used.

## ADR-010: Port logic inside Electron first, swap to Tauri last
Status: accepted (2026-12-03)
Context: rust-anything bridges JS units through napi-rs, so ported units can run inside the
existing Electron app.
Decision: Port units to Rust and call them from Electron through napi-rs, keeping the app shippable
with a kill switch per unit. The Tauri shell replaces Electron in the last wave.
Consequences: Every unit is proven in the real app before the shell changes.

## ADR-011: test-*.js are tests, not units
Status: accepted (2026-12-03)
Decision: The 8 `test-*.js` files feed recorded cases and become Rust tests at the end; they are not
ported as units. 10 units remain.

## ADR-012: PO Token is checked by a real download
Status: accepted (2026-12-03)
Context: PO Tokens differ on every run, so they cannot be recorded and compared.
Decision: The `youtube-pot` unit passes when a real YouTube download succeeds with the token, as
`test-youtube-pot.js` does.

## ADR-013: Prototype the PO Token in Tauri before porting
Status: accepted (2026-12-03)
Context: research/electron.md: WebView2 does not await promises in `eval_with_callback`, and hidden
webviews are throttled on Windows with no Tauri switch to turn it off; BotGuard uses timers.
Decision: Wave S builds a throwaway Tauri app that mints a PO Token in a hidden webview and downloads
one YouTube video. Nothing else is ported until it passes. If it fails, the user decides in a new ADR.

## ADR-014: Identifier com.sorryhxm.starport, data stays in %APPDATA%\StarPort
Status: accepted (2026-12-03)
Context: Tauri warns on an identifier ending in `.app`; it stores data under the identifier.
Decision: Use `com.sorryhxm.starport`. The Rust side resolves its data folder to `%APPDATA%\StarPort`
itself, so tools, cookie files and history stay where Electron left them (ADR-004).

## ADR-015: Wave S result: go
Status: accepted (2026-12-03)
Context: `rust/spike-pot` ran the unchanged minter from `youtube-pot.js` in a hidden Tauri 2.13
webview (own data directory, plain user agent). It minted in 0.5-0.75 s, returned async results through
a window variable polled with `eval_with_callback`, served `/get_pot` to the bgutil plugin, and minted
again after 6 minutes hidden. A download that only a valid token unlocks could not be shown: the
original Electron pipeline fails the same `mweb` + `bv*+ba` case with yt-dlp 2026.11.23.
Decision: Continue the port. Wave 2 keeps a live download check (ADR-012) against whatever client
needs a token at that time.
Consequences: The PO Token unit keeps the store-and-poll pattern; no remote page gets IPC access.

## ADR-016: Wave 0 shrinks to the two pure units
Status: accepted (2026-12-03)
Context: `download-path.js` reads the filesystem and adds to a `Set` its caller owns; a JSON bridge
cannot change that `Set`, and its recorded cases depend on temporary folders. `ytdlp-updater.js`
takes callback functions (`capture`, `downloadLatest`) that the bridge cannot carry. `docs/language.js`
runs in the page (`navigator`, `Intl`).
Decision: Port `download-path` inside Wave 1 `download` and `ytdlp-updater` inside Wave 1 `tools`,
where Rust owns the state and runs the processes itself. `language` stays with the UI (ADR-001).
Wave 0 is `checksum` and `clip`.
Consequences: The bridge carries only plain values; units with callbacks or caller-owned state wait
for the Rust code that owns them.

## ADR-017: Wave 1 is a Rust library, not bridged into Electron
Status: accepted (2026-12-03)
Context: The user chose not to wire Wave 0 into Electron. Wave 1 code (`tools`, `media`, `download`) lives
in `main.js` IPC handlers that spawn processes, write files and stream progress: napi `record`/`diff`
cannot capture it.
Decision: Build `rust/starport-core`, a plain Rust library that Wave 3's Tauri shell calls. It reuses
`checksum-rs` and `clip-rs` as libraries. Each module is checked by Rust unit tests for its pure parts
(argument lists, parsers, names) written against `main.js`, and by live tests on a temporary profile
that run the real yt-dlp and FFmpeg (ignored by default, run with `cargo test -- --ignored`).
Windows only (ADR-006): the macOS FFmpeg install path is not ported.
Consequences: Wave 1 has no fallback rate; it is proven by tests, then used for the first time in Wave 3.

## ADR-018: Deno, downloaded on first use, runs yt-dlp's YouTube JS challenges
Status: accepted (2026-12-03)
Context: Electron passed itself to yt-dlp as Node; a Tauri app has no Node. yt-dlp's EJS wiki
recommends Deno (sandboxed: no file or network access), enables it by default and finds it next to
`yt-dlp.exe`. Options and measurements in [research/js-runtime.md](research/js-runtime.md).
Decision: `tools::install_deno` downloads Deno's Windows x64 release zip (about 43 MB) and checks it
against the `.sha256sum` file published with it (PowerShell `Get-FileHash` format, parsed by
`expected_sha256`). It then extracts `deno.exe` into `%APPDATA%\StarPort\bin`. The shell passes
`Config::js_runtime = None`.
Consequences: the first YouTube download needs a one-time 43 MB download. Wave 3's shell must
install Deno in the setup flow next to yt-dlp and FFmpeg. Updating Deno is not handled yet:
reinstall it if yt-dlp reports it as too old. QuickJS-NG stays the untested fallback.

## ADR-019: Releases are built and signed by GitHub Actions
Status: accepted (2026-12-03)
Context: tauri-plugin-updater only installs updates signed with the app's minisign key. Losing that
key ends updates for every 2.x install. Anyone holding it can sign an update the app will accept.
v1.1.0 was built on the user's PC.
Decision: A GitHub Actions workflow builds the Windows NSIS installer on a version tag push. It signs
the installer and uploads it, the `.sig` and `latest.json` to the GitHub release. The key comes from
the repository secrets `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. The user
generates the key and sets both secrets themselves, so neither the key nor the password passes
through Claude. The user keeps an offline backup of the key file and the password in their password
manager. Only the public key (`starport.key.pub`) goes into `tauri.conf.json`. Third-party actions
are pinned by commit SHA, because the job can read the signing secrets.
Consequences: Wave 4 `release-2.0.0` writes the workflow. Wave 3 `updater` needs the public key.
Workflows on pull requests from forks get no secrets, so only tags pushed by the owner are signed.

## ADR-020: No latest.yml bridge from 1.1.x to 2.0.0
Status: accepted (2026-12-03)
Context: Electron 1.1.x checks `latest.yml`, while Tauri 2.0 publishes `latest.json`. A hand-made
`latest.yml` pointing at the Tauri installer could move 1.1.x users automatically. That route is
untested, installs 2.0 side by side with 1.1, and may lose the shared shortcut when 1.1 is uninstalled.
Release v1.1.0 has one setup download and one portable download, so almost nobody would use it.
Decision: Ship no bridge. The 2.0.0 release notes tell 1.1.x users to uninstall 1.1 and install
2.0. Settings and history stay in `%APPDATA%\StarPort` (ADR-004).
Consequences: 1.1.x installs never see 2.0 on their own. Wave 4 `release-2.0.0` drops the bridge
and adds the move-over note.
