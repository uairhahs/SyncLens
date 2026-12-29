//! Folder commands: list, inspect, change and share sync folders.

use std::path::{Component, Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::api::{Ctx, key_value, secret};
use crate::jobs::local_path;
use crate::output::{
    self, cell, either, flag, human_size, integer, list, now, number, object, parse_bool, table,
    text, when,
};
use crate::{Command, Done};

const fn command(
    name: &'static str,
    usage: &'static str,
    summary: &'static str,
    run: fn(&mut Ctx) -> Done,
) -> Command {
    Command {
        name,
        group: "Folders",
        usage,
        summary,
        run,
    }
}

pub const COMMANDS: &[Command] = &[
    command(
        "folders",
        "",
        "list folders with state, peers, size and archive",
        folders,
    ),
    command("folder", "FOLDER", "everything about one folder", folder),
    command(
        "peers",
        "FOLDER [--remove PEER]",
        "a folder's peers and when each was last seen",
        peers,
    ),
    command(
        "stale",
        "[--days N] [--root DIR]",
        "quiet peers and folders, folders in error, unsynced dirs",
        stale,
    ),
    command(
        "prefs",
        "FOLDER [KEY=VALUE...]",
        "show or change preferences (archive=off, paused=on, ...)",
        prefs,
    ),
    command(
        "pause",
        "[FOLDER]",
        "pause one folder, or all syncing",
        |c| pause_or_resume(c, true),
    ),
    command(
        "resume",
        "[FOLDER]",
        "resume one folder, or all syncing",
        |c| pause_or_resume(c, false),
    ),
    command(
        "rescan",
        "FOLDER",
        "rescan a folder for changes now",
        rescan,
    ),
    command(
        "add",
        "PATH [--key KEY | --link LINK]",
        "add a folder: new, or joined by key or link",
        add,
    ),
    command(
        "connect",
        "FOLDER [PATH]",
        "connect a folder this identity has but this device does not",
        connect,
    ),
    command(
        "move",
        "FOLDER NEWPATH",
        "point a folder at another directory",
        move_folder,
    ),
    command(
        "selective",
        "FOLDER on|off [--clear]",
        "turn selective sync on or off",
        selective,
    ),
    command(
        "files",
        "FOLDER [PATH] [--select|--unselect]",
        "list files; select them or make placeholders",
        files,
    ),
    command(
        "link",
        "FOLDER [--permissions ro|rw|owner]",
        "create a share link (link --check LINK describes one)",
        link,
    ),
    command(
        "key",
        "new | check KEY",
        "generate or describe a folder key",
        key,
    ),
    command(
        "hosts",
        "FOLDER [HOST:PORT...] [--clear]",
        "show or set a folder's known hosts",
        hosts,
    ),
    command(
        "queue",
        "FOLDER PEER",
        "files queued between this device and a peer",
        queue,
    ),
    command(
        "warnings",
        "FOLDER [ID] [--ignore|--fix P|--recheck]",
        "a folder's warnings, and acting on them",
        warnings,
    ),
    command(
        "remove",
        "FOLDER [--delete-files] [--all-devices]",
        "disconnect a folder here (asks first)",
        remove,
    ),
    command(
        "browse",
        "PATH",
        "a path on the Resilio host: kind, space, subdirectories",
        browse,
    ),
    command(
        "mkdir",
        "PATH",
        "create a directory on the Resilio host",
        mkdir,
    ),
    command(
        "paths",
        "[--folders DIR] [--files DIR]",
        "where new folders and received files go",
        paths,
    ),
];

fn bool_text(on: bool) -> &'static str {
    either(on, "true", "false")
}

/// "a//b/./c/.." as "a/b".
fn clean_path(path: &str) -> String {
    let mut clean = PathBuf::new();
    for part in Path::new(path).components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir if clean.file_name().is_some() => {
                clean.pop();
            }
            Component::ParentDir if clean.has_root() => {}
            part => clean.push(part),
        }
    }
    clean.display().to_string()
}

fn fetch(c: &mut Ctx) -> Result<Vec<Value>, String> {
    let mut value = c.call("getsyncfolders", &[("discovery", "1")])?;
    let folders = value.get_mut("folders").map(Value::take);
    match folders {
        Some(Value::Array(folders)) => Ok(folders),
        _ => Ok(Vec::new()),
    }
}

pub fn folder_id(folder: &Value) -> String {
    match &folder["folderid"] {
        Value::String(id) => id.clone(),
        _ => integer(folder, "folderid").to_string(),
    }
}

/// Finds one folder by id, path or name (case-insensitive).
pub fn find(c: &mut Ctx, key: &str) -> Result<Value, String> {
    let clean = clean_path(key);
    let mut named = Vec::new();
    for folder in fetch(c)? {
        if folder_id(&folder) == key
            || (is_connected(&folder) && clean_path(text(&folder, "path")) == clean)
        {
            return Ok(folder);
        }
        if text(&folder, "name").to_lowercase() == key.to_lowercase() {
            named.push(folder);
        }
    }
    match named.len() {
        0 => Err(format!("no folder \"{key}\" (see `folders`)")),
        1 => Ok(named.remove(0)),
        n => Err(format!(
            "{n} folders are named \"{key}\"; use the id from `folders`"
        )),
    }
}

/// The folder named by the first argument.
fn any_folder(c: &mut Ctx) -> Result<Value, String> {
    let key = c.args[0].clone();
    find(c, &key)
}

fn connected_folder(c: &mut Ctx) -> Result<Value, String> {
    let folder = any_folder(c)?;
    if is_connected(&folder) {
        return Ok(folder);
    }
    Err(format!(
        "\"{}\" is not connected on this device (see `connect`)",
        text(&folder, "name")
    ))
}

/// A folder without a path is shared with this identity but not connected here.
fn is_connected(folder: &Value) -> bool {
    folder.get("path").is_some()
}

fn last_seen(peer: &Value) -> i64 {
    if flag(peer, "isonline") {
        return now();
    }
    integer(peer, "lastseentime").max(integer(peer, "lastreceivedtime"))
}

fn state(folder: &Value) -> String {
    let known = [
        (!is_connected(folder), "available"),
        (integer(folder, "error") != 0, "error"),
        (flag(folder, "stopped"), "stopped"),
        (flag(folder, "paused"), "paused"),
        (flag(folder, "indexing"), "indexing"),
    ];
    if let Some((_, name)) = known.iter().find(|(applies, _)| *applies) {
        return (*name).to_owned();
    }
    let down = integer(folder, "down_status");
    if folder["down_status"].is_number() && down < 100 {
        format!("syncing {down}%")
    } else {
        "synced".to_owned()
    }
}

/// Whether deleted files are kept; they are unless the preference says no.
fn keeps_archive(prefs: &Value) -> bool {
    prefs["deletetotrash"].as_bool().unwrap_or(true)
}

fn folders(c: &mut Ctx) -> Done {
    let folders = fetch(c)?;
    if c.json {
        c.show(Value::from(folders));
        return Ok(());
    }
    let mut rows = vec![row![
        "NAME", "STATE", "PEERS", "SIZE", "FILES", "ARCHIVE", "PATH", "ID"
    ]];
    for f in &folders {
        let id = folder_id(f);
        let mut cells = row![text(f, "name"), state(f)];
        if is_connected(f) {
            let prefs = c.try_call("folderpref", &[("id", &id)]);
            let size = number(f, "archive_size");
            let archive = if prefs.is_none_or(|p| keeps_archive(&p)) {
                human_size(size)
            } else if size > 0.0 {
                format!("off, {}", human_size(size))
            } else {
                "off".to_owned()
            };
            let online = integer(f, "onlinepeerscount");
            cells.extend(row![
                format!("{online}/{}", list(f, "peers").len()),
                human_size(number(f, "local_size")),
                integer(f, "local_files"),
                archive,
                text(f, "path"),
            ]);
        } else {
            cells.extend(row!["-", "-", "-", "-", "-"]);
        }
        cells.push(id);
        rows.push(cells);
    }
    table(&rows);
    Ok(())
}

/// `folder FOLDER`: everything about one folder.
fn folder(c: &mut Ctx) -> Done {
    c.need(1..=1, "folder FOLDER")?;
    let f = any_folder(c)?;
    let id = folder_id(&f);
    let mut all = f.clone();
    if is_connected(&f) {
        if let Some(prefs) = c.try_call("folderpref", &[("id", &id)]) {
            all["prefs"] = prefs;
        }
        if let Some(hosts) = c.try_call("knownhosts", &[("id", &id), ("isfolder", "true")]) {
            all["knownhosts"] = hosts;
        }
    }
    if c.json {
        c.show(all);
        return Ok(());
    }
    let prefs = &all["prefs"];
    let size = |key| human_size(number(&f, key));
    let count = |key| integer(&f, key);
    let or_dash = |key: &str| f[key].as_str().unwrap_or("-");
    let access = either(flag(&f, "iswritable"), "read-write", "read-only");
    let mut rows = vec![
        row!["name", text(&f, "name")],
        row!["id", id],
        row!["state", state(&f)],
        row!["path", or_dash("path")],
        row!["access", f["access"].as_str().unwrap_or(access)],
        row![
            "size",
            format!("{} in {} files", size("local_size"), count("local_files"))
        ],
        row![
            "archive",
            format!(
                "{} in {} files at {}, {}",
                size("archive_size"),
                count("archive_files"),
                or_dash("archive"),
                either(keeps_archive(prefs), "on", "off")
            )
        ],
        row![
            "peers",
            format!(
                "{} online of {}",
                count("onlinepeerscount"),
                list(&f, "peers").len()
            )
        ],
        row!["added", when(count("date_added"))],
        row!["last change", when(count("last_modified"))],
        row![
            "queue",
            format!(
                "{} files ({}) down, {} files ({}) up",
                count("queue_download_files"),
                size("queue_download_size"),
                count("queue_upload_files"),
                size("queue_upload_size")
            )
        ],
        row!["errors", list(&f, "errors").len()],
        row!["warnings", list(&f, "warnings").len()],
    ];
    for (key, value) in prefs.as_object().into_iter().flatten() {
        rows.push(row![format!("pref {key}"), cell(value)]);
    }
    if let Some(hosts) = all.get("knownhosts") {
        rows.push(row!["known hosts", cell(hosts)]);
    }
    table(&rows);
    Ok(())
}

fn peers(c: &mut Ctx) -> Done {
    c.need(1..=1, "peers FOLDER [--remove PEER]")?;
    let f = any_folder(c)?;
    if c.has("remove") {
        let peer = c.opt("remove");
        let name = text(&f, "name");
        c.confirm(
            &format!("Forget peer {peer} for \"{name}\"?"),
            "not removed",
        )?;
        let id = folder_id(&f);
        c.call(
            "removepeer",
            &[("id", &id), ("peerid", &peer), ("isfolder", "true")],
        )?;
        say!("Removed peer {peer}.");
        return Ok(());
    }
    if c.json {
        c.show(Value::from(list(&f, "peers")));
        return Ok(());
    }
    let mut rows = vec![row![
        "NAME",
        "ONLINE",
        "LAST SEEN",
        "LAST SYNC",
        "FILES",
        "PEER ID"
    ]];
    for p in list(&f, "peers") {
        let online = flag(p, "isonline");
        let seen = when(last_seen(p));
        rows.push(row![
            text(p, "name"),
            either(online, "yes", "no"),
            either(online, "now", &seen),
            when(integer(p, "lastsynctime")),
            integer(p, "has_files"),
            text(p, "id"),
        ]);
    }
    table(&rows);
    Ok(())
}

/// Folders no peer has been seen on for --days, folders in error, peers not
/// seen for --days, and with --root, directories there that are not synced.
fn stale(c: &mut Ctx) -> Done {
    let days: u32 = if c.has("days") {
        c.opt("days").parse().map_err(|_| "--days needs a number")?
    } else {
        30
    };
    let cutoff = now() - i64::from(days) * 86400;
    let mut rows = vec![row!["KIND", "FOLDER", "DETAIL"]];
    let mut paths = Vec::new();
    for f in fetch(c)?.iter().filter(|f| is_connected(f)) {
        let name = text(f, "name");
        paths.push(clean_path(text(f, "path")));
        let error = integer(f, "error");
        if error != 0 {
            let errors = list(f, "errors");
            let what = errors
                .first()
                .and_then(|e| e["data"]["description"].as_str())
                .filter(|what| !what.is_empty())
                .unwrap_or("no description");
            let detail = format!("error {error}: {what} ({} reported)", errors.len());
            rows.push(row!["folder-error", name, detail]);
        }
        let peers = list(f, "peers");
        for p in peers.iter().filter(|p| last_seen(p) < cutoff) {
            let (peer, id, seen) = (text(p, "name"), text(p, "id"), when(last_seen(p)));
            rows.push(row![
                "peer",
                name,
                format!("{peer} ({id}) last seen {seen}")
            ]);
        }
        let newest = peers.iter().map(last_seen).max().unwrap_or(0);
        if peers.is_empty() {
            rows.push(row!["folder", name, "no peers"]);
        } else if newest < cutoff {
            let detail = format!("no peer seen since {}", when(newest));
            rows.push(row!["folder", name, detail]);
        }
    }
    let root = c.opt("root");
    if !root.is_empty() {
        let dirs = c.call("getdir", &[("dir", &root)])?;
        for dir in list(&dirs, "folders") {
            let dir = clean_path(dir.as_str().unwrap_or_default());
            let base = dir.rsplit('/').next().unwrap_or_default();
            // A directory holding synced folders is not itself unsynced.
            let synced = paths.iter().any(|path| Path::new(path).starts_with(&dir));
            if !synced && !base.starts_with('.') {
                rows.push(row!["unsynced-dir", base, dir]);
            }
        }
    }
    if rows.len() == 1 {
        say!("Nothing stale (peers not seen for {days} days).");
    } else {
        table(&rows);
    }
    Ok(())
}

fn remove(c: &mut Ctx) -> Done {
    c.need(1..=1, "remove FOLDER [--delete-files] [--all-devices] [-y]")?;
    let f = any_folder(c)?;
    let (delete, everywhere) = (c.has("delete-files"), c.has("all-devices"));
    let name = text(&f, "name");
    c.confirm(
        &format!(
            "Remove \"{name}\" ({}) from {}, {}?",
            f["path"].as_str().unwrap_or("not connected"),
            either(everywhere, "all devices", "this device"),
            either(delete, "deleting its files here", "keeping its files"),
        ),
        "not removed",
    )?;
    c.call(
        "removefolder",
        &[
            ("folderid", &folder_id(&f)),
            ("deletedirectory", bool_text(delete)),
            ("fromalldevices", bool_text(everywhere)),
        ],
    )?;
    say!("Removed \"{name}\".");
    Ok(())
}

/// Applies KEY=VALUE changes to a folder's preferences and saves them all, as
/// the WebUI does. Values take the type of the current one.
fn set_prefs(c: &mut Ctx, id: &str, changes: &[String]) -> Result<Value, String> {
    let current = c.call("folderpref", &[("id", id)])?;
    let prefs = changed_prefs(object(current), changes)?;
    let cells: Vec<_> = prefs.iter().map(|(k, v)| (k.as_str(), cell(v))).collect();
    let mut params = vec![("id", id)];
    params.extend(cells.iter().map(|(k, v)| (*k, v.as_str())));
    c.call("setfolderpref", &params)?;
    c.call("folderpref", &[("id", id)])
}

fn changed_prefs(
    mut prefs: Map<String, Value>,
    changes: &[String],
) -> Result<Map<String, Value>, String> {
    for change in changes {
        let (key, value) = key_value(change)?;
        // Readable names.
        let key = match key {
            "archive" => "deletetotrash",
            "priority" => "transferpriority",
            "lan" => "searchlan",
            "tracker" => "usetracker",
            "hosts" => "usehosts",
            key => key,
        };
        let new = match prefs.get(key) {
            None if key != "override" => {
                let known: Vec<_> = prefs.keys().map(String::as_str).collect();
                let known = known.join(", ");
                return Err(format!("no preference \"{key}\" (it has: {known})"));
            }
            None | Some(Value::Bool(_)) => parse_bool(value)
                .map(Value::from)
                .ok_or_else(|| format!("{key} needs on or off, got \"{value}\""))?,
            Some(Value::Number(_)) => value
                .parse::<i32>()
                .map(Value::from)
                .map_err(|_| format!("{key} needs a number, got \"{value}\""))?,
            Some(_) => Value::from(value),
        };
        prefs.insert(key.to_owned(), new);
    }
    Ok(prefs)
}

/// `prefs FOLDER [KEY=VALUE...]`
fn prefs(c: &mut Ctx) -> Done {
    c.need(1..=usize::MAX, "prefs FOLDER [KEY=VALUE...]")?;
    let id = folder_id(&connected_folder(c)?);
    if c.args.len() == 1 {
        return c.call_and_show("folderpref", &[("id", &id)]);
    }
    let changes = c.args[1..].to_vec();
    let after = set_prefs(c, &id, &changes)?;
    c.show(after);
    Ok(())
}

/// `pause [FOLDER]`, `resume [FOLDER]`: one folder, or all syncing.
fn pause_or_resume(c: &mut Ctx, pause: bool) -> Done {
    let verb = either(pause, "pause", "resume");
    c.need(0..=1, &format!("{verb} [FOLDER]"))?;
    let paused = if c.args.is_empty() {
        c.call("setpause", &[("value", bool_text(pause))])?;
        let paused = !list(&c.call("pause", &[])?, "sources").is_empty();
        say!(
            "{}",
            either(paused, "All syncing is paused.", "Syncing is running.")
        );
        paused
    } else {
        let f = connected_folder(c)?;
        let after = set_prefs(c, &folder_id(&f), &[format!("paused={pause}")])?;
        let paused = flag(&after, "paused");
        let now = either(paused, "paused", "running");
        say!("\"{}\" is {now}.", text(&f, "name"));
        paused
    };
    if paused == pause {
        Ok(())
    } else {
        Err(String::new())
    }
}

fn rescan(c: &mut Ctx) -> Done {
    c.need(1..=1, "rescan FOLDER")?;
    let f = connected_folder(c)?;
    c.call("rescanfolder", &[("id", &folder_id(&f))])?;
    say!("Rescanning \"{}\".", text(&f, "name"));
    Ok(())
}

/// `add PATH [--key KEY | --link LINK] [--selective] [--force]`
fn add(c: &mut Ctx) -> Done {
    c.need(
        1..=1,
        "add PATH [--key KEY | --link LINK] [--selective] [--force]",
    )?;
    let path = local_path(c, &c.args[0]);
    let mut params = vec![
        ("path", path.as_str()),
        ("selectivesync", bool_text(c.has("selective"))),
    ];
    let given;
    let action = if c.has("link") {
        given = secret(&c.opt("link"));
        params.push(("link", &given));
        "addlink"
    } else if c.has("key") {
        given = secret(&c.opt("key"));
        params.push(("secret", &given));
        "addsyncfolder"
    } else {
        c.confirm(
            &format!(
                "Create a new folder at {path}? It joins this identity on every linked device."
            ),
            "not added",
        )?;
        "addsyncfolder"
    };
    if c.has("force") {
        params.push(("force", "true"));
    }
    c.call(action, &params)?;
    say!("Added {path}.");
    Ok(())
}

/// `connect FOLDER [PATH] [--selective] [--force]`: an available folder, here.
fn connect(c: &mut Ctx) -> Done {
    c.need(1..=2, "connect FOLDER [PATH] [--selective] [--force]")?;
    let f = any_folder(c)?;
    let name = text(&f, "name");
    if is_connected(&f) {
        let path = text(&f, "path");
        return Err(format!("\"{name}\" is already connected at {path}"));
    }
    let path = if let Some(path) = c.args.get(1) {
        path.clone()
    } else {
        let suggested = c.call("getsuggestedpath", &[("foldername", name)])?;
        text(&suggested, "path").to_owned()
    };
    let id = folder_id(&f);
    let mut params = vec![
        ("folderid", id.as_str()),
        ("path", &path),
        ("selectivesync", bool_text(c.has("selective"))),
    ];
    if c.has("force") {
        params.push(("force", "true"));
    }
    c.call("adddisconnectedfolder", &params)?;
    say!("Connected \"{name}\" at {path}.");
    Ok(())
}

fn move_folder(c: &mut Ctx) -> Done {
    c.need(2..=2, "move FOLDER NEWPATH [--force]")?;
    let f = connected_folder(c)?;
    let path = c.args[1].clone();
    let id = folder_id(&f);
    let mut params = vec![("folderid", id.as_str()), ("newpath", &path)];
    if c.has("force") {
        params.push(("force", "true"));
    }
    c.call("updatepath", &params)?;
    say!("\"{}\" now at {path}.", text(&f, "name"));
    Ok(())
}

fn selective(c: &mut Ctx) -> Done {
    c.need(2..=2, "selective FOLDER on|off [--clear]")?;
    let on = parse_bool(&c.args[1]).ok_or("selective needs on or off")?;
    let f = connected_folder(c)?;
    let id = folder_id(&f);
    let mut params = vec![("folderid", id.as_str()), ("selectivesync", bool_text(on))];
    if on && c.has("clear") {
        params.push(("clearfoldercontents", "true"));
    }
    c.call("setselectivesync", &params)?;
    let now = either(on, "on", "off");
    say!("Selective sync {now} for \"{}\".", text(&f, "name"));
    Ok(())
}

/// `files FOLDER [PATH] [--select | --unselect [--all-devices]]`
fn files(c: &mut Ctx) -> Done {
    c.need(
        1..=2,
        "files FOLDER [PATH] [--select | --unselect [--all-devices]] [-y]",
    )?;
    let f = connected_folder(c)?;
    let path = c.args.get(1).cloned().unwrap_or_default();
    let select = c.has("select");
    if select || c.has("unselect") {
        return set_file_mode(c, &f, &path, select);
    }
    let id = folder_id(&f);
    let value = c.call("getfileslist", &[("folderid", &id), ("path", &path)])?;
    let files = list(&value, "files");
    if c.json {
        c.show(Value::from(files));
        return Ok(());
    }
    let mut rows = vec![row!["NAME", "TYPE", "SIZE", "SELECTED", "PROGRESS"]];
    for file in files {
        let dir = integer(file, "type") == 2;
        let progress = file.get("progress").map_or("-".to_owned(), |progress| {
            let done: f64 = progress
                .as_str()
                .and_then(|p| p.parse().ok())
                .unwrap_or(0.0);
            format!("{:.0}%", (done * 100.0).trunc())
        });
        let size = human_size(number(file, "size"));
        rows.push(row![
            format!("{}{}", text(file, "name"), either(dir, "/", "")),
            either(dir, "dir", "file"),
            either(dir, "-", &size),
            either(flag(file, "selectedfordownload"), "yes", "no"),
            progress,
        ]);
    }
    table(&rows);
    Ok(())
}

fn set_file_mode(c: &mut Ctx, folder: &Value, path: &str, select: bool) -> Done {
    if path.is_empty() {
        return Err("--select and --unselect need a PATH inside the folder".into());
    }
    let everywhere = c.has("all-devices");
    if everywhere && select {
        return Err(
            "--all-devices goes with --unselect: it deletes the path on every device".into(),
        );
    }
    if everywhere {
        let name = text(folder, "name");
        c.confirm(
            &format!("Delete \"{path}\" in \"{name}\" from every device, this one included?"),
            "not deleted",
        )?;
    }
    let id = folder_id(folder);
    let mut params = vec![
        ("folderid", id.as_str()),
        ("path", path),
        ("selected", bool_text(select)),
    ];
    if everywhere {
        params.push(("removefromall", "true"));
    }
    c.call("setfilemode", &params)?;
    if select {
        say!("{path} will be downloaded.");
    } else if everywhere {
        say!("{path} is being deleted from every device.");
    } else {
        say!("{path} is now a placeholder.");
    }
    Ok(())
}

/// `link FOLDER [--permissions ro|rw|owner] [--expires DAYS] [--uses N]
/// [--approve]`, `link --check LINK`
fn link(c: &mut Ctx) -> Done {
    if c.has("check") {
        let link = secret(&c.opt("check"));
        return c.call_and_show("parselink", &[("link", &link)]);
    }
    c.need(
        1..=1,
        "link FOLDER [--permissions ro|rw|owner] [--expires DAYS] [--uses N] [--approve]",
    )?;
    let f = connected_folder(c)?;
    let level = c.opt("permissions");
    let permissions = match level.as_str() {
        "" if !c.has("permissions") => "2",
        "ro" | "read-only" => "2",
        "rw" | "read-write" => "3",
        "owner" => "4",
        _ => return Err("--permissions is ro, rw or owner".into()),
    };
    let count = |option: &str, error: &str| -> Result<u64, String> {
        if c.has(option) {
            let count: Option<u32> = c.opt(option).parse().ok();
            count.map(u64::from).ok_or_else(|| error.to_owned())
        } else {
            Ok(0)
        }
    };
    let days = count("expires", "--expires needs a number of days")?;
    let uses = count("uses", "--uses needs a number")?;
    let value = c.call(
        "getsynclink",
        &[
            ("folderid", &folder_id(&f)),
            ("permissions", permissions),
            ("timelimit", &(days * 86400).to_string()),
            ("clicklimit", &uses.to_string()),
            ("askapproval", bool_text(c.has("approve"))),
        ],
    )?;
    // The link is what was asked for, so it is not hidden.
    say!("{}", cell(&value));
    Ok(())
}

/// `key new`, `key check KEY`: generate or describe a folder key.
fn key(c: &mut Ctx) -> Done {
    let args = c.args.clone();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["new"] => {
            let value = c.call("secret", &[])?;
            if c.json {
                output::json(&value);
            } else {
                table(&[
                    row!["read-write", text(&value, "secret")],
                    row!["read-only", text(&value, "readonlysecret")],
                ]);
            }
            Ok(())
        }
        ["check", key] => {
            let value = c.call("secret", &[("secret", &secret(key))])?;
            let kind = integer(&value, "secrettype");
            let other = kind.to_string();
            let kind = match kind {
                0 => "invalid",
                1 => "read-write",
                2 => "read-only",
                3 => "invite",
                4 => "encrypted",
                _ => &other,
            };
            let encrypt = flag(&value, "canencrypt");
            let more = either(encrypt, " that can make an encrypted copy", "");
            say!("A {kind} key{more}.");
            Ok(())
        }
        _ => Err("usage: synclensctl key new | key check KEY (- reads it from stdin)".into()),
    }
}

/// `hosts FOLDER [HOST:PORT...] [--clear]`
fn hosts(c: &mut Ctx) -> Done {
    c.need(1..=usize::MAX, "hosts FOLDER [HOST:PORT...] [--clear]")?;
    let id = folder_id(&connected_folder(c)?);
    if c.args.len() > 1 || c.has("clear") {
        let hosts = c.args[1..].join(",");
        c.call(
            "setknownhosts",
            &[("id", &id), ("hosts", &hosts), ("isfolder", "true")],
        )?;
    }
    c.call_and_show("knownhosts", &[("id", &id), ("isfolder", "true")])
}

fn queue(c: &mut Ctx) -> Done {
    c.need(2..=2, "queue FOLDER PEER")?;
    let f = connected_folder(c)?;
    // A peer by name or id.
    let want = c.args[1].to_lowercase();
    let peer = list(&f, "peers")
        .iter()
        .find(|p| text(p, "name").to_lowercase() == want)
        .map_or(c.args[1].clone(), |p| text(p, "id").to_owned());
    let value = c.call("queue", &[("id", &folder_id(&f)), ("peer", &peer)])?;
    let files = list(&value, "files");
    if c.json {
        c.show(Value::from(files));
        return Ok(());
    }
    let mut rows = vec![row!["DIRECTION", "SIZE", "FILE"]];
    for file in files {
        let size = human_size(number(file, "size"));
        rows.push(row![text(file, "action"), size, text(file, "file")]);
    }
    table(&rows);
    say!("{} files queued.", integer(&value, "totalfiles"));
    Ok(())
}

/// `warnings FOLDER [ID] [--ignore | --fix PATH | --recheck]`
fn warnings(c: &mut Ctx) -> Done {
    c.need(
        1..=2,
        "warnings FOLDER [ID] [--ignore [--path P] | --fix PATH | --recheck]",
    )?;
    let f = connected_folder(c)?;
    let id = folder_id(&f);
    if c.has("recheck") {
        c.call("rechecklockedfiles", &[("id", &id)])?;
        say!("Rechecking locked files.");
        return Ok(());
    }
    let path = c.opt("path");
    if c.has("fix") {
        let path = c.opt("fix");
        c.call(
            "fixinvalidatedfiles",
            &[("id", &id), ("path", &path), ("isfolder", "true")],
        )?;
        say!("Re-syncing {path}.");
        return Ok(());
    }
    let Some(warning) = c.args.get(1).cloned() else {
        c.show(Value::from(list(&f, "warnings")));
        return Ok(());
    };
    let mut params = vec![
        ("id", id.as_str()),
        ("warning_id", &warning),
        ("isfolder", "true"),
    ];
    if c.has("ignore") {
        let mut action = "ignorewarning";
        if c.has("path") {
            action = "ignoreinvalidatedfiles";
            params.push(("path", &path));
        }
        c.call(action, &params)?;
        say!("Ignored warning {warning}.");
        return Ok(());
    }
    let info = c.call("getwarninginfo", &params)?;
    let no_source = integer(&info, "type") == 7;
    c.show(info);
    // "No source": also list the files no online peer has.
    if no_source && let Some(tree) = c.try_call("buildnosourcewarningtree", &params) {
        c.show(tree);
    }
    Ok(())
}

// ---- the Resilio host's file system ------------------------------------------

fn browse(c: &mut Ctx) -> Done {
    c.need(1..=1, "browse PATH")?;
    let path = c.args[0].clone();
    let mut attr = c.call("getattr", &[("path", &path)])?;
    let is_dir = flag(&attr, "dir");
    let dirs = if is_dir {
        c.try_call("getdir", &[("dir", &path)])
    } else {
        None
    };
    if c.json {
        if let Some(dirs) = dirs {
            attr["dirs"] = dirs["folders"].clone();
        }
        output::json(&attr);
        return Ok(());
    }
    say!(
        "{path}: {}, {}, {} free",
        either(is_dir, "directory", "file"),
        either(flag(&attr, "write"), "writable", "read-only"),
        human_size(number(&attr, "available_space"))
    );
    for dir in dirs.iter().flat_map(|dirs| list(dirs, "folders")) {
        say!("  {}", dir.as_str().unwrap_or_default());
    }
    Ok(())
}

fn mkdir(c: &mut Ctx) -> Done {
    c.need(1..=1, "mkdir PATH")?;
    let path = c.args[0].clone();
    c.call("adddir", &[("dir", &path)])?;
    say!("Created {path}.");
    Ok(())
}

/// `paths [--folders DIR] [--files DIR]`: where new folders and received files
/// go.
fn paths(c: &mut Ctx) -> Done {
    if c.has("folders") {
        c.call("setfoldersstoragepath", &[("path", &c.opt("folders"))])?;
    }
    if c.has("files") {
        let always = cell(&c.call("filejobpath", &[])?["show_always"]);
        let path = c.opt("files");
        c.call(
            "setfilejobpath",
            &[("path", &path), ("show_always", &always)],
        )?;
    }
    let default = c.call("getfoldersettings", &[])?;
    let storage = c.call("getfoldersstoragepath", &[])?;
    let files = c.call("filejobpath", &[])?;
    let all = json!({
        "default": default["folders"]["default"],
        "folders": storage,
        "files": files["path"],
    });
    if c.json {
        output::json(&all);
        return Ok(());
    }
    table(&[
        row!["new folders", text(&all, "default")],
        row!["folders from links", text(&all, "folders")],
        row!["received files", text(&all, "files")],
    ]);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleaned_paths() {
        assert_eq!(clean_path("/a//b/./c/../d/"), "/a/b/d");
        assert_eq!(clean_path("/../a"), "/a");
        assert_eq!(clean_path("a/../../b"), "../b");
    }

    #[test]
    fn states() {
        assert_eq!(state(&json!({"name": "x"})), "available");
        assert_eq!(state(&json!({"path": "/x"})), "synced");
        let syncing = json!({"path": "/x", "down_status": 40});
        assert_eq!(state(&syncing), "syncing 40%");
        let error = json!({"path": "/x", "error": 3, "paused": true});
        assert_eq!(state(&error), "error");
    }

    #[test]
    fn preferences_keep_their_types() {
        let prefs = object(json!({"deletetotrash": true, "transferpriority": 0, "name": "n"}));
        let change = |change: &str| changed_prefs(prefs.clone(), &[change.to_owned()]);
        assert_eq!(change("archive=off").unwrap()["deletetotrash"], false);
        assert_eq!(change("priority=2").unwrap()["transferpriority"], 2);
        assert_eq!(change("override=on").unwrap()["override"], true);
        assert_eq!(change("name=on").unwrap()["name"], "on");
        for wrong in ["archive=x", "priority=x", "nope=1", "=1", "archive"] {
            assert!(change(wrong).is_err(), "{wrong}");
        }
    }
}
