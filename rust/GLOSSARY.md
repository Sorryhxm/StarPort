# Glossary

| Term | Meaning | Rust name |
| --- | --- | --- |
| tools | yt-dlp and FFmpeg/ffprobe in `%APPDATA%\StarPort\bin` | module `tools` |
| PO Token | Proof-of-origin token YouTube asks for; minted by Google's BotGuard in a hidden webview | `pot::Minter` |
| PO Token server | Local HTTP server on 127.0.0.1 the bgutil yt-dlp plugin asks for tokens | `pot::Server` |
| guest cookies | YouTube cookies from a signed-out visit, used on the bot-check retry | `pot::guest_cookies` |
| cookie file | Netscape-format cookie file yt-dlp reads with `--cookies` | `cookies::write_netscape` |
| section | Part of a video to keep, start to end time | `clip::Section` |
| reserved path | A free versioned file name, `Title 2.mp4` when `Title.mp4` exists | `download_path::reserve` |
| encoder | Hardware or CPU video encoder (NVENC, QSV, AMF, VideoToolbox, x264/x265) | `media::Encoder` |
| variant | One option set for an encoder, probed in order until one works | `media::Variant` |
| target | Output codec: `h264` or `hevc` | `media::Target` |
| job | One queued download with its options (renderer side; stays JS) | - |
