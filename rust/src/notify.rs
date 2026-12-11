//! Best-effort Discord, Slack and generic JSON webhooks. Notification failures never fail jobs.
use reqwest::Client;
use serde_json::{json,Value};
use anyhow::Result;
pub fn message(event:&str,title:&str,url:&str,detail:&str)->String{
 let icon=match event{"rendered"=>"🎬","uploaded"=>"✅","scheduled"=>"🗓️","queued"=>"⏳","failed"=>"❌",_=>"•"};
 let mut p=vec![format!("{icon} **{}**: {}",capitalize(event),if title.is_empty(){"video"}else{title})];
 if !url.is_empty(){p.push(url.into());}if !detail.is_empty(){p.push(detail.chars().take(300).collect());}p.join("\n")
}
fn capitalize(s:&str)->String{let mut c=s.chars();c.next().map(|x|x.to_uppercase().to_string()+c.as_str()).unwrap_or_default()}
pub async fn send(client:&Client,webhook:&str,event:&str,data:Value)->Result<()>{
 if webhook.trim().is_empty(){return Ok(());}
 let title=data.get("title").and_then(Value::as_str).unwrap_or("");
 let url=data.get("url").and_then(Value::as_str).unwrap_or("");
 let detail=data.get("detail").and_then(Value::as_str).unwrap_or("");
 let text=message(event,title,url,detail);
 let body=if webhook.contains("discord.com/api/webhooks")||webhook.contains("discordapp.com/api/webhooks"){
  json!({"content":text.chars().take(1900).collect::<String>(),"username":"PurffleShorts"})
 }else if webhook.contains("hooks.slack.com"){json!({"text":text.replace("**","*")})}
 else{let mut obj=data.as_object().cloned().unwrap_or_default();obj.insert("event".into(),json!(event));obj.insert("text".into(),json!(text));Value::Object(obj)};
 // Python notifications use a 15-second timeout and run off the render thread.
 // Bound this request too, so a stalled webhook cannot hold up a completed job.
 let response=client.post(webhook).timeout(std::time::Duration::from_secs(15)).json(&body).send().await?;
 if !response.status().is_success(){anyhow::bail!("notification webhook returned HTTP {}",response.status());}
 Ok(())
}
