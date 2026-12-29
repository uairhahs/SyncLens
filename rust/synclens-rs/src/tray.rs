//! The tray icon, drawn by the desktop from its status and menu.

use std::env;

use ksni::menu::{MenuItem, StandardItem};
use ksni::{ToolTip, Tray};
use synclens_core::health::Health;

pub enum Event {
    /// Carries the Wayland token that lets the window take focus.
    Open(Option<String>),
    Reconnect,
    Quit,
}

pub struct SyncTray {
    pub name: String,
    pub health: Health,
    pub send: Box<dyn Fn(Event) + Send>,
}

fn item(
    label: &str,
    event: impl Fn(Option<String>) -> Event + Send + 'static,
) -> MenuItem<SyncTray> {
    StandardItem {
        label: label.to_owned(),
        activate: Box::new(move |tray: &mut SyncTray, token| (tray.send)(event(token))),
        ..Default::default()
    }
    .into()
}

impl Tray for SyncTray {
    fn id(&self) -> String {
        "synclens-rs".to_owned()
    }

    fn title(&self) -> String {
        "SyncLens".to_owned()
    }

    fn icon_name(&self) -> String {
        match self.health {
            Health::Running => "synclens-tray-healthy",
            Health::Unknown => "synclens-tray-connecting",
            Health::Stopped => "synclens-tray-stopped",
            Health::Unreachable => "synclens-tray-error",
        }
        .to_owned()
    }

    /// The icons installed next to this binary, for when its prefix is not
    /// one the desktop searches.
    fn icon_theme_path(&self) -> String {
        env::current_exe()
            .ok()
            .and_then(|exe| Some(exe.parent()?.parent()?.join("share/icons")))
            .filter(|dir| dir.is_dir())
            .map(|dir| dir.display().to_string())
            .unwrap_or_default()
    }

    fn tool_tip(&self) -> ToolTip {
        ToolTip {
            title: format!("SyncLens - {}: {}", self.name, self.health.label()),
            ..Default::default()
        }
    }

    fn activate(&mut self, _x: i32, _y: i32, token: Option<String>) {
        (self.send)(Event::Open(token));
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            item("Open SyncLens", Event::Open),
            item("Reconnect", |_| Event::Reconnect),
            MenuItem::Separator,
            item("Quit", |_| Event::Quit),
        ]
    }
}
