# StarPort Rust port: map

**Goal:** StarPort 2.0.0 as a Tauri 2 app with a Rust backend and the existing web UI
([ADR-001](DECISIONS.md)), Windows x64 only, built on branch `rust` while `main` keeps shipping Electron.

Read first: [DECISIONS.md](DECISIONS.md) (ADR-001 to ADR-014), [GLOSSARY.md](GLOSSARY.md),
[research/electron.md](research/electron.md), [research/electron-updater.md](research/electron-updater.md),
[research-analyze.md](research-analyze.md) (tool output). A new session reads this file, then
[HANDOFF.md](HANDOFF.md).

## Waves

Checkpoint with the user after each wave (ADR-008). Claim a unit before starting it: change `open`
to `claimed by <session> <date>`, then `done` with gate and replay results.

### Wave S: PO Token spike (go/no-go, ADR-013)

| Unit | What | State |
| --- | --- | --- |
| `spike-pot` | Throwaway Tauri 2.13 app in `rust/spike-pot/`: hidden webview with its own profile loads `youtube.com/robots.txt`, runs the minter from `youtube-pot.js`, stores the result on `window`, Rust polls it; then one yt-dlp download of a YouTube video with that token. Passes only if the download succeeds with the token while the window is hidden. | done 2026-12-03: GO. Hidden webview mints in 0.5-0.75 s, plugin gets the token, re-mint after 6 min hidden works (2 ms). Download A/B not decisive: Electron's original fails the same `mweb bv*+ba` case today. See [spike-pot/RESULT.md](spike-pot/RESULT.md). |

### Wave 0: pure logic, bridged into Electron (napi-rs, ADR-010)

| Unit | Source | Notes | State |
| --- | --- | --- | --- |
| `checksum` | `checksum.js` | sha256sum line parser | done 2026-12-03: gate pass, diff 98/98 exact, bench 5.2x slower across napi (747 ns per call) |
| `clip` | `clip.js` | clock parsing, `--download-sections` range | done 2026-12-03: gate pass, diff 49/49 exact, bench 3.1x slower across napi (817 ns per call) |
| `download-path` | `download-path.js` | moved to Wave 1 `download` (ADR-016) | moved |
| `ytdlp-updater` | `ytdlp-updater.js` | moved to Wave 1 `tools` (ADR-016) | moved |
| `language` | `docs/language.js` | stays JS with the UI (ADR-016) | keep |

### Wave 1: main-process logic (from `main.js`, bridged into Electron)

| Unit | Covers | State |
| --- | --- | --- |
| `tools` | `fetchTo` with sha256 check, install yt-dlp/FFmpeg (Windows zip), `ytdlpVersion` cache, `ytdlp-updater` (ADR-016) | done 2026-12-03: `starport-core/src/tools.rs`, unit tests + live install on a temp profile; cache key matches Electron's byte for byte |
| `media` | encoder table, `encoderVariant` probing, `probe`, `encode`, `convert` | done 2026-12-03: `media.rs`, args tested against `main.js`, live VP9 to H.264 conversion |
| `download` | `download` handler: yt-dlp args, sections, cookies, bot-check retry, file reservation (`download-path`, ADR-016), temp cleanup; `preview` and `thumbnailData` | done 2026-12-03: `download.rs`, `download_path.rs`, `preview.rs`; live: H.264 video, versioned second copy, 4 s MP3 section, preview with thumbnail and request replacement. Bot-check retry not exercised live |

### Wave 2: PO Token server

| Unit | Covers | State |
| --- | --- | --- |
| `youtube-pot` | 127.0.0.1 HTTP server (`/ping`, `/get_pot`, `/invalidate_*`, browser-request refusal), guest cookie file writer, Netscape cookie writer. The minting webview comes from Wave S. Passes by real download (ADR-012). | done 2026-12-03: `starport-core/src/youtube.rs` (server, minter state, Netscape writer, `BotGuard: Youtube`) + `rust/starport-webview` (Tauri `Browser`/`Page`). Unit test drives every route through a fake page. Live `cargo run --bin live_pot`: download through `Downloader` ok, guest cookies written, `mweb;fetch_pot=always` retry downloaded with 1 token from the hidden webview. PASS. |

### Wave 3: Tauri shell (replaces Electron)

| Unit | Covers | State |
| --- | --- | --- |
| `shell` | Tauri app, `api.js` shim with the same 21 `window.api` members, CSP in `tauri.conf.json`, folder picker, open/reveal, theme, notifications, quit with hidden webviews, child-process priority | open |
| `youtube-signin` | sign-in window in its own profile, navigation watch, cookie export (httpOnly), sign-out clearing | open |
| `migration` | first-run import of Electron localStorage (history, settings) via `rusty-leveldb`; data folder pinned to `%APPDATA%\StarPort` (ADR-014) | open |
| `updater` | `tauri-plugin-updater`, `latest.json` on GitHub Releases, signing key, portable detection by `bundle_type()` | open |

### Wave 4: lift and release

| Unit | Covers | State |
| --- | --- | --- |
| `tests` | the 8 `test-*.js` as Rust tests (ADR-011) | open |
| `release-2.0.0` | NSIS build, `.sig`, `latest.json`, optional `latest.yml` bridge for 1.1.x, `gh release` | open |

## Kept outside Rust

- `index.html`, `renderer.js`: the UI (ADR-001). Only the bridge changes.
- `preload.js`: replaced by the `api.js` shim in Wave 3, not ported.

## Open questions

- Tauri updater signing key: where the user keeps the private key and password (needed before Wave 3 `updater`).
- Whether to ship the untested `latest.yml` bridge so Electron 1.1.x installs move to 2.0.0 by themselves.
- JavaScript runtime for yt-dlp's YouTube challenges: Electron passed itself as Node (`--js-runtimes node:<electron.exe>`); a Tauri app has no Node. `starport-core` takes it as `Config::js_runtime`. Needed before Wave 3. Seen in Wave 2: yt-dlp also picks up Deno by itself when it is on PATH (this PC has it from winget), but users cannot be expected to have it. Researched in [research/js-runtime.md](research/js-runtime.md): recommend downloading Deno on first use into `bin\` with its `.sha256sum` (awaiting the user's decision).

## Out of scope

macOS (ADR-006), a native Rust UI (ADR-001), the project website's IP language lookup.
