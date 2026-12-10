#![allow(unused_crate_dependencies)]
//! Rust production engine. External AI and media tools remain replaceable adapters.
pub mod audio;
pub mod analytics;
pub mod audience;
pub mod cache;
pub mod clip_analysis;
pub mod crosspost;
pub mod crosspost;
pub mod config;
pub mod effects;
pub mod director;
pub mod generation;
pub mod history;
pub mod media;
pub mod image_router;
pub mod jobs;
pub mod notify;
pub mod process;
pub mod providers;
pub mod render;
pub mod seo;
pub mod server;
pub mod sfx;
pub mod youtube;
pub mod sfx;
pub mod youtube;
pub mod story;
pub mod timing;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
