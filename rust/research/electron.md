# Electron -> Tauri 2 mapping for StarPort (Windows / WebView2)

Researched 2026-12-03. Versions current on crates.io/docs.rs at that date: `tauri` 2.13.0, `wry` 0.58.2,
`tauri-plugin-dialog` 2.9.0, `tauri-plugin-notification` 2.8.1, `tauri-plugin-opener` 2.7.3,
`rusty-leveldb` 4.0.2. Pin `tauri = "~2.13"`: several APIs below are 2.4 to 2.13 additions.
Source files read: `main.js`, `youtube-pot.js`, `preload.js`, `app-updater.js`, `index.html`.

The app uses three Electron sessions. Tauri needs three matching WebView2 profiles:
- default session: main window (`index.html`, localStorage).
- `persist:youtube`: sign-in window plus `youtube-cookies.txt` export (`main.js` `youtubeSession()`).
- `persist:youtube-guest`: hidden PO Token minter plus guest cookie export (`youtube-pot.js`).

---

## 1. Main window, preload `window.api`, CSP

**API**
- Commands: `#[tauri::command]` plus `tauri::generate_handler!`. JS side: `invoke(name, argsObject)`.
- Events: `Emitter::emit(&app, "progress", payload)`. JS side: `listen("progress", e => cb(e.payload))`.
  Docs: https://v2.tauri.app/develop/calling-rust/ and https://v2.tauri.app/develop/calling-frontend/

**Shim.** Keep one small `api.js` loaded first by `index.html`. It defines `window.api` with the same 21 members
as `preload.js`:
`status: () => invoke('status')`, `installYtdlp: (language) => invoke('install_ytdlp', { language })`,
`onProgress: (cb) => listen('progress', (e) => cb(e.payload))`, `platform: 'win32'`, and so on.
`renderer.js` then needs no change.

**Traps**
- Electron channels are kebab-case with positional args. Tauri commands are Rust fn names with a named
  args object. JS keys are camelCase by default and map to snake_case Rust params.
- `listen` returns a Promise of an unlisten fn. `ipcRenderer.on` returned nothing. The shim must ignore that difference.
- Every `ipcMain.handle` that throws (for example `youtube-sign-out` while busy) becomes `Result<T, String>`.
  The JS promise then rejects the same way.
- Commands that create webviews or read cookies must be `async fn`. Webview creation deadlocks on Windows
  in a synchronous command: https://docs.rs/tauri/latest/tauri/webview/struct.WebviewBuilder.html (`new`).
  Cookie reads have the same limit (see 3).
- The page origin changes from `file://` (Electron `loadFile`) to `http://tauri.localhost` (Windows default).
  `use_https_scheme(true)` gives `https://tauri.localhost`. Docs warn that switching it later
  "will change the IndexedDB, cookies and localstorage location".
  Choose once: https://docs.rs/tauri/latest/tauri/webview/struct.WebviewBuilder.html#method.use_https_scheme
- Electron blocked new windows and navigation (`setWindowOpenHandler` deny, `will-navigate` preventDefault).
  Tauri equivalents: `on_new_window` (2.8.0+) and `on_navigation` returning `false` for anything outside the app origin.
  Changelog: https://github.com/tauri-apps/tauri/blob/dev/crates/tauri/CHANGELOG.md

**CSP.** `index.html` has a meta CSP with `connect-src 'self'`. Tauri only injects and hardens CSP when
`app.security.csp` is set in config. It then appends nonces and hashes to that config CSP automatically:
https://v2.tauri.app/security/csp/
The docs' example policy has `connect-src ipc: http://ipc.localhost`. Tauri IPC on Windows goes to that origin.
Put the policy in `tauri.conf.json` and add `ipc: http://ipc.localhost` to `connect-src`.
Either delete the meta tag or keep it in sync. Two CSPs both apply, so the stricter one wins.

**Verdict: supported.** Small shim. No renderer changes.

---

## 2. Hidden YouTube webview running BotGuard (PO Token) - key risk

**Create hidden remote webview**
- `WebviewWindowBuilder::new(app, "pot", WebviewUrl::External("https://www.youtube.com/robots.txt".parse()?))`
  `.visible(false)`. Electron's `show:false` maps to `visible(false)`.

**Get a return value: `Webview::eval_with_callback(js, Fn(String))`**
- Added in tauri 2.11.0 (#14925): https://github.com/tauri-apps/tauri/blob/dev/crates/tauri/CHANGELOG.md
- The result is "serialized into a JSON string and passed to the callback". `eval()` returns `()` only.
  Docs: https://docs.rs/tauri/latest/tauri/webview/struct.Webview.html
- Before 2.11 the escape hatch was wry `WebView::evaluate_script_with_callback`, reached through `with_webview`.
  https://docs.rs/wry/latest/wry/struct.WebView.html and https://github.com/tauri-apps/tauri/issues/5441
- Windows implementation (wry `src/webview2/mod.rs`, `execute_script`) uses
  `ICoreWebView2_21::ExecuteScriptWithResult` when available (runtime 1.0.2277.86+).
  Otherwise it falls back to `ExecuteScript`. On a JS exception the callback gets an empty string `""`.
  https://github.com/tauri-apps/wry/blob/dev/src/webview2/mod.rs
  and https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2_21

**TRAP 1: Promises are not awaited.**
- Electron `executeJavaScript` awaits a returned Promise. StarPort depends on that:
  `(${createMinter})()` and `window.__frameportMint(...)` are async.
- WebView2 docs do not say ExecuteScript awaits promises:
  https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2
- Users report `"{}"` for a returned Promise. Promise support is an open feature request:
  https://github.com/MicrosoftEdge/WebView2Feedback/issues/2295 and
  https://github.com/MicrosoftEdge/WebView2Feedback/issues/950

**Workaround (no IPC exposure)**
1. Eval `window.__sp ??= {}; (async () => { try { __sp[id] = {ok: await createMinter()} } catch (e) { __sp[id] = {err: String(e)} } })(); 0`.
2. Poll `eval_with_callback("JSON.stringify(__sp[id] ?? null)")` every 50-100 ms until non-null, with a timeout.
3. Delete the slot afterwards.

Bridge the callback to async Rust with a `tokio::sync::oneshot`.

**TRAP 2: background throttling.**
- Electron sets `backgroundThrottling:false` for the minter. Tauri `WebviewBuilder::background_throttling`
  is "Unsupported" on Windows. The docs suggest "a pending WebLock transaction" as a workaround:
  https://docs.rs/tauri/latest/tauri/webview/struct.WebviewBuilder.html#method.background_throttling
- BotGuard uses timers. Measure mint latency in a hidden window.
- Fallbacks if it is slow:
  - a WebLock held by injected JS.
  - an off-screen, `skip_taskbar(true)`, visible window.

**Remote page calling Rust (alternative to polling)**
- IPC is off for remote origins unless a capability lists them under `"remote": {"urls": [...]}`.
  Docs: "By default the API is only accessible to bundled code shipped with the Tauri App."
  https://v2.tauri.app/security/capabilities/
- 2.11.1 security fix: ACL checks for remote origins are enforced even with no AppManifest.
  2.12.0 fixed deny-scope handling for local versus remote.
  Changelog: https://github.com/tauri-apps/tauri/blob/dev/crates/tauri/CHANGELOG.md
- Granting `https://www.youtube.com` IPC means any YouTube script can call those commands.
  Polling needs no grant, so prefer polling.

**Separate cookie store per webview (Windows)**
- `WebviewBuilder::profile_identifier([u8;16])` (2.13.0+) maps to a WebView2 named profile
  (`SetProfileName`) in one shared browser process. It needs runtime 101+. Older runtimes ignore it.
  https://docs.rs/tauri/latest/tauri/webview/struct.WebviewBuilder.html#method.profile_identifier
  Source: tauri-runtime-wry `lib.rs`, "Windows: use `profile_identifier` as a WebView2 named profile".
  https://github.com/tauri-apps/tauri/blob/dev/crates/tauri-runtime-wry/src/lib.rs
- `AppHandle::remove_profile` / `fetch_profile_identifiers` (2.13.0) manage profiles.
- Older option: `data_directory(path)`. Each distinct directory is a separate wry `WebContext`, so a
  separate WebView2 environment and browser process (keyed by `data_directory` in tauri-runtime-wry).
- When unset on Windows, Tauri forces `app_local_data_dir()`.
  Source: https://github.com/tauri-apps/tauri/blob/dev/crates/tauri/src/manager/webview.rs
  ("in `windows`, we need to force a data_directory").
- Webviews with different `additional_browser_args` must use different data directories:
  https://docs.rs/tauri/latest/tauri/webview/struct.WebviewBuilder.html
- `incognito(true)` gives a non-persistent store (WebView2 101.0.1210.39+). Do not use it for the guest
  profile, which Electron persisted (`persist:`).

**Custom user agent**
- `WebviewBuilder::user_agent(&str)` calls `ICoreWebView2Settings2::SetUserAgent`. It applies per webview
  (wry `mod.rs`).
- The default WebView2 UA is Edge's and has no "Electron" token. The Electron `cleanSession()` UA scrub is
  probably unnecessary. Keep `user_agent` only if Google rejects the default.

**Verdict: workaround.** Hidden remote webview, own profile, custom UA: all supported.
The return value needs the async-slot plus polling pattern, because WebView2 does not await promises.
Hidden-window throttling on Windows is unverified. Prototype it first.

---

## 3. Sign-in window plus cookie export

**Window**
- `WebviewWindowBuilder` with `.parent(&main)` (owned window) and its own `profile_identifier`.
- Tauri has no real modal. Disable the main UI from JS while the sign-in window is open.
- `setWindowOpenHandler` maps to `on_new_window` (2.8.0). Load allowed URLs in the same window and deny the rest.

**Navigation**
- `on_navigation(Fn(&Url) -> bool)` fires before the navigation and can cancel it.
- `on_page_load` with `PageLoadEvent::Finished` is the closest match to `did-navigate`.
- Docs: https://docs.rs/tauri/latest/tauri/webview/struct.WebviewBuilder.html
- Trap: `on_navigation` is not after-commit. Read cookies in `on_page_load` Finished.
  Also read them on window `Destroyed`, like the Electron `closed` fallback.

**Cookies**
- `Webview::cookies()` / `cookies_for_url(url)` were added in tauri 2.4.0 (#12665).
- `set_cookie` / `delete_cookie` were added in 2.8.0.
- Docs say `cookies()` returns all cookies "including HTTP-only and secure cookies":
  https://docs.rs/tauri/latest/tauri/webview/struct.Webview.html
- Windows source: `CookieManager().GetCookies(null)` and maps `IsHttpOnly`
  (wry `src/webview2/mod.rs` `cookies_inner`).
- Mapping to Netscape fields:
  - `Cookie::domain()` gives the domain. hostOnly versus leading dot must be derived; `cookie` crate keeps
    the leading-dot info only via the domain string.
  - `secure()`, `path()` map directly.
  - `expires_datetime()` gives the expiry. `None` means a session cookie: write `0`, as Electron did.

**Cookie bugs**
- "On Windows, this function deadlocks when used in a synchronous command or event handlers".
  Call it from an async command or `tauri::async_runtime::spawn` / `spawn_blocking`.
  Never call it inside the `on_page_load` closure itself. Root cause: wry#583.
  https://github.com/tauri-apps/tauri/pull/12665
- Freeze when `cookies_for_url` is polled and the user presses Shift+Alt:
  https://github.com/tauri-apps/tauri/issues/13300 (open). Do not poll; read only on load or close events.
- `cookies()` reads the profile of that webview. The guest export (`writeGuestCookies`) needs a webview in the
  guest profile. Reuse the PoT window.

**Clear storage (sign-out)**
- `Webview::clear_all_browsing_data()` (2.0.0-rc.16) maps to `ICoreWebView2Profile2::ClearBrowsingDataAll`.
- On Windows it clears the whole profile. That is safe only because sign-in uses its own profile.
- It is async, fire-and-forget: wry passes a no-op completion handler. A cookie read straight after may still
  see old data.
- It needs a live webview of that profile. Electron could clear a session with no window open.
- Alternatives:
  - create a hidden `about:blank` webview in the profile, clear it, then close it; or
  - `AppHandle::remove_profile(id)` (2.13.0) while no webview uses the profile.

**Verdict: supported** (tauri 2.4+, ideally 2.13). Watch the cookie-read threading.
`clearStorageData` becomes clear-via-temp-webview or `remove_profile`.

---

## 4. Desktop integration

**Folder picker**
- `tauri-plugin-dialog` 2.9: `app.dialog().file().pick_folder(cb)` / `blocking_pick_folder()`.
- `can_create_directories` defaults to `true` (plugin `desktop.rs`). Electron's `createDirectory` is macOS-only anyway.
- https://v2.tauri.app/plugin/dialog/ and
  https://github.com/tauri-apps/plugins-workspace/blob/v2/plugins/dialog/src/desktop.rs
- Supported.

**Open folder / reveal file**
- `tauri-plugin-opener` 2.7: `app.opener().open_path(path, None::<&str>)` and `reveal_item_in_dir(path)`.
  On Windows `reveal_item_in_dir` uses `SHOpenFolderAndSelectItems`.
- Called from Rust, ACL does not apply. The default JS permission set excludes `open_path`.
- https://v2.tauri.app/plugin/opener/ and
  https://github.com/tauri-apps/plugins-workspace/blob/v2/plugins/opener/src/reveal_item_in_dir.rs
- Trap: `shell.openPath` returns an error string. Map `Err` to a string to keep the JS contract.
- Supported.

**Theme**
- `nativeTheme.themeSource` maps to `AppHandle::set_theme(Option<Theme>)` / `Window::set_theme`
  (2.0.0-rc.16, #11143). `None` means follow the system.
  https://github.com/tauri-apps/tauri/blob/dev/crates/tauri/CHANGELOG.md
- Supported.

**Notification with click-to-focus**
- `tauri-plugin-notification` 2.6.0+ reports desktop clicks (`tap`) to `onAction` and the Rust
  `Notification::on_action` (#3671). Changelog:
  https://github.com/tauri-apps/plugins-workspace/blob/v2/plugins/notification/CHANGELOG.md
- The docs page still says actions are mobile-only, which is outdated: https://v2.tauri.app/plugin/notification/
- Windows quirks (plugin `desktop.rs`):
  - The plugin sets the toast AppUserModelID to the config `identifier`.
  - It skips this when the exe runs from `target\debug` or `target\release`. The docs say: "Only works for
    installed apps. Shows powershell name & icon in development."
  - On Windows the handler thread blocks until the toast is acted on or dismissed (`wait_for_response`).
- Set `identifier = "com.starport.app"` to keep Electron's `setAppUserModelId`.
- Focus in the handler: `unminimize()`, `show()`, `set_focus()`.
- `win.isFocused()` gate: use `Window::is_focused()`.
- Supported (2.6+). Test click-to-focus on an installed build only.

**`app.setAppUserModelId`**
- Covered by `identifier`. No separate API is needed.

**Paths**
- `app.getPath('userData')` maps to `app.path().app_data_dir()` (`%APPDATA%\<identifier>`).
  `'downloads'` maps to `download_dir()`. https://docs.rs/tauri/latest/tauri/path/struct.PathResolver.html
- Trap: Electron used `%APPDATA%\StarPort` (productName). With identifier `com.starport.app` the new dir differs.
  Either:
  - migrate `bin\`, `youtube-cookies.txt`, `youtube-guest-cookies.txt` on first run (the cookie files keep the
    owner-only intent; NTFS ACLs, not mode bits); or
  - point binDir at the old folder explicitly.

**Lifecycle**
- Electron quits on main `closed`. Tauri exits when the last window closes, and hidden PoT and sign-in windows
  count as windows.
- On the main window `WindowEvent::Destroyed`, close the POT server and call `app.exit(0)`.
- `RunEvent::ExitRequested` / `Exit` exist for cleanup (kill yt-dlp/ffmpeg children):
  https://docs.rs/tauri/latest/tauri/enum.RunEvent.html
- Workaround (a few lines).

**Child processes**
- Stay on `std::process::Command`.
- `windowsHide` maps to `CommandExt::creation_flags(CREATE_NO_WINDOW)`.
- `os.setPriority(BELOW_NORMAL)` maps to OR-ing `BELOW_NORMAL_PRIORITY_CLASS` (0x4000) into the same flags at spawn.
- https://doc.rust-lang.org/std/os/windows/process/trait.CommandExt.html
- Supported.

**App updater (`app-updater.js`)**
- Out of scope here. electron-updater maps to `tauri-plugin-updater`, which uses a different feed format.
  Electron's `latest.yml` releases will not be read.

---

## 5. localStorage data migration

**Where Tauri stores it**
- Main webview data dir on Windows: `app_local_data_dir()` = `%LOCALAPPDATA%\<identifier>`
  (`manager/webview.rs`, above).
- WebView2 puts its user data under `EBWebView\` there. The NSIS uninstaller removes
  `$LOCALAPPDATA\${BUNDLEID}`:
  https://github.com/tauri-apps/tauri/blob/dev/crates/tauri-bundler/src/bundle/windows/nsis/installer.nsi
- Keys live in Chromium's `Default\Local Storage\leveldb` (Chromium layout, not documented by Tauri).

**Why copying fails.** The origin changes from `file://` to `http://tauri.localhost`, and localStorage is keyed by
origin. Copying the leveldb folder would not expose the old keys even if the formats matched.
Verify the exact on-disk origin string on a copy.

**Import options**
- (a) Rust read (recommended).
  - `rusty-leveldb` 4.0.2 is "A compatible re-implementation of LevelDB in Rust". It depends on `snap`
    (Snappy, the compression Chromium's leveldb uses) and ships `DefaultCmp` (bytewise).
    https://docs.rs/rusty-leveldb/latest/rusty_leveldb/ and
    https://github.com/dermesser/leveldb-rs/blob/master/Cargo.toml
  - Copy `%APPDATA%\StarPort\Local Storage\leveldb` to a temp dir first. This avoids the `LOCK` file and any
    write-back. Then iterate keys.
  - Chromium key layout: `_` + origin + `\x00` + 1 encoding byte + key. Byte `\x01` means Latin-1, `\x00` means UTF-16LE.
    Values carry the same 1-byte prefix. There are also `META:`/`VERSION` rows.
    This comes from Chromium's `components/services/storage/dom_storage/` source, which is outside the requested
    source set. Treat it as unverified until a test dumps a real copy.
  - Expose `legacy_local_storage() -> HashMap<String,String>`. The shim writes the values once into
    `localStorage` and sets a `migrated` flag.
- (b) JS-only: not possible. The new origin cannot read the old origin's storage.
- (c) Skip migration: users lose their settings and history (whatever `renderer.js` stores).

**Verdict: workaround.** One-time Rust leveldb read plus JS write-back. The key-format parse must be tested
against a copy of real data, never the live `%APPDATA%\StarPort`.

---

## Verdicts
| # | Item | Verdict |
|---|------|---------|
| 1 | Main window + `window.api` shim + CSP | Supported (commands/events shim; move CSP to config, add `ipc:` connect-src) |
| 2 | Hidden YouTube webview, JS eval with result, own profile, UA | Workaround: `eval_with_callback` (2.11+) does not await promises, so use an async slot plus polling; `profile_identifier` (2.13); background throttling unsupported on Windows (prototype it) |
| 3 | Sign-in window, navigation, all cookies incl. httpOnly, clear storage | Supported (2.4+ cookies incl. HttpOnly; async/off-thread only; clear via profile webview or `remove_profile`) |
| 4 | Dialog, opener, theme, notification click, AUMID, paths, quit, priority | Supported; quit needs explicit `app.exit` because hidden windows keep the app alive; userData path differs |
| 5 | localStorage import | Workaround: rusty-leveldb read of a copied Electron leveldb, origin and key format to verify by test |
