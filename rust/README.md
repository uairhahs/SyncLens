# SyncLens in Rust

A port of SyncLens to Rust and CXX-Qt, built as `synclens-rs` beside the C++ app. The C++ app stays the released version until the port can do everything it does.

| Crate           | Contents                                                                                             |
| --------------- | ---------------------------------------------------------------------------------------------------- |
| `synclens-core` | Settings, health checks, saved logins, themes and link rules. No Qt, so `cargo test` is all it needs |
| `synclens-rs`   | The window (QML), the tray icon and the bridge between them and the core                             |

It opens the default instance, signs in with the login the C++ app saved, applies the chosen theme and shows the instance's health in the tray. It reads `~/.config/SyncLens` but never writes there, and keeps its own browser profile in `~/.local/share/synclens-rs`.

Needs Qt 6.9 and Rust 1.95. The dev shell has both:

```bash
nix develop
cd rust
cargo test -p synclens-core
cargo run
```

`cargo test -p synclens-core -- --ignored` also looks up this machine's real saved login.

CXX-Qt is pinned to an exact version because its API still changes between releases.
