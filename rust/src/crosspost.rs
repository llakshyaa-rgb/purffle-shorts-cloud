//! Optional multi-network publishing through Upload-Post.
//! Each network is isolated in the returned result: a relay failure never rolls back YouTube.
use anyhow::{Context,Result};
use reqwest::{Client,header::{AUTHORIZATION,HeaderValue}};
use serde_json::{json,Value};
use std::path::Path;
use tokio_util::sync::CancellationToken;
use tokio::fs;

const API:&str="https://api.upload-post.com/api";
fn posted_at()->String{chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs,true)}
fn relay_platforms(values:Vec<String>)->Vec<String>{
 let allowed=["tiktok","instagram","facebook","threads","x","linkedin","bluesky","pinterest"];
 let mut seen=std::collections::HashSet::new();
 values.into_iter().map(|v|v.trim().to_ascii_lowercase()).filter(|v|allowed.contains(&v.as_str())&&seen.insert(v.clone())).collect()
}
fn cap(platform:&str)->usize{match platform{"x"=>280,"bluesky"=>300,"threads"=>500,"pinterest"=>500,_=>2200}}
fn caption(row:&Value,platform:&str)->String{
 let title_raw=row["title"].as_str().unwrap_or("Purffle video");
 let description_raw=row["description"].as_str().unwrap_or("");
 let title_re=regex::Regex::new(r"(?i)\s*#shorts\b").unwrap();
 let description_re=regex::Regex::new(r"(?i)(^|[^\w])#shorts\b[ \t]*").unwrap();
 let title=title_re.replace_all(title_raw,"").trim().to_owned();
 let description=description_re.replace_all(description_raw,"$1").trim().to_owned();
 let full=if description.is_empty(){title}else{format!("{}\n\n{}",title,description)};
 let max=cap(platform);if full.chars().count()<=max{return full;}
 let mut cut=full.chars().take(max.saturating_sub(1)).collect::<String>();if let Some(i)=cut.rfind(' '){cut.truncate(i);}while cut.chars().last().is_some_and(|ch|matches!(ch,' '|','|'.'|';'|':')){cut.pop();}cut.push('…');cut
}
fn auth(key:&str)->HeaderValue{HeaderValue::from_str(&format!("Apikey {key}")).unwrap_or(HeaderValue::from_static("Apikey"))}
pub async fn publish(config:&crate::config::EngineConfig,row:&Value,token:&CancellationToken)->Value{
 if token.is_cancelled(){return json!({"error":"Cancelled"});}
 let requested=relay_platforms(config.list("PUBLISH_TO"));
 if requested.is_empty(){return json!({});}
 let mut results=serde_json::Map::new();
 let ig_user=config.string("INSTAGRAM_USER_ID").unwrap_or("").trim();
 let ig_token=config.string("INSTAGRAM_ACCESS_TOKEN").unwrap_or("").trim();
 let direct_instagram=requested.iter().any(|p|p=="instagram")&&!ig_user.is_empty()&&!ig_token.is_empty();
 let relay=requested.iter().filter(|p|!(*p=="instagram"&&direct_instagram)).cloned().collect::<Vec<_>>();
 if direct_instagram{
  let path=row["video_path"].as_str().unwrap_or("");
  let result=if path.is_empty()||!Path::new(path).is_file(){json!({"status":"failed","error":"Video file is missing.","at":posted_at()})}
   else{publish_instagram(config,row,path,ig_user,ig_token,token).await.unwrap_or_else(|e|json!({"status":"failed","error":format!("{e:#}"),"at":posted_at()}))};
  results.insert("instagram".into(),result);
 }
 if !relay.is_empty(){
  let key=config.string("UPLOAD_POST_API_KEY").unwrap_or("").trim();
  let user=config.string("UPLOAD_POST_USER").unwrap_or("").trim();
  if key.is_empty()||user.is_empty(){
   for p in relay{results.insert(p,json!({"status":"skipped","error":"Set UPLOAD_POST_API_KEY and UPLOAD_POST_USER to enable this network. Instagram can also publish directly with its Meta API credentials.","at":posted_at()}));}
  }else{
   let path=row["video_path"].as_str().unwrap_or("");
   let published=if path.is_empty()||!Path::new(path).is_file(){Err(anyhow::anyhow!("Video file is missing."))}
    else{publish_relay(config,row,path,&relay,key,user,token).await};
   match published{Ok(v)=>if let Some(map)=v.as_object(){for(k,value)in map{results.insert(k.clone(),value.clone());}},
    Err(e)=>for p in relay{results.insert(p,json!({"status":"failed","error":format!("{e:#}"),"at":posted_at()}));}}
  }
 }
 Value::Object(results)
}
async fn publish_instagram(config:&crate::config::EngineConfig,row:&Value,path:&str,user:&str,access_token:&str,cancel:&CancellationToken)->Result<Value>{
 // The official Instagram API cannot schedule Reels; Python-compatible behaviour is to publish now.
 let version=config.string("INSTAGRAM_API_VERSION").unwrap_or("v25.0");
 let api=format!("https://graph.facebook.com/{version}");
 let client=Client::builder().timeout(std::time::Duration::from_secs(900)).build()?;
 let caption=caption(row,"instagram");
 let mut params=vec![("media_type".to_owned(),"REELS".to_owned()),("upload_type".to_owned(),"resumable".to_owned()),("caption".to_owned(),caption)];
 if let Some(at)=row["cover_at"].as_f64(){params.push(("thumb_offset".into(),((at*1000.0).round() as i64).to_string()));}
 let response=tokio::select!{_ = cancel.cancelled()=>anyhow::bail!("Publishing cancelled"),result=client.post(format!("{api}/{user}/media"))
  .query(&params).header(AUTHORIZATION,format!("OAuth {access_token}")).send()=>result?};
 let container:Value=response.error_for_status()?.json().await?;
 let id=container["id"].as_str().context("Instagram did not return a Reel container ID")?;
 let uri=container["uri"].as_str().map(str::to_owned).unwrap_or_else(||format!("https://rupload.facebook.com/ig-api-upload/{version}/{id}"));
 let file=fs::File::open(path).await?;let size=file.metadata().await?.len();
 let stream=tokio_util::io::ReaderStream::new(file);
 tokio::select!{_ = cancel.cancelled()=>anyhow::bail!("Publishing cancelled"),result=client.post(uri).header(AUTHORIZATION,format!("OAuth {access_token}")).header("offset","0")
  .header("file_size",size.to_string()).body(reqwest::Body::wrap_stream(stream)).send()=>{result?.error_for_status()?;}};
 let mut finished=false;
 for _ in 0..60{
  tokio::select!{_ = cancel.cancelled()=>anyhow::bail!("Publishing cancelled"),_ = tokio::time::sleep(std::time::Duration::from_secs(5))=>{}}
  let response=tokio::select!{_ = cancel.cancelled()=>anyhow::bail!("Publishing cancelled"),result=client.get(format!("{api}/{id}")).query(&[("fields","status_code,status")])
   .header(AUTHORIZATION,format!("OAuth {access_token}")).send()=>result?};
  let status:Value=response.error_for_status()?.json().await?;
  match status["status_code"].as_str().unwrap_or(""){
   "FINISHED"|"PUBLISHED"=>{finished=true;break;},
   "ERROR"|"EXPIRED"=>anyhow::bail!("Instagram video processing failed: {}",status["status"].as_str().unwrap_or("unknown error")),
   _=>{}
  }
 }
 if !finished {
  return Ok(json!({"status":"submitted","id":id,"error":"Instagram is still processing this Reel; it has not been published yet.","at":posted_at()}));
 }
 let response=tokio::select!{_ = cancel.cancelled()=>anyhow::bail!("Publishing cancelled"),result=client.post(format!("{api}/{user}/media_publish")).query(&[("creation_id",id)])
  .header(AUTHORIZATION,format!("OAuth {access_token}")).send()=>result?};
 let published:Value=response.error_for_status()?.json().await?;
 let media_id=published["id"].as_str().unwrap_or("");
 let permalink=if media_id.is_empty(){String::new()}else{
  match client.get(format!("{api}/{media_id}")).query(&[("fields","permalink")]).header(AUTHORIZATION,format!("OAuth {access_token}")).send().await{
   Ok(response)=>response.json::<Value>().await.ok().and_then(|v|v["permalink"].as_str().map(str::to_owned)).unwrap_or_default(),
   Err(_)=>String::new()
  }
 };
 Ok(json!({"status":"posted","id":media_id,"url":permalink,"at":posted_at()}))
}
async fn publish_relay(config:&crate::config::EngineConfig,row:&Value,path:&str,platforms:&[String],key:&str,user:&str,cancel:&CancellationToken)->Result<Value>{
 anyhow::ensure!(!cancel.is_cancelled(),"Publishing cancelled");
 let file=fs::File::open(path).await.context("open video for cross-posting")?;
 let size=file.metadata().await?.len();
 let stream=tokio_util::io::ReaderStream::new(file);
 let body=reqwest::Body::wrap_stream(stream);
 let name=Path::new(path).file_name().and_then(|s|s.to_str()).unwrap_or("purffle.mp4");
 let relay_title=regex::Regex::new(r"(?i)\s*#shorts\b").unwrap()
  .replace_all(row["title"].as_str().unwrap_or("Purffle video"),"").trim().to_owned();
 let mut form=reqwest::multipart::Form::new().text("user",user.to_owned())
  .text("title",relay_title)
  .text("async_upload","true");
 for p in platforms{
  form=form.text("platform[]",p.clone()).text(format!("{p}_title"),caption(row,p));
 }
 let privacy=config.string("TIKTOK_PRIVACY").unwrap_or("");
 if platforms.iter().any(|p|p=="tiktok")&&!privacy.is_empty(){form=form.text("privacy_level",privacy.to_owned());}
 if platforms.iter().any(|p|p=="instagram"){if let Some(at)=row["cover_at"].as_f64(){form=form.text("thumb_offset",((at*1000.0).round() as i64).to_string());}}
 if let Some(at)=row["publish_at"].as_str().filter(|s|!s.is_empty()){
  let utc=chrono::DateTime::parse_from_rfc3339(at).map(|v|v.with_timezone(&chrono::Utc).format("%Y-%m-%dT%H:%M:%SZ").to_string()).unwrap_or_else(|_|at.to_owned());
  form=form.text("scheduled_date",utc);
 }
 let folder=Path::new(path).parent().and_then(|p|p.file_name()).and_then(|v|v.to_str()).unwrap_or("");
 let key_id=format!("purffle-{}-{}-{}",row["created_at"].as_str().unwrap_or(""),folder,platforms.join("-")).chars().take(200).collect::<String>();
 let part=reqwest::multipart::Part::stream_with_length(body,size).file_name(name.to_owned()).mime_str("video/mp4")?;
 let form=form.part("video",part);
 let client=Client::builder().timeout(std::time::Duration::from_secs(900)).build()?;
 let response=tokio::select!{_ = cancel.cancelled()=>anyhow::bail!("Publishing cancelled"),result=client.post(format!("{API}/upload")).header(AUTHORIZATION,auth(key)).header("Idempotency-Key",key_id).multipart(form).send()=>result?};
 let status=response.status();let body=response.text().await?;
 if !status.is_success(){
  let hint=match status.as_u16(){401=>" — check UPLOAD_POST_API_KEY",403=>" — your Upload-Post plan may not allow this network",404=>" — check UPLOAD_POST_USER profile name",429=>" — Upload-Post monthly limit may be exhausted",_=>""};
  anyhow::bail!("Upload-Post returned HTTP {status}: {}{hint}",body.chars().take(600).collect::<String>());
 }
 let parsed:Value=serde_json::from_str(&body).context("Upload-Post returned invalid JSON")?;
 if status.as_u16()==202||parsed.get("job_id").is_some(){
  return Ok(Value::Object(platforms.iter().map(|p|(p.clone(),json!({"status":"scheduled","id":parsed["job_id"],"at":posted_at()}))).collect()));
 }
 if let Some(results)=parsed.get("results").and_then(Value::as_object){return Ok(normalize(results,platforms));}
 let request_id=parsed["request_id"].as_str().unwrap_or("");
 if request_id.is_empty(){anyhow::bail!("Upload-Post returned neither results nor request_id");}
 for _ in 0..36{
  tokio::select!{_ = cancel.cancelled()=>anyhow::bail!("Publishing cancelled"),_ = tokio::time::sleep(std::time::Duration::from_secs(5))=>{}}
  let response=tokio::select!{_ = cancel.cancelled()=>anyhow::bail!("Publishing cancelled"),result=client.get(format!("{API}/uploadposts/status")).query(&[("request_id",request_id)])
   .header(AUTHORIZATION,auth(key)).send()=>result?};
  if !response.status().is_success(){continue;}
  let value:Value=response.json().await?;
  if matches!(value["status"].as_str(),Some("completed"|"failed")){
   let results=value["results"].as_array().cloned().unwrap_or_default();
   let mut map=serde_json::Map::new();for v in results{if let Some(platform)=v["platform"].as_str(){map.insert(platform.to_owned(),v);}}
   let mut normalized=normalize(&map,platforms);
   if value["status"].as_str()==Some("failed"){
    let message=value["message"].as_str().unwrap_or("Upload-Post reported a failure");
    if let Some(items)=normalized.as_object_mut(){for item in items.values_mut(){if item["status"].as_str()==Some("submitted"){item["status"]=json!("failed");item["error"]=json!(message);}}}
   }
   return Ok(normalized);
  }
 }
 Ok(Value::Object(platforms.iter().map(|p|(p.clone(),json!({"status":"submitted","id":request_id,"note":"Upload-Post is still processing this network.","at":posted_at()}))).collect()))
}
fn normalize(results:&serde_json::Map<String,Value>,platforms:&[String])->Value{
 Value::Object(platforms.iter().map(|p|{
  let v=results.get(p).cloned().unwrap_or(Value::Null);
  let skipped=v["skipped"].as_bool()==Some(true);
  let inbox=v["fallback_to_inbox"].as_bool()==Some(true);
  let success=v["success"].as_bool()==Some(true);
  let status=if skipped{"skipped"}else if success{if inbox{"draft"}else{"posted"}}else if v.is_null(){"submitted"}else{"failed"};
  let error=v["error"].as_str().or(v["message"].as_str()).or(v["skip_reason"].as_str())
   .map(str::to_owned).or_else(||if inbox{Some("Sent to the TikTok inbox: open TikTok to publish it.".into())}
    else if skipped{Some("This network is not connected in Upload-Post.".into())}else{None});
  let id=v["post_id"].as_str().or(v["publish_id"].as_str()).or(v["container_id"].as_str())
   .or(v["job_id"].as_str()).or(v["id"].as_str());
  (p.clone(),json!({"status":status,"url":v["url"],"id":id,"error":error,"at":posted_at()}))
 }).collect())
}

#[cfg(test)]
mod platform_tests{
 use super::*;
 #[test]fn filters_youtube_unknown_and_duplicate_destinations(){
  assert_eq!(relay_platforms(vec!["youtube".into(),"Instagram".into(),"x".into(),"instagram".into(),"unknown".into(),"tiktok".into()]),
   vec!["instagram".to_owned(),"x".to_owned(),"tiktok".to_owned()]);
 }
 #[test]fn caption_removes_shorts_tag_only_at_python_word_boundaries(){
  assert_eq!(caption(&json!({"title":"Title","description":"hello #shorts test"}),"instagram"),"Title\n\nhello test");
  assert_eq!(caption(&json!({"title":"Title","description":"café#shorts test"}),"instagram"),"Title\n\ncafé#shorts test");
 }
 #[test]fn caption_matches_python_when_an_overlong_caption_has_no_spaces(){
  let value=caption(&json!({"title":"x".repeat(2300)}),"instagram");
  assert_eq!(value.chars().count(),2200);
  assert!(value.starts_with("xxx")&&value.ends_with("…"));
 }
}
