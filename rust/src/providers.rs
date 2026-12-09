use anyhow::{Context, Result};
use reqwest::{Client, header::{AUTHORIZATION, CONTENT_TYPE}};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

#[derive(Clone)]
pub struct ProviderClient { client: Client }

#[derive(Debug, Clone, Serialize)]
pub struct ChatMessage { pub role: String, pub content: String }

#[derive(Debug, Deserialize)]
pub struct ChatResponse { pub choices: Vec<Choice> }
#[derive(Debug, Deserialize)]
pub struct Choice { pub message: ResponseMessage }
#[derive(Debug, Deserialize)]
pub struct ResponseMessage { pub content: Option<String> }

impl ProviderClient {
    pub fn new(timeout: Duration, max_idle_per_host: usize) -> Result<Self> {
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(12))
            .timeout(timeout)
            .pool_max_idle_per_host(max_idle_per_host.max(2))
            .tcp_keepalive(Duration::from_secs(30))
            .http2_adaptive_window(true)
            .build()?;
        Ok(Self { client })
    }

    /// Reuses a pooled HTTP client; callers should share this across jobs.
    pub async fn chat(&self, base_url: &str, api_key: &str, model: &str,
                      messages: &[ChatMessage], temperature: f32, max_tokens: u32) -> Result<String> {
        let url = format!("{}/chat/completions", base_url.trim_end_matches('/'));
        let response = self.client.post(url)
            .header(AUTHORIZATION, format!("Bearer {api_key}"))
            .header(CONTENT_TYPE, "application/json")
            .json(&json!({
                "model": model,
                "messages": messages,
                "temperature": temperature,
                "max_tokens": max_tokens
            }))
            .send().await.context("provider request failed")?;
        let status = response.status();
        let body: Value = response.json().await.context("provider returned invalid JSON")?;
        if !status.is_success() {
            let message = body.get("error").and_then(|e| e.get("message")).and_then(Value::as_str)
                .or_else(|| body.get("message").and_then(Value::as_str)).unwrap_or("unknown provider error");
            anyhow::bail!("provider HTTP {status}: {message}");
        }
        let parsed: ChatResponse = serde_json::from_value(body).context("unexpected chat completion schema")?;
        parsed.choices.into_iter().next().and_then(|c| c.message.content)
            .filter(|s| !s.trim().is_empty()).context("provider returned an empty completion")
    }
}
