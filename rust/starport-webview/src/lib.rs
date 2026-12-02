//! Tauri side of `starport_core::youtube`: hidden WebView2 pages on youtube.com for BotGuard and
//! guest cookies (the hidden `BrowserWindow`s of `youtube-pot.js`), proven in Wave S.
use std::{
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use futures_util::future::BoxFuture;
use serde_json::Value;
use starport_core::youtube::{Browser, Cookie, PAGE_URL, Page};
use tauri::{
    AppHandle, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    utils::config::BackgroundThrottlingPolicy, webview::PageLoadEvent,
};
use tokio::sync::oneshot;

/// Opens pages in their own WebView2 profile folder, apart from the app window's.
pub struct TauriBrowser {
    pub app: AppHandle,
    pub profile: PathBuf,
}

pub struct TauriPage(WebviewWindow);

impl Drop for TauriPage {
    fn drop(&mut self) {
        let _ = self.0.destroy();
    }
}

impl Browser for TauriBrowser {
    fn open(&self) -> BoxFuture<'_, Result<Box<dyn Page>, String>> {
        Box::pin(async move {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let label = format!("youtube-{}", NEXT.fetch_add(1, Ordering::Relaxed));
            let url = PAGE_URL.parse().map_err(|e| format!("{e}"))?;
            let (tx, rx) = oneshot::channel();
            let tx = Mutex::new(Some(tx));
            let win = WebviewWindowBuilder::new(&self.app, label, WebviewUrl::External(url))
                .visible(false)
                .data_directory(self.profile.clone())
                // Electron's backgroundThrottling: false, so BotGuard keeps running while hidden.
                .background_throttling(BackgroundThrottlingPolicy::Disabled)
                .on_page_load(move |_, payload| {
                    if matches!(payload.event(), PageLoadEvent::Finished)
                        && let Some(tx) = tx.lock().ok().and_then(|mut t| t.take())
                    {
                        let _ = tx.send(());
                    }
                })
                .build()
                .map_err(|e| e.to_string())?;
            let page = TauriPage(win);
            tokio::time::timeout(Duration::from_secs(30), rx)
                .await
                .map_err(|_| format!("{PAGE_URL} did not load"))?
                .map_err(|_| "page closed while loading".to_string())?;
            Ok(Box::new(page) as Box<dyn Page>)
        })
    }
}

impl Page for TauriPage {
    /// WebView2 does not await promises in `eval_with_callback`, so the script stores its JSON
    /// result on `window` and we poll for it (Wave S).
    fn eval<'a>(&'a self, js: &'a str, timeout: Duration) -> BoxFuture<'a, Result<Value, String>> {
        Box::pin(async move {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let script = format!(
                "window.__starport = window.__starport || {{}}; window.__starport[{id}] = '';\
                 Promise.resolve().then(async () => ({js})).then(\
                   (v) => {{ window.__starport[{id}] = JSON.stringify({{ ok: true, v }}); }},\
                   (e) => {{ window.__starport[{id}] = JSON.stringify({{ ok: false, e: String((e && e.message) || e) }}); }});"
            );
            self.0.eval(script).map_err(|e| e.to_string())?;
            let started = Instant::now();
            loop {
                let (tx, rx) = oneshot::channel();
                let tx = Mutex::new(Some(tx));
                self.0
                    .eval_with_callback(
                        format!("(() => {{ const v = window.__starport[{id}]; if (v) delete window.__starport[{id}]; return v; }})()"),
                        move |out| {
                            if let Some(tx) = tx.lock().ok().and_then(|mut t| t.take()) {
                                let _ = tx.send(out);
                            }
                        },
                    )
                    .map_err(|e| e.to_string())?;
                let raw = tokio::time::timeout(Duration::from_secs(5), rx)
                    .await
                    .map_err(|_| "eval callback timed out".to_string())?
                    .map_err(|_| "page closed".to_string())?;
                // The callback gets the value JSON-encoded: a JSON string holding our JSON text.
                let text: String = serde_json::from_str(&raw).unwrap_or_default();
                if !text.is_empty() {
                    let out: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
                    return if out["ok"] == true {
                        Ok(out["v"].clone())
                    } else {
                        Err(out["e"].as_str().unwrap_or("script failed").to_string())
                    };
                }
                if started.elapsed() > timeout {
                    return Err(format!("no result after {timeout:?}"));
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
    }

    fn cookies(&self) -> BoxFuture<'_, Result<Vec<Cookie>, String>> {
        Box::pin(async move {
            // Blocks on WebView2; must not run on the main thread (Tauri docs, wry#583).
            let win = self.0.clone();
            let jar = tokio::task::spawn_blocking(move || win.cookies())
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| e.to_string())?;
            Ok(jar
                .iter()
                .map(|c| Cookie {
                    domain: c.domain().unwrap_or_default().to_string(),
                    // shortcut: the cookie crate drops the leading dot that marks domain cookies, so
                    // all are written as domain cookies; upgrade if a host-only cookie ever matters.
                    host_only: false,
                    path: c.path().unwrap_or("/").to_string(),
                    secure: c.secure().unwrap_or(false),
                    expires: c.expires_datetime().map_or(0, |t| t.unix_timestamp()),
                    name: c.name().to_string(),
                    value: c.value().to_string(),
                })
                .collect())
        })
    }
}
