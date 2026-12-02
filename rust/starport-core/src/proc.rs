//! Child processes the way `main.js` runs them: no console window, `runs` and `capture`.
use std::{ffi::OsStr, process::Stdio};

use tokio::process::Command;

/// A command with no console window on Windows (`windowsHide: true`).
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    cmd.kill_on_drop(true);
    cmd
}

/// `runs(cmd, args)`: whether the program starts and exits 0.
pub async fn runs<S: AsRef<OsStr>>(program: impl AsRef<OsStr>, args: &[S]) -> bool {
    let mut cmd = command(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd.status().await.is_ok_and(|s| s.success())
}

/// `capture(cmd, args)`: stdout on exit 0, else an error with stderr (or `<cmd> exited <code>`).
pub async fn capture<S: AsRef<OsStr>>(
    program: impl AsRef<OsStr>,
    args: &[S],
) -> Result<String, String> {
    let name = program.as_ref().to_string_lossy().into_owned();
    let mut cmd = command(program);
    cmd.args(args).stdin(Stdio::null());
    let out = cmd.output().await.map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    // JS prints `null` when the process was killed and has no exit code.
    let code = out
        .status
        .code()
        .map_or("null".to_string(), |c| c.to_string());
    Err(if stderr.is_empty() {
        format!("{name} exited {code}")
    } else {
        stderr
    })
}

/// Long-running children (yt-dlp, FFmpeg) that the Cancel button stops together (`procs`, `run`,
/// `killProc`).
#[derive(Default)]
pub struct Runner {
    pids: std::sync::Mutex<std::collections::HashSet<u32>>,
    cancelled: std::sync::atomic::AtomicBool,
}

impl Runner {
    pub fn cancelled(&self) -> bool {
        self.cancelled.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Clears the cancel flag before a new download.
    pub fn reset(&self) {
        self.cancelled
            .store(false, std::sync::atomic::Ordering::SeqCst);
    }

    /// `run(bin, args, onLine)`: below-normal priority so the PC stays smooth, UTF-8 output split
    /// into non-blank lines. Returns the exit code, 1 when it could not start or was killed.
    pub async fn run<S: AsRef<OsStr>>(
        &self,
        program: &std::path::Path,
        args: &[S],
        mut on_line: impl FnMut(&str),
    ) -> i32 {
        use tokio::io::AsyncBufReadExt;
        let mut cmd = command(program);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000 | 0x0000_4000); // CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env("PYTHONIOENCODING", "utf-8")
            .env("PYTHONUTF8", "1");
        let mut child = match cmd.spawn() {
            Ok(child) => child,
            Err(e) => {
                on_line(&e.to_string());
                return 1;
            }
        };
        let pid = child.id().unwrap_or_default();
        self.pids
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(pid);
        let (Some(out), Some(err)) = (child.stdout.take(), child.stderr.take()) else {
            return 1;
        };
        // Lines are read as bytes and decoded once whole, so a UTF-8 character split across reads
        // stays intact (`StringDecoder`).
        let (mut out, mut err) = (
            tokio::io::BufReader::new(out).split(b'\n'),
            tokio::io::BufReader::new(err).split(b'\n'),
        );
        let (mut out_open, mut err_open) = (true, true);
        while out_open || err_open {
            let line = tokio::select! {
                l = out.next_segment(), if out_open => l.ok().flatten().or_else(|| { out_open = false; None }),
                l = err.next_segment(), if err_open => l.ok().flatten().or_else(|| { err_open = false; None }),
            };
            if let Some(bytes) = line {
                let text = String::from_utf8_lossy(&bytes);
                let text = text.strip_suffix('\r').unwrap_or(&text);
                if !text.trim().is_empty() {
                    on_line(text);
                }
            }
        }
        let code = child.wait().await.ok().and_then(|s| s.code()).unwrap_or(1);
        self.pids
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&pid);
        code
    }

    /// `killProc`: mark cancelled and kill every running child with its own children
    /// (yt-dlp.exe starts FFmpeg).
    pub async fn cancel(&self) {
        self.cancelled
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let pids: Vec<u32> = self
            .pids
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .copied()
            .collect();
        for pid in pids {
            runs("taskkill", &["/pid", &pid.to_string(), "/T", "/F"]).await;
        }
    }
}
