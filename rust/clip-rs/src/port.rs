#![forbid(unsafe_code)]

use std::sync::LazyLock;

use serde_json::Value;

// JS `\d` without the `u` flag is ASCII only.
static CLOCK: LazyLock<regex::Regex> = LazyLock::new(|| {
    // INFALLIBLE: the pattern is a constant that compiles.
    regex::Regex::new(r"^[0-9]+(:[0-9]{1,2}){0,2}(\.[0-9]+)?$").expect("clock pattern")
});

/// JS `String.prototype.trim`: Unicode White_Space except U+0085, plus U+FEFF.
fn js_trim(s: &str) -> &str {
    s.trim_matches(|c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{FEFF}')
}

/// JS `String(value)` for the values the bridge passes.
fn js_string(value: &Value) -> String {
    match value {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => crate::js::number_to_string(n.as_f64().unwrap_or(f64::NAN)),
        Value::String(s) => s.clone(),
        Value::Array(items) => items.iter().map(js_item).collect::<Vec<_>>().join(","),
        Value::Object(_) if crate::js::is_undefined(value) => "undefined".into(),
        Value::Object(_) => "[object Object]".into(),
    }
}

/// An array item inside `String(array)`: null and undefined become empty.
fn js_item(v: &Value) -> String {
    if v.is_null() || crate::js::is_undefined(v) {
        String::new()
    } else {
        js_string(v)
    }
}

/// JS truthiness of a value from the bridge.
fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.0 && !x.is_nan()),
        Value::String(s) => !s.is_empty(),
        _ => !crate::js::is_undefined(value),
    }
}

fn clock(text: Option<&Value>) -> Option<f64> {
    let raw = match text {
        None | Some(Value::Null) => String::new(),
        Some(v) => js_string(v),
    };
    let value = js_trim(&raw);
    if !CLOCK.is_match(value) {
        return None;
    }
    // The pattern guarantees every part is digits with an optional fraction, so it parses.
    let parts: Vec<f64> = value
        .split(':')
        .map(|p| p.parse().unwrap_or(f64::NAN))
        .collect();
    if parts[1..].iter().any(|&p| p >= 60.0) {
        return None;
    }
    Some(parts.iter().fold(0.0, |total, &part| total * 60.0 + part))
}

/// Port of `parseClock` (`clip.js:2`).
pub fn parse_clock(text: Value) -> Result<Value, String> {
    let text = (!crate::js::is_undefined(&text)).then_some(&text);
    Ok(clock(text).map_or(Value::Null, crate::js::number))
}

/// Port of `clipSection` (`clip.js:11`).
pub fn clip_section(section: Value) -> Result<Value, String> {
    if !truthy(&section) {
        return Ok(Value::Null);
    }
    let zero = Value::String("0".into());
    // `section.start`: `Value::get` reads only objects, like JS property access here.
    let prop = |k: &str| section.get(k).filter(|v| !crate::js::is_undefined(v));
    let start = prop("start").filter(|v| truthy(v)).unwrap_or(&zero);
    let (Some(start), Some(end)) = (clock(Some(start)), clock(prop("end"))) else {
        return Ok(Value::Null);
    };
    if end <= start {
        return Ok(Value::Null);
    }
    let n = crate::js::number_to_string;
    Ok(Value::String(format!("{}-{}", n(start), n(end))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_clock_and_sections() {
        let (clock, section) = (
            |t: &str| parse_clock(json!(t)).unwrap(),
            |s| clip_section(s).unwrap(),
        );
        assert_eq!(
            (clock("1:20"), clock("2:05.5"), clock("1:60")),
            (json!(80), json!(125.5), Value::Null)
        );
        assert_eq!(section(json!({"start": "", "end": "10"})), json!("0-10"));
        assert_eq!(section(json!({"start": "2", "end": "1"})), Value::Null);
    }
}
