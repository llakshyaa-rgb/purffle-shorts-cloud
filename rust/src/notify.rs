//! Best-effort Discord, Slack and generic JSON webhooks.
//!
//! Match the Python notifier's contract: notifications are dispatched in the
//! background, webhook failures never fail or delay a completed video job, and
//! generic receivers get the original event data alongside the rendered text.
use anyhow::Result;
use reqwest::Client;
use serde_json::{json, Map, Value};
use std::time::Duration;

pub fn message(event: &str, title: &str, url: &str, detail: &str) -> String {
    let icon = match event {
        "rendered" => "🎬",
        "uploaded" => "✅",
        "scheduled" => "🗓️",
        "queued" => "⏳",
        "failed" => "❌",
        _ => "•",
    };
    let mut parts = vec![format!(
        "{icon} **{}**: {}",
        capitalize(event),
        if title.is_empty() { "video" } else { title }
    )];
    if !url.is_empty() {
        parts.push(url.to_owned());
    }
    if !detail.is_empty() {
        parts.push(detail.chars().take(300).collect());
    }
    parts.join("\n")
}

fn capitalize(value: &str) -> String {
    let mut chars = value.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().to_string() + chars.as_str())
        .unwrap_or_default()
}

/// Build exactly the provider-specific payload shape used by Python notify.py.
pub fn payload(webhook: &str, event: &str, data: &Value) -> Value {
    let title = data.get("title").and_then(Value::as_str).unwrap_or("");
    let url = data.get("url").and_then(Value::as_str).unwrap_or("");
    let detail = data.get("detail").and_then(Value::as_str).unwrap_or("");
    let text = message(event, title, url, detail);

    if webhook.contains("discord.com/api/webhooks")
        || webhook.contains("discordapp.com/api/webhooks")
    {
        return json!({
            "content": text.chars().take(1900).collect::<String>(),
            "username": "PurffleShorts"
        });
    }
    if webhook.contains("hooks.slack.com") {
        return json!({ "text": text.replace("**", "*") });
    }

    // Python's {event, text, **data} allows original data keys to override
    // event/text. Preserve that behaviour for generic webhook consumers.
    let mut object = Map::new();
    object.insert("event".into(), json!(event));
    object.insert("text".into(), json!(text));
    if let Some(original) = data.as_object() {
        object.extend(original.clone());
    }
    Value::Object(object)
}

/// Schedule a 15-second webhook request and return immediately, like Python's
/// daemon notification thread. Transport and HTTP failures are deliberately
/// swallowed after a warning; they must never turn a successful render into a
/// failed job or hold up the render worker.
pub async fn send(client: &Client, webhook: &str, event: &str, data: Value) -> Result<()> {
    if webhook.trim().is_empty() {
        return Ok(());
    }

    let client = client.clone();
    let webhook = webhook.to_owned();
    let event = event.to_owned();
    tokio::spawn(async move {
        let body = payload(&webhook, &event, &data);
        let response = client
            .post(&webhook)
            .timeout(Duration::from_secs(15))
            .json(&body)
            .send()
            .await;

        match response {
            Ok(response) if !response.status().is_success() => {
                tracing::warn!(
                    "Notification webhook answered HTTP {}",
                    response.status()
                );
            }
            Err(_) => {
                // Do not log reqwest's error string: it can contain a webhook
                // URL, which itself is a credential.
                tracing::warn!("Notification webhook request failed");
            }
            _ => {}
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn discord_payload_matches_python_shape_and_limit() {
        let body = payload(
            "https://discord.com/api/webhooks/example/token",
            "rendered",
            &json!({"title":"A title","url":"https://example.test/video","detail":"ready"}),
        );
        assert_eq!(body["username"], "PurffleShorts");
        assert!(body["content"].as_str().unwrap().contains("A title"));
        assert!(body["content"].as_str().unwrap().contains("https://example.test/video"));
        assert!(body["content"].as_str().unwrap().len() <= 1900);
    }

    #[test]
    fn slack_payload_uses_single_star_markdown() {
        let body = payload(
            "https://hooks.slack.com/services/example",
            "uploaded",
            &json!({"title":"Video"}),
        );
        assert_eq!(body["text"], "✅ *Uploaded*: Video");
    }

    #[test]
    fn generic_payload_preserves_all_original_fields() {
        let body = payload(
            "https://hooks.example.test/purffle",
            "failed",
            &json!({"title":"Video","custom":{"job":7}}),
        );
        assert_eq!(body["event"], "failed");
        assert_eq!(body["custom"]["job"], 7);
        assert!(body["text"].as_str().unwrap().contains("Video"));
    }

    #[test]
    fn generic_payload_preserves_python_override_order() {
        let body = payload(
            "https://hooks.example.test/purffle",
            "rendered",
            &json!({"event":"custom","text":"caller text"}),
        );
        assert_eq!(body["event"], "custom");
        assert_eq!(body["text"], "caller text");
    }

    #[test]
    fn message_truncates_detail_by_characters() {
        let rendered = message("failed", "", "", &"é".repeat(400));
        assert_eq!(rendered.chars().count(), "❌ **Failed**: video\n".chars().count() + 300);
    }
}
