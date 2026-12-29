//! Builds the script that themes the WebUI.
//!
//! Themes are JSON palettes (see `resources/theme/theme-engine.js`). Bundled
//! ones are compiled in; `themes/*.json` in the config folder adds to them or
//! replaces one with the same id, and `user.css` there applies on top.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fs, io, thread};

use inotify::{Inotify, WatchMask};
use serde::Serialize;
use serde_json::Value;

const ENGINE: &str = include_str!("../../../resources/theme/theme-engine.js");

macro_rules! bundled {
    ($($id:literal),* $(,)?) => {
        &[$(($id, include_str!(concat!("../../../resources/themes/", $id, ".json")))),*]
    };
}

const BUNDLED: &[(&str, &str)] = bundled![
    "catppuccin-frappe",
    "catppuccin-latte",
    "catppuccin-macchiato",
    "catppuccin-mocha",
    "dracula",
    "gruvbox-dark",
    "gruvbox-light",
    "nord",
    "rose-pine",
    "solarized-dark",
    "solarized-light",
    "tokyo-night",
];

/// A usable theme has at least two greys and one accent.
fn parse(json: &str) -> Result<Value, String> {
    let theme: Value = serde_json::from_str(json).map_err(|e| format!("not valid JSON: {e}"))?;
    let len = |key: &str| theme[key].as_array().map_or(0, Vec::len);
    if len("greys") < 2 || len("accents") < 1 {
        return Err("needs \"greys\" (2 or more) and \"accents\"".to_owned());
    }
    Ok(theme)
}

fn load(id: &str, config_dir: &Path) -> Option<Value> {
    // The id becomes a file name, so it must be only that.
    if id.is_empty() || id.contains(['/', '\\']) {
        return None;
    }
    let path = themes_dir(config_dir).join(format!("{id}.json"));
    let (source, json) = match fs::read_to_string(&path) {
        Ok(json) => (path.display().to_string(), json),
        Err(_) => {
            let (_, json) = BUNDLED.iter().find(|(name, _)| *name == id)?;
            (id.to_owned(), (*json).to_owned())
        }
    };
    parse(&json)
        .inspect_err(|e| eprintln!("SyncLens: theme {source}: {e}"))
        .ok()
}

/// A theme to choose from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ThemeInfo {
    pub id: String,
    pub name: String,
    /// From the config folder rather than bundled.
    pub user: bool,
}

pub fn themes_dir(config_dir: &Path) -> PathBuf {
    config_dir.join("themes")
}

/// Every usable theme, by name.
pub fn available(config_dir: &Path) -> Vec<ThemeInfo> {
    let mut user = BTreeMap::new();
    for entry in fs::read_dir(themes_dir(config_dir))
        .into_iter()
        .flatten()
        .flatten()
    {
        let path = entry.path();
        if path.extension().is_some_and(|e| e == "json")
            && let Some(id) = path.file_stem().and_then(|s| s.to_str())
        {
            user.insert(id.to_owned(), true);
        }
    }
    for (id, _) in BUNDLED {
        user.entry((*id).to_owned()).or_insert(false);
    }
    let mut themes: Vec<_> = user
        .into_iter()
        .filter_map(|(id, user)| {
            let theme = load(&id, config_dir)?;
            let name = theme["name"].as_str().unwrap_or(&id).to_owned();
            Some(ThemeInfo { id, name, user })
        })
        .collect();
    themes.sort_by_key(|theme| theme.name.to_lowercase());
    themes
}

/// Calls `changed` from a background thread after files in the config folder
/// or its themes folder change.
pub fn watch(config_dir: &Path, changed: impl Fn() + Send + 'static) -> io::Result<()> {
    let mask = WatchMask::CLOSE_WRITE | WatchMask::CREATE | WatchMask::DELETE | WatchMask::MOVE;
    let mut inotify = Inotify::init()?;
    // Folders, not files: editors often replace a file rather than write it.
    inotify.watches().add(config_dir, mask)?;
    let themes = themes_dir(config_dir);
    let _ = inotify.watches().add(&themes, mask);
    thread::spawn(move || {
        let mut buffer = [0; 4096];
        while inotify.read_events_blocking(&mut buffer).is_ok() {
            // A save often arrives as several events: react once.
            thread::sleep(Duration::from_millis(300));
            while inotify
                .read_events(&mut buffer)
                .is_ok_and(|mut e| e.next().is_some())
            {}
            // The themes folder may be new. Adding it again changes nothing.
            let _ = inotify.watches().add(&themes, mask);
            changed();
        }
    });
    Ok(())
}

/// The script for a theme id; an empty or unusable one means Resilio's own
/// colours. Safe to run at any time: it also undoes an earlier theme.
pub fn script(id: &str, config_dir: &Path) -> String {
    let theme = load(id, config_dir).unwrap_or(Value::Null);
    let css = fs::read_to_string(config_dir.join("user.css")).unwrap_or_default();
    // As a JSON string, user.css cannot break out of the script.
    let css = Value::String(css);
    format!("{ENGINE}\nwindow.__synclensTheme.apply({theme},{css});\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(id: &str, dir: &Path) -> String {
        script(id, dir).lines().last().unwrap().to_owned()
    }

    #[test]
    fn every_bundled_theme_is_usable_and_listed() {
        for (id, json) in BUNDLED {
            assert!(parse(json).is_ok(), "{id}");
        }
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resources/themes");
        assert_eq!(fs::read_dir(dir).unwrap().count(), BUNDLED.len());
    }

    #[test]
    fn no_theme_or_an_unknown_one() {
        let none = Path::new("/nonexistent");
        for id in ["", "missing", "../themes/nord"] {
            assert_eq!(call(id, none), "window.__synclensTheme.apply(null,\"\");");
        }
    }

    #[test]
    fn user_files_win() {
        let dir = std::env::temp_dir().join(format!("synclens-theme-{}", std::process::id()));
        fs::create_dir_all(dir.join("themes")).unwrap();
        fs::write(
            dir.join("themes/nord.json"),
            r##"{"name":"Mine","greys":["#000","#fff"],"accents":["#f00"]}"##,
        )
        .unwrap();
        fs::write(dir.join("themes/dracula.json"), "{}").unwrap();
        fs::write(
            dir.join("user.css"),
            "a::after { content: \"</script>\n\" }",
        )
        .unwrap();
        let nord = call("nord", &dir);
        let broken = call("dracula", &dir);
        fs::remove_dir_all(&dir).unwrap();
        assert!(nord.contains("\"Mine\"") && nord.contains(r#"\"</script>\n\""#));
        // A broken user theme does not fall back to the bundled one.
        assert!(broken.starts_with("window.__synclensTheme.apply(null,"));
    }

    #[test]
    fn lists_and_watches() {
        let dir = std::env::temp_dir().join(format!("synclens-watch-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        watch(&dir, move || tx.send(()).unwrap()).unwrap();
        fs::create_dir(dir.join("themes")).unwrap();
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let mine = r##"{"name":"A mine","greys":["#000","#fff"],"accents":["#f00"]}"##;
        fs::write(dir.join("themes/mine.json"), mine).unwrap();
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        fs::write(dir.join("themes/broken.json"), "{").unwrap();
        let themes = available(&dir);
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(themes.len(), BUNDLED.len() + 1);
        assert_eq!(themes[0].id, "mine");
        assert!(themes[0].user && !themes[1].user);
    }
}
