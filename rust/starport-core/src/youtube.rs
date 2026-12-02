//! `youtube-pot.js`: YouTube PO Tokens without sign-in. yt-dlp asks the bundled bgutil plugin
//! (GPL-3.0, unmodified, talks to us only over 127.0.0.1) for a token; this module serves it from
//! Google's BotGuard running in a hidden webview on `youtube.com`. The webview itself comes from the
//! shell through [`Browser`], so this crate stays free of Tauri.
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use futures_util::future::BoxFuture;
use serde_json::{Value, json};

use crate::{Events, Lang, download::Youtube};

/// The server must report the bundled plugin's version, or the plugin warns or refuses.
pub const PLUGIN_VERSION: &str = "2.0.1";
/// On youtube.com but without a CSP, so BotGuard runs with YouTube's real origin.
pub const PAGE_URL: &str = "https://www.youtube.com/robots.txt";
const TOKEN_TTL_MS: u64 = 6 * 60 * 60 * 1000;
const MINTER_JS: &str = include_str!("minter.js");

/// A cookie as the webview reports it.
#[derive(Debug, Clone, PartialEq)]
pub struct Cookie {
    /// Without a leading dot.
    pub domain: String,
    pub host_only: bool,
    pub path: String,
    pub secure: bool,
    /// Unix seconds; 0 for a session cookie.
    pub expires: i64,
    pub name: String,
    pub value: String,
}

/// A hidden page on [`PAGE_URL`]; closed when dropped.
pub trait Page: Send + Sync {
    /// Runs `js` (an expression, may be a promise) and returns its JSON value or the error text.
    fn eval<'a>(&'a self, js: &'a str, timeout: Duration) -> BoxFuture<'a, Result<Value, String>>;
    /// All cookies of the page's profile, HTTP-only ones included.
    fn cookies(&self) -> BoxFuture<'_, Result<Vec<Cookie>, String>>;
}

/// Opens hidden pages in the signed-out YouTube profile (`persist:youtube-guest` in Electron).
pub trait Browser: Send + Sync {
    /// Opens [`PAGE_URL`] and resolves once it has loaded.
    fn open(&self) -> BoxFuture<'_, Result<Box<dyn Page>, String>>;
}

/// The Netscape cookie file text for youtube.com and google.com cookies (`writeCookieFile`), or
/// `None` when there are none, or no `LOGIN_INFO` and `require_login` is set.
pub fn netscape(cookies: &[Cookie], require_login: bool) -> Option<String> {
    let ours: Vec<&Cookie> = cookies
        .iter()
        .filter(|c| {
            let d = c.domain.trim_start_matches('.');
            ["youtube.com", "google.com"]
                .iter()
                .any(|site| d == *site || d.ends_with(&format!(".{site}")))
        })
        .collect();
    let ok = if require_login {
        ours.iter().any(|c| c.name == "LOGIN_INFO")
    } else {
        !ours.is_empty()
    };
    if !ok {
        return None;
    }
    let mut text = String::from("# Netscape HTTP Cookie File\n");
    for c in ours {
        let d = c.domain.trim_start_matches('.');
        let (domain, flag) = if c.host_only {
            (d.to_string(), "FALSE")
        } else {
            (format!(".{d}"), "TRUE")
        };
        let path = if c.path.is_empty() { "/" } else { &c.path };
        let secure = if c.secure { "TRUE" } else { "FALSE" };
        text += &format!(
            "{domain}\t{flag}\t{path}\t{secure}\t{}\t{}\t{}\n",
            c.expires.max(0),
            c.name,
            c.value
        );
    }
    Some(text)
}

/// `writeCookieFile`: writes [`netscape`] to `file`; whether anything was written. Cookies sign in
/// to the account, so on Unix only the owner may read the file (Windows profile folders are
/// already per user).
pub async fn write_cookie_file(
    cookies: &[Cookie],
    file: &Path,
    require_login: bool,
) -> Result<bool, String> {
    let Some(text) = netscape(cookies, require_login) else {
        return Ok(false);
    };
    tokio::fs::write(file, text)
        .await
        .map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        tokio::fs::set_permissions(file, std::fs::Permissions::from_mode(0o600))
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(true)
}

fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_millis() as f64)
}

#[derive(Default)]
struct Minter {
    page: Option<Box<dyn Page>>,
    /// `Date.now()`-style ms when the integrity token runs out.
    expiry: f64,
}

/// `createPotProvider` plus `potArgs` and `writeGuestCookies`: the [`Youtube`] the downloader uses.
pub struct BotGuard {
    browser: Arc<dyn Browser>,
    events: Arc<dyn Events>,
    plugin_dir: PathBuf,
    minter: tokio::sync::Mutex<Minter>,
    server: tokio::sync::Mutex<Option<(Arc<tiny_http::Server>, String)>>,
    started: std::time::Instant,
    minted: AtomicUsize,
}

impl BotGuard {
    pub fn new(
        browser: Arc<dyn Browser>,
        events: Arc<dyn Events>,
        plugin_dir: PathBuf,
    ) -> Arc<Self> {
        Arc::new(Self {
            browser,
            events,
            plugin_dir,
            minter: Default::default(),
            server: Default::default(),
            started: std::time::Instant::now(),
            minted: AtomicUsize::new(0),
        })
    }

    /// Tokens handed to yt-dlp so far.
    pub fn minted(&self) -> usize {
        self.minted.load(Ordering::Relaxed)
    }

    /// `ensureMinter`: a page with a minter that is good for another minute. Holding the lock while
    /// building it makes concurrent callers wait for the same page, like `creating ??=`.
    async fn ensure<'a>(&self, m: &'a mut Minter, force: bool) -> Result<&'a dyn Page, String> {
        if force || m.page.is_none() || m.expiry <= now_ms() + 60_000.0 {
            *m = Minter::default();
            let page = self.browser.open().await?;
            let start = MINTER_JS.find("async function").unwrap_or(0);
            let js = format!("({})()", &MINTER_JS[start..]);
            let expiry = page.eval(&js, Duration::from_secs(60)).await?;
            *m = Minter {
                page: Some(page),
                expiry: expiry.as_f64().unwrap_or(0.0),
            };
        }
        Ok(m.page.as_deref().expect("INFALLIBLE: set above"))
    }

    /// `/get_pot`: a token for `content_binding`, or for the page's visitor data.
    async fn get_pot(&self, body: &Value) -> Result<Value, String> {
        let mut m = self.minter.lock().await;
        let bypass = body["bypass_cache"].as_bool().unwrap_or(false);
        let page = self.ensure(&mut m, bypass).await?;
        let binding = match body["content_binding"].as_str().filter(|s| !s.is_empty()) {
            Some(b) => b.to_string(),
            None => page
                .eval("window.__frameportVisitor", Duration::from_secs(5))
                .await?
                .as_str()
                .unwrap_or_default()
                .to_string(),
        };
        if binding.is_empty() {
            return Err("No content binding".into());
        }
        let js = format!("window.__frameportMint({})", Value::from(binding.as_str()));
        let token = match page.eval(&js, Duration::from_secs(20)).await {
            Ok(t) => t,
            // The page may have died: build a new one once and try again.
            Err(_) => {
                let page = self.ensure(&mut m, true).await?;
                page.eval(&js, Duration::from_secs(20)).await?
            }
        };
        if token.as_str().is_none_or(str::is_empty) {
            return Err("BotGuard returned no token".into());
        }
        self.minted.fetch_add(1, Ordering::Relaxed);
        let expires_ms = SystemTime::now() + Duration::from_millis(TOKEN_TTL_MS);
        Ok(json!({
            "poToken": token,
            "contentBinding": binding,
            "expiresAt": iso8601(expires_ms),
        }))
    }

    async fn handle(self: Arc<Self>, mut req: tiny_http::Request) {
        let reply = |code: u16, body: Option<Value>| {
            let header: tiny_http::Header = "content-type: application/json"
                .parse()
                .expect("INFALLIBLE: constant header");
            tiny_http::Response::from_string(body.map(|b| b.to_string()).unwrap_or_default())
                .with_status_code(code)
                .with_header(header)
        };
        // Keep web pages in a browser from calling the local server.
        let from_browser = req
            .headers()
            .iter()
            .any(|h| h.field.equiv("origin") || h.field.equiv("sec-fetch-site"));
        let method = req.method().as_str().to_string();
        let url = req.url().to_string();
        let response = if from_browser {
            reply(
                403,
                Some(json!({ "error": "Browser-originated requests are not allowed" })),
            )
        } else {
            match (method.as_str(), url.as_str()) {
                ("GET", "/ping") => reply(
                    200,
                    Some(json!({
                        "version": PLUGIN_VERSION,
                        "server_uptime": self.started.elapsed().as_secs_f64(),
                    })),
                ),
                ("POST", "/invalidate_caches" | "/invalidate_it") => {
                    self.minter.lock().await.expiry = 0.0;
                    reply(204, None)
                }
                ("POST", "/get_pot") => {
                    let mut raw = String::new();
                    let read = std::io::Read::read_to_string(req.as_reader(), &mut raw);
                    let body = read.map_err(|e| e.to_string()).and_then(|_| {
                        serde_json::from_str::<Value>(if raw.is_empty() { "{}" } else { &raw })
                            .map_err(|e| e.to_string())
                    });
                    match body {
                        Ok(body) => match self.get_pot(&body).await {
                            Ok(v) => reply(200, Some(v)),
                            Err(e) => reply(500, Some(json!({ "error": e }))),
                        },
                        Err(e) => reply(500, Some(json!({ "error": e }))),
                    }
                }
                _ => reply(404, Some(json!({ "error": "Not found" }))),
            }
        };
        let _ = req.respond(response);
    }

    /// `baseUrl`: starts the server on a random 127.0.0.1 port on first use. The BotGuard page
    /// opens when yt-dlp asks for the first token.
    pub async fn base_url(self: &Arc<Self>) -> Result<String, String> {
        let mut server = self.server.lock().await;
        if let Some((_, url)) = server.as_ref() {
            return Ok(url.clone());
        }
        let srv = Arc::new(tiny_http::Server::http("127.0.0.1:0").map_err(|e| e.to_string())?);
        let port = srv
            .server_addr()
            .to_ip()
            .map(|a| a.port())
            .ok_or("no TCP port")?;
        let url = format!("http://127.0.0.1:{port}");
        let (this, incoming, rt) = (self.clone(), srv.clone(), tokio::runtime::Handle::current());
        std::thread::spawn(move || {
            for req in incoming.incoming_requests() {
                rt.spawn(this.clone().handle(req));
            }
        });
        *server = Some((srv, url.clone()));
        Ok(url)
    }

    /// `close`: drops the BotGuard page and stops the server.
    pub async fn close(&self) {
        *self.minter.lock().await = Minter::default();
        if let Some((srv, _)) = self.server.lock().await.take() {
            srv.unblock();
        }
    }
}

/// `new Date(ms).toISOString()`.
fn iso8601(t: SystemTime) -> String {
    let ms = t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis()) as i64;
    let (days, rest) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000));
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z",
        rest / 3_600_000,
        rest / 60_000 % 60,
        rest / 1000 % 60,
        rest % 1000
    )
}

impl Youtube for Arc<BotGuard> {
    /// `potArgs`: plugin arguments, or none (logged) if the server could not start.
    fn pot_args(&self, lang: Lang) -> BoxFuture<'_, Vec<String>> {
        Box::pin(async move {
            match self.base_url().await {
                Ok(url) => vec![
                    "--plugin-dirs".into(),
                    self.plugin_dir.to_string_lossy().into_owned(),
                    "--extractor-args".into(),
                    format!("youtubepot-bgutilhttp:base_url={url}"),
                ],
                Err(e) => {
                    self.events.log(&lang.say(
                        format!("เปิด PO Token ไม่สำเร็จ: {e}"),
                        format!("Could not start PO Token: {e}"),
                    ));
                    Vec::new()
                }
            }
        })
    }

    /// `writeGuestCookies`: signed-out cookies from opening the YouTube homepage in a hidden page.
    fn guest_cookies<'a>(&'a self, file: &'a Path) -> BoxFuture<'a, Result<bool, String>> {
        Box::pin(async move {
            let page = self.browser.open().await?;
            page.eval(
                "fetch('/', { credentials: 'include' }).then((r) => r.text()).then(() => true)",
                Duration::from_secs(30),
            )
            .await?;
            let cookies = page.cookies().await?;
            drop(page);
            write_cookie_file(&cookies, file, false).await
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cookie(domain: &str, host_only: bool, name: &str) -> Cookie {
        Cookie {
            domain: domain.into(),
            host_only,
            path: String::new(),
            secure: true,
            expires: 1_900_000_000,
            name: name.into(),
            value: "v".into(),
        }
    }

    #[test]
    fn netscape_like_write_cookie_file() {
        let jar = [
            cookie(".youtube.com", false, "VISITOR_INFO1_LIVE"),
            cookie("accounts.google.com", true, "LSID"),
            cookie("notyoutube.com", false, "X"),
            cookie("example.com", false, "Y"),
        ];
        assert_eq!(
            netscape(&jar, false).unwrap(),
            "# Netscape HTTP Cookie File\n\
             .youtube.com\tTRUE\t/\tTRUE\t1900000000\tVISITOR_INFO1_LIVE\tv\n\
             accounts.google.com\tFALSE\t/\tTRUE\t1900000000\tLSID\tv\n"
        );
        assert_eq!(netscape(&jar, true), None, "no LOGIN_INFO");
        assert_eq!(netscape(&jar[2..], false), None, "nothing from our sites");
        let login = [cookie("youtube.com", false, "LOGIN_INFO")];
        assert!(
            netscape(&login, true)
                .unwrap()
                .contains("\n.youtube.com\tTRUE\t")
        );
    }

    #[test]
    fn iso8601_like_to_iso_string() {
        let at = |ms: u64| iso8601(UNIX_EPOCH + Duration::from_millis(ms));
        assert_eq!(at(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(at(1_764_763_200_123), "2025-12-03T12:00:00.123Z");
        assert_eq!(at(951_782_400_000), "2000-02-29T00:00:00.000Z");
    }

    /// A page that mints `tok-<binding>` and counts how often it was opened.
    struct FakeBrowser(AtomicUsize);
    struct FakePage;
    impl Page for FakePage {
        fn eval<'a>(&'a self, js: &'a str, _: Duration) -> BoxFuture<'a, Result<Value, String>> {
            Box::pin(async move {
                Ok(if js.contains("createMinter") {
                    json!(now_ms() + 3_600_000.0)
                } else if js == "window.__frameportVisitor" {
                    json!("visitor")
                } else {
                    let arg = js.trim_start_matches("window.__frameportMint(\"");
                    json!(format!("tok-{}", arg.trim_end_matches("\")")))
                })
            })
        }
        fn cookies(&self) -> BoxFuture<'_, Result<Vec<Cookie>, String>> {
            Box::pin(async { Ok(vec![cookie(".youtube.com", false, "YSC")]) })
        }
    }
    impl Browser for FakeBrowser {
        fn open(&self) -> BoxFuture<'_, Result<Box<dyn Page>, String>> {
            self.0.fetch_add(1, Ordering::Relaxed);
            Box::pin(async { Ok(Box::new(FakePage) as Box<dyn Page>) })
        }
    }

    #[tokio::test]
    async fn serves_the_bgutil_routes() {
        let browser = Arc::new(FakeBrowser(AtomicUsize::new(0)));
        let bg = BotGuard::new(browser.clone(), Arc::new(crate::NoEvents), "plugins".into());
        let args = bg.pot_args(Lang::En).await;
        assert_eq!(args[..3], ["--plugin-dirs", "plugins", "--extractor-args"]);
        let base = args[3]
            .strip_prefix("youtubepot-bgutilhttp:base_url=")
            .unwrap()
            .to_string();
        let http = reqwest::Client::new();
        let ping: Value = http
            .get(format!("{base}/ping"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(ping["version"], PLUGIN_VERSION);
        assert_eq!(
            browser.0.load(Ordering::Relaxed),
            0,
            "page opens on first token only"
        );
        let pot = |body: Value| http.post(format!("{base}/get_pot")).json(&body).send();
        let v: Value = pot(json!({ "content_binding": "abc" }))
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(
            (v["poToken"].as_str(), v["contentBinding"].as_str()),
            (Some("tok-abc"), Some("abc"))
        );
        assert!(v["expiresAt"].as_str().unwrap().ends_with('Z'));
        let v: Value = pot(json!({})).await.unwrap().json().await.unwrap();
        assert_eq!(
            v["poToken"], "tok-visitor",
            "falls back to the visitor data"
        );
        assert_eq!(
            browser.0.load(Ordering::Relaxed),
            1,
            "page reused while fresh"
        );
        pot(json!({ "bypass_cache": true })).await.unwrap();
        assert_eq!(
            browser.0.load(Ordering::Relaxed),
            2,
            "bypass_cache builds a new page"
        );
        let inv = http
            .post(format!("{base}/invalidate_it"))
            .send()
            .await
            .unwrap();
        assert_eq!(inv.status(), 204);
        pot(json!({})).await.unwrap();
        assert_eq!(
            browser.0.load(Ordering::Relaxed),
            3,
            "invalidated page is rebuilt"
        );
        let blocked = http
            .get(format!("{base}/ping"))
            .header("Origin", "https://evil.example")
            .send()
            .await
            .unwrap();
        assert_eq!(blocked.status(), 403);
        let site = http
            .get(format!("{base}/ping"))
            .header("Sec-Fetch-Site", "cross-site")
            .send()
            .await
            .unwrap();
        assert_eq!(site.status(), 403);
        assert_eq!(
            http.get(format!("{base}/nope"))
                .send()
                .await
                .unwrap()
                .status(),
            404
        );
        assert_eq!(bg.minted(), 4);
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("guest.txt");
        assert!(bg.guest_cookies(&file).await.unwrap());
        assert!(std::fs::read_to_string(&file).unwrap().contains("\tYSC\tv"));
        bg.close().await;
    }
}
