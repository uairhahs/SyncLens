//! Everything SyncLens does that needs no Qt, so it can be tested with plain
//! `cargo test`.

pub mod autostart;
pub mod client;
pub mod crash;
pub mod desktop;
pub mod health;
pub mod http;
pub mod links;
pub mod local;
pub mod login;
pub mod request;
pub mod settings;
pub mod single;
pub mod theme;
pub mod update;

/// Runs async D-Bus work to its end on this thread.
fn block_on<T, E: std::fmt::Display>(
    work: impl Future<Output = Result<T, E>>,
) -> Result<T, String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?
        .block_on(work)
        .map_err(|e| e.to_string())
}
