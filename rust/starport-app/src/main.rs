//! StarPort 2: the Tauri shell around `starport-core` (Wave 3). It replaces `main.js`: the window,
//! the IPC handlers behind `window.api` (see `api.js`), and the app lifecycle.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod migrate;
mod signin;
mod updater;

use std::{path::PathBuf, sync::Arc};

use serde::Deserialize;
use serde_json::{Value, json};
use starport_core::{
    Events, Lang, Paths,
    download::{Config, Downloader, Request, is_youtube},
    preview::{Preview, Previewer},
    tools,
    youtube::BotGuard,
};
use starport_webview::TauriBrowser;
use tauri::{
    AppHandle, Emitter, Manager, RunEvent, State, Theme, WebviewUrl, WebviewWindowBuilder,
    WindowEvent, webview::NewWindowResponse, webview::PageLoadEvent,
};
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_opener::OpenerExt;

/// `send(channel, data)`: events go to the main window only.
struct UiEvents(AppHandle);

impl UiEvents {
    fn send(&self, channel: &str, data: Value) {
        let _ = self.0.emit_to("main", channel, data);
    }
}

impl Events for UiEvents {
    fn install_progress(&self, tag: &str, pct: f64, extracting: bool) {
        // Deno installs in the background; the UI has no row for it.
        if tag != "deno" {
            self.send(
                "install-progress",
                json!({ "tag": tag, "pct": pct, "extracting": extracting }),
            );
        }
    }
    fn log(&self, line: &str) {
        self.send("log", line.into());
    }
    fn progress(&self, data: Value) {
        self.send("progress", data);
    }
}

struct StarPort {
    paths: Paths,
    http: reqwest::Client,
    config: Config,
    events: Arc<UiEvents>,
    bg: Arc<BotGuard>,
    downloader: Downloader,
    previewer: Previewer,
    deno: tokio::sync::Mutex<()>,
    updates: updater::Updates,
    signin: signin::SignIn,
}

impl StarPort {
    /// ADR-018: Deno next to yt-dlp for YouTube's JS challenges, installed once in the background.
    async fn ensure_deno(&self, lang: Lang) {
        let _one = self.deno.lock().await;
        if tools::find_deno(&self.paths).is_some() || tools::find_ytdlp(&self.paths).is_none() {
            return;
        }
        self.events.log(&lang.say(
            "กำลังติดตั้ง Deno สำหรับ YouTube…",
            "Installing Deno for YouTube…",
        ));
        if let Err(e) = tools::install_deno(&self.http, &self.paths, lang, &*self.events).await {
            self.events.log(&lang.say(
                format!("ติดตั้ง Deno ไม่สำเร็จ: {e}"),
                format!("Could not install Deno: {e}"),
            ));
        }
    }
}

fn spawn_deno(app: &AppHandle, lang: Lang) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move { app.state::<StarPort>().ensure_deno(lang).await });
}

#[tauri::command]
async fn status(app: AppHandle, sp: State<'_, StarPort>) -> Result<Value, String> {
    let (version, ffmpeg) = tokio::join!(
        tools::ytdlp_version(&sp.paths),
        tools::find_ffmpeg(&sp.paths)
    );
    Ok(json!({
        "version": version,
        "ffmpeg": ffmpeg.is_some(),
        "canInstallFfmpeg": true,
        "downloads": sp.config.downloads,
        "appVersion": app.package_info().version.to_string(),
        "youtubeSignedIn": sp.paths.cookie_file().exists(),
    }))
}

#[tauri::command]
async fn encoders(sp: State<'_, StarPort>) -> Result<Value, String> {
    let ff = tools::find_ffmpeg(&sp.paths).await;
    Ok(sp.downloader.media.detect(&sp.paths, ff).await.into())
}

#[tauri::command]
async fn install_ytdlp(
    app: AppHandle,
    sp: State<'_, StarPort>,
    language: Option<Lang>,
) -> Result<bool, String> {
    let lang = language.unwrap_or_default();
    tools::install_ytdlp(&sp.http, &sp.paths, lang, &*sp.events).await?;
    spawn_deno(&app, lang);
    Ok(true)
}

#[tauri::command]
async fn install_ffmpeg(sp: State<'_, StarPort>, language: Option<Lang>) -> Result<bool, String> {
    let lang = language.unwrap_or_default();
    tools::install_ffmpeg(&sp.http, &sp.paths, lang, &*sp.events).await?;
    sp.downloader.media.clear().await;
    Ok(true)
}

#[tauri::command]
async fn update_ytdlp(sp: State<'_, StarPort>, language: Option<Lang>) -> Result<String, String> {
    tools::update_ytdlp(
        &sp.http,
        &sp.paths,
        language.unwrap_or_default(),
        &*sp.events,
    )
    .await
}

#[tauri::command]
async fn youtube_sign_in(
    app: AppHandle,
    sp: State<'_, StarPort>,
    language: Option<Lang>,
) -> Result<Option<bool>, String> {
    sp.signin
        .sign_in(&app, &sp.paths, language.unwrap_or_default())
        .await
}

#[tauri::command]
async fn youtube_sign_out(
    app: AppHandle,
    sp: State<'_, StarPort>,
    language: Option<Lang>,
) -> Result<(), String> {
    let lang = language.unwrap_or_default();
    // yt-dlp writes the cookie file back when it ends; deleting it mid-download brings it back.
    if sp.downloader.busy() {
        return Err(lang.say("รอให้ดาวน์โหลดเสร็จก่อน", "Wait for the download to finish"));
    }
    signin::sign_out(&app, &sp.paths).await
}

#[tauri::command]
async fn pick_folder(app: AppHandle) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut dialog = app.dialog().file();
    if let Some(main) = app.get_webview_window("main") {
        dialog = dialog.set_parent(&main);
    }
    dialog.pick_folder(move |dir| {
        let _ = tx.send(dir.and_then(|d| d.into_path().ok()));
    });
    Ok(rx
        .await
        .ok()
        .flatten()
        .map(|p| p.to_string_lossy().into_owned()))
}

/// Folders only: the page must not be able to run files. `''` on success like `shell.openPath`.
#[tauri::command]
async fn open_folder(app: AppHandle, dir: String) -> Result<String, String> {
    if !PathBuf::from(&dir).is_dir() {
        return Ok("not-found".into());
    }
    Ok(match app.opener().open_path(&dir, None::<&str>) {
        Ok(()) => String::new(),
        Err(e) => e.to_string(),
    })
}

/// `false` when the file is gone (moved or deleted since it was saved to history).
#[tauri::command]
async fn show_file(app: AppHandle, file: String) -> Result<bool, String> {
    if !PathBuf::from(&file).exists() {
        return Ok(false);
    }
    app.opener()
        .reveal_item_in_dir(&file)
        .map_err(|e| e.to_string())?;
    Ok(true)
}

#[tauri::command]
async fn set_theme(app: AppHandle, theme: Option<String>) -> Result<(), String> {
    let theme = match theme.as_deref() {
        Some("dark") => Some(Theme::Dark),
        Some("light") => Some(Theme::Light),
        _ => None,
    };
    if let Some(main) = app.get_webview_window("main") {
        main.set_theme(theme).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
async fn download(
    app: AppHandle,
    sp: State<'_, StarPort>,
    options: Request,
) -> Result<starport_core::download::Outcome, String> {
    if is_youtube(options.url.trim()) {
        app.state::<StarPort>().ensure_deno(options.language).await;
    }
    sp.downloader
        .download(options, &sp.paths, &sp.config, &sp.bg, &*sp.events)
        .await
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct PreviewOptions {
    url: String,
    playlist: bool,
    language: Lang,
}

#[tauri::command]
async fn preview(
    sp: State<'_, StarPort>,
    options: Option<PreviewOptions>,
) -> Result<Option<Preview>, String> {
    let o = options.unwrap_or_default();
    Ok(sp
        .previewer
        .preview(
            &sp.http, &sp.paths, &o.url, o.playlist, o.language, None, &sp.bg,
        )
        .await)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Note {
    title: String,
    body: String,
}

/// Only while the window is in the background.
// shortcut: clicking the notification does not bring the window back (the plugin has no click
// event on desktop); add it if users miss it.
#[tauri::command]
async fn notify(app: AppHandle, options: Option<Note>) -> Result<bool, String> {
    let Some(main) = app.get_webview_window("main") else {
        return Ok(false);
    };
    if main.is_focused().unwrap_or(true) {
        return Ok(false);
    }
    let note = options.unwrap_or_default();
    let cut = |s: &str, n: usize| s.chars().take(n).collect::<String>();
    app.notification()
        .builder()
        .title(cut(&note.title, 120))
        .body(cut(&note.body, 240))
        .show()
        .map_err(|e| e.to_string())?;
    Ok(true)
}

#[tauri::command]
async fn cancel(sp: State<'_, StarPort>) -> Result<(), String> {
    sp.downloader.runner.cancel().await;
    Ok(())
}

#[tauri::command]
async fn app_update_state(sp: State<'_, StarPort>) -> Result<Option<Value>, String> {
    Ok(sp.updates.state())
}

#[tauri::command]
async fn install_app_update(app: AppHandle, sp: State<'_, StarPort>) -> Result<String, String> {
    Ok(sp.updates.install(&app))
}

/// `quit`: stop downloads and the hidden pages, then leave. Hidden pages count as windows, so the
/// app ends when the main window closes, not when every window has.
async fn quit(app: AppHandle) {
    let sp = app.state::<StarPort>();
    sp.downloader.runner.cancel().await;
    sp.bg.close().await;
    sp.updates.install_on_quit();
    app.exit(0);
}

fn main_window(app: &AppHandle, paths: &Paths) -> tauri::Result<()> {
    let mut init = include_str!("api.js").to_string();
    if let Some(script) = migrate::import_script(&paths.data) {
        init.push_str(&script);
    }
    let win = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("StarPort")
        .inner_size(900.0, 780.0)
        .min_inner_size(600.0, 560.0)
        .visible(false)
        // Page storage lives with the rest of StarPort's data, as it did under Electron.
        .data_directory(paths.data.join("WebView2"))
        .initialization_script(init)
        // The page never leaves the app or opens other windows.
        .on_navigation(|url| url.host_str() == Some("tauri.localhost"))
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .on_page_load(|webview, payload| {
            if matches!(payload.event(), PageLoadEvent::Finished) {
                let _ = webview.show();
            }
        })
        .build()?;
    let app = app.clone();
    win.on_window_event(move |event| {
        if let WindowEvent::Destroyed = event {
            tauri::async_runtime::spawn(quit(app.clone()));
        }
    });
    Ok(())
}

fn main() {
    // STARPORT_DATA points test runs at a throwaway profile instead of %APPDATA%\StarPort.
    let paths = std::env::var_os("STARPORT_DATA")
        .map(|d| Paths::new(d.into()))
        .or_else(Paths::for_user)
        .expect("APPDATA is set");
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(move |app| {
            let handle = app.handle().clone();
            let events = Arc::new(UiEvents(handle.clone()));
            let plugin_dir = app.path().resource_dir()?.join("yt-dlp-plugins");
            let browser = TauriBrowser {
                app: handle.clone(),
                profile: paths.data.join("youtube-guest-webview"),
            };
            let bg = BotGuard::new(Arc::new(browser), events.clone(), plugin_dir.clone());
            let downloads = app.path().download_dir()?;
            app.manage(StarPort {
                paths: paths.clone(),
                http: reqwest::Client::new(),
                config: Config {
                    downloads,
                    plugin_dir,
                    js_runtime: None,
                },
                events,
                bg,
                downloader: Downloader::default(),
                previewer: Previewer::default(),
                deno: Default::default(),
                updates: updater::Updates::default(),
                signin: signin::SignIn::default(),
            });
            main_window(&handle, &paths)?;
            // Probe the GPU while the page loads, so `encoders` answers at once.
            let h = handle.clone();
            tauri::async_runtime::spawn(async move {
                let sp = h.state::<StarPort>();
                let ff = tools::find_ffmpeg(&sp.paths).await;
                sp.downloader.media.detect(&sp.paths, ff).await;
            });
            spawn_deno(&handle, Lang::default());
            updater::start(&handle);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            status,
            encoders,
            install_ytdlp,
            install_ffmpeg,
            update_ytdlp,
            youtube_sign_in,
            youtube_sign_out,
            pick_folder,
            open_folder,
            show_file,
            set_theme,
            download,
            preview,
            notify,
            cancel,
            app_update_state,
            install_app_update,
        ])
        .build(tauri::generate_context!())
        .expect("StarPort failed to start")
        .run(|_, event| {
            // Closing a hidden YouTube page must not end the app; `quit` ends it.
            if let RunEvent::ExitRequested {
                code: None, api, ..
            } = event
            {
                api.prevent_exit();
            }
        });
}
