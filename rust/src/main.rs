use anyhow::Result;
use clap::{Parser, Subcommand};
use purffle_engine::{config::EngineConfig, server, VERSION};
use tracing_subscriber::EnvFilter;

#[derive(Debug, Parser)]
#[command(name = "purffle-engine", version = VERSION, about = "Purffle high-performance Rust engine")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Start the Rust engine HTTP service.
    Serve {
        #[arg(long, env = "PURFFLE_ENGINE_HOST", default_value = "127.0.0.1")]
        host: String,
        #[arg(long, env = "PURFFLE_ENGINE_PORT", default_value_t = 8766)]
        port: u16,
    },
    /// Print the effective non-secret runtime configuration.
    Doctor,
}

#[tokio::main]
async fn main() -> Result<()> {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .init();

    match Cli::parse().command {
        Command::Doctor => {
            let cfg = EngineConfig::from_env()?;
            println!("Purffle Rust Engine {VERSION}");
            println!("worker_limit={}", cfg.worker_limit);
            println!("http_timeout_secs={}", cfg.http_timeout_secs);
            println!("cache_dir={}", cfg.cache_dir.display());
            println!("cloudflare_image_model={}", cfg.cloudflare_image_model);
            println!("secrets=not displayed");
        }
        Command::Serve { host, port } => {
            let cfg = EngineConfig::from_env()?;
            server::serve(&host, port, cfg).await?;
        }
    }
    Ok(())
}
