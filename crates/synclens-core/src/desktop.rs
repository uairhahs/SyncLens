//! Desktop services over D-Bus: notifications and the file manager.

use std::collections::HashMap;
use std::path::Path;
use std::{io, thread};

use futures_util::StreamExt;
use url::Url;
use zbus::{Connection, MatchRule, MessageStream, OwnedVariant, Variant, message};

use crate::block_on;

const NOTIFICATIONS: &str = "org.freedesktop.Notifications";
const NOTIFICATIONS_PATH: &str = "/org/freedesktop/Notifications";

/// Shows a notification. `clicked` runs on a background thread when the user
/// clicks it, with the Wayland token that lets a window take focus.
pub fn notify(
    title: &str,
    message: &str,
    desktop_entry: &str,
    clicked: impl FnOnce(Option<String>) + Send + 'static,
) {
    let (title, message) = (title.to_owned(), message.to_owned());
    let entry = desktop_entry.to_owned();
    thread::spawn(move || match block_on(show(&title, &message, &entry)) {
        Ok(Some(token)) => clicked(token),
        Ok(None) => {}
        Err(e) => eprintln!("SyncLens: cannot show a notification: {e}"),
    });
}

/// `Some` when it was clicked; `None` when it closed.
async fn show(title: &str, message: &str, entry: &str) -> zbus::Result<Option<Option<String>>> {
    let bus = Connection::session().await?;
    let rule = MatchRule::builder()
        .msg_type(message::Type::Signal)
        .interface(NOTIFICATIONS)
        .path(NOTIFICATIONS_PATH)
        .build()?;
    // Before the call, so a quick answer is not missed.
    let mut signals = MessageStream::for_match_rule(rule, &bus, None).await?;
    let hints = HashMap::from([("desktop-entry", Variant::from(entry))]);
    let id: u32 = bus
        .call_method(
            Some(NOTIFICATIONS),
            NOTIFICATIONS_PATH,
            Some(NOTIFICATIONS),
            "Notify",
            &(
                "SyncLens",
                0_u32,
                "synclens",
                title,
                escape(message),
                ["default", "Open"].as_slice(),
                hints,
                -1_i32,
            ),
        )
        .await?
        .body()
        .deserialize()?;
    let mut token = None;
    while let Some(signal) = signals.next().await {
        let signal = signal?;
        let header = signal.header();
        let member = header.member().map(|m| m.as_str().to_owned());
        let body = signal.body();
        match member.as_deref() {
            Some("ActivationToken") => {
                if let Ok((its_id, its_token)) = body.deserialize::<(u32, String)>()
                    && its_id == id
                {
                    token = Some(its_token);
                }
            }
            Some("ActionInvoked") => {
                if body
                    .deserialize::<(u32, String)>()
                    .is_ok_and(|(its_id, _)| its_id == id)
                {
                    return Ok(Some(token));
                }
            }
            Some("NotificationClosed")
                if body
                    .deserialize::<(u32, u32)>()
                    .is_ok_and(|(its_id, _)| its_id == id) =>
            {
                return Ok(None);
            }
            _ => {}
        }
    }
    Ok(None)
}

/// Notification bodies may be read as markup.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Shows the desktop's own file dialog, through its portal, and returns the
/// chosen paths; none when cancelled. Blocks. `Err` means there is no portal.
pub fn choose_paths(folders: bool, multiple: bool, start: &str) -> Result<Vec<String>, String> {
    block_on(ask_portal(folders, multiple, start))
}

async fn ask_portal(folders: bool, multiple: bool, start: &str) -> zbus::Result<Vec<String>> {
    const REQUEST: &str = "org.freedesktop.portal.Request";
    let bus = Connection::session().await?;
    // The answer comes from an object named after us and this token.
    let token = "synclens";
    let name = bus.unique_name().map(ToString::to_string);
    let name = name.unwrap_or_default().replace(':', "").replace('.', "_");
    let rule = MatchRule::builder()
        .msg_type(message::Type::Signal)
        .interface(REQUEST)
        .member("Response")
        .path(format!(
            "/org/freedesktop/portal/desktop/request/{name}/{token}"
        ))
        .build()?;
    // Before the call, so a quick answer is not missed.
    let mut answers = MessageStream::for_match_rule(rule, &bus, None).await?;

    let mut options = HashMap::from([
        ("handle_token", Variant::from(token)),
        ("multiple", Variant::from(multiple)),
        ("directory", Variant::from(folders)),
    ]);
    if Path::new(start).is_dir() {
        let mut start = start.as_bytes().to_vec();
        start.push(0);
        options.insert("current_folder", Variant::from(start));
    }
    let title = if folders {
        "Choose a Folder"
    } else {
        "Choose Files"
    };
    bus.call_method(
        Some("org.freedesktop.portal.Desktop"),
        "/org/freedesktop/portal/desktop",
        Some("org.freedesktop.portal.FileChooser"),
        "OpenFile",
        &("", title, options),
    )
    .await?;

    let Some(answer) = answers.next().await else {
        return Ok(Vec::new());
    };
    let answer = answer?;
    let body = answer.body();
    let (code, mut results): (u32, HashMap<String, OwnedVariant>) = body.deserialize()?;
    let uris: Vec<String> = match results.remove("uris") {
        Some(uris) if code == 0 => uris.try_into()?,
        _ => Vec::new(),
    };
    Ok(uris.iter().filter_map(|uri| local_path(uri)).collect())
}

/// The path of a `file:` URL.
pub fn local_path(url: &str) -> Option<String> {
    let path = Url::parse(url).ok()?.to_file_path().ok()?;
    Some(path.display().to_string())
}

/// What opening a path from the WebUI means. A file is never opened or run,
/// only shown in its folder.
#[derive(Debug, PartialEq, Eq)]
pub enum Target {
    Folder(String),
    File { file: String, folder: String },
}

pub fn file_url(path: &Path) -> io::Result<String> {
    Url::from_file_path(path)
        .map(String::from)
        .map_err(|()| io::Error::other("not an absolute path"))
}

/// The URLs for a path, or an error if it does not exist here.
pub fn target(path: &str) -> io::Result<Target> {
    let path = Path::new(path);
    if !path.is_absolute() {
        return Err(io::Error::other("not an absolute path"));
    }
    let real = path.canonicalize()?;
    if real.is_dir() {
        return Ok(Target::Folder(file_url(&real)?));
    }
    Ok(Target::File {
        file: file_url(&real)?,
        folder: file_url(path.parent().unwrap_or(path))?,
    })
}

/// Shows a file selected in its folder, through the interface Dolphin,
/// Nautilus, Nemo, Thunar and others share. Blocks.
pub fn show_in_folder(file_url: &str) -> Result<(), String> {
    block_on(async {
        Connection::session()
            .await?
            .call_method(
                Some("org.freedesktop.FileManager1"),
                "/org/freedesktop/FileManager1",
                Some("org.freedesktop.FileManager1"),
                "ShowItems",
                &([file_url].as_slice(), ""),
            )
            .await
    })
    .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets() {
        assert_eq!(
            target("/proc/..").unwrap(),
            Target::Folder("file:///".into())
        );
        let exe = std::env::current_exe().unwrap();
        let Target::File { file, folder } = target(exe.to_str().unwrap()).unwrap() else {
            panic!("a file");
        };
        assert!(file.starts_with(&folder));
        assert!(target("relative").is_err() && target("/no/such/path").is_err());
    }

    #[test]
    fn markup() {
        assert_eq!(escape("a <b> & c"), "a &lt;b&gt; &amp; c");
    }
}
