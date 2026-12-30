<div align="center">

<img src="resources/icons/synclens.svg" alt="SyncLens icon" width="128" height="128">

# SyncLens

<h3>A native Linux desktop home for Resilio Sync</h3>

An unofficial Qt wrapper for the Resilio Sync WebUI: system tray, a dedicated app window,<br>
connection health at a glance and secure credential storage.

[![Checks](https://github.com/uairhahs/SyncLens/actions/workflows/checks.yml/badge.svg?branch=main)](https://github.com/uairhahs/SyncLens/actions/workflows/checks.yml)
[![Latest release](https://img.shields.io/github/v/release/uairhahs/SyncLens?label=release&color=1C7CF0)](https://github.com/uairhahs/SyncLens/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/uairhahs/SyncLens/total?color=1C7CF0)](https://github.com/uairhahs/SyncLens/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Platform: Linux](https://img.shields.io/badge/platform-Linux-0B1B3A?logo=linux&logoColor=white)](#installation)
[![Qt 6.8+](https://img.shields.io/badge/Qt-6.8%2B-41CD52?logo=qt&logoColor=white)](#requirements)
[![Nix flake](https://img.shields.io/badge/nix-flake-5277C3?logo=nixos&logoColor=white)](#nix)
![Views](https://visitor-badge.laobi.icu/badge?page_id=uairhahs.SyncLens&left_text=views)

[Installation](#installation) · [Features](#features) · [Themes](#themes) · [Multiple instances](#multiple-instances) · [Contributing](#contributing)

<br><br>

<img src="docs/images/synclens-window.png" alt="The SyncLens window showing the Resilio Sync WebUI with the Catppuccin Mocha theme" width="820">

</div>

SyncLens wraps the Resilio Sync WebUI without replacing or reimplementing anything Resilio already does. Install it, point it at your WebUI, and Resilio Sync behaves like any other desktop app.

---

## Features

- **Embedded WebUI**: the full Resilio Sync interface in a native window, no browser tab needed
- **File manager integration**: for a Resilio Sync running on this computer, open folders, archives and files in your file manager, choose folders with the system file dialog, and share, show or add folders from the file manager's right-click menu, as Resilio's own desktop apps do (see [File manager integration](#file-manager-integration))
- **Multiple instances**: connect to several Resilio Sync servers, local or remote, each with its own isolated browser session (see [Multiple instances](#multiple-instances))
- **One tray icon**: left-click opens the default instance; right-click lists every instance with a coloured status dot, plus Quit
- **Health monitor**: detects when Resilio is stopped or unreachable and shows a clear offline page
- **Reconnect and recovery**: **Menu > Reconnect** starts a fresh WebUI renderer, and SyncLens does this on its own after an outage or renderer crash
- **Credential storage**: passwords kept per instance in GNOME Keyring or KWallet (when available)
- **Session persistence**: stays signed in across restarts using a persistent browser profile per instance
- **WebUI themes**: Catppuccin and other bundled palettes, custom themes and a user stylesheet (see [Themes](#themes))
- **Icon themes**: your icon theme can restyle the app menu and tray icons (see [Icon themes](#icon-themes))
- **In-app updates**: checks GitHub releases at start and once a day, and installs a new one from a banner in the window
- **Start minimized and launch on login**: start straight to the tray, via an XDG autostart entry or the optional systemd user service
- **One copy at a time**: launching SyncLens while it runs, from the menu, autostart or the service, shows the running window instead of starting a second copy
- **Window geometry**: remembers each instance window's size and position
- **Packaging**: an Arch package, a per-user install for other distributions and a Nix flake

---

## Requirements

- Resilio Sync running locally or reachable over the network (any installation method)
- Qt 6.8 or later with QtWebEngine (Debian 13, Ubuntu 25.10, Fedora 41 or later, Arch; on older distributions such as Ubuntu 24.04, use the [Nix package](#nix), which brings its own Qt)
- KDE / GNOME or any desktop with a system tray

---

## Installation

### Install script (Arch and other distributions)

Install the latest release, or update to it:

```bash
curl -fsSL https://raw.githubusercontent.com/uairhahs/SyncLens/main/scripts/install.sh | bash
```

To update, choose **Install** in the banner SyncLens shows when there is a new release, or in **Menu > Settings**. SyncLens asks once, runs the new release's install script for you (the Arch package asks for your password through polkit), then restarts on the new version. Every release's notes also start with the install command, and each release carries its own `install.sh`.

You can also run the same command again whenever SyncLens tells you a new version is out. If SyncLens is running, the script restarts it on the new version (through `systemctl --user` if you use the service). From a clone, run `scripts/install.sh` instead. The script reads the latest [release](https://github.com/uairhahs/SyncLens/releases)'s `manifest.json`, checks the download against the SHA-256 listed there, and installs it one of two ways:

- **On Arch** it installs the Arch package with `sudo pacman -U`, so pacman tracks the files and dependencies. If SyncLens was previously installed with `cmake --install`, the package takes over those files.
- **On other distributions**, or with `--user` on Arch, it installs into `~/.local` for your user only, with no root. This needs your distribution's Qt 6.8 or later with QtWebEngine and QtSvg; the script checks they are present before installing, and names the packages if not. On Debian 13 or Ubuntu 25.10 or later: `sudo apt install qml6-module-qtwebengine qml6-module-qtwebchannel qml6-module-qtquick-controls qml6-module-qtquick-dialogs qml6-module-qtquick-layouts qml6-module-qtquick-window qml6-module-qtqml-models qt6-svg-plugins`. Versions before 0.4.0 needed other packages, so install these before updating from one.

| Option             | Effect                                        |
| ------------------ | --------------------------------------------- |
| `--version v0.4.2` | Install that release instead of the latest    |
| `--force`          | Reinstall the same version, or downgrade      |
| `--user`           | Per-user install even on Arch                 |
| `--uninstall`      | Remove a per-user install (settings are kept) |
| `--no-restart`     | Leave a running SyncLens on the old version   |
| `--yes`            | Install without asking for confirmation       |

Keep one copy per machine: the script refuses a per-user install while the Arch package is installed, and the other way round.

### Arch package by hand

Download the `.pkg.tar.zst` from the release page and run `sudo pacman -U synclens-*.pkg.tar.zst`, or build the package yourself from a clone (this packages the code you have checked out):

```bash
cd packaging
makepkg -si
```

To update, `git pull` and run `makepkg -si` again. After an upgrade pacman reminds you to restart SyncLens, since a running copy keeps the old version.

### Nix

Run it directly:

```bash
nix run github:uairhahs/SyncLens/v0.4.2
```

On NixOS, add it as a flake input and include the package in your configuration:

```nix
# flake.nix
inputs.synclens = {
  url = "github:uairhahs/SyncLens/v0.4.2";
  inputs.nixpkgs.follows = "nixpkgs";
};

# configuration module (with `inputs` passed via specialArgs)
environment.systemPackages = [
  inputs.synclens.packages.${pkgs.stdenv.hostPlatform.system}.synclens
];
```

The `nix` command needs the `nix-command` and `flakes` experimental features enabled.

### From source

SyncLens is written in Rust, with its windows in QML. It needs Rust 1.95 or later, which [rustup](https://rustup.rs) provides, and Qt's development files. On Debian 13 or Ubuntu 25.10 or later, besides the packages listed [above](#install-script-arch-and-other-distributions):

```bash
sudo apt install pkg-config g++ lld rustup qt6-base-dev qt6-declarative-dev qt6-webengine-dev qt6-webchannel-dev libgl-dev
rustup default stable
```

Then build and install:

```bash
git clone https://github.com/uairhahs/SyncLens.git
cd SyncLens
export QMAKE="$(command -v qmake6)"
cargo build --release
./target/release/synclens   # optional: try it without installing
sudo scripts/install-files.sh /usr | tee target/installed-files.txt
```

This installs the `synclens` and `synclensctl` binaries, desktop entry, app icon, systemd user service, file manager actions and the `.rsls` placeholder file type. Leave out `/usr` to install under `/usr/local` instead. Files installed this way are not tracked by your package manager, so refresh the file type cache yourself: `sudo update-mime-database /usr/share/mime` (or `/usr/local/share/mime`).

- **Update:** `git pull`, then run the `cargo build` and `install-files.sh` lines again.
- **Uninstall:** `sudo xargs rm < target/installed-files.txt`.

**Saved passwords** need a running keyring, such as GNOME Keyring or KWallet. Without one, only your username is remembered between sessions.

---

## First launch

1. SyncLens starts and checks whether Resilio Sync is reachable at `http://127.0.0.1:8888/gui/`.
2. If your WebUI is on a different address, go to **Menu > Settings** and update the URL.
3. When Resilio requires a password, a native sign-in dialog appears. Check **Remember password** to store it securely in your system keychain; you will not be asked again unless the password changes.

---

## Tray icon states

|                                               Icon                                               | Colour | Centre | Meaning                                            |
| :----------------------------------------------------------------------------------------------: | ------ | ------ | -------------------------------------------------- |
|    <img src="resources/icons/synclens-tray-healthy.svg" alt="healthy" width="24" height="24">    | Green  | Dot    | Resilio Sync is running and the WebUI is reachable |
| <img src="resources/icons/synclens-tray-connecting.svg" alt="connecting" width="24" height="24"> | Amber  | Ring   | Connecting or status unknown                       |
|    <img src="resources/icons/synclens-tray-stopped.svg" alt="stopped" width="24" height="24">    | Blue   | Pause  | Daemon is stopped                                  |
|      <img src="resources/icons/synclens-tray-error.svg" alt="error" width="24" height="24">      | Red    | Cross  | WebUI is not responding or an error occurred       |

Icons are SVGs in `resources/icons/`; run `uv run resources/icons/generate_icons.py` to regenerate them.

### Icon themes

SyncLens loads its icons from your icon theme first and falls back to its bundled copies, so a theme can restyle them by providing icons with these names:

| Icon name                  | Used for                    |
| -------------------------- | --------------------------- |
| `synclens`                 | App menu and notifications  |
| `synclens-tray-healthy`    | Tray: running               |
| `synclens-tray-connecting` | Tray: connecting or unknown |
| `synclens-tray-stopped`    | Tray: daemon stopped        |
| `synclens-tray-error`      | Tray: unreachable or error  |

SyncLens's own windows always use the bundled icon.

The installed tray icons use KDE's `current-color-scheme` stylesheet, so Plasma paints their arrows in the panel's text colour.

---

## Themes

**Menu > Settings > WebUI theme** recolours the Resilio WebUI. Bundled themes:

- Catppuccin Latte, Frappé, Macchiato and Mocha
- Dracula, Nord, Tokyo Night, Rosé Pine
- Gruvbox Dark and Light, Solarized Dark and Light

Changes apply straight away, without reloading. A theme also chooses light or dark, so it takes over from Resilio's own **Settings > General > Appearance**; pick **Resilio default** to hand that back.

Resilio's stylesheets hard-code every colour, so a theme is a palette rather than CSS: SyncLens rewrites each colour in Resilio's CSS, and in its SVG icons, to the nearest theme colour. Greys are placed on the theme's grey ramp by lightness, and saturated colours take the accent with the nearest hue.

### Custom themes

**Open Themes Folder** in Settings opens `~/.config/SyncLens/themes/`. Each `.json` file there is a theme, listed under its `name`; one with the same file name as a bundled theme replaces it. Edits are picked up while SyncLens runs.

```json
{
  "name": "My Theme",
  "appearance": "dark",
  "primary": "#cba6f7",
  "greys": ["#11111b", "#1e1e2e", "#313244", "#585b70", "#a6adc8", "#cdd6f4"],
  "accents": ["#89b4fa", "#f38ba8", "#a6e3a1", "#f9e2af", "#fab387", "#cba6f7"],
  "colors": { "#e54545": "#f38ba8" }
}
```

| Key          | Meaning                                                                                                      |
| ------------ | ------------------------------------------------------------------------------------------------------------ |
| `appearance` | `dark` or `light`: which of Resilio's two layouts to recolour                                                |
| `greys`      | Two or more neutral colours, in any order. Resilio's black maps to the darkest and its white to the lightest |
| `accents`    | One or more colours. Include a blue, red, green and yellow, since Resilio uses all four                      |
| `primary`    | Optional highlight colour. Resilio highlights in blue; this replaces it, e.g. mauve for Catppuccin           |
| `colors`     | Optional exact replacements for specific Resilio colours, checked first                                      |

### User stylesheet

`~/.config/SyncLens/user.css` is applied on top of the WebUI, with or without a theme, and reloaded when it changes. Resilio's class names are not a stable interface, so rules that target them can break when Resilio updates.

---

## Settings

Open **Menu > Settings** to configure:

- **Name**: label shown in the window title and tray tooltip for this instance
- **WebUI URL**: change if Resilio is bound to a non-default address or port
- **Start minimized to tray**: launch without showing the main window
- **Launch on login**: writes `~/.config/autostart/synclens.desktop` so your desktop environment starts SyncLens automatically; uncheck to remove it. Installed with Nix, the entry runs the `synclens` on your `PATH`, so it keeps working after an update; SyncLens repairs an entry an older version wrote the next time it starts
- **Desktop notifications**: toggle wrapper notifications on or off
- **WebUI theme**: recolour the WebUI (see [Themes](#themes))
- **Check for updates at start and daily**: ask GitHub whether a newer release exists, show a banner and notify once per new version. **Check for Updates** here, or in the **Help** menu, checks on demand

**Menu > Reconnect** (F5) reloads the WebUI in a fresh renderer. SyncLens does this on its own when the WebUI comes back after an outage or the renderer crashes.

## Multiple instances

**Menu > Manage Instances** adds, edits and removes Resilio Sync connections. Pressing **OK** switches to the highlighted instance. Each instance has its own window and browser session, and they share one tray icon. Only one instance window is open at a time: switching to another closes the current one to the tray.

- Left-click the tray icon to open the default instance. Select an instance and click **Set as Default** to choose which one.
- Right-click for the menu, which lists every instance with a coloured status dot; choose one to switch to it.
- The icon shows the worst state across all instances, and the tooltip lists each one.

Saved passwords are stored per instance URL and removed when you remove the instance.

---

## File manager integration

When an instance's Resilio Sync runs on this computer, SyncLens connects the WebUI to your file manager, as Resilio's desktop apps do on Windows and macOS:

- Click a folder's name, or double-click its row, to open the folder.
- The folder menu gains **Open in file manager** and Resilio's **Open archive...**, and for selective sync folders **Choose files to sync…**, which opens Resilio's file browser.
- File names in the modified, locked and conflict lists show the file selected in its folder. SyncLens never opens or runs the file itself.
- The folder and file pickers (adding a folder, storage paths, the license file) gain a **Browse...** button for the system file dialog, next to Resilio's own browser.

From the file manager, right-click a folder:

| File manager    | Where                                    |
| --------------- | ---------------------------------------- |
| Dolphin (KDE)   | **Resilio Sync** submenu                 |
| Nemo (Cinnamon) | the actions at the top level of the menu |

- **Share…** opens Resilio's share dialog for the synced folder that holds it.
- **Show in SyncLens** brings SyncLens forward with that folder highlighted.
- **Add to Resilio Sync…** opens Resilio's Add Folder dialog with the path filled in; Resilio asks before anything is synced.

On files and folders inside a selective sync folder, as in Resilio's own file browser. Items not on this device appear as placeholder files ending in `.rsls`; the actions work on those too.

- **Sync to This Device** downloads it.
- **Remove from This Device** removes the local copy; other devices keep theirs.
- Double-click a `.rsls` placeholder to sync it to this device, as in Resilio's Windows and macOS apps.
- **Remove from All Devices…** deletes it on every device that syncs the folder. SyncLens asks first, and refuses it unless you have read & write or owner access to the folder.

The same actions are available as `synclens --share PATH`, `--show`, `--add`, `--sync`, `--remove-local` and `--remove-all`, which start SyncLens if needed or pass the request to the copy that is running.

Files are shown through the freedesktop `FileManager1` interface, which Dolphin, Nautilus, Nemo, Thunar and others provide. Without one, SyncLens opens the containing folder.

These hooks are on only when the process listening on the instance's port is `rslsync` on this computer. A `localhost` URL is not enough: an SSH tunnel, a container's published port or any other forward also listens locally, but its folder paths are on another machine. SyncLens checks this whenever the page loads and again before every action, and records its decision in the journal (`journalctl --user -g "file manager integration"`). For remote instances nothing changes.

Links that leave the WebUI, and `mailto:` links, open in your browser and mail client for every instance.

---

## Running as a systemd user service (optional)

After installing SyncLens, you can manage it as a proper background service:

```bash
# Enable autostart via systemd (alternative to the Settings checkbox)
systemctl --user enable --now synclens.service

# Check status
systemctl --user status synclens.service

# Disable
systemctl --user disable --now synclens.service
```

The service unit is installed to `$PREFIX/lib/systemd/user/synclens.service` and targets `graphical-session.target`, so it starts only after your desktop session is ready.

---

## Command line (`synclensctl`)

`synclensctl` talks to Resilio Sync through the WebUI's API, so it works on a headless host and in scripts. It uses the instances and saved logins from SyncLens; pass `--url` and `--user` with `SYNCLENS_PASSWORD` or `--password-file` to reach another server.

```bash
synclensctl instances                     # instances saved in SyncLens, and whether each has a login
synclensctl instances set-url Home http://127.0.0.1:8888/gui/
                                          # move an instance to a new URL, with its login
synclensctl folders                       # state, peers, size, archive, path
synclensctl folder Documents              # everything about one folder
synclensctl prefs Documents archive=off   # stop keeping deleted files in .sync/Archive
synclensctl pause Documents               # pause one folder; `pause` alone pauses all syncing
synclensctl stale --days 30 --root /sync  # quiet peers and folders, folders in error,
                                          # and directories under /sync that are not synced
synclensctl remove Documents              # disconnect it here, keeping its files (asks first)
synclensctl advanced sync_trash_ttl=7     # any advanced setting, as in the WebUI
synclensctl status                        # paused or running, load, speed, error counts
synclensctl devices                       # devices linked to this identity
synclensctl api                           # every WebUI API action, and the command for it
synclensctl raw getsyncfolders            # any API action, printed as JSON
```

`synclensctl --help` lists every command, grouped into folders, file sharing and this device. Commands print a table; `--json` prints the reply instead. Folder keys, share links and passwords in replies are hidden unless you add `--show-secrets`; commands whose job is to make one (`link`, `key new`) print it. Anything that deletes, unlinks or stops Resilio asks first (`-y` skips the question).

`remove` leaves the folder on other devices and its files in place unless you add `--all-devices` or `--delete-files`. Other devices drop a folder removed with `--all-devices` a few seconds later but keep its directory; `stale --root` lists those.

With selective sync on, deleting a file on this device leaves it on the others. `files FOLDER PATH --unselect --all-devices` deletes it everywhere, even after it is gone here (asks first).

The API is undocumented. [docs/api.md](docs/api.md) maps every action the WebUI's own code uses, with its parameters, whether it only reads, changes something or is dangerous, and the command that covers it; `synclensctl api ACTION` shows the same. A Resilio update can change the API. `raw` calls any action and warns about a name or parameter the WebUI never uses.

When a call fails, `synclensctl` names the instance and URL it tried. If the connection to this computer is refused, it reads the running Resilio Sync's config to find the WebUI's real address and prints the `instances set-url` command that fixes the instance. If the login is refused, it says whether a login was saved for that URL and which instance on the same host has one. `set-url` moves the saved login only when the host stays the same, so a password never follows a URL to another machine; `--url` with `--instance` follows the same rule.

## Contributing

Changes go through pull requests to `main`; see [CONTRIBUTING.md](CONTRIBUTING.md) for the branch rules, checks and release steps.

---

## Disclaimer

SyncLens is an independent, community-developed project. It is **not affiliated with, endorsed by, or sponsored by Resilio, Inc.** "Resilio" and "Resilio Sync" are trademarks of Resilio, Inc. All rights reserved by their respective owners.
