//! `SyncLens.conf`, in Qt's `QSettings` format. Versions before 0.4.0 used
//! `QSettings` itself, so the file works in both directions.

use std::collections::BTreeMap;
use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

const DEFAULT_URL: &str = "http://127.0.0.1:8888/gui/";
const DEFAULT_INTERVAL_MS: u64 = 10_000;

/// One Resilio Sync WebUI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Instance {
    pub id: String,
    pub name: String,
    pub url: String,
}

/// An open settings file. Changes are written at once, over whatever the file
/// holds by then, so another program's changes to other keys survive.
#[derive(Debug, Clone, Default)]
pub struct Settings {
    path: PathBuf,
    /// `group/key` to the value as the file spells it.
    values: BTreeMap<String, String>,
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
        let path = config_dir.join("SyncLens.conf");
        let values = read_ini(&path);
        Self { path, values }
    }

    /// Settings that are only read, from a file's text.
    pub fn parse(text: &str) -> Self {
        Self {
            path: PathBuf::new(),
            values: parse_ini(text),
        }
    }

    fn list(&self, key: &str) -> Vec<String> {
        self.values
            .get(key)
            .map(|raw| parse_value(raw))
            .unwrap_or_default()
    }

    fn string(&self, key: &str) -> Option<String> {
        self.list(key).into_iter().next()
    }

    fn bool(&self, key: &str, default: bool) -> bool {
        self.string(key)
            .map_or(default, |v| !matches!(v.as_str(), "" | "0" | "false"))
    }

    /// Two numbers in a typed value such as `@Size(1023 708)`.
    fn pair(&self, key: &str, kind: &str) -> Option<(i32, i32)> {
        let value = self.string(key)?;
        let inner = value.strip_prefix(kind)?.strip_prefix('(')?;
        let (a, b) = inner.strip_suffix(')')?.split_once(' ')?;
        Some((a.parse().ok()?, b.parse().ok()?))
    }

    fn edit(&mut self, change: impl FnOnce(&mut BTreeMap<String, String>)) {
        self.values = read_ini(&self.path);
        change(&mut self.values);
        if let Err(e) = write_file(&self.path, &format_ini(&self.values)) {
            eprintln!("SyncLens: cannot save {}: {e}", self.path.display());
        }
    }

    fn set(&mut self, key: &str, raw: String) {
        if self.values.get(key) != Some(&raw) {
            self.edit(|values| {
                values.insert(key.to_owned(), raw);
            });
        }
    }

    /// Never empty: a file from before instances existed describes one.
    pub fn instances(&self) -> Vec<Instance> {
        let order = self.list("instances/order");
        if order.iter().all(String::is_empty) {
            return vec![Instance {
                id: "default".to_owned(),
                name: "Default".to_owned(),
                url: self
                    .string("webui/url")
                    .unwrap_or_else(|| DEFAULT_URL.to_owned()),
            }];
        }
        order
            .into_iter()
            .map(|id| {
                let get = |field| self.string(&format!("instances/{id}/{field}"));
                Instance {
                    name: get("name").unwrap_or_else(|| id.clone()),
                    url: get("url").unwrap_or_else(|| DEFAULT_URL.to_owned()),
                    id,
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
            .position(|i| Some(&i.id) == chosen.as_ref())
            .unwrap_or(0);
        all.swap_remove(index)
    }

    pub fn set_default_instance(&mut self, id: &str) {
        // Outside the instances group, which set_instances rewrites.
        self.set("app/defaultInstance", format_value(id));
    }

    pub fn set_instances(&mut self, list: &[Instance]) {
        let old = self.list("instances/order");
        self.edit(|values| {
            for id in old {
                let prefix = format!("instances/{id}/");
                values.retain(|key, _| !key.starts_with(&prefix));
            }
            for instance in list {
                let key = |field| format!("instances/{}/{field}", instance.id);
                values.insert(key("name"), format_value(&instance.name));
                values.insert(key("url"), format_value(&instance.url));
            }
            let order: Vec<_> = list.iter().map(|i| format_value(&i.id)).collect();
            values.insert("instances/order".to_owned(), order.join(", "));
        });
    }

    /// Theme id; empty means Resilio's own colours.
    pub fn theme(&self) -> String {
        self.string("webui/theme").unwrap_or_default()
    }

    pub fn set_theme(&mut self, id: &str) {
        self.set("webui/theme", format_value(id));
    }

    pub fn start_minimized(&self) -> bool {
        self.bool("app/startMinimized", false)
    }

    pub fn set_start_minimized(&mut self, on: bool) {
        self.set("app/startMinimized", on.to_string());
    }

    /// Only a record: the autostart entry decides.
    pub fn set_launch_on_login(&mut self, on: bool) {
        self.set("app/launchOnLogin", on.to_string());
    }

    pub fn notifications(&self) -> bool {
        self.bool("notifications/enabled", true)
    }

    pub fn set_notifications(&mut self, on: bool) {
        self.set("notifications/enabled", on.to_string());
    }

    pub fn check_for_updates(&self) -> bool {
        self.bool("updates/check", true)
    }

    pub fn set_check_for_updates(&mut self, on: bool) {
        self.set("updates/check", on.to_string());
    }

    pub fn last_update_check(&self) -> Option<SystemTime> {
        parse_date_time(&self.string("updates/lastCheck")?)
    }

    pub fn set_last_update_check(&mut self, when: SystemTime) {
        self.set("updates/lastCheck", format_date_time(when));
    }

    /// Newest release already announced, so each is announced only once.
    pub fn last_notified_version(&self) -> Option<String> {
        self.string("updates/lastNotified")
    }

    pub fn set_last_notified_version(&mut self, version: &str) {
        self.set("updates/lastNotified", format_value(version));
    }

    pub fn window_size(&self, id: &str) -> (i32, i32) {
        self.pair(&format!("window/{id}/size"), "@Size")
            .unwrap_or((1024, 768))
    }

    pub fn window_position(&self, id: &str) -> (i32, i32) {
        self.pair(&format!("window/{id}/pos"), "@Point")
            .unwrap_or((100, 100))
    }

    pub fn set_window(&mut self, id: &str, (x, y): (i32, i32), (width, height): (i32, i32)) {
        self.set(&format!("window/{id}/pos"), format!("@Point({x} {y})"));
        self.set(
            &format!("window/{id}/size"),
            format!("@Size({width} {height})"),
        );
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
        [username_key(key), LEGACY_USERNAME.to_owned()]
            .iter()
            .find_map(|key| self.string(key).filter(|name| !name.is_empty()))
    }

    pub fn set_username(&mut self, key: &str, username: &str) {
        self.set(&username_key(key), format_value(username));
    }

    pub fn clear_username(&mut self, key: &str) {
        self.edit(|values| {
            values.remove(&username_key(key));
            values.remove(LEGACY_USERNAME);
        });
    }
}

/// From before there were several instances.
const LEGACY_USERNAME: &str = "auth/username";

/// Hashed because `QSettings` treats '/' in a key as a group separator.
fn username_key(login: &str) -> String {
    let hash: String = Sha1::digest(login)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("auth/{hash}/username")
}

fn read_ini(path: &Path) -> BTreeMap<String, String> {
    let bytes = fs::read(path).unwrap_or_default();
    parse_ini(&String::from_utf8_lossy(&bytes))
}

/// Replaces the file in one step, so a crash cannot leave half of it.
fn write_file(path: &Path, text: &str) -> io::Result<()> {
    // A symlinked settings file stays a symlink.
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mode = fs::metadata(&path).map_or(0o600, |m| m.permissions().mode());
    let new = path.with_extension(format!("conf.{}", std::process::id()));
    let result = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(mode)
        .open(&new)
        .and_then(|mut file| {
            file.write_all(text.as_bytes())?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&new, &path));
    if result.is_err() {
        let _ = fs::remove_file(&new);
    }
    result
}

/// `QSettings`' INI format, as `group/key` to the value's own spelling.
fn parse_ini(text: &str) -> BTreeMap<String, String> {
    let mut values = BTreeMap::new();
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
                value.trim().to_owned(),
            );
        }
    }
    values
}

fn format_ini(values: &BTreeMap<String, String>) -> String {
    let mut groups: BTreeMap<&str, Vec<(&str, &str)>> = BTreeMap::new();
    for (key, value) in values {
        let (group, key) = key.split_once('/').unwrap_or(("", key));
        groups.entry(group).or_default().push((key, value));
    }
    let mut out = String::new();
    for (group, entries) in groups {
        if !out.is_empty() {
            out.push('\n');
        }
        match group {
            "" => out.push_str("[General]\n"),
            "General" => out.push_str("[%General]\n"),
            _ => out.push_str(&format!("[{}]\n", escape_key(group))),
        }
        for (key, value) in entries {
            out.push_str(&format!("{}={value}\n", escape_key(key)));
        }
    }
    out
}

fn escape_key(key: &str) -> String {
    let mut out = String::new();
    for unit in key.encode_utf16() {
        match u8::try_from(unit) {
            Ok(b'/') => out.push('\\'),
            Ok(c) if c.is_ascii_alphanumeric() || b"_-.".contains(&c) => out.push(char::from(c)),
            Ok(c) => out.push_str(&format!("%{c:02X}")),
            Err(_) => out.push_str(&format!("%U{unit:04X}")),
        }
    }
    out
}

/// A string as `QSettings` writes it.
fn format_value(value: &str) -> String {
    let mut out = String::new();
    let mut quote = value.starts_with(' ') || value.ends_with(' ');
    // A leading '@' would mark a typed value.
    if value.starts_with('@') {
        out.push('@');
    }
    // After a numeric escape, a hex digit would be read as part of it.
    let mut after_escape = false;
    for c in value.chars() {
        let escape_digit = after_escape && c.is_ascii_hexdigit();
        after_escape = false;
        match c {
            '\\' | '"' => {
                out.push('\\');
                out.push(c);
            }
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < ' ' || escape_digit => {
                out.push_str(&format!("\\x{:x}", u32::from(c)));
                after_escape = true;
            }
            c => {
                quote |= matches!(c, ';' | ',' | '=');
                out.push(c);
            }
        }
    }
    if quote { format!("\"{out}\"") } else { out }
}

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// The Julian day of 1970-01-01.
const EPOCH_DAY: i64 = 2_440_588;

/// `@DateTime(...)` holds a serialized `QVariant`: type 16, not null, then the
/// Julian day, the milliseconds and 1 for UTC. One byte per character.
fn parse_date_time(value: &str) -> Option<SystemTime> {
    let inner = value.strip_prefix("@DateTime(")?.strip_suffix(')')?;
    let bytes: Vec<u8> = inner
        .chars()
        .map(|c| u8::try_from(u32::from(c)).ok())
        .collect::<Option<_>>()?;
    let day = i64::from_be_bytes(bytes.get(5..13)?.try_into().ok()?);
    let ms = u32::from_be_bytes(bytes.get(13..17)?.try_into().ok()?);
    let total = day
        .checked_sub(EPOCH_DAY)?
        .checked_mul(DAY_MS)?
        .checked_add(ms.into())?;
    UNIX_EPOCH.checked_add(Duration::from_millis(total.try_into().ok()?))
}

fn format_date_time(when: SystemTime) -> String {
    let since = when.duration_since(UNIX_EPOCH).unwrap_or_default();
    let total = i64::try_from(since.as_millis()).unwrap_or(0);
    let mut bytes = vec![0, 0, 0, 16, 0];
    bytes.extend((total / DAY_MS + EPOCH_DAY).to_be_bytes());
    bytes.extend(u32::try_from(total % DAY_MS).unwrap_or(0).to_be_bytes());
    bytes.push(1);
    let escaped: String = bytes.iter().map(|b| format!("\\x{b:x}")).collect();
    format!("@DateTime({escaped})")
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
                    Some(digit @ '0'..='7') => {
                        let mut code = u32::from(digit) - u32::from('0');
                        while let Some(digit) = chars.peek().and_then(|c| c.to_digit(8)) {
                            code = (code << 3 | digit) & 0xffff;
                            chars.next();
                        }
                        item.push(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER));
                    }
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
        assert_eq!(
            s.string(&format!("auth/{hash}/username")).as_deref(),
            Some("alice")
        );
        // 2026-12-28 23:54:12 UTC or so.
        let day = s
            .last_update_check()
            .unwrap()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs()
            / 86400;
        assert_eq!(day, 20815);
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

    fn temp_dir(name: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("synclens-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn values_survive_a_round_trip() {
        for value in [
            "plain",
            " padded ",
            "a, b; c=d",
            "\"q\" \\ x",
            "@home",
            "caf\u{e9} \u{1f600}",
            "\u{1}f\n\t",
            "",
        ] {
            assert_eq!(parse_value(&format_value(value)), [value], "{value:?}");
        }
        for key in ["a b", "6f,1", "ü€", "x_-.Y"] {
            assert_eq!(unescape_key(&escape_key(key)), key);
        }
    }

    #[test]
    fn dates_survive_a_round_trip() {
        let when = UNIX_EPOCH + Duration::from_millis(1_798_580_687_123);
        let raw = format_date_time(when);
        assert_eq!(parse_date_time(&parse_value(&raw)[0]), Some(when));
        assert_eq!(parse_date_time("@DateTime(x)"), None);
    }

    #[test]
    fn rewriting_keeps_every_other_key() {
        let before = parse_ini(REAL);
        assert_eq!(parse_ini(&format_ini(&before)), before);
    }

    #[test]
    fn changes_are_saved_over_the_current_file() {
        let dir = temp_dir("settings");
        let file = dir.join("SyncLens.conf");
        fs::write(&file, REAL).unwrap();
        let mut s = Settings::load(&dir);
        // Another program changes a key meanwhile.
        fs::write(&file, REAL.replace("catppuccin-mocha", "nord")).unwrap();
        let mut list = s.instances();
        list.remove(1);
        list[0].name = "One, two".into();
        s.set_instances(&list);
        s.set_start_minimized(true);
        s.set_launch_on_login(true);
        s.set_window("default", (5, -6), (700, 500));
        s.set_username("http://x/", "bob");
        let again = Settings::load(&dir);
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(again.theme(), "nord");
        assert_eq!(again.instances(), list);
        assert!(again.start_minimized() && again.notifications());
        assert_eq!(again.window_position("default"), (5, -6));
        assert_eq!(again.window_size("default"), (700, 500));
        assert_eq!(again.window_size("other"), (1024, 768));
        assert_eq!(again.username("http://x/").as_deref(), Some("bob"));
        assert_eq!(again.string("instances/6f1c/name"), None);
        assert!(again.last_update_check().is_some());
    }

    #[test]
    fn a_symlinked_file_stays_a_symlink() {
        let dir = temp_dir("symlink");
        fs::write(dir.join("real"), REAL).unwrap();
        std::os::unix::fs::symlink(dir.join("real"), dir.join("SyncLens.conf")).unwrap();
        Settings::load(&dir).set_theme("nord");
        let link = fs::symlink_metadata(dir.join("SyncLens.conf")).unwrap();
        let theme = Settings::load(&dir).theme();
        fs::remove_dir_all(&dir).unwrap();
        assert!(link.is_symlink());
        assert_eq!(theme, "nord");
    }
}
