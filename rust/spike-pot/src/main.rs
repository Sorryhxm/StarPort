// Wave S spike (ADR-013): can a hidden Tauri/WebView2 webview mint a YouTube PO Token that yt-dlp
// accepts? Runs the minter from ../../youtube-pot.js unchanged, serves it to the bgutil plugin like
// StarPort does, downloads one video, prints PASS/FAIL and exits. Throwaway code.
use std::{
    path::PathBuf,
    process::Command,
    sync::{atomic::{AtomicUsize, Ordering}, mpsc, Arc, Mutex},
    thread,
    time::{Duration, Instant},
};
use tauri::{webview::PageLoadEvent, AppHandle, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

const SOURCE: &str = include_str!("../../../youtube-pot.js");
const PAGE_URL: &str = "https://www.youtube.com/robots.txt";

// The minter function from youtube-pot.js, so the spike tests the real code, not a copy.
fn minter_source() -> &'static str {
    let start = SOURCE.find("async function createMinter()").expect("createMinter in youtube-pot.js");
    let end = SOURCE[start..].find("\nfunction createPotProvider").expect("end of createMinter") + start;
    &SOURCE[start..end]
}

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

// WebView2 does not await promises in eval_with_callback, so the script stores its JSON result on
// `window` and Rust polls for it.
fn eval_json(win: &WebviewWindow, js: &str, timeout: Duration) -> Result<serde_json::Value, String> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let script = format!(
        "window.__spike = window.__spike || {{}}; window.__spike[{id}] = '';\
         Promise.resolve().then(async () => ({js})).then(\
           (v) => {{ window.__spike[{id}] = JSON.stringify({{ ok: true, v }}); }},\
           (e) => {{ window.__spike[{id}] = JSON.stringify({{ ok: false, e: String((e && e.message) || e) }}); }});"
    );
    win.eval(script).map_err(|e| e.to_string())?;
    let started = Instant::now();
    loop {
        let (tx, rx) = mpsc::channel();
        win.eval_with_callback(format!("window.__spike[{id}]"), move |out| { let _ = tx.send(out); })
            .map_err(|e| e.to_string())?;
        let raw = rx.recv_timeout(Duration::from_secs(5)).map_err(|_| "eval callback timed out".to_string())?;
        // The callback gets the value JSON-encoded: a JSON string holding our JSON text.
        let text: String = serde_json::from_str(&raw).unwrap_or_default();
        if !text.is_empty() {
            let out: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
            return if out["ok"] == true { Ok(out["v"].clone()) } else { Err(out["e"].to_string()) };
        }
        if started.elapsed() > timeout {
            return Err(format!("no result after {timeout:?}"));
        }
        thread::sleep(Duration::from_millis(250));
    }
}

fn run(app: AppHandle) -> Result<String, String> {
    let visible = std::env::var("SPIKE_VISIBLE").is_ok();
    let profile = std::env::temp_dir().join("starport-spike-pot-profile");
    let (loaded_tx, loaded_rx) = mpsc::channel();
    let loaded_tx = Mutex::new(Some(loaded_tx));
    let win = WebviewWindowBuilder::new(&app, "pot", WebviewUrl::External(PAGE_URL.parse().unwrap()))
        .visible(visible)
        .data_directory(profile)
        // Google refuses user agents that name Electron/Tauri; this is the WebView2 default without extras.
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0")
        .on_page_load(move |_, payload| {
            if matches!(payload.event(), PageLoadEvent::Finished) {
                if let Some(tx) = loaded_tx.lock().unwrap().take() { let _ = tx.send(()); }
            }
        })
        .build()
        .map_err(|e| e.to_string())?;
    loaded_rx.recv_timeout(Duration::from_secs(30)).map_err(|_| "robots.txt did not load".to_string())?;

    let t = Instant::now();
    let expiry = eval_json(&win, &format!("({})()", minter_source()), Duration::from_secs(60))?;
    let mint_ms = t.elapsed().as_millis();
    let visitor = eval_json(&win, "window.__frameportVisitor", Duration::from_secs(5))?;
    println!("minter ready in {mint_ms} ms, expiry {expiry}, visitor {}", !visitor.as_str().unwrap_or("").is_empty());

    // The same three routes youtube-pot.js serves to the bgutil plugin.
    // Throttling check: Windows suspends hidden views after ~5 minutes. Idle, then mint again.
    if let Ok(secs) = std::env::var("SPIKE_IDLE_SECS") {
        thread::sleep(Duration::from_secs(secs.parse().unwrap()));
        let t = Instant::now();
        let token = eval_json(&win, "window.__frameportMint(window.__frameportVisitor)", Duration::from_secs(60))?;
        let len = token.as_str().map(str::len).unwrap_or(0);
        return if len > 50 {
            Ok(format!("PASS idle={secs}s then minted token len={len} in {} ms, hidden={}", t.elapsed().as_millis(), !visible))
        } else {
            Err(format!("idle={secs}s then bad token {token}"))
        };
    }
    let server = tiny_http::Server::http("127.0.0.1:0").map_err(|e| e.to_string())?;
    let port = server.server_addr().to_ip().unwrap().port();
    let tokens = Arc::new(AtomicUsize::new(0));
    let (srv_win, srv_tokens) = (win.clone(), tokens.clone());
    thread::spawn(move || {
        for mut req in server.incoming_requests() {
            let url = req.url().to_string();
            let reply = |code: u16, body: String| tiny_http::Response::from_string(body).with_status_code(code)
                .with_header("content-type: application/json".parse::<tiny_http::Header>().unwrap());
            let response = match (req.method().as_str(), url.as_str()) {
                ("GET", "/ping") => reply(200, r#"{"version":"2.0.1","server_uptime":1}"#.into()),
                ("POST", "/invalidate_caches" | "/invalidate_it") => reply(204, String::new()),
                ("POST", "/get_pot") => {
                    let mut raw = String::new();
                    let _ = req.as_reader().read_to_string(&mut raw);
                    let body: serde_json::Value = serde_json::from_str(if raw.is_empty() { "{}" } else { &raw }).unwrap_or_default();
                    let binding = body["content_binding"].as_str().map(str::to_string)
                        .or_else(|| eval_json(&srv_win, "window.__frameportVisitor", Duration::from_secs(5)).ok()
                            .and_then(|v| v.as_str().map(str::to_string)))
                        .unwrap_or_default();
                    match eval_json(&srv_win, &format!("window.__frameportMint({})", serde_json::to_string(&binding).unwrap()), Duration::from_secs(20)) {
                        Ok(token) => {
                            srv_tokens.fetch_add(1, Ordering::Relaxed);
                            reply(200, serde_json::json!({ "poToken": token, "contentBinding": binding, "expiresAt": "2099-01-01T00:00:00Z" }).to_string())
                        }
                        Err(e) => reply(500, serde_json::json!({ "error": e }).to_string()),
                    }
                }
                _ => reply(404, r#"{"error":"Not found"}"#.into()),
            };
            let _ = req.respond(response);
        }
    });

    let out_dir = PathBuf::from(env("SPIKE_OUT"));
    let status = Command::new(env("SPIKE_YTDLP"))
        .args(["--no-playlist", "--no-warnings", "-f", "bv*+ba", "-P"]).arg(&out_dir)
        .args(["-o", "spike.%(ext)s", "--force-overwrites", "--plugin-dirs"]).arg(env("SPIKE_PLUGINS"))
        .args(["--js-runtimes", &format!("node:{}", env("SPIKE_NODE")), "--remote-components", "ejs:github"])
        .args(["--extractor-args", &format!("youtubepot-bgutilhttp:base_url=http://127.0.0.1:{port}")])
        .args(["--extractor-args", "youtube:player_client=mweb;fetch_pot=always", "--", &env("SPIKE_URL")])
        .status().map_err(|e| e.to_string())?;
    let minted = tokens.load(Ordering::Relaxed);
    let file = std::fs::read_dir(&out_dir).map_err(|e| e.to_string())?.flatten()
        .find(|e| e.file_name().to_string_lossy().starts_with("spike."));
    let size = file.and_then(|f| f.metadata().ok()).map(|m| m.len()).unwrap_or(0);
    if status.success() && minted > 0 && size > 0 {
        Ok(format!("PASS hidden={} tokens={minted} file_bytes={size} mint_ms={mint_ms}", !visible))
    } else {
        Err(format!("FAIL hidden={} ytdlp_ok={} tokens={minted} file_bytes={size}", !visible, status.success()))
    }
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let handle = app.handle().clone();
            thread::spawn(move || {
                let code = match run(handle.clone()) {
                    Ok(msg) => { println!("{msg}"); 0 }
                    Err(msg) => { println!("FAIL {msg}"); 1 }
                };
                handle.exit(code);
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("tauri app");
}
