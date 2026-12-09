use anyhow::{Context, Result};
use std::{env, path::PathBuf, time::Duration};

#[derive(Clone, Debug)]
pub struct EngineConfig {
    pub worker_limit: usize,
    pub http_timeout_secs: u64,
    pub cache_dir: PathBuf,
    pub cloudflare_account_id: Option<String>,
    pub cloudflare_api_token: Option<String>,
    pub cloudflare_image_model: String,
    pub bind_limit: usize,
}

impl EngineConfig {
    pub fn from_env() -> Result<Self> {
        let worker_limit = parse_num("PURFFLE_WORKERS", 4usize)?.clamp(1, 64);
        let http_timeout_secs = parse_num("PURFFLE_HTTP_TIMEOUT", 90u64)?.clamp(5, 600);
        let bind_limit = parse_num("PURFFLE_MAX_CONNECTIONS", 256usize)?.clamp(16, 4096);
        let cache_dir = env::var_os("PURFFLE_CACHE_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(".purffle_assets/rust_cache"));
        let cloudflare_image_model = env::var("CLOUDFLARE_IMAGE_MODEL")
            .unwrap_or_else(|_| "auto".to_owned())
            .trim()
            .to_ascii_lowercase();
        anyhow::ensure!(
            ["auto", "@cf/black-forest-labs/flux-1-schnell", "@cf/black-forest-labs/flux-2-klein-4b", "@cf/black-forest-labs/flux-2-dev"].contains(&cloudflare_image_model.as_str()),
            "Unsupported CLOUDFLARE_IMAGE_MODEL: {cloudflare_image_model}"
        );
        Ok(Self {
            worker_limit,
            http_timeout_secs,
            cache_dir,
            cloudflare_account_id: nonempty_env("CLOUDFLARE_ACCOUNT_ID"),
            cloudflare_api_token: nonempty_env("CLOUDFLARE_API_TOKEN"),
            cloudflare_image_model,
            bind_limit,
        })
    }

    pub fn http_timeout(&self) -> Duration {
        Duration::from_secs(self.http_timeout_secs)
    }

    pub fn cloudflare_credentials(&self) -> Result<(&str, &str)> {
        let account = self.cloudflare_account_id.as_deref().context("CLOUDFLARE_ACCOUNT_ID is missing")?;
        let token = self.cloudflare_api_token.as_deref().context("CLOUDFLARE_API_TOKEN is missing")?;
        Ok((account, token))
    }
}

fn nonempty_env(key: &str) -> Option<String> {
    env::var(key).ok().filter(|v| !v.trim().is_empty())
}

fn parse_num<T>(key: &str, default: T) -> Result<T>
where
    T: std::str::FromStr + Copy,
    T::Err: std::fmt::Display,
{
    match env::var(key) {
        Ok(value) => value.parse::<T>().map_err(|e| anyhow::anyhow!("{key} must be a valid number: {e}")),
        Err(_) => Ok(default),
    }
}
