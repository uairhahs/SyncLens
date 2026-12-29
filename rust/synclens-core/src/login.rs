//! Saved WebUI logins: the user name is in `SyncLens.conf`, the password in
//! the desktop's keyring (Secret Service: `KWallet`, GNOME Keyring).

use oo7::{Item, Keyring, XDG_SCHEMA_ATTRIBUTE};
use url::Url;

use crate::links::same_origin;
use crate::settings::Settings;

/// The libsecret schema name the C++ app saves passwords under.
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
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let password = runtime
        .block_on(password(key))
        .map_err(|e| format!("keyring: {e}"))?;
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

    /// Needs a desktop session and a login saved by the C++ app.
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
