//! The `download` IPC handler of `main.js`: yt-dlp with progress, conversion of each file while the
//! next one downloads, the YouTube bot-check retry, never-overwrite names and temp-file cleanup.
use std::{
    collections::HashSet,
    hash::{BuildHasher, Hasher},
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::{
    Events, Lang, Paths,
    download_path::{Reserved, extname, reserve_versioned_path},
    media::{Job, Media, Target},
    proc::Runner,
    tools::{self, Ffmpeg},
};

/// The `download` request the UI sends.
#[derive(Debug, Default, Clone, serde::Deserialize)]
#[serde(default)]
pub struct Request {
    pub url: String,
    /// `video` or `audio`.
    pub kind: String,
    /// Video: `best` or a height. Audio: `mp3`, `wav` or `flac`.
    pub quality: String,
    pub playlist: bool,
    pub encoder: Option<String>,
    pub output: Option<String>,
    pub language: Lang,
    pub folder: Option<String>,
    pub section: Option<Value>,
}

/// What the UI gets back: exit code (0 ok, -1 cancelled), saved files, last error.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Outcome {
    pub code: i32,
    pub files: Vec<PathBuf>,
    pub error: String,
}

/// App settings the handler reads instead of Electron globals.
pub struct Config {
    /// `app.getPath('downloads')`.
    pub downloads: PathBuf,
    /// The bundled bgutil plugin folder (`pluginDir()`).
    pub plugin_dir: PathBuf,
    /// `--js-runtimes` value, e.g. `node:C:\...\node.exe`; Electron passed itself as Node.
    pub js_runtime: Option<String>,
}

/// The YouTube pieces from `youtube-pot.js`, ported in Wave 2.
pub trait Youtube: Send + Sync {
    /// `potArgs`: plugin arguments pointing yt-dlp at the PO Token server, or none if it failed.
    fn pot_args(&self, lang: Lang) -> BoxFuture<'_, Vec<String>>;
    /// `writeGuestCookies`: signed-out YouTube cookies written to `file`; whether any were written.
    fn guest_cookies<'a>(&'a self, file: &'a Path) -> BoxFuture<'a, Result<bool, String>>;
}

/// No PO Token server and no guest cookies.
pub struct NoYoutube;

impl Youtube for NoYoutube {
    fn pot_args(&self, _: Lang) -> BoxFuture<'_, Vec<String>> {
        Box::pin(async { Vec::new() })
    }
    fn guest_cookies<'a>(&'a self, _: &'a Path) -> BoxFuture<'a, Result<bool, String>> {
        Box::pin(async { Ok(false) })
    }
}

// Fallback clients: mweb uses a PO Token; tv and web_safari do not.
const FALLBACK_CLIENTS: &str = "mweb,tv,web_safari";

/// `isYoutube`: `/^https?:\/\/([\w-]+\.)*(youtube\.com|youtu\.be)\//i` (`\w` ASCII).
pub fn is_youtube(link: &str) -> bool {
    let lower = link.to_ascii_lowercase();
    let Some(rest) = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
    else {
        return false;
    };
    let Some((host, _)) = rest.split_once('/') else {
        return false;
    };
    let label = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    };
    ["youtube.com", "youtu.be"].iter().any(|d| {
        host == *d
            || host
                .strip_suffix(d)
                .and_then(|p| p.strip_suffix('.'))
                .is_some_and(|p| p.split('.').all(label))
    })
}

/// `/^https?:\/\/\S+$/i`.
pub fn is_link(link: &str) -> bool {
    let lower = link.get(..8).unwrap_or(link).to_ascii_lowercase();
    let rest = if lower.starts_with("https://") {
        &link[8..]
    } else if lower.starts_with("http://") {
        &link[7..]
    } else {
        return false;
    };
    !rest.is_empty() && !rest.chars().any(is_js_space)
}

/// JS `\s`.
fn is_js_space(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{FEFF}'
}

/// `parseFloat(text) || 0`: the longest number at the start, after leading spaces.
fn parse_float_prefix(text: &str) -> f64 {
    let t = text.trim_start_matches(is_js_space);
    (1..=t.len())
        .rev()
        .filter(|&i| t.is_char_boundary(i))
        .find_map(|i| t[..i].parse::<f64>().ok().filter(|x| x.is_finite()))
        .unwrap_or(0.0)
}

/// The yt-dlp arguments the handler builds, before `--` and the link.
#[expect(
    clippy::too_many_arguments,
    reason = "every input of the JS args block"
)]
pub fn build_args(
    req: &Request,
    folder: &Path,
    temp_prefix: &str,
    section: Option<&str>,
    ff: Ffmpeg,
    paths: &Paths,
    cookies: bool,
    pot: &[String],
    js_runtime: Option<&str>,
) -> Vec<String> {
    let mut a: Vec<String> = vec![
        "-P".into(),
        folder.to_string_lossy().into(),
        // Limit the file name length for Windows' path limit.
        "-o".into(),
        format!("{temp_prefix}%(title).180B.%(ext)s"),
        "--no-overwrites".into(),
        "--no-mtime".into(),
        "--newline".into(),
        // yt-dlp.exe ignores PYTHONIOENCODING and prints in the Windows code page.
        "--encoding".into(),
        "utf-8".into(),
        "--progress".into(),
        "--concurrent-fragments".into(),
        "8".into(),
    ];
    if let Some(runtime) = js_runtime {
        a.extend(["--js-runtimes".into(), runtime.into()]);
    }
    a.extend([
        "--remote-components".into(), "ejs:github".into(), "--progress-template".into(),
        "download:[P]%(progress._percent_str)s|%(progress._speed_str)s|%(progress._eta_str)s|%(info.playlist_index)s|%(info.n_entries)s".into(),
        // A file name as soon as each file is done, so it converts while the next one downloads.
        "--print".into(), "after_move:[F]%(filepath)j".into(),
        if req.playlist { "--yes-playlist" } else { "--no-playlist" }.into(),
    ]);
    // Re-encode at the cut so it lands on the requested time, not the nearest keyframe.
    if let Some(section) = section {
        a.extend([
            "--download-sections".into(),
            format!("*{section}"),
            "--force-keyframes-at-cuts".into(),
        ]);
    }
    if ff == Ffmpeg::Local {
        a.extend([
            "--ffmpeg-location".into(),
            paths.bin().to_string_lossy().into(),
        ]);
    }
    if cookies {
        a.extend([
            "--cookies".into(),
            paths.cookie_file().to_string_lossy().into(),
        ]);
    }
    a.extend(pot.iter().cloned());
    if req.kind == "audio" {
        a.extend(["-f", "ba/b", "-x", "--audio-format"].map(String::from));
        a.push(req.quality.clone());
        a.extend(["--audio-quality", "0", "--embed-metadata"].map(String::from));
    } else {
        // Highest resolution and fps first, then the highest bit rate among what is left.
        let res = if req.quality == "best" {
            "res".to_string()
        } else {
            format!("res:{}", req.quality)
        };
        a.extend([
            "-f".into(),
            "bv+ba/b".into(),
            "-S".into(),
            format!("{res},fps,hdr:sdr,br"),
        ]);
        a.extend(["--merge-output-format", "mp4", "--remux-video", "mp4"].map(String::from));
    }
    a
}

/// A `[P]` progress line as the `progress` event the UI reads, or `None` to skip it.
fn progress_event(line: &str, label: &str) -> Value {
    let parts: Vec<&str> = line[3..]
        .split('|')
        .map(|s| s.trim_matches(is_js_space))
        .collect();
    let get = |i: usize| parts.get(i).copied().unwrap_or("");
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let item = if digits(get(3)) && digits(get(4)) {
        format!("{}/{}", get(3), get(4))
    } else {
        String::new()
    };
    json!({ "stage": "download", "pct": parse_float_prefix(get(0)), "speed": get(1), "eta": get(2), "label": label, "item": item })
}

/// A random `.frameport-<16 hex>-` prefix for this download's temp files.
fn temp_prefix() -> String {
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
    );
    format!(".frameport-{:016x}-", h.finish())
}

struct Entry {
    source: PathBuf,
    named_source: PathBuf,
    file: PathBuf,
    reserved: Reserved,
    converted: bool,
}

/// What the line handler and the converter share.
#[derive(Default)]
struct Shared {
    seen: HashSet<PathBuf>,
    reserved: HashSet<String>,
    last_error: String,
}

#[derive(Default)]
pub struct Downloader {
    busy: AtomicBool,
    pub runner: Runner,
    pub media: Media,
}

impl Downloader {
    pub fn busy(&self) -> bool {
        self.busy.load(Ordering::SeqCst)
    }

    /// `download`: runs one request to the end. `Err` is a request the UI must fix (bad link, missing
    /// tools, a download already running); a failed download is an `Outcome` with a non-zero code.
    pub async fn download(
        &self,
        req: Request,
        paths: &Paths,
        config: &Config,
        yt: &dyn Youtube,
        events: &dyn Events,
    ) -> Result<Outcome, String> {
        let lang = req.language;
        let link = req.url.trim_matches(is_js_space).to_string();
        if self.busy() {
            return Err(lang.say("มีงานดาวน์โหลดกำลังทำงานอยู่", "A download is already running"));
        }
        if !is_link(&link) {
            return Err(lang.say(
                "ลิงก์ไม่ถูกต้อง ต้องขึ้นต้นด้วย http:// หรือ https://",
                "Invalid link. It must start with http:// or https://",
            ));
        }
        // A section applies to a single video only.
        let wants_section = req.section.as_ref().is_some_and(|s| !s.is_null()) && !req.playlist;
        let section = if wants_section {
            clip_rs::port::clip_section(req.section.clone().unwrap_or_default())
                .ok()
                .and_then(|v| v.as_str().map(String::from))
        } else {
            None
        };
        if wants_section && section.is_none() {
            return Err(lang.say(
                "ช่วงเวลาไม่ถูกต้อง ใช้รูปแบบ นาที:วินาที และเวลาจบต้องมากกว่าเวลาเริ่ม",
                "Invalid section. Use minutes:seconds, and the end must be after the start.",
            ));
        }
        let (bin, ff) = (tools::find_ytdlp(paths), tools::find_ffmpeg(paths).await);
        let bin = bin.ok_or_else(|| lang.say("ยังไม่มี yt-dlp", "yt-dlp is not installed"))?;
        let ff = ff.ok_or_else(|| lang.say("ยังไม่มี ffmpeg", "FFmpeg is not installed"))?;
        let folder = req
            .folder
            .clone()
            .filter(|f| !f.is_empty())
            .map_or_else(|| config.downloads.clone(), PathBuf::from);
        std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;

        self.busy.store(true, Ordering::SeqCst);
        self.runner.reset();
        let prefix = temp_prefix();
        let preserve = Mutex::new(HashSet::<PathBuf>::new());
        let outcome = self
            .run(
                &req,
                &link,
                &bin,
                ff,
                section.as_deref(),
                &folder,
                &prefix,
                &preserve,
                paths,
                config,
                yt,
                events,
            )
            .await;
        // Remove this download's leftovers; keep files that could not be renamed.
        if let Ok(names) = std::fs::read_dir(&folder) {
            let preserve = preserve.lock().unwrap_or_else(|e| e.into_inner());
            for entry in names.flatten() {
                let path = entry.path();
                if entry.file_name().to_string_lossy().starts_with(&prefix)
                    && !preserve.contains(&path)
                {
                    let _ = if path.is_dir() {
                        std::fs::remove_dir_all(&path)
                    } else {
                        std::fs::remove_file(&path)
                    };
                }
            }
        }
        self.busy.store(false, Ordering::SeqCst);
        Ok(outcome)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the handler's locals, split out so cleanup always runs"
    )]
    async fn run(
        &self,
        req: &Request,
        link: &str,
        bin: &Path,
        ff: Ffmpeg,
        section: Option<&str>,
        folder: &Path,
        prefix: &str,
        preserve: &Mutex<HashSet<PathBuf>>,
        paths: &Paths,
        config: &Config,
        yt: &dyn Youtube,
        events: &dyn Events,
    ) -> Outcome {
        let lang = req.language;
        let target = req
            .output
            .as_deref()
            .map_or(Some(Target::H264), Target::parse);
        let video_target = if req.kind == "video" { target } else { None };
        let signed_in = paths.cookie_file().exists();
        let pot = if is_youtube(link) {
            yt.pot_args(lang).await
        } else {
            Vec::new()
        };
        let args = build_args(
            req,
            folder,
            prefix,
            section,
            ff,
            paths,
            signed_in,
            &pot,
            config.js_runtime.as_deref(),
        );
        let shared = Mutex::new(Shared::default());
        let lock = || shared.lock().unwrap_or_else(|e| e.into_inner());
        let (tx, mut rx) = mpsc::unbounded_channel::<(PathBuf, PathBuf, Reserved)>();
        let label = lang.say("กำลังดาวน์โหลด", "Downloading");

        let download = async {
            let mut last = None::<Instant>;
            let mut on_line = |line: &str| {
                if line.starts_with("[P]") {
                    let event = progress_event(line, &label);
                    let pct = event["pct"].as_f64().unwrap_or(0.0);
                    if last.is_some_and(|t: Instant| t.elapsed() < Duration::from_millis(120))
                        && pct < 100.0
                    {
                        return;
                    }
                    last = Some(Instant::now());
                    events.progress(event);
                } else if let Some(json) = line.strip_prefix("[F]") {
                    let Ok(file) = serde_json::from_str::<String>(json.trim()).map(PathBuf::from)
                    else {
                        return;
                    };
                    let mut s = lock();
                    if !s.seen.insert(file.clone()) {
                        return;
                    }
                    let base = file
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let named = file.with_file_name(base.strip_prefix(prefix).unwrap_or(&base));
                    let final_ext = if video_target.is_some() {
                        ".mp4".into()
                    } else {
                        extname(&file)
                    };
                    let reserved =
                        reserve_versioned_path(folder, &named, &final_ext, &mut s.reserved);
                    if reserved.version > 1 {
                        let saved = if video_target.is_some() {
                            &reserved.final_path
                        } else {
                            &reserved.path
                        };
                        let saved = saved
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        let v = reserved.version;
                        events.log(&lang.say(
                            format!("มีไฟล์ชื่อนี้แล้ว บันทึกเป็นเวอร์ชัน {v}: {saved}"),
                            format!("This clip already exists. Saved as version {v}: {saved}"),
                        ));
                    }
                    let _ = tx.send((file, named, reserved));
                } else {
                    if let Some(error) = line.strip_prefix("ERROR:") {
                        lock().last_error = error.trim_start_matches(is_js_space).to_string();
                    }
                    events.log(line);
                }
            };
            let mut full = args.clone();
            full.extend(["--".into(), link.into()]);
            let mut code = self.runner.run(bin, &full, &mut on_line).await;
            // A bot check before any file: retry with guest cookies and other clients, no sign-in.
            let bot_check = lock()
                .last_error
                .to_lowercase()
                .contains("sign in to confirm");
            if code != 0
                && !self.runner.cancelled()
                && lock().seen.is_empty()
                && is_youtube(link)
                && bot_check
            {
                events.log(&lang.say(
                    "YouTube ขอยืนยันว่าไม่ใช่บอท กำลังลองวิธีอื่นที่ไม่ต้องเข้าสู่ระบบ…",
                    "YouTube asked to confirm you are not a bot. Retrying without sign-in…",
                ));
                events.progress(json!({ "stage": "download", "pct": 0, "label": lang.say("กำลังลองใหม่", "Retrying") }));
                let guest = !signed_in
                    && yt
                        .guest_cookies(&paths.guest_cookie_file())
                        .await
                        .unwrap_or_else(|e| {
                            events.log(&e);
                            false
                        });
                lock().last_error.clear();
                let mut retry = args.clone();
                if guest {
                    retry.extend([
                        "--cookies".into(),
                        paths.guest_cookie_file().to_string_lossy().into(),
                    ]);
                }
                retry.extend([
                    "--extractor-args".into(),
                    format!("youtube:player_client={FALLBACK_CLIENTS};fetch_pot=always"),
                ]);
                retry.extend(["--".into(), link.into()]);
                code = self.runner.run(bin, &retry, &mut on_line).await;
            }
            drop(tx);
            code
        };

        let convert = async {
            let (mut completed, mut convert_code) = (Vec::new(), 0);
            let job = Job {
                paths,
                ff,
                runner: &self.runner,
                events,
                lang,
            };
            while let Some((file, named, reserved)) = rx.recv().await {
                let mut result = (if self.runner.cancelled() { -1 } else { 0 }, file.clone());
                if let Some(t) = video_target.filter(|_| !self.runner.cancelled()) {
                    let name = named
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    result = self
                        .media
                        .convert(
                            &job,
                            &file,
                            req.encoder.as_deref().unwrap_or("auto"),
                            t,
                            &name,
                        )
                        .await
                        .unwrap_or_else(|e| {
                            events.log(&e);
                            lock().last_error = e;
                            (1, file.clone())
                        });
                }
                if result.0 != 0 {
                    convert_code = result.0;
                }
                completed.push(Entry {
                    converted: result.0 == 0 && video_target.is_some(),
                    source: file,
                    named_source: named,
                    file: result.1,
                    reserved,
                });
            }
            (completed, convert_code)
        };

        let (mut code, (completed, mut convert_code)) = tokio::join!(download, convert);
        let mut files = Vec::new();
        for mut entry in completed {
            let mut destination = if entry.converted {
                entry.reserved.final_path.clone()
            } else {
                entry.reserved.path.clone()
            };
            if !entry.file.exists() {
                if entry.converted && entry.source.exists() {
                    entry.file = entry.source.clone();
                    entry.converted = false;
                    destination = entry.reserved.path.clone();
                    convert_code = 1;
                    let e = lang.say(
                        "ไฟล์แปลงไม่สำเร็จ กำลังบันทึกไฟล์ต้นฉบับแทน",
                        "Conversion output is missing; saving the original file instead",
                    );
                    events.log(&e);
                    lock().last_error = e;
                } else {
                    let f = entry.file.display();
                    let e = lang.say(
                        format!("ไม่พบไฟล์ที่ดาวน์โหลด: {f}"),
                        format!("Downloaded file not found: {f}"),
                    );
                    events.log(&e);
                    lock().last_error = e;
                    convert_code = 1;
                    continue;
                }
            }
            if destination.exists() {
                let ext = extname(&entry.reserved.final_path);
                let next =
                    reserve_versioned_path(folder, &entry.named_source, &ext, &mut lock().reserved);
                destination = if entry.converted {
                    next.final_path
                } else {
                    next.path
                };
            }
            if entry.converted {
                let _ = std::fs::remove_file(&entry.source);
            }
            let moved = std::fs::rename(&entry.file, &destination);
            match moved {
                Ok(()) => files.push(destination),
                Err(error) => {
                    let mut p = preserve.lock().unwrap_or_else(|e| e.into_inner());
                    p.insert(entry.source.clone());
                    p.insert(entry.file.clone());
                    files.push(entry.file.clone());
                    convert_code = 1;
                    let f = entry.file.display();
                    lock().last_error = error.to_string();
                    events.log(&lang.say(
                        format!("จัดชื่อไฟล์ไม่สำเร็จ ไฟล์ยังอยู่ที่ {f}: {error}"),
                        format!("Could not organize the file; it remains at {f}: {error}"),
                    ));
                }
            }
        }
        if code == 0 {
            code = convert_code;
        }
        if code == 0 && files.is_empty() {
            code = 1;
            lock().last_error = lang.say("ไม่มีไฟล์ที่ดาวน์โหลดสำเร็จ", "No downloaded file was produced");
        }
        let error = if code == 0 {
            String::new()
        } else {
            lock().last_error.clone()
        };
        Outcome {
            code: if self.runner.cancelled() { -1 } else { code },
            files,
            error,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(kind: &str, quality: &str) -> Request {
        Request {
            kind: kind.into(),
            quality: quality.into(),
            url: "https://youtu.be/x".into(),
            ..Default::default()
        }
    }

    #[test]
    fn args_match_main_js() {
        let paths = Paths::new(PathBuf::from(r"C:\d\StarPort"));
        let folder = Path::new(r"C:\Videos");
        let video = build_args(
            &req("video", "best"),
            folder,
            ".frameport-ab-",
            None,
            Ffmpeg::Path,
            &paths,
            false,
            &[],
            Some("node:n.exe"),
        );
        assert_eq!(
            &video[..4],
            [
                "-P",
                r"C:\Videos",
                "-o",
                ".frameport-ab-%(title).180B.%(ext)s"
            ]
        );
        assert_eq!(&video[12..14], ["--js-runtimes", "node:n.exe"]);
        assert!(
            video.ends_with(
                &[
                    "-f",
                    "bv+ba/b",
                    "-S",
                    "res,fps,hdr:sdr,br",
                    "--merge-output-format",
                    "mp4",
                    "--remux-video",
                    "mp4"
                ]
                .map(String::from)
            )
        );
        assert!(
            video.contains(&"--no-playlist".to_string())
                && !video.contains(&"--cookies".to_string())
        );
        let mut audio = req("audio", "mp3");
        audio.playlist = true;
        let pot = ["--plugin-dirs".to_string(), "p".to_string()];
        let a = build_args(
            &audio,
            folder,
            "x",
            Some("80-165"),
            Ffmpeg::Local,
            &paths,
            true,
            &pot,
            None,
        );
        let tail = [
            "--download-sections",
            "*80-165",
            "--force-keyframes-at-cuts",
            "--ffmpeg-location",
            r"C:\d\StarPort\bin",
            "--cookies",
            r"C:\d\StarPort\youtube-cookies.txt",
            "--plugin-dirs",
            "p",
            "-f",
            "ba/b",
            "-x",
            "--audio-format",
            "mp3",
            "--audio-quality",
            "0",
            "--embed-metadata",
        ];
        assert!(a.ends_with(&tail.map(String::from)), "{a:?}");
        assert!(
            a.contains(&"--yes-playlist".to_string()) && !a.contains(&"--js-runtimes".to_string())
        );
        assert!(
            build_args(
                &req("video", "1080"),
                folder,
                "x",
                None,
                Ffmpeg::Path,
                &paths,
                false,
                &[],
                None
            )
            .contains(&"res:1080,fps,hdr:sdr,br".to_string())
        );
    }

    #[test]
    fn links_and_progress() {
        assert!(
            is_youtube("https://www.youtube.com/watch?v=x")
                && is_youtube("HTTP://youtu.be/x")
                && is_youtube("https://m.youtube.com/x")
        );
        assert!(
            !is_youtube("https://notyoutube.com/x")
                && !is_youtube("https://youtube.com.evil.io/x")
                && !is_youtube("https://youtube.com")
        );
        assert!(
            is_link("https://a.b/c")
                && !is_link("ftp://a")
                && !is_link("https://a b")
                && !is_link("https://")
        );
        let p = progress_event("[P]  45.2%| 1.20MiB/s|00:03|2|5", "Downloading");
        assert_eq!(
            (p["pct"].as_f64(), p["speed"].as_str(), p["item"].as_str()),
            (Some(45.2), Some("1.20MiB/s"), Some("2/5"))
        );
        assert_eq!(progress_event("[P]N/A|||NA|NA", "x")["item"], "");
        assert_eq!(
            (parse_float_prefix(" 12.5%"), parse_float_prefix("x")),
            (12.5, 0.0)
        );
        assert!(temp_prefix().starts_with(".frameport-") && temp_prefix().len() == 28);
    }
}
