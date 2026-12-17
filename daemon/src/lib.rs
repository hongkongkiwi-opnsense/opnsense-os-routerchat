//! RouterChat daemon library.
//!
//! Everything runs inside the router behind the OPNsense web GUI. The public
//! HTTP surface only listens on a Unix socket proxied by lighttpd; PHP mints
//! short-lived scoped tokens over a second, internal-only socket.

pub mod agent;
pub mod attachments;
pub mod audio;
pub mod config;
pub mod error;
pub mod events;
pub mod http;
pub mod mcp;
pub mod memory;
pub mod opnsense;
pub mod plan;
pub mod providers;
pub mod retention;
pub mod security;
pub mod skills;
pub mod store;
pub mod tools;

pub use config::Config;
pub use error::{AppError, AppResult};
