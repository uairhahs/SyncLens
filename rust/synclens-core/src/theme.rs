//! Builds the script that themes the WebUI.
//!
//! Themes are JSON palettes (see `resources/theme/theme-engine.js`). Bundled
//! ones are compiled in; `themes/*.json` in the config folder adds to them or
//! replaces one with the same id, and `user.css` there applies on top.

use std::fs;
use std::path::Path;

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
    let path = config_dir.join("themes").join(format!("{id}.json"));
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
}
