# Wave S result (2026-12-03): GO

Run: `cargo build`, then `spike-pot.exe` with SPIKE_YTDLP, SPIKE_PLUGINS, SPIKE_OUT, SPIKE_NODE, SPIKE_URL
(optional SPIKE_VISIBLE=1, SPIKE_IDLE_SECS=n).

| Check | Result |
| --- | --- |
| Minter from `youtube-pot.js` runs in a hidden WebView2 webview | pass, 503-754 ms |
| Async result back to Rust (store on `window`, poll with `eval_with_callback`) | pass |
| bgutil plugin requests and receives a token from the Rust server | pass (`tokens=1`) |
| Mint again after 360 s hidden (throttling) | pass, token length 708, 2 ms |
| Download that needs the token (`mweb`, `bv*+ba`) | not decisive: fails, and the Electron original fails the same way |

Notes: yt-dlp 2026.08.19 (StarPort's installed copy) failed every YouTube download in this test;
2026.11.23 works. The `web` client is SABR-only today, so it is no PO Token test.
