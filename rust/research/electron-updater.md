# Porting StarPort auto-update: electron-updater -> tauri-plugin-updater v2

Researched 2026-12-03. Crate checked: tauri-plugin-updater 2.14.1 (docs.rs). Sources are primary only;
each claim carries its URL. "Source:" lines point at code in tauri-apps repos (main branch at the time).

Short names used below:
- [UPD] https://v2.tauri.app/plugin/updater/
- [JS] https://v2.tauri.app/reference/javascript/updater/
- [RS] https://docs.rs/tauri-plugin-updater/latest/tauri_plugin_updater/struct.Update.html
- [UPDRS] https://github.com/tauri-apps/plugins-workspace/blob/v2/plugins/updater/src/updater.rs
- [UPDCFG] https://github.com/tauri-apps/plugins-workspace/blob/v2/plugins/updater/src/config.rs
- [WIN] https://v2.tauri.app/distribute/windows-installer/
- [NSI] https://github.com/tauri-apps/tauri/blob/dev/crates/tauri-bundler/src/bundle/windows/nsis/installer.nsi
- [BUN] https://github.com/tauri-apps/tauri/blob/dev/crates/tauri-bundler/src/bundle.rs
- [PLAT] https://github.com/tauri-apps/tauri/blob/dev/crates/tauri-utils/src/platform.rs
- [CFG] https://github.com/tauri-apps/tauri/blob/dev/crates/tauri-utils/src/config.rs
- [CLI] https://github.com/tauri-apps/tauri/blob/dev/crates/tauri-cli/src/build.rs
- [ACT] https://github.com/tauri-apps/tauri-action (README)

Current Electron behavior: `app-updater.js` + package.json `build` (appId `com.starport.app`, productName
`StarPort`, NSIS `oneClick:false` + portable, GitHub provider `Sorryhxm/StarPort`, electron-updater 6.8.9).

## 1. Config, latest.json, signing, artifacts

tauri.conf.json:
```json
{
  "identifier": "com.sorryhxm.starport",
  "bundle": { "targets": ["nsis"], "createUpdaterArtifacts": true },
  "plugins": { "updater": {
    "pubkey": "<content of starport.key.pub>",
    "endpoints": ["https://github.com/Sorryhxm/StarPort/releases/latest/download/latest.json"],
    "windows": { "installMode": "passive" } } }
}
```
- `endpoints`: URL list; TLS enforced in production; next URL is tried only on a non-2XX status. [UPD]
- `pubkey`: the public key content, not a file path. [UPD]
- GitHub static JSON at `releases/latest/download/latest.json` is the documented example. [UPD]
- `createUpdaterArtifacts: true` -> NSIS makes `<name>-setup.exe` + `<name>-setup.exe.sig`.
  `"v1Compatible"` makes `.nsis.zip` + `.sig` (only for apps coming from Tauri v1; removed in v3). [UPD]
  Default is `false` (no updater artifacts). [CFG] (`impl Default for Updater`)

latest.json (static) format [UPD]:
```json
{
  "version": "1.2.0",
  "notes": "optional",
  "pub_date": "2026-12-03T10:00:00Z",
  "platforms": {
    "windows-x86_64": {
      "signature": "<CONTENT of StarPort_1.2.0_x64-setup.exe.sig>",
      "url": "https://github.com/Sorryhxm/StarPort/releases/download/v1.2.0/StarPort_1.2.0_x64-setup.exe"
    }
  }
}
```
- Required: `version`, `platforms.<target>.url`, `platforms.<target>.signature`; optional `notes`, `pub_date` (RFC 3339). [UPD]
- `signature` is the .sig file text, not a path/URL. Whole file is validated before the version compare,
  so every platform entry must be complete. [UPD]
- Key lookup order: `{os}-{arch}-{installer}` (e.g. `windows-x86_64-nsis`), then `{os}-{arch}`. [UPDRS] (`get_urls`)

Signing [UPD]:
- `npx tauri signer generate -w ~/.tauri/starport.key` (prompts for a password).
- At build: `TAURI_SIGNING_PRIVATE_KEY` (key content or path) and optional `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`.
  `.env` files are NOT read. Lose the private key = no more updates for existing installs. Back it up.
- This is a minisign-style update signature, separate from Authenticode. electron-updater only checked Authenticode
  when `publisherName` was set, which StarPort never set (node_modules/electron-updater/out/NsisUpdater.js `verifySignature`).

## 2. Rust / JS API

- JS `check()` -> `Update | null`. `Update.download(onEvent)`, `Update.install()` ("must be called after download"),
  `downloadAndInstall(onEvent)`, `close()` frees downloaded bytes held by the backend. [JS]
- Events: `Started {contentLength?}`, `Progress {chunkLength}`, `Finished`. [JS]
- Rust: `app.updater()?.check().await?` -> `Option<Update>`; `download(on_chunk, on_finish) -> Vec<u8>`;
  `install(bytes)` (verifies signature first); `download_and_install(...)`; `restart_after_install(bool)`. [RS]
- Windows: `install`/`download_and_install` launch the installer and exit the app (`std::process::exit(0)`). [RS] [UPDRS]
  macOS/Linux: relaunch yourself: JS `relaunch()` from `@tauri-apps/plugin-process`, Rust `app.restart()`. [UPD]
- Builder hooks: `on_before_exit` (Windows, runs right before installer spawn + exit), `target`, `timeout`,
  `version_comparator`, `installer_args`. [UPD] [UPDRS]

Mapping StarPort flow (recommend doing it in Rust, keep the `app-update` event to the UI):
1. Start + every 4 h (`tauri::async_runtime::spawn` + interval): `check()`. If update and installed build:
   emit `{state:'downloading'}`, `let bytes = update.download(..).await?`, keep `(update, bytes)` in managed state,
   emit `{state:'ready'}` = electron `update-downloaded`.
2. User click: `update.install(bytes)` -> NSIS runs `/P /UPDATE` and app exits; installer restarts the app
   (restart default `true`). [UPDRS] [UPDCFG] (`nsis_args`: passive=`/P`, quiet=`/S`)
3. "Install on quit" (electron `autoInstallOnAppQuit`): no built-in equivalent. In `RunEvent::ExitRequested`/`Exit`,
   if bytes are ready call `update.restart_after_install(false).install(bytes)`. [RS] Untested: confirm the passive
   window on quit is acceptable, else use `quiet` (per-user install allows it, see 3).

## 3. Windows install modes, exit, per-user

- `passive` (default): small progress window, no interaction. `basicUi`: needs user clicks. `quiet`: no feedback,
  only works for per-user installs or if the app already has admin rights. [UPD]
- App always exits when install runs on Windows (installer limitation). [UPD] [RS]
- NSIS default install mode is current user: no admin, installs to `%LOCALAPPDATA%` (not Program Files).
  Options: `perMachine` (admin), `both` (admin; user picks). Set via `bundle.windows.nsis.installMode`. [WIN]
- Concrete per-user dir: `$LOCALAPPDATA\${PRODUCTNAME}` = `%LOCALAPPDATA%\StarPort`. [NSI] (line ~351)
- With `/UPDATE` or `/P` the installer skips its pages and reuses the existing install. [NSI] (`SkipIfPassive`, `UpdateMode`)

## 4. Portable build

- Tauri bundle targets are installers (`.msi`, `-setup.exe`); no portable target documented. [WIN]
- Option: ship the plain `src-tauri/target/release/starport.exe` as `StarPort.exe` (needs WebView2 present;
  the NSIS installer is what bootstraps WebView2, default `downloadBootstrapper`). [WIN]
- Resources: a plain exe has no bundled `resources/` next to it unless you copy them; check yt-dlp plugins/licenses path logic.
- Detect "not installed": `tauri::utils::platform::bundle_type()` returns `None` when the binary was not
  patched by the bundler (on Windows the only values are `Nsis`/`Msi`). [PLAT]
  The bundler patches the binary per package type, then restores the unpatched binary in `target/release`
  ("Restore unsigned and unpatched binary"). [BUN] So the exe from target/release reports `None`.
- Must gate on this: with `None` the updater falls back to the `windows-x86_64` key and would install the
  NSIS setup per-user. [UPDRS] (`get_urls`, `installer_for_bundle_type`)
- Portable/macOS notify-only: call `check()` only, emit `{state:'available', version}`, on click open
  `https://github.com/Sorryhxm/StarPort/releases/latest` (tauri-plugin-opener). macOS: latest.json has no darwin key
  unless mac builds ship, so `check()` would fail with TargetsNotFound; either add darwin entries or build the
  updater with `.target("windows-x86_64")` on mac for version-compare only (never download). [UPDRS] (`get_urls` user target)

## 5. Migration from Electron 1.1.x

- No automatic migration via the Tauri updater: the Electron build has no Tauri updater and reads electron-builder
  `latest.yml` (sha512, YAML), not `latest.json` (minisign). Formats are unrelated. [UPD] vs electron-updater.
- Possible bridge (UNTESTED, electron-updater 6.8.9 source in node_modules): upload a hand-made `latest.yml`
  (version 1.2.0, file = Tauri setup.exe, sha512, size) in the same release. Old app downloads it and runs it with
  `--updated --force-run` (quitAndInstall(false,true) = not silent); no Authenticode check since no publisherName.
  Tauri NSIS shows its normal UI and installs per-user. Test on a VM before relying on it.
- Side-by-side, not over: Electron per-user dir is `%LOCALAPPDATA%\Programs\<name>` with uninstall key
  `HKCU\...\Uninstall\{UUIDv5(appId)}` (node_modules/app-builder-lib multiUser.nsh, NsisTarget.js).
  Tauri uses `%LOCALAPPDATA%\StarPort` and key `...\Uninstall\StarPort` (productName). [NSI] No file/key clash.
- Conflicts that DO remain: two "StarPort" entries in Apps & features; same shortcut names (`StarPort.lnk`):
  uninstalling the old Electron app later may delete the shared shortcut. Fix: `NSIS_HOOK_POSTINSTALL` [WIN]
  that runs the old app's `QuietUninstallString` from its GUID key, then recreate shortcuts. Untested.
- User data: Electron used `%APPDATA%\StarPort`; Tauri app data dirs are `%APPDATA%\<identifier>` and
  `%LOCALAPPDATA%\<identifier>` (uninstaller deletes those when the user ticks delete-data). [NSI] (line ~661)
  Copy settings once on first run if needed.
- Identifier: alnum, `-`, `.` only; must be unique; used for bundle ID and webview data dir. [CFG]
  Keeping `com.starport.app` triggers a CLI warning (ends with `.app`, clashes with macOS bundle extension). [CLI]
  Recommend `com.sorryhxm.starport`. Since the Windows key uses productName, the identifier does not affect the
  install-over question. Default publisher = 2nd identifier segment (`sorryhxm`); set `bundle.publisher` to override. [CFG]

## 6. Manual release with gh CLI

```bash
# 0. once: npx tauri signer generate -w ~/.tauri/starport.key  (back up key + password)
# 1. bump version in tauri.conf.json / Cargo.toml
export TAURI_SIGNING_PRIVATE_KEY="$(cat ~/.tauri/starport.key)"
export TAURI_SIGNING_PRIVATE_KEY_PASSWORD='...'
npx tauri build                      # bundle.targets ["nsis"], createUpdaterArtifacts true
B=src-tauri/target/release/bundle/nsis
SETUP=$B/StarPort_1.2.0_x64-setup.exe
# 2. latest.json, signature = .sig content
cat > latest.json <<EOF
{"version":"1.2.0","pub_date":"$(date -u +%Y-%m-%dT%H:%M:%SZ)","platforms":{"windows-x86_64":{
"signature":"$(cat $SETUP.sig)",
"url":"https://github.com/Sorryhxm/StarPort/releases/download/v1.2.0/StarPort_1.2.0_x64-setup.exe"}}}
EOF
cp src-tauri/target/release/starport.exe StarPort.exe   # portable, notify-only
# 3. publish (must be the non-draft, non-prerelease "latest" so releases/latest/download resolves)
gh release create v1.2.0 "$SETUP" "$SETUP.sig" latest.json StarPort.exe --repo Sorryhxm/StarPort --title v1.2.0 --notes "..."
```
- Use tag-specific URLs in latest.json; tauri-action warns that `releases/latest/download/<bundle>` URLs break when
  a newer release lacks updater bundles. [ACT]
- Alternative: tauri-action uploads latest.json itself (`uploadUpdaterJson: true`); set `updaterJsonPreferNsis: true`
  if an MSI is ever also built (default prefers WiX). [ACT]
- Bridge (section 5): also upload the hand-made `latest.yml` for the 1.x Electron users.
