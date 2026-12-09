//! Rust production engine. External AI and media tools remain replaceable adapters.
pub mod cache;
pub mod config;
pub mod image_router;
pub mod jobs;
pub mod process;
pub mod providers;
pub mod server;
pub mod timing;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
