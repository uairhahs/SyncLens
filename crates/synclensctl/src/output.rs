//! Tables, JSON and values as the commands print them.

use std::io::{self, Write};

use chrono::{DateTime, Local};
use serde::Serialize;
use serde_json::ser::{PrettyFormatter, Serializer};
use serde_json::{Map, Value};

/// One table row, from anything that can be shown.
macro_rules! row {
    ($($cell:expr),* $(,)?) => { vec![$($cell.to_string()),*] };
}

/// Prints one line.
macro_rules! say {
    ($($arg:tt)*) => { $crate::output::print(&format!("{}\n", format_args!($($arg)*))) };
}

pub fn print(text: &str) {
    let mut out = io::stdout().lock();
    let written = out.write_all(text.as_bytes()).and_then(|()| out.flush());
    if written.is_err() {
        // The reader has gone, as in `synclensctl folders | head -1`.
        std::process::exit(1);
    }
}

// ---- reading replies: a missing or odd field counts as empty -----------------

pub fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

pub fn number(value: &Value, key: &str) -> f64 {
    value[key].as_f64().unwrap_or_default()
}

#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
fn whole(value: &Value) -> Option<i64> {
    value.as_i64().or_else(|| {
        let number = value.as_f64()?;
        let whole = number as i64;
        ((whole as f64).total_cmp(&number).is_eq()).then_some(whole)
    })
}

pub fn integer(value: &Value, key: &str) -> i64 {
    whole(&value[key]).unwrap_or_default()
}

pub fn flag(value: &Value, key: &str) -> bool {
    value[key].as_bool().unwrap_or_default()
}

pub fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    items(&value[key])
}

pub fn items(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

pub fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

/// Which of two words fits.
pub fn either<'a>(which: bool, yes: &'a str, no: &'a str) -> &'a str {
    if which { yes } else { no }
}

// ---- printing ----------------------------------------------------------------

pub fn table(rows: &[Vec<String>]) {
    print(&format_table(rows));
}

fn format_table(rows: &[Vec<String>]) -> String {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut width = vec![0; columns];
    for row in rows {
        for (cell, width) in row.iter().zip(&mut width) {
            *width = (*width).max(cell.chars().count());
        }
    }
    let mut out = String::new();
    for row in rows {
        let mut line = String::new();
        for (i, cell) in row.iter().enumerate() {
            line += cell;
            if i + 1 < row.len() {
                let pad = width[i] + 2 - cell.chars().count();
                line.extend(std::iter::repeat_n(' ', pad));
            }
        }
        out += line.trim_end_matches(' ');
        out.push('\n');
    }
    out
}

pub fn json(value: &Value) {
    let mut out = Vec::new();
    let format = PrettyFormatter::with_indent(b"    ");
    let mut serializer = Serializer::with_formatter(&mut out, format);
    if value.serialize(&mut serializer).is_ok() {
        out.push(b'\n');
        print(&String::from_utf8_lossy(&out));
    }
}

pub fn human_size(mut bytes: f64) -> String {
    let mut unit = 0;
    while bytes >= 1024.0 && unit < 4 {
        bytes /= 1024.0;
        unit += 1;
    }
    let name = ["B", "K", "M", "G", "T"][unit];
    if unit == 0 {
        format!("{bytes:.0}{name}")
    } else {
        format!("{bytes:.1}{name}")
    }
}

/// Epoch seconds in local time.
pub fn time(epoch: i64, format: &str) -> String {
    DateTime::from_timestamp(epoch, 0)
        .map(|t| t.with_timezone(&Local).format(format).to_string())
        .unwrap_or_default()
}

pub fn now() -> i64 {
    Local::now().timestamp()
}

/// Epoch seconds as "2026-11-30 14:05 (1d ago)"; 0 or missing is "never".
pub fn when(epoch: i64) -> String {
    if epoch <= 0 {
        return "never".to_owned();
    }
    let secs = now() - epoch;
    let ago = if secs < 3600 {
        format!("{}m", (secs / 60).max(0))
    } else if secs < 86400 {
        format!("{}h", secs / 3600)
    } else {
        format!("{}d", secs / 86400)
    };
    format!("{} ({ago} ago)", time(epoch, "%Y-%m-%d %H:%M"))
}

/// Six significant digits, without trailing zeros.
pub fn short_number(number: f64) -> String {
    let trim = |text: String| {
        if text.contains('.') {
            text.trim_end_matches('0').trim_end_matches('.').to_owned()
        } else {
            text
        }
    };
    let scientific = format!("{number:.5e}");
    let Some((digits, exponent)) = scientific.split_once('e') else {
        return scientific;
    };
    let exponent: i32 = exponent.parse().unwrap_or(0);
    if (-4..6).contains(&exponent) {
        let decimals = usize::try_from(5 - exponent).unwrap_or(0);
        return trim(format!("{number:.decimals$}"));
    }
    let sign = either(exponent < 0, "-", "+");
    format!("{}e{sign}{:02}", trim(digits.to_owned()), exponent.abs())
}

/// A JSON value as one table cell: strings as they are, objects compact.
pub fn cell(value: &Value) -> String {
    match value {
        Value::Null => "-".to_owned(),
        Value::String(text) => text.clone(),
        Value::Number(number) => whole(value).map_or_else(
            || short_number(number.as_f64().unwrap_or_default()),
            |whole| whole.to_string(),
        ),
        Value::Bool(_) | Value::Array(_) | Value::Object(_) => value.to_string(),
    }
}

/// Keys whose values are folder keys, identity keys or passwords.
const SECRET_KEYS: [&str; 10] = [
    "secret",
    "readonlysecret",
    "readwritesecret",
    "encryptedsecret",
    "newsecret",
    "password",
    "pwd",
    "newpwd",
    "oldpwd",
    "key",
];

/// Replaces secret fields with "<hidden>", at any depth, and returns how many.
/// A reply shows a password field only when one is set, so an empty one stays.
pub fn redact(value: &mut Value) -> usize {
    match value {
        Value::Object(map) => map
            .iter_mut()
            .map(|(key, inner)| {
                let secret = SECRET_KEYS.contains(&key.to_lowercase().as_str());
                if secret && inner.as_str().is_some_and(|s| !s.is_empty()) {
                    *inner = Value::from("<hidden>");
                    1
                } else {
                    redact(inner)
                }
            })
            .sum(),
        Value::Array(list) => list.iter_mut().map(redact).sum(),
        _ => 0,
    }
}

/// An object as KEY VALUE rows, an array of objects as a table, anything else
/// as it is; or the JSON.
pub fn value(value: &Value, as_json: bool) {
    if as_json {
        return json(value);
    }
    match value {
        Value::Object(map) if map.is_empty() => say!("(empty)"),
        Value::Object(map) => {
            let rows: Vec<_> = map.iter().map(|(k, v)| row![k, cell(v)]).collect();
            table(&rows);
        }
        Value::Array(list) if list.is_empty() => say!("(none)"),
        Value::Array(list) if list[0].is_object() => {
            // Columns in the order they first appear.
            let mut columns: Vec<&String> = Vec::new();
            for key in list.iter().filter_map(Value::as_object).flat_map(Map::keys) {
                if !columns.contains(&key) {
                    columns.push(key);
                }
            }
            let mut rows: Vec<Vec<_>> = vec![columns.iter().map(|c| c.to_uppercase()).collect()];
            for item in list {
                rows.push(columns.iter().map(|c| cell(&item[c.as_str()])).collect());
            }
            table(&rows);
        }
        Value::Array(list) => {
            for item in list {
                say!("{}", cell(item));
            }
        }
        _ => say!("{}", cell(value)),
    }
}

/// Reads "on/off/true/false/yes/no/1/0".
pub fn parse_bool(text: &str) -> Option<bool> {
    match text.trim().to_lowercase().as_str() {
        "on" | "true" | "yes" | "1" => Some(true),
        "off" | "false" | "no" | "0" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn cells() {
        assert_eq!(cell(&json!(3.0)), "3");
        assert_eq!(cell(&json!(0.123_456_789)), "0.123457");
        assert_eq!(cell(&json!(1_234_567.5)), "1.23457e+06");
        assert_eq!(cell(&json!(0.000_012)), "1.2e-05");
        assert_eq!(cell(&json!({"b": 1, "a": "x"})), r#"{"a":"x","b":1}"#);
        assert_eq!(cell(&Value::Null), "-");
        assert_eq!(human_size(1023.0), "1023B");
        assert_eq!(human_size(1536.0), "1.5K");
        assert_eq!(when(0), "never");
        assert!(when(now() - 7200).ends_with("(2h ago)"));
    }

    #[test]
    fn tables() {
        let rows = [row!["A", "B"], row!["long", ""], row!["\u{e9}", 1]];
        assert_eq!(format_table(&rows), "A     B\nlong\n\u{e9}     1\n");
    }

    #[test]
    fn secrets() {
        let mut value = json!({"Secret": "s", "key": "", "a": [{"pwd": "x", "n": 1}]});
        assert_eq!(redact(&mut value), 2);
        let expected = json!({"Secret": "<hidden>", "key": "", "a": [{"pwd": "<hidden>", "n": 1}]});
        assert_eq!(value, expected);
    }
}
