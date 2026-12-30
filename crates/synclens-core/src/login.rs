//! Saved WebUI logins: the user name is in `SyncLens.conf`, the password in
//! the desktop's keyring (Secret Service: `KWallet`, GNOME Keyring).

use oo7::{Item, Keyring, XDG_SCHEMA_ATTRIBUTE};
use url::Url;

use crate::links::same_origin;
use crate::settings::Settings;

/// The libsecret schema name of saved passwords, unchanged since before 0.4.0.
const SCHEMA: &str = "io.synclens.webui-credential";

#[derive(Clone, PartialEq, Eq)]
pub struct Login {
    pub username: String,
    pub password: String,
}

/// The URL a login is saved under. Requests to the instance share its URL;
/// any other origin gets its own key, so the instance's password never goes
/// to another host.
pub fn key(instance: &str, request: &str) -> String {
    if same_origin(instance, request) {
        return instance.to_owned();
    }
    Url::parse(request).map_or_else(
        |_| request.to_owned(),
        |url| url.origin().ascii_serialization(),
    )
}

/// The saved login for a [`key`], if there is one. Blocks, and the desktop may
/// ask to unlock the keyring, so call it off the GUI thread.
pub fn load(settings: &Settings, key: &str) -> Result<Option<Login>, String> {
    let Some(username) = settings.username(key) else {
        return Ok(None);
    };
    let password = run(password(key))?;
    Ok(password.map(|password| Login { username, password }))
}

async fn password(key: &str) -> oo7::Result<Option<String>> {
    let keyring = Keyring::new().await?;
    let attributes = [("url", key), (XDG_SCHEMA_ATTRIBUTE, SCHEMA)];
    let items = keyring.search_items(&attributes).await?;
    let Some(item) = items.first() else {
        return Ok(None);
    };
    unlocked_secret(item).await.map(Some)
}

fn label(key: &str) -> String {
    format!("SyncLens WebUI credentials ({key})")
}

/// Saves a password for a [`key`]; the user name goes in the settings
/// ([`Settings::set_username`]). Blocks like [`load`].
pub fn save(key: &str, password: &str) -> Result<(), String> {
    run(async {
        let keyring = Keyring::new().await?;
        keyring.unlock().await?;
        let attributes = [("url", key), (XDG_SCHEMA_ATTRIBUTE, SCHEMA)];
        keyring
            .create_item(&label(key), &attributes, password, true)
            .await
    })
}

/// Forgets the password for a [`key`]. Blocks like [`load`].
pub fn clear(key: &str) -> Result<(), String> {
    run(async {
        let keyring = Keyring::new().await?;
        let attributes = [("url", key), (XDG_SCHEMA_ATTRIBUTE, SCHEMA)];
        for item in keyring.search_items(&attributes).await? {
            item.delete().await?;
        }
        Ok(())
    })
}

fn run<T>(work: impl Future<Output = oo7::Result<T>>) -> Result<T, String> {
    crate::block_on(work).map_err(|e| format!("keyring: {e}"))
}

async fn unlocked_secret(item: &Item) -> oo7::Result<String> {
    if item.is_locked().await? {
        item.unlock().await?;
    }
    let secret = item.secret().await?;
    Ok(String::from_utf8_lossy(secret.as_bytes()).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys() {
        let ui = "http://127.0.0.1:8888/gui/";
        assert_eq!(key(ui, "http://127.0.0.1:8888/gui/token.html"), ui);
        assert_eq!(
            key(ui, "https://other.example:8443/a?b#c"),
            "https://other.example:8443"
        );
        assert_eq!(
            key(ui, "http://127.0.0.1:9999/gui/"),
            "http://127.0.0.1:9999"
        );
    }

    #[test]
    fn no_username_needs_no_keyring() {
        assert!(matches!(load(&Settings::default(), "http://x/"), Ok(None)));
    }

    /// Needs a desktop session and a saved login.
    #[test]
    #[ignore = "reads this machine's real keyring"]
    fn finds_the_saved_login() {
        let settings = Settings::load(&crate::settings::config_dir());
        let url = settings.default_instance().url;
        let login = load(&settings, &key(&url, &url)).unwrap().unwrap();
        assert!(!login.username.is_empty() && !login.password.is_empty());
        assert!(password_for_unsaved_url_is_none());
    }

    fn password_for_unsaved_url_is_none() -> bool {
        let settings = Settings::parse("[auth]\nusername=x\n");
        matches!(load(&settings, "http://unsaved.invalid/"), Ok(None))
    }
}
