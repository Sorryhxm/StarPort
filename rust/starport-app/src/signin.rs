//! `youtube-sign-in` / `youtube-sign-out` from `main.js`: Google sign-in in a window with its own
//! profile, then its cookies go to the cookie file yt-dlp uses. Last resort when YouTube asks to
//! confirm you are not a bot (Chrome/Edge cookies cannot be read on Windows: app-bound encryption).
use std::{sync::Mutex, time::Duration};

use starport_core::{Lang, Paths, youtube::write_cookie_file};
use tauri::{
    AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
    webview::{NewWindowResponse, PageLoadEvent},
};
use tokio::sync::mpsc;

const LABEL: &str = "youtube-signin";
const PROFILE: &str = "youtube-signin-webview";

#[derive(Default)]
pub struct SignIn {
    open: Mutex<bool>,
}

enum Seen {
    Youtube,
    Closing,
}

/// Google and YouTube pages only: popups of those load in the same window.
fn ours(url: &tauri::Url) -> bool {
    url.scheme() == "https"
        && url.host_str().is_some_and(|h| {
            ["google.com", "youtube.com"]
                .iter()
                .any(|s| h == *s || h.ends_with(&format!(".{s}")))
        })
}

/// Back on youtube.com after Google's sign-in.
fn on_youtube(url: &tauri::Url) -> bool {
    url.scheme() == "https" && matches!(url.host_str(), Some("www.youtube.com" | "m.youtube.com"))
}

/// Exports the cookies once `LOGIN_INFO` is there; whether it was.
async fn export(win: &WebviewWindow, paths: &Paths) -> bool {
    match starport_webview::cookies(win).await {
        Ok(jar) => write_cookie_file(&jar, &paths.cookie_file(), true)
            .await
            .unwrap_or(false),
        Err(_) => false,
    }
}

impl SignIn {
    /// `null` if the window is already open (focused instead), else whether sign-in worked.
    pub async fn sign_in(
        &self,
        app: &AppHandle,
        paths: &Paths,
        lang: Lang,
    ) -> Result<Option<bool>, String> {
        {
            let mut open = self.open.lock().map_err(|e| e.to_string())?;
            if *open {
                if let Some(w) = app.get_webview_window(LABEL) {
                    let _ = w.set_focus();
                }
                return Ok(None);
            }
            *open = true;
        }
        let result = self.run(app, paths, lang).await;
        *self.open.lock().map_err(|e| e.to_string())? = false;
        result.map(Some)
    }

    async fn run(&self, app: &AppHandle, paths: &Paths, lang: Lang) -> Result<bool, String> {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let start = "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fwww.youtube.com%2Fsignin%3Faction_handle_signin%3Dtrue%26next%3D%252F";
        let loads = tx.clone();
        let popups = app.clone();
        let mut builder = WebviewWindowBuilder::new(
            app,
            LABEL,
            WebviewUrl::External(start.parse().map_err(|e| format!("{e}"))?),
        )
        .title(lang.say("เข้าสู่ระบบ YouTube", "Sign in to YouTube"))
        .inner_size(520.0, 720.0)
        .data_directory(paths.data.join(PROFILE))
        .on_new_window(move |url, _| {
            if ours(&url)
                && let Some(w) = popups.get_webview_window(LABEL)
            {
                let _ = w.navigate(url);
            }
            NewWindowResponse::Deny
        })
        .on_page_load(move |_, payload| {
            if matches!(payload.event(), PageLoadEvent::Finished) && on_youtube(payload.url()) {
                let _ = loads.send(Seen::Youtube);
            }
        });
        if let Some(main) = app.get_webview_window("main") {
            builder = builder.parent(&main).map_err(|e| e.to_string())?;
        }
        let win = builder.build().map_err(|e| e.to_string())?;
        // Keep the window until its cookies are read; the profile is only reachable through it.
        win.on_window_event(move |event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = tx.send(Seen::Closing);
            }
        });
        let mut done = false;
        while let Some(seen) = rx.recv().await {
            match seen {
                Seen::Youtube if !done => {
                    // Google sets LOGIN_INFO a moment after the redirect lands.
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    done = export(&win, paths).await;
                    if done {
                        break;
                    }
                }
                Seen::Youtube => {}
                Seen::Closing => {
                    done = done || export(&win, paths).await;
                    break;
                }
            }
        }
        let _ = win.destroy();
        Ok(done)
    }
}

/// Clears the sign-in profile and removes the cookie file.
pub async fn sign_out(app: &AppHandle, paths: &Paths) -> Result<(), String> {
    let profile = paths.data.join(PROFILE);
    if profile.exists() {
        let win = WebviewWindowBuilder::new(
            app,
            "youtube-signout",
            WebviewUrl::External("about:blank".parse().map_err(|e| format!("{e}"))?),
        )
        .visible(false)
        .data_directory(profile)
        .build()
        .map_err(|e| e.to_string())?;
        let cleared = win.clear_all_browsing_data().map_err(|e| e.to_string());
        let _ = win.destroy();
        cleared?;
    }
    match tokio::fs::remove_file(paths.cookie_file()).await {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_like_main_js() {
        let u = |s: &str| s.parse::<tauri::Url>().unwrap();
        assert!(ours(&u("https://accounts.google.com/x")) && ours(&u("https://www.youtube.com/")));
        assert!(!ours(&u("http://accounts.google.com/")) && !ours(&u("https://evilgoogle.com/")));
        assert!(
            on_youtube(&u("https://m.youtube.com/?a")) && !on_youtube(&u("https://youtube.com/"))
        );
    }
}
