//! The Drop watches AI agents (Claude Code, Codex): events, connection, registry.

pub mod event;
pub mod plan;
pub mod install;
pub mod helper_copy;
pub mod host;
pub mod wire;
pub mod client;
#[cfg(windows)]
pub mod win_user;
#[cfg(windows)]
pub mod win_proc;
#[cfg(windows)]
pub mod win_host;
pub mod transport;
pub mod registry;
pub mod broker;
pub mod service;
