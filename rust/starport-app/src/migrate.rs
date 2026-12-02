//! ADR-004: on first run, copy the Electron version's localStorage (history, folder, theme, language,
//! options) into the new page, so nobody loses history. Electron kept it in Chromium's leveldb under
//! `%APPDATA%\StarPort\Local Storage\leveldb`; the Tauri page has its own storage.
use std::path::Path;

use rusty_leveldb::{DB, LdbIterator, Options};
use serde_json::{Map, Value};

/// Chromium stores a page's items as `_<origin>\0<key>` → `<value>`, each string prefixed by its
/// encoding: 0 = UTF-16LE, 1 = Latin-1.
const PREFIX: &[u8] = b"_file://\0";
/// Set by the import script, so an import happens once and never overwrites newer values.
const DONE_KEY: &str = "starport-imported-electron";

fn decode(bytes: &[u8]) -> Option<String> {
    match bytes.split_first()? {
        (0, rest) => {
            let (units, tail) = rest.as_chunks::<2>();
            if !tail.is_empty() {
                return None;
            }
            String::from_utf16(
                &units
                    .iter()
                    .map(|c| u16::from_le_bytes(*c))
                    .collect::<Vec<_>>(),
            )
            .ok()
        }
        (1, rest) => Some(rest.iter().map(|&b| char::from(b)).collect()),
        _ => None,
    }
}

/// The `file://` items of the Electron leveldb at `dir`, read from a copy so the original is never
/// touched (leveldb writes while it opens).
pub fn read_items(dir: &Path) -> Result<Map<String, Value>, String> {
    let copy = tempfile::tempdir().map_err(|e| e.to_string())?;
    for entry in std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten() {
        if entry.file_name() != "LOCK" && entry.path().is_file() {
            std::fs::copy(entry.path(), copy.path().join(entry.file_name()))
                .map_err(|e| e.to_string())?;
        }
    }
    let opts = Options {
        create_if_missing: false,
        ..Options::default()
    };
    let mut db = DB::open(copy.path(), opts).map_err(|e| e.to_string())?;
    let mut it = db.new_iter().map_err(|e| e.to_string())?;
    let mut items = Map::new();
    while it.advance() {
        let Some((k, v)) = it.current() else { break };
        if let Some(key) = k.strip_prefix(PREFIX).and_then(decode)
            && let Some(value) = decode(&v)
        {
            items.insert(key, value.into());
        }
    }
    Ok(items)
}

/// A page script that imports the Electron items once, keeping any value the new page already has.
/// `None` when there is no Electron storage.
pub fn import_script(data: &Path) -> Option<String> {
    let dir = data.join("Local Storage").join("leveldb");
    if !dir.is_dir() {
        return None;
    }
    let items = read_items(&dir).ok().filter(|m| !m.is_empty())?;
    Some(format!(
        "\n(() => {{ try {{\n  if (location.hostname !== 'tauri.localhost' || localStorage.getItem({done})) return;\n  const items = {items};\n  for (const [k, v] of Object.entries(items)) if (localStorage.getItem(k) === null) localStorage.setItem(k, v);\n  localStorage.setItem({done}, '1');\n}} catch (_) {{}} }})();\n",
        done = Value::from(DONE_KEY),
        items = Value::Object(items),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn latin1(s: &str) -> Vec<u8> {
        [&[1u8][..], s.as_bytes()].concat()
    }
    fn utf16(s: &str) -> Vec<u8> {
        let mut v = vec![0u8];
        v.extend(s.encode_utf16().flat_map(u16::to_le_bytes));
        v
    }

    /// A leveldb laid out like Chromium's, written with the same library.
    #[test]
    fn reads_chromium_local_storage() {
        let dir = tempfile::tempdir().unwrap();
        {
            let mut db = DB::open(dir.path(), Options::default()).unwrap();
            db.put(b"VERSION", b"1").unwrap();
            db.put(b"META:file://", b"\x08\x01").unwrap();
            db.put(&[PREFIX, &latin1("theme")].concat(), &latin1("dark"))
                .unwrap();
            db.put(
                &[PREFIX, &latin1("history")].concat(),
                &utf16(r#"[{"title":"เพลง"}]"#),
            )
            .unwrap();
            db.put(b"_https://other.example\0\x01theme", &latin1("light"))
                .unwrap();
            db.flush().unwrap();
        }
        let before: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        let items = read_items(dir.path()).unwrap();
        assert_eq!(items.len(), 2, "{items:?}");
        assert_eq!(items["theme"], "dark");
        assert_eq!(items["history"], r#"[{"title":"เพลง"}]"#);
        let after: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(before, after, "the original folder is not changed");
        assert_eq!(decode(&[0, 1]), None, "odd UTF-16 length");
    }

    #[test]
    fn no_script_without_electron_storage() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(import_script(dir.path()), None);
    }
}
