//! The Rust port of `checksum.js`.
//!
//! Replace each `unimplemented!` with the port of the source function. Return `Err` where
//! the source throws or raises: the caller gets an error there too. After changing a
//! signature, run `rust-anything refresh` to regenerate the bindings. `rust-anything diff` checks
//! behavior against what the source recorded.

#![forbid(unsafe_code)]

use std::sync::LazyLock;

use serde_json::Value;

// JS `\s` (without the `u` flag it is the same set) and `.` (no line terminators); `/i` on `[0-9a-f]`
// only adds ASCII A-F.
const JS_WS: &str = r"[\t\n\x0B\x0C\r \u{A0}\u{1680}\u{2000}-\u{200A}\u{2028}\u{2029}\u{202F}\u{205F}\u{3000}\u{FEFF}]";
static LINE: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(&format!(
        r"^([0-9a-fA-F]{{64}}){JS_WS}+\*?([^\n\r\u{{2028}}\u{{2029}}]+?){JS_WS}*$"
    ))
    // INFALLIBLE: the pattern is a constant that compiles.
    .expect("checksum line pattern")
});

/// JS `String(value)` for the values the bridge passes.
fn js_string(value: &Value) -> String {
    match value {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => crate::js::number_to_string(n.as_f64().unwrap_or(f64::NAN)),
        Value::String(s) => s.clone(),
        Value::Array(items) => items
            .iter()
            .map(|v| {
                if v.is_null() || crate::js::is_undefined(v) {
                    String::new()
                } else {
                    js_string(v)
                }
            })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) if crate::js::is_undefined(value) => "undefined".into(),
        Value::Object(_) => "[object Object]".into(),
    }
}

/// Port of `sha256For` (`checksum.js:2`).
pub fn sha256_for(text: Value, name: Value) -> Result<Value, String> {
    let text = js_string(&text);
    for line in text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)) {
        if let Some(caps) = LINE.captures(line)
            && name.as_str() == Some(&caps[2])
        {
            return Ok(Value::String(caps[1].to_ascii_lowercase()));
        }
    }
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn finds_hash_by_name() {
        let h = "a".repeat(64);
        assert_eq!(
            sha256_for(json!(format!("{h}  x\n{h} *y\r\n")), json!("y")).unwrap(),
            json!(h)
        );
        assert_eq!(
            sha256_for(json!(format!("{}  x", "A".repeat(64))), json!("x")).unwrap(),
            json!(h)
        );
        assert_eq!(
            sha256_for(json!(format!("{h}  x")), json!("z")).unwrap(),
            Value::Null
        );
        assert_eq!(sha256_for(json!(null), json!("null")).unwrap(), Value::Null);
    }
}
