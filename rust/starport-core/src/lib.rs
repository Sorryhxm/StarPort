//! StarPort's backend, ported from `main.js` (ADR-017). The Tauri shell (Wave 3) calls it; the UI's
//! IPC names and payloads stay the same.
#![forbid(unsafe_code)]

pub mod download;
pub mod download_path;
pub mod media;
pub mod preview;
pub mod proc;
pub mod tools;
pub mod youtube;

use std::path::PathBuf;

/// UI language of a request: messages shown to the user come back in it (`say` in `main.js`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    #[default]
    Th,
    En,
}

impl Lang {
    /// `say(language, thai, english)`: anything but `"en"` is Thai.
    pub fn say(self, thai: impl Into<String>, english: impl Into<String>) -> String {
        match self {
            Lang::En => english.into(),
            Lang::Th => thai.into(),
        }
    }
}

/// Where StarPort keeps its files: `%APPDATA%\StarPort`, the folder Electron used (ADR-004, ADR-014).
#[derive(Clone, Debug)]
pub struct Paths {
    pub data: PathBuf,
}

impl Paths {
    pub fn new(data: PathBuf) -> Self {
        Self { data }
    }

    /// `%APPDATA%\StarPort` for the current user.
    pub fn for_user() -> Option<Self> {
        std::env::var_os("APPDATA")
            .map(|appdata| Self::new(PathBuf::from(appdata).join("StarPort")))
    }

    pub fn bin(&self) -> PathBuf {
        self.data.join("bin")
    }

    /// `local(name)`: a tool in the app's own bin folder.
    pub fn local(&self, name: &str) -> PathBuf {
        self.bin()
            .join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
    }

    pub fn cookie_file(&self) -> PathBuf {
        self.data.join("youtube-cookies.txt")
    }

    pub fn guest_cookie_file(&self) -> PathBuf {
        self.data.join("youtube-guest-cookies.txt")
    }
}

/// What the backend tells the UI while it works: the `send(channel, data)` calls in `main.js`.
pub trait Events: Send + Sync {
    /// `install-progress`: `{ tag, pct, extracting }`.
    fn install_progress(&self, tag: &str, pct: f64, extracting: bool);
    /// `log`: one line for the activity log.
    fn log(&self, line: &str);
    /// `progress`: download or conversion progress as the JSON object the UI reads.
    fn progress(&self, data: serde_json::Value);
}

/// Events that go nowhere, for tests and background work.
pub struct NoEvents;

impl Events for NoEvents {
    fn install_progress(&self, _: &str, _: f64, _: bool) {}
    fn log(&self, _: &str) {}
    fn progress(&self, _: serde_json::Value) {}
}
