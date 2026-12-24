//! MCP stdio bridge for Claude Desktop, Claude Code, Cursor and other MCP clients.
//! The Rust Studio service must be running; MCP forwards typed tools to its authenticated API.
use anyhow::{Context,Result};
use reqwest::{Client,header::{HeaderMap,HeaderValue}};
use serde_json::{json,Value};
use tokio::io::{AsyncBufReadExt,AsyncWriteExt,BufReader};

const PROTOCOL_VERSIONS:&[&str]=&["2025-06-18","2025-03-26","2024-11-05"];

const TOOLS:&str=r#"[
 {"name":"make_short","description":"Generate and render a complete video. Publishing happens only when the caller explicitly sets upload=true.","inputSchema":{"type":"object","properties":{"topic":{"type":"string"},"source":{"type":"string","enum":["niche","search","trending","wikipedia","reddit","rss","file","queue"]},"niche":{"type":"string"},"niches":{"type":"array","items":{"type":"string"}},"privacy":{"type":"string","enum":["public","unlisted","private"]},"publish_to":{"type":"array","items":{"type":"string","enum":["youtube","instagram","tiktok","facebook","x","threads","pinterest","linkedin","bluesky"]}},"publish_times":{"type":"array","items":{"type":"string","pattern":"^([01]?[0-9]|2[0-3]):[0-5][0-9]$"}},"style":{"type":"string","enum":["auto","facts","story","listicle","myth","quiz","motivational","news","explainer","dialogue","chat","reddit"],"description":"Video format. dialogue = two voices talking; chat = animated text-message story; reddit = first-person story that opens on a post card."},"language":{"type":"string"},"duration_seconds":{"type":"integer","minimum":10,"maximum":170},"aspect":{"type":"string","enum":["9:16","16:9","1:1","4:5"]},"script":{"type":"object"},"music":{"type":"boolean"},"grade":{"type":"string"},"url":{"type":"string"},"from_file":{"type":"string"},"creative_brief":{"type":"string"},"offline_demo":{"type":"boolean"},"no_review":{"type":"boolean"},"tts":{"type":"string"},"voice":{"type":"string"},"voice_b":{"type":"string"},"caption_style":{"type":"string"},"caption_position":{"type":"string"},"caption_font":{"type":"string"},"caption_fontsize":{"type":"integer"},"caption_max_words":{"type":"integer","minimum":1,"maximum":12},"caption_uppercase":{"type":"boolean"},"caption_emphasis":{"type":"boolean"},"end_cta":{"type":"string"},"transition":{"type":"string"},"resolution":{"type":"string"},"fps":{"type":"integer"},"sound_effects":{"type":"boolean"},"clip_jump_cuts":{"type":"boolean"},"clip_zoom":{"type":"boolean"},"no_emoji":{"type":"boolean"},"emoji":{"type":"boolean"},"upload":{"type":"boolean"},"ken_burns":{"type":"boolean"},"progress_bar":{"type":"boolean"},"hook_overlay":{"type":"boolean"},"watermark":{"type":"string"},"background_video":{"type":"string"},"background_layout":{"type":"string","enum":["full","split"]},"layout":{"type":"string","enum":["full","split"]},"music_volume":{"type":"number","minimum":0,"maximum":1.5},"voice_volume":{"type":"number","minimum":0.1,"maximum":2},"sfx_volume":{"type":"number","minimum":0,"maximum":2},"crf":{"type":"integer","minimum":0,"maximum":35},"provider":{"type":"string"},"model":{"type":"string"},"visual_sources":{"type":"array","items":{"type":"string","enum":["local","cloudflare","pexels","pixabay","commons","wikimedia","openai","openai-images","pollinations","ai","dalle","gpt-image"]}},"encoder":{"type":"string","enum":["libx264","h264_nvenc","h264_videotoolbox","auto"]},"also_languages":{"type":"array","items":{"type":"string"}},"demo":{"type":"boolean"}},"required":[]} },
 {"name":"draft_script","description":"Draft a script without rendering a video.","inputSchema":{"type":"object","properties":{"topic":{"type":"string"},"style":{"type":"string","enum":["auto","facts","story","listicle","myth","quiz","motivational","news","explainer","dialogue","chat","reddit"],"description":"Video format. dialogue = two voices talking; chat = animated text-message story; reddit = first-person story that opens on a post card."},"language":{"type":"string"},"duration_seconds":{"type":"integer","minimum":10,"maximum":170},"url":{"type":"string"},"from_file":{"type":"string"},"creative_brief":{"type":"string"}},"required":[]} },
 {"name":"clip_video","description":"Create vertical clips from a local video or public URL. Only use content the user may reuse.","inputSchema":{"type":"object","properties":{"source":{"type":"string"},"count":{"type":"integer","minimum":1,"maximum":10},"crop":{"type":"string","enum":["center","blur","face"]},"prompt":{"type":"string"},"jump_cuts":{"type":"boolean"},"zoom":{"type":"boolean"},"min_seconds":{"type":"integer"},"max_seconds":{"type":"integer"},"no_jump_cuts":{"type":"boolean"},"no_zoom":{"type":"boolean"},"upload":{"type":"boolean"}},"required":["source"]}},
 {"name":"plan_ideas","description":"Generate ideas and add them to the Studio idea queue.","inputSchema":{"type":"object","properties":{"count":{"type":"integer","minimum":1,"maximum":50},"niche":{"type":"string"},"niches":{"type":"array","items":{"type":"string"}}}}},
 {"name":"list_videos","description":"List recent videos from the Studio library.","inputSchema":{"type":"object","properties":{"limit":{"type":"integer","minimum":1,"maximum":100},"status":{"type":"string"},"q":{"type":"string"}}}},
 {"name":"upload_video","description":"Publish a rendered video to configured destinations. Only call when the user explicitly requests publishing.","inputSchema":{"type":"object","properties":{"id":{"type":"integer"}},"required":["id"]}},
 {"name":"upload_pending","description":"Queue rendered, queued, scheduled, uploaded or cross-posted videos for publishing or retrying incomplete destinations. Only call when the user explicitly requests publishing.","inputSchema":{"type":"object","properties":{}}},
 {"name":"translate_video","description":"Create a translated video variant with localized narration/dialogue and reused source visuals.","inputSchema":{"type":"object","properties":{"id":{"type":"integer"},"language":{"type":"string"}},"required":["id","language"]}},
 {"name":"make_next","description":"Run one Auto Creator cycle using queued ideas or configured topic sources. Supports the same generation overrides as the CLI Run command.","inputSchema":{"type":"object","properties":{"upload":{"type":"boolean"},"topic":{"type":"string"},"source":{"type":"string"},"niche":{"type":"string"},"niches":{"type":"array","items":{"type":"string"}},"style":{"type":"string"},"language":{"type":"string"},"duration":{"type":"integer"},"duration_seconds":{"type":"integer"},"provider":{"type":"string"},"model":{"type":"string"},"tts":{"type":"string"},"voice":{"type":"string"},"voice_b":{"type":"string"},"no_review":{"type":"boolean"},"also_languages":{"type":"array","items":{"type":"string"}},"visual_sources":{"type":"array","items":{"type":"string"}},"caption_style":{"type":"string"},"caption_position":{"type":"string"},"grade":{"type":"string"},"transition":{"type":"string"},"aspect":{"type":"string"},"resolution":{"type":"string"},"fps":{"type":"integer"},"encoder":{"type":"string"},"music":{"type":"boolean"},"clip_jump_cuts":{"type":"boolean"},"clip_zoom":{"type":"boolean"},"background_video":{"type":"string"},"background_layout":{"type":"string"},"sound_effects":{"type":"boolean"},"no_emoji":{"type":"boolean"},"privacy":{"type":"string"},"publish_times":{"type":"array","items":{"type":"string"}},"publish_to":{"type":"array","items":{"type":"string"}},"workers":{"type":"integer"}}}},
 {"name":"job_status","description":"Get the current state and result of a queued video job.","inputSchema":{"type":"object","properties":{"id":{"type":"integer"}},"required":["id"]}},
 {"name":"retry_job","description":"Retry a failed or cancelled generation, clip, translation or upload job.","inputSchema":{"type":"object","properties":{"id":{"type":"integer"}},"required":["id"]}},
 {"name":"stats","description":"Refresh public video views, likes and comments plus optional retention metrics. Use growth_report for channel and YPP metrics.","inputSchema":{"type":"object","properties":{}}},
 {"name":"providers","description":"List configured model providers.","inputSchema":{"type":"object","properties":{}}},
 {"name":"voices","description":"List available voices for a language.","inputSchema":{"type":"object","properties":{"lang":{"type":"string"}}}},
 {"name":"ideas","description":"List pending ideas.","inputSchema":{"type":"object","properties":{"limit":{"type":"integer"},"status":{"type":"string"}}}},
 {"name":"auth_status","description":"Check YouTube connection status.","inputSchema":{"type":"object","properties":{}}}
,
 {"name":"get_video","description":"Fetch one video record and its available metadata.","inputSchema":{"type":"object","properties":{"id":{"type":"integer"}},"required":["id"]}},
 {"name":"delete_video","description":"Delete a video record and its associated generated files.","inputSchema":{"type":"object","properties":{"id":{"type":"integer"}},"required":["id"]}},
 {"name":"approve_video","description":"Approve or return a video to pending approval. Private-only records cannot be approved.","inputSchema":{"type":"object","properties":{"id":{"type":"integer"},"approved":{"type":"boolean"}},"required":["id","approved"]}},
 {"name":"schedule_video","description":"Set or clear a video's publish time using an ISO-8601 timestamp.","inputSchema":{"type":"object","properties":{"id":{"type":"integer"},"publish_at":{"type":"string","description":"ISO-8601 timestamp; empty string clears the schedule."}},"required":["id","publish_at"]}},
 {"name":"cancel_job","description":"Cancel a running Studio job.","inputSchema":{"type":"object","properties":{"id":{"type":"integer"}},"required":["id"]}},
 {"name":"list_assets","description":"List reusable visual assets from the Studio library.","inputSchema":{"type":"object","properties":{"q":{"type":"string"},"limit":{"type":"integer","minimum":1,"maximum":500}}}},
 {"name":"add_idea","description":"Add a topic to the Studio idea queue.","inputSchema":{"type":"object","properties":{"subject":{"type":"string"},"style":{"type":"string"},"notes":{"type":"string"}},"required":["subject"]}},
 {"name":"delete_idea","description":"Remove an idea from the Studio queue.","inputSchema":{"type":"object","properties":{"id":{"type":"integer"}},"required":["id"]}},
 {"name":"clear_ideas","description":"Clear pending ideas from the Studio queue.","inputSchema":{"type":"object","properties":{}}},
 {"name":"save_learning_notes","description":"Save creator-learning notes used by future script generation.","inputSchema":{"type":"object","properties":{"notes":{"type":"string"}},"required":["notes"]}},
 {"name":"growth_report","description":"Get the cached channel/YPP planning metrics snapshot. Use growth refresh to fetch fresh estimates; YouTube Studio Earn remains authoritative.","inputSchema":{"type":"object","properties":{}}},
 {"name":"doctor","description":"Run Studio diagnostics and configuration checks.","inputSchema":{"type":"object","properties":{}}},
 {"name":"effects","description":"List available render effect presets.","inputSchema":{"type":"object","properties":{}}},
 {"name":"search_media","description":"Search configured stock visual providers for scene media.","inputSchema":{"type":"object","properties":{"query":{"type":"string"},"kind":{"type":"string","enum":["video","photo","image","any"]},"orientation":{"type":"string","enum":["portrait","landscape","square"]},"sources":{"type":"array","items":{"type":"string"}},"limit":{"type":"integer","minimum":1,"maximum":30}},"required":["query"]}},
 {"name":"download_media","description":"Download a visual asset from a supported media URL into the Studio asset folder.","inputSchema":{"type":"object","properties":{"url":{"type":"string","format":"uri"}},"required":["url"]}},
 {"name":"synthesize_audio","description":"Synthesize a speech track with the configured TTS provider.","inputSchema":{"type":"object","properties":{"text":{"type":"string"},"language":{"type":"string"},"voice":{"type":"string"},"engine":{"type":"string"},"filename":{"type":"string"}},"required":["text"]}},
 {"name":"direct_visual_plan","description":"Generate the shot-by-shot visual direction for an existing script.","inputSchema":{"type":"object","properties":{"script":{"type":"object"}},"required":["script"]}}

]"#;

fn tool_definitions()->Value{serde_json::from_str(TOOLS).unwrap_or_else(|_|json!([]))}
fn arg_duration(args:&Value)->Value{
 let Some(value)=args.get("duration_seconds").filter(|v|!v.is_null()).or_else(||args.get("duration").filter(|v|!v.is_null()))else{return Value::Null;};
 if let Some(seconds)=value.as_i64(){if seconds==0{Value::Null}else{json!(seconds.clamp(10,170))}}
 else if let Some(seconds)=value.as_u64(){if seconds==0{Value::Null}else{json!(seconds.clamp(10,170))}}
 else if let Some(seconds)=value.as_str().and_then(|value|value.parse::<i64>().ok()){json!(seconds.clamp(10,170))}
 else{Value::Null}
}
fn arg_niches(args:&Value)->Vec<Value>{
 if let Some(values)=args.get("niches").and_then(Value::as_array){return values.clone();}
 args.get("niche").and_then(Value::as_str).map(|value|vec![Value::String(value.to_owned())]).unwrap_or_default()
}
fn arg_publish_times(args:&Value)->Value{
 if let Some(values)=args.get("publish_times").and_then(Value::as_array){return Value::Array(values.clone());}
 args.get("publish_times").and_then(Value::as_str).map(|value|Value::Array(value.split(',').map(str::trim).filter(|v|!v.is_empty()).map(|v|Value::String(v.to_owned())).collect())).unwrap_or(Value::Null)
}
fn normalize_make_next(args:&Value)->Value{
 let mut body=args.clone();
 let Some(object)=body.as_object_mut() else{return json!({});};
 object.insert("_mcp_explicit_upload".into(),json!(true));
 if !object.get("upload").and_then(Value::as_bool).unwrap_or(false){object.insert("upload".into(),json!(false));}
 if object.get("duration").is_none_or(Value::is_null){
  if let Some(duration)=args.get("duration_seconds").filter(|v|!v.is_null()){object.insert("duration".into(),duration.clone());}
 }
 if !object.contains_key("niches"){
  let niches=arg_niches(args);
  if !niches.is_empty(){object.insert("niches".into(),Value::Array(niches));}
 }
 if let Some(times)=args.get("publish_times"){object.insert("publish_times".into(),arg_publish_times(args));}
 body
}
fn is_terminal_job(status:&str)->bool{matches!(status,"done"|"completed"|"succeeded"|"failed"|"cancelled"|"interrupted")}

#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn tool_catalog_is_valid_and_has_all_core_mcp_actions(){
  let tools=tool_definitions();
  let names=tools.as_array().unwrap().iter().filter_map(|v|v["name"].as_str()).collect::<Vec<_>>();
  for required in ["make_short","draft_script","clip_video","plan_ideas","list_videos","upload_video","upload_pending","translate_video","make_next","stats","providers","voices","ideas","auth_status","get_video","delete_video","approve_video","schedule_video","cancel_job","list_assets","add_idea","delete_idea","clear_ideas","save_learning_notes","growth_report","doctor","effects","search_media","download_media","synthesize_audio","direct_visual_plan"]{assert!(names.contains(&required));}
  let make=tools.as_array().unwrap().iter().find(|v|v["name"]=="make_short").unwrap();
  assert!(make.pointer("/inputSchema/properties/niches").is_some());
  assert!(make.pointer("/inputSchema/properties/clip_jump_cuts").is_some());
  let next=tools.as_array().unwrap().iter().find(|v|v["name"]=="make_next").unwrap();
  for key in ["topic","niches","duration","publish_to","publish_times","workers"]{
   assert!(next.pointer(&format!("/inputSchema/properties/{key}")).is_some());
  }
 }
 #[test]fn null_duration_alias_falls_through_to_the_other_name(){
  assert_eq!(arg_duration(&json!({\"duration_seconds\":null,\"duration\":42})),json!(42));
  assert_eq!(normalize_make_next(&json!({\"duration\":null,\"duration_seconds\":55}))[ \"duration\" ],json!(55));
 }
 #[test]fn cli_and_mcp_duration_names_are_both_accepted(){
  assert_eq!(arg_duration(&json!({"duration":45})),json!(45));
  assert_eq!(arg_duration(&json!({"duration_seconds":60})),json!(60));
 }
 #[test]fn niche_lists_survive_cli_and_mcp_argument_shapes(){
  assert_eq!(arg_niches(&json!({"niches":["science","history"]})),vec![json!("science"),json!("history")]);
  assert_eq!(arg_niches(&json!({"niche":"science"})),vec![json!("science")]);
 }
 #[test]fn mcp_generation_defaults_to_no_publishing(){
  assert_eq!(normalize_make_next(&json!({"topic":"test"}))["upload"],false);
  assert_eq!(normalize_make_next(&json!({"topic":"test","upload":true}))["upload"],true);
 }
 #[test]fn make_next_preserves_cli_generation_overrides(){
  let body=normalize_make_next(&json!({"topic":"test","duration":42,"niches":["science"],"upload":false,"publish_times":"09:30,18:45"}));
  assert_eq!(body["topic"],"test");
  assert_eq!(body["duration"],42);
  assert_eq!(body["niches"],json!(["science"]));
  assert_eq!(body["publish_times"],json!(["09:30","18:45"]));
  assert_eq!(body["upload"],false);
 }
 #[test]fn publish_times_accept_cli_csv_and_mcp_arrays(){
  assert_eq!(arg_publish_times(&json!({"publish_times":"09:30, 18:45"})),json!(["09:30","18:45"]));
  assert_eq!(arg_publish_times(&json!({"publish_times":["09:30"]})),json!(["09:30"]));
 }
 #[test]fn negotiates_supported_mcp_protocol_versions(){
  assert!(PROTOCOL_VERSIONS.contains(&"2025-06-18"));
  assert!(PROTOCOL_VERSIONS.contains(&"2024-11-05"));
 }
 #[test]fn recognizes_the_rust_jobs_done_state(){
  assert!(is_terminal_job("done"));assert!(is_terminal_job("failed"));assert!(!is_terminal_job("running"));
 }
}

pub async fn run_tool(base_url:&str,token:&str,name:&str,args:Value)->Result<Value>{
 let client=Client::builder().timeout(std::time::Duration::from_secs(1800)).build()?;
 let config=crate::config::EngineConfig::from_env()?;
 let effective_token=if token.is_empty(){config.string("STUDIO_TOKEN").unwrap_or("").to_owned()}else{token.to_owned()};
 ensure_studio(&client,base_url,&effective_token).await?;
 call_tool(&client,base_url,&effective_token,name,args).await
}

async fn studio_healthy(client:&Client,base:&str,token:&str)->bool{
 let mut request=client.get(format!("{}/health",base.trim_end_matches('/'))).timeout(std::time::Duration::from_secs(1));
 if !token.is_empty(){request=request.header("X-Studio-Token",token);}
 request.send().await.is_ok_and(|response|response.status().is_success())
}
fn local_server_target(base:&str)->Option<(String,u16)>{
 let authority=base.strip_prefix("http://")?.split('/').next()?;
 let (host,port)=authority.rsplit_once(':')?;
 let port=port.parse::<u16>().ok()?;
 let host=host.trim_matches(['[',']']);
 match host{"localhost"|"127.0.0.1"=>Some(("127.0.0.1".into(),port)),"::1"=>Some(("[::1]".into(),port)),_=>None}
}
async fn ensure_studio(client:&Client,base:&str,token:&str)->Result<()>{
 if studio_healthy(client,base,token).await{return Ok(());}
 let Some((host,port))=local_server_target(base)else{
  anyhow::bail!("Studio at {base} is not reachable. For a remote engine, start Studio separately and check PURFFLE_ENGINE_URL/PURFFLE_ENGINE_TOKEN.");
 };
 let config=crate::config::EngineConfig::from_env()?;
 tracing::info!("Starting local Purffle Studio at {base} for standalone CLI/MCP");
 let task=tokio::spawn(async move{crate::server::serve(&host,port,config).await});
 for _ in 0..50{
  if studio_healthy(client,base,token).await{return Ok(());}
  if task.is_finished(){
   return match task.await{
    Ok(Ok(()))=>anyhow::bail!("The local Studio service exited before becoming ready."),
    Ok(Err(error))=>Err(error.context("Could not start the local Studio service for MCP")),
    Err(error)=>Err(error.into())
   };
  }
  tokio::time::sleep(std::time::Duration::from_millis(200)).await;
 }
 anyhow::bail!("Local Studio did not become healthy at {base} within 10 seconds.");
}

pub async fn serve(base_url:String,token:String)->Result<()> {
 let client=Client::builder().timeout(std::time::Duration::from_secs(1800)).build()?;
 let config=crate::config::EngineConfig::from_env()?;
 let token=if token.is_empty(){config.string("STUDIO_TOKEN").unwrap_or("").to_owned()}else{token};
 ensure_studio(&client,&base_url,&token).await?;
 let stdin=tokio::io::stdin();let mut lines=BufReader::new(stdin).lines();
 let mut stdout=tokio::io::stdout();
 while let Some(line)=lines.next_line().await? {
  if line.trim().is_empty(){continue;}
  let response=match serde_json::from_str::<Value>(&line){
   Ok(msg) if msg.is_object()=>handle(&client,&base_url,&token,msg).await,
   Ok(_)=>Some(json!({"jsonrpc":"2.0","id":null,"error":{"code":-32600,"message":"Invalid request"}})),
   Err(_)=>Some(json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}}))
  };
  if let Some(value)=response {
   stdout.write_all(serde_json::to_string(&value)?.as_bytes()).await?;
   stdout.write_all(b"\n").await?;stdout.flush().await?;
  }
 }
 Ok(())
}

fn tool_result_text(name:&str,value:&Value)->String{
 match name{
  "list_videos"=>{
   let Some(rows)=value.as_array()else{return value.to_string();};
   if rows.is_empty(){return "No videos yet.".into();}
   rows.iter().map(|row|{
    let id=row["id"].as_i64().unwrap_or(0);
    let status=row["status"].as_str().unwrap_or("unknown");
    let score=row["score"].as_i64().map(|score|format!(" score {score}")).or_else(||row["score"].as_f64().map(|score|format!(" score {:.0}",score))).unwrap_or_default();
    let title=row["title"].as_str().unwrap_or("Untitled");
    let link=row["youtube_id"].as_str().filter(|id|!id.is_empty()).map(|id|format!(" https://youtube.com/shorts/{id}")).unwrap_or_default();
    format!("#{id} {status}{score}: {title}{link}")
   }).collect::<Vec<_>>().join("\n")
  },
  "make_short"=>{
   let title=value["title"].as_str().unwrap_or("Purffle video");let id=value["id"].as_i64().unwrap_or(0);
   let status=if value["review_required"].as_bool().unwrap_or(false){"review"}else{"rendered"};
   let mut lines=vec![format!("✔ {title}"),format!("  id: {id}"),format!("  status: {status}")];
   if let Some(path)=value["video_path"].as_str(){lines.push(format!("  file: {path}"));}
   if let Some(duration)=value["duration"].as_f64(){lines.push(format!("  duration: {duration:.1}s"));}
   if let Some(score)=value["quality_report"]["script_score"].as_i64(){lines.push(format!("  script score: {score}/100"));}
   if let Some(warnings)=value["warnings"].as_array(){for warning in warnings.iter().filter_map(Value::as_str){lines.push(format!("  warning: {warning}"));}}
   if let Some(job)=value["upload_job"].as_u64(){lines.push(format!("  upload job: {job}"));}
   if let Some(variants)=value["translation_jobs"].as_array(){if !variants.is_empty(){lines.push(format!("  translation jobs: {}",variants.len()));}}
   lines.join("\n")
  },
  "draft_script"=>serde_json::to_string_pretty(value.get("script").unwrap_or(value)).unwrap_or_else(|_|value.to_string()),
  "clip_video"=>{
   let Some(items)=value["clips"].as_array()else{return value.to_string();};
   if items.is_empty(){return "No clips were made.".into();}
   items.iter().map(|clip|{
    if clip["ok"].as_bool().unwrap_or(false){
     let mut lines=vec![format!("✔ {}",clip["title"].as_str().unwrap_or("Clip")),format!("  id: {}",clip["id"].as_i64().unwrap_or(0)),format!("  status: {}",if clip["upload_blocked"].as_bool().unwrap_or(false){"private"}else{"rendered"}),format!("  file: {}",clip["path"].as_str().unwrap_or(""))];
     if let Some(score)=clip["score"].as_i64(){let reason=clip["reason"].as_str().unwrap_or("");lines.push(format!("  {} score: {score}/100{}",if reason.is_empty(){"retention"}else{"virality"},if reason.is_empty(){String::new()}else{format!(" ({reason})")}));}
     lines.join("\n")
    }else{format!("✘ clip {} failed: {}",clip["index"].as_i64().unwrap_or(0),clip["error"].as_str().unwrap_or("unknown error"))}
   }).collect::<Vec<_>>().join("\n\n")
  },
  "plan_ideas"=>{
   let Some(items)=value.get("items").or_else(||value.get("ideas")).and_then(Value::as_array)else{return value.to_string();};
   if items.is_empty(){return "No new ideas.".into();}
   items.iter().map(|item|format!("#{} [{}] {} — {}",item["id"].as_i64().unwrap_or(0),item["style"].as_str().filter(|v|!v.is_empty()).unwrap_or("auto"),item["subject"].as_str().unwrap_or("Untitled"),item["notes"].as_str().unwrap_or(""))).collect::<Vec<_>>().join("\n")
  },
  "upload_video"=>{
   let id=value["video_id"].as_i64().unwrap_or(0);
   let youtube_id=value["youtube_id"].as_str().filter(|id|!id.is_empty());
   let posts=value["crosspost"].as_object();
   let crosspost_ok=posts.is_some_and(|items|items.values().any(|post|matches!(post["status"].as_str(),Some("posted"|"scheduled"|"submitted"|"draft"))));
   let status=value["status"].as_str().unwrap_or_else(||if youtube_id.is_some(){"uploaded"}else if crosspost_ok{"crossposted"}else{"failed"});
   let mut lines=vec![format!("Video #{id}: {status}")];
   if let Some(id)=youtube_id{lines.push(format!("  https://youtube.com/shorts/{id}"));}
   if let Some(error)=value["youtube_error"].as_str(){lines.push(format!("  youtube: failed ({error})"));}
   if let Some(posts)=posts{for (platform,post) in posts{
    let state=post["status"].as_str().unwrap_or("unknown");let url=post["url"].as_str().map(|url|format!(" {url}")).unwrap_or_default();
    let error=post["error"].as_str().map(|error|format!(" ({error})")).unwrap_or_default();
    lines.push(format!("  {platform}: {state}{url}{error}"));
   }}
   lines.join("\n")
  },
  _=>value.to_string()
 }
}

async fn handle(client:&Client,base:&str,token:&str,msg:Value)->Option<Value>{
 let id=msg.get("id")?.clone();let method=msg.get("method").and_then(Value::as_str).unwrap_or("");
 let ok=|result:Value|json!({"jsonrpc":"2.0","id":id,"result":result});
 let err=|code:i64,message:String|json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}});
 match method{
  "initialize"=>{
   let asked=msg.pointer("/params/protocolVersion").and_then(Value::as_str).unwrap_or("");
   let version=if PROTOCOL_VERSIONS.contains(&asked){asked}else{PROTOCOL_VERSIONS[0]};
   Some(ok(json!({"protocolVersion":version,"capabilities":{"tools":{"listChanged":false}},"serverInfo":{"name":"purffle-shorts","version":crate::VERSION},"instructions":"Tools to write, render and publish short videos. make_short and clip_video take minutes; upload only when the user asks."})))
  },
  "ping"=>Some(ok(json!({}))),
  "tools/list"=>Some(ok(json!({"tools":tool_definitions()}))),
  "tools/call"=>{
   let params=&msg["params"];let name=params["name"].as_str().unwrap_or("");let args=params.get("arguments").cloned().unwrap_or_else(||json!({}));
   let known=tool_definitions().as_array().is_some_and(|items|items.iter().any(|item|item["name"].as_str()==Some(name)));
   if !known{return Some(err(-32602,format!("Unknown tool: {name}")));}
   match call_tool(client,base,token,name,args).await{
    Ok(value)=>Some(ok(json!({"content":[{"type":"text","text":tool_result_text(name,&value)}],"isError":false}))),
    Err(e)=>Some(ok(json!({"content":[{"type":"text","text":format!("Error: {e:#}")}],"isError":true})))
   }
  },
  _=>Some(err(-32601,format!("Method not found: {method}")))
 }
}

async fn call_tool(client:&Client,base:&str,token:&str,name:&str,args:Value)->Result<Value>{
 let (method,path,body)=match name{
  "make_short"=>("POST","/api/make".to_owned(),json!({"topic":args["topic"],"source":args["source"],"niches":arg_niches(&args),"privacy":args["privacy"],"publish_to":args["publish_to"],"publish_times":arg_publish_times(&args),"style":args["style"],"language":args["language"],"duration":arg_duration(&args),"aspect":args["aspect"],"script":args["script"],"music":args["music"],"grade":args["grade"],"url":args["url"],"from_file":args["from_file"],"creative_brief":args["creative_brief"],"offline_demo":args["offline_demo"].as_bool().unwrap_or(args["demo"].as_bool().unwrap_or(false)),"no_review":args["no_review"],"upload":args["upload"].as_bool().unwrap_or(false),"_mcp_explicit_upload":true,"also_languages":args["also_languages"],"no_emoji":args["no_emoji"],"emoji":args["emoji"],"tts":args["tts"],"voice":args["voice"],"voice_b":args["voice_b"],"caption_style":args["caption_style"],"caption_position":args["caption_position"],"caption_font":args["caption_font"],"caption_fontsize":args["caption_fontsize"],"caption_max_words":args["caption_max_words"],"caption_uppercase":args["caption_uppercase"],"caption_emphasis":args["caption_emphasis"],"end_cta":args["end_cta"],"transition":args["transition"],"resolution":args["resolution"],"fps":args["fps"],"sound_effects":args["sound_effects"],"clip_jump_cuts":args["clip_jump_cuts"],"clip_zoom":args["clip_zoom"],
   "ken_burns":args["ken_burns"],"progress_bar":args["progress_bar"],"hook_overlay":args["hook_overlay"],"watermark":args["watermark"],
   "background_video":args["background_video"],"background_layout":args.get("layout").or_else(||args.get("background_layout")).cloned().unwrap_or(Value::Null),"music_volume":args["music_volume"],
   "voice_volume":args["voice_volume"],"sfx_volume":args["sfx_volume"],"crf":args["crf"],"provider":args["provider"],"model":args["model"],"visual_sources":args["visual_sources"],"encoder":args["encoder"]})),
  "draft_script"=>("POST","/api/draft".to_owned(),json!({"topic":args["topic"],"style":args["style"],"language":args["language"],"duration":arg_duration(&args),"url":args["url"],"from_file":args["from_file"],"creative_brief":args["creative_brief"],"upload":false,"_mcp_explicit_upload":true})),
  "clip_video"=>("POST","/api/clip".to_owned(),json!({"source":args["source"],"count":args["count"],"crop":args["crop"],"brief":args["prompt"],"jump_cuts":args["jump_cuts"].as_bool().map(Value::Bool).or_else(||args["no_jump_cuts"].as_bool().map(|v|Value::Bool(!v))).unwrap_or(Value::Null),"zoom":args["zoom"].as_bool().map(Value::Bool).or_else(||args["no_zoom"].as_bool().map(|v|Value::Bool(!v))).unwrap_or(Value::Null),"min_seconds":args["min_seconds"],"max_seconds":args["max_seconds"],"upload":args["upload"].as_bool().unwrap_or(false)})),
  "plan_ideas"=>("POST","/api/plan".to_owned(),json!({"count":args["count"],"niches":arg_niches(&args)})),
  "list_videos"|"history"=>("GET","/api/videos".to_owned(),Value::Null),
  "stats"=>("POST","/api/stats".to_owned(),json!({})),
  "providers"=>("GET","/api/providers".to_owned(),Value::Null),
  "voices"=>("GET","/api/voices".to_owned(),Value::Null),
  "ideas"=>("GET","/api/ideas".to_owned(),Value::Null),
  "auth_status"=>("GET","/api/youtube/auth".to_owned(),Value::Null),
  "get_video"=>("GET",format!("/api/videos/{}",args["id"].as_i64().context("id is required")?),Value::Null),
  "delete_video"=>("DELETE",format!("/api/videos/{}",args["id"].as_i64().context("id is required")?),Value::Null),
  "approve_video"=>("POST",format!("/api/videos/{}/approval",args["id"].as_i64().context("id is required")?),json!({"approved":args["approved"]})),
  "schedule_video"=>("POST",format!("/api/videos/{}/schedule",args["id"].as_i64().context("id is required")?),json!({"publish_at":args["publish_at"]})),
  "cancel_job"=>("POST",format!("/api/jobs/{}/cancel",args["id"].as_i64().context("id is required")?),json!({})),
  "list_assets"=>("GET","/api/assets".to_owned(),Value::Null),
  "add_idea"=>("POST","/api/ideas".to_owned(),json!({"subject":args["subject"],"style":args["style"],"notes":args["notes"]})),
  "delete_idea"=>("DELETE",format!("/api/ideas/{}",args["id"].as_i64().context("id is required")?),Value::Null),
  "clear_ideas"=>("POST","/api/ideas/clear".to_owned(),json!({})),
  "save_learning_notes"=>("POST","/api/learning/notes".to_owned(),json!({"notes":args["notes"]})),
  "growth_report"=>("GET","/api/growth".to_owned(),Value::Null),
  "doctor"=>("GET","/api/doctor".to_owned(),Value::Null),
  "effects"=>("GET","/api/effects".to_owned(),Value::Null),
  "search_media"=>("POST","/api/media/search".to_owned(),json!({"query":args["query"],"kind":args["kind"].as_str().unwrap_or("video"),"orientation":args["orientation"].as_str().unwrap_or("portrait"),"sources":args["sources"].as_array().cloned().unwrap_or_default(),"limit":args["limit"].as_u64().unwrap_or(18)})),
  "download_media"=>("POST","/api/media/download".to_owned(),json!({"url":args["url"]})),
  "synthesize_audio"=>("POST","/api/tts".to_owned(),json!({"text":args["text"],"language":args["language"].as_str().unwrap_or("en"),"voice":args["voice"].as_str().unwrap_or(""),"engine":args["engine"].as_str().unwrap_or(""),"filename":args["filename"].as_str().unwrap_or("")})),
  "direct_visual_plan"=>("POST","/api/director".to_owned(),args["script"].clone()),
  "info"=>("GET","/api/info".to_owned(),Value::Null),
  "auth"=>("POST","/api/youtube/auth".to_owned(),json!({})),

  "make_next"=>( "POST","/api/make-next".to_owned(),normalize_make_next(&args)),
  "job_status"=>("GET",format!("/api/jobs/{}",args["id"].as_i64().context("id is required")?),json!({})),
  "retry_job"=>("POST",format!("/api/jobs/{}/retry",args["id"].as_i64().context("id is required")?),json!({})),
  "upload_video"=>("POST",format!("/api/upload/{}",args["id"].as_i64().context("id is required")?),json!({})),
  "upload_pending"=>("POST","/api/upload/pending".to_owned(),json!({})),
  "translate_video"=>("POST",format!("/api/videos/{}/translate",args["id"].as_i64().context("id is required")?),json!({"language":args["language"]})),
  _=>anyhow::bail!("Unknown tool '{name}'")
 };
 let mut headers=HeaderMap::new();
 if !token.is_empty(){headers.insert("X-Studio-Token",HeaderValue::from_str(token)?);}
 let url=format!("{}{}",base.trim_end_matches('/'),path);
 let parsed_method=reqwest::Method::from_bytes(method.as_bytes())?;
 let mut req=client.request(parsed_method,url).headers(headers);
 if method=="GET"{req=req.query(&[("limit",args["limit"].as_i64().unwrap_or(20).to_string()),("status",args["status"].as_str().unwrap_or("").to_owned()),("q",args["q"].as_str().unwrap_or("").to_owned()),("lang",args["lang"].as_str().unwrap_or(if name=="voices"{"en"}else{""}).to_owned())]);}
 else if method!="DELETE"{req=req.json(&body);}
 let response=req.send().await?;let status=response.status();let data:Value=response.json().await.unwrap_or_else(|_|json!({}));
 anyhow::ensure!(status.is_success(),"Studio API returned HTTP {status}: {}",data["error"].as_str().unwrap_or("unknown error"));
 if method=="GET"||method=="DELETE"||matches!(name,"auth"|"upload_pending"|"approve_video"|"schedule_video"|"cancel_job"|"add_idea"|"clear_ideas"|"save_learning_notes"|"search_media"|"download_media"|"synthesize_audio"|"direct_visual_plan"){return Ok(data);}
 let job=data["job"].as_u64().context("Studio did not return a job ID")?;
 let deadline=tokio::time::Instant::now()+std::time::Duration::from_secs(1800);
 loop{
  anyhow::ensure!(tokio::time::Instant::now()<deadline,"Job {job} exceeded the 30-minute MCP wait limit; check Studio job history.");
  tokio::time::sleep(std::time::Duration::from_secs(2)).await;
  let mut req=client.get(format!("{}/api/jobs/{}",base.trim_end_matches('/'),job));
  if !token.is_empty(){req=req.header("X-Studio-Token",token);}
  let response=req.send().await?;let status=response.status();let state:Value=response.json().await.unwrap_or_else(|_|json!({}));
  anyhow::ensure!(status.is_success(),"Could not read Studio job {job}: HTTP {status}");
  let job_status=state["status"].as_str().unwrap_or("");
  if !is_terminal_job(job_status){continue;}
  match job_status{
   "done"|"completed"|"succeeded"=>return Ok(state.get("result").cloned().unwrap_or(state)),
   "failed"|"cancelled"|"interrupted"=>anyhow::bail!("Studio job {job} {}: {}",state["status"],state["message"].as_str().or(state["error"].as_str()).unwrap_or("no error detail")),
   _=>{}
  }
 }
}

#[cfg(test)]
mod mcp_parity_tests{
 use super::*;
 #[test]fn mcp_make_short_formats_video_summary(){
  let result=json!({"id":22,"title":"A useful short","video_path":"output/short.mp4","duration":39.8,"review_required":false,"quality_report":{"script_score":88},"warnings":["visual fallback used"]});
  let text=tool_result_text("make_short",&result);
  assert!(text.contains("✔ A useful short"));assert!(text.contains("status: rendered"));assert!(text.contains("script score: 88/100"));assert!(text.contains("warning: visual fallback used"));
 }
 #[test]fn mcp_clip_results_use_python_style_descriptions(){
  let result=json!({"clips":[{"ok":true,"id":5,"title":"A visual moment","path":"output/clip.mp4","score":84,"reason":"strong hook"},{"ok":false,"index":2,"error":"FFmpeg failed"}]});
  let text=tool_result_text("clip_video",&result);
  assert!(text.contains("✔ A visual moment"));assert!(text.contains("id: 5"));assert!(text.contains("virality score: 84/100 (strong hook)"));assert!(text.contains("✘ clip 2 failed: FFmpeg failed"));
 }
 #[test]fn mcp_plan_ideas_formats_saved_items_like_python(){
  let result=json!({"items":[{"id":12,"style":"facts","subject":"Why octopuses change colour","notes":"A surprising camouflage angle"}]});
  assert_eq!(tool_result_text("plan_ideas",&result),"#12 [facts] Why octopuses change colour — A surprising camouflage angle");
  assert_eq!(tool_result_text("plan_ideas",&json!({"items":[]})),"No new ideas.");
 }
 #[test]fn mcp_upload_results_include_destination_statuses(){
  let result=json!({"video_id":9,"youtube_id":"yt123","crosspost":{"instagram":{"status":"posted","url":"https://example.test/post"}}});
  let text=tool_result_text("upload_video",&result);
  assert!(text.contains("Video #9: uploaded"));assert!(text.contains("https://youtube.com/shorts/yt123"));assert!(text.contains("instagram: posted https://example.test/post"));
 }
 #[test]fn mcp_list_videos_uses_python_readable_text_format(){
  assert_eq!(tool_result_text("list_videos",&json!([])),"No videos yet.");
  let rows=json!([{"id":7,"status":"uploaded","score":86,"title":"A video","youtube_id":"abc123"}]);
  assert_eq!(tool_result_text("list_videos",&rows),"#7 uploaded score 86: A video https://youtube.com/shorts/abc123");
 }
 #[test]fn mcp_duration_overrides_match_python_clamps(){
  assert_eq!(arg_duration(&json!({"duration_seconds":5})),json!(10));
  assert_eq!(arg_duration(&json!({"duration_seconds":180})),json!(170));
  assert_eq!(arg_duration(&json!({"duration_seconds":42})),json!(42));
  assert_eq!(arg_duration(&json!({"duration_seconds":0})),Value::Null);
  assert_eq!(arg_duration(&json!({})),Value::Null);
 }
 #[test]fn local_mcp_target_accepts_only_loopback_http_endpoints(){
  assert_eq!(local_server_target("http://127.0.0.1:8766"),Some(("127.0.0.1".into(),8766)));
  assert_eq!(local_server_target("http://localhost:9000/studio"),Some(("127.0.0.1".into(),9000)));
  assert_eq!(local_server_target("http://[::1]:8766"),Some(("[::1]".into(),8766)));
  assert_eq!(local_server_target("https://engine.example:8766"),None);
  assert_eq!(local_server_target("http://192.168.1.10:8766"),None);
 }
 #[test]fn all_python_mcp_tools_are_exposed_by_rust(){
  let tools=tool_definitions();
  for name in ["make_short","draft_script","clip_video","plan_ideas","list_videos","upload_video"]{
   assert!(tools.as_array().unwrap().iter().any(|tool|tool["name"]==name),"missing MCP tool {name}");
  }
 }
 #[test]fn make_short_schema_matches_python_duration_style_and_aspect_limits(){
  let tools=tool_definitions();
  let make=tools.as_array().unwrap().iter().find(|tool|tool["name"]=="make_short").unwrap();
  let schema=&make["inputSchema"]["properties"];
  assert_eq!(schema["duration_seconds"]["minimum"],10);
  assert_eq!(schema["duration_seconds"]["maximum"],170);
  assert_eq!(schema["aspect"]["enum"],json!(["9:16","16:9","1:1","4:5"]));
  assert_eq!(schema["layout"]["enum"],json!(["full","split"]));
  assert_eq!(schema["style"]["enum"],json!(["auto","facts","story","listicle","myth","quiz","motivational","news","explainer","dialogue","chat","reddit"]));
  let draft=tools.as_array().unwrap().iter().find(|tool|tool["name"]=="draft_script").unwrap();
  assert_eq!(draft["inputSchema"]["properties"]["duration_seconds"]["minimum"],10);
  assert_eq!(draft["inputSchema"]["properties"]["duration_seconds"]["maximum"],170);
  assert_eq!(draft["inputSchema"]["properties"]["style"]["enum"],schema["style"]["enum"]);
 }
}
