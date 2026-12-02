//! Live: real YouTube downloads on a temporary profile. Needs STARPORT_YTDLP (a yt-dlp.exe to copy),
//! node and ffmpeg on PATH. `cargo test --test live_download -- --ignored --nocapture`.
use std::path::PathBuf;

use starport_core::{
    Lang, NoEvents, Paths,
    download::{Config, Downloader, NoYoutube, Request},
    media::probe,
    tools::Ffmpeg,
};

const URL: &str = "https://www.youtube.com/watch?v=jNQXAC9IVRw";

#[tokio::test]
#[ignore = "network: downloads a YouTube video"]
async fn live_downloads() {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::new(dir.path().join("StarPort"));
    std::fs::create_dir_all(paths.bin()).unwrap();
    std::fs::copy(
        std::env::var("STARPORT_YTDLP").expect("STARPORT_YTDLP"),
        paths.local("yt-dlp"),
    )
    .unwrap();
    let out = dir.path().join("out");
    let node = String::from_utf8(
        std::process::Command::new("where")
            .arg("node")
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let config = Config {
        downloads: out.clone(),
        plugin_dir: PathBuf::from("../../vendor/yt-dlp-plugins"),
        js_runtime: Some(format!("node:{}", node.lines().next().unwrap().trim())),
    };
    let d = Downloader::default();
    let video = Request {
        url: URL.into(),
        kind: "video".into(),
        quality: "best".into(),
        language: Lang::En,
        ..Default::default()
    };

    let first = d
        .download(video.clone(), &paths, &config, &NoYoutube, &NoEvents)
        .await
        .unwrap();
    assert_eq!((first.code, first.error.as_str()), (0, ""), "{first:?}");
    assert_eq!(first.files, [out.join("Me at the zoo.mp4")]);
    let info = probe(&paths, Ffmpeg::Path, &first.files[0]).await.unwrap();
    assert_eq!(info.v.unwrap().codec_name, "h264");

    let second = d
        .download(video, &paths, &config, &NoYoutube, &NoEvents)
        .await
        .unwrap();
    assert_eq!(
        second.files,
        [out.join("Me at the zoo 2.mp4")],
        "{second:?}"
    );

    let clip = Request {
        url: URL.into(),
        kind: "audio".into(),
        quality: "mp3".into(),
        language: Lang::En,
        section: Some(serde_json::json!({ "start": "0:02", "end": "0:06" })),
        ..Default::default()
    };
    let audio = d
        .download(clip, &paths, &config, &NoYoutube, &NoEvents)
        .await
        .unwrap();
    assert_eq!(audio.code, 0, "{audio:?}");
    assert!(
        audio.files[0].to_string_lossy().ends_with(".mp3"),
        "{audio:?}"
    );
    let info = probe(&paths, Ffmpeg::Path, &audio.files[0]).await.unwrap();
    assert!(
        (info.duration - 4.0).abs() < 0.3,
        "duration {}",
        info.duration
    );

    let leftovers: Vec<_> = std::fs::read_dir(&out)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(".frameport-"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
    let bad = d
        .download(
            Request {
                url: "ftp://x".into(),
                language: Lang::En,
                ..Default::default()
            },
            &paths,
            &config,
            &NoYoutube,
            &NoEvents,
        )
        .await;
    assert_eq!(
        bad.unwrap_err(),
        "Invalid link. It must start with http:// or https://"
    );
    println!(
        "saved: {:?} {:?} {:?}",
        first.files, second.files, audio.files
    );
}

#[tokio::test]
#[ignore = "network: reads a YouTube page"]
async fn live_preview() {
    use starport_core::preview::Previewer;
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::new(dir.path().join("StarPort"));
    std::fs::create_dir_all(paths.bin()).unwrap();
    std::fs::copy(
        std::env::var("STARPORT_YTDLP").expect("STARPORT_YTDLP"),
        paths.local("yt-dlp"),
    )
    .unwrap();
    let node = String::from_utf8(
        std::process::Command::new("where")
            .arg("node")
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let runtime = format!("node:{}", node.lines().next().unwrap().trim());
    let (http, p) = (reqwest::Client::new(), Previewer::default());
    // A newer request replaces an older one still running: the older returns None.
    let (old, new) = tokio::join!(
        p.preview(
            &http,
            &paths,
            "https://www.youtube.com/watch?v=BaW_jenozKc",
            false,
            Lang::En,
            Some(&runtime),
            &NoYoutube
        ),
        async {
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            p.preview(
                &http,
                &paths,
                URL,
                false,
                Lang::En,
                Some(&runtime),
                &NoYoutube,
            )
            .await
        }
    );
    assert!(old.is_none());
    let new = new.expect("preview");
    assert_eq!(
        (
            new.title.as_str(),
            new.uploader.as_str(),
            new.duration,
            new.max_height
        ),
        ("Me at the zoo", "jawed", 19.0, 240.0)
    );
    assert!(
        new.thumbnail.starts_with("data:image/"),
        "{}",
        &new.thumbnail[..new.thumbnail.len().min(40)]
    );
    assert!(
        p.preview(
            &http,
            &paths,
            "not a link",
            false,
            Lang::En,
            None,
            &NoYoutube
        )
        .await
        .is_none()
    );
}

/// ADR-018: Deno lands next to yt-dlp and yt-dlp uses that copy (the PATH one on this PC is older).
#[tokio::test]
#[ignore = "network: downloads Deno"]
async fn live_install_deno() {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::new(dir.path().join("StarPort"));
    starport_core::tools::install_deno(&reqwest::Client::new(), &paths, Lang::En, &NoEvents)
        .await
        .unwrap();
    let deno = starport_core::tools::find_deno(&paths).expect("deno.exe in bin");
    let version = std::process::Command::new(&deno)
        .arg("--version")
        .output()
        .unwrap();
    let version = String::from_utf8_lossy(&version.stdout);
    let ours = version.split_whitespace().nth(1).unwrap().to_string();
    std::fs::copy(
        std::env::var("STARPORT_YTDLP").expect("STARPORT_YTDLP"),
        paths.local("yt-dlp"),
    )
    .unwrap();
    let out = std::process::Command::new(paths.local("yt-dlp"))
        .args(["-v", "-s", "--no-cache-dir", URL])
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{log}");
    let runtimes = log
        .lines()
        .find(|l| l.contains("JS runtimes"))
        .unwrap_or_default();
    assert!(runtimes.contains(&format!("deno-{ours}")), "{runtimes}");
    assert!(log.contains("[jsc:deno]"), "challenge solved by deno");
}
