//! The link preview card (`main.js` preview, thumbnailData): title, channel, length, best quality,
//! playlist size and a thumbnail as a data URL. A new request stops the one still running.
use std::{process::Stdio, sync::Arc, time::Duration};

use base64::Engine;
use serde_json::Value;
use tokio::sync::Notify;

use crate::{
    Lang, Paths,
    download::{Youtube, is_link, is_youtube},
    proc, tools,
};

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub title: String,
    pub uploader: String,
    pub duration: f64,
    pub max_height: f64,
    pub count: usize,
    pub thumbnail: String,
}

/// `Number(v) || 0`.
fn number(v: &Value) -> f64 {
    let n = match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) if s.trim().is_empty() => Some(0.0),
        Value::String(s) => s.trim().parse().ok(),
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        _ => None,
    };
    n.filter(|x| x.is_finite()).unwrap_or(0.0)
}

/// `String(a || b || '')` for the title and channel fields.
fn text(values: &[&Value]) -> String {
    let truthy = |v: &&&Value| match v {
        Value::Null => false,
        Value::String(s) => !s.is_empty(),
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.0),
        _ => true,
    };
    match values.iter().find(truthy) {
        Some(Value::String(s)) => s.clone(),
        Some(v) => v.to_string(),
        None => String::new(),
    }
}

/// The card fields from yt-dlp's `-J` output, without the thumbnail.
fn parse(info: &Value) -> Option<(Preview, Option<String>)> {
    if !info.is_object() {
        return None;
    }
    let max_height = info["formats"]
        .as_array()
        .map(|f| {
            f.iter()
                .filter(|f| {
                    f["vcodec"]
                        .as_str()
                        .is_some_and(|c| !c.is_empty() && c != "none")
                })
                .map(|f| number(&f["height"]))
                .fold(0.0, f64::max)
        })
        .unwrap_or(0.0);
    let thumb = info["thumbnail"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(String::from)
        .or_else(|| {
            info["thumbnails"]
                .as_array()
                .and_then(|t| t.last())
                .and_then(|t| t["url"].as_str())
                .map(String::from)
        });
    let preview = Preview {
        title: text(&[&info["title"]]),
        uploader: text(&[&info["uploader"], &info["channel"]]),
        duration: number(&info["duration"]),
        max_height,
        count: if info["_type"] == "playlist" {
            info["entries"].as_array().map_or(0, Vec::len)
        } else {
            0
        },
        thumbnail: String::new(),
    };
    Some((preview, thumb))
}

/// `thumbnailData`: an https JPEG, PNG or WebP up to 3 MB as a data URL, so the page's CSP need not
/// allow images from every site. Empty on any failure.
pub async fn thumbnail_data(http: &reqwest::Client, url: Option<&str>) -> String {
    let Some(url) = url.filter(|u| {
        u.get(..8)
            .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
    }) else {
        return String::new();
    };
    let fetch = async {
        let res = http
            .get(url)
            .timeout(Duration::from_secs(10))
            .send()
            .await
            .ok()?;
        let kind = res
            .headers()
            .get("content-type")?
            .to_str()
            .ok()?
            .split(';')
            .next()?
            .trim()
            .to_string();
        if !res.status().is_success()
            || !["image/jpeg", "image/png", "image/webp"].contains(&kind.as_str())
        {
            return None;
        }
        let data = res.bytes().await.ok()?;
        (data.len() <= 3 * 1024 * 1024).then(|| {
            format!(
                "data:{kind};base64,{}",
                base64::engine::general_purpose::STANDARD.encode(&data)
            )
        })
    };
    fetch.await.unwrap_or_default()
}

#[derive(Default)]
pub struct Previewer {
    newer: Arc<Notify>,
}

impl Previewer {
    /// `preview`: no cookies, because yt-dlp writes the cookie file back when it ends and could clash
    /// with a download using the same file. `None` when the link is not one, or yt-dlp fails or is
    /// replaced by a newer request.
    #[expect(
        clippy::too_many_arguments,
        reason = "the handler's inputs plus the app services it uses"
    )]
    pub async fn preview(
        &self,
        http: &reqwest::Client,
        paths: &Paths,
        url: &str,
        playlist: bool,
        lang: Lang,
        js_runtime: Option<&str>,
        yt: &dyn Youtube,
    ) -> Option<Preview> {
        let link = url.trim();
        if !is_link(link) {
            return None;
        }
        let bin = tools::find_ytdlp(paths)?;
        // `previewProc?.kill()`: a newer request ends the one still running.
        self.newer.notify_waiters();
        let mut args: Vec<String> = [
            "-J",
            "--flat-playlist",
            "--no-warnings",
            "--encoding",
            "utf-8",
        ]
        .map(String::from)
        .into();
        if let Some(runtime) = js_runtime {
            args.extend(["--js-runtimes".into(), runtime.into()]);
        }
        args.extend(["--remote-components".into(), "ejs:github".into()]);
        args.push(
            if playlist {
                "--yes-playlist"
            } else {
                "--no-playlist"
            }
            .into(),
        );
        if is_youtube(link) {
            args.extend(yt.pot_args(lang).await);
        }
        args.extend(["--".into(), link.into()]);
        let mut cmd = proc::command(&bin);
        cmd.args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        cmd.env("PYTHONIOENCODING", "utf-8").env("PYTHONUTF8", "1");
        let child = cmd.spawn().ok()?;
        let newer = self.newer.notified();
        let output = tokio::select! {
            out = tokio::time::timeout(Duration::from_secs(45), child.wait_with_output()) => out.ok()?.ok()?,
            () = newer => return None,
        };
        if !output.status.success() {
            return None;
        }
        let info: Value = serde_json::from_slice(&output.stdout).ok()?;
        let (mut preview, thumb) = parse(&info)?;
        preview.thumbnail = thumbnail_data(http, thumb.as_deref()).await;
        Some(preview)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_like_main_js() {
        let video = json!({ "title": "Me at the zoo", "uploader": null, "channel": "jawed", "duration": 19,
            "formats": [{ "vcodec": "none", "height": 0 }, { "vcodec": "avc1", "height": 240 }, { "vcodec": "vp9", "height": "144" }],
            "thumbnails": [{ "url": "https://a/1.jpg" }, { "url": "https://a/2.jpg" }] });
        let (p, thumb) = parse(&video).unwrap();
        assert_eq!(
            (
                p.title.as_str(),
                p.uploader.as_str(),
                p.duration,
                p.max_height,
                p.count
            ),
            ("Me at the zoo", "jawed", 19.0, 240.0, 0)
        );
        assert_eq!(thumb.as_deref(), Some("https://a/2.jpg"));
        let list = json!({ "_type": "playlist", "title": 7, "entries": [{}, {}, {}] });
        let (p, thumb) = parse(&list).unwrap();
        assert_eq!(
            (p.title.as_str(), p.count, p.max_height, thumb),
            ("7", 3, 0.0, None)
        );
        assert!(parse(&json!([1])).is_none() && parse(&Value::Null).is_none());
        let wire = serde_json::to_value(&p).unwrap();
        assert!(
            wire.get("maxHeight").is_some(),
            "camelCase like the JS object"
        );
    }
}
