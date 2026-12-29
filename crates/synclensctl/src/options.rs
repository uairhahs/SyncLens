//! The command line.

use std::collections::HashMap;

struct Spec {
    short: Option<char>,
    name: &'static str,
    /// The value's name in the help; "" for a switch.
    value: &'static str,
    help: &'static str,
}

const fn switch(name: &'static str, help: &'static str) -> Spec {
    option(name, "", help)
}

const fn option(name: &'static str, value: &'static str, help: &'static str) -> Spec {
    Spec {
        short: None,
        name,
        value,
        help,
    }
}

const fn short(short: char, spec: Spec) -> Spec {
    Spec {
        short: Some(short),
        ..spec
    }
}

const OPTIONS: &[Spec] = &[
    short('h', switch("help", "Show this help.")),
    short('v', switch("version", "Show the version.")),
    // Where and how.
    short(
        'i',
        option(
            "instance",
            "name",
            "SyncLens instance, by name or id (default: SyncLens's default).",
        ),
    ),
    short(
        'u',
        option(
            "url",
            "url",
            "WebUI URL, instead of a saved instance's (with --instance, keeps its login on the same host).",
        ),
    ),
    option("user", "name", "WebUI username."),
    option(
        "password-file",
        "path",
        "Read the WebUI password from this file (- for standard input).",
    ),
    switch("json", "Print the reply as JSON instead of a table."),
    switch(
        "show-secrets",
        "Do not hide keys, links and passwords in replies.",
    ),
    short('y', switch("yes", "Do not ask for confirmation.")),
    // Folders.
    option(
        "days",
        "n",
        "stale: days without a peer before it counts (default 30).",
    ),
    option(
        "root",
        "dir",
        "stale: also list directories under this server path that are not synced.",
    ),
    switch(
        "delete-files",
        "remove: also delete the folder's files on this device.",
    ),
    switch(
        "all-devices",
        "remove, files --unselect: act on every device (deletes the files there).",
    ),
    option(
        "key",
        "key",
        "add: join the folder with this key (- reads it from standard input).",
    ),
    option(
        "link",
        "link",
        "add: join the folder from this share link (- reads standard input).",
    ),
    switch(
        "selective",
        "add, connect: selective sync (placeholders for unselected files).",
    ),
    switch(
        "force",
        "add, connect, move: go ahead despite a warning; shutdown: do not wait.",
    ),
    switch(
        "clear",
        "selective: make unselected files placeholders; hosts: remove all.",
    ),
    switch("select", "files: download PATH."),
    switch("unselect", "files: make PATH a placeholder."),
    option("permissions", "level", "link: ro (default), rw or owner."),
    option(
        "expires",
        "days",
        "link: days until it expires (default never).",
    ),
    option(
        "uses",
        "n",
        "link: uses before it expires (default unlimited).",
    ),
    switch("approve", "link: approve each device that uses it."),
    option(
        "check",
        "link",
        "link: describe this share link instead of making one.",
    ),
    option("remove", "peerid", "peers: forget this peer."),
    switch("ignore", "warnings: dismiss warning ID."),
    option(
        "path",
        "path",
        "warnings --ignore: the invalidated file to keep.",
    ),
    option("fix", "path", "warnings: re-sync this invalidated file."),
    switch("recheck", "warnings: check locked files again."),
    option(
        "folders",
        "dir",
        "paths: where folders added from links go.",
    ),
    option("files", "dir", "paths: where received files go."),
    // Device.
    switch("reset", "stats: reset this session's counters."),
    option("minutes", "n", "chart: how far back (default 10)."),
    option("limit", "n", "history: how many events (default 20)."),
    option("folder", "folder", "history: only this folder's events."),
    switch("follow", "events: keep waiting for more."),
    option("delete", "id", "notifications: dismiss this one."),
    switch("install", "update: install it now."),
    switch("enable", "scheduler: turn the schedule on."),
    switch("disable", "scheduler: turn the schedule off."),
    option("rules", "json", "scheduler: the rules, as a JSON array."),
    option(
        "rename",
        "peerid",
        "devices: rename the device with this peer id to NAME.",
    ),
    switch(
        "device-link",
        "identity: create a link that adds a device to this identity.",
    ),
    switch("refresh", "license: check the licence with Resilio again."),
    switch("all", "api: also list the WebUI's own bookkeeping actions."),
];

#[derive(Default)]
pub struct Options(HashMap<&'static str, String>);

impl Options {
    pub fn has(&self, name: &str) -> bool {
        debug_assert!(OPTIONS.iter().any(|o| o.name == name), "{name}");
        self.0.contains_key(name)
    }

    /// The option's value, or "" when it was not given.
    pub fn get(&self, name: &str) -> &str {
        debug_assert!(OPTIONS.iter().any(|o| o.name == name), "{name}");
        self.0.get(name).map(String::as_str).unwrap_or_default()
    }
}

/// Options may stand anywhere; "--" ends them.
pub fn parse(args: impl IntoIterator<Item = String>) -> Result<(Options, Vec<String>), String> {
    let mut args = args.into_iter();
    let mut options = Options::default();
    let mut rest = Vec::new();
    while let Some(arg) = args.next() {
        if arg == "--" {
            rest.extend(args);
            break;
        }
        if let Some(long) = arg.strip_prefix("--") {
            let (name, value) = match long.split_once('=') {
                Some((name, value)) => (name, Some(value.to_owned())),
                None => (long, None),
            };
            let spec = OPTIONS
                .iter()
                .find(|o| o.name == name)
                .ok_or_else(|| format!("unknown option --{name} (see --help)"))?;
            let value = match (spec.value.is_empty(), value) {
                (true, Some(_)) => return Err(format!("--{name} takes no value")),
                (true, None) => String::new(),
                (false, Some(value)) => value,
                (false, None) => args
                    .next()
                    .ok_or_else(|| format!("--{name} needs a value"))?,
            };
            options.0.insert(spec.name, value);
        } else if arg.len() > 1 && arg.starts_with('-') {
            // Switches may share a dash, and a value may follow its letter.
            let mut letters = arg[1..].chars();
            while let Some(letter) = letters.next() {
                let spec = OPTIONS
                    .iter()
                    .find(|o| o.short == Some(letter))
                    .ok_or_else(|| format!("unknown option -{letter} (see --help)"))?;
                let mut value = String::new();
                if !spec.value.is_empty() {
                    let attached = letters.as_str();
                    value = if attached.is_empty() {
                        args.next()
                            .ok_or_else(|| format!("-{letter} needs a value"))?
                    } else {
                        attached.strip_prefix('=').unwrap_or(attached).to_owned()
                    };
                    letters = "".chars();
                }
                options.0.insert(spec.name, value);
            }
        } else {
            rest.push(arg);
        }
    }
    Ok((options, rest))
}

pub fn help() -> String {
    let mut text = "Options:\n".to_owned();
    for option in OPTIONS {
        let mut head = option.short.map(|c| format!("-{c}, ")).unwrap_or_default();
        head += "--";
        head += option.name;
        if !option.value.is_empty() {
            head += &format!(" <{}>", option.value);
        }
        text += &format!("  {head:<24} {}\n", option.help);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(args: &[&str]) -> Result<(Options, Vec<String>), String> {
        parse(args.iter().map(|&a| a.to_owned()))
    }

    #[test]
    fn options_and_arguments_mix() {
        let args = ["remove", "-yi", "Home", "--all-devices", "A b", "--key=-"];
        let (o, rest) = run(&args).unwrap();
        assert_eq!(rest, ["remove", "A b"]);
        assert!(o.has("yes") && o.has("all-devices") && !o.has("json"));
        assert_eq!(
            (o.get("instance"), o.get("key"), o.get("url")),
            ("Home", "-", "")
        );
        let (o, rest) = run(&["-uhttp://x", "--", "--json", "-"]).unwrap();
        assert_eq!((o.get("url"), rest.len()), ("http://x", 2));
    }

    #[test]
    fn mistakes() {
        for args in [&["--nope"][..], &["-z"], &["--url"], &["--json=1"], &["-i"]] {
            assert!(run(args).is_err(), "{args:?}");
        }
    }
}
