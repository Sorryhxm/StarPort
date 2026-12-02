# Rust migration plan: StarPort (TypeScript/JavaScript)

1 package, 18 source files (2293 lines), 0 test files, 0 UI files, grouped into 18 units.

| Ready | Caution | Blocked | Keep in source language |
| ---: | ---: | ---: | ---: |
| 14 | 4 | 0 | 0 |

## Start here

Best first ports: safe to port (readiness) and worth porting (loops and string work, tests, size).

| # | Unit | Lines | Priority | Readiness | Tests | Bridge | Main risks |
| ---: | --- | ---: | ---: | ---: | ---: | --- | --- |
| 1 | `download-path.js` | 20 | 60 | 94 | 0 | napi-rs | Insertion-ordered maps and object keys (1) |
| 2 | `ytdlp-updater.js` | 22 | 45 | 85 | 0 | napi-rs | Regex features the `regex` crate lacks (1); Async and promises (6); Exceptions (3) |
| 3 | `youtube-pot.js` | 178 | 35 | 45 | 0 | napi-rs | Regex features the `regex` crate lacks (7); String offsets and slicing (1); Date parsing (1) |

### `download-path.js`

20 lines in 1 file, wave 0, priority 60, readiness 94, bridge **napi-rs**.

- Leaf: imports no other unit.
- No tests found: write characterization tests against the original code first.
- Insertion-ordered maps and object keys x1: `download-path.js:9`

### `ytdlp-updater.js`

22 lines in 1 file, wave 0, priority 45, readiness 85, bridge **napi-rs**.

- Leaf: imports no other unit.
- No tests found: write characterization tests against the original code first.
- Regex features the `regex` crate lacks x1: `ytdlp-updater.js:4`
- Async and promises x6: `ytdlp-updater.js:6`, `ytdlp-updater.js:8`, `ytdlp-updater.js:13`
- Exceptions x3: `ytdlp-updater.js:7`, `ytdlp-updater.js:10`, `ytdlp-updater.js:14`

### `youtube-pot.js`

178 lines in 1 file, wave 0, priority 35, readiness 45, bridge **napi-rs**.

- 1 npm dependency not in the crate table: check it by hand.
- Leaf: imports no other unit.
- No tests found: write characterization tests against the original code first.
- Status caution: listed under start here only because fewer than three units are ready. Read its risks before you pick it.
- Regex features the `regex` crate lacks x7: `youtube-pot.js:20`, `youtube-pot.js:61`, `youtube-pot.js:62`
- String offsets and slicing x1: `youtube-pot.js:73`
- Date parsing x1: `youtube-pot.js:184`
- Async and promises x41: `youtube-pot.js:25`, `youtube-pot.js:26`, `youtube-pot.js:35`
- URL and encoding APIs x3: `youtube-pot.js:72`, `youtube-pot.js:74`, `youtube-pot.js:115`
- Insertion-ordered maps and object keys x1: `youtube-pot.js:65`
- Exceptions x11: `youtube-pot.js:44`, `youtube-pot.js:67`, `youtube-pot.js:83`
- JSON round-trips x8: `youtube-pot.js:62`, `youtube-pot.js:64`, `youtube-pot.js:67`
- Clock and random numbers x5: `youtube-pot.js:117`, `youtube-pot.js:126`, `youtube-pot.js:135`
- Number semantics x1: `youtube-pot.js:60`

## Order by package

Packages come after the workspace packages they use. Inside a package, port by wave: a unit's imports are in earlier waves.

### 1. starport (`.`, node, 0 test files)

| Wave | Unit | Status | Lines | Readiness | Bridge | Main risks |
| ---: | --- | --- | ---: | ---: | --- | --- |
| 0 | `preload.js` | ready | 25 | 95 | napi-rs | - |
| 0 | `download-path.js` | ready | 20 | 94 | napi-rs | Insertion-ordered maps and object keys (1) |
| 0 | `checksum.js` | ready | 8 | 93 | napi-rs | Regex features the `regex` crate lacks (1) |
| 0 | `test-language.js` | ready | 41 | 90 | napi-rs | Async and promises (8); Insertion-ordered maps and object keys (1) |
| 0 | `app-updater.js` | caution | 34 | 88 | napi-rs | State outside the arguments (globals, environment) (1) |
| 0 | `clip.js` | ready | 15 | 88 | napi-rs | String offsets and slicing (1); Regex features the `regex` crate lacks (1) |
| 0 | `docs/` | ready | 45 | 86 | napi-rs | Intl and locale-aware strings (1); Async and promises (5) |
| 0 | `ytdlp-updater.js` | ready | 22 | 85 | napi-rs | Regex features the `regex` crate lacks (1); Async and promises (6) |
| 0 | `youtube-pot.js` | caution | 178 | 45 | napi-rs | Regex features the `regex` crate lacks (7); String offsets and slicing (1) |
| 0 | `renderer.js` | caution | 819 | 24 | napi-rs | Regex features the `regex` crate lacks (6); String offsets and slicing (4) |
| 1 | `test-checksum.js` | ready | 11 | 100 | napi-rs | - |
| 1 | `test-clip.js` | ready | 15 | 100 | napi-rs | - |
| 1 | `test-download-path.js` | ready | 35 | 96 | napi-rs | Insertion-ordered maps and object keys (1); Exceptions (1) |
| 1 | `test-updater.js` | ready | 48 | 89 | napi-rs | Async and promises (15); Exceptions (3) |
| 1 | `main.js` | caution | 765 | 8 | napi-rs | Regex features the `regex` crate lacks (9); String offsets and slicing (7) |
| 2 | `test-startup.js` | ready | 42 | 89 | napi-rs | Async and promises (4); JSON round-trips (1) |
| 2 | `test-download-quality.js` | ready | 90 | 77 | napi-rs | Async and promises (6); State outside the arguments (globals, environment) (3) |
| 2 | `test-youtube-pot.js` | ready | 80 | 76 | napi-rs | Regex features the `regex` crate lacks (1); State outside the arguments (globals, environment) (7) |

## npm dependencies

| Package | Units | Rust | Fit | Note |
| --- | ---: | --- | --- | --- |
| `electron` | 7 | ? | unknown |  |
| `electron-updater` | 1 | ? | unknown |  |

## Risk guide

- **String offsets and slicing** (High): Rust slices strings at UTF-8 byte offsets that fall on character boundaries. Convert offsets from the source's indexing units as needed and test with non-ASCII text.
- **Regex features the `regex` crate lacks** (High): Lookaround, backreferences and the `y` flag are not in the `regex` crate. Use `fancy-regex` for those patterns, or rewrite them, and test them on non-ASCII text: `\w`, `\b` and case-insensitive matching differ between engines even where a pattern compiles. JS `/i` without `u` never matches a non-ASCII letter to an ASCII one, Rust `(?i)` does (`ſ` matches `s`, the Kelvin sign `K` matches `k`): write `(?i-u)` or compare with `eq_ignore_ascii_case`.
- **Dynamic typing** (Medium): Values whose shape is checked at runtime need an explicit Rust enum or `serde_json::Value`.
- **Insertion-ordered maps and object keys** (Medium): JS Map, Set and object keys keep insertion order. `HashMap` does not: use `indexmap` wherever order reaches output. With serde_json's `preserve_order`, `Map::remove` swaps the last key into the hole: use `shift_remove` for JS `delete`. Sort with `js::sort` when a comparator can return NaN: the order then depends on V8's algorithm.
- **Exceptions** (Low): Represent source exceptions with `Result`. Preserve the original exception type and message when errors cross the bridge.
- **Async and promises** (Medium): Promises become futures. Bridge with napi-rs `async fn` or `wasm-bindgen-futures`, or keep the async shell in JS and port the sync core.
- **Number semantics** (Low): JS numbers are f64; bitwise ops truncate to i32; parseInt is lenient. Pick Rust integer types deliberately. Printing differs: `${n}` gives `1e+21`, `1e-7` and `0` for -0 where Rust's `{}` does not, so use `js::number_to_string`. `Math.round` rounds halves up (-2.5 gives -2), Rust's `round` away from zero: use `js::math_round`. `toFixed` rounds exact halves up ((2.5).toFixed(0) is "3"), Rust's `{:.0}` to even.
- **JSON round-trips** (Low): JSON.stringify key order and number formatting must match `serde_json` output if the result is user-visible.
- **Clock and random numbers** (Low): Results that depend on the time or on random numbers differ on every run, so a plain recording cannot pin them down. Record with `record --pin-clock` (TS/JS with the napi bridge, Python): `Date.now()`, `new Date()` and `Math.random` (`time.time`, `datetime.now` and `random`) then return fixed values during record, diff and gate, and the port reads the same ones from `src/port/pinned.rs` (`now_ms()`, `random()`, a documented mulberry32). Or pass the time and the seed in as parameters.
- **Intl and locale-aware strings** (High): `Intl.Segmenter`, `Intl.Collator`, `normalize` and the `toLocale*` methods run on the engine's ICU data. ICU4X (`icu_segmenter`, `icu_collator`, `icu_normalizer`) covers them, but engines still differ at the edges: V8 splits a katakana compound such as "ドラゴンクエスト" with its CJK dictionary where ICU4X keeps it whole. Record CJK, Thai and accented inputs, and list a difference you accept in `known-diffs.jsonl`.
- **Date parsing** (High): `Date.parse` and `new Date(string)` accept implementation-defined formats: V8 takes `Wed, 25 Nov 2026 10:00:00 GMT`, `May 1, 21` and `Wed Sep 1 2021 08:43:51 (Coordinated Universal Time)`, rolls `2026-02-30` over to 2 March, and reads a date-time without a zone in local time. No crate parses the same set. Port the formats the data really holds, and test them with a generator of date strings, not only the recorded cases: dates inside other encodings rarely come out of `record` or `fuzz`.
- **URL and encoding APIs** (Medium): `new URL` and `URLSearchParams` follow the WHATWG URL standard: the `url` crate does too (`host` with a default port dropped, IDNA to Punycode, `query_pairs` for `searchParams`). `atob` validates its input before decoding, `TextDecoder` replaces bad UTF-8 and drops a leading BOM, `btoa` takes Latin-1: port each exactly, and record malformed inputs.
- **State outside the arguments (globals, environment)** (Medium): A function that reads or changes a module, package or global variable, or reads the environment, does not depend on its arguments alone: a port owns a second copy of the variable (other code of the source module no longer sees its changes) and a recording holds this machine's value. `bridge` keeps such an export in the source language; port it together with the state, or pass the state in as a parameter.

## Whole app

Shape: **server**.

| Entry point | Kind | Found from |
| --- | --- | --- |
| `test-download-quality.js` | server | `createServer(` at test-download-quality.js:33 |
| `test-youtube-pot.js` | server | `createServer(` at test-youtube-pot.js:33 |
| `youtube-pot.js` | server | `createServer(` at youtube-pot.js:194 |

### Every dependency

| Dependency | Declared | Used by | Rust | Fit | Note |
| --- | --- | --- | --- | --- | --- |
| `electron` | no | 7 | ? | unknown |  |
| `electron-updater` | yes | 1 | ? | unknown |  |

### Pieces, in port order

- wave 0: `app-updater.js` (34 lines)
- wave 0: `checksum.js` (8 lines)
- wave 0: `clip.js` (15 lines)
- wave 0: `docs/` (45 lines)
- wave 0: `download-path.js` (20 lines)
- wave 0: `preload.js` (25 lines)
- wave 0: `renderer.js` (819 lines)
- wave 0: `test-language.js` (41 lines)
- wave 0: `youtube-pot.js` (178 lines)
- wave 0: `ytdlp-updater.js` (22 lines)
- wave 1: `main.js` (765 lines)
- wave 1: `test-checksum.js` (11 lines)
- wave 1: `test-clip.js` (15 lines)
- wave 1: `test-download-path.js` (35 lines)
- wave 1: `test-updater.js` (48 lines)
- wave 2: `test-download-quality.js` (90 lines)
- wave 2: `test-startup.js` (42 lines)
- wave 2: `test-youtube-pot.js` (80 lines)

### Decisions for the user

**D1** (shape): The app is a server, entered through test-download-quality.js, test-youtube-pot.js, youtube-pot.js. Port every entry point, in that shape?

> Yes: an axum front door (`app front-door`) takes the server over first

**D2** (desktop shell): This is an Electron app. Its main process is Node code that can move to Rust; its windows are web pages. Port the main-process logic and keep the web UI?

> Yes: port the main process piece by piece and keep the renderer as it is. Whether the UI later moves to Tauri (the same web UI on a Rust backend) is a separate choice, made once the logic is Rust

**D3** (dependency electron): Which crate replaces electron (used by 7 units)?

> Research it against primary sources into rust/research/electron.md before porting what uses it

**D4** (dependency electron-updater): Which crate replaces electron-updater (used by 1 unit)?

> Research it against primary sources into rust/research/electron-updater.md before porting what uses it

