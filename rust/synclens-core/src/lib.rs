//! Everything SyncLens does that needs no Qt, so it can be tested with plain
//! `cargo test`: settings, health checks, saved logins, themes, link rules.

pub mod crash;
pub mod health;
pub mod links;
pub mod login;
pub mod settings;
pub mod theme;
