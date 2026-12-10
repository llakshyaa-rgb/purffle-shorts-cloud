//! Optional multi-network publishing through Upload-Post.
//! Each network is isolated in the returned result: a relay failure never rolls back YouTube.
use anyhow::{Context,Result};
use reqwest::{Client,header::{AUTHORIZATION,HeaderValue}};
use serde_json::{json,Value};
use std::path::Path;
use tokio::fs;

const API:&str="https://api.upload-post.com/api";
fn cap(platform:&str)->usize{match platform{"x"=>280,"bluesky"=>300,"threads"=>500,"pinterest"=>500,_=>2200}}
fn caption(row:&Value,platform:&str)->String{
 let title=row["title"].as_str().unwrap_or("Purffle video").replace("#shorts","");
 let description=row["description"].as_str().unwrap_or("").replace("#shorts","");
 let full=if description.trim().is_empty(){title.trim().to_owned()}else{format!("{}\n\n{}",title.trim(),description.trim())};
 let max=cap(platform);if full.len()<=max{return full;}
 let mut cut=full.chars().take(max.saturating_sub(1)).collect::<String>();if let Some(i)=cut.rfind(' '){cut.truncate(i);}cut.push('…');cut
}
fn auth(key:&str)->HeaderValue{HeaderValue::from_str(&format!("Apikey {key}")).unwrap_or(HeaderValue::from_static("Apikey"))}
pub async fn publish(config:&crate::config::EngineConfig,row:&Value)->Value{
 let requested=config.list("PUBLISH_TO").into_iter().filter(|p|p!="youtube").collect::<Vec<_>>();
 if requested.is_empty(){return json!({});}
 let key=config.string("UPLOAD_POST_API_KEY").unwrap_or("").trim();
 let user=config.string("UPLOAD_POST_USER").unwrap_or("").trim();
 if key.is_empty()||user.is_empty(){
  return Value::Object(requested.into_iter().map(|p|(p,json!({"status":"skipped","error":"Set UPLOAD_POST_API_KEY and UPLOAD_POST_USER to enable this network."}))).collect());
 }
 let path=row["video_path"].as_str().unwrap_or("");
 if path.is_empty()||!Path::new(path).is_file(){
  return Value::Object(requested.into_iter().map(|p|(p,json!({"status":"failed","error":"Video file is missing."}))).collect());
 }
 match publish_relay(config,row,path,&requested,key,user).await{
  Ok(v)=>v,
  Err(e)=>Value::Object(requested.into_iter().map(|p|(p,json!({"status":"failed","error":format!("{e:#}")}))).collect())
 }
}
async fn publish_relay(config:&crate::config::EngineConfig,row:&Value,path:&str,platforms:&[String],key:&str,user:&str)->Result<Value>{
 let bytes=fs::read(path).await.context("read video for cross-posting")?;
 let name=Path::new(path).file_name().and_then(|s|s.to_str()).unwrap_or("purffle.mp4");
 let mut form=reqwest::multipart::Form::new().text("user",user.to_owned())
  .text("title",row["title"].as_str().unwrap_or("Purffle video").replace("#shorts",""))
  .text("async_upload","true");
 for p in platforms{
  form=form.text("platform[]",p.clone()).text(format!("{p}_title"),caption(row,p));
 }
 let privacy=config.string("TIKTOK_PRIVACY").unwrap_or("");
 if platforms.iter().any(|p|p=="tiktok")&&!privacy.is_empty(){form=form.text("privacy_level",privacy.to_owned());}
 if let Some(at)=row["publish_at"].as_str().filter(|s|!s.is_empty()){
  form=form.text("scheduled_date",at.to_owned());
 }
 let key_id=format!("purffle-{}-{}-{}",row["id"].as_i64().unwrap_or(0),row["created_at"].as_str().unwrap_or(""),platforms.join("-"));
 let part=reqwest::multipart::Part::bytes(bytes).file_name(name.to_owned()).mime_str("video/mp4")?;
 let form=form.part("video",part);
 let client=Client::builder().timeout(std::time::Duration::from_secs(900)).build()?;
 let response=client.post(format!("{API}/upload")).header(AUTHORIZATION,auth(key)).header("Idempotency-Key",key_id).multipart(form).send().await?;
 let status=response.status();let body=response.text().await?;
 anyhow::ensure!(status.is_success(),"Upload-Post returned HTTP {status}: {}",body.chars().take(600).collect::<String>());
 let parsed:Value=serde_json::from_str(&body).context("Upload-Post returned invalid JSON")?;
 if status.as_u16()==202||parsed.get("job_id").is_some(){
  return Ok(Value::Object(platforms.iter().map(|p|(p.clone(),json!({"status":"scheduled","id":parsed["job_id"]}))).collect()));
 }
 if let Some(results)=parsed.get("results").and_then(Value::as_object){return Ok(normalize(results,platforms));}
 let request_id=parsed["request_id"].as_str().unwrap_or("");
 if request_id.is_empty(){anyhow::bail!("Upload-Post returned neither results nor request_id");}
 for _ in 0..36{
  tokio::time::sleep(std::time::Duration::from_secs(5)).await;
  let response=client.get(format!("{API}/uploadposts/status")).query(&[("request_id",request_id)])
   .header(AUTHORIZATION,auth(key)).send().await?;
  if !response.status().is_success(){continue;}
  let value:Value=response.json().await?;
  if matches!(value["status"].as_str(),Some("completed"|"failed")){
   let results=value["results"].as_array().cloned().unwrap_or_default();
   let mut map=serde_json::Map::new();for v in results{if let Some(platform)=v["platform"].as_str(){map.insert(platform.to_owned(),v);}}
   return Ok(normalize(&map,platforms));
  }
 }
 Ok(Value::Object(platforms.iter().map(|p|(p.clone(),json!({"status":"submitted","id":request_id,"note":"Upload-Post is still processing this network."}))).collect()))
}
fn normalize(results:&serde_json::Map<String,Value>,platforms:&[String])->Value{
 Value::Object(platforms.iter().map(|p|{
  let v=results.get(p).cloned().unwrap_or(Value::Null);
  let status=if v["skipped"].as_bool()==Some(true){"skipped"}else if v["success"].as_bool()==Some(true){
   if v["fallback_to_inbox"].as_bool()==Some(true){"draft"}else{"posted"}
  }else if v.is_null(){"submitted"}else{"failed"};
  (p.clone(),json!({"status":status,"url":v["url"],"id":v["post_id"].as_str().or(v["publish_id"].as_str()).or(v["container_id"].as_str()),
   "error":v["error"].as_str().or(v["message"].as_str()).or(v["skip_reason"].as_str())}))
 }).collect())
}
