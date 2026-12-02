# JavaScript runtime for yt-dlp in the Tauri app (2026-12-03)

Electron passed itself as Node (`--js-runtimes node:<electron.exe>`). A Tauri app has no Node, so
yt-dlp needs another runtime to solve YouTube's JS challenges (EJS).

## Sources read

- `yt-dlp --help` (2026.11.23): supported runtimes in priority order `deno, node, quickjs, bun`;
  only deno is enabled by default.
- yt-dlp wiki [EJS](https://github.com/yt-dlp/yt-dlp/wiki/EJS) (revised 2026-07-12):
  - Deno is "recommended", minimum 2.3.0. Its code runs "with restricted permissions (e.g, no
    file system or network access)".
  - Node: minimum 22.0.0, some permissions restricted.
  - Bun is deprecated.
  - QuickJS-NG: all versions supported, but versions before 0.12.0 can take minutes. It runs EJS
    through temporary files, which the wiki flags as a possible TOCTOU risk.
  - On Windows, yt-dlp finds the runtime on `PATH` or in the same folder as `yt-dlp.exe`.
  - Official `yt-dlp.exe` builds bundle `yt-dlp-ejs`, so `--remote-components ejs:github` is not
    needed with them.
- GitHub releases (via `gh api`):
  - Deno v2.9.8: `deno-x86_64-pc-windows-msvc.zip` is 42.9 MB, with a `.zip.sha256sum` file. MIT.
  - QuickJS-NG v0.18.0: `qjs-windows-x86_64.exe` is 1.9 MB. MIT. No checksum file is published.

## Measured on this PC

Full `yt-dlp -s` run of `jNQXAC9IVRw` with `--no-cache-dir` and one runtime enabled:

| Runtime | Time |
|---|---|
| deno 2.7.7 | 4.0 s |
| node 26.13.1 | 3.9 s |

QuickJS-NG has not been measured yet. It needs a download first.

## Options

| Option | Size for the user | Checksum | Sandbox | Notes |
|---|---|---|---|---|
| **Deno, downloaded on first use into `bin\` next to yt-dlp** | 43 MB download, once | `.sha256sum` from the release, same as FFmpeg's flow in `tools::fetch_to` | yes | yt-dlp's recommended runtime. Enabled by default and found next to `yt-dlp.exe`, so it needs no `--js-runtimes` flag. Update it like yt-dlp. |
| QuickJS-NG bundled in the installer | +1.9 MB installer | none published: we would pin the sha256 in code per version | no | Smallest option. Speed is unmeasured. Uses temp files (TOCTOU note). |
| Bundle Deno in the installer | +43 MB installer | checked at build time | yes | Every user pays for it, even without YouTube. |
| Require Node | 0 | n/a | partial | Most users do not have Node 22+. |

## Recommendation

Download Deno on first use, the same way the app already installs FFmpeg:

- fetch the zip and check it against its `.sha256sum`;
- extract `deno.exe` into `%APPDATA%\StarPort\bin`;
- set `Config::js_runtime = None`, since yt-dlp finds it there on its own.

Keep QuickJS-NG as the fallback to measure if the 43 MB download proves to be a problem.

Keep `--remote-components ejs:github` for now. It does nothing with the official exe, and it
protects a user whose yt-dlp lags behind YouTube.
