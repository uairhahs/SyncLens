//! Which instance a call goes to, its login, and explaining a failed call.

use std::fs;
use std::io::{self, BufRead, BufReader};
use std::net::IpAddr;

use serde_json::Value;
use synclens_core::client::{Cause, Client, gui_url};
use synclens_core::login::{self, Login};
use synclens_core::settings::{Instance, Settings, config_dir};

use crate::options::Options;
use crate::output::{either, table};
use crate::{Done, fail};

#[derive(Default)]
pub struct Target {
    pub url: String,
    pub username: String,
    pub password: String,
    /// The saved instance this is, if any (also when --url names its URL).
    pub instance: Option<Instance>,
    /// Where the password came from: "saved", an environment variable, an
    /// option, or empty when there is none.
    pub login_source: &'static str,
}

fn normal(url: &str) -> String {
    gui_url(url).map_or_else(|_| url.to_owned(), String::from)
}

/// True when two WebUI URLs are on the same server (scheme and host), so a
/// login saved for one may be sent to the other. The port may differ: that is
/// the same Resilio after a change of WebUI port.
fn same_host(a: &str, b: &str) -> bool {
    match (gui_url(a), gui_url(b)) {
        (Ok(a), Ok(b)) => a.scheme() == b.scheme() && a.host() == b.host(),
        _ => false,
    }
}

/// The login SyncLens saved for an instance URL. It is kept under the URL as
/// typed, usually ending in /gui/.
fn saved_login(settings: &Settings, url: &str) -> Option<Login> {
    let load = |url: &str| {
        login::load(settings, url).unwrap_or_else(|e| {
            fail(&format!("note: {e}"));
            None
        })
    };
    let gui = normal(url);
    load(url).or_else(|| if gui == url { None } else { load(&gui) })
}

/// Finds a saved instance by id or name. An id match wins; a name must match
/// exactly one instance.
fn find_instance(settings: &Settings, want: &str) -> Result<Instance, String> {
    let mut instances = settings.instances();
    if let Some(at) = instances.iter().position(|i| i.id == want) {
        return Ok(instances.remove(at));
    }
    let name = want.to_lowercase();
    instances.retain(|i| i.name.to_lowercase() == name);
    match instances.len() {
        0 => Err(format!(
            "no SyncLens instance named \"{want}\" (see `instances`)"
        )),
        1 => Ok(instances.remove(0)),
        n => Err(format!(
            "{n} SyncLens instances are named \"{want}\"; use the id from `instances`"
        )),
    }
}

/// The WebUI URLs of the Resilio Sync processes on this computer, from the
/// --config file each was started with (Resilio's default when there is none).
/// Best effort: a process or config this user cannot read is skipped.
fn local_web_uis() -> Vec<String> {
    let mut urls: Vec<String> = Vec::new();
    for entry in fs::read_dir("/proc").into_iter().flatten().flatten() {
        let dir = entry.path();
        let pid = entry.file_name().to_string_lossy().parse::<u32>();
        let name = fs::read_to_string(dir.join("comm")).unwrap_or_default();
        if pid.is_err() || name.trim() != "rslsync" {
            continue;
        }
        if let Ok(command) = fs::read(dir.join("cmdline"))
            && let Some(url) = web_ui_of(&command)
            && !urls.contains(&url)
        {
            urls.push(url);
        }
    }
    urls
}

fn web_ui_of(command: &[u8]) -> Option<String> {
    let args: Vec<_> = command
        .split(|&b| b == 0)
        .map(String::from_utf8_lossy)
        .collect();
    let config = args.iter().enumerate().find_map(|(i, arg)| {
        if arg == "--config" {
            args.get(i + 1).map(ToString::to_string)
        } else {
            arg.strip_prefix("--config=").map(str::to_owned)
        }
    });
    let webui = match config {
        Some(path) => {
            let text = fs::read_to_string(path).ok()?;
            let json: Value = serde_json::from_str(&text).unwrap_or_default();
            json["webui"].clone()
        }
        None => Value::Null,
    };
    let listen = webui["listen"].as_str().unwrap_or("127.0.0.1:8888");
    let scheme = either(webui["force_https"] == true, "https", "http");
    let (host, port) = listen.rsplit_once(':')?;
    let host = match host {
        "" | "0.0.0.0" | "::" | "[::]" => "127.0.0.1".to_owned(),
        host if host.contains(':') && !host.starts_with('[') => format!("[{host}]"),
        host => host.to_owned(),
    };
    Some(format!("{scheme}://{host}:{port}/gui/"))
}

fn is_local(url: &str) -> bool {
    let Ok(url) = gui_url(url) else { return false };
    let host = url.host_str().unwrap_or_default();
    host == "localhost"
        || host
            .trim_matches(['[', ']'])
            .parse()
            .is_ok_and(|ip: IpAddr| ip.is_loopback())
}

fn shell_quote(text: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "_.:/@-".contains(c);
    if !text.is_empty() && text.chars().all(plain) {
        return text.to_owned();
    }
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// `instances [set-url INSTANCE URL]`
pub fn instances(args: &[String]) -> Done {
    match args {
        [] => {
            list_instances();
            Ok(())
        }
        [command, rest @ ..] if command == "set-url" => set_url(rest),
        [command, ..] => Err(format!(
            "unknown instances command \"{command}\" (see --help)"
        )),
    }
}

fn list_instances() {
    let settings = Settings::load(&config_dir());
    let default = settings.default_instance().id;
    let mut rows = vec![row!["", "NAME", "URL", "LOGIN", "ID"]];
    for i in settings.instances() {
        let saved = saved_login(&settings, &i.url).is_some();
        rows.push(row![
            either(i.id == default, "*", ""),
            i.name,
            i.url,
            either(saved, "saved", "none"),
            i.id,
        ]);
    }
    table(&rows);
}

/// Moves an instance to a new WebUI URL, and its saved login with it when the
/// new URL is on the same host. Then checks it.
fn set_url(args: &[String]) -> Done {
    let [name, typed] = args else {
        return Err("instances set-url needs an instance (name or id) and a URL".into());
    };
    let mut settings = Settings::load(&config_dir());
    let mut instance = find_instance(&settings, name)?;
    let typed = typed.trim();
    if !typed.starts_with("http://") && !typed.starts_with("https://") {
        return Err(format!(
            "expected an http:// or https:// URL, got \"{typed}\""
        ));
    }
    let new = String::from(gui_url(typed)?);
    let old = std::mem::replace(&mut instance.url, new.clone());
    let shown = instance.name.clone();
    if normal(&old) == new {
        say!("Instance \"{shown}\" is already at {new}.");
        return Ok(());
    }

    let login = saved_login(&settings, &old);
    let mut list = settings.instances();
    for known in &mut list {
        if known.id == instance.id {
            known.url.clone_from(&new);
        }
    }
    settings.set_instances(&list);

    let mut target = Target {
        url: new.clone(),
        instance: Some(instance),
        ..Target::default()
    };
    let note = match login {
        Some(login) if same_host(&old, &new) => match login::save(&new, &login.password) {
            Ok(()) => {
                settings.set_username(&new, &login.username);
                // Another instance may still use the old URL's login.
                if !list.iter().any(|i| normal(&i.url) == normal(&old)) {
                    forget(&mut settings, &old);
                }
                target.username = login.username;
                target.password = login.password;
                target.login_source = "saved";
                "its saved login moved with it".to_owned()
            }
            Err(e) => format!("its saved login could not move ({e}); log in again in SyncLens"),
        },
        Some(_) => "its saved login stays with the old URL, because a password is \
                    never sent to another host; log in again in SyncLens"
            .to_owned(),
        None => "it has no saved login".to_owned(),
    };
    say!("Instance \"{shown}\" now at {new} (was {old}); {note}.");
    say!("Restart SyncLens if it is running, so it opens the new URL.");

    let mut client = Client::new(&new, &target.username, &target.password)?;
    match client.call("version", &[]) {
        Ok(reply) => {
            let version = reply["value"].as_str().unwrap_or_default();
            say!("Checked: Resilio Sync {version} answers there.");
            Ok(())
        }
        Err(e) => {
            fail(&format!("saved, but the check failed: {e}"));
            explain_failure(client.failure(), &target);
            Err(String::new())
        }
    }
}

fn forget(settings: &mut Settings, url: &str) {
    for url in [url.to_owned(), normal(url)] {
        settings.clear_username(&url);
        if let Err(e) = login::clear(&url) {
            fail(&format!("note: {e}"));
        }
    }
}

pub fn resolve(options: &Options) -> Result<Target, String> {
    let settings = Settings::load(&config_dir());
    let mut target = Target::default();
    let by_url = options.has("url");
    if !by_url || options.has("instance") {
        let instance = if options.has("instance") {
            find_instance(&settings, options.get("instance"))?
        } else {
            settings.default_instance()
        };
        target.url.clone_from(&instance.url);
        target.instance = Some(instance);
    }

    // Where the saved login, if any, is kept.
    let mut login_url = target.url.clone();
    if by_url {
        options.get("url").clone_into(&mut target.url);
        if let Some(instance) = &target.instance {
            if !same_host(&instance.url, &target.url) {
                return Err(format!(
                    "{} is not on the same host as instance \"{}\" ({}), so its saved login is \
                     not sent there; drop --instance and pass --user",
                    target.url, instance.name, instance.url
                ));
            }
        } else {
            // A saved instance at this URL lends its name and login.
            login_url.clone_from(&target.url);
            let gui = gui_url(&target.url)?;
            let mut known = settings.instances().into_iter();
            if let Some(instance) = known.find(|i| gui_url(&i.url).as_ref() == Ok(&gui)) {
                login_url.clone_from(&instance.url);
                target.instance = Some(instance);
            }
        }
    }

    let env = |name| std::env::var(name).unwrap_or_default();
    let env_password = env("SYNCLENS_PASSWORD");
    let given = !env_password.is_empty() || options.has("password-file");
    // With both given, the keyring need not be asked.
    let saved = if given && options.has("user") {
        None
    } else {
        saved_login(&settings, &login_url)
    };
    target.username = if options.has("user") {
        options.get("user").to_owned()
    } else {
        saved
            .as_ref()
            .map_or_else(|| env("SYNCLENS_USER"), |login| login.username.clone())
    };
    if !env_password.is_empty() {
        target.password = env_password;
        target.login_source = "SYNCLENS_PASSWORD";
    } else if options.has("password-file") {
        target.password = read_password(options.get("password-file"))?;
        target.login_source = "--password-file";
    } else if let Some(saved) = saved
        && saved.username == target.username
    {
        target.password = saved.password;
        target.login_source = "saved";
    }
    Ok(target)
}

/// The file's first line.
fn read_password(path: &str) -> Result<String, String> {
    let mut line = String::new();
    let read = if path == "-" {
        io::stdin().read_line(&mut line)
    } else {
        fs::File::open(path).and_then(|file| BufReader::new(file).read_line(&mut line))
    };
    read.map_err(|e| format!("cannot read {path}: {e}"))?;
    Ok(line.trim().to_owned())
}

/// Saves a new password for an instance (after `password`).
pub fn save_login(target: &Target, username: &str, password: &str) -> Result<(), String> {
    let Some(instance) = &target.instance else {
        return Ok(());
    };
    Settings::load(&config_dir()).set_username(&instance.url, username);
    login::save(&instance.url, password)
}

/// After a failed call, says which instance and URL it went to and, for a
/// refused connection or login, what is likely wrong and how to fix it.
pub fn explain_failure(cause: Option<Cause>, target: &Target) {
    let refused = match cause {
        Some(Cause::Status(401)) => true,
        Some(Cause::NoServer | Cause::Timeout | Cause::Network) => false,
        Some(Cause::Status(_)) | None => return,
    };
    let gui = normal(&target.url);
    let name = target.instance.as_ref().map(|i| i.name.as_str());
    let shown = name.map_or("none".to_owned(), |name| format!("\"{name}\""));
    eprintln!("  instance: {shown} at {gui}");

    if refused {
        explain_login(target);
    } else if cause == Some(Cause::NoServer) && is_local(&gui) {
        let mut found = local_web_uis();
        found.retain(|url| *url != gui);
        let Some(first) = found.first() else {
            eprintln!(
                "  No other Resilio Sync WebUI found on this computer (no rslsync process\n  \
                 this user can read). Is Resilio Sync running?"
            );
            return;
        };
        let all = found.join(", ");
        eprintln!("  Resilio Sync on this computer serves its WebUI at {all}.");
        match name {
            Some(name) => eprintln!(
                "  To point the instance there:\n    synclensctl instances set-url {} {first}",
                shell_quote(name)
            ),
            None => eprintln!("  Pass --url {first} instead."),
        }
    }
}

fn explain_login(target: &Target) {
    match target.login_source {
        "saved" => eprintln!(
            "  Its saved login was refused. Log in again in SyncLens, or pass --user with\n  \
             SYNCLENS_PASSWORD or --password-file."
        ),
        "" => {
            let settings = Settings::load(&config_dir());
            let id = target.instance.as_ref().map(|i| i.id.as_str());
            let mut lenders = settings.instances();
            lenders.retain(|i| {
                Some(i.id.as_str()) != id
                    && same_host(&i.url, &target.url)
                    && saved_login(&settings, &i.url).is_some()
            });
            if lenders.is_empty() {
                eprintln!(
                    "  There is no saved login for this URL. Pass --user with SYNCLENS_PASSWORD \
                     or --password-file,\n  or log in once in SyncLens."
                );
                return;
            }
            eprint!("  There is no saved login for this URL");
            for i in lenders {
                eprint!(
                    ".\n  Instance \"{}\" ({}) on the same host has one; to use it here, add\n    \
                     --instance {}",
                    i.name,
                    i.url,
                    shell_quote(&i.name)
                );
            }
            eprintln!();
        }
        source => eprintln!(
            "  The password from {source} was refused for user \"{}\".",
            target.username
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts() {
        assert!(same_host("http://A:1/gui/", "http://a:2"));
        assert!(!same_host("http://a", "https://a") && !same_host("http://a", "http://b"));
        assert!(is_local("http://localhost:1/") && is_local("http://[::1]:1/"));
        assert!(!is_local("http://example.org/"));
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
        assert_eq!(shell_quote("a.b"), "a.b");
    }

    #[test]
    fn instances_by_id_or_name() {
        let settings = Settings::parse(
            "[instances]\na\\name=One\na\\url=http://x/\nb\\name=two\nb\\url=http://y/\n\
             c\\name=Two\nc\\url=http://z/\norder=a, b, c\n",
        );
        assert_eq!(find_instance(&settings, "one").unwrap().id, "a");
        assert_eq!(find_instance(&settings, "c").unwrap().id, "c");
        let error = find_instance(&settings, "TWO").unwrap_err();
        assert!(error.starts_with("2 "));
        assert!(find_instance(&settings, "x").is_err());
    }

    #[test]
    fn web_ui_from_a_command_line() {
        let default = web_ui_of(b"rslsync\0").unwrap();
        assert_eq!(default, "http://127.0.0.1:8888/gui/");
        let path = std::env::temp_dir().join(format!("synclensctl-conf-{}", std::process::id()));
        fs::write(
            &path,
            r#"{"webui":{"listen":"0.0.0.0:9","force_https":true}}"#,
        )
        .unwrap();
        let command = format!("rslsync\0--config\0{}\0", path.display());
        let url = web_ui_of(command.as_bytes());
        fs::remove_file(&path).unwrap();
        assert_eq!(url.unwrap(), "https://127.0.0.1:9/gui/");
        assert_eq!(web_ui_of(b"rslsync\0--config=/no/such\0"), None);
    }
}
