//! Live check of Wave 2 (ADR-012): real YouTube downloads through `starport_core` with PO Tokens
//! minted in a hidden Tauri webview, on a temporary profile. Prints PASS/FAIL and exits.
//! Needs STARPORT_YTDLP (a current yt-dlp.exe), node and ffmpeg on PATH.
//! `cargo run --bin live_pot` from `rust/starport-webview`.
use std::{path::PathBuf, process::Command, sync::Arc, time::Instant};

use starport_core::{
    Lang, NoEvents, Paths,
    download::{Config, Downloader, Request, Youtube},
    youtube::BotGuard,
};
use starport_webview::TauriBrowser;
use tauri::AppHandle;

const URL: &str = "https://www.youtube.com/watch?v=jNQXAC9IVRw";

async fn run(app: AppHandle) -> Result<String, String> {
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let paths = Paths::new(dir.path().join("StarPort"));
    std::fs::create_dir_all(paths.bin()).map_err(|e| e.to_string())?;
    let ytdlp = std::env::var("STARPORT_YTDLP").map_err(|_| "set STARPORT_YTDLP")?;
    std::fs::copy(&ytdlp, paths.local("yt-dlp")).map_err(|e| e.to_string())?;
    let node = String::from_utf8_lossy(
        &Command::new("where")
            .arg("node")
            .output()
            .map_err(|e| e.to_string())?
            .stdout,
    )
    .lines()
    .next()
    .ok_or("node not on PATH")?
    .trim()
    .to_string();
    let plugins = PathBuf::from("../../vendor/yt-dlp-plugins")
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let out = dir.path().join("out");
    let config = Config {
        downloads: out.clone(),
        plugin_dir: plugins.clone(),
        js_runtime: Some(format!("node:{node}")),
    };
    let browser = TauriBrowser {
        app,
        profile: paths.data.join("youtube-guest-webview"),
    };
    let bg = BotGuard::new(Arc::new(browser), Arc::new(NoEvents), plugins);

    // 1) The normal path: the downloader with PO Token arguments.
    let t = Instant::now();
    let video = Request {
        url: URL.into(),
        kind: "video".into(),
        quality: "best".into(),
        language: Lang::En,
        ..Default::default()
    };
    let first = Downloader::default()
        .download(video, &paths, &config, &bg, &NoEvents)
        .await?;
    if first.code != 0 || first.files != [out.join("Me at the zoo.mp4")] {
        return Err(format!("download: {first:?}"));
    }
    println!(
        "1 download ok in {:?}, tokens so far {}",
        t.elapsed(),
        bg.minted()
    );

    // 2) The bot-check retry: guest cookies + mweb, which always asks for a token.
    let guest = paths.guest_cookie_file();
    if !bg.guest_cookies(&guest).await? {
        return Err("no guest cookies written".into());
    }
    let cookies = std::fs::read_to_string(&guest).map_err(|e| e.to_string())?;
    println!("2 guest cookies: {} lines", cookies.lines().count() - 1);
    let before = bg.minted();
    let mut args: Vec<String> = ["--no-playlist", "--no-warnings", "-f", "bv*+ba/b", "-P"]
        .map(String::from)
        .into();
    args.push(out.to_string_lossy().into_owned());
    args.extend([
        "-o".into(),
        "retry.%(ext)s".into(),
        "--js-runtimes".into(),
        format!("node:{node}"),
    ]);
    args.extend([
        "--remote-components".into(),
        "ejs:github".into(),
        "--cookies".into(),
        guest.to_string_lossy().into_owned(),
    ]);
    args.extend(bg.pot_args(Lang::En).await);
    args.extend([
        "--extractor-args".into(),
        "youtube:player_client=mweb,tv,web_safari;fetch_pot=always".into(),
        "--".into(),
        URL.into(),
    ]);
    let ok = Command::new(paths.local("yt-dlp"))
        .args(&args)
        .status()
        .map_err(|e| e.to_string())?
        .success();
    let saved = std::fs::read_dir(&out)
        .map_err(|e| e.to_string())?
        .flatten()
        .any(|e| e.file_name().to_string_lossy().starts_with("retry."));
    let retry_tokens = bg.minted() - before;
    bg.close().await;
    if ok && saved && retry_tokens > 0 {
        Ok(format!(
            "PASS tokens={} retry_tokens={retry_tokens}",
            bg.minted()
        ))
    } else {
        Err(format!(
            "retry: ytdlp_ok={ok} saved={saved} retry_tokens={retry_tokens}"
        ))
    }
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                let rt = tokio::runtime::Runtime::new().expect("tokio");
                let code = match rt.block_on(run(handle.clone())) {
                    Ok(msg) => {
                        println!("{msg}");
                        0
                    }
                    Err(msg) => {
                        println!("FAIL {msg}");
                        1
                    }
                };
                handle.exit(code);
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("tauri app")
        // Closing the last hidden page must not end the app; only handle.exit(code) does.
        .run(|_, event| {
            if let tauri::RunEvent::ExitRequested {
                code: None, api, ..
            } = event
            {
                api.prevent_exit();
            }
        });
}
