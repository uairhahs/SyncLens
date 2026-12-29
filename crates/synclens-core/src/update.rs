//! Finds newer releases on GitHub and installs them with the release's own
//! `install.sh`, for copies that script installed.

use std::fs::{self, DirBuilder};
use std::io::{self, BufRead, BufReader};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use serde::Deserialize;

use crate::autostart::find_on_path;
use crate::http::agent;
use crate::single::runtime_dir;

const LATEST: &str = "https://api.github.com/repos/uairhahs/SyncLens/releases/latest";
const DOWNLOAD: &str = "https://github.com/uairhahs/SyncLens/releases/download";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// Without the leading "v".
    pub version: String,
    pub url: String,
}

fn get(url: &str, timeout: u64, accept: &str) -> Result<String, String> {
    let agent_name = concat!("SyncLens/", env!("CARGO_PKG_VERSION"));
    let mut response = agent(Duration::from_secs(timeout))
        .get(url)
        .header("User-Agent", agent_name)
        .header("Accept", accept)
        .call()
        .map_err(|e| e.to_string())?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("the server answered {status}"));
    }
    response
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())
}

/// The latest release if it is newer than `current`.
pub fn check(current: &str) -> Result<Option<Release>, String> {
    let json = get(LATEST, 15, "application/vnd.github+json")?;
    newer(&json, current)
}

fn newer(json: &str, current: &str) -> Result<Option<Release>, String> {
    #[derive(Deserialize)]
    struct Reply {
        #[serde(default)]
        tag_name: String,
        #[serde(default)]
        html_url: String,
    }
    let none = || "GitHub returned no release version.".to_owned();
    let reply: Reply = serde_json::from_str(json).map_err(|_| none())?;
    let version = reply.tag_name.strip_prefix('v').unwrap_or(&reply.tag_name);
    let latest = parse_version(version).ok_or_else(none)?;
    Ok((Some(latest) > parse_version(current)).then(|| Release {
        version: version.to_owned(),
        url: reply.html_url,
    }))
}

/// The numbers a version starts with.
fn parse_version(version: &str) -> Option<Vec<u32>> {
    let end = version
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(version.len());
    let numbers = version[..end].trim_end_matches('.').split('.');
    numbers.map(|n| n.parse().ok()).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The Arch package; installing asks for a password through polkit.
    Arch,
    /// The per-user install in `~/.local`.
    User,
}

#[derive(Debug, Clone)]
pub struct Installer {
    /// `Err` says why this copy cannot update itself.
    pub kind: Result<Kind, String>,
    /// Read at startup: once replaced, `/proc/self/exe` names a deleted file.
    exe: PathBuf,
    id: String,
}

impl Installer {
    pub fn detect(id: &str, data_home: &Path) -> Self {
        let exe = std::env::current_exe().unwrap_or_default();
        // The per-user install records every file it put down.
        let list = data_home.join("synclens/installed-files");
        let installed = fs::read_to_string(list).unwrap_or_default();
        let kind = kind_of(&exe, id, &installed, |program| {
            find_on_path(program).is_some()
        });
        Self {
            kind,
            exe,
            id: id.to_owned(),
        }
    }

    /// Runs the release's installer and passes on what it prints. Blocks.
    /// `Err` holds a summary on its first line, then the log.
    pub fn install(&self, version: &str, mut output: impl FnMut(&str)) -> Result<(), String> {
        let kind = self.kind.clone()?;
        output(&format!("Downloading the installer for v{version}"));
        let script = get(&format!("{DOWNLOAD}/v{version}/install.sh"), 30, "*/*")
            .map_err(|e| format!("Could not download the installer: {e}"))?;
        // Installers from before 0.3.0 ask on a terminal the app lacks.
        if !script.starts_with("#!") || !script.contains("ASSUME_YES") {
            return Err(format!(
                "The {version} release has no installer SyncLens can run. \
                 Update from a terminal instead."
            ));
        }
        let save = |e: io::Error| format!("Could not save the installer: {e}");
        let dir = runtime_dir()
            .map_err(save)?
            .join(format!("{}-update", self.id));
        let _ = fs::remove_dir_all(&dir);
        DirBuilder::new().mode(0o700).create(&dir).map_err(save)?;
        let path = dir.join("install.sh");
        let result = fs::write(&path, script)
            .map_err(save)
            .and_then(|()| run_script(&path, version, kind, output));
        let _ = fs::remove_dir_all(&dir);
        result
    }

    /// Starts the installed binary once this process has gone. The caller
    /// then quits, unless systemd restarts it.
    pub fn restart(&self) -> io::Result<()> {
        let service = format!("{}.service", self.id);
        let systemctl = |args: &[&str]| Command::new("systemctl").arg("--user").args(args).output();
        let pid = std::process::id().to_string();
        // Running as the user service: let systemd do it.
        if systemctl(&["show", "-p", "MainPID", "--value", &service])
            .is_ok_and(|out| String::from_utf8_lossy(&out.stdout).trim() == pid)
        {
            systemctl(&["daemon-reload"])?;
            systemctl(&["restart", "--no-block", &service])?;
            return Ok(());
        }
        // Otherwise wait, or the new copy finds this one and hands over to it.
        Command::new("/bin/sh")
            .args([
                "-c",
                "while kill -0 \"$1\" 2>/dev/null; do sleep 0.2; done; exec \"$2\"",
                "sh",
                &pid,
            ])
            .arg(&self.exe)
            .stdin(Stdio::null())
            .process_group(0)
            .spawn()
            .map(drop)
    }
}

fn kind_of(
    exe: &Path,
    id: &str,
    installed_files: &str,
    has: impl Fn(&str) -> bool,
) -> Result<Kind, String> {
    let is_exe = |line: &str| fs::canonicalize(line.trim()).is_ok_and(|path| path == exe);
    let kind = if exe.starts_with("/nix/store") {
        return Err("This copy was installed with Nix; update it through Nix.".to_owned());
    } else if installed_files.lines().any(is_exe) {
        Kind::User
    } else if exe == Path::new("/usr/bin").join(id) && has("pacman") {
        if !has("pkexec") {
            return Err(
                "Updating the Arch package from SyncLens needs pkexec (polkit).".to_owned(),
            );
        }
        Kind::Arch
    } else {
        return Err("This copy was not installed by the install script.".to_owned());
    };
    if !has("bash") {
        return Err("Updating needs bash.".to_owned());
    }
    Ok(kind)
}

fn run_script(
    script: &Path,
    version: &str,
    kind: Kind,
    mut output: impl FnMut(&str),
) -> Result<(), String> {
    let failed = |e: io::Error| format!("Could not start the installer: {e}");
    let (reader, writer) = io::pipe().map_err(failed)?;
    let mut command = Command::new("bash");
    command
        .arg(script)
        .args(["--version", &format!("v{version}"), "--yes", "--no-restart"])
        // No terminal, so the script uses pkexec rather than sudo.
        .stdin(Stdio::null())
        .stdout(writer.try_clone().map_err(failed)?)
        .stderr(writer);
    if kind == Kind::User {
        command.arg("--user");
    }
    let mut child = command.spawn().map_err(failed)?;
    // It holds the pipe's other end, which must close when the child does.
    drop(command);

    let mut log = String::new();
    for line in BufReader::new(reader).split(b'\n').map_while(Result::ok) {
        let line = String::from_utf8_lossy(&line).into_owned();
        log += &line;
        log.push('\n');
        // curl's progress bar redraws with carriage returns; skip it.
        let shown = line.rsplit('\r').next().unwrap_or_default().trim();
        if !shown.is_empty() && !shown.starts_with('#') {
            output(shown);
        }
    }
    let status = child.wait().map_err(failed)?;
    if status.success() {
        return Ok(());
    }
    let code = status
        .code()
        .map_or("a signal".to_owned(), |c| format!("exit code {c}"));
    Err(format!("The installer failed ({code}).\n\n{}", log.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        let json = r#"{"tag_name":"v0.10.0","html_url":"https://x/"}"#;
        let release = newer(json, "0.9.9").unwrap().unwrap();
        assert_eq!(release.version, "0.10.0");
        assert_eq!(newer(json, "0.10.0"), Ok(None));
        assert_eq!(newer(json, "1.0"), Ok(None));
        assert!(newer("{}", "1.0").is_err() && newer("<html>", "1.0").is_err());
        assert_eq!(parse_version("1.2.3-rc1"), Some(vec![1, 2, 3]));
    }

    #[test]
    fn install_kinds() {
        let exe = std::env::current_exe().unwrap();
        let all = |_: &str| true;
        assert_eq!(
            kind_of(&exe, "t", &format!("/x\n{}\n", exe.display()), all),
            Ok(Kind::User)
        );
        assert_eq!(
            kind_of(Path::new("/usr/bin/t"), "t", "", all),
            Ok(Kind::Arch)
        );
        let reason =
            |exe: &str, has: fn(&str) -> bool| kind_of(Path::new(exe), "t", "", has).unwrap_err();
        assert!(reason("/nix/store/x/bin/t", |_| true).contains("Nix"));
        assert!(reason("/usr/bin/t", |p| p != "pkexec").contains("pkexec"));
        assert!(reason("/opt/t", |_| true).contains("install script"));
    }

    #[test]
    fn script_output_and_failure() {
        let path = std::env::temp_dir().join(format!("synclens-script-{}", std::process::id()));
        fs::write(
            &path,
            "printf '##\\r## 50%%\\rdone\\n'; echo \"$@\" >&2; exit ${CODE:-3}",
        )
        .unwrap();
        let mut lines = vec![];
        let result = run_script(&path, "9.9", Kind::User, |line| lines.push(line.to_owned()));
        fs::remove_file(&path).unwrap();
        assert_eq!(lines, ["done", "--version v9.9 --yes --no-restart --user"]);
        assert!(
            result
                .unwrap_err()
                .starts_with("The installer failed (exit code 3).\n\n")
        );
    }
}
