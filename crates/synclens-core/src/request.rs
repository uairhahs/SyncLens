//! The command line: file manager actions (`resources/fm`) start the app with
//! one of these.

use std::ffi::OsString;
use std::path::PathBuf;

/// An action the file manager asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRequest {
    pub action: String,
    pub path: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Help,
    Version,
    Run(Option<FileRequest>),
}

const ACTIONS: [(&str, &str); 6] = [
    (
        "share",
        "Open Resilio's share dialog for the synced folder holding <path>.",
    ),
    ("show", "Show the synced folder holding <path>."),
    ("add", "Start adding <path> to Resilio Sync."),
    // In a selective sync folder, as in Resilio's own file browser:
    ("sync", "Sync <path> to this device."),
    (
        "remove-local",
        "Remove <path> from this device; other devices keep it.",
    ),
    ("remove-all", "Remove <path> from all devices (asks first)."),
];

pub fn is_action(name: &str) -> bool {
    ACTIONS.iter().any(|(action, _)| *action == name)
}

/// Reads the arguments after the program's name. Unknown ones are ignored,
/// since Chromium's switches also arrive here.
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Command {
    let mut args = args.into_iter().map(|a| a.to_string_lossy().into_owned());
    let mut request = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => return Command::Help,
            "-v" | "--version" => return Command::Version,
            _ => {}
        }
        let Some(option) = arg.strip_prefix("--") else {
            continue;
        };
        let (name, value) = match option.split_once('=') {
            Some((name, value)) => (name, Some(value.to_owned())),
            None => (option, None),
        };
        if is_action(name)
            && let Some(path) = value.or_else(|| args.next())
        {
            // Absolute here: a running copy has another working directory.
            let path = std::path::absolute(&path).unwrap_or_else(|_| PathBuf::from(&path));
            request.get_or_insert(FileRequest {
                action: name.to_owned(),
                path: path.to_string_lossy().into_owned(),
            });
        }
    }
    Command::Run(request)
}

pub fn help(program: &str) -> String {
    let mut text = format!(
        "Usage: {program} [options]\nDesktop app for the Resilio Sync WebUI.\n\nOptions:\n  \
         {:<24}Show this help.\n  {:<24}Show the version.\n",
        "-h, --help", "-v, --version"
    );
    for (action, what) in ACTIONS {
        text += &format!("  {:<24}{what}\n", format!("--{action} <path>"));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(args: &[&str]) -> Command {
        parse(args.iter().map(OsString::from))
    }

    fn file(action: &str, path: &str) -> Command {
        Command::Run(Some(FileRequest {
            action: action.into(),
            path: path.into(),
        }))
    }

    #[test]
    fn arguments() {
        assert_eq!(run(&[]), Command::Run(None));
        assert_eq!(run(&["--disable-gpu", "x"]), Command::Run(None));
        assert_eq!(run(&["--share", "/a b"]), file("share", "/a b"));
        assert_eq!(run(&["--remove-all=/x=y"]), file("remove-all", "/x=y"));
        assert_eq!(run(&["--share"]), Command::Run(None));
        assert_eq!(run(&["--help"]), Command::Help);
        assert_eq!(run(&["--version"]), Command::Version);
        let here = std::env::current_dir().unwrap();
        assert_eq!(
            run(&["--add", "rel"]),
            file("add", here.join("rel").to_str().unwrap())
        );
        assert!(help("x").contains("--remove-local <path>"));
    }
}
