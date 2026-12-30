//! The XDG autostart entry behind "Launch on login".

use std::path::{Path, PathBuf};
use std::{env, fs, io};

fn entry_path(config_home: &Path, id: &str) -> PathBuf {
    config_home.join("autostart").join(format!("{id}.desktop"))
}

/// Normally the running binary's full path, since the session's PATH may not
/// include where it is. Under Nix that names one version, so login would keep
/// starting the old one after an update: use the name on PATH there.
fn command(id: &str) -> String {
    let store = |path: &Path| path.starts_with("/nix/store");
    let exe = env::current_exe().unwrap_or_else(|_| PathBuf::from(id));
    let path = if store(&exe) {
        find_on_path(id)
            .filter(|path| !store(path))
            .unwrap_or_else(|| PathBuf::from(id))
    } else {
        exe
    };
    let path = path.display().to_string();
    if path.contains(|c: char| c.is_whitespace() || "\"'\\$`&()*;<>?|~#".contains(c)) {
        let quoted: String = path
            .chars()
            .flat_map(|c| {
                let escape = matches!(c, '"' | '\\' | '$' | '`').then_some('\\');
                escape.into_iter().chain([c])
            })
            .collect();
        // The desktop file's own string escapes apply on top.
        return format!("\"{}\"", quoted.replace('\\', "\\\\")).replace('%', "%%");
    }
    path.replace('%', "%%")
}

pub fn find_on_path(program: &str) -> Option<PathBuf> {
    env::split_paths(&env::var_os("PATH")?)
        .map(|dir| dir.join(program))
        .find(|path| path.is_file())
}

fn entry(id: &str) -> String {
    format!(
        "[Desktop Entry]\nName=SyncLens\nComment=Unofficial Qt wrapper for the Resilio Sync WebUI\n\
         Exec={}\nIcon=synclens\nType=Application\nCategories=Network;FileTransfer;\n\
         StartupNotify=false\nX-GNOME-Autostart-enabled=true\n",
        command(id)
    )
}

pub fn enabled(config_home: &Path, id: &str) -> bool {
    entry_path(config_home, id).is_file()
}

pub fn set(config_home: &Path, id: &str, on: bool) -> io::Result<()> {
    let path = entry_path(config_home, id);
    if on {
        fs::create_dir_all(config_home.join("autostart"))?;
        fs::write(path, entry(id))
    } else if path.exists() {
        fs::remove_file(path)
    } else {
        Ok(())
    }
}

/// Repairs an entry whose command is out of date. One the user removed stays
/// removed.
pub fn refresh(config_home: &Path, id: &str) -> io::Result<()> {
    let Ok(text) = fs::read_to_string(entry_path(config_home, id)) else {
        return Ok(());
    };
    let want = format!("Exec={}", command(id));
    if text.lines().any(|line| line == want) {
        return Ok(());
    }
    set(config_home, id, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_repairs_and_removes() {
        let dir = env::temp_dir().join(format!("synclens-autostart-{}", std::process::id()));
        assert!(!enabled(&dir, "t"));
        refresh(&dir, "t").unwrap();
        assert!(!enabled(&dir, "t"));
        set(&dir, "t", true).unwrap();
        let path = entry_path(&dir, "t");
        let good = fs::read_to_string(&path).unwrap();
        assert!(good.contains(&format!(
            "\nExec={}\n",
            env::current_exe().unwrap().display()
        )));
        fs::write(&path, good.replace("Exec=/", "Exec=/old/")).unwrap();
        refresh(&dir, "t").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), good);
        set(&dir, "t", false).unwrap();
        assert!(!enabled(&dir, "t"));
        fs::remove_dir_all(&dir).unwrap();
    }
}
