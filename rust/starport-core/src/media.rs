//! Converting downloads to H.264/H.265 with the fastest working encoder (`main.js` TARGETS,
//! ENCODERS, encoderVariant, detectEncoders, probe, encode, convert). Windows encoder set (ADR-006).
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use serde_json::json;
use tokio::sync::{Mutex, OnceCell};

use crate::{Events, Lang, Paths, proc, tools::Ffmpeg};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    H264,
    Hevc,
}

impl Target {
    /// `TARGETS[output]`: only `h264` and `hevc` convert; anything else keeps the original.
    pub fn parse(output: &str) -> Option<Self> {
        match output {
            "h264" => Some(Target::H264),
            "hevc" => Some(Target::Hevc),
            _ => None,
        }
    }
    fn key(self) -> &'static str {
        match self {
            Target::H264 => "h264",
            Target::Hevc => "hevc",
        }
    }
    fn name(self) -> &'static str {
        match self {
            Target::H264 => "H.264",
            Target::Hevc => "H.265",
        }
    }
    fn profile(self) -> &'static str {
        match self {
            Target::H264 => "high",
            Target::Hevc => "main",
        }
    }
    fn extra(self) -> &'static [&'static str] {
        match self {
            Target::H264 => &[],
            Target::Hevc => &["-tag:v", "hvc1"],
        }
    }
}

const EIGHT_BIT: [&str; 2] = ["yuv420p", "yuvj420p"];

/// One encoder. `variants` are option sets tried in order until one works on this machine.
pub struct Encoder {
    pub id: &'static str,
    pub name: &'static str,
    decode: Option<&'static str>,
    format: &'static str,
    codec: [&'static str; 2],
    quality: [u32; 2],
    variants: &'static [fn(u32, Target) -> Vec<String>],
}

impl Encoder {
    fn codec(&self, t: Target) -> &'static str {
        self.codec[t as usize]
    }
    fn quality(&self, t: Target) -> u32 {
        self.quality[t as usize]
    }
}

fn args(items: &[&dyn ToString]) -> Vec<String> {
    items.iter().map(|i| i.to_string()).collect()
}

// High quality settings to keep the source's detail, even if files grow.
pub static ENCODERS: [Encoder; 3] = [
    Encoder {
        id: "nvenc",
        name: "NVIDIA NVENC",
        decode: Some("cuda"),
        format: "yuv420p",
        codec: ["h264_nvenc", "hevc_nvenc"],
        quality: [14, 16],
        variants: &[
            |q, _| {
                args(&[
                    &"-preset",
                    &"p2",
                    &"-rc",
                    &"vbr",
                    &"-cq",
                    &q,
                    &"-b:v",
                    &0,
                    &"-spatial-aq",
                    &1,
                    &"-bf",
                    &3,
                ])
            },
            |q, _| args(&[&"-preset", &"p2", &"-rc", &"vbr", &"-cq", &q, &"-b:v", &0]),
        ],
    },
    Encoder {
        id: "qsv",
        name: "Intel Quick Sync",
        decode: Some("qsv"),
        format: "nv12",
        codec: ["h264_qsv", "hevc_qsv"],
        quality: [14, 16],
        variants: &[|q, _| {
            args(&[
                &"-preset",
                &"veryfast",
                &"-async_depth",
                &8,
                &"-global_quality",
                &q,
            ])
        }],
    },
    // No AMD GPU decoding: tested, it dropped frames and put audio and video out of sync.
    Encoder {
        id: "amf",
        name: "AMD AMF",
        decode: None,
        format: "yuv420p",
        codec: ["h264_amf", "hevc_amf"],
        quality: [14, 16],
        variants: &[|q, t| {
            let mut a = args(&[
                &"-quality",
                &"balanced",
                &"-rc",
                &"cqp",
                &"-qp_i",
                &q,
                &"-qp_p",
                &(q + 2),
            ]);
            if t == Target::H264 {
                a.extend(args(&[&"-qp_b", &(q + 4)]));
            }
            a
        }],
    },
];

pub static CPU: Encoder = Encoder {
    id: "cpu",
    name: "CPU",
    decode: None,
    format: "yuv420p",
    codec: ["libx264", "libx265"],
    quality: [14, 16],
    variants: &[|q, t| {
        let mut a = args(&[&"-preset", &"veryfast", &"-crf", &q]);
        if t == Target::Hevc {
            a.extend(args(&[&"-x265-params", &"log-level=error"]));
        }
        a
    }],
};

/// `encoderOrder(choice)`: the chosen encoder then the CPU, or every encoder then the CPU.
pub fn encoder_order(choice: &str) -> Vec<&'static Encoder> {
    if choice == "cpu" {
        return vec![&CPU];
    }
    match ENCODERS.iter().find(|e| e.id == choice) {
        Some(e) => vec![e, &CPU],
        None => ENCODERS.iter().chain([&CPU]).collect(),
    }
}

/// `decodeOptions`: 10-bit sources cannot go from GPU decode into an 8-bit encoder, so they decode on
/// the CPU from the start.
fn decode_options(enc: &Encoder, choice: &str, info: &Info) -> Vec<bool> {
    let eight_bit = info
        .v
        .as_ref()
        .is_some_and(|v| EIGHT_BIT.contains(&v.pix_fmt.as_str()));
    if enc.decode.is_none() || choice == "hybrid" || !eight_bit {
        vec![false]
    } else {
        vec![true, false]
    }
}

#[derive(Debug, Default, Clone)]
pub struct Stream {
    pub codec_name: String,
    pub pix_fmt: String,
}

/// `probe(file)`: first video and audio stream, duration and bit rate.
#[derive(Debug, Default, Clone)]
pub struct Info {
    pub v: Option<Stream>,
    pub a: Option<Stream>,
    pub duration: f64,
    pub bit_rate: f64,
}

fn parse_probe(output: &str) -> Result<Info, String> {
    let j: serde_json::Value = serde_json::from_str(if output.is_empty() { "{}" } else { output })
        .map_err(|e| e.to_string())?;
    let streams = j["streams"].as_array().cloned().unwrap_or_default();
    let find = |kind: &str| {
        streams
            .iter()
            .find(|s| s["codec_type"] == kind)
            .map(|s| Stream {
                codec_name: s["codec_name"].as_str().unwrap_or_default().to_string(),
                pix_fmt: s["pix_fmt"].as_str().unwrap_or_default().to_string(),
            })
    };
    // `parseFloat(duration) || 0`, `Number(bit_rate) || 0`: ffprobe writes both as decimal strings.
    let num = |v: &serde_json::Value| {
        v.as_str()
            .and_then(|s| s.trim().parse::<f64>().ok())
            .filter(|x| x.is_finite())
            .unwrap_or(0.0)
    };
    Ok(Info {
        v: find("video"),
        a: find("audio"),
        duration: num(&j["format"]["duration"]),
        bit_rate: num(&j["format"]["bit_rate"]),
    })
}

pub async fn probe(paths: &Paths, ff: Ffmpeg, file: &Path) -> Result<Info, String> {
    let show = "stream=codec_type,codec_name,pix_fmt,bit_rate:format=duration,bit_rate";
    let args = [
        "-v".into(),
        "error".into(),
        "-show_entries".into(),
        show.into(),
        "-of".into(),
        "json".into(),
        file.as_os_str().to_owned(),
    ];
    parse_probe(&proc::capture(ff.bin(paths, "ffprobe"), &args).await?)
}

/// `clock(secs)`: `m:ss` or `h:mm:ss`, rounding halves up like `Math.round`.
pub fn clock(secs: f64) -> String {
    let s = checksum_rs::js::math_round(secs).max(0.0) as u64;
    let (hh, mm, ss) = (s / 3600, s / 60 % 60, s % 60);
    if hh > 0 {
        format!("{hh}:{mm:02}:{ss:02}")
    } else {
        format!("{mm:02}:{ss:02}")
    }
}

/// FFmpeg progress line `key=value`: speed `1.5x` shows as `1.5×`, `N/A` as nothing.
fn speed_text(v: &str) -> String {
    let v = v.trim();
    if v == "N/A" {
        String::new()
    } else {
        v.strip_suffix('x')
            .map_or(v.to_string(), |s| format!("{s}×"))
    }
}

/// Encoders that work here, per FFmpeg binary, encoder and target (`encoderSupport`).
#[derive(Default)]
pub struct Media {
    support: Mutex<HashMap<String, Arc<OnceCell<i32>>>>,
}

pub struct Job<'a> {
    pub paths: &'a Paths,
    pub ff: Ffmpeg,
    pub runner: &'a proc::Runner,
    pub events: &'a dyn Events,
    pub lang: Lang,
}

impl Media {
    /// `encoderSupport.clear()` after FFmpeg changes.
    pub async fn clear(&self) {
        self.support.lock().await.clear();
    }

    /// `encoderVariant`: index of the first option set that encodes a test clip, or -1. Probed once.
    pub async fn variant(&self, paths: &Paths, ff: Ffmpeg, enc: &Encoder, t: Target) -> i32 {
        let bin = ff.bin(paths, "ffmpeg");
        let key = format!("{}:{}:{}", bin.display(), enc.id, t.key());
        let cell = self.support.lock().await.entry(key).or_default().clone();
        *cell
            .get_or_init(|| async {
                for (index, variant) in enc.variants.iter().enumerate() {
                    let mut a = args(&[
                        &"-hide_banner",
                        &"-v",
                        &"error",
                        &"-f",
                        &"lavfi",
                        &"-i",
                        &"color=c=black:s=640x360:r=30:d=0.3",
                    ]);
                    a.extend(["-c:v".into(), enc.codec(t).into()]);
                    a.extend(variant(enc.quality(t), t));
                    a.extend(args(&[
                        &"-pix_fmt",
                        &enc.format,
                        &"-profile:v",
                        &t.profile(),
                        &"-f",
                        &"null",
                        &"-",
                    ]));
                    if proc::runs(&bin, &a).await {
                        return index as i32;
                    }
                }
                -1
            })
            .await
    }

    /// `detectEncoders`: which GPU encoders work for H.264, by id.
    pub async fn detect(
        &self,
        paths: &Paths,
        ff: Option<Ffmpeg>,
    ) -> serde_json::Map<String, serde_json::Value> {
        let mut found = serde_json::Map::new();
        if let Some(ff) = ff {
            for enc in &ENCODERS {
                found.insert(
                    enc.id.into(),
                    (self.variant(paths, ff, enc, Target::H264).await >= 0).into(),
                );
            }
        }
        found
    }

    /// `encode`: one FFmpeg run with progress; returns its exit code (1 when it could not start).
    #[expect(
        clippy::too_many_arguments,
        reason = "mirrors encode({ file, tmp, info, enc, variant, target, ... })"
    )]
    async fn encode(
        &self,
        job: &Job<'_>,
        file: &Path,
        tmp: &Path,
        info: &Info,
        enc: &Encoder,
        variant: usize,
        t: Target,
        hw: bool,
        name: &str,
    ) -> i32 {
        let mut a: Vec<std::ffi::OsString> = Vec::new();
        let mut push = |items: Vec<String>| a.extend(items.into_iter().map(Into::into));
        push(args(&[
            &"-hide_banner",
            &"-v",
            &"error",
            &"-y",
            &"-progress",
            &"pipe:1",
            &"-nostats",
        ]));
        if hw && let Some(d) = enc.decode {
            push(args(&[&"-hwaccel", &d, &"-hwaccel_output_format", &d]));
        }
        a.push("-i".into());
        a.push(file.into());
        let mut push = |items: Vec<String>| a.extend(items.into_iter().map(Into::into));
        push(args(&[
            &"-map",
            &"0:v:0",
            &"-map",
            &"0:a:0?",
            &"-map_metadata",
            &"0",
            &"-c:v",
            &enc.codec(t),
        ]));
        push((enc.variants[variant])(enc.quality(t), t));
        if !hw {
            push(args(&[&"-pix_fmt", &enc.format]));
        }
        push(args(&[&"-profile:v", &t.profile()]));
        push(t.extra().iter().map(|s| s.to_string()).collect());
        // No +faststart: local files would be written twice for it.
        if info.a.as_ref().is_some_and(|a| a.codec_name == "aac") {
            push(args(&[&"-c:a", &"copy"]));
        } else {
            push(args(&[&"-c:a", &"aac", &"-b:a", &"192k"]));
        }
        a.push(tmp.into());

        let device = if enc.id == "cpu" {
            format!("CPU {}", enc.codec(t).replace("lib", ""))
        } else {
            enc.name.to_string()
        };
        let decode = if hw {
            job.lang.say(" + ถอดรหัสด้วย GPU", " + GPU decode")
        } else {
            String::new()
        };
        let label = job.lang.say(
            format!("กำลังแปลงเป็น {} · {device}{decode}", t.name()),
            format!("Converting to {} · {device}{decode}", t.name()),
        );
        job.events
            .progress(json!({ "stage": "convert", "pct": 0, "label": label, "name": name }));
        let started = Instant::now();
        let (mut speed, mut last) = (String::new(), None::<Instant>);
        let bin = job.ff.bin(job.paths, "ffmpeg");
        job.runner
            .run(&bin, &a, |line| {
                let mut parts = line.split('=');
                let (k, v) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
                if k == "speed" {
                    speed = speed_text(v);
                } else if k == "out_time_us" {
                    let done = v.trim().parse::<f64>().unwrap_or(f64::NAN) / 1e6;
                    if info.duration == 0.0 || !done.is_finite() || done < 0.0 {
                        return;
                    }
                    let pct = (done / info.duration * 100.0).min(100.0);
                    if last.is_some_and(|t| t.elapsed() < Duration::from_millis(120)) && pct < 100.0 {
                        return;
                    }
                    last = Some(Instant::now());
                    let eta = if pct > 1.0 { clock(started.elapsed().as_secs_f64() * (100.0 / pct - 1.0)) } else { String::new() };
                    job.events.progress(json!({ "stage": "convert", "pct": pct, "speed": speed, "eta": eta, "label": label, "name": name }));
                } else if !is_progress_key(line) {
                    job.events.log(line);
                }
            })
            .await
    }

    /// `convert`: probe, try encoders in order (with and without GPU decode), check the result.
    /// Returns `(code, file)`: `code` 0 with the converted file, -1 when cancelled, else the source.
    pub async fn convert(
        &self,
        job: &Job<'_>,
        file: &Path,
        encoder: &str,
        t: Target,
        name: &str,
    ) -> Result<(i32, PathBuf), String> {
        let lang = job.lang;
        job.events.progress(json!({ "stage": "convert", "pct": 0, "label": lang.say("กำลังตรวจสอบไฟล์", "Checking file"), "name": name }));
        let info = probe(job.paths, job.ff, file).await?;
        if job.runner.cancelled() {
            return Ok((-1, file.into()));
        }
        let Some(v) = &info.v else {
            job.events.log(&lang.say(
                "ไฟล์นี้ไม่มีวิดีโอให้แปลง",
                "This file has no video stream to convert",
            ));
            return Ok((1, file.into()));
        };
        let a = info.a.as_ref().map_or("-", |a| a.codec_name.as_str());
        job.events.log(&lang.say(
            format!("แปลงไฟล์: {}/{a} → {}/aac", v.codec_name, t.key()),
            format!("Converting {}/{a} to {}/aac", v.codec_name, t.key()),
        ));
        let tmp = PathBuf::from(format!(
            "{}.frameport-part.mp4",
            strip_extension(&file.to_string_lossy())
        ));
        let mut code = 1;
        for enc in encoder_order(encoder) {
            if job.runner.cancelled() {
                break;
            }
            let variant = self.variant(job.paths, job.ff, enc, t).await;
            if variant < 0 {
                job.events.log(&lang.say(
                    format!("{} ใช้ไม่ได้บนเครื่องนี้", enc.name),
                    format!("{} is unavailable", enc.name),
                ));
                continue;
            }
            for hw in decode_options(enc, encoder, &info) {
                if job.runner.cancelled() {
                    break;
                }
                code = self
                    .encode(job, file, &tmp, &info, enc, variant as usize, t, hw, name)
                    .await;
                if code == 0 || job.runner.cancelled() {
                    break;
                }
                let method = if hw {
                    lang.say(" ถอดรหัสด้วย GPU", " with GPU decode")
                } else {
                    String::new()
                };
                job.events.log(&lang.say(
                    format!("{}{method} ไม่สำเร็จ กำลังลองวิธีถัดไป", enc.name),
                    format!("{}{method} failed; trying the next option", enc.name),
                ));
            }
            if code == 0 {
                break;
            }
        }
        if code == 0 && !job.runner.cancelled() {
            let encoded = probe(job.paths, job.ff, &tmp).await?;
            if encoded.v.as_ref().map(|v| v.codec_name.as_str()) != Some(t.key()) {
                return Err(lang.say(
                    "ตรวจสอบไฟล์หลังแปลงไม่ผ่าน",
                    "Converted video failed verification",
                ));
            }
            if info.bit_rate > 0.0 && encoded.bit_rate > 0.0 {
                let (before, after) = (
                    format!("{:.1}", info.bit_rate / 1e6),
                    format!("{:.1}", encoded.bit_rate / 1e6),
                );
                job.events.log(&lang.say(
                    format!("บิตเรตต้นทาง {before} → หลังแปลง {after} Mb/s"),
                    format!("Bitrate: source {before} → converted {after} Mb/s"),
                ));
            }
            return Ok((0, tmp));
        }
        let _ = std::fs::remove_file(&tmp);
        Ok((
            if job.runner.cancelled() {
                -1
            } else if code == 0 {
                1
            } else {
                code
            },
            file.into(),
        ))
    }
}

/// `/^[a-z_0-9]+=/`: FFmpeg `-progress` keys are not logged.
fn is_progress_key(line: &str) -> bool {
    line.split_once('=').is_some_and(|(k, _)| {
        !k.is_empty()
            && k.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    })
}

/// `file.replace(/\.[^.\\/]+$/, '')`.
fn strip_extension(file: &str) -> &str {
    match file.rfind('.') {
        Some(i) if i + 1 < file.len() && !file[i + 1..].contains(['\\', '/']) => &file[..i],
        _ => file,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoder_args_match_main_js() {
        let nvenc = &ENCODERS[0];
        assert_eq!(
            (nvenc.variants[0])(14, Target::H264),
            [
                "-preset",
                "p2",
                "-rc",
                "vbr",
                "-cq",
                "14",
                "-b:v",
                "0",
                "-spatial-aq",
                "1",
                "-bf",
                "3"
            ]
        );
        let amf = &ENCODERS[2];
        assert_eq!(
            (amf.variants[0])(16, Target::Hevc),
            [
                "-quality", "balanced", "-rc", "cqp", "-qp_i", "16", "-qp_p", "18"
            ]
        );
        assert_eq!((amf.variants[0])(14, Target::H264).last().unwrap(), "18");
        assert_eq!(
            (CPU.variants[0])(16, Target::Hevc),
            [
                "-preset",
                "veryfast",
                "-crf",
                "16",
                "-x265-params",
                "log-level=error"
            ]
        );
        let ids = |v: Vec<&Encoder>| v.iter().map(|e| e.id).collect::<Vec<_>>();
        assert_eq!(ids(encoder_order("cpu")), ["cpu"]);
        assert_eq!(ids(encoder_order("qsv")), ["qsv", "cpu"]);
        assert_eq!(ids(encoder_order("hybrid")), ["nvenc", "qsv", "amf", "cpu"]);
    }

    #[test]
    fn helpers_match_main_js() {
        assert_eq!(
            (clock(65.5), clock(3725.0), clock(-3.0)),
            ("01:06".into(), "1:02:05".into(), "00:00".into())
        );
        assert_eq!(
            (speed_text("1.5x"), speed_text(" N/A")),
            ("1.5×".into(), String::new())
        );
        assert!(
            is_progress_key("out_time_us=123")
                && !is_progress_key("Error: x=1")
                && !is_progress_key("=1")
        );
        assert_eq!(strip_extension(r"C:\a.b\clip.webm"), r"C:\a.b\clip");
        assert_eq!(strip_extension(r"C:\a.b\clip"), r"C:\a.b\clip");
        let info = parse_probe(r#"{"streams":[{"codec_type":"video","codec_name":"vp9","pix_fmt":"yuv420p10le"},{"codec_type":"audio","codec_name":"opus"}],"format":{"duration":"19.1","bit_rate":"x"}}"#).unwrap();
        assert_eq!(
            (
                info.duration,
                info.bit_rate,
                info.a.unwrap().codec_name.as_str()
            ),
            (19.1, 0.0, "opus")
        );
        assert_eq!(
            decode_options(&ENCODERS[0], "auto", &parse_probe("{}").unwrap()),
            [false]
        );
    }

    /// Live: converts a generated VP9/Opus clip with the FFmpeg on PATH. `cargo test -- --ignored`.
    #[tokio::test]
    #[ignore = "needs ffmpeg and ffprobe on PATH"]
    async fn live_convert_to_h264() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path().join("StarPort"));
        let src = dir.path().join("clip.webm");
        let make = [
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc=s=640x360:r=30:d=3",
            "-f",
            "lavfi",
            "-i",
            "sine=d=3",
            "-c:v",
            "libvpx-vp9",
            "-c:a",
            "libopus",
            "-shortest",
        ];
        let mut a: Vec<std::ffi::OsString> = make.iter().map(Into::into).collect();
        a.push(src.clone().into());
        assert!(proc::runs("ffmpeg", &a).await, "make source clip");
        let (media, runner) = (Media::default(), proc::Runner::default());
        let job = Job {
            paths: &paths,
            ff: Ffmpeg::Path,
            runner: &runner,
            events: &crate::NoEvents,
            lang: Lang::En,
        };
        let (code, out) = media
            .convert(&job, &src, "auto", Target::H264, "clip")
            .await
            .unwrap();
        assert_eq!(code, 0);
        assert!(
            out.to_string_lossy().ends_with("clip.frameport-part.mp4"),
            "{out:?}"
        );
        let info = probe(&paths, Ffmpeg::Path, &out).await.unwrap();
        assert_eq!(
            (
                info.v.unwrap().codec_name.as_str(),
                info.a.unwrap().codec_name.as_str()
            ),
            ("h264", "aac")
        );
        assert!(
            (info.duration - 3.0).abs() < 0.1,
            "duration {}",
            info.duration
        );
        assert!(
            media
                .detect(&paths, Some(Ffmpeg::Path))
                .await
                .contains_key("nvenc")
        );
    }
}
