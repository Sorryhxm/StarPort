//! Installing, finding and updating yt-dlp and FFmpeg (`main.js` fetchTo, install-ytdlp,
//! install-ffmpeg, ytdlpVersion, findFfmpeg; `ytdlp-updater.js`). Windows only (ADR-006, ADR-017).
use std::{
    io,
    path::{Path, PathBuf},
    time::{Duration, Instant, UNIX_EPOCH},
};

use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use crate::{Events, Lang, Paths, proc};

const YTDLP_NAME: &str = "yt-dlp.exe";
const YTDLP_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe";
// Checked against the checksum file each publisher releases next to the file. It guards against a
// broken or altered download, not a compromised release (that needs signatures).
const YTDLP_SUMS: (&str, &str) = (
    "https://github.com/yt-dlp/yt-dlp/releases/latest/download/SHA2-256SUMS",
    YTDLP_NAME,
);
const FFMPEG_URL: &str = "https://github.com/yt-dlp/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip";
const FFMPEG_SUMS: (&str, &str) = (
    "https://github.com/yt-dlp/FFmpeg-Builds/releases/download/latest/checksums.sha256",
    "ffmpeg-master-latest-win64-gpl.zip",
);

const DENO_NAME: &str = "deno-x86_64-pc-windows-msvc.zip";
const DENO_URL: &str =
    "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-pc-windows-msvc.zip";
const DENO_SUMS: (&str, &str) = (
    "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-pc-windows-msvc.zip.sha256sum",
    DENO_NAME,
);

/// The sha256 for `name` from a `hash  name` sums file, or from PowerShell `Get-FileHash` output
/// (`Hash : ABC...` and `Path : ...\name`), which Deno publishes.
fn expected_sha256(text: &str, name: &str) -> Option<String> {
    if let Ok(serde_json::Value::String(hash)) =
        checksum_rs::port::sha256_for(text.into(), name.into())
    {
        return Some(hash);
    }
    let field = |key: &str| {
        text.lines().find_map(|l| {
            let (k, v) = l.split_once(':')?;
            (k.trim() == key).then(|| v.trim())
        })
    };
    let path = field("Path")?;
    let hash = field("Hash")?;
    let file = path.rsplit(['\\', '/']).next()?;
    (file == name && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| hash.to_ascii_lowercase())
}

fn failed(lang: Lang, status: impl std::fmt::Display) -> String {
    lang.say(
        format!("ดาวน์โหลดไม่สำเร็จ ({status})"),
        format!("Download failed ({status})"),
    )
}

/// `fetchTo`: download `url` to `dest` with progress for `tag`, then check its sha256 against the
/// `(sums url, file name)` checksum file. On error the caller removes `dest`.
pub async fn fetch_to(
    http: &reqwest::Client,
    url: &str,
    dest: &Path,
    tag: &str,
    lang: Lang,
    sums: (&str, &str),
    events: &dyn Events,
) -> Result<(), String> {
    let res = http.get(url).send().await.map_err(|e| e.to_string())?;
    if !res.status().is_success() {
        return Err(failed(lang, res.status().as_u16()));
    }
    let total = res.content_length().unwrap_or(0);
    let mut out = tokio::fs::File::create(dest)
        .await
        .map_err(|e| e.to_string())?;
    let mut hash = Sha256::new();
    let (mut got, mut last) = (0u64, None::<Instant>);
    let mut body = res.bytes_stream();
    while let Some(chunk) = body.next().await {
        let chunk = chunk.map_err(|e| e.to_string())?;
        got += chunk.len() as u64;
        hash.update(&chunk);
        out.write_all(&chunk).await.map_err(|e| e.to_string())?;
        if total > 0
            && (last.is_none_or(|t| t.elapsed() > Duration::from_millis(100)) || got >= total)
        {
            last = Some(Instant::now());
            events.install_progress(tag, got as f64 / total as f64 * 100.0, false);
        }
    }
    out.flush().await.map_err(|e| e.to_string())?;
    drop(out);
    let sums_res = http.get(sums.0).send().await.map_err(|e| e.to_string())?;
    if !sums_res.status().is_success() {
        return Err(failed(lang, sums_res.status().as_u16()));
    }
    let text = sums_res.text().await.map_err(|e| e.to_string())?;
    let expected = expected_sha256(&text, sums.1);
    let actual = format!("{:x}", hash.finalize());
    if expected.as_deref() != Some(actual.as_str()) {
        return Err(lang.say(
            "ไฟล์ที่ดาวน์โหลดตรวจ checksum ไม่ผ่าน",
            "Downloaded file failed checksum verification",
        ));
    }
    Ok(())
}

/// A path with `suffix` appended to its file name (`local('yt-dlp') + '.part'`).
fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// `install-ytdlp`: download yt-dlp into the bin folder, checksum-checked.
pub async fn install_ytdlp(
    http: &reqwest::Client,
    paths: &Paths,
    lang: Lang,
    events: &dyn Events,
) -> Result<(), String> {
    std::fs::create_dir_all(paths.bin()).map_err(|e| e.to_string())?;
    let target = paths.local("yt-dlp");
    let tmp = with_suffix(&target, ".part");
    let result = match fetch_to(http, YTDLP_URL, &tmp, "ytdlp", lang, YTDLP_SUMS, events).await {
        Ok(()) => std::fs::rename(&tmp, &target).map_err(|e| e.to_string()),
        Err(e) => Err(e),
    };
    let _ = std::fs::remove_file(&tmp);
    result
}

/// `install-ffmpeg` (Windows): download yt-dlp's FFmpeg build and keep only ffmpeg.exe and
/// ffprobe.exe. The caller clears the encoder cache afterwards (`encoderSupport.clear()`).
pub async fn install_ffmpeg(
    http: &reqwest::Client,
    paths: &Paths,
    lang: Lang,
    events: &dyn Events,
) -> Result<(), String> {
    std::fs::create_dir_all(paths.bin()).map_err(|e| e.to_string())?;
    let zip = paths.bin().join("ffmpeg.zip");
    let result = async {
        fetch_to(http, FFMPEG_URL, &zip, "ffmpeg", lang, FFMPEG_SUMS, events).await?;
        events.install_progress("ffmpeg", 100.0, true);
        let (zip, paths) = (zip.clone(), paths.clone());
        tokio::task::spawn_blocking(move || extract_tools(&zip, &paths))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())
    }
    .await;
    let _ = std::fs::remove_file(&zip);
    result
}

/// Copy `<top>/bin/ffmpeg.exe` and `<top>/bin/ffprobe.exe` out of the zip into the bin folder.
fn extract_tools(zip: &Path, paths: &Paths) -> io::Result<()> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(zip)?).map_err(io::Error::other)?;
    for name in ["ffmpeg", "ffprobe"] {
        let wanted = format!("/bin/{name}.exe");
        let entry = archive
            .file_names()
            .find(|n| n.ends_with(&wanted) && n.matches('/').count() == 2)
            .map(str::to_string)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("{name}.exe not in the zip"),
                )
            })?;
        let target = paths.local(name);
        let tmp = with_suffix(&target, ".part");
        io::copy(
            &mut archive.by_name(&entry).map_err(io::Error::other)?,
            &mut std::fs::File::create(&tmp)?,
        )?;
        std::fs::rename(&tmp, &target)?;
    }
    Ok(())
}

/// Deno for yt-dlp's YouTube JS challenges (ADR-018): `deno.exe` from the release zip into the bin
/// folder, next to yt-dlp, which finds it there without `--js-runtimes`.
pub async fn install_deno(
    http: &reqwest::Client,
    paths: &Paths,
    lang: Lang,
    events: &dyn Events,
) -> Result<(), String> {
    std::fs::create_dir_all(paths.bin()).map_err(|e| e.to_string())?;
    let zip = paths.bin().join("deno.zip");
    let result = async {
        fetch_to(http, DENO_URL, &zip, "deno", lang, DENO_SUMS, events).await?;
        events.install_progress("deno", 100.0, true);
        let (zip, target) = (zip.clone(), paths.local("deno"));
        tokio::task::spawn_blocking(move || -> io::Result<()> {
            let mut archive =
                zip::ZipArchive::new(std::fs::File::open(&zip)?).map_err(io::Error::other)?;
            let tmp = with_suffix(&target, ".part");
            io::copy(
                &mut archive.by_name("deno.exe").map_err(io::Error::other)?,
                &mut std::fs::File::create(&tmp)?,
            )?;
            std::fs::rename(&tmp, &target)
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
    }
    .await;
    let _ = std::fs::remove_file(&zip);
    result
}

pub fn find_deno(paths: &Paths) -> Option<PathBuf> {
    Some(paths.local("deno")).filter(|p| p.exists())
}

/// Node's `stat.mtimeMs`: `sec * 1000 + nsec / 1e6` in f64 (total nanoseconds would lose precision).
fn node_mtime_ms(since_epoch: Duration) -> f64 {
    since_epoch.as_secs() as f64 * 1000.0 + f64::from(since_epoch.subsec_nanos()) / 1e6
}

/// The version cache key, `${stat.size}:${stat.mtimeMs}` as Node writes it, so the cache the
/// Electron version left stays valid.
fn version_key(meta: &std::fs::Metadata) -> Option<String> {
    let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    let ms = checksum_rs::js::number_to_string(node_mtime_ms(modified));
    Some(format!("{}:{ms}", meta.len()))
}

/// `ytdlpVersion`: the installed yt-dlp version, cached by file size and modification time because
/// yt-dlp.exe takes about a second to start.
pub async fn ytdlp_version(paths: &Paths) -> Option<String> {
    let bin = paths.local("yt-dlp");
    let key = version_key(&std::fs::metadata(&bin).ok()?)?;
    let cache = paths.bin().join("yt-dlp-version.json");
    let cached: Option<serde_json::Value> = std::fs::read_to_string(&cache)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok());
    if let Some(c) = cached.filter(|c| c["key"] == key.as_str())
        && let Some(v) = c["version"].as_str().filter(|v| !v.is_empty())
    {
        return Some(v.to_string());
    }
    let version = proc::capture(&bin, &["--version"])
        .await
        .ok()?
        .trim()
        .to_string();
    if !version.is_empty() {
        let _ = std::fs::write(
            &cache,
            serde_json::json!({ "key": key, "version": version }).to_string(),
        );
    }
    Some(version).filter(|v| !v.is_empty())
}

/// Where FFmpeg is: the app's own copy, the one on `PATH`, or none (`findFfmpeg`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ffmpeg {
    Local,
    Path,
}

impl Ffmpeg {
    /// `ffBin(name, ff)`: the program to run.
    pub fn bin(self, paths: &Paths, name: &str) -> PathBuf {
        match self {
            Ffmpeg::Local => paths.local(name),
            Ffmpeg::Path => PathBuf::from(name),
        }
    }
}

pub async fn find_ffmpeg(paths: &Paths) -> Option<Ffmpeg> {
    if paths.local("ffmpeg").exists() && paths.local("ffprobe").exists() {
        return Some(Ffmpeg::Local);
    }
    let (a, b) = tokio::join!(
        proc::runs("ffmpeg", &["-version"]),
        proc::runs("ffprobe", &["-version"])
    );
    (a && b).then_some(Ffmpeg::Path)
}

/// `findYtdlp`: only the app's own yt-dlp, never one on `PATH` (it may be old and unable to `-U`).
pub fn find_ytdlp(paths: &Paths) -> Option<PathBuf> {
    Some(paths.local("yt-dlp")).filter(|p| p.exists())
}

/// `update-ytdlp`: `yt-dlp -U`; when GitHub's API rate limit blocks it, download the latest
/// release directly instead (`ytdlp-updater.js`).
pub async fn update_ytdlp(
    http: &reqwest::Client,
    paths: &Paths,
    lang: Lang,
    events: &dyn Events,
) -> Result<String, String> {
    let bin =
        find_ytdlp(paths).ok_or_else(|| lang.say("ยังไม่มี yt-dlp", "yt-dlp is not installed"))?;
    match proc::capture(&bin, &["-U"]).await {
        Ok(out) => Ok(out.trim().to_string()),
        Err(error) if is_rate_limited(&error) => {
            let tmp = with_suffix(&bin, ".update.part");
            let result =
                match fetch_to(http, YTDLP_URL, &tmp, "ytdlp", lang, YTDLP_SUMS, events).await {
                    Ok(()) => std::fs::rename(&tmp, &bin).map_err(|e| e.to_string()),
                    Err(e) => Err(e),
                };
            let _ = std::fs::remove_file(&tmp);
            result?;
            Ok(lang.say(
                "อัปเดต yt-dlp ผ่านลิงก์ดาวน์โหลดโดยตรง เนื่องจาก GitHub API เต็มโควตา",
                "Updated yt-dlp directly after the GitHub API rate limit.",
            ))
        }
        Err(error) => Err(error),
    }
}

/// `/HTTP Error 403:\s*rate limit exceeded/i`.
fn is_rate_limited(error: &str) -> bool {
    let lower = error.to_ascii_lowercase();
    lower.find("http error 403:").is_some_and(|i| {
        lower[i + 15..]
            .trim_start()
            .starts_with("rate limit exceeded")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_in_both_formats() {
        let hash = "cba84b26e0df5ae7f74fc66b86a95b866872a86292ebd84fa1e959927edd93bf";
        let ps = format!(
            "\r\nAlgorithm : SHA256\r\nHash      : {}\r\nPath      : C:\\a\\deno\\{DENO_NAME}\r\n",
            hash.to_uppercase()
        );
        assert_eq!(expected_sha256(&ps, DENO_NAME).as_deref(), Some(hash));
        assert_eq!(
            expected_sha256(&ps, "other.zip"),
            None,
            "path must name the file"
        );
        let plain = format!("{hash}  yt-dlp.exe\n");
        assert_eq!(expected_sha256(&plain, "yt-dlp.exe").as_deref(), Some(hash));
        assert_eq!(
            expected_sha256("Hash : xyz\nPath : deno.zip", "deno.zip"),
            None
        );
    }

    #[test]
    fn rate_limit_matches_like_the_js_regex() {
        assert!(is_rate_limited(
            "ERROR: Unable to obtain version info (HTTP Error 403: rate limit exceeded)"
        ));
        assert!(is_rate_limited("http error 403:rate LIMIT exceeded"));
        assert!(!is_rate_limited("HTTP Error 404: Not Found"));
        assert!(!is_rate_limited("HTTP Error 403: Forbidden"));
    }

    #[test]
    fn mtime_matches_node() {
        // Electron wrote "17840399:1792490066649.1145" for this file's size and mtime.
        let ms = node_mtime_ms(Duration::new(1_792_490_066, 649_114_500));
        assert_eq!(checksum_rs::js::number_to_string(ms), "1792490066649.1145");
    }

    #[test]
    fn paths_and_suffixes() {
        let paths = Paths::new(PathBuf::from(r"C:\x\StarPort"));
        assert_eq!(
            paths.local("yt-dlp"),
            PathBuf::from(r"C:\x\StarPort\bin\yt-dlp.exe")
        );
        assert_eq!(
            with_suffix(&paths.local("yt-dlp"), ".part"),
            PathBuf::from(r"C:\x\StarPort\bin\yt-dlp.exe.part")
        );
        assert_eq!(Lang::En.say("ไทย", "en"), "en");
        assert_eq!(Lang::Th.say("ไทย", "en"), "ไทย");
    }

    /// Live: installs into a temporary profile from GitHub. `cargo test -- --ignored`.
    #[tokio::test]
    #[ignore = "network: downloads yt-dlp and FFmpeg (~170 MB)"]
    async fn live_install_and_version() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path().join("StarPort"));
        let http = reqwest::Client::new();
        install_ytdlp(&http, &paths, Lang::En, &crate::NoEvents)
            .await
            .unwrap();
        let version = ytdlp_version(&paths).await.unwrap();
        assert!(version.starts_with("20"), "{version}");
        assert_eq!(
            ytdlp_version(&paths).await.as_deref(),
            Some(version.as_str()),
            "cached"
        );
        install_ffmpeg(&http, &paths, Lang::En, &crate::NoEvents)
            .await
            .unwrap();
        assert_eq!(find_ffmpeg(&paths).await, Some(Ffmpeg::Local));
        assert!(proc::runs(paths.local("ffprobe"), &["-version"]).await);
    }
}
