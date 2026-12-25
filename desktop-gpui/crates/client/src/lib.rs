//! Termote's server API for the GPUI desktop app, over `termote
//! desktop-link`. No UI here: the app crate draws it.

pub mod api;
pub mod commands;
pub mod cookies;
pub mod files;
pub mod folders;
pub mod git;
pub mod http;
pub mod jobs;
pub mod link;
pub mod stream;
pub mod target;
pub mod types;
pub mod web_link;

pub use api::{ApiError, Client, MessageError, SigninResult};
pub use link::{Link, LinkError};
pub use target::Target;
