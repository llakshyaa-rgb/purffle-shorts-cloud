use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use purffle_engine::{config::EngineConfig, history::History, server, VERSION};
use serde_json::json;
use std::{path::PathBuf, process::Command};
use tracing_subscriber::EnvFilter;

#[derive(Debug, Parser)]
#[command(name = "purffle-engine", version = VERSION, about = "Purffle high-performance Rust engine")]
struct Cli {
    #[command(subcommand)]
    command: CommandKind,
}

#[derive(Debug, Subcommand)]
enum CommandKind {
    /// Start the Rust engine HTTP service.
    Serve {
        #[arg(long, env = "PURFFLE_ENGINE_HOST", default_value = "127.0.0.1")]
        host: String,
        #[arg(long, env = "PURFFLE_ENGINE_PORT", default_value_t = 8766)]
        port: u16,
    },
    /// Diagnose runtime dependencies and configuration without exposing secrets.
    Doctor {
        /// Emit machine-readable JSON.
        #[arg(long)]
        json: bool,
    },
    /// Print the effective non-secret settings.
    Config {
        /// Emit compact JSON instead of the default readable JSON.
        #[arg(long)]
        compact: bool,
    },
    /// Show recent video history from the Rust database.
    History {
        #[arg(long, default_value_t = 20)]
        limit: usize,
        #[arg(long)]
        json: bool,
    },
    /// Show saved idea queue entries.
    Ideas {
        #[arg(long, default_value = "pending")]
        status: String,
        #[arg(long, default_value_t = 50)]
        limit: usize,
        #[arg(long)]
        json: bool,
    },
    /// Run an MCP stdio server; the Rust Studio HTTP service must already be running.
    Mcp {
        #[arg(long, env = "PURFFLE_ENGINE_URL", default_value = "http://127.0.0.1:8766")]
        url: String,
        /// Optional Studio API token. Prefer PURFFLE_ENGINE_TOKEN in the environment.
        #[arg(long, env = "PURFFLE_ENGINE_TOKEN", default_value = "")]
        token: String,
    },
    /// Print version information.
    Version,
}

fn history_path(config: &EngineConfig) -> PathBuf {
    PathBuf::from(config.string("DATA_DIR").unwrap_or(".purffle_assets")).join("history.db")
}

fn command_check(name: &str, args: &[&str]) -> (bool, String) {
    match Command::new(name).args(args).output() {
        Ok(output) if output.status.success() => {
            let text = String::from_utf8_lossy(&output.stdout);
            (true, text.lines().next().unwrap_or("available").trim().to_owned())
        }
        Ok(output) => (false, format!("exited with {}", output.status)),
        Err(_) => (false, "not found on PATH".into()),
    }
}

fn print_json(value: &serde_json::Value, compact: bool) -> Result<()> {
    if compact { println!("{}", serde_json::to_string(value)?); }
    else { println!("{}", serde_json::to_string_pretty(value)?); }
    Ok(())
}

fn doctor(config: &EngineConfig, as_json: bool) -> Result<()> {
    let ffmpeg = command_check("ffmpeg", &["-version"]);
    let ffprobe = command_check("ffprobe", &["-version"]);
    let yt_dlp = command_check("yt-dlp", &["--version"]);
    let whisper = command_check("whisper-cli", &["--help"]);
    let provider = purffle_engine::providers::resolve_provider(config)
        .map(|p| format!("{} / {}", p.name, p.model))
        .unwrap_or_else(|e| format!("not configured: {e:#}"));
    let history = history_path(config);
    let history_ok = history.parent().is_some_and(|p| p.exists() || std::fs::create_dir_all(p).is_ok());
    let checks = vec![
        json!({"name":"Rust engine","ok":true,"detail":VERSION,"required":true}),
        json!({"name":"FFmpeg","ok":ffmpeg.0,"detail":ffmpeg.1,"required":true}),
        json!({"name":"FFprobe","ok":ffprobe.0,"detail":ffprobe.1,"required":true}),
        json!({"name":"yt-dlp","ok":yt_dlp.0,"detail":yt_dlp.1,"required":false}),
        json!({"name":"Whisper CLI","ok":whisper.0,"detail":whisper.1,"required":false}),
        json!({"name":"LLM provider","ok":!provider.starts_with("not configured"),"detail":provider,"required":true}),
        json!({"name":"History directory","ok":history_ok,"detail":history.display().to_string(),"required":true}),
        json!({"name":"Cloudflare image route","ok":config.cloudflare_account_id.is_some() && config.cloudflare_api_token.is_some(),"detail":config.cloudflare_image_model,"required":false}),
    ];
    let report = json!({"engine":"purffle-engine","version":VERSION,"checks":checks});
    if as_json { print_json(&report, false)?; }
    else {
        println!("Purffle Rust Engine {VERSION}");
        for item in report["checks"].as_array().context("doctor checks missing")? {
            let mark = if item["ok"].as_bool().unwrap_or(false) { "OK" } else if item["required"].as_bool().unwrap_or(false) { "MISSING" } else { "OPTIONAL" };
            println!("[{mark}] {} — {}", item["name"].as_str().unwrap_or("check"), item["detail"].as_str().unwrap_or(""));
        }
        println!("Secrets are never printed.");
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .init();

    match Cli::parse().command {
        CommandKind::Mcp { url, token } => { purffle_engine::mcp::serve(url, token).await?; }
        CommandKind::Version => println!("purffle-engine {VERSION}"),
        CommandKind::Doctor { json } => {
            let cfg = EngineConfig::from_env()?;
            doctor(&cfg, json)?;
        }
        CommandKind::Config { compact } => {
            let cfg = EngineConfig::from_env()?;
            print_json(&json!({"worker_limit":cfg.worker_limit,"http_timeout_secs":cfg.http_timeout_secs,
                "cache_dir":cfg.cache_dir,"settings":cfg.public_settings()}), compact)?;
        }
        CommandKind::History { limit, json: as_json } => {
            let cfg = EngineConfig::from_env()?;
            let db = History::open(&history_path(&cfg))?;
            let rows = db.recent(limit.clamp(1, 1000))?;
            if as_json { print_json(&json!(rows), false)?; }
            else {
                println!("Recent videos ({})", rows.len());
                for row in rows {
                    println!("#{:<5} {:<12} {}",
                        row["id"].as_i64().unwrap_or_default(),
                        row["status"].as_str().unwrap_or("unknown"),
                        row["title"].as_str().or(row["subject"].as_str()).unwrap_or("(untitled)"));
                }
            }
        }
        CommandKind::Ideas { status, limit, json: as_json } => {
            anyhow::ensure!(["pending", "used"].contains(&status.as_str()), "status must be pending or used");
            let cfg = EngineConfig::from_env()?;
            let db = History::open(&history_path(&cfg))?;
            let rows = db.ideas(&status, limit.clamp(1, 1000))?;
            let values = rows.iter().map(|i| json!({"id":i.id,"subject":i.subject,"style":i.style,"notes":i.notes})).collect::<Vec<_>>();
            if as_json { print_json(&json!(values), false)?; }
            else {
                println!("{status} ideas ({})", values.len());
                for idea in values { println!("#{} [{}] {}", idea["id"], idea["style"].as_str().unwrap_or("auto"), idea["subject"].as_str().unwrap_or("")); }
            }
        }
        CommandKind::Serve { host, port } => {
            let cfg = EngineConfig::from_env()?;
            server::serve(&host, port, cfg).await?;
        }
    }
    Ok(())
}
