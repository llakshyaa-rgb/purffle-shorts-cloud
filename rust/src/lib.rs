#![allow(unused_crate_dependencies)]
#![recursion_limit = "256"]
//! Rust production engine. External AI and media tools remain replaceable adapters.
pub mod analytics;
pub mod asset_library;
pub mod audience;
pub mod audio;
pub mod cache;
pub mod clip_analysis;
pub mod clipper_parity;
pub mod config;
pub mod crosspost;
pub mod director;
pub mod effects;
pub mod fantasy;
pub mod generation;
pub mod history;
pub mod image_router;
pub mod jobs;
pub mod learning;
pub mod media;
pub mod mcp;
pub mod notify;
pub mod process;
pub mod providers;
pub mod render;
pub mod seo;
pub mod server;
pub mod script_doctor;
pub mod sfx;
pub mod story;
pub mod timing;
pub mod topic;
pub mod youtube;
pub mod visual_library;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
