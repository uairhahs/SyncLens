//! The tray icon, drawn by the desktop from its status and menu: one for the
//! whole app, whatever the number of instances.

use std::path::{Path, PathBuf};
use std::{env, fs, io};

use ksni::menu::{MenuItem, StandardItem};
use ksni::{ToolTip, Tray};
use synclens_core::health::Health;
use synclens_core::single::runtime_dir;

use crate::ID;

pub enum Event {
    /// Carries the Wayland token that lets the window take focus.
    Open(String, Option<String>),
    Refresh(String),
    Reconnect(String),
    Quit,
}

pub struct Entry {
    pub id: String,
    pub name: String,
    pub health: Health,
}

pub struct SyncTray {
    pub entries: Vec<Entry>,
    pub default: String,
    pub icons: Option<PathBuf>,
    pub send: Box<dyn Fn(Event) + Send>,
}

/// Higher is worse.
fn severity(health: Health) -> u8 {
    match health {
        Health::Running => 0,
        Health::Unknown => 1,
        Health::Stopped => 2,
        Health::Unreachable => 3,
    }
}

fn icon_name(health: Health) -> &'static str {
    match health {
        Health::Running => "synclens-tray-healthy",
        Health::Unknown => "synclens-tray-connecting",
        Health::Stopped => "synclens-tray-stopped",
        Health::Unreachable => "synclens-tray-error",
    }
}

const ICONS: [(&str, &str); 4] = [
    (
        "synclens-tray-healthy",
        include_str!("../../../resources/icons/synclens-tray-healthy.svg"),
    ),
    (
        "synclens-tray-connecting",
        include_str!("../../../resources/icons/synclens-tray-connecting.svg"),
    ),
    (
        "synclens-tray-stopped",
        include_str!("../../../resources/icons/synclens-tray-stopped.svg"),
    ),
    (
        "synclens-tray-error",
        include_str!("../../../resources/icons/synclens-tray-error.svg"),
    ),
];

/// A folder the desktop can load the icons from, for when it does not find
/// them in the ones it searches: the icons installed next to this binary, or
/// copies of the bundled ones.
pub fn icon_dir() -> io::Result<PathBuf> {
    let in_theme = |name: &str| Path::new("hicolor/scalable/status").join(format!("{name}.svg"));
    let installed = env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.parent()?.join("share/icons")))
        .filter(|dir| dir.join(in_theme(ICONS[0].0)).is_file());
    if let Some(dir) = installed {
        return Ok(dir);
    }
    let dir = runtime_dir()?.join(format!("{ID}-icons"));
    fs::create_dir_all(dir.join(in_theme("")).with_file_name(""))?;
    for (name, svg) in ICONS {
        fs::write(dir.join(in_theme(name)), svg)?;
        // Some desktops look for the file itself.
        fs::write(dir.join(format!("{name}.svg")), svg)?;
    }
    Ok(dir)
}

/// A filled circle in the colour of the tray icon's centre mark
/// (`resources/icons/generate_icons.py`), as a PNG.
fn status_dot(health: Health) -> Vec<u8> {
    const SIZE: u8 = 32;
    let [r, g, b] = match health {
        Health::Running => [0x02, 0xFD, 0xC2],
        Health::Unknown => [0xFB, 0xBF, 0x24],
        Health::Stopped => [0x60, 0xA5, 0xFA],
        Health::Unreachable => [0xF8, 0x71, 0x71],
    };
    let centre = f32::from(SIZE) / 2.0;
    let mut pixels = Vec::new();
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (dx, dy) = (f32::from(x) + 0.5 - centre, f32::from(y) + 0.5 - centre);
            // Half a pixel either side of the edge is blended.
            let inside = (centre / 2.0 - dx.hypot(dy) + 0.5).clamp(0.0, 1.0);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let alpha = (inside * 255.0) as u8;
            pixels.extend([r, g, b, alpha]);
        }
    }
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, SIZE.into(), SIZE.into());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let written = encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(&pixels));
    // Without its icon the entry still names the state.
    if written.is_ok() { png } else { Vec::new() }
}

fn item(
    label: &str,
    event: impl Fn(Option<String>) -> Event + Send + 'static,
) -> StandardItem<SyncTray> {
    StandardItem {
        // A single underscore would mark a shortcut key.
        label: label.replace('_', "__"),
        activate: Box::new(move |tray: &mut SyncTray, token| (tray.send)(event(token))),
        ..Default::default()
    }
}

impl SyncTray {
    fn worst(&self) -> Health {
        let states = self.entries.iter().map(|entry| entry.health);
        states
            .max_by_key(|health| severity(*health))
            .unwrap_or(Health::Unknown)
    }
}

impl Tray for SyncTray {
    fn id(&self) -> String {
        ID.to_owned()
    }

    fn title(&self) -> String {
        "SyncLens".to_owned()
    }

    fn icon_name(&self) -> String {
        icon_name(self.worst()).to_owned()
    }

    fn icon_theme_path(&self) -> String {
        let dir = self.icons.as_ref();
        dir.map(|dir| dir.display().to_string()).unwrap_or_default()
    }

    fn tool_tip(&self) -> ToolTip {
        let line = |entry: &Entry| format!("{}: {}", entry.name, entry.health.label());
        let (title, description) = match self.entries.as_slice() {
            [only] => (format!("SyncLens - {}", line(only)), String::new()),
            all => (
                "SyncLens".to_owned(),
                all.iter().map(line).collect::<Vec<_>>().join("\n"),
            ),
        };
        ToolTip {
            title,
            description,
            ..Default::default()
        }
    }

    /// Opens the default instance; the menu reaches the others.
    fn activate(&mut self, _x: i32, _y: i32, token: Option<String>) {
        (self.send)(Event::Open(self.default.clone(), token));
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let mut menu: Vec<MenuItem<Self>> = Vec::new();
        if let [only] = self.entries.as_slice() {
            let ids = [only.id.clone(), only.id.clone(), only.id.clone()];
            let [open, refresh, reconnect] = ids;
            menu.push(item("Open SyncLens", move |t| Event::Open(open.clone(), t)).into());
            menu.push(item("Refresh Status", move |_| Event::Refresh(refresh.clone())).into());
            menu.push(item("Reconnect", move |_| Event::Reconnect(reconnect.clone())).into());
        } else {
            for entry in &self.entries {
                let mut label = format!("{} - {}", entry.name, entry.health.label());
                if entry.id == self.default {
                    label += " (default)";
                }
                let id = entry.id.clone();
                let open = item(&label, move |token| Event::Open(id.clone(), token));
                menu.push(
                    StandardItem {
                        icon_data: status_dot(entry.health),
                        ..open
                    }
                    .into(),
                );
            }
        }
        menu.push(MenuItem::Separator);
        menu.push(item("Quit", |_| Event::Quit).into());
        menu
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tray(states: &[(&str, Health)]) -> SyncTray {
        let entry = |(name, health): &(&str, Health)| Entry {
            id: (*name).to_owned(),
            name: (*name).to_owned(),
            health: *health,
        };
        SyncTray {
            entries: states.iter().map(entry).collect(),
            default: "a_b".to_owned(),
            icons: None,
            send: Box::new(|_| {}),
        }
    }

    fn labels(tray: &SyncTray) -> Vec<String> {
        let label = |item| match item {
            MenuItem::Standard(item) => Some(item.label),
            _ => None,
        };
        tray.menu().into_iter().filter_map(label).collect()
    }

    #[test]
    fn one_instance() {
        let tray = tray(&[("Home", Health::Running)]);
        let expected = ["Open SyncLens", "Refresh Status", "Reconnect", "Quit"];
        assert_eq!(labels(&tray), expected);
        assert_eq!(tray.icon_name(), "synclens-tray-healthy");
        assert_eq!(tray.tool_tip().title, "SyncLens - Home: Running");
    }

    #[test]
    fn several_instances() {
        let tray = tray(&[("a_b", Health::Running), ("c", Health::Stopped)]);
        let expected = ["a__b - Running (default)", "c - Stopped", "Quit"];
        assert_eq!(labels(&tray), expected);
        assert_eq!(tray.icon_name(), "synclens-tray-stopped");
        assert_eq!(tray.tool_tip().description, "a_b: Running\nc: Stopped");
    }

    #[test]
    fn dots_are_pngs() {
        let dot = status_dot(Health::Running);
        let mut reader = png::Decoder::new(io::Cursor::new(&dot))
            .read_info()
            .unwrap();
        let mut pixels = vec![0; 32 * 32 * 4];
        reader.next_frame(&mut pixels).unwrap();
        assert_eq!(pixels[..4], [0x02, 0xFD, 0xC2, 0]);
        let centre = (16 * 32 + 16) * 4;
        assert_eq!(pixels[centre..centre + 4], [0x02, 0xFD, 0xC2, 255]);
    }
}
