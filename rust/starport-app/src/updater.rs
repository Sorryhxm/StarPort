//! `app-updater.js` on tauri-plugin-updater (ADR-005, ADR-019): installed copies download updates in
//! the background and restart into them; portable copies only say an update exists and open the
//! releases page. Dev builds never check.
use std::{sync::Mutex, time::Duration};

use serde_json::{Value, json};
use tauri::utils::{config::BundleType, platform::bundle_type};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_opener::OpenerExt;
use tauri_plugin_updater::{Update, UpdaterExt};

const RELEASES_URL: &str = "https://github.com/Sorryhxm/StarPort/releases/latest";
const CHECK_EVERY: Duration = Duration::from_secs(4 * 60 * 60);

#[derive(Default)]
pub struct Updates {
    state: Mutex<Option<Value>>,
    ready: Mutex<Option<(Update, Vec<u8>)>>,
}

fn enabled() -> bool {
    !cfg!(debug_assertions)
}

/// Only the NSIS install can replace itself; a bare exe is the portable copy.
fn portable() -> bool {
    bundle_type() != Some(BundleType::Nsis)
}

impl Updates {
    pub fn state(&self) -> Option<Value> {
        self.state.lock().ok()?.clone()
    }

    fn publish(&self, app: &AppHandle, next: Value) {
        if let Ok(mut s) = self.state.lock() {
            *s = Some(next.clone());
        }
        let _ = app.emit_to("main", "app-update", next);
    }

    async fn check(&self, app: &AppHandle) -> Result<(), String> {
        let updater = app.updater().map_err(|e| e.to_string())?;
        let Some(update) = updater.check().await.map_err(|e| e.to_string())? else {
            return Ok(());
        };
        let version = update.version.clone();
        let have = self
            .ready
            .lock()
            .map_err(|e| e.to_string())?
            .as_ref()
            .map(|(u, _)| u.version.clone());
        if have.as_deref() == Some(version.as_str()) {
            return Ok(());
        }
        if portable() {
            self.publish(app, json!({ "state": "available", "version": version }));
            return Ok(());
        }
        self.publish(app, json!({ "state": "downloading", "version": version }));
        let bytes = update
            .download(|_, _| {}, || {})
            .await
            .map_err(|e| e.to_string())?;
        *self.ready.lock().map_err(|e| e.to_string())? = Some((update, bytes));
        self.publish(app, json!({ "state": "ready", "version": version }));
        Ok(())
    }

    /// `install`: restart into a downloaded update, else open the releases page.
    pub fn install(&self, app: &AppHandle) -> String {
        if !enabled() {
            return "unavailable".into();
        }
        let ready = self.ready.lock().ok().and_then(|mut r| r.take());
        if let Some((update, bytes)) = ready {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                if update.install(bytes).is_ok() {
                    app.restart();
                }
            });
            return "restarting".into();
        }
        let _ = app.opener().open_url(RELEASES_URL, None::<&str>);
        "opened".into()
    }

    /// `autoInstallOnAppQuit`: a downloaded update installs when the app closes.
    pub fn install_on_quit(&self) {
        if let Some((update, bytes)) = self.ready.lock().ok().and_then(|mut r| r.take()) {
            let _ = update.install(bytes);
        }
    }
}

/// Checks now and every four hours; failures are only logged to the console like Electron did.
pub fn start(app: &AppHandle) {
    if !enabled() {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            let updates = app.state::<crate::StarPort>();
            if let Err(e) = updates.updates.check(&app).await {
                eprintln!("App update failed: {e}");
            }
            tokio::time::sleep(CHECK_EVERY).await;
        }
    });
}
