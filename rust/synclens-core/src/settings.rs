//! Reads `SyncLens.conf`, the settings file the C++ app writes with
//! `QSettings`. It is never written here.

use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha1::{Digest, Sha1};

const DEFAULT_URL: &str = "http://127.0.0.1:8888/gui/";
const DEFAULT_INTERVAL_MS: u64 = 10_000;

/// One Resilio Sync WebUI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instance {
    pub id: String,
    pub name: String,
    pub url: String,
}

#[derive(Debug, Clone, Default)]
pub struct Settings {
    values: HashMap<String, Vec<String>>,
}

/// `~/.config/SyncLens`, holding the settings file, themes and `user.css`.
pub fn config_dir() -> PathBuf {
    env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| {
            let home = env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
            home.join(".config")
        })
        .join("SyncLens")
}

impl Settings {
    /// A missing or unreadable file means defaults.
    pub fn load(config_dir: &Path) -> Self {
        let bytes = fs::read(config_dir.join("SyncLens.conf")).unwrap_or_default();
        Self::parse(&String::from_utf8_lossy(&bytes))
    }

    pub fn parse(text: &str) -> Self {
        Self {
            values: parse_ini(text),
        }
    }

    fn list(&self, key: &str) -> &[String] {
        self.values.get(key).map_or(&[], Vec::as_slice)
    }

    fn string(&self, key: &str) -> Option<&str> {
        self.list(key).first().map(String::as_str)
    }

    /// Never empty: a file from before instances existed describes one.
    pub fn instances(&self) -> Vec<Instance> {
        let order = self.list("instances/order");
        if order.iter().all(String::is_empty) {
            return vec![Instance {
                id: "default".to_owned(),
                name: "Default".to_owned(),
                url: self.string("webui/url").unwrap_or(DEFAULT_URL).to_owned(),
            }];
        }
        order
            .iter()
            .map(|id| {
                let get = |field| self.string(&format!("instances/{id}/{field}"));
                Instance {
                    id: id.clone(),
                    name: get("name").unwrap_or(id).to_owned(),
                    url: get("url").unwrap_or(DEFAULT_URL).to_owned(),
                }
            })
            .collect()
    }

    /// The one the tray opens: the chosen default, or else the first.
    pub fn default_instance(&self) -> Instance {
        let mut all = self.instances();
        let chosen = self.string("app/defaultInstance");
        let index = all
            .iter()
            .position(|i| Some(i.id.as_str()) == chosen)
            .unwrap_or(0);
        all.swap_remove(index)
    }

    /// Theme id; empty means Resilio's own colours.
    pub fn theme(&self) -> &str {
        self.string("webui/theme").unwrap_or_default()
    }

    pub fn health_interval(&self) -> Duration {
        let ms = self
            .string("health/intervalMs")
            .and_then(|ms| ms.parse().ok())
            .filter(|&ms| ms > 0)
            .unwrap_or(DEFAULT_INTERVAL_MS);
        Duration::from_millis(ms)
    }

    /// The user name saved for a login key (see [`crate::login::key`]).
    pub fn username(&self, key: &str) -> Option<String> {
        // Hashed because QSettings treats '/' in a key as a group separator.
        let hash: String = Sha1::digest(key)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        [format!("auth/{hash}/username"), "auth/username".to_owned()]
            .iter()
            .find_map(|key| self.string(key).filter(|name| !name.is_empty()))
            .map(str::to_owned)
    }
}

/// `QSettings`' INI format: `group/key` to a value, or several for a list.
fn parse_ini(text: &str) -> HashMap<String, Vec<String>> {
    let mut values = HashMap::new();
    let mut group = String::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            group = match name {
                "General" => String::new(),
                "%General" => "General/".to_owned(),
                _ => unescape_key(name) + "/",
            };
        } else if let Some((key, value)) = line.split_once('=') {
            values.insert(
                group.clone() + &unescape_key(key.trim()),
                parse_value(value),
            );
        }
    }
    values
}

/// Keys write '/' as '\' and other characters as `%XX` or `%UXXXX`.
fn unescape_key(key: &str) -> String {
    let mut units: Vec<u16> = Vec::new();
    let mut rest = key;
    while let Some(c) = rest.chars().next() {
        let hex = |from: usize, to: usize| {
            rest.get(from..to)
                .and_then(|digits| u16::from_str_radix(digits, 16).ok())
        };
        let (unit, len) = match c {
            '\\' => (Some(u16::from(b'/')), 1),
            '%' if rest[1..].starts_with('U') => (hex(2, 6), 6),
            '%' => (hex(1, 3), 3),
            _ => (None, 0),
        };
        if let Some(unit) = unit {
            units.push(unit);
            rest = &rest[len..];
        } else {
            units.extend(c.encode_utf16(&mut [0; 2]).iter());
            rest = &rest[c.len_utf8()..];
        }
    }
    String::from_utf16_lossy(&units)
}

/// Splits a value at unquoted commas and undoes quotes and backslash escapes.
fn parse_value(raw: &str) -> Vec<String> {
    let mut items = vec![];
    let mut item = String::new();
    // Unquoted spaces around an item do not count, quoted ones do.
    let mut keep = 0;
    let mut quoted = false;
    let mut chars = raw.trim().chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                keep = item.len();
            }
            ',' if !quoted => {
                item.truncate(keep.max(item.trim_end().len()));
                items.push(std::mem::take(&mut item));
                keep = 0;
            }
            ' ' | '\t' if !quoted && item.is_empty() && keep == 0 => {}
            '\\' => {
                match chars.next() {
                    Some('n') => item.push('\n'),
                    Some('r') => item.push('\r'),
                    Some('t') => item.push('\t'),
                    Some('a') => item.push('\x07'),
                    Some('b') => item.push('\x08'),
                    Some('f') => item.push('\x0c'),
                    Some('v') => item.push('\x0b'),
                    Some('0') => item.push('\0'),
                    Some('x') => {
                        let mut code = 0;
                        while let Some(digit) = chars.peek().and_then(|c| c.to_digit(16)) {
                            code = (code << 4 | digit) & 0xffff;
                            chars.next();
                        }
                        item.push(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER));
                    }
                    Some(other) => item.push(other),
                    None => {}
                }
                keep = item.len();
            }
            _ => item.push(c),
        }
    }
    item.truncate(keep.max(item.trim_end().len()));
    items.push(item);
    for item in &mut items {
        // A leading '@' marks a typed value; a plain string doubles it.
        if item.starts_with("@@") {
            item.remove(0);
        } else if item == "@Invalid()" {
            item.clear();
        }
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    const REAL: &str = r#"[app]
defaultInstance=6f1c
launchOnLogin=true

[auth]
2f80e11f53ee7ee952f75ed07f0b523bfdd849bc\username=alice

[instances]
6f1c\name="NAS, upstairs"
6f1c\url=https://nas.example:8443/gui/
default\name=Default
default\url=http://127.0.0.1:8888/gui/
order=default, 6f1c

[updates]
lastCheck=@DateTime(\0\0\0\x10\0\0\0\0\0\0%\x8e\xdb\x5!\x91\xa6\x1)

[webui]
theme=catppuccin-mocha
"#;

    #[test]
    fn reads_a_real_file() {
        let s = Settings::parse(REAL);
        let ids: Vec<_> = s.instances().into_iter().map(|i| i.id).collect();
        assert_eq!(ids, ["default", "6f1c"]);
        assert_eq!(
            s.default_instance(),
            Instance {
                id: "6f1c".into(),
                name: "NAS, upstairs".into(),
                url: "https://nas.example:8443/gui/".into(),
            }
        );
        assert_eq!(s.theme(), "catppuccin-mocha");
        assert_eq!(s.health_interval(), Duration::from_secs(10));
        let hash = "2f80e11f53ee7ee952f75ed07f0b523bfdd849bc";
        assert_eq!(s.string(&format!("auth/{hash}/username")), Some("alice"));
    }

    #[test]
    fn empty_and_legacy_files() {
        let s = Settings::parse("");
        assert_eq!(s.default_instance().url, DEFAULT_URL);
        assert_eq!(s.username("http://x/"), None);
        let s = Settings::parse("[webui]\nurl=http://old:1/gui/\n[auth]\nusername=bob\n");
        assert_eq!(s.default_instance().id, "default");
        assert_eq!(s.default_instance().url, "http://old:1/gui/");
        assert_eq!(s.username("http://old:1/gui/").as_deref(), Some("bob"));
    }

    #[test]
    fn unknown_default_falls_back_to_the_first() {
        let s = Settings::parse(
            "[app]\ndefaultInstance=gone\n[instances]\norder=a\na\\url=http://a/\n",
        );
        assert_eq!(s.default_instance().id, "a");
        assert_eq!(s.default_instance().name, "a");
    }

    #[test]
    fn values() {
        assert_eq!(parse_value("a, b"), ["a", "b"]);
        assert_eq!(parse_value(r#"" padded ", x "#), [" padded ", "x"]);
        assert_eq!(parse_value(r#""a \"b\" \\ c\n""#), ["a \"b\" \\ c\n"]);
        assert_eq!(parse_value(r"caf\xe9"), ["caf\u{e9}"]);
        assert_eq!(parse_value("@@home"), ["@home"]);
        assert_eq!(parse_value("@Invalid()"), [""]);
        assert_eq!(parse_value(""), [""]);
    }

    #[test]
    fn keys() {
        assert_eq!(unescape_key(r"a%20b\c"), "a b/c");
        assert_eq!(unescape_key("%U20AC%zz"), "\u{20ac}%zz");
        assert_eq!(unescape_key("é%"), "é%");
    }
}
