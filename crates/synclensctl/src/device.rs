//! Device commands: this Resilio Sync's state, settings, statistics, identity
//! and licence.

use std::io::{self, IsTerminal, Write};

use chrono::Local;
use rustix::termios::{LocalModes, OptionalActions, tcgetattr, tcsetattr};
use serde_json::{Value, json};
use synclens_core::client::Cause;

use crate::api::{Ctx, key_value, value_of};
use crate::folders::{find, folder_id};
use crate::output::{
    self, cell, either, flag, human_size, integer, items, list, now, number, object, parse_bool,
    short_number, table, text, time, when,
};
use crate::target::save_login;
use crate::{Command, Done};

const fn command(
    name: &'static str,
    usage: &'static str,
    summary: &'static str,
    run: fn(&mut Ctx) -> Done,
) -> Command {
    Command {
        name,
        group: "This device",
        usage,
        summary,
        run,
    }
}

pub const COMMANDS: &[Command] = &[
    command(
        "status",
        "",
        "version, paused or running, load, speed, error counts",
        status,
    ),
    command("info", "", "version, host, OS, user, install time", info),
    command(
        "settings",
        "[KEY=VALUE...]",
        "show or change general settings (devicename, dlrate, ...)",
        settings,
    ),
    command(
        "advanced",
        "[NAME=VALUE...]",
        "show or change advanced settings (sync_trash_ttl, ...)",
        advanced,
    ),
    command(
        "proxy",
        "[KEY=VALUE...]",
        "show or change proxy settings",
        proxy,
    ),
    command(
        "scheduler",
        "[--enable|--disable] [--rules JSON]",
        "the speed-limit schedule",
        scheduler,
    ),
    command("debug", "[on|off]", "debug logging", debug),
    command(
        "stats",
        "[--reset]",
        "data moved, top speeds, connected peers",
        stats,
    ),
    command(
        "chart",
        "cpu|down|up | disk ID KIND [--minutes N]",
        "recent CPU, speed or disk load",
        chart,
    ),
    command("disks", "", "disks Resilio uses, with load", |c| {
        c.call_and_show("getdisksinfo", &[])
    }),
    command("errors", "", "core errors and performance warnings", errors),
    command(
        "history",
        "[--limit N] [--folder FOLDER]",
        "recent events, newest first",
        history,
    ),
    command("events", "[--follow]", "wait for new events", events),
    command(
        "notifications",
        "[--delete ID]",
        "notifications, and dismissing one",
        notifications,
    ),
    command(
        "requests",
        "",
        "devices waiting for approval to join a folder",
        |c| c.call_and_show("getpendingrequests", &[]),
    ),
    command(
        "update",
        "[--install]",
        "whether a newer Resilio Sync exists",
        update,
    ),
    command(
        "shutdown",
        "[--force]",
        "stop Resilio Sync (asks first)",
        shutdown,
    ),
    command(
        "password",
        "[NEWUSER] -y",
        "change the WebUI login, and the saved one",
        password,
    ),
    command(
        "identity",
        "[--device-link]",
        "this identity (key hidden); --device-link adds a device",
        identity,
    ),
    command(
        "devices",
        "[--rename PEERID NAME]",
        "devices linked to this identity",
        devices,
    ),
    command(
        "license",
        "[--refresh]",
        "licence type, owner, seats, expiry",
        license,
    ),
];

/// "on"/"off" and the like as "true"/"false"; anything else as it is.
fn normalise(value: &str) -> String {
    parse_bool(value).map_or_else(|| value.to_owned(), |on| on.to_string())
}

fn status(c: &mut Ctx) -> Done {
    let version = c.call("version", &[])?;
    let s = c.call("getstatuses", &[])?;
    let pause = c.call("pause", &[])?;
    let stats = c.try_call("getsessionstats", &[]).unwrap_or_default();
    if c.json {
        output::json(&json!({
            "version": version, "statuses": s, "pause": pause, "session": stats,
        }));
        return Ok(());
    }
    let (speed, moved) = (&s["speed"], &stats["transferred"]);
    let size = |value, key| human_size(number(value, key));
    let running = list(&pause, "sources").is_empty();
    table(&[
        row!["version", version.as_str().unwrap_or_default()],
        row!["syncing", either(running, "running", "paused")],
        row!["cpu", format!("{}%", integer(&s, "cpu"))],
        row!["disk", format!("{}%", integer(&s, "disk"))],
        row![
            "speed",
            format!(
                "{}/s down, {}/s up",
                size(speed, "downspeed"),
                size(speed, "upspeed")
            )
        ],
        row![
            "this session",
            format!("{} down, {} up", size(moved, "down"), size(moved, "up"))
        ],
        row!["errors", integer(&s, "errors")],
        row!["warnings", integer(&s, "warnings")],
    ]);
    Ok(())
}

fn info(c: &mut Ctx) -> Done {
    let version = c.call("version", &[])?;
    let app = c.call("getappinfo", &[])?;
    let mut all = object(c.call("getsysteminfo", &[])?);
    all.insert("version".into(), version);
    all.extend(object(app));
    let all = Value::from(all);
    if c.json {
        output::json(&all);
        return Ok(());
    }
    let placeholders = flag(&all, "placeholders_enabled");
    table(&[
        row!["version", text(&all, "version")],
        row!["host", text(&all, "hostname")],
        row!["os", text(&all, "os")],
        row!["user", text(&all, "username")],
        row!["installed", when(integer(&all, "install"))],
        row!["placeholders", either(placeholders, "on", "off")],
        row!["language", text(&all, "language")],
    ]);
    Ok(())
}

// ---- settings ------------------------------------------------------------------

/// The KEY=VALUE arguments.
fn changes(c: &Ctx) -> Result<Vec<(String, String)>, String> {
    let split = |arg: &String| {
        let (key, value) = key_value(arg)?;
        Ok((key.to_owned(), value.to_owned()))
    };
    c.args.iter().map(split).collect()
}

fn borrowed(params: &[(String, String)]) -> Vec<(&str, &str)> {
    params
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect()
}

/// `settings [KEY=VALUE...]`
fn settings(c: &mut Ctx) -> Done {
    if !c.args.is_empty() {
        let mut params = changes(c)?;
        let current = c.call("settings", &[])?;
        for (key, value) in &mut params {
            if current.get(&*key).is_none() {
                return Err(format!("no setting \"{key}\" (see `settings`)"));
            }
            *value = normalise(value);
        }
        c.call("setsettings", &borrowed(&params))?;
    }
    c.call_and_show("settings", &[])
}

/// `advanced [NAME=VALUE...]`: one call per setting, as the WebUI does.
fn advanced(c: &mut Ctx) -> Done {
    let mut settings = c.call("advancedsettings", &[])?;
    if !c.args.is_empty() {
        let mut params = changes(c)?;
        // All checked first, so a typo changes nothing.
        for (name, value) in &mut params {
            let setting = items(&settings)
                .iter()
                .find(|s| text(s, "name") == name)
                .ok_or_else(|| format!("no advanced setting \"{name}\" (see `advanced`)"))?;
            if text(setting, "type") == "boolean" {
                *value = normalise(value);
            }
        }
        for (name, value) in &params {
            c.call("setadvancedsettings", &[(name, value)])?;
        }
        settings = c.call("advancedsettings", &[])?;
    }
    if c.json {
        c.show(settings);
        return Ok(());
    }
    let mut rows = vec![row!["NAME", "VALUE", "DEFAULT", ""]];
    for s in items(&settings) {
        let (value, default) = (cell(&s["value"]), cell(&s["default_value"]));
        let changed = either(value == default, "", "changed");
        rows.push(row![text(s, "name"), value, default, changed]);
    }
    table(&rows);
    Ok(())
}

fn proxy(c: &mut Ctx) -> Done {
    if !c.args.is_empty() {
        let changes = changes(c)?;
        // The WebUI sends the whole set; start from the current one.
        let mut proxy = object(c.call("proxysettings", &[])?);
        for (key, value) in changes {
            proxy.insert(key, Value::from(normalise(&value)));
        }
        let params: Vec<_> = proxy.into_iter().map(|(k, v)| (k, cell(&v))).collect();
        c.call("setproxysettings", &borrowed(&params))?;
    }
    c.call_and_show("proxysettings", &[])
}

fn read_schedule(c: &mut Ctx) -> Result<(bool, Value), String> {
    let reply = c.reply("getscheduler", &[])?;
    let enabled = flag(&reply, "enabled");
    Ok((enabled, Value::from(list(&value_of(reply), "rules"))))
}

/// `scheduler [--enable | --disable] [--rules JSON]`
fn scheduler(c: &mut Ctx) -> Done {
    let (mut enabled, mut rules) = read_schedule(c)?;
    if c.has("enable") || c.has("disable") || c.has("rules") {
        enabled = (enabled || c.has("enable")) && !c.has("disable");
        if c.has("rules") {
            rules = serde_json::from_str(&c.opt("rules"))
                .ok()
                .filter(Value::is_array)
                .ok_or("--rules needs a JSON array, as `scheduler --json` shows")?;
        }
        let (on, text) = (enabled.to_string(), rules.to_string());
        c.call("setscheduler", &[("enabled", &on), ("rules", &text)])?;
        (enabled, rules) = read_schedule(c)?;
    }
    if c.json {
        output::json(&json!({"enabled": enabled, "rules": rules}));
        return Ok(());
    }
    let count = items(&rules).len();
    let on = either(enabled, "on", "off");
    let s = either(count == 1, "", "s");
    say!("Speed-limit schedule: {on}, {count} rule{s}.");
    if count > 0 {
        output::value(&rules, false);
    }
    Ok(())
}

fn debug(c: &mut Ctx) -> Done {
    c.need(0..=1, "debug [on|off]")?;
    if let Some(arg) = c.args.first() {
        let on = parse_bool(arg).ok_or("debug takes on or off")?;
        c.call("setdebugmode", &[("value", &on.to_string())])?;
    }
    let on = c.call("debugmode", &[])? == true;
    say!("Debug logging is {}.", either(on, "on", "off"));
    Ok(())
}

// ---- statistics and logs -------------------------------------------------------

fn stats(c: &mut Ctx) -> Done {
    if c.has("reset") {
        c.call("resetsessionstats", &[])?;
        say!("Session counters reset.");
    }
    let stats = c.call("getsessionstats", &[])?;
    let peers = c.call("getpeersstat", &[])?;
    if c.json {
        c.show(json!({"session": stats, "peers": peers}));
        return Ok(());
    }
    let pair = |key: &str, per: &str| {
        let size = |way| human_size(number(&stats[key], way));
        format!("{}{per} down, {}{per} up", size("down"), size("up"))
    };
    table(&[
        row!["this session", pair("transferred", "")],
        row!["in total", pair("total_transferred", "")],
        row!["top speed", pair("max_speed", "/s")],
    ]);
    if !items(&peers).is_empty() {
        let mut rows = vec![row!["PEER", "ONLINE", "DIRECT", "DOWN", "UP", "FOLDER"]];
        for p in items(&peers) {
            let speed = |way| format!("{}/s", human_size(number(&p["speed"], way)));
            rows.push(row![
                text(p, "name"),
                either(flag(p, "online"), "yes", "no"),
                either(flag(p, "direct"), "yes", "relay"),
                speed("down"),
                speed("up"),
                cell(&p["transfer_id"]),
            ]);
        }
        say!("");
        table(&rows);
    }
    Ok(())
}

/// A count from an option, which must be above 0.
fn count(c: &Ctx, option: &str, default: u32) -> Result<u32, String> {
    if !c.has(option) {
        return Ok(default);
    }
    let count = c.opt(option).parse().ok().filter(|&n| n > 0);
    count.ok_or_else(|| format!("--{option} needs a number"))
}

/// `chart cpu|down|up`, `chart disk ID load|queue|read|write|jobs`
/// `[--minutes N]`
fn chart(c: &mut Ctx) -> Done {
    let from = now() - i64::from(count(c, "minutes", 10)?) * 60;
    let from = from.to_string();
    let args = c.args.clone();
    let words: Vec<_> = args.iter().map(String::as_str).collect();
    let (disk, kind, bytes) = match words[..] {
        ["cpu"] => (None, "0", false),
        ["down"] => (None, "1", true),
        ["up"] => (None, "2", true),
        ["disk", id, "load"] => (Some(id), "0", false),
        ["disk", id, "queue"] => (Some(id), "1", false),
        ["disk", id, "read"] => (Some(id), "2", true),
        ["disk", id, "write"] => (Some(id), "3", true),
        ["disk", id, "jobs"] => (Some(id), "4", false),
        _ => {
            return Err(
                "usage: synclensctl chart cpu|down|up, or chart disk ID load|queue|read|write|jobs"
                    .into(),
            );
        }
    };
    let mut params = vec![("type", kind), ("from", &from), ("to", "0")];
    let action = if let Some(id) = disk {
        params.push(("id", id));
        "getdiskchartdata"
    } else {
        "getchartdata"
    };
    let value = c.call(action, &params)?;
    if c.json {
        output::json(&value);
        return Ok(());
    }
    let mut rows = vec![row!["TIME", "VALUE"]];
    // Resilio sends the newest first; print the oldest first.
    for point in items(&value).iter().rev() {
        let n = number(point, "value");
        let shown = if bytes {
            format!("{}/s", human_size(n))
        } else {
            short_number(n)
        };
        rows.push(row![time(integer(point, "time"), "%H:%M:%S"), shown]);
    }
    table(&rows);
    Ok(())
}

fn errors(c: &mut Ctx) -> Done {
    let core = c.call("getcoreerrors", &[])?;
    let performance = c.call("getperformancewarnings", &[])?;
    if c.json {
        output::json(&json!({"errors": core, "performance": performance}));
        return Ok(());
    }
    let mut found = vec![core, performance];
    found.retain(|list| !items(list).is_empty());
    if found.is_empty() {
        say!("No errors or performance warnings.");
    }
    for list in found {
        output::value(&list, false);
    }
    Ok(())
}

/// `history [--limit N] [--folder FOLDER]`
fn history(c: &mut Ctx) -> Done {
    let limit = count(c, "limit", 20)?;
    let folder = if c.has("folder") {
        let key = c.opt("folder");
        Some(folder_id(&find(c, &key)?))
    } else {
        None
    };
    // Filtering by folder happens here, so fetch more to fill the page.
    let length = limit.saturating_mul(if folder.is_some() { 20 } else { 1 });
    let length = length.to_string();
    let value = c.call("history", &[("start", "0"), ("length", &length)])?;
    let wanted = |e: &&Value| {
        let id = cell(&e["folder"]["id"]);
        folder.as_ref().is_none_or(|want| id == *want)
    };
    let events: Vec<_> = items(&value)
        .iter()
        .filter(wanted)
        .take(usize::try_from(limit).unwrap_or(usize::MAX))
        .collect();
    if c.json {
        output::json(&json!(events));
        return Ok(());
    }
    let mut rows = vec![row!["TIME", "FOLDER", "EVENT"]];
    for e in events {
        rows.push(row![
            time(integer(e, "timestamp"), "%Y-%m-%d %H:%M:%S"),
            text(&e["folder"], "name"),
            text(e, "msg"),
        ]);
    }
    table(&rows);
    Ok(())
}

/// `events [--follow]`: waits for new events (long poll), once or until stopped.
fn events(c: &mut Ctx) -> Done {
    loop {
        let value = match c.call("events", &[]) {
            // Nothing happened for a while: go on waiting.
            Err(_) if c.failure() == Some(Cause::Timeout) => continue,
            reply => reply?,
        };
        if c.json {
            say!("{value}");
        } else {
            for event in items(&value) {
                say!("{}  {}", Local::now().format("%H:%M:%S"), cell(event));
            }
        }
        if !c.has("follow") {
            return Ok(());
        }
    }
}

fn notifications(c: &mut Ctx) -> Done {
    if c.has("delete") {
        let id = c.opt("delete");
        c.call("deletenotification", &[("id", &id)])?;
        say!("Dismissed notification {id}.");
        return Ok(());
    }
    c.call_and_show("getnotifications", &[])
}

// ---- lifecycle -----------------------------------------------------------------

fn update(c: &mut Ctx) -> Done {
    if c.has("install") {
        c.confirm(
            "Check for an update and install it now? Resilio Sync restarts.",
            "not updated",
        )?;
        return c.call_and_show("checkforupdate", &[]);
    }
    let reply = c.reply("checknewversion", &[])?;
    let current = c.try_call("version", &[]).unwrap_or_default();
    let available = &reply["version"];
    if c.json {
        output::json(&json!({"current": current, "available": available}));
        return Ok(());
    }
    let current = current.as_str().unwrap_or_default();
    match available.get("version").map(cell).as_deref() {
        None | Some("0") => say!("Resilio Sync {current} is up to date."),
        Some(newer) => {
            let url = cell(&available["url"]);
            say!("Resilio Sync {newer} is available (this is {current}). {url}");
        }
    }
    Ok(())
}

fn shutdown(c: &mut Ctx) -> Done {
    let url = &c.target.url;
    c.confirm(
        &format!("Stop Resilio Sync at {url}? Syncing stops until it is started again."),
        "not stopped",
    )?;
    let force = either(c.has("force"), "true", "false");
    c.call("shutdown", &[("force", force)])?;
    say!("Resilio Sync is stopping.");
    Ok(())
}

/// Reads a line from the terminal without echoing it (or from a pipe).
fn read_secret(prompt: &str) -> String {
    eprint!("{prompt}");
    let _ = io::stderr().flush();
    let stdin = io::stdin();
    let before = if stdin.is_terminal() {
        tcgetattr(&stdin).ok()
    } else {
        None
    };
    if let Some(before) = &before {
        let mut quiet = before.clone();
        quiet.local_modes.remove(LocalModes::ECHO);
        let _ = tcsetattr(&stdin, OptionalActions::Now, &quiet);
    }
    let mut line = String::new();
    let _ = stdin.read_line(&mut line);
    if let Some(before) = &before {
        let _ = tcsetattr(&stdin, OptionalActions::Now, before);
        eprintln!();
    }
    line.trim_end_matches(['\r', '\n']).to_owned()
}

/// `password [NEWUSER] -y`: change the WebUI login, then the saved one.
fn password(c: &mut Ctx) -> Done {
    let current = c.call("credentials", &[])?;
    let known = text(&current, "username").to_owned();
    let user = c.args.first().cloned().unwrap_or(known);
    if c.args.is_empty() && !c.has("yes") {
        let has = either(flag(&current, "haspassword"), "with", "without");
        say!(
            "WebUI user \"{user}\", {has} a password. To change it: synclensctl password [NEWUSER] -y"
        );
        return Ok(());
    }
    let old = c.target.password.clone();
    if old.is_empty() {
        return Err(
            "the current password is needed; use a saved login, SYNCLENS_PASSWORD or --password-file"
                .into(),
        );
    }
    let new = read_secret("New WebUI password: ");
    if new.is_empty() {
        return Err("no password given".into());
    }
    if new != read_secret("Again: ") {
        return Err("the passwords differ".into());
    }
    c.call(
        "setcred",
        &[("username", &user), ("oldpwd", &old), ("newpwd", &new)],
    )?;
    save_login(&c.target, &user, &new)
        .map_err(|e| format!("the WebUI login changed, but SyncLens could not save it: {e}"))?;
    let known = c.target.instance.is_some();
    let saved = either(known, ", and saved for SyncLens", "");
    say!("WebUI login changed{saved}.");
    Ok(())
}

// ---- identity and licence ------------------------------------------------------

fn identity(c: &mut Ctx) -> Done {
    if c.has("device-link") {
        c.confirm(
            "Create a link that adds a device to this identity? \
             Anyone with it gets every folder of the identity.",
            "no link made",
        )?;
        let link = c.call("connectdevicelink", &[])?;
        say!("{}", cell(&link));
        return Ok(());
    }
    let mut all = object(c.call("useridentity", &[])?);
    all.insert("identity".into(), c.call("getmasterfolder", &[])?);
    c.show(Value::from(all));
    Ok(())
}

/// `devices [--rename PEERID NAME]`
fn devices(c: &mut Ctx) -> Done {
    if c.has("rename") {
        c.need(1..=1, "devices --rename PEERID NEWNAME")?;
        let (id, name) = (c.opt("rename"), c.args[0].clone());
        c.call("renamedevice", &[("peerid", &id), ("name", &name)])?;
        say!("Renamed the device to \"{name}\".");
        return Ok(());
    }
    let value = c.call("getmfdevices", &[])?;
    if c.json {
        c.show(value);
        return Ok(());
    }
    let mut rows = vec![row![
        "NAME",
        "TYPE",
        "ONLINE",
        "LAST SEEN",
        "VERSION",
        "FOLDERS",
        "SYNC USES",
        "FREE",
        "ID"
    ]];
    for d in items(&value) {
        let folders = list(d, "folders");
        let added = folders.iter().filter(|f| flag(f, "added")).count();
        let online = flag(d, "online");
        let seen = when(integer(d, "lastseen"));
        let this = either(flag(d, "self"), " (this)", "");
        rows.push(row![
            format!("{}{this}", text(d, "name")),
            match integer(d, "devicetype") {
                0 => "-",
                1 => "always-on",
                2 => "desktop",
                3 => "mobile",
                _ => "?",
            },
            either(online, "yes", "no"),
            either(online, "now", &seen),
            text(d, "syncversion"),
            format!("{added} of {}", folders.len()),
            human_size(number(d, "usedbysync")),
            human_size(number(d, "freespace")),
            text(d, "id"),
        ]);
    }
    table(&rows);
    Ok(())
}

fn license(c: &mut Ctx) -> Done {
    if c.has("refresh") {
        c.call("forcechecklicense", &[])?;
    }
    let l = c.call("getlicenseinfo", &[])?;
    if c.json {
        c.show(l);
        return Ok(());
    }
    let kind = integer(&l, "type");
    let other = kind.to_string();
    let kind = match kind {
        0 => "none",
        1 => "trial",
        2 => "pro",
        3 => "business",
        4 => "family",
        5 => "pro (lifetime)",
        _ => &other,
    };
    let owner = format!("{} ({})", text(&l, "owner_name"), text(&l, "owner_type"));
    let seats = format!(
        "{} of {}",
        list(&l, "users").len(),
        integer(&l, "max_seats")
    );
    let expires = integer(&l, "expiration_date");
    // 2100 or later stands for a licence that does not expire.
    let forever = expires >= 4_102_444_800;
    table(&[
        row!["type", kind],
        row!["valid", either(flag(&l, "valid"), "yes", "no")],
        row!["owner", owner],
        row!["seats", seats],
        row!["bought", when(integer(&l, "purchase_date"))],
        row!["expires", either(forever, "never", &when(expires))],
    ]);
    Ok(())
}
