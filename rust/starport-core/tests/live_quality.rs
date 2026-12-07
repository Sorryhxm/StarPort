//! `test-download-quality.js` in Rust: a generated clip served over local HTTP goes through the real
//! downloader as H.264, again (numbered copy), H.265, original and MP3. Temp profile only.
//! Needs STARPORT_YTDLP and ffmpeg/ffprobe on PATH.
//! `cargo test --test live_quality -- --ignored --nocapture`.
use std::{path::Path, process::Command, sync::Mutex};

use serde_json::{Value, json};
use starport_core::{
    Events, Paths,
    download::{Config, Downloader, NoYoutube, Request},
    media::probe,
    tools::Ffmpeg,
};

#[derive(Default)]
struct Labels(Mutex<Vec<String>>);

impl Events for Labels {
    fn install_progress(&self, _: &str, _: f64, _: bool) {}
    fn log(&self, _: &str) {}
    fn progress(&self, data: Value) {
        if let Some(label) = data["label"].as_str() {
            self.0.lock().unwrap().push(label.to_string());
        }
    }
}

fn name(file: &Path) -> String {
    file.file_name().unwrap().to_string_lossy().into_owned()
}

#[tokio::test]
#[ignore = "runs yt-dlp and FFmpeg"]
async fn live_quality() {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::new(dir.path().join("StarPort"));
    std::fs::create_dir_all(paths.bin()).unwrap();
    std::fs::copy(
        std::env::var("STARPORT_YTDLP").expect("STARPORT_YTDLP"),
        paths.local("yt-dlp"),
    )
    .unwrap();
    let source = dir.path().join("Clip.mp4");
    let made = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x240:rate=30:duration=1",
        ])
        .args([
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=44100:duration=1",
            "-c:v",
            "libx264",
        ])
        .args([
            "-preset",
            "veryfast",
            "-crf",
            "18",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-b:a",
            "128k",
            "-shortest",
        ])
        .arg(&source)
        .status()
        .unwrap();
    assert!(made.success());
    let bytes = std::fs::read(&source).unwrap();
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let url = format!(
        "http://127.0.0.1:{}/Clip.mp4",
        server.server_addr().to_ip().unwrap().port()
    );
    std::thread::spawn(move || {
        for req in server.incoming_requests() {
            let header: tiny_http::Header = "Content-Type: video/mp4".parse().unwrap();
            let _ = req.respond(tiny_http::Response::from_data(bytes.clone()).with_header(header));
        }
    });

    let (out, audio) = (dir.path().join("output"), dir.path().join("audio"));
    let config = Config {
        downloads: out.clone(),
        plugin_dir: "unused".into(),
        js_runtime: None,
    };
    let d = Downloader::default();
    let events = Labels::default();
    let req = |extra: Value| -> Request {
        let mut base = json!({ "url": url, "kind": "video", "quality": "best", "encoder": "auto",
            "output": "h264", "folder": out, "language": "en" });
        base.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        serde_json::from_value(base).unwrap()
    };
    let run = |r: Request| d.download(r, &paths, &config, &NoYoutube, &events);

    let first = run(req(json!({}))).await.unwrap();
    assert_eq!(first.code, 0, "{first:?}");
    assert!(
        events
            .0
            .lock()
            .unwrap()
            .iter()
            .any(|l| l.contains("Converting to H.264")),
        "H.264 must re-encode"
    );
    let (src_size, out_size) = (
        std::fs::metadata(&source).unwrap().len(),
        std::fs::metadata(&first.files[0]).unwrap().len(),
    );
    assert!(
        out_size > src_size,
        "high quality output should exceed the source: {src_size} -> {out_size}"
    );
    let second = run(req(json!({}))).await.unwrap();
    assert_eq!(name(&second.files[0]), "Clip 2.mp4");
    let hevc = run(req(json!({ "output": "hevc" }))).await.unwrap();
    assert_eq!(name(&hevc.files[0]), "Clip 3.mp4");
    assert_eq!(
        probe(&paths, Ffmpeg::Path, &hevc.files[0])
            .await
            .unwrap()
            .v
            .unwrap()
            .codec_name,
        "hevc"
    );
    let original = run(req(json!({ "output": "original" }))).await.unwrap();
    assert_eq!(name(&original.files[0]), "Clip 4.mp4");
    let mp3 = run(req(
        json!({ "kind": "audio", "quality": "mp3", "folder": audio }),
    ))
    .await
    .unwrap();
    assert_eq!(name(&mp3.files[0]), "Clip.mp3");
    let mut saved: Vec<_> = std::fs::read_dir(&out)
        .unwrap()
        .flatten()
        .map(|e| name(&e.path()))
        .collect();
    saved.sort();
    assert_eq!(
        saved,
        ["Clip 2.mp4", "Clip 3.mp4", "Clip 4.mp4", "Clip.mp4"]
    );
    println!("H.264 {src_size} -> {out_size} bytes; numbered H.265/original copies and MP3");
}
