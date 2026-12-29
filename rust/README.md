# SyncLens in Rust

A port of SyncLens to Rust and CXX-Qt, built as `synclens-rs` beside the C++ app. The C++ app stays the released version until the port can do everything it does.

| Crate           | Contents                                                                                                                                                     |
| --------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `synclens-core` | Settings, health checks, saved logins, themes, link rules, updates, the desktop's D-Bus services and the WebUI's API. No Qt, so `cargo test` is all it needs |
| `synclens-rs`   | The windows and dialogs (QML), the tray icon and the bridge between them and the core                                                                        |
| `synclensctl`   | The command line tool                                                                                                                                        |

Both programs do what their C++ versions do and share their files: `~/.config/SyncLens` and the saved logins. What each copy needs for itself goes by the name `synclens-rs`: the running copy, the autostart entry and the browser profiles in `~/.local/share/synclens-rs`. So both apps can run at once, but save settings in only one of them at a time, since each keeps its own copy in memory.

Updates work differently from the C++ app: a check at each start and once a day puts a banner across the window, or Settings installs it after one confirmation, and SyncLens then restarts by itself. Only copies the install script or the Arch package put there can install; others link to the release.

Not ported yet, because it belongs to the switch-over: the Arch and per-user packages, the systemd service, and the file manager menus, which still start the C++ app.

The only C++ of our own is `synclens-rs/src/qt.h`, for two Qt calls. One takes a `QIcon`, which CXX-Qt has no Rust type for.

Needs Qt 6.9 and Rust 1.95. The dev shell has both:

```bash
nix develop
cd rust
cargo test
cargo run -p synclens-rs
cargo run -p synclensctl -- status
```

`cargo test -p synclens-core -- --ignored` also looks up this machine's real saved login.

CXX-Qt is pinned to an exact version because its API still changes between releases.
