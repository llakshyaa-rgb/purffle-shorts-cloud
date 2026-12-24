use anyhow::Context;
use axum::{Json, Router, body::Body, extract::State, http::{Request, StatusCode}, middleware::{self, Next}, response::{Response, sse::{Event,KeepAlive,Sse}}, routing::{get, post}};
use serde::Serialize;
use futures::StreamExt;
use tokio_stream::wrappers::BroadcastStream;
use serde_json::{Value, json};
use std::{net::SocketAddr, sync::Arc, path::{Path,PathBuf}};
use tokio::net::TcpListener;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tower_http::{trace::TraceLayer, services::ServeDir};
use crate::{config::EngineConfig, effects, crosspost, generation::{GenerateRequest, GenerationEngine}, audio::{SpeechEngine, SpeechRequest}, media::{MediaClient,MediaSearch}, story::ScriptDocument, director, render::{RenderRequest,RenderScene,RenderOverlay,render as render_video}, providers::{self,ProviderClient,ChatMessage}, history::History, jobs::JobRegistry, youtube, VERSION};

#[derive(Clone)]
struct AppState { config:Arc<EngineConfig>, generation:GenerationEngine, speech:SpeechEngine, media:MediaClient, history:History, jobs:JobRegistry }
#[derive(Serialize)]
struct Health { status:&'static str,engine:&'static str,version:&'static str,workers:usize }
struct IdeaLease{history:History,id:Option<i64>,settled:bool}
impl IdeaLease{
 fn new(history:History,id:Option<i64>)->Self{Self{history,id,settled:false}}
 fn complete(&mut self,video_id:i64){if let Some(id)=self.id{let _=self.history.link_idea(id,video_id);}self.settled=true;}
}
impl Drop for IdeaLease{fn drop(&mut self){if !self.settled{if let Some(id)=self.id{let _=self.history.release_idea(id);}}}}
fn has_background_source(raw:&str)->bool{
 let path=Path::new(raw);
 if path.is_file(){return path.extension().and_then(|v|v.to_str()).is_some_and(|e|["mp4","mov","m4v","mkv","webm"].contains(&e.to_ascii_lowercase().as_str()));}
 if !path.is_dir(){return false;}
 std::fs::read_dir(path).ok().into_iter().flatten().filter_map(|entry|entry.ok()).any(|entry|{
  let p=entry.path();p.is_file()&&p.extension().and_then(|v|v.to_str()).is_some_and(|e|["mp4","mov","m4v","mkv","webm"].contains(&e.to_ascii_lowercase().as_str()))
 })
}
fn is_public_route(path: &str) -> bool {
    path == "/" || path == "/health" || path == "/oauth/youtube/callback"
        || path == "/static" || path.starts_with("/static/")
}

fn studio_cookie_token(cookie_header: Option<&str>) -> Option<String> {
    let encoded = cookie_header?.split(';').find_map(|part| {
        part.trim().strip_prefix("purffle_studio_auth=")
    })?;
    String::from_utf8(hex::decode(encoded).ok()?).ok()
}

async fn require_studio_token(request: Request<Body>, next: Next)->Result<Response,(StatusCode,Json<Value>)>{
    let path=request.uri().path();
    // The browser must load the shell first; it receives an HttpOnly cookie
    // so media elements and direct file fetches are authenticated too.
    if is_public_route(path) { return Ok(next.run(request).await); }
    let expected=std::env::var("STUDIO_TOKEN").unwrap_or_default();
    if !expected.is_empty() {
        let header=request.headers().get("X-Studio-Token").and_then(|v|v.to_str().ok()).unwrap_or("");
        let cookie_header=request.headers().get(axum::http::header::COOKIE).and_then(|v|v.to_str().ok());
        let cookie=studio_cookie_token(cookie_header);
        if header != expected && cookie.as_deref() != Some(expected.as_str()) {
            return Err((StatusCode::FORBIDDEN,Json(json!({"error":"bad token"}))));
        }
    }
    Ok(next.run(request).await)
}

#[cfg(test)]
mod planner_niche_sampling_tests{
 use super::*;
 #[test]fn default_niche_sample_is_bounded_and_unique(){
  let pool=vec!["space".to_owned(),"science".to_owned(),"history".to_owned(),"animals".to_owned()];
  for _ in 0..20{
   let sample=sample_default_niches(pool.clone(),3);
   assert_eq!(sample.len(),3);
   let unique=sample.iter().collect::<std::collections::HashSet<_>>();
   assert_eq!(unique.len(),sample.len());
   assert!(sample.iter().all(|v|pool.contains(v)));
  }
 }
 #[test]fn niche_sampling_handles_empty_and_small_pools(){
  assert!(sample_default_niches(Vec::new(),3).is_empty());
  assert_eq!(sample_default_niches(vec!["one".into()],3),vec!["one".to_owned()]);
 }
}

#[cfg(test)]
mod auth_middleware_tests {
    use super::*;
    #[test]
    fn studio_shell_and_oauth_callback_are_public_but_api_is_not() {
        for path in ["/", "/health", "/static/app.js", "/static/fonts/a.woff2", "/oauth/youtube/callback"] {
            assert!(is_public_route(path), "{path} should be reachable before API auth");
        }
        for path in ["/api/info", "/api/videos", "/files/output.mp4", "/assets/image.jpg"] {
            assert!(!is_public_route(path), "{path} must remain protected");
        }
    }
    #[test]
    fn studio_cookie_decodes_and_rejects_unrelated_cookies() {
        let encoded=hex::encode("local-secret");
        let header=format!("theme=dark; purffle_studio_auth={encoded}; other=x");
        assert_eq!(studio_cookie_token(Some(&header)).as_deref(),Some("local-secret"));
        assert_eq!(studio_cookie_token(Some("theme=dark")),None);
    }
}
async fn studio_index()->impl axum::response::IntoResponse {
    let token=std::env::var("STUDIO_TOKEN").unwrap_or_default();
    let html=include_str!("../web/index.html").replace("__TOKEN__", &token).replace("__VERSION__", VERSION);
    let cookie=if token.is_empty(){String::new()}else{
        format!("purffle_studio_auth={}; HttpOnly; SameSite=Strict; Path=/",hex::encode(token.as_bytes()))
    };
    ([(axum::http::header::SET_COOKIE,cookie)],axum::response::Html(html))
}
async fn localize_video_metadata(config:&EngineConfig,script:&ScriptDocument)->anyhow::Result<Vec<Value>>{
 let languages=config.list("LOCALIZE_METADATA").into_iter()
  .map(|v|v.trim().to_owned()).filter(|v|!v.is_empty()&&!v.eq_ignore_ascii_case(&script.language))
  .collect::<Vec<_>>();
 let mut unique=Vec::<String>::new();
 for language in languages{if !unique.iter().any(|v|v.eq_ignore_ascii_case(&language)){unique.push(language);}}
 if unique.is_empty(){return Ok(Vec::new());}
 let provider=providers::resolve_provider(config)?;
 let client=ProviderClient::new(config.http_timeout(),8)?;
 let names=unique.join(", ");
 let prompt=format!("Translate this YouTube video's title and description into each language code in this list: {names}.\n\nTitle: {}\nDescription: {}\n\nWrite naturally for native YouTube viewers, not word-for-word. Preserve names and numbers exactly. Each title must be at most 90 characters, without hashtags or quotation marks. Descriptions must preserve the same information and sentences, without hashtags. Return ONLY valid JSON in this exact shape: {{\"items\":[{{\"language\":\"code\",\"title\":\"...\",\"description\":\"...\"}}]}}. Include only requested language codes.",script.title,script.description);
 let messages=[
  ChatMessage{role:"system".into(),content:"You are a native-level YouTube metadata translator. Return one valid JSON object and nothing else.".into()},
  ChatMessage{role:"user".into(),content:prompt}
 ];
 let raw=client.complete_with_fallback(config,&provider,&messages,0.3,4000).await?;
 let cleaned=raw.trim().trim_start_matches("```json").trim_start_matches("```").trim_end_matches("```").trim();
 let parsed:Value=serde_json::from_str(cleaned).context("metadata translator returned invalid JSON")?;
 let requested=unique.iter().map(|v|v.to_ascii_lowercase()).collect::<std::collections::HashSet<_>>();
 let hashtags=regex::Regex::new(r"#\w+")?;
 let mut output=Vec::new();
 if let Some(items)=parsed.get("items").and_then(Value::as_array){
  for item in items{
   let Some(language)=item.get("language").and_then(Value::as_str).map(str::trim) else{continue};
   if !requested.contains(&language.to_ascii_lowercase()){continue;}
   let title=item.get("title").and_then(Value::as_str).unwrap_or("");
   let title=hashtags.replace_all(title,"").trim().trim_matches(|c:char|c.is_whitespace()||matches!(c,'"'|'\''|'-'|':')).chars().take(90).collect::<String>();
   if title.is_empty(){continue;}
   let description=hashtags.replace_all(item.get("description").and_then(Value::as_str).unwrap_or(""),"").trim().to_owned();
   output.push(json!({"language":language,"title":title,"description":description}));
  }
 }
 Ok(output)
}

async fn health(State(state):State<AppState>)->(StatusCode,Json<Health>){
    (StatusCode::OK,Json(Health{status:"ok",engine:"rust",version:VERSION,workers:state.config.worker_limit}))
}
async fn info(State(state):State<AppState>)->Json<Value>{
    let youtube_connected=youtube::status(&state.config).await.connected;
    let relay_connected=state.config.string("UPLOAD_POST_API_KEY").is_some_and(|v|!v.trim().is_empty())&&state.config.string("UPLOAD_POST_USER").is_some_and(|v|!v.trim().is_empty());
    let rows=state.history.all_videos().unwrap_or_default();
    let by_status=state.history.stats().unwrap_or_default();
    let pending_ideas=state.history.ideas("pending",10000).map(|v|v.len()).unwrap_or(0);
    let uploaded=rows.iter().filter(|v|v.get("youtube_id").and_then(Value::as_str).is_some_and(|s|!s.is_empty())).count();
    let views=rows.iter().map(|v|v.get("views").and_then(Value::as_i64).unwrap_or(0)).sum::<i64>();
    let llm_ok=providers::resolve_provider(&state.config).is_ok();
    Json(json!({
        "name":"PurffleShorts Studio","engine":"rust","version":VERSION,"status":"ready",
        "workers":state.config.worker_limit,"settings":state.config.public_settings(),
        "history":by_status,"counts":{"uploaded":uploaded,"scheduled":by_status.get("scheduled").and_then(Value::as_i64).unwrap_or(0),
        "queued":by_status.get("queued").and_then(Value::as_i64).unwrap_or(0)},
        "total":rows.len(),"views":views,"ideas":pending_ideas,"llm_ok":llm_ok,
        "upload":youtube_connected||relay_connected||(state.config.string("INSTAGRAM_USER_ID").is_some_and(|v|!v.trim().is_empty())&&state.config.string("INSTAGRAM_ACCESS_TOKEN").is_some_and(|v|!v.trim().is_empty())),"learn_from_stats":state.config.boolean("LEARN_FROM_STATS"),
        "publish_to":state.config.list("PUBLISH_TO"),"visuals":state.config.list("VISUAL_SOURCES"),"privacy":state.config.string("PRIVACY").unwrap_or("private")
    }))
}
fn decorate_video(mut v:Value)->Value{
 if let Some(o)=v.as_object_mut(){
  if let Some(created)=o.get("created_at").cloned(){o.insert("created".into(),created);}
  let video_path=o.get("video_path").and_then(Value::as_str).unwrap_or("");
  let folder=o.get("folder").and_then(Value::as_str).unwrap_or("").to_owned();
  let video_file=if !video_path.is_empty()&&Path::new(video_path).is_file(){
   Path::new(video_path).file_name().and_then(|x|x.to_str()).map(str::to_owned)
  }else{None};
  let has_cover=(!folder.is_empty()&&Path::new(&folder).join("cover.jpg").is_file())
   ||o.get("cover_path").and_then(Value::as_str).is_some_and(|p|Path::new(p).is_file());
  let has_srt=!folder.is_empty()&&Path::new(&folder).join("captions.srt").is_file();
  let has_clip_ideas=!folder.is_empty()&&Path::new(&folder).join("clip_ideas.json").is_file();
  o.insert("video".into(),video_file.map(Value::String).unwrap_or(Value::Null));
  o.insert("has_cover".into(),json!(has_cover));
  o.insert("has_srt".into(),json!(has_srt));
  o.insert("has_clip_ideas".into(),json!(has_clip_ideas));
 }
 v
}
fn should_upload(body:&Value,config_default:bool)->bool{
 if body.get("_mcp_explicit_upload").and_then(Value::as_bool).unwrap_or(false){
  body.get("upload").and_then(Value::as_bool).unwrap_or(false)
 }else{
  body.get("upload").and_then(Value::as_bool).unwrap_or(false)||config_default
 }
}

#[derive(serde::Deserialize,Default)]
struct VideoFilter {
 q:Option<String>, status:Option<String>, style:Option<String>, language:Option<String>,
 limit:Option<usize>, offset:Option<usize>
}
fn video_filter_match(v:&Value,filter:&VideoFilter,q:&str)->bool{
 let matches=|key:&str,needle:Option<&str>| needle.is_none_or(|n|n.is_empty()||v.get(key).and_then(Value::as_str).is_some_and(|x|x.eq_ignore_ascii_case(n)));
 let text=["title","subject","topic"].iter().filter_map(|k|v.get(*k).and_then(Value::as_str)).collect::<Vec<_>>().join(" ").to_lowercase();
 matches("status",filter.status.as_deref()) && matches("style",filter.style.as_deref())
 && matches("language",filter.language.as_deref()) && (q.is_empty()||text.contains(q))
}
async fn list_videos(State(state):State<AppState>,axum::extract::Query(filter):axum::extract::Query<VideoFilter>)->Json<Value>{
 let q=filter.q.as_deref().unwrap_or("").trim().to_lowercase();
 let mut rows=state.history.all_videos().unwrap_or_default().into_iter()
  .filter(|v|video_filter_match(v,&filter,&q)).collect::<Vec<_>>();
 let total=rows.len();
 let offset=filter.offset.unwrap_or(0).min(total);
 let limit=filter.limit.unwrap_or(10000).clamp(1,10000);
 let rows=rows.drain(offset..).take(limit).map(decorate_video).collect::<Vec<_>>();
 Json(json!(rows))
}
async fn list_videos_page(State(state):State<AppState>,axum::extract::Query(filter):axum::extract::Query<VideoFilter>)->Json<Value>{
 let q=filter.q.as_deref().unwrap_or("").trim().to_lowercase();
 let mut rows=state.history.all_videos().unwrap_or_default().into_iter()
  .filter(|v|video_filter_match(v,&filter,&q)).collect::<Vec<_>>();
 let total=rows.len();
 let offset=filter.offset.unwrap_or(0).min(total);
 let limit=filter.limit.unwrap_or(40).clamp(1,200);
 let items=rows.drain(offset..).take(limit).map(decorate_video).collect::<Vec<_>>();
 let has_more=offset+items.len()<total;
 Json(json!({"items":items,"total":total,"offset":offset,"limit":limit,"has_more":has_more}))
}
async fn get_video(State(state):State<AppState>,axum::extract::Path(id):axum::extract::Path<i64>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 match state.history.get_video(id){
  Ok(Some(v))=>{
   let mut v=decorate_video(v);
   let metadata=state.history.get_meta(&format!("video_{id}_metadata")).ok().flatten().and_then(|x|serde_json::from_str::<Value>(&x).ok()).unwrap_or_else(||json!({}));
   let script=state.history.get_meta(&format!("video_{id}_script")).ok().flatten().and_then(|x|serde_json::from_str::<Value>(&x).ok());
   if let Some(o)=v.as_object_mut(){o.insert("metadata".into(),metadata);o.insert("script".into(),script.unwrap_or(Value::Null));}
   Ok(Json(v))
  },
  Ok(None)=>Err((StatusCode::NOT_FOUND,Json(json!({"error":"video not found"})))),
  Err(e)=>Err((StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))))
 }
}
async fn stream_local_file(path:PathBuf,request:Request<Body>)->Result<Response,StatusCode>{
 let metadata=tokio::fs::metadata(&path).await.map_err(|_|StatusCode::NOT_FOUND)?;
 if !metadata.is_file(){return Err(StatusCode::NOT_FOUND);}
 let size=metadata.len();
 if size==0{return Err(StatusCode::NOT_FOUND);}
 let mut start=0u64;let mut end=size-1;let mut partial=false;
 if let Some(raw)=request.headers().get(axum::http::header::RANGE).and_then(|v|v.to_str().ok()){
  if let Some(spec)=raw.strip_prefix("bytes="){
   let first=spec.split(',').next().unwrap_or("").trim();
   if let Some((left,right))=first.split_once('-'){
    if left.is_empty(){
     let suffix=right.parse::<u64>().map_err(|_|StatusCode::RANGE_NOT_SATISFIABLE)?;
     if suffix==0{return Err(StatusCode::RANGE_NOT_SATISFIABLE);}
     start=size.saturating_sub(suffix);
    }else{
     start=left.parse::<u64>().map_err(|_|StatusCode::RANGE_NOT_SATISFIABLE)?;
     if !right.is_empty(){end=right.parse::<u64>().map_err(|_|StatusCode::RANGE_NOT_SATISFIABLE)?;}
    }
    if start>=size||end<start{return Err(StatusCode::RANGE_NOT_SATISFIABLE);}
    end=end.min(size-1);partial=true;
   }
  }
 }
 let length=end-start+1;
 let mut file=tokio::fs::File::open(&path).await.map_err(|_|StatusCode::NOT_FOUND)?;
 file.seek(std::io::SeekFrom::Start(start)).await.map_err(|_|StatusCode::INTERNAL_SERVER_ERROR)?;
 let body=Body::from_stream(tokio_util::io::ReaderStream::new(file.take(length)));
 let ext=path.extension().and_then(|v|v.to_str()).unwrap_or("").to_ascii_lowercase();
 let mime=match ext.as_str(){"mp4"|"m4v"=>"video/mp4","mov"=>"video/quicktime","webm"=>"video/webm","jpg"|"jpeg"=>"image/jpeg","png"=>"image/png","srt"=>"text/plain; charset=utf-8","json"=>"application/json","md"=>"text/markdown; charset=utf-8",_=>"application/octet-stream"};
 let mut response=Response::builder().status(if partial{StatusCode::PARTIAL_CONTENT}else{StatusCode::OK})
  .header(axum::http::header::CONTENT_TYPE,mime)
  .header(axum::http::header::CONTENT_LENGTH,length.to_string())
  .header(axum::http::header::ACCEPT_RANGES,"bytes");
 if partial{response=response.header(axum::http::header::CONTENT_RANGE,format!("bytes {start}-{end}/{size}"));}
 if request.uri().query().is_some_and(|q|q.split('&').any(|p|p=="download=1")){
  let name=path.file_name().and_then(|v|v.to_str()).unwrap_or("download");
  response=response.header(axum::http::header::CONTENT_DISPOSITION,format!("attachment; filename=\"{name}\""));
 }
 response.body(body).map_err(|_|StatusCode::INTERNAL_SERVER_ERROR)
}
async fn serve_video_file(State(state):State<AppState>,axum::extract::Path((id,name)):axum::extract::Path<(i64,String)>,request:Request<Body>)->Result<Response,StatusCode>{
 const ALLOWED:&[&str]=&["short.mp4","video.mp4","cover.jpg","captions.srt","metadata.json","script.json","director.json","director_notes.md","clip_ideas.json"];
 if !ALLOWED.contains(&name.as_str()){return Err(StatusCode::NOT_FOUND);}
 let row=state.history.get_video(id).map_err(|_|StatusCode::INTERNAL_SERVER_ERROR)?.ok_or(StatusCode::NOT_FOUND)?;
 let folder=row.get("folder").and_then(Value::as_str).filter(|v|!v.trim().is_empty())
  .map(PathBuf::from).or_else(||row.get("video_path").and_then(Value::as_str).and_then(|v|Path::new(v).parent().map(Path::to_path_buf))).ok_or(StatusCode::NOT_FOUND)?;
 let root=tokio::fs::canonicalize(&folder).await.map_err(|_|StatusCode::NOT_FOUND)?;
 let file=tokio::fs::canonicalize(root.join(&name)).await.map_err(|_|StatusCode::NOT_FOUND)?;
 if file.parent()!=Some(root.as_path())||!file.is_file(){return Err(StatusCode::NOT_FOUND);}
 stream_local_file(file,request).await
}
async fn serve_output_asset(State(state):State<AppState>,axum::extract::Path(name):axum::extract::Path<String>,request:Request<Body>)->Result<Response,StatusCode>{
 if name.is_empty()||name.contains('/')||name.contains(char::from(92))||name=="."||name==".."{return Err(StatusCode::NOT_FOUND);}
 let root=Path::new(state.config.string("OUTPUT_DIR").unwrap_or("output_videos")).join("assets");
 let canonical_root=tokio::fs::canonicalize(&root).await.map_err(|_|StatusCode::NOT_FOUND)?;
 let file=tokio::fs::canonicalize(canonical_root.join(&name)).await.map_err(|_|StatusCode::NOT_FOUND)?;
 if file.parent()!=Some(canonical_root.as_path())||!file.is_file(){return Err(StatusCode::NOT_FOUND);}
 stream_local_file(file,request).await
}
async fn delete_video(State(state):State<AppState>,axum::extract::Path(id):axum::extract::Path<i64>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 let row=match state.history.get_video(id){Ok(Some(v))=>v,Ok(None)=>return Err((StatusCode::NOT_FOUND,Json(json!({"error":"video not found"})))),Err(e)=>return Err((StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))))};
 let root=Path::new(state.config.string("OUTPUT_DIR").unwrap_or("output_videos"));
 let folder=row.get("folder").and_then(Value::as_str).map(|p|Path::new(p).to_path_buf())
  .or_else(||row.get("video_path").and_then(Value::as_str).and_then(|p|Path::new(p).parent().map(|x|x.to_path_buf())));
 if let Some(folder)=folder{
  if let (Ok(root),Ok(folder))=(tokio::fs::canonicalize(root).await,tokio::fs::canonicalize(&folder).await){
   if folder!=root&&folder.starts_with(&root){let _=tokio::fs::remove_dir_all(&folder).await;}
  }
 }
 state.history.delete_video(id).map_err(|e|(StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))))?;
 let _=state.history.set_meta(&format!("video_{id}_script"),None);
 let _=state.history.set_meta(&format!("video_{id}_metadata"),None);
 Ok(Json(json!({"ok":true,"id":id})))
}
async fn list_ideas(State(state):State<AppState>)->Json<Value>{
 let pending=state.history.ideas("pending",10000).unwrap_or_default();
 let used=state.history.ideas("used",10000).unwrap_or_default();
 let encode=|rows:Vec<crate::history::Idea>|rows.into_iter().map(|i|json!({"id":i.id,"subject":i.subject,"style":i.style,"notes":i.notes})).collect::<Vec<_>>();
 Json(json!({"pending":encode(pending),"used":encode(used)}))
}
async fn add_idea(State(state):State<AppState>,Json(v):Json<Value>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
    let subject=v.get("subject").or_else(||v.get("topic")).and_then(Value::as_str).unwrap_or("").trim();
    if subject.is_empty(){return Err((StatusCode::BAD_REQUEST,Json(json!({"error":"empty idea"}))));}
    let subject=subject.chars().take(300).collect::<String>();
    let requested_style=v.get("style").and_then(Value::as_str).unwrap_or("");
    let style=if ["auto","fantasy","facts","gaming","story","listicle","myth","quiz","motivational","news","explainer","dialogue","chat","reddit","mystery","comedy","whatif","adventure","longform"].contains(&requested_style){requested_style}else{""};
    let notes=v.get("notes").and_then(Value::as_str).unwrap_or("").chars().take(500).collect::<String>();
    match state.history.add_idea(&subject,style,&notes){
        Ok(id)=>{let _=state.history.mark_topic_used(&subject);Ok(Json(json!({"id":id})))},Err(e)=>Err((StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))))}
}
async fn delete_idea(State(state):State<AppState>,axum::extract::Path(id):axum::extract::Path<i64>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
    match state.history.delete_idea(id){Ok(())=>Ok(Json(json!({"ok":true,"id":id}))),Err(e)=>Err((StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))))}
}
async fn clear_ideas(State(state):State<AppState>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 match state.history.clear_pending_ideas(){Ok(count)=>Ok(Json(json!({"ok":true,"cleared":count}))),Err(e)=>Err((StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))))}
}
async fn learning(State(state):State<AppState>)->Json<Value>{
    let mut payload=crate::learning::read(&state.history);
    let calibration=payload.get("report").cloned().unwrap_or(Value::Null);
    let updated_at=payload.pointer("/report/updated_at").cloned().unwrap_or(Value::Null);
    payload["calibration"]=calibration;payload["updated_at"]=updated_at;
    let rows=state.history.all_videos().unwrap_or_default();
    let uploaded=rows.iter().filter(|v|v.get("youtube_id").and_then(Value::as_str).is_some_and(|s|!s.is_empty())).count();
    let with_stats=rows.iter().filter(|v|v.get("views").and_then(Value::as_i64).unwrap_or(0)>0).count();
    let with_retention=rows.iter().filter(|v|v.get("average_view_percentage").and_then(Value::as_f64).unwrap_or(0.0)>0.0).count();
    let now=chrono::Utc::now();
    let mature=rows.iter().filter(|v|v.get("uploaded_at").and_then(Value::as_str).and_then(|x|chrono::DateTime::parse_from_rfc3339(x).ok())
       .is_some_and(|t|now.signed_duration_since(t.with_timezone(&chrono::Utc)).num_hours()>=48)).count();
    let stats_updated=rows.iter().filter(|v|v.get("stats_at").and_then(Value::as_str).is_some_and(|x|!x.is_empty())).count();
    payload["enabled"]=json!(state.config.boolean("LEARN_FROM_STATS"));
    payload["tracked_videos"]=json!(uploaded);payload["videos_with_stats"]=json!(with_stats);
    payload["videos_with_retention"]=json!(with_retention);payload["mature_videos"]=json!(mature);
    payload["stats_updated"]=json!(stats_updated);
    payload["stage_timings"]=state.history.get_meta("stage_timing_v1").ok().flatten()
       .and_then(|v|serde_json::from_str::<Value>(&v).ok()).unwrap_or_else(||json!({"stages":{}}));
    Json(payload)
}
async fn save_learning(State(state):State<AppState>,Json(v):Json<Value>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
    let notes=v.get("notes").and_then(Value::as_str).unwrap_or("");
    match crate::learning::save_manual(&state.history,notes){Ok(learning)=>Ok(Json(json!({"ok":true,"notes":notes,"learning":learning}))),
      Err(e)=>Err((StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))))}
}
async fn channel(State(state):State<AppState>)->Json<Value>{
    // Match Python Studio.channel(): recent 1,000 records with synced view counts
    // feed the display lists, while mature calibration uses the complete results set.
    let rows=state.history.recent(1000).unwrap_or_default().into_iter().filter(|row|!row["views"].is_null()).collect::<Vec<_>>();
    let mut ranked=rows.clone();
    ranked.sort_by(|a,b|b["views"].as_i64().unwrap_or(0).cmp(&a["views"].as_i64().unwrap_or(0)));
    ranked.truncate(100);
    let videos=ranked.iter().map(|row|json!({
        "id":row["id"],"title":row["title"],"views":row["views"],"likes":row["likes"],
        "comments":row["comments"],"score":row["score"],"style":row["style"],"youtube_id":row["youtube_id"]
    })).collect::<Vec<_>>();
    let mut grouped=std::collections::BTreeMap::<String,Vec<f64>>::new();
    for row in &rows{
        let style=row["style"].as_str().filter(|value|!value.is_empty()).unwrap_or("other").to_owned();
        grouped.entry(style).or_default().push(row["views"].as_i64().unwrap_or(0) as f64);
    }
    let mut by_style=grouped.into_iter().map(|(style,values)|{
        let average=values.iter().sum::<f64>()/values.len().max(1) as f64;
        json!({"style":style,"videos":values.len(),"avg_views":average.round_ties_even() as i64})
    }).collect::<Vec<_>>();
    by_style.sort_by(|a,b|b["avg_views"].as_i64().unwrap_or(0).cmp(&a["avg_views"].as_i64().unwrap_or(0)));
    let synced=rows.iter().filter_map(|row|row["stats_at"].as_str()).max();
    let mature=state.history.results(48).unwrap_or_default();
    let calibration=crate::analytics::calibration(&mature,state.config.string("TIMEZONE").unwrap_or(""));
    let connected=youtube::status(&state.config).await.connected;
    Json(json!({"connected":connected,"synced":synced,"engine":"rust","videos":videos,"by_style":by_style,
        "calibration":calibration,"message":if connected{"YouTube is connected. Refresh stats to sync live channel performance."}else{"Connect YouTube in Studio to publish and sync live channel performance."}}))
}

async fn growth_refresh(State(state):State<AppState>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 // Match Python Studio.growth(refresh=true): refresh channel/YPP metrics only.
 // Per-video public statistics and retention have their own independent endpoint.
 let metrics=youtube::channel_metrics(&state.config).await.unwrap_or_else(|error|json!({
  "subscribers":null,"longform_watch_hours_365d":null,"shorts_views_90d":null,
  "updated_at":chrono::Utc::now().to_rfc3339(),"errors":[format!("{error:#}")]
 }));
 let updated_at=metrics.get("updated_at").cloned().unwrap_or(Value::Null);
 let _=state.history.set_meta("growth_metrics",Some(&metrics.to_string()));
 Ok(Json(json!({
  "metrics":metrics,
  "updated_at":updated_at,
  "note":"Planning estimates from YouTube Analytics. Check YouTube Studio Earn for official YPP eligibility."
 })))
}

async fn learning_refresh(State(state):State<AppState>)->Json<Value>{
 let (id,token)=state.jobs.create("stats","Refresh YouTube stats and creator learning");
 let jobs=state.jobs.clone();let slots=state.jobs.clone();let history=state.history.clone();let config=state.config.clone();
 tokio::spawn(async move{
  let permit=tokio::select!{
   _=token.cancelled()=>{jobs.fail(id,"Cancelled".into());return;},
   p=slots.acquire()=>p,
  };
  let Some(_permit)=permit else{jobs.fail(id,"Job queue is shutting down".into());return;};
  jobs.update(id,"running",15,"syncing","Refreshing live YouTube video statistics");
  let stats=youtube::sync_stats(&config,&history).await;
  let (retention,retention_errors)=if config.boolean("LEARN_FROM_STATS"){
   match youtube::sync_retention_detailed(&config,&history).await{
    Ok((count,errors))=>(count,errors),
    Err(error)=>(0,vec![format!("Retention analytics refresh failed: {error:#}")])
   }
  }else{(0,Vec::new())};
  let stats_updated=stats.as_ref().ok().copied().unwrap_or(0);
  let report=crate::learning::refresh_with_stats(&history,config.string("TIMEZONE").unwrap_or(""),stats_updated);
  let updated=chrono::Utc::now().to_rfc3339();
  let _=history.set_meta("learning_report_updated_at",Some(&updated));
  match stats{
   Ok(count)=>jobs.finish(id,json!({"updated":count,"retention_updated":retention,"retention_errors":retention_errors,"source":"YouTube Data API + local history","updated_at":updated,"report":report})),
   Err(error)=>jobs.finish(id,json!({"updated":0,"source":"local history fallback","warning":format!("Live YouTube stats unavailable: {error:#}"),"updated_at":updated,"report":report}))
  }
 });
 Json(json!({"job":id}))
}
async fn refresh_all(State(state):State<AppState>)->Json<Value>{
 let (id,token)=state.jobs.create("refresh","Refresh all channel analytics and creator report");
 let jobs=state.jobs.clone();let slots=state.jobs.clone();let history=state.history.clone();let config=state.config.clone();
 tokio::spawn(async move{
  let permit=tokio::select!{_=token.cancelled()=>{jobs.fail(id,"Cancelled".into());return;},p=slots.acquire()=>p};
  let Some(_permit)=permit else{jobs.fail(id,"Job queue is shutting down".into());return;};
  jobs.update(id,"running",12,"syncing_video_stats","Refreshing YouTube video statistics");
  let (updated,mut errors)=match youtube::sync_stats(&config,&history).await{
   Ok(count)=>(count,Vec::<String>::new()),
   Err(error)=>(0,vec![format!("Live YouTube stats unavailable: {error:#}")])
  };
  if token.is_cancelled(){jobs.fail(id,"Cancelled".into());return;}
  let (retention,retention_errors)=if config.boolean("LEARN_FROM_STATS"){
   match youtube::sync_retention_detailed(&config,&history).await{
    Ok((count,issues))=>(count,issues),
    Err(error)=>(0,vec![format!("Retention analytics refresh failed: {error:#}")])
   }
  }else{(0,Vec::new())};
  errors.extend(retention_errors);
  jobs.update(id,"running",58,"syncing_growth","Refreshing subscriber and YPP metrics");
  let metrics=youtube::channel_metrics(&config).await.unwrap_or_else(|error|json!({"errors":[format!("{error:#}")]}));
  let _=history.set_meta("growth_metrics",Some(&metrics.to_string()));
  if let Some(items)=metrics.get("errors").and_then(Value::as_array){errors.extend(items.iter().filter_map(Value::as_str).map(str::to_owned));}
  let rows=history.all_videos().unwrap_or_default();
  let timestamp=chrono::Utc::now().to_rfc3339();
  let mut growth=crate::analytics::report_with_timezone(&rows,config.string("TIMEZONE").unwrap_or(""));
  if let Some(object)=growth.as_object_mut(){
   object.insert("updated_at".into(),json!(timestamp));object.insert("updated".into(),json!(updated));
   object.insert("retention_updated".into(),json!(retention));object.insert("errors".into(),json!(errors));
  }
  growth["metrics"]=metrics;
  let growth_text=growth.to_string();let _=history.set_meta("growth_report",Some(&growth_text));
  let _=history.set_meta("growth_report_updated_at",Some(&timestamp));
  if token.is_cancelled(){jobs.fail(id,"Cancelled".into());return;}
  jobs.update(id,"running",82,"building_creator_report","Building the creator report from refreshed analytics and local history");
  let learning=crate::learning::refresh_with_stats(&history,config.string("TIMEZONE").unwrap_or(""),updated as usize);
  let _=history.set_meta("learning_report_updated_at",Some(&timestamp));
  jobs.finish(id,json!({"updated":updated,"retention_updated":retention,"growth":growth,"learning":learning,"errors":errors,"updated_at":timestamp}));
 });
 Json(json!({"job":id}))
}
async fn youtube_auth_status(State(state):State<AppState>)->Json<Value>{
 let status=youtube::status(&state.config).await;Json(json!(status))
}
async fn youtube_auth_start(State(state):State<AppState>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 match youtube::begin_auth(&state.config,&state.history){
  Ok(url)=>Ok(Json(json!({"url":url,"instructions":"Open the URL, sign in to the channel, then return to Studio. Keep this server running until Google redirects back."}))),
  Err(e)=>Err((StatusCode::BAD_REQUEST,Json(json!({"error":format!("{e:#}")}))))
 }
}
async fn youtube_auth_callback(State(state):State<AppState>,axum::extract::Query(q):axum::extract::Query<std::collections::HashMap<String,String>>)->axum::response::Html<String>{
 if let Some(error)=q.get("error"){return axum::response::Html(format!("<h2>YouTube connection was not completed</h2><p>{}</p><p>Return to Purffle Studio and try again.</p>",html_escape(error)));}
 let code=q.get("code").cloned().unwrap_or_default();let oauth_state=q.get("state").cloned().unwrap_or_default();
 match youtube::finish_auth(&state.config,&state.history,&code,&oauth_state).await{
  Ok(())=>axum::response::Html("<h2>YouTube connected</h2><p>You can close this tab and return to Purffle Studio.</p>".into()),
  Err(e)=>axum::response::Html(format!("<h2>YouTube connection failed</h2><p>{}</p><p>Return to Purffle Studio and retry.</p>",html_escape(&format!("{e:#}"))))
 }
}
fn html_escape(s:&str)->String{s.replace('&',"&amp;").replace('<',"&lt;").replace('>',"&gt;").replace('"',"&quot;")}
fn idea_is_near_duplicate(candidate:&str,existing:&str)->bool{
 let words=|value:&str|value.to_lowercase().split(|c:char|!c.is_alphanumeric()).filter(|v|v.len()>2).map(str::to_owned).collect::<std::collections::HashSet<_>>();
 let a=words(candidate);let b=words(existing);if a.is_empty()||b.is_empty(){return false;}
 let overlap=a.intersection(&b).count() as f64/(a.len().min(b.len()) as f64);overlap>=0.82
}
fn is_mature_record(row:&Value)->bool{
 row.get("mature_tone").and_then(Value::as_bool).unwrap_or(false)
  ||row.get("mature_tone").and_then(Value::as_i64).unwrap_or(0)!=0
}
fn notify_event(config:&EngineConfig,event:&str,data:Value){
 let Some(webhook)=config.string("NOTIFY_WEBHOOK").filter(|v|!v.trim().is_empty()).map(str::to_owned)else{return;};
 let event=event.to_owned();
 tokio::spawn(async move{
  if let Ok(client)=reqwest::Client::builder().timeout(std::time::Duration::from_secs(12)).build(){
   if crate::notify::send(&client,&webhook,&event,data).await.is_err(){tracing::warn!("Purffle notification webhook failed for event {event}");}
  }
 });
}
fn caption_emoji(text:&str)->Option<&'static str>{
 let text=text.to_ascii_lowercase();
 let map:[(&[&str],&str);14]=[
  (&["brain","psychology","therapy","mind"],"🧠"),(&["heart","love","emotion"],"❤️"),
  (&["space","planet","universe","rocket"],"🚀"),(&["ocean","sea","shark","wave"],"🌊"),
  (&["money","wealth","cash","profit"],"💰"),(&["time","clock","second","hour"],"⏳"),
  (&["mystery","secret","hidden","unknown"],"🔍"),(&["science","experiment","chemical"],"🧪"),
  (&["history","ancient","civilization"],"🏛️"),(&["animal","dog","cat","wildlife"],"🐾"),
  (&["danger","warning","risk"],"⚠️"),(&["food","eat","fruit","cooking"],"🍎"),
  (&["travel","explore","journey"],"🧭"),(&["technology","robot","computer","AI"],"🤖")
 ];
 map.iter().find(|(words,_)|words.iter().any(|word|text.contains(word))).map(|(_,emoji)|*emoji)
}
async fn cached_twemoji(config:&EngineConfig,emoji:&str)->Option<String>{
 if emoji.trim().is_empty(){return None;}
 let mut points=emoji.chars().map(|c|c as u32).collect::<Vec<_>>();
 if !points.contains(&0x200d){points.retain(|v|*v!=0xfe0f);}
 let code=points.iter().map(|v|format!("{v:x}")).collect::<Vec<_>>().join("-");
 if code.is_empty(){return None;}
 let root=config.cache_dir.join("twemoji");
 let path=root.join(format!("{code}.png"));
 if tokio::fs::metadata(&path).await.ok().is_some_and(|m|m.len()>0){return Some(path.display().to_string());}
 let url=format!("https://cdn.jsdelivr.net/gh/jdecked/twemoji@17.0.2/assets/72x72/{code}.png");
 let client=reqwest::Client::builder().timeout(std::time::Duration::from_secs(7)).build().ok()?;
 let response=client.get(url).send().await.ok()?;
 if !response.status().is_success(){return None;}
 let bytes=response.bytes().await.ok()?;
 if bytes.is_empty()||bytes.len()>512*1024||!bytes.starts_with(b"\x89PNG\r\n\x1a\n"){return None;}
 tokio::fs::create_dir_all(&root).await.ok()?;
 let tmp=path.with_extension("part");
 tokio::fs::write(&tmp,&bytes).await.ok()?;
 tokio::fs::rename(&tmp,&path).await.ok()?;
 Some(path.display().to_string())
}
fn string_list_field(row:&Value,key:&str)->Vec<String>{
 match row.get(key){
  Some(Value::Array(values))=>values.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
  Some(Value::String(raw))=>serde_json::from_str::<Vec<String>>(raw).unwrap_or_else(|_|raw.split(',').map(str::trim).filter(|v|!v.is_empty()).map(str::to_owned).collect()),
  _=>Vec::new()
 }
}
fn is_private_only_record(row:&Value)->bool{
 is_mature_record(row)||row.get("approval_status").and_then(Value::as_str)==Some("private-only")
  ||row.get("source").and_then(Value::as_str)==Some("offline_demo")
}
fn spawn_youtube_upload(state:AppState,video_id:i64)->Result<u64,String>{
 if !state.config.boolean("UPLOAD"){return Err("Publishing is disabled (UPLOAD=false). Enable it explicitly in configuration first.".into());}
 let row=state.history.get_video(video_id).map_err(|e|e.to_string())?.ok_or_else(||"video not found".to_owned())?;
 if is_private_only_record(&row){return Err("This video is marked private-only; publishing and cross-posting are disabled.".into());}
 if row.get("approval_status").and_then(Value::as_str)!=Some("approved"){return Err("Creator approval required. Approve this video in Library before publishing.".into());}
 let video_path=row.get("video_path").and_then(Value::as_str).filter(|v|!v.trim().is_empty()).ok_or_else(||"video file missing".to_owned())?;
 if !Path::new(video_path).is_file(){return Err("video file missing".into());}
 let (job,token)=state.jobs.create_with_input("upload",&format!("Publish video #{video_id}"),json!({"video_id":video_id}));
 let jobs=state.jobs.clone();let history=state.history.clone();let config=state.config.clone();
 let mut upload_config=(*config).clone();
 let mut upload_row=row.clone();
 if let Some(privacy)=row.get("privacy").and_then(Value::as_str).filter(|v|["public","unlisted","private"].contains(v)){upload_config.settings.insert("PRIVACY".into(),json!(privacy));upload_config.settings.insert("YT_PRIVACY".into(),json!(privacy));}
  let platforms=string_list_field(&row,"publish_to");if !platforms.is_empty(){upload_config.settings.insert("PUBLISH_TO".into(),json!(platforms));}
 let times=string_list_field(&row,"publish_times");if !times.is_empty(){upload_config.settings.insert("PUBLISH_TIMES".into(),json!(times));}
 if upload_row.get("publish_at").and_then(Value::as_str).unwrap_or("").is_empty(){
  if let Some(slot)=youtube::next_publish_slot(&upload_config,&history){upload_row["publish_at"]=json!(slot);let _=history.update_video(video_id,&serde_json::Map::from_iter([("publish_at".into(),json!(slot))]));}
 }
 notify_event(&config,"queued",json!({"title":row["title"],"detail":format!("Video #{video_id} is queued for publishing")}));
 tokio::spawn(async move{
  let permit=tokio::select!{_=token.cancelled()=>{jobs.fail(job,"Cancelled".into());return;},p=jobs.acquire()=>p};
  let Some(_permit)=permit else{jobs.fail(job,"Job queue is shutting down".into());return;};
  let _=history.update_video(video_id,&serde_json::Map::from_iter([("status".into(),json!("uploading"))]));
  jobs.update(job,"running",5,"authorizing","Checking configured publishing destinations");
  let targets=upload_config.list("PUBLISH_TO");
  let already=row["youtube_id"].as_str().filter(|v|!v.is_empty()).map(str::to_owned);
  let yt_requested=targets.iter().any(|p|p=="youtube");
  let yt_result:Result<Option<String>,String>=if yt_requested&&already.is_none(){
   youtube::upload(&upload_config,&upload_row,&history,|pct,msg|jobs.update(job,"running",pct.max(5),"uploading",msg)).await
    .map(Some).map_err(|e|format!("{e:#}"))
  }else{Ok(None)};
  let youtube_id=yt_result.as_ref().ok().and_then(|v|v.clone()).or(already.clone());
  let quota_wait=yt_result.as_ref().err().is_some_and(|error|error.contains("YOUTUBE_QUOTA_EXCEEDED")||error.to_ascii_lowercase().contains("daily upload limit reached"));
  if quota_wait{
   let reason=yt_result.as_ref().err().cloned().unwrap_or_else(||"YouTube quota limit reached".into());
   let _=history.update_video(video_id,&serde_json::Map::from_iter([("status".into(),json!("queued"))]));
   if let Ok(Some(raw))=history.get_meta(&format!("video_{video_id}_metadata")){
    let mut metadata=serde_json::from_str::<Value>(&raw).unwrap_or_else(|_|json!({}));
    metadata["youtube_error"]=json!(reason);metadata["quota_retry_pending"]=json!(true);metadata["quota_retry_after"]=json!(youtube::next_quota_reset());
    let _=history.set_meta(&format!("video_{video_id}_metadata"),Some(&metadata.to_string()));
   }
   notify_event(&config,"queued",json!({"title":row["title"],"detail":format!("Video #{video_id} is queued until YouTube's upload quota resets")}));
   jobs.finish(job,json!({"video_id":video_id,"status":"queued","youtube_error":reason,"retry":"after YouTube quota reset"}));
   return;
  }
  let prior_metadata=history.get_meta(&format!("video_{video_id}_metadata")).ok().flatten()
   .and_then(|raw|serde_json::from_str::<Value>(&raw).ok()).unwrap_or_else(||json!({}));
  let prior_posts=prior_metadata.get("published").or_else(||prior_metadata.get("crosspost"))
   .and_then(Value::as_object).cloned().unwrap_or_default();
  let relay_targets=targets.iter().filter(|platform|platform.as_str()!="youtube"
   && !prior_posts.get(*platform).and_then(|v|v.get("status")).and_then(Value::as_str)
    .is_some_and(|status|matches!(status,"posted"|"scheduled"|"submitted"|"draft")))
   .cloned().collect::<Vec<_>>();
  upload_config.settings.insert("PUBLISH_TO".into(),json!(relay_targets));
  let mut networks=crosspost::publish(&upload_config,&upload_row,&token).await;
  if token.is_cancelled(){jobs.fail(job,"Cancelled".into());return;}
  if let Some(current)=networks.as_object_mut(){
   for (platform,post) in prior_posts{current.entry(platform).or_insert(post);}
  }
  if let Some(ytid)=youtube_id.as_ref(){
   let mut fields=serde_json::Map::new();fields.insert("youtube_id".into(),json!(ytid));fields.insert("uploaded_at".into(),json!(chrono::Utc::now().to_rfc3339()));
   fields.insert("status".into(),json!(if upload_row["publish_at"].as_str().is_some_and(|v|!v.is_empty()){"scheduled"}else{"uploaded"}));
   let _=history.update_video(video_id,&fields);
  }
  if let Ok(Some(raw))=history.get_meta(&format!("video_{video_id}_metadata")){
   let mut metadata=serde_json::from_str::<Value>(&raw).unwrap_or_else(|_|json!({}));
   metadata["crosspost"]=networks.clone();metadata["published"]=networks.clone();metadata["quota_retry_pending"]=json!(false);metadata.as_object_mut().map(|object|object.remove("quota_retry_after"));if let Err(error)=&yt_result{metadata["youtube_error"]=json!(error);}
   let _=history.set_meta(&format!("video_{video_id}_metadata"),Some(&metadata.to_string()));
  }else{
   let _=history.set_meta(&format!("video_{video_id}_metadata"),Some(&json!({"crosspost":networks.clone(),"published":networks.clone(),"youtube_error":yt_result.as_ref().err()}).to_string()));
  }
  let crosspost_ok=networks.as_object().is_some_and(|items|items.values().any(|v|matches!(v["status"].as_str(),Some("posted"|"scheduled"|"submitted"|"draft"))));
  let youtube_ok=youtube_id.is_some();
  if youtube_ok||crosspost_ok{
   if !youtube_ok{let _=history.update_video(video_id,&serde_json::Map::from_iter([("status".into(),json!("crossposted"))]));}
   let published_url=youtube_id.as_ref().map(|id|format!("https://www.youtube.com/watch?v={id}")).unwrap_or_default();
   notify_event(&config,if upload_row["publish_at"].as_str().is_some_and(|v|!v.is_empty()){"scheduled"}else{"uploaded"},
    json!({"title":row["title"],"url":published_url,"detail":format!("Video #{video_id} finished publishing")}));
   let final_status=if youtube_ok{if upload_row["publish_at"].as_str().is_some_and(|value|!value.is_empty()){"scheduled"}else{"uploaded"}}else{"crossposted"};
   jobs.finish(job,json!({"video_id":video_id,"status":final_status,"youtube_id":youtube_id.clone(),"url":youtube_id.as_ref().map(|id|format!("https://www.youtube.com/watch?v={id}")),"youtube_error":yt_result.err(),"crosspost":networks}));
  }else{
   let message=yt_result.err().unwrap_or_else(||"No publishing destination succeeded. Check PUBLISH_TO and platform credentials.".into());
   let _=history.update_video(video_id,&serde_json::Map::from_iter([("status".into(),json!("failed"))]));
   notify_event(&config,"failed",json!({"title":row["title"],"detail":format!("Publishing video #{video_id} failed")}));
   jobs.fail(job,message);
  }
 });
 Ok(job)
}
async fn upload_video(State(state):State<AppState>,axum::extract::Path(id):axum::extract::Path<i64>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 match spawn_youtube_upload(state,id){Ok(job)=>Ok(Json(json!({"job":job}))),Err(e)=>Err((StatusCode::BAD_REQUEST,Json(json!({"error":e}))))}
}
async fn upload_pending(State(state):State<AppState>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 let rows=state.history.pending_uploads(&["rendered","queued","failed","scheduled","uploaded","crossposted"]).map_err(|e|(StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))))?;
 let mut jobs=Vec::new();let mut skipped=Vec::new();
 for row in rows{
  let Some(id)=row["id"].as_i64()else{continue;};
  match spawn_youtube_upload(state.clone(),id){Ok(job)=>jobs.push(json!({"video_id":id,"job":job})),Err(error)=>skipped.push(json!({"video_id":id,"error":error}))}
 }
 Ok(Json(json!({"jobs":jobs,"skipped":skipped,"count":jobs.len()})))
}
async fn refresh_youtube_stats(State(state):State<AppState>)->Json<Value>{
 let (id,token)=state.jobs.create("stats","Refresh channel stats");
 let jobs=state.jobs.clone();let slots=state.jobs.clone();let history=state.history.clone();let config=state.config.clone();
 tokio::spawn(async move{
  let permit=tokio::select!{
   _=token.cancelled()=>{jobs.fail(id,"Cancelled".into());return;},
   permit=slots.acquire()=>permit,
  };
  let Some(_permit)=permit else{jobs.fail(id,"Job queue is shutting down".into());return;};
  jobs.update(id,"running",15,"syncing","Refreshing public YouTube video statistics");
  let (updated,stats_errors)=match youtube::sync_stats(&config,&history).await{
   Ok(count)=>(count,Vec::<String>::new()),
   Err(error)=>(0,vec![format!("Public YouTube video statistics unavailable: {error:#}")])
  };
  let (retention,retention_errors)=if config.boolean("LEARN_FROM_STATS"){
   match youtube::sync_retention_detailed(&config,&history).await{
    Ok(result)=>result,
    Err(error)=>(0,vec![format!("YouTube Analytics retention unavailable: {error:#}")])
   }
  }else{(0,Vec::new())};
  let rows=history.all_videos().unwrap_or_default();
  let report=crate::analytics::report_with_timezone(&rows,config.string("TIMEZONE").unwrap_or(""));
  let result=json!({"updated":updated,"stats_errors":stats_errors,"retention_updated":retention,"retention_errors":retention_errors,
   "updated_at":chrono::Utc::now().to_rfc3339(),"report":report});
  jobs.finish(id,result);
 });
 Json(json!({"job":id}))
}
async fn growth(State(state):State<AppState>)->Json<Value>{
    // Python Studio.growth(refresh=false) returns the cached snapshot without network calls.
    let metrics=state.history.get_meta("growth_metrics").ok().flatten()
     .and_then(|raw|serde_json::from_str::<Value>(&raw).ok()).unwrap_or_else(||json!({}));
    let updated_at=metrics.get("updated_at").cloned().unwrap_or(Value::Null);
    Json(json!({
     "metrics":metrics,
     "updated_at":updated_at,
     "note":"Planning estimates from YouTube Analytics. Check YouTube Studio Earn for official YPP eligibility."
    }))
}
async fn stats(State(state):State<AppState>)->Json<Value>{
    let rows=state.history.all_videos().unwrap_or_default();
    let mut report=crate::analytics::report_with_timezone(&rows,state.config.string("TIMEZONE").unwrap_or(""));
    let metrics=youtube::channel_metrics(&state.config).await.unwrap_or_else(|e|json!({"errors":[format!("{e:#}")]}));
    let _=state.history.set_meta("growth_metrics",Some(&metrics.to_string()));
    report["metrics"]=metrics;
    report["by_status"]=json!(state.history.stats().unwrap_or_default());
    Json(report)
}
fn combined_jobs(state:&AppState,limit:usize)->Vec<Value>{
 let mut rows=state.jobs.list();
 if let Ok(Some(raw))=state.history.get_meta("studio_jobs_v1"){
  if let Ok(python_rows)=serde_json::from_str::<Vec<Value>>(&raw){
   for mut job in python_rows{
    let Some(id)=job.get("id").and_then(Value::as_i64) else{continue;};
    if id<=0{continue;}
    job["id"]=json!(-id);
    job["source"]=json!("python");
    if job.get("input").is_none(){let params=job.get("params").cloned().unwrap_or(Value::Null);job["input"]=params;}
    rows.push(job);
   }
  }
 }
 rows.sort_by(|a,b|{
  let at=a.get("created").and_then(Value::as_f64).unwrap_or(0.0);
  let bt=b.get("created").and_then(Value::as_f64).unwrap_or(0.0);
  bt.partial_cmp(&at).unwrap_or(std::cmp::Ordering::Equal)
 });
 rows.truncate(limit);
 rows
}
async fn jobs(State(state):State<AppState>)->Json<Value>{Json(json!(combined_jobs(&state,7)))}
async fn job_detail(State(state):State<AppState>,axum::extract::Path(id):axum::extract::Path<u64>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 state.jobs.get(id).map(Json).ok_or_else(||(StatusCode::NOT_FOUND,Json(json!({"error":"job not found"}))))
}
async fn job_cancel(State(state):State<AppState>,axum::extract::Path(id):axum::extract::Path<u64>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 if state.jobs.cancel(id){Ok(Json(json!({"ok":true,"job":id,"status":"cancelling"})))}else{Err((StatusCode::NOT_FOUND,Json(json!({"error":"job not found or already finished"}))))}
}
async fn job_history(State(state):State<AppState>)->Json<Value>{Json(json!(combined_jobs(&state,100)))}
async fn retry_job(State(state):State<AppState>,axum::extract::Path(id):axum::extract::Path<u64>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 let old=state.jobs.get(id).ok_or_else(||(StatusCode::NOT_FOUND,Json(json!({"error":"job not found"}))))?;
 if !matches!(old.get("status").and_then(Value::as_str),Some("failed"|"cancelled"|"interrupted")){return Err((StatusCode::CONFLICT,Json(json!({"error":"Only failed, cancelled or interrupted jobs can be retried"}))));}
 let kind=old.get("kind").and_then(Value::as_str).unwrap_or("");
 let body=old.get("input").cloned().unwrap_or(Value::Null);
 match kind{
  "make"|"draft"=>enqueue_make(State(state),Json(body)).await,
  "plan"=>enqueue_plan(State(state),Json(body)).await,
  "clip"=>clip_video(State(state),Json(body)).await,
  "upload"=>{let video_id=body.get("video_id").and_then(Value::as_i64).ok_or_else(||(StatusCode::BAD_REQUEST,Json(json!({"error":"Upload retry has no video ID"}))))?;match spawn_youtube_upload(state,video_id){Ok(job)=>Ok(Json(json!({"job":job}))),Err(e)=>Err((StatusCode::CONFLICT,Json(json!({"error":e}))))}},
  "translate"=>{let source_id=body.get("source_id").and_then(Value::as_i64).ok_or_else(||(StatusCode::BAD_REQUEST,Json(json!({"error":"Translation retry has no source video ID"}))))?;translate_video(State(state),axum::extract::Path(source_id),Json(json!({"language":body["language"]}))).await},
  _=>Err((StatusCode::CONFLICT,Json(json!({"error":"This job type cannot be retried by the Rust engine yet"}))))
 }
}
async fn events(State(state):State<AppState>)->Sse<impl futures::Stream<Item=Result<Event,std::convert::Infallible>>>{
 let rx=BroadcastStream::new(state.jobs.subscribe());
 let stream=rx.filter_map(|item|async move{item.ok().map(|data|Ok(Event::default().event("jobs").data(data)))});
 Sse::new(stream).keep_alive(KeepAlive::default())
}
async fn doctor(State(state):State<AppState>)->Json<Value>{
 let config=&state.config;let mut checks=Vec::<Value>::new();
 let mut add=|ok:Option<bool>,label:&str,detail:String|checks.push(json!({"ok":ok,"label":label,"detail":detail}));
 add(Some(true),"Rust engine",VERSION.to_owned());
 let ffmpeg=std::process::Command::new(config.string("FFMPEG_BIN").unwrap_or("ffmpeg")).arg("-version").output().ok();
 let ffmpeg_ok=ffmpeg.as_ref().is_some_and(|o|o.status.success());
 let ffmpeg_version=ffmpeg.and_then(|o|String::from_utf8(o.stdout).ok()).and_then(|v|v.lines().next().map(str::to_owned)).unwrap_or_else(||"not found".into());
 add(Some(ffmpeg_ok),"FFmpeg",ffmpeg_version);
 let filters=std::process::Command::new(config.string("FFMPEG_BIN").unwrap_or("ffmpeg")).arg("-filters").output().ok();
 let filter_text=filters.as_ref().filter(|o|o.status.success()).map(|o|String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
 for name in ["xfade","sidechaincompress","loudnorm","zoompan"]{
  let found=filter_text.lines().any(|line|line.split_whitespace().any(|part|part==name));
  add(Some(found),&format!("FFmpeg filter {name}"),if found{"available".into()}else{"missing — update FFmpeg (6.0+ recommended)".into()});
 }
 let ass=filter_text.lines().any(|line|line.split_whitespace().any(|part|part=="ass"));
 add(if ass{Some(true)}else{None},"libass (complex-script captions)",if ass{"available".into()}else{"not in this FFmpeg build".into()});
 let ffprobe=std::process::Command::new(config.string("FFPROBE_BIN").unwrap_or("ffprobe")).arg("-version").output().is_ok_and(|o|o.status.success());
 add(Some(ffprobe),"FFprobe",if ffprobe{"available".into()}else{"not found; clipper cannot inspect source duration".into()});
 let ytdlp=std::process::Command::new("yt-dlp").arg("--version").output().ok();
 let ytdlp_ok=ytdlp.as_ref().is_some_and(|o|o.status.success());
 let ytdlp_version=ytdlp.and_then(|o|String::from_utf8(o.stdout).ok()).unwrap_or_else(||"not installed (direct HTTPS media URLs still work)".into()).trim().to_owned();
 add(Some(ytdlp_ok),"yt-dlp",ytdlp_version);
 let llm=providers::resolve_provider(config);let llm_ok=llm.is_ok();
 let llm_detail=match llm{Ok(p)=>format!("{} · {}",p.name,p.model),Err(e)=>format!("{e:#}")};
 add(Some(llm_ok),"LLM provider",llm_detail);
 let engine=config.string("TTS_ENGINE").unwrap_or("edge");
 let voice_ok=match engine{"openai"=>config.string("OPENAI_API_KEY").is_some_and(|v|!v.trim().is_empty()),"elevenlabs"=>config.string("ELEVENLABS_API_KEY").or_else(||config.string("XI_API_KEY")).is_some_and(|v|!v.trim().is_empty()),_=>true};
 add(Some(voice_ok),"Voice",format!("{engine}{}",config.string("TTS_VOICE").map(|v|format!(" / {v}")).unwrap_or_default()));
 if engine=="elevenlabs"&&!voice_ok{add(Some(false),"ElevenLabs key","ELEVENLABS_API_KEY missing".into());}
 add(if engine=="edge"{Some(true)}else{None},"Edge TTS","native Rust websocket adapter; no Python package required".into());
   let kokoro_endpoint=config.string("KOKORO_TTS_URL").filter(|v|!v.trim().is_empty());
  let kokoro_model=config.string("KOKORO_MODEL_PATH").filter(|v|!v.trim().is_empty()).map(PathBuf::from).unwrap_or_else(||config.cache_dir.join("models/kokoro/model_quantized.onnx"));
  let kokoro_voices=config.string("KOKORO_VOICES_DIR").filter(|v|!v.trim().is_empty()).map(PathBuf::from).unwrap_or_else(||config.cache_dir.join("models/kokoro/voices"));
  let native_kokoro=cfg!(feature="native-kokoro")&&kokoro_model.is_file()&&kokoro_voices.exists();
  let kokoro_ready=kokoro_endpoint.is_some()||native_kokoro;
  add(if engine=="kokoro"{Some(kokoro_ready)}else{None},"Kokoro local TTS",if native_kokoro{"native Rust ONNX model and voice packs are available".into()}else if kokoro_endpoint.is_some(){"native Rust HTTP adapter using configured local inference endpoint".into()}else{"Configure KOKORO_MODEL_PATH/KOKORO_VOICES_DIR or KOKORO_TTS_URL; compatibility Python worker remains available".into()});
   let coqui_endpoint=config.string("COQUI_TTS_URL").filter(|v|!v.trim().is_empty());
  add(if engine=="coqui"{Some(coqui_endpoint.is_some())}else{None},"Coqui local TTS",if coqui_endpoint.is_some(){"native Rust HTTP adapter using configured local inference endpoint".into()}else{"COQUI_TTS_URL not set; compatibility Python worker remains available".into()});
 let sources=config.list("VISUAL_SOURCES");let mut usable=0usize;
 for source in &sources{
  let key=match source.as_str(){"pexels"=>"PEXELS_API_KEY","pixabay"=>"PIXABAY_API_KEY","openai-images"=>"OPENAI_API_KEY","pollinations"=>"POLLINATIONS_API_KEY","cloudflare"=>"CLOUDFLARE_API_TOKEN",_=>""};
  let ready=if source=="cloudflare"{config.string("CLOUDFLARE_ACCOUNT_ID").is_some_and(|v|!v.trim().is_empty())&&config.string("CLOUDFLARE_API_TOKEN").is_some_and(|v|!v.trim().is_empty())}else if key.is_empty(){true}else{config.string(key).is_some_and(|v|!v.trim().is_empty())};
  if ready{usable+=1;}
  let status=if ready{Some(true)}else if source=="pollinations"{None}else{Some(false)};
  let detail=if ready{if key.is_empty(){"no key needed".into()}else{"key found".into()}}else if source=="pollinations"{"no key: anonymous use is rate-limited; set POLLINATIONS_API_KEY".into()}else{format!("{key} missing")};
  add(status,&format!("Visual source {source}"),detail);
 }
 let background=config.string("BACKGROUND_VIDEO").unwrap_or("");
 let bg_path=PathBuf::from(background);let mut bg_count=0usize;
 if !background.trim().is_empty(){
  if bg_path.is_file(){bg_count=1;}else if bg_path.is_dir(){let mut found=Vec::new();collect_background_files(&bg_path,&mut found,0);bg_count=found.len();}
  add(Some(bg_count>0),"Background video",format!("{} layout, {bg_count} video file(s) in {}",config.string("BACKGROUND_LAYOUT").unwrap_or("full"),background));
 }
 let full_background=!background.is_empty()&&config.string("BACKGROUND_LAYOUT")==Some("full");
 if usable==0&&!full_background{add(Some(false),"Footage","no usable visual source — add a Pexels/Pixabay key or place clips in MEDIA_DIR".into());}
 add(None,"Overlay rendering","native Rust FFmpeg drawtext and ASS/libass; Pillow is not required for clip captions, hooks or CTAs".into());
 let cloudflare_ready=config.string("CLOUDFLARE_ACCOUNT_ID").is_some_and(|v|!v.trim().is_empty())&&config.string("CLOUDFLARE_API_TOKEN").is_some_and(|v|!v.trim().is_empty());
 add(if sources.iter().any(|v|v=="cloudflare"){Some(cloudflare_ready)}else{None},"Cloudflare Images",if cloudflare_ready{config.string("CLOUDFLARE_IMAGE_MODEL").unwrap_or("auto").into()}else{"account ID/token not both configured".into()});
 let music_dir=PathBuf::from(config.string("MUSIC_DIR").unwrap_or("music"));
 let music=std::fs::read_dir(&music_dir).ok().into_iter().flatten().filter_map(std::result::Result::ok).any(|e|e.path().extension().and_then(|v|v.to_str()).is_some_and(|v|["mp3","wav","m4a","aac","ogg"].contains(&v.to_ascii_lowercase().as_str())));
 add(None,"Music",if music{format!("tracks found in {}",music_dir.display())}else{format!("none (add tracks to {}/)",music_dir.display())});
 let review=config.string("SCRIPT_REVIEW").unwrap_or("rewrite");
 let doctor=match review{"off"=>"off","score"=>"grades scripts (six-part rubric)","rewrite"=>"grades, rewrites and re-grades; keeps the better script",other=>other};
 add(None,"Script Doctor",format!("{doctor}; {} round(s), target {}/100",config.number("SCRIPT_REVIEW_ROUNDS").unwrap_or(1.0),config.number("SCRIPT_TARGET_SCORE").unwrap_or(80.0)));
 let mut retention=Vec::new();if config.boolean("CAPTION_EMPHASIS"){retention.push("keyword colour");}if config.boolean("CAPTION_EMOJI"){retention.push("emoji");}if config.boolean("SOUND_EFFECTS")&&config.number("SFX_VOLUME").unwrap_or(1.0)>0.0{retention.push("sound effects");}
 add(None,"Retention editing",if retention.is_empty(){"off".into()}else{retention.join(", ")});
 let mut seo=Vec::new();if config.boolean("SEO_KEYWORDS"){seo.push("YouTube search keywords");}let localized=config.list("LOCALIZE_METADATA");if !localized.is_empty(){seo.push("localized metadata");}if config.boolean("UPLOAD_CAPTIONS"){seo.push("caption tracks uploaded");}
 add(None,"SEO",if seo.is_empty(){"off".into()}else{seo.join("; ")});
 add(None,"Voice cache",if config.boolean("VOICE_CACHE"){"on (reuses unchanged spoken lines)".into()}else{"off".into()});
 add(None,"Pacing",if config.number("MAX_SHOT_SECONDS").unwrap_or(3.5)>0.0{format!("shots up to {}s",config.number("MAX_SHOT_SECONDS").unwrap_or(3.5))}else{"one shot per scene".into()});
 let (width,height)=crate::config::parse_resolution(config.string("RESOLUTION").unwrap_or("1080x1920"));
 add(None,"Output",format!("{width}x{height} ({})",if height>width{"portrait"}else if width>height{"landscape"}else{"square"}));
 let whisper_cli=std::process::Command::new(std::env::var("WHISPER_CPP_BINARY").unwrap_or_else(|_|"whisper-cli".into())).arg("--help").output().is_ok_and(|o|o.status.success());
 let whisper_model=std::env::var("WHISPER_MODEL_PATH").or_else(|_|std::env::var("WHISPER_CPP_MODEL")).ok()
  .or_else(||config.string("ALIGNMENT_MODEL_PATH").map(str::to_owned))
  .or_else(||config.string("WHISPER_MODEL").filter(|v|std::path::Path::new(v).is_file()).map(str::to_owned))
  .or_else(||["models/ggml-base.en.bin","models/ggml-base.bin","models/ggml-small.bin"].iter().find(|p|std::path::Path::new(p).is_file()).map(|p|(*p).to_owned()));
 let whisper_native=whisper_cli&&whisper_model.as_ref().is_some_and(|v|std::path::Path::new(v).is_file());
 let openai= config.string("OPENAI_API_KEY").is_some_and(|v|!v.trim().is_empty());
 add(if whisper_native||openai{Some(true)}else{None},"Clipping long videos",
  if whisper_native{format!("native whisper.cpp ({})",whisper_model.unwrap_or_default())}
  else if openai{"OpenAI transcription (when ALIGN=openai); local Python fallback removed".into()}
  else{"needs whisper.cpp + a local GGML model, or configured OpenAI transcription".into()});
 let mut clip=Vec::new();if config.boolean("CLIP_JUMP_CUTS"){clip.push(format!("jump cuts (pauses over {}s, fillers)",config.number("CLIP_MAX_PAUSE").unwrap_or(0.6)));}if config.boolean("CLIP_ZOOM"){clip.push("sentence punch-in zoom".into());}
 add(None,"Clip editing",if clip.is_empty(){"off".into()}else{clip.join(", ")});
 add(if ytdlp_ok{Some(true)}else{None},"Clip from URLs",if ytdlp_ok{"yt-dlp installed".into()}else{"optional: install yt-dlp for public video URLs".into()});
   add(None,"Face framing for clips","Native Rust skin-region tracking over FFmpeg RGB samples; heuristic detection, no Python/OpenCV/model download".into());
 if config.string("NOTIFY_WEBHOOK").is_some_and(|v|!v.trim().is_empty()){add(Some(true),"Notifications","webhook set".into());}
 if config.boolean("LEARN_FROM_STATS"){add(Some(true),"Learn from stats",if config.string("YOUTUBE_API_KEY").is_some(){"YOUTUBE_API_KEY".into()}else{"via OAuth (authorize once)".into()});}
 let pending=state.history.ideas("pending",100).map(|v|v.len()).unwrap_or(0);
 add(None,"Idea queue",if pending>0{format!("{pending} planned idea(s)")}else{"empty (fill it with the plan tool)".into()});
 if config.boolean("UPLOAD"){
  let yt_status=youtube::status(config).await;add(Some(yt_status.connected),"YouTube connection",if yt_status.connected{"OAuth token available".into()}else{"not authorized; complete the YouTube auth flow".into()});
  let secrets=PathBuf::from(config.string("CLIENT_SECRETS").unwrap_or("credentials.json")).is_file();
  let token=PathBuf::from(config.string("TOKEN_FILE").unwrap_or("token.json")).is_file()||PathBuf::from("token.pickle").is_file();
  add(Some(secrets||token),"YouTube OAuth client",if secrets{config.string("CLIENT_SECRETS").unwrap_or("credentials.json").into()}else{"credentials.json missing".into()});
  add(if secrets{Some(token)}else{None},"YouTube token",if token{"found".into()}else{"run the YouTube auth flow".into()});
  let platforms=config.list("PUBLISH_TO");let others=platforms.iter().filter(|v|v.as_str()!="youtube").cloned().collect::<Vec<_>>();
  let relay=config.string("UPLOAD_POST_API_KEY").is_some_and(|v|!v.trim().is_empty())&&config.string("UPLOAD_POST_USER").is_some_and(|v|!v.trim().is_empty());
  if others.iter().any(|p|p=="instagram")&&config.string("INSTAGRAM_USER_ID").is_some_and(|v|!v.trim().is_empty())&&config.string("INSTAGRAM_ACCESS_TOKEN").is_some_and(|v|!v.trim().is_empty()){
   add(Some(true),"Instagram","official Graph API credentials configured".into());
  }
  if !others.is_empty(){add(Some(relay||others.iter().all(|p|p=="instagram"&&config.string("INSTAGRAM_USER_ID").is_some()&&config.string("INSTAGRAM_ACCESS_TOKEN").is_some())), "Cross-post destinations",if relay{format!("Upload-Post profile {}",config.string("UPLOAD_POST_USER").unwrap_or(""))}else{"destination credentials missing".into()});}
  add(None,"Publishing",format!("to {}; {}, max {}/day",platforms.join(", "),config.string("PRIVACY").unwrap_or("private"),config.number("YT_DAILY_LIMIT").unwrap_or(6.0)));
 }else{add(None,"Upload","disabled (UPLOAD=false)".into());}
 Json(Value::Array(checks))
}

fn collect_background_files(root:&Path,out:&mut Vec<Value>,depth:u8){
 if out.len()>=60||depth>4{return;}
 let Ok(entries)=std::fs::read_dir(root)else{return;};
 let mut paths=entries.filter_map(std::result::Result::ok).map(|e|e.path()).collect::<Vec<_>>();
 paths.sort();
 for path in paths{
  if out.len()>=60{break;}
  let Some(name)=path.file_name().and_then(|v|v.to_str())else{continue;};if name.starts_with('.') {continue;}
  let Ok(kind)=std::fs::symlink_metadata(&path)else{continue;};
  if kind.file_type().is_symlink(){continue;}
  if kind.is_dir(){collect_background_files(&path,out,depth+1);continue;}
  let ext=path.extension().and_then(|v|v.to_str()).unwrap_or("").to_ascii_lowercase();
  if ["mp4","mov","mkv","webm","m4v","avi","flv"].contains(&ext.as_str()){
   let item=json!({"path":path.display().to_string(),"name":name});
   if !out.contains(&item){out.push(item);}
  }
 }
}
fn background_options(config:&EngineConfig)->Vec<Value>{
 let mut out=Vec::new();
 if let Some(raw)=config.string("BACKGROUND_VIDEO").filter(|v|!v.trim().is_empty()){
  let path=PathBuf::from(raw);let name=path.file_name().and_then(|v|v.to_str()).unwrap_or(raw);
  let label=if path.is_dir(){format!("{name} (random)")}else{name.to_owned()};
  out.push(json!({"path":raw,"name":label}));
  if path.is_dir(){collect_background_files(&path,&mut out,0);}
 }
 let media=PathBuf::from(config.string("MEDIA_DIR").unwrap_or("media")).join("backgrounds");
 collect_background_files(&media,&mut out,0);out.truncate(60);out
}
async fn provider_list(State(state):State<AppState>)->Json<Value>{
 let ready=providers::available_provider_names();
 let presets=providers::PRESETS.iter().map(|p|json!({"name":p.name,"label":p.label,"ready":ready.contains(&p.name)||p.local})).collect::<Vec<_>>();
 let styles=json!({
  "auto":"Hybrid · choose the strongest editorial approach","fantasy":"Character Film · cinematic multi-character story",
  "facts":"Verified facts","gaming":"Game-native story or explainer","story":"True story","listicle":"Top-three countdown",
  "myth":"Myth investigation","quiz":"Question and answer","motivational":"Real-life micro-story","news":"Current story",
  "explainer":"Clear explanation","dialogue":"Two-person conversation","chat":"Text-message story","reddit":"Community-style story",
  "mystery":"Clue-led mystery","comedy":"Original comedy","whatif":"Hypothetical scenario","adventure":"Original adventure","longform":"Long-form video"
 });
 let languages=json!({
  "en":"English","es":"Spanish","fr":"French","de":"German","it":"Italian","pt":"Portuguese","hi":"Hindi","ta":"Tamil",
  "te":"Telugu","bn":"Bengali","mr":"Marathi","ur":"Urdu","ar":"Arabic","ru":"Russian","ja":"Japanese","ko":"Korean",
  "zh":"Chinese (Mandarin)","id":"Indonesian","tr":"Turkish","nl":"Dutch","pl":"Polish","vi":"Vietnamese","th":"Thai",
  "fil":"Filipino","uk":"Ukrainian","sv":"Swedish"
 });
 Json(json!({"styles":styles,"languages":languages,
  "aspects":["9:16","16:9","1:1","4:5","2:3","3:2","3:4","21:9"],
  "caption_styles":["auto","bold","boxed","neon","clean","karaoke","minimal"],
  "grades":["none","vivid","cinematic","warm","cool","bw","manga"],
  "transitions":["random","none","fade","smoothleft","smoothup","slideleft","slideup","circleopen","wipeleft","zoomin","dissolve","radial","hblur","fadeblack","squeezeh"],
  "providers":presets,"tts":["edge","openai","elevenlabs","kokoro","coqui","system"],
  "visuals":["pexels","pixabay","commons","local","pollinations","openai-images","cloudflare"],
  "backgrounds":background_options(&state.config),"configured":ready}))
}
async fn effect_list()->Json<Value>{Json(json!({"count":120,"effects":effects::library()}))}
async fn generate(State(state):State<AppState>,Json(request):Json<GenerateRequest>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
    match state.generation.generate(request).await{
        Ok(project)=>Ok(Json(serde_json::to_value(project).unwrap_or_else(|_|json!({"error":"serialization failed"})))),
        Err(error)=>{tracing::error!("generation request failed: {error:#}");Err((StatusCode::BAD_GATEWAY,Json(json!({"error":format!("{error:#}")}))))}
    }
}

fn srt_timestamp(seconds:f64)->String{
 let ms=(seconds.max(0.0)*1000.0).round() as u64;
 format!("{:02}:{:02}:{:02},{:03}",ms/3_600_000,(ms/60_000)%60,(ms/1000)%60,ms%1000)
}
fn captions_srt(words:&[crate::timing::Word],max_words:usize)->String{
 let mut out=String::new();
 for (i,chunk) in words.chunks(max_words.clamp(1,12)).enumerate(){
  if chunk.is_empty(){continue;}
  let text=chunk.iter().map(|w|w.text.as_str()).collect::<Vec<_>>().join(" ");
  out.push_str(&format!("{}\n{} --> {}\n{}\n\n",i+1,srt_timestamp(chunk[0].start),srt_timestamp(chunk[chunk.len()-1].end),text));
 }
 out
}
fn ass_timestamp(seconds:f64)->String{
 let cs=(seconds.max(0.0)*100.0).round() as u64;
 format!("{}:{:02}:{:02}.{:02}",cs/360000,(cs/6000)%60,(cs/100)%60,cs%100)
}
fn ass_escape(text:&str)->String{
 text.replace('\\',"\\\\").replace('{',"\\{").replace('}',"\\}").replace('\n'," ")
}
async fn ensure_caption_fonts(config:&EngineConfig,language:&str)->Option<String>{
 let custom=config.string("CAPTION_FONT").filter(|v|!v.trim().is_empty()).map(PathBuf::from);
 if let Some(path)=custom.filter(|p|p.is_file()){return path.parent().map(|p|p.display().to_string());}
 let (filename,url)=match language.split(['-','_']).next().unwrap_or("en").to_ascii_lowercase().as_str(){
  "hi"|"mr"|"ne"=>("NotoSansDevanagari-Variable.ttf","https://github.com/google/fonts/raw/main/ofl/notosansdevanagari/NotoSansDevanagari%5Bwdth%2Cwght%5D.ttf"),
  "ta"=>("NotoSansTamil-Variable.ttf","https://github.com/google/fonts/raw/main/ofl/notosanstamil/NotoSansTamil%5Bwdth%2Cwght%5D.ttf"),
  "te"=>("NotoSansTelugu-Variable.ttf","https://github.com/google/fonts/raw/main/ofl/notosanstelugu/NotoSansTelugu%5Bwdth%2Cwght%5D.ttf"),
  "bn"|"as"=>("NotoSansBengali-Variable.ttf","https://github.com/google/fonts/raw/main/ofl/notosansbengali/NotoSansBengali%5Bwdth%2Cwght%5D.ttf"),
  "ar"|"ur"|"fa"=>("NotoSansArabic-Variable.ttf","https://github.com/google/fonts/raw/main/ofl/notosansarabic/NotoSansArabic%5Bwdth%2Cwght%5D.ttf"),
  "th"=>("NotoSansThai-Variable.ttf","https://github.com/google/fonts/raw/main/ofl/notosansthai/NotoSansThai%5Bwdth%2Cwght%5D.ttf"),
  "ja"=>("NotoSansJP-Variable.ttf","https://github.com/google/fonts/raw/main/ofl/notosansjp/NotoSansJP%5Bwght%5D.ttf"),
  "ko"=>("NotoSansKR-Variable.ttf","https://github.com/google/fonts/raw/main/ofl/notosanskr/NotoSansKR%5Bwght%5D.ttf"),
  "zh"=>("NotoSansSC-Variable.ttf","https://github.com/google/fonts/raw/main/ofl/notosanssc/NotoSansSC%5Bwght%5D.ttf"),
  "ru"|"uk"|"bg"|"sr"|"el"=>("NotoSans-Variable.ttf","https://github.com/google/fonts/raw/main/ofl/notosans/NotoSans%5Bwdth%2Cwght%5D.ttf"),
  _=>("Anton-Regular.ttf","https://github.com/google/fonts/raw/main/ofl/anton/Anton-Regular.ttf")
 };
 let dir=Path::new(config.string("MEDIA_DIR").unwrap_or("media")).join("fonts");
 let dest=dir.join(filename);
 if !dest.is_file(){
  if tokio::fs::create_dir_all(&dir).await.is_err(){return None;}
  let client=reqwest::Client::builder().timeout(std::time::Duration::from_secs(14)).build().ok()?;
  let response=client.get(url).send().await.ok()?.error_for_status().ok()?;
  if response.content_length().is_some_and(|n|n>20*1024*1024){return None;}
  let bytes=response.bytes().await.ok()?;
  if bytes.is_empty()||bytes.len()>20*1024*1024{return None;}
  if tokio::fs::write(&dest,&bytes).await.is_err(){return None;}
 }
 Some(dir.display().to_string())
}

fn caption_font_for_language(language:&str)->&'static str{
 match language.split(['-','_']).next().unwrap_or("en").to_ascii_lowercase().as_str(){
  "hi"|"mr"|"ne"=>"Noto Sans Devanagari",
  "ta"=>"Noto Sans Tamil","te"=>"Noto Sans Telugu","bn"|"as"=>"Noto Sans Bengali",
  "gu"=>"Noto Sans Gujarati","kn"=>"Noto Sans Kannada","ml"=>"Noto Sans Malayalam",
  "pa"=>"Noto Sans Gurmukhi","or"=>"Noto Sans Oriya",
  "ar"|"ur"|"fa"=>"Noto Sans Arabic","th"=>"Noto Sans Thai",
  "ja"=>"Noto Sans JP","ko"=>"Noto Sans KR","zh"=>"Noto Sans SC",
  "ru"|"uk"|"bg"|"sr"=>"Noto Sans","el"=>"Noto Sans",
  _=>"Anton"
 }
}

fn script_emphasis_keys(script:&ScriptDocument)->std::collections::HashSet<String>{
 script.scenes.iter().flat_map(|scene|scene.emphasis.iter()).map(|word|word.trim().trim_matches(|c:char|!c.is_alphanumeric()).to_lowercase())
  .filter(|word|!word.is_empty()).collect()
}
fn captions_ass(words:&[crate::timing::Word],config:&EngineConfig,height:u32,style_override:Option<&str>,position_override:Option<&str>,language:&str,emphasis_words:&std::collections::HashSet<String>)->String{
 let style=style_override.unwrap_or_else(||config.string("CAPTION_STYLE").unwrap_or("bold")).to_ascii_lowercase();
 let max_words=config.number("CAPTION_MAX_WORDS").unwrap_or(4.0).clamp(1.0,12.0) as usize;
 let uppercase=config.boolean("CAPTION_UPPERCASE");
 let emphasis=config.boolean("CAPTION_EMPHASIS");
 let (primary,secondary,outline,back,border,outline_w,shadow)=match style.as_str(){
  "neon"=>("&H0000FF39","&H00FF3EC8","&H00101800","&H00000000",1,3,0),
  "boxed"=>("&H00FFFFFF","&H0000DFFF","&H00000000","&HCC7C3AED",3,2,0),
  "clean"=>("&H00FFFFFF","&H0000D6FF","&H00000000","&H00000000",1,1,1),
  "minimal"=>("&H00FFFFFF","&H00FFE11A","&H00000000","&H00000000",1,0,0),
  _=>("&H00FFFFFF","&H0000E1FF","&H00000000","&H64000000",1,4,2)
 };
 let alignment=match position_override.unwrap_or_else(||config.string("CAPTION_POSITION").unwrap_or("lower")).to_ascii_lowercase().as_str(){"upper"=>8,"center"=>5,"top"=>8,_=>2};
 let fontsize=config.number("CAPTION_FONTSIZE").filter(|v|*v>0.0).unwrap_or((height as f64/25.0).clamp(34.0,88.0)) as u32;
 let font=config.string("CAPTION_FONT").filter(|v|!v.trim().is_empty()).unwrap_or_else(||caption_font_for_language(language));
 let margin=if alignment==8{180}else if alignment==5{0}else{250};
 let mut out=format!("[Script Info]\nScriptType: v4.00+\nPlayResX: 1080\nPlayResY: {height}\nWrapStyle: 2\nScaledBorderAndShadow: yes\n\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\nStyle: Default,{font},{fontsize},{primary},{secondary},{outline},{back},-1,0,{border},{outline_w},{shadow},{alignment},70,70,{margin},1\n\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n");
 for chunk in words.chunks(max_words){
  if chunk.is_empty(){continue;}
  let start=chunk[0].start.max(0.0);
  let end=chunk.last().map(|w|w.end.max(start+0.04)).unwrap_or(start+0.04);
  let mut line=String::new();
  for (i,word) in chunk.iter().enumerate(){
   let next=chunk.get(i+1).map(|w|w.start).unwrap_or(word.end);
   let duration=((next.max(word.end)-word.start.max(0.0))*100.0).round().clamp(1.0,6000.0) as u32;
   let raw=word.text.as_str();
   let mut text=if uppercase{raw.to_uppercase()}else{raw.to_owned()};
   text=ass_escape(&text);
   let speaker_b=word.speaker.to_ascii_lowercase().contains('b');
   let normalized=raw.trim_matches(|c:char|!c.is_alphanumeric()).to_ascii_lowercase();
   let important=emphasis&&(emphasis_words.contains(&normalized)||raw.chars().any(|c|c.is_ascii_digit())||raw.contains('!')||raw.contains('?')||
    matches!(normalized.as_str(),"never"|"only"|"first"|"secret"|"impossible"|"actually"|"because"|"but"|"why"|"how"|"truth"|"mistake"|"wrong"|"hidden"|"free"|"million"));
   if speaker_b{line.push_str("{\\c&H00F0C34F&}");}
   else if important{line.push_str("{\\c&H0000DFFF&\\b1}");}
   line.push_str(&format!("{{\\k{duration}}}{text}"));
   if speaker_b||important{line.push_str("{\\rDefault}");}
   if i+1<chunk.len(){line.push(' ');}
  }
  out.push_str(&format!("Dialogue: 0,{},{},Default,,0,0,0,,{{\\an{alignment}}}{}\n",ass_timestamp(start),ass_timestamp(end),line));
 }
 out
}

#[cfg(test)]
mod mature_record_tests{
 use super::*;
 #[test]fn detects_boolean_and_sql_integer_mature_flags(){
  assert!(is_mature_record(&json!({"mature_tone":true})));
  assert!(is_mature_record(&json!({"mature_tone":1})));
  assert!(!is_mature_record(&json!({"mature_tone":0})));
  assert!(!is_mature_record(&json!({})));
 }
}


async fn generate_cover(config:&EngineConfig,video:&str,output_dir:&Path,total:f64,until:f64,avoid:&[f64])->Option<(String,f64)>{
 let cover=output_dir.join("cover.jpg");
 let _=tokio::fs::create_dir_all(output_dir).await;
 let ffmpeg=config.string("FFMPEG_BIN").unwrap_or("ffmpeg");
 let limit=if until.is_finite()&&until>0.0{until}else{total};
 if !limit.is_finite()||limit<=0.0{return None;}
 // Exclude previously selected cover moments, then let FFmpeg's native thumbnail
 // filter choose the most representative frame from the remaining interval.
 let mut terms=vec![format!("lt(t,{limit:.3})")];
 for timestamp in avoid.iter().copied().filter(|v|v.is_finite()&&*v>=0.0&&*v<limit){
  let lo=(timestamp-2.0).max(0.0);let hi=(timestamp+2.0).min(limit);
  terms.push(format!("not(between(t,{lo:.3},{hi:.3}))"));
 }
 let selection=terms.join("*");
 let filter=format!("select='{selection}',thumbnail=300,scale='min(1280,iw)':-2,showinfo");
 let result=tokio::time::timeout(std::time::Duration::from_secs(180),
  tokio::process::Command::new(ffmpeg).kill_on_drop(true)
   .args(["-hide_banner","-loglevel","info","-nostdin","-y","-i",video,"-vf",&filter,
          "-frames:v","1","-q:v","2","-update","1"])
   .arg(&cover).output()).await.ok()?.ok()?;
 if !result.status.success()||!tokio::fs::metadata(&cover).await.is_ok_and(|m|m.len()>0){
  tracing::warn!("Native cover-frame extraction failed: {}",String::from_utf8_lossy(&result.stderr));
  return None;
 }
 let log=String::from_utf8_lossy(&result.stderr);
 let at=log.lines().filter_map(|line|{
  let marker="pts_time:";
  let start=line.find(marker)?+marker.len();
  let value=line[start..].split_whitespace().next()?.parse::<f64>().ok()?;
  value.is_finite().then_some(value)
 }).last().unwrap_or(0.0).clamp(0.0,limit);
 Some((cover.display().to_string(),at))
}

fn speech_captions_srt(words:&[crate::timing::Word],max_words:usize,total:f64)->String{
 let chunks=crate::timing::caption_chunks(words,max_words.clamp(1,12),24,Some(total));
 let mut out=String::new();let mut index=0usize;
 for chunk in chunks{
  let text=chunk.words.iter().map(|word|word.text.trim()).filter(|word|!word.is_empty()).collect::<Vec<_>>().join(" ");
  if text.is_empty()||chunk.end<=chunk.start{continue;}
  index+=1;out.push_str(&format!("{index}\n{} --> {}\n{}\n\n",srt_timestamp(chunk.start),srt_timestamp(chunk.end),text));
 }
 out
}

fn truncate_title_words(value:&str,limit:usize)->String{
 let text=value.trim();if text.chars().count()<=limit{return text.to_owned();}
 let cut=text.chars().take(limit).collect::<String>();
 cut.rfind(' ').map(|index|cut[..index].trim_end_matches(" ,.;:-").to_owned()).filter(|v|!v.is_empty()).unwrap_or(cut)
}
fn final_title(value:&str,vertical:bool)->String{
 let title=value.trim();
 if vertical&&title.chars().count()+8<=100{format!("{title} #shorts")}else{truncate_title_words(title,100)}
}
fn final_description(description:&str,hashtags:&[String],vertical:bool,credits:&[String],credit_footage:bool,extra:&[String])->String{
 let mut parts=Vec::<String>::new();let body=description.trim();if !body.is_empty(){parts.push(body.to_owned());}
 let tags=hashtags.iter().filter(|tag|vertical||!tag.eq_ignore_ascii_case("#shorts")).map(|v|v.trim()).filter(|v|!v.is_empty()).collect::<Vec<_>>();
 if !tags.is_empty(){parts.push(tags.join(" "));}
 if credit_footage{
  let mut names=credits.iter().map(|v|v.trim()).filter(|v|!v.is_empty()).map(str::to_owned).collect::<Vec<_>>();
  names.sort();names.dedup();if !names.is_empty(){parts.push(format!("Footage: {}",names.join(", ")));}
 }
 parts.extend(extra.iter().map(|v|v.trim()).filter(|v|!v.is_empty()).map(str::to_owned));
 parts.join("\n\n")
}

fn longform_chapter_description(description:&str,script:&ScriptDocument,total:f64)->String{
 let weights=script.scenes.iter().map(|scene|scene.duration.filter(|v|v.is_finite()&&*v>0.0).unwrap_or(total/script.scenes.len().max(1) as f64)).collect::<Vec<_>>();
 let sum=weights.iter().sum::<f64>().max(f64::EPSILON);
 let mut elapsed=0.0;let timeline=weights.iter().enumerate().map(|(index,weight)|{
  let start=elapsed;elapsed+=*weight*total/sum;
  crate::timing::SceneTiming{index,start,end:elapsed,part:0}
 }).collect::<Vec<_>>();
 longform_chapter_description_timed(description,script,total,&timeline)
}
fn longform_chapter_description_timed(description:&str,script:&ScriptDocument,total:f64,timeline:&[crate::timing::SceneTiming])->String{
 if !script.style.eq_ignore_ascii_case("longform")||total<180.0||timeline.len()<3{return description.to_owned();}
 let ratio=total/120.0;let floor=ratio.floor();let fraction=ratio-floor;
 let rounded=if fraction<0.5{floor}else if fraction>0.5{floor+1.0}else if (floor as u64)%2==0{floor}else{floor+1.0};
 let count=6usize.min(3usize.max(rounded as usize));
 let mut selected=vec![0usize];
 for slot in 1..count{
  let target_index=timeline.len()*slot/count;let target=timeline.get(target_index.min(timeline.len()-1)).map(|s|s.start).unwrap_or(total*slot as f64/count as f64);
  let previous=timeline[selected[selected.len()-1]].start;
  let candidate=timeline.iter().enumerate().filter(|(_,scene)|scene.start>=10.0&&scene.start-previous>=10.0&&total-scene.start>=10.0)
   .min_by(|(ia,a),(ib,b)|{let da=(a.start-target).abs();let db=(b.start-target).abs();da.total_cmp(&db).then_with(||ia.cmp(ib))}).map(|(index,_)|index);
  if let Some(index)=candidate{if !selected.contains(&index){selected.push(index);}}
 }
 selected.sort_unstable();
 const STOP:&[&str]=&["about","after","again","also","because","before","being","could","does","from","have","into","just","like","more","most","that","their","there","these","they","this","through","very","what","when","where","which","while","with","would","your","then","than","were","will"];
 let mut chapters=Vec::new();
 for (position,index) in selected.iter().enumerate(){
  let scene=&timeline[*index];
  let narration=script.scenes.get(scene.index).map(|s|s.narration.as_str()).unwrap_or("");
  let useful=narration.split_whitespace().map(|word|word.trim_matches(|c:char|",.:;!?—-()[]{}\"'".contains(c)))
   .filter(|word|word.chars().count()>2&&!STOP.contains(&word.to_ascii_lowercase().as_str())).take(5).collect::<Vec<_>>();
  let label=if useful.is_empty(){format!("Chapter {}",position+1)}else{useful.join(" ")}.chars().take(65).collect::<String>();
  let seconds=scene.start.floor().max(0.0) as u64;
  chapters.push(format!("{:02}:{:02} {label}",seconds/60,seconds%60));
 }
 if chapters.len()<3{return description.to_owned();}
 chapters[0]=format!("00:00 {}",chapters[0].split_once(' ').map(|(_,v)|v).unwrap_or("Chapter 1"));
 format!("{}{}Chapters\n{}",description.trim(),if description.trim().is_empty(){""}else{"\n\n"},chapters.join("\n"))
}

#[cfg(test)]
mod parity_regression_tests{
 use super::*;
 #[test]fn article_extraction_removes_script_and_navigation_blocks(){
  let html="<html><head><title>Useful article</title><script>alert('secret');</script></head><body><nav>site menu</nav><p>This article explains a useful scientific idea with enough readable words to form a meaningful video from the source.</p></body></html>";
  let text=clean_article_html(html);
  assert!(text.contains("Useful article"));
  assert!(!text.contains("alert"));
  assert!(!text.contains("site menu"));
 }
 #[test]fn longform_descriptions_receive_chapter_timestamps(){
  let script=ScriptDocument{style:"longform".into(),scenes:vec![
   crate::story::Scene{narration:"Opening context".into(),search_query:"Opening context".into(),duration:Some(30.0),..Default::default()},
   crate::story::Scene{narration:"The first discovery".into(),search_query:"The first discovery".into(),duration:Some(30.0),..Default::default()},
   crate::story::Scene{narration:"Why it matters".into(),search_query:"Why it matters".into(),duration:Some(30.0),..Default::default()},
   crate::story::Scene{narration:"The conclusion".into(),search_query:"The conclusion".into(),duration:Some(30.0),..Default::default()}
  ],..Default::default()};
  let text=longform_chapter_description("Video description",&script,240.0);
  assert!(text.contains("Chapters"));
  assert!(text.contains("00:00"));
  assert!(text.contains("01:00"));
  assert!(text.contains("02:00"));
 }
 #[test]fn short_videos_do_not_get_chapter_noise(){
  let script=ScriptDocument{style:"hybrid".into(),scenes:vec![crate::story::Scene{narration:"Opening".into(),..Default::default()}],..Default::default()};
  assert_eq!(longform_chapter_description("Description",&script,120.0),"Description");
 }
 #[test]fn final_title_matches_vertical_and_landscape_rules(){
  assert_eq!(final_title("A useful story",true),"A useful story #shorts");
  assert_eq!(final_title("A useful story #shorts",false),"A useful story #shorts");
  assert!(final_title(&"word ".repeat(30),true).chars().count()<=100);
 }
 #[test]fn final_description_adds_hashtags_credits_and_source_in_order(){
  let text=final_description("Description",&vec!["#one".into(),"#shorts".into()],false,&vec!["Pexels: creator".into(),"Commons: author".into()],true,&vec!["Source: https://example.com".into()]);
  assert!(text.starts_with("Description\n\n#one"));
  assert!(text.contains("Footage: Commons: author, Pexels: creator"));
  assert!(text.ends_with("Source: https://example.com"));
  assert!(!text.contains("#shorts"));
 }
}

fn supplied_script(body:&Value)->Option<Value>{
 body.get("script").filter(|value|!value.is_null()).cloned()
}

#[cfg(test)]
mod supplied_script_tests{
 use super::*;
 #[test]fn absent_or_null_script_means_generate_a_new_script(){
  assert!(supplied_script(&json!({"topic":"cats"})).is_none());
  assert!(supplied_script(&json!({"topic":"cats","script":null})).is_none());
 }
 #[test]fn provided_script_is_preserved(){
  let script=json!({"title":"Edited","scenes":[{"narration":"Hello"}]});
  assert_eq!(supplied_script(&json!({"script":script.clone()})),Some(script));
 }
}

fn clean_article_fragment(input:&str)->String{
 // Decode the common HTML entities before stripping tags: Atom's HTML
 // content is entity-escaped, unlike ordinary article-page markup.
 let decoded=input.replace("&nbsp;"," ").replace("&#160;"," ").replace("&lt;","<")
  .replace("&gt;",">").replace("&quot;","\\\"").replace("&apos;","'")
  .replace("&#39;","'").replace("&amp;","&");
 let plain=regex::Regex::new(r"(?is)<[^>]+>").map(|r|r.replace_all(&decoded," ").into_owned()).unwrap_or(decoded);
 plain.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn clean_article_html(input:&str)->String{
 // Mirror Python's article extractor: prefer OpenGraph/title metadata and retain
 // readable editorial blocks instead of flattening navigation and page chrome.
 let without_comments=regex::Regex::new(r"(?is)<!--.*?-->").map(|r|r.replace_all(input," ").into_owned()).unwrap_or_else(|_|input.to_owned());
 let without_chrome=regex::Regex::new(r"(?is)<(script|style|nav|footer|header|aside|form|noscript|svg|button)\b[^>]*>.*?</(script|style|nav|footer|header|aside|form|noscript|svg|button)\s*>")
  .map(|r|r.replace_all(&without_comments," ").into_owned()).unwrap_or(without_comments);
 let meta_title=regex::Regex::new(r#"(?is)<meta\b[^>]*(?:property|name)\s*=\s*["'](?:og:title|twitter:title)["'][^>]*content\s*=\s*["']([^"']+)["'][^>]*>"#)
  .ok().and_then(|r|r.captures(&without_chrome).and_then(|c|c.get(1).map(|m|clean_article_fragment(m.as_str()))))
  .filter(|s|!s.is_empty());
 let reverse_meta=regex::Regex::new(r#"(?is)<meta\b[^>]*content\s*=\s*["']([^"']+)["'][^>]*(?:property|name)\s*=\s*["'](?:og:title|twitter:title)["'][^>]*>"#)
  .ok().and_then(|r|r.captures(&without_chrome).and_then(|c|c.get(1).map(|m|clean_article_fragment(m.as_str()))))
  .filter(|s|!s.is_empty());
 let page_title=regex::Regex::new(r"(?is)<title\b[^>]*>(.*?)</title\s*>").ok()
  .and_then(|r|r.captures(&without_chrome).and_then(|c|c.get(1).map(|m|clean_article_fragment(m.as_str()))))
  .unwrap_or_default();
 let mut title=meta_title.or(reverse_meta).unwrap_or(page_title);
 if let Ok(suffix)=regex::Regex::new(r"\s+[|–—-]\s+.*$"){title=suffix.replace(&title,"").trim().to_owned();}
 let block_re=regex::Regex::new(r"(?is)<(p|h1|h2|h3|li|blockquote)\b[^>]*>(.*?)</(p|h1|h2|h3|li|blockquote)\s*>").unwrap();
 let mut blocks=Vec::<String>::new();
 for cap in block_re.captures_iter(&without_chrome){
  let tag=cap.get(1).map(|m|m.as_str().to_ascii_lowercase()).unwrap_or_default();
  let text=clean_article_fragment(cap.get(2).map(|m|m.as_str()).unwrap_or(""));
  if (text.chars().count()>30||tag.starts_with('h'))&&!blocks.iter().any(|v|v==&text){blocks.push(text);}
 }
 let body=if blocks.is_empty(){
  let no_head=regex::Regex::new(r"(?is)<head\b[^>]*>.*?</head\s*>").map(|r|r.replace_all(&without_chrome," ").into_owned()).unwrap_or(without_chrome);
  clean_article_fragment(&no_head)
 }else{blocks.join("\n")};
 let body=body.chars().take(12000).collect::<String>();
 if title.trim().is_empty(){body}else{format!("Article title: {}\n\nArticle content: {}",title.trim(),body)}
}

fn parse_reddit_atom(xml:&str,url:&str)->anyhow::Result<String>{
 let entry=regex::Regex::new(r"(?is)<(?:[\w.-]+:)?entry\b[^>]*>(.*?)</(?:[\w.-]+:)?entry\s*>")?
  .captures(xml).and_then(|c|c.get(1).map(|m|m.as_str().to_owned()))
  .ok_or_else(||anyhow::anyhow!("Reddit returned no post entry"))?;
 let field=|name:&str|->String{
  regex::Regex::new(&format!(r"(?is)<(?:[\w.-]+:)?{name}\b[^>]*>(.*?)</(?:[\w.-]+:)?{name}\s*>")).ok()
   .and_then(|r|r.captures(&entry).and_then(|c|c.get(1).map(|m|m.as_str().to_owned())))
   .map(|v|clean_article_fragment(&v)).unwrap_or_default()
 };
 let title=field("title");
 let mut body=field("content");
 if let Ok(author)=regex::Regex::new(r"(?is)\s*submitted by\s+/u/\S+.*$"){body=author.replace(&body,"").trim().to_owned();}
 anyhow::ensure!(!title.is_empty(),"Could not read the Reddit post title");
 Ok(format!("Create a video in the Reddit story format based on this post. Preserve its details and do not invent claims.\nSource URL: {url}\n\n{title}\n\n{body}").chars().take(7000).collect())
}

async fn fetch_article_prompt(url:&str)->anyhow::Result<String>{
 let parsed=reqwest::Url::parse(url).context("article URL is invalid")?;
 anyhow::ensure!(matches!(parsed.scheme(),"http"|"https"),"article URL must use HTTP or HTTPS");
 let host=parsed.host_str().context("article URL has no host")?.to_ascii_lowercase();
 anyhow::ensure!(host!="localhost"&&!host.ends_with(".local"),"local network URLs are not accepted");
 if let Ok(ip)=host.parse::<std::net::IpAddr>(){
  let blocked=match ip{std::net::IpAddr::V4(v)=>v.is_private()||v.is_loopback()||v.is_link_local()||v.is_unspecified()||v.is_broadcast(),
   std::net::IpAddr::V6(v)=>v.is_loopback()||v.is_unspecified()||v.is_multicast()||v.to_string().starts_with("fc")||v.to_string().starts_with("fd")||v.to_string().starts_with("fe80")};
  anyhow::ensure!(!blocked,"local network URLs are not accepted");
 }
 let client=reqwest::Client::builder().timeout(std::time::Duration::from_secs(30)).connect_timeout(std::time::Duration::from_secs(10)).user_agent("PurffleRustEngine/0.1 article-reader").build()?;
 // Reddit's public HTML is a JavaScript shell; its per-post Atom feed is the
 // supported anonymous source, matching the Python implementation.
 if (host=="reddit.com"||host.ends_with(".reddit.com"))&&regex::Regex::new(r"(?i)/r/[^/]+/comments/[^/]+").unwrap().is_match(parsed.path()){
  let rss_url=format!("{}/.rss",url.trim_end_matches('/'));
  let response=client.get(&rss_url).send().await?;
  if response.status()==reqwest::StatusCode::TOO_MANY_REQUESTS{anyhow::bail!("Reddit is rate-limiting anonymous requests. Try again later or use --from-file with the post text.");}
  let response=response.error_for_status()?;
  if let Some(size)=response.content_length(){anyhow::ensure!(size<=1024*1024,"Reddit post feed exceeds the 1 MB limit");}
  let xml=response.text().await?;
  anyhow::ensure!(xml.len()<=1024*1024,"Reddit post feed exceeds the 1 MB limit");
  return parse_reddit_atom(&xml,url);

 }
 let response=client.get(parsed).header("Accept","text/html,application/xhtml+xml").send().await?.error_for_status()?;
 if let Some(size)=response.content_length(){anyhow::ensure!(size<=5*1024*1024,"article page exceeds the 5 MB extraction limit");}
 let bytes=response.bytes().await?;anyhow::ensure!(bytes.len()<=5*1024*1024,"article page exceeds the 5 MB extraction limit");
 let html=String::from_utf8_lossy(&bytes);
 let text=clean_article_html(&html);
 anyhow::ensure!(text.split_whitespace().count()>=20,"could not extract enough readable article text from this URL");
 Ok(format!("Create a video based on this source page. Use its factual content, do not invent claims, and make the result engaging.\nSource URL: {url}\n\n{text}"))
}

async fn enqueue_make(State(state):State<AppState>,Json(mut body):Json<Value>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 let url=body.get("url").and_then(Value::as_str).unwrap_or("").trim();
 let mut topic=body.get("topic").or_else(||body.get("prompt")).and_then(Value::as_str).or_else(||body.pointer("/script/title").and_then(Value::as_str)).or_else(||body.pointer("/script/topic").and_then(Value::as_str)).unwrap_or("").trim().to_owned();
 let source_file=body.get("from_file").and_then(Value::as_str).unwrap_or("").trim();
 if topic.is_empty()&&!source_file.is_empty(){
  let path=Path::new(source_file);
  let raw=tokio::fs::read_to_string(path).await.map_err(|e|(StatusCode::BAD_REQUEST,Json(json!({"error":format!("Could not read source file: {e}")}))))?;
  if raw.len()>200_000{return Err((StatusCode::BAD_REQUEST,Json(json!({"error":"Source document exceeds the 200 KB extraction limit"}))));}
  let (title,content)=if matches!(path.extension().and_then(|v|v.to_str()).unwrap_or("").to_ascii_lowercase().as_str(),"html"|"htm"){
   let clean=clean_article_html(&raw);let title=regex::Regex::new(r"(?is)Article title:\s*(.*?)\s*Article content:").ok().and_then(|r|r.captures(&clean).and_then(|c|c.get(1).map(|m|m.as_str().to_owned()))).unwrap_or_default();(title,clean)
  }else{
   let title=raw.lines().find(|l|!l.trim().is_empty()).unwrap_or("").trim_start_matches('#').trim().chars().take(90).collect::<String>();(title,raw)
  };
  if content.trim().chars().count()<40{return Err((StatusCode::BAD_REQUEST,Json(json!({"error":"Source document needs at least 40 characters of readable text"}))));}
  topic=format!("Create a video based on this user-provided document. Preserve its facts and do not invent claims. Document title: {}\n\nDocument content: {}",if title.is_empty(){path.file_stem().and_then(|v|v.to_str()).unwrap_or("Source document")}else{title.as_str()},content.chars().take(12000).collect::<String>());
 }
 if topic.is_empty()&&!url.is_empty(){topic=fetch_article_prompt(url).await.map_err(|e|(StatusCode::BAD_REQUEST,Json(json!({"error":format!("Could not read source URL: {e:#}")}))))?;}
 if topic.is_empty(){
  let source=body.get("source").and_then(Value::as_str).unwrap_or("");
  if source.eq_ignore_ascii_case("queue"){
   let queued=state.history.take_next_idea().map_err(|e|(StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))))?;
   if let Some(idea)=queued{
    topic=idea.subject.clone();body["_idea_id"]=json!(idea.id);
    if body.get("style").and_then(Value::as_str).unwrap_or("auto")=="auto"{body["style"]=json!(idea.style);}
    body["_topic_source"]=json!("queue");
   }
  }
  if topic.is_empty(){
   let mut topic_config=(*state.config).clone();
   let requested_niches=body.get("niches").and_then(Value::as_array).map(|items|items.iter().filter_map(Value::as_str).map(str::trim).filter(|v|!v.is_empty()).take(30).map(str::to_owned).collect::<Vec<_>>()).unwrap_or_default();
   let requested_niches=if requested_niches.is_empty(){body.get("niche").and_then(Value::as_str).map(str::trim).filter(|v|!v.is_empty()).map(|v|vec![v.to_owned()]).unwrap_or_default()}else{requested_niches};
   if !requested_niches.is_empty(){topic_config.settings.insert("NICHES".into(),json!(requested_niches));}
   let pick=crate::topic::pick_from(&topic_config,&state.history,body.get("source").and_then(Value::as_str)).await;
   topic=pick.subject;
   body["_topic_source"]=json!(pick.source);
   if !pick.context.is_empty(){body["_topic_context"]=json!(pick.context);}
   if !pick.keywords.is_empty(){body["_topic_keywords"]=json!(pick.keywords);}
 if !pick.key.is_empty(){body["_topic_key"]=json!(pick.key);}
   if !pick.key.is_empty(){body["_topic_key"]=json!(pick.key);}
  }
 }
 if topic.is_empty(){return Err((StatusCode::BAD_REQUEST,Json(json!({"error":"No topic was available. Add a niche or a topic to the queue."}))));}
 if state.config.boolean("LEARN_FROM_STATS"){
  let learning=crate::learning::read(&state.history).get("prompt_notes").and_then(Value::as_str).unwrap_or("").to_owned();
  if !learning.is_empty(){topic.push_str("\n\nCreator channel evidence (use as weak guidance, never copy a title or claim causation): ");topic.push_str(&learning.chars().take(6500).collect::<String>());}
 }
 if let Some(brief)=body.get("creative_brief").and_then(Value::as_str).filter(|v|!v.trim().is_empty()){
  topic.push_str("\n\nCreator's creative direction (follow this while preserving factual accuracy): ");
  topic.push_str(&brief.chars().take(1200).collect::<String>());
 }
 if let Some(context)=body.get("_topic_context").and_then(Value::as_str).filter(|v|!v.trim().is_empty()){
  topic.push_str("\n\nSource context (use accurately; do not fabricate details): ");
  topic.push_str(&context.chars().take(3000).collect::<String>());
 }
 if let Some(keywords)=body.get("_topic_keywords").and_then(Value::as_array){
  let list=keywords.iter().filter_map(Value::as_str).take(8).collect::<Vec<_>>();
  if !list.is_empty(){topic.push_str("\n\nReal YouTube search phrases (use only if relevant): ");topic.push_str(&list.join("; "));}
 }
 if body.get("mature_tone").and_then(Value::as_bool).unwrap_or(false)||state.config.boolean("MATURE_TONE"){
  topic.push_str("\n\nCreator enabled Dark & Mature Themes. Mature storytelling is allowed, but keep it fictional or factual as appropriate, avoid graphic exploitation, and mark this video private-only. Never enable publishing.");
 }
 let mut style=body.get("style").and_then(Value::as_str).unwrap_or(state.config.string("SCRIPT_STYLE").unwrap_or("auto")).to_owned();
 let language=body.get("language").and_then(Value::as_str).unwrap_or(state.config.string("LANGUAGE").unwrap_or("en")).to_owned();
 // Port Python pipeline's Auto Creator editorial-style selection. Preserve source intent,
 // and avoid either of the last two formats when choosing from the weighted style pool.
 if style.trim().is_empty()||style.eq_ignore_ascii_case("auto"){
  let source=body.get("_topic_source").and_then(Value::as_str).unwrap_or("");
  style=match source{
   "trending"=>"news".into(),
   "wikipedia"|"reddit"|"rss"=>"story".into(),
   "url"|"document"=>"".into(),
   _=>{
    let recent=state.history.recent(4).unwrap_or_default();
    let excluded=recent.iter().take(2).filter_map(|r|r.get("style").and_then(Value::as_str).map(str::to_owned)).collect::<std::collections::HashSet<String>>();
    let pool=["story","story","reddit","reddit","gaming","gaming","mystery","mystery","comedy","comedy","adventure","adventure","whatif","quiz","explainer","facts","listicle","myth","motivational"];
    let candidates=pool.iter().filter(|s|!excluded.contains(**s)).copied().collect::<Vec<_>>();
    let candidates=if candidates.is_empty(){pool.to_vec()}else{candidates};
    let seed=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos() as usize;
    candidates.get(seed%candidates.len()).copied().unwrap_or("story").to_owned()
   }
  };
 }
 if style.is_empty(){style="hybrid".into();}
 let mcp_duration=body.get("_mcp_explicit_upload").and_then(Value::as_bool).unwrap_or(false);
 let requested_seconds=body.get("duration").and_then(Value::as_u64).or_else(||body.get("duration").and_then(Value::as_str).and_then(|v|v.parse::<u64>().ok()));
 let configured_seconds=state.config.number("TARGET_SECONDS").map(|v|v as u64).unwrap_or(60);
 let seconds=match requested_seconds{Some(value) if mcp_duration=>value.clamp(10,170),Some(value)=>value.clamp(15,900),None=>configured_seconds.clamp(if mcp_duration{10}else{15},900)} as u32;
 let kind=if body.get("draft_only").and_then(Value::as_bool).unwrap_or(false){"draft"}else{"make"};
 let (id,token)=state.jobs.create_with_input(kind,&topic,body.clone());
 let jobs=state.jobs.clone();let slots=state.jobs.clone();let engine=state.generation.clone();let speech=state.speech.clone();let history=state.history.clone();let config=state.config.clone();let upload_state=state.clone();
 tokio::spawn(async move{
   let mut idea_lease=IdeaLease::new(history.clone(),body.get("_idea_id").and_then(Value::as_i64));
   let permit=tokio::select!{
   _=token.cancelled()=>{jobs.fail(id,"Cancelled".into());return;},
   p=slots.acquire()=>p,
  };
  let Some(_permit)=permit else{jobs.fail(id,"Job queue is shutting down".into());return;};
   jobs.update(id,"running",5,"writing_script","Writing the script");
   if token.is_cancelled(){jobs.fail(id,"Cancelled".into());return;}
   let avoid_media_ids=history.used_media().unwrap_or_default().into_iter().collect::<Vec<_>>();
   let offline_demo=body.get("offline_demo").and_then(Value::as_bool).unwrap_or(false);
   let background_raw=body.get("background_video").and_then(Value::as_str).filter(|v|!v.trim().is_empty()).or_else(||config.string("BACKGROUND_VIDEO").filter(|v|!v.trim().is_empty()));
   let background_layout=body.get("background_layout").and_then(Value::as_str).or_else(||config.string("BACKGROUND_LAYOUT")).unwrap_or("full");
   let full_background=background_layout.eq_ignore_ascii_case("full")&&background_raw.is_some_and(has_background_source);
   let mut visual_sources=body.get("visual_sources").and_then(Value::as_array).map(|v|v.iter().filter_map(Value::as_str).map(str::to_owned).collect::<Vec<_>>()).filter(|v|!v.is_empty()).unwrap_or_else(||config.list("VISUAL_SOURCES"));
   for source in &mut visual_sources{*source=match source.to_ascii_lowercase().as_str(){"openai-images"|"dalle"|"gpt-image"|"ai"=>"openai",other=>other}.to_owned();}
   let visual_mode=body.get("visual_mode").and_then(Value::as_str).unwrap_or("match");
   let priorities:&[&str]=match visual_mode{
    "ai"=>&["pollinations","openai","cloudflare","pexels","pixabay","commons","local"],
    "local"=>&["local","pexels","pixabay","commons","pollinations","openai","cloudflare"],
    "mixed"=>&["pexels","pixabay","commons","pollinations","openai","cloudflare","local"],
    _=>&["pexels","pixabay","commons","local","pollinations","openai","cloudflare"]
   };
   visual_sources.sort_by_key(|source|priorities.iter().position(|v|*v==source).unwrap_or(usize::MAX));
   // Match Python's stage order: prepare/review the script, synthesize and measure voice,
   // then spend time/API calls generating visuals only after runtime correction is complete.
   let request=GenerateRequest{prompt:topic.clone(),style:style.clone(),language:language.clone(),target_seconds:Some(seconds),generate_visuals:false,avoid_media_ids:avoid_media_ids.clone(),offline_demo,skip_review:body.get("no_review").and_then(Value::as_bool).unwrap_or(false),
    provider_override:body.get("provider").and_then(Value::as_str).map(str::to_owned),model_override:body.get("model").and_then(Value::as_str).map(str::to_owned),
    visual_sources};
   let generated_script=supplied_script(&body).is_none();
   let supplied=supplied_script(&body);
   let visual_sources=request.visual_sources.clone();
   let offline_mode=offline_demo||config.boolean("OFFLINE");
   let work=async{
    if let Some(value)=supplied{
     let script:ScriptDocument=serde_json::from_value(value).map_err(|e|anyhow::anyhow!("Edited script is invalid: {e}"))?;
     engine.prepare_project_with_options(script,false,&avoid_media_ids,&visual_sources,offline_mode).await
    }else{engine.generate(request).await}
   };
   let generated=tokio::select!{_ = token.cancelled()=>{jobs.fail(id,"Cancelled".into());return;},result=work=>result};
   match generated {
    Ok(mut project)=>{
      if token.is_cancelled(){jobs.fail(id,"Cancelled".into());return;}
      if kind=="draft"{
        project.script.extra.remove("_rust_prepared");
        project.script.extra.remove("_rust_director_applied");
        project.script.extra.remove("_rust_director_plan");
        let _=project.script.save_atomic(Path::new(&project.script_path));
        jobs.finish(id,json!({"script":project.script,"script_path":project.script_path,"warnings":project.warnings}));
        return;
      }
      jobs.update(id,"running",42,"voice","Generating narration");
      let audio_dir=Path::new(config.string("OUTPUT_DIR").unwrap_or("output_videos")).join("audio");
      let has_speaker_turns=project.script.scenes.iter().any(|scene|!scene.dialogue.trim().is_empty());
      let offline_mode=body.get("offline_demo").and_then(Value::as_bool).unwrap_or(false)||config.boolean("OFFLINE");
      let tts_override=if offline_mode{Some("silent")}else{body.get("tts").and_then(Value::as_str)};
      let audio_result=tokio::select!{
       _ = token.cancelled()=>{jobs.fail(id,"Cancelled".into());return;},
       result=async {
        if has_speaker_turns {
         speech.synthesize_script_with_options(&project.script,&audio_dir.join(format!("job-{id}")),
          tts_override,body.get("voice").and_then(Value::as_str),body.get("voice_b").and_then(Value::as_str)).await
        } else {
         let narration=project.script.narration_text();
         let voice=body.get("voice").and_then(Value::as_str).unwrap_or("").to_owned();
         let engine_name=tts_override.unwrap_or("").to_owned();
         let audio_request=SpeechRequest{text:narration,language:language.clone(),voice,engine:engine_name,filename:format!("job-{id}")};
         speech.synthesize_with_fallback(audio_request,&audio_dir,Some(config.string("TTS_VOICE_B").unwrap_or(""))).await
        }
       }=>result
      };
      let mut audio=match audio_result{
       Ok(a)=>a,Err(e)=>{jobs.fail(id,format!("Narration failed: {e:#}"));return;}
      };
      let trim_dir=audio_dir.join(format!("job-{id}-trim"));
      crate::audio::trim_trailing_voice_silence(&mut audio,&trim_dir).await;
      if token.is_cancelled(){jobs.fail(id,"Cancelled".into());return;}
      let runtime_end_cta=body.get("end_cta").and_then(Value::as_str).or_else(||config.string("END_CTA")).unwrap_or("");
      let runtime_end_pad=if runtime_end_cta.trim().is_empty(){0.6}else{1.8};
      if generated_script&&!offline_mode{
       let target=seconds.max(1) as f64;
       let max_corrections=if project.script.style=="longform"{4}else{1};
       let tolerance=if project.script.style=="longform"{(target*0.15).max(15.0)}else{(target*0.15).max(7.0)};
       for attempt in 0..max_corrections{
        let current_total=audio.duration+runtime_end_pad;
        if (current_total-target).abs()<=tolerance{break;}
        jobs.update(id,"running",54,"runtime_correction",&format!("Adjusting script to measured voice duration ({}/{max_corrections})",attempt+1));
        let candidate=match engine.fit_measured_runtime(&project.script,seconds,audio.duration,body.get("provider").and_then(Value::as_str),body.get("model").and_then(Value::as_str)).await{
         Ok(value)=>value,
         Err(error)=>{tracing::warn!("Measured runtime correction skipped; keeping current narration: {error:#}");break;}
        };
        let correction_dir=audio_dir.join(format!("job-{id}-runtime-{}",attempt+1));
        let corrected=tokio::select!{
         _=token.cancelled()=>{jobs.fail(id,"Cancelled".into());return;},
         result=async{
          if has_speaker_turns{
           speech.synthesize_script_with_options(&candidate,&correction_dir,tts_override,body.get("voice").and_then(Value::as_str),body.get("voice_b").and_then(Value::as_str)).await
          }else{
           let request=SpeechRequest{text:candidate.narration_text(),language:candidate.language.clone(),voice:body.get("voice").and_then(Value::as_str).unwrap_or("").to_owned(),engine:tts_override.unwrap_or("").to_owned(),filename:format!("job-{id}-runtime-{}",attempt+1)};
           speech.synthesize_with_fallback(request,&audio_dir,Some(config.string("TTS_VOICE_B").unwrap_or(""))).await
          }
         }=>result
        };
        let mut corrected=match corrected{
         Ok(value)=>value,
         Err(error)=>{tracing::warn!("Replacement narration failed; retaining previous usable script and voice: {error:#}");break;}
        };
        crate::audio::trim_trailing_voice_silence(&mut corrected,&correction_dir).await;
        let corrected_total=corrected.duration+runtime_end_pad;
        if (corrected_total-target).abs()>(current_total-target).abs()&&(corrected_total-target).abs()>tolerance{
         tracing::info!("Runtime correction did not improve measured duration; retaining previous script and voice");break;
        }
        project.script=candidate;
        audio=corrected;
        if let Ok(bytes)=serde_json::to_vec_pretty(&project.script){let _=tokio::fs::write(Path::new(&project.script_path),bytes).await;}
        tracing::info!("Measured runtime correction {}: {:.1}s for {:.0}s target",attempt+1,audio.duration+0.6,target);
       }
      }
      // Match Python's final runtime gate. A generated long-form script outside
      // ±15% is rejected instead of silently publishing a materially wrong length.
      // Shorts keep their complete story and only report unusual duration variance.
      if generated_script&&!offline_mode{
       let target=seconds.max(1) as f64;
       let measured=audio.duration+runtime_end_pad;
       if project.script.style.eq_ignore_ascii_case("longform"){
        let lower=target*0.85;let upper=target*1.15;
        if measured<lower||measured>upper{
         jobs.fail(id,format!("Long-form narration runtime is {measured:.1}s, outside the allowed {lower:.0}–{upper:.0}s range for the requested {target:.0}s. The video was not rendered; regenerate or edit the narration."));
         return;
        }
       }else{
        let allowed=(target*0.15).max(7.0);
        if (measured-target).abs()>allowed{
         tracing::warn!("Keeping complete Short: measured voice runtime is {:.1}s, {:.1}s from the {:.0}s target (allowed ±{:.0}s)",measured,(measured-target).abs(),target,allowed);
        }
       }
      }
      jobs.update(id,"running",58,"footage","Selecting and generating scene visuals");
      let need_visuals=kind=="make"&&!full_background;
      if need_visuals{
       let prior_warnings=project.warnings.clone();
       project=match engine.prepare_project_with_options(project.script.clone(),true,&avoid_media_ids,&visual_sources,offline_mode).await{
        Ok(mut prepared)=>{prepared.warnings.splice(0..0,prior_warnings);prepared},
        Err(error)=>{jobs.fail(id,format!("Visual preparation failed after narration was ready: {error:#}"));return;}
       };
      }else{
       project.script.extra.remove("_rust_prepared");
       project.script.extra.remove("_rust_director_applied");
       project.script.extra.remove("_rust_director_plan");
       let _=project.script.save_atomic(Path::new(&project.script_path));
      }
      jobs.update(id,"running",68,"rendering","Rendering scenes and audio");
      let mut scenes=Vec::new();
      let mut visual_quality_matches=Vec::<bool>::new();
      let shot_plan=director::direct(&project.script);
      // Derive visual timing from the measured spoken-word track, not from
      // the script's estimated scene durations. Split long scenes at word/pause
      // boundaries just like the Python production pipeline.
      let scene_texts=project.script.scenes.iter().map(|scene|format!("{} {}",scene.narration,scene.dialogue)).collect::<Vec<_>>();
      let target_scene_total=audio.duration+runtime_end_pad;
      let chat_style=project.script.style.eq_ignore_ascii_case("chat");
      let timeline=crate::timing::scene_timeline(&scene_texts,&audio.words,target_scene_total,&language,None,if chat_style{4.5}else{1.2});
      let shots=crate::timing::split_shots(&timeline,&audio.words,if chat_style{0.0}else{config.number("MAX_SHOT_SECONDS").unwrap_or(3.5)},1.6);
      let effect_plan=crate::effects::choose_effects_with_media(&project.script,&shots,project.visuals.len());
      let fantasy_style=project.script.style.eq_ignore_ascii_case("fantasy");
      for (shot_index,shot) in shots.iter().enumerate(){
       let scene_query=project.script.scenes.get(shot.index).map(|scene|scene.search_query.as_str()).unwrap_or("");
       let exact=project.visuals.iter().find(|asset|asset.scene==shot.index+1&&asset.part==shot.part&&crate::generation::visual_asset_usable(asset)).cloned();
       let base=project.visuals.iter().find(|asset|asset.scene==shot.index+1&&asset.part==0&&crate::generation::visual_asset_usable(asset)).cloned();
       let adaptive=project.visuals.iter().filter(|asset|asset.scene==shot.index+1&&asset.part!=shot.part&&crate::generation::visual_asset_usable(asset))
        .map(|asset|(crate::generation::visual_asset_relevance(asset,scene_query),asset.part.abs_diff(shot.part),asset))
        .filter(|(score,distance,_)|*score>=0.58&&(*distance!=1||*score>=0.76))
        .max_by(|a,b|a.0.total_cmp(&b.0)).map(|(_,_,asset)|asset.clone());
       let asset=exact.or(base).or(adaptive);
       // Never repeat an offline generated placeholder across split shots. Reuse only
       // a real same-scene asset, and require a strong match for non-base candidates.
       let (asset_path,is_image,visual_match)=if let Some(asset)=asset{
        (asset.path.clone(),asset.is_image,crate::generation::visual_asset_usable(&asset))
       }else{
        let scene=project.script.scenes.get(shot.index);
        let prompt=scene.map(|v|if !v.visual_prompt.trim().is_empty(){v.visual_prompt.as_str()}else{v.search_query.as_str()})
         .filter(|v|!v.trim().is_empty()).unwrap_or(project.script.topic.as_str());
        let fallback_prompt=format!("Production fallback for scene {} shot {}: {}. Distinct, restrained abstract background; do not imply factual imagery.",shot.index+1,shot.part+1,prompt);
        match engine.generate_recovery_visual(&fallback_prompt,shot.index+1+shot.part*1000).await{
         Ok(mut value)=>{
          value.scene=shot.index+1;value.part=shot.part;
          project.warnings.push(format!("Scene {} shot {} used a recovered stock/AI/library visual because its selected media was unavailable.",shot.index+1,shot.part+1));
          let path=value.path.clone();let is_image=value.is_image;let visual_match=crate::generation::visual_asset_usable(&value);
          project.visuals.push(value);(path,is_image,visual_match)
         }
         Err(error)=>{jobs.fail(id,format!("Scene {} shot {} has no usable visual and fallback generation failed: {error:#}",shot.index+1,shot.part+1));return;}
        }
       };
       visual_quality_matches.push(visual_match);
       let mut camera=shot_plan.get(shot.index).and_then(|v|v.get("camera")).and_then(Value::as_str).unwrap_or("push_in").to_owned();
       if fantasy_style||shot.part>0{
        camera=["push_in","pan_left","pull_out","pan_right","tilt_up","tilt_down"][(shot.index+shot.part)%6].to_owned();
       }
       let effect=effect_plan.get(shot_index).map(|v|v.id.clone()).unwrap_or_default();
       scenes.push(RenderScene{path:asset_path,duration:(shot.end-shot.start).max(0.1),is_image,effect,camera,join_previous:shot_index>0&&shots.get(shot_index-1).is_some_and(|previous|previous.index==shot.index)});
      }
      if scenes.is_empty()&&!full_background{jobs.fail(id,"No scene visuals were generated; configure Cloudflare image credentials or add a visual source.".into());return;}
      let resolution=body.get("resolution").and_then(Value::as_str).or_else(||config.string("RESOLUTION")).unwrap_or("1080x1920");
      let quality=body.get("resolution_quality").and_then(Value::as_str).unwrap_or("1080p");
      let aspect=body.get("aspect").and_then(Value::as_str).or_else(||config.string("ASPECT"));
      let (w,h)=crate::config::export_resolution(aspect,resolution,quality);
      let output_root=Path::new(config.string("OUTPUT_DIR").unwrap_or("output_videos"));
      let out_dir=output_root.join(id.to_string());
      let _=tokio::fs::create_dir_all(&out_dir).await;
      let output=out_dir.join("video.mp4");
      let subtitle_path=out_dir.join("captions.ass");
      let subtitle_fonts_dir=ensure_caption_fonts(&config,&language).await;
      let emphasis_words=script_emphasis_keys(&project.script);
      let subtitle_text=captions_ass(&audio.words,&config,h,body.get("caption_style").and_then(Value::as_str),body.get("caption_position").and_then(Value::as_str),&language,&emphasis_words);
      let captions_path=out_dir.join("captions.srt");
      let srt_text=speech_captions_srt(&audio.words,config.number("CAPTION_MAX_WORDS").unwrap_or(4.0) as usize,target_scene_total);
      let _=tokio::fs::write(&captions_path,srt_text).await;
      let subtitles=if !subtitle_text.trim().is_empty()&&tokio::fs::write(&subtitle_path,subtitle_text).await.is_ok(){Some(subtitle_path.display().to_string())}else{None};
      let music_path=if body.get("music").and_then(Value::as_bool).unwrap_or(true){
       let music_dir=Path::new(config.string("MUSIC_DIR").unwrap_or("music"));
       let mut tracks=std::fs::read_dir(music_dir).ok().into_iter().flatten().filter_map(std::result::Result::ok).map(|e|e.path())
        .filter(|p|p.extension().and_then(|x|x.to_str()).is_some_and(|x|["mp3","wav","m4a","aac","ogg"].contains(&x.to_ascii_lowercase().as_str()))).collect::<Vec<_>>();
       if tracks.is_empty(){None}else{
        let seed=chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default().unsigned_abs() as usize;
        Some(tracks.swap_remove(seed%tracks.len()))
       }
      }else{None};
      let sfx_timeline=crate::timing::scene_timeline(&scene_texts,&audio.words,target_scene_total,&language,None,0.0);
      let scene_starts=sfx_timeline.iter().map(|scene|scene.start).collect::<Vec<_>>();
      let cursor=target_scene_total;
      let sfx_file=out_dir.join("sound-design.wav");
      let sound_effects=body.get("sound_effects").and_then(Value::as_bool).unwrap_or(config.boolean("SOUND_EFFECTS"));
      let chat_timeline=project.script.style.eq_ignore_ascii_case("chat")||body.get("style").and_then(Value::as_str).is_some_and(|v|v.eq_ignore_ascii_case("chat"));
      let director_sounds=shot_plan.iter().map(|beat|beat["sound"].as_str().unwrap_or("none").to_owned()).collect::<Vec<_>>();
      let sfx_path=crate::sfx::build_with_director(&scene_starts,&director_sounds,cursor,&sfx_file,sound_effects,config.number("SFX_VOLUME").unwrap_or(0.75),chat_timeline).await.ok().flatten();
      let mut overlays:Vec<RenderOverlay>=serde_json::from_value(project.script.extra.get("overlays").cloned().unwrap_or(json!([]))).unwrap_or_default();
      let no_emoji=body.get("no_emoji").and_then(Value::as_bool).unwrap_or(false);
      let caption_emoji_enabled=body.get("emoji").and_then(Value::as_bool).unwrap_or(config.boolean("CAPTION_EMOJI"));
      if no_emoji{overlays.retain(|overlay|overlay.kind!="emoji");}
      else if caption_emoji_enabled{
       for timing in &sfx_timeline{
        let Some(scene)=project.script.scenes.get(timing.index)else{continue;};
        let text=format!("{} {}",scene.narration,scene.dialogue);
        let chosen_emoji=if !scene.emoji.trim().is_empty(){Some(scene.emoji.trim().to_owned())}else{caption_emoji(&text).map(str::to_owned)};
        if let Some(emoji)=chosen_emoji{
         let at=timing.start+0.35;
         if !overlays.iter().any(|v|v.kind=="emoji"&&(v.start-at).abs()<1.0){
          let emoji_image=cached_twemoji(&config,&emoji).await;
          overlays.push(RenderOverlay{kind:"emoji".into(),text:emoji,secondary:String::new(),body:String::new(),start:at,duration:1.25,position:"center".into(),accent:"#172033".into(),animation:"pop".into(),messages:Vec::new(),message_speakers:Vec::new(),message_times:Vec::new(),emoji_image});
         }
        }
        if overlays.iter().filter(|v|v.kind=="emoji").count()>=8{break;}
       }
      }
      // Chat-format scripts become an animated conversation timeline.
      let chat_style=project.script.style.eq_ignore_ascii_case("chat")
       || body.get("style").and_then(Value::as_str).is_some_and(|v|v.eq_ignore_ascii_case("chat"));
      if chat_style&&!overlays.iter().any(|v|v.kind=="chat"){
       let mut messages=Vec::new();let mut message_speakers=Vec::new();let mut message_times=Vec::new();
       for timing in &sfx_timeline{
        let Some(scene)=project.script.scenes.get(timing.index)else{continue;};
        let value=if !scene.dialogue.trim().is_empty(){scene.dialogue.trim()}else{scene.narration.trim()};
        if !value.is_empty(){messages.push(value.to_owned());message_speakers.push(scene.speaker.clone());message_times.push(timing.start);}
       }
       if !messages.is_empty(){
        overlays.push(RenderOverlay{kind:"chat".into(),text:messages[0].clone(),secondary:"Conversation".into(),
         body:String::new(),start:0.0,duration:cursor.max(1.0),position:"center".into(),
         accent:"#5268D8".into(),animation:"slide_left".into(),messages,message_speakers,message_times,emoji_image:None});
       }
      }
      if let Some(cta)=config.string("END_CTA").filter(|v|!v.trim().is_empty()){
       let total=scenes.iter().map(|scene|scene.duration).sum::<f64>();
       overlays.push(RenderOverlay{kind:"callout".into(),text:cta.to_owned(),secondary:String::new(),body:String::new(),
        start:(total-2.2).max(0.0),duration:2.0,position:"bottom".into(),accent:"#172033".into(),animation:"pop".into(),messages:Vec::new(),message_speakers:Vec::new(),message_times:Vec::new(),emoji_image:None});
      }
      let request=RenderRequest{scenes,audio_path:audio.audio_path,output_path:output.display().to_string(),total_duration:Some(target_scene_total),width:w,height:h,
       fps:body.get("fps").and_then(Value::as_u64).map(|v|v.clamp(12,60) as u32).unwrap_or(config.number("FPS").unwrap_or(30.0) as u32),
       crf:body.get("crf").and_then(Value::as_u64).map(|v|v.clamp(0,35) as u32).unwrap_or(config.number("CRF").unwrap_or(21.0) as u32),
       subtitles,subtitle_fonts_dir:subtitle_fonts_dir.clone(),music_path:music_path.map(|p|p.display().to_string()),music_volume:body.get("music_volume").and_then(Value::as_f64).map(|v|v.clamp(0.0,1.5) as f32).unwrap_or(config.number("MUSIC_VOLUME").unwrap_or(0.12) as f32),
       sfx_path,sfx_volume:body.get("sfx_volume").and_then(Value::as_f64).map(|v|v.clamp(0.0,2.0) as f32).unwrap_or(config.number("SFX_VOLUME").unwrap_or(0.65) as f32),overlay_text:None,overlay_start:0.0,overlay_duration:0.0,overlay_position:"center".into(),
       language:language.clone(),caption_words:audio.words.clone(),
       caption_style:body.get("caption_style").and_then(Value::as_str).or_else(||config.string("CAPTION_STYLE")).unwrap_or("auto").into(),
       caption_position:body.get("caption_position").and_then(Value::as_str).or_else(||config.string("CAPTION_POSITION")).unwrap_or("center").into(),
       caption_font:config.string("CAPTION_FONT").unwrap_or("").into(),caption_fontsize:config.number("CAPTION_FONTSIZE").unwrap_or(0.0).max(0.0) as u32,
       caption_max_words:config.number("CAPTION_MAX_WORDS").unwrap_or(4.0).clamp(1.0,12.0) as usize,
       caption_uppercase:config.boolean("CAPTION_UPPERCASE"),caption_emphasis:config.boolean("CAPTION_EMPHASIS"),
       caption_emphasis_words:emphasis_words.iter().cloned().collect(),script_style:project.script.style.clone(),narrator_topic:Some(project.script.topic.clone()),
       transition:body.get("transition").and_then(Value::as_str).or_else(||config.string("TRANSITION")).unwrap_or("random").into(),transition_seconds:body.get("transition_seconds").and_then(Value::as_f64).unwrap_or(config.number("TRANSITION_SECONDS").unwrap_or(0.35)),
       grade:body.get("grade").and_then(Value::as_str).or_else(||config.string("COLOR_GRADE")).unwrap_or("").into(),
       ken_burns:body.get("ken_burns").and_then(Value::as_bool).unwrap_or(config.boolean("KEN_BURNS")),
       title:if body.get("hook_overlay").and_then(Value::as_bool).unwrap_or(config.boolean("HOOK_OVERLAY")){Some(project.script.title.clone())}else{None},
       watermark:body.get("watermark").and_then(Value::as_str).map(str::to_owned).or_else(||config.string("WATERMARK").map(str::to_owned)).filter(|v|!v.trim().is_empty()),
       end_cta:body.get("end_cta").and_then(Value::as_str).or_else(||config.string("END_CTA")).unwrap_or("").to_owned(),
       progress_bar:body.get("progress_bar").and_then(Value::as_bool).unwrap_or(config.boolean("PROGRESS_BAR")),
       voice_volume:body.get("voice_volume").and_then(Value::as_f64).map(|v|v.clamp(0.1,2.0) as f32).unwrap_or(config.number("VOICE_VOLUME").unwrap_or(1.0) as f32),
       voice_enhance:body.get("voice_enhance").and_then(Value::as_bool).unwrap_or(config.boolean("VOICE_ENHANCE")),
       music_ducking:config.boolean("MUSIC_DUCKING"),
       loudness_lufs:config.number("LOUDNESS_LUFS").unwrap_or(-14.0) as f32,
       overlays:overlays.clone(),
       background_path:body.get("background_video").and_then(Value::as_str).map(str::to_owned).filter(|p|!p.trim().is_empty()).or_else(||config.string("BACKGROUND_VIDEO").map(str::to_owned).filter(|p|!p.trim().is_empty())),
       background_layout:body.get("background_layout").and_then(Value::as_str).or_else(||config.string("BACKGROUND_LAYOUT")).unwrap_or("full").to_owned(),
       encoder:body.get("encoder").and_then(Value::as_str).or_else(||config.string("VIDEO_ENCODER")).unwrap_or("libx264").to_owned(),
       preset:config.string("PRESET").unwrap_or("veryfast").to_owned()};
      let rendered=tokio::select!{_ = token.cancelled()=>{jobs.fail(id,"Cancelled".into());return;},result=render_video(request)=>result};
      match rendered{
       Ok(result)=>{
        let cover_avoid=shots.iter().skip(1).map(|shot|shot.start).collect::<Vec<_>>();
        let cover=generate_cover(&config,&result.output_path,output.parent().unwrap_or_else(||Path::new(".")),result.duration,(result.duration*0.4).min(2.8),&cover_avoid).await;
        let mut fields=serde_json::Map::new();
        fields.insert("subject".into(),json!(topic));fields.insert("topic".into(),json!(project.script.topic));
        fields.insert("style".into(),json!(style));fields.insert("language".into(),json!(language.clone()));
        fields.insert("title".into(),json!(final_title(&project.script.title,w<=h)));
        let source_url=body.get("url").and_then(Value::as_str).filter(|v|v.starts_with("http://")||v.starts_with("https://"));
        let mut extra=source_url.map(|url|format!("Source: {url}")).into_iter().collect::<Vec<_>>();
        if overlays.iter().any(|overlay|overlay.kind=="emoji"&&overlay.emoji_image.is_some()){extra.push("Emoji: Twemoji (CC-BY 4.0)".into());}
        let credits=project.visuals.iter().map(|asset|asset.credit.clone()).collect::<Vec<_>>();
        let description=final_description(&project.script.description,&project.script.hashtags,w<=h,&credits,config.boolean("CREDIT_FOOTAGE"),&extra);
        let description=longform_chapter_description_timed(&description,&project.script,result.duration,&timeline);
        // Match Python's publication quality gate: a rendered file can be kept for review,
        // but it must not auto-publish when script, footage, captions or runtime fail.
        let visual_total=if full_background{1}else{shots.len()};
        let visual_matches=if full_background{
            if result.background_path.as_ref().is_some_and(|path|Path::new(path).is_file()){1}else{0}
        }else{visual_quality_matches.iter().filter(|matched|**matched).count()};
        let visual_coverage=(visual_matches as f64/visual_total.max(1) as f64*100.0).round() as u32;
        let script_score=project.script.score.unwrap_or(0);
        let script_ok=script_score>=70;
        let visuals_ok=visual_coverage>=70;
        let captions_ok=tokio::fs::metadata(&captions_path).await.is_ok_and(|meta|meta.len()>0);
        let duration_ok=!project.script.style.eq_ignore_ascii_case("longform")
            ||(result.duration-seconds as f64).abs()<=(seconds as f64*0.15).max(15.0);
        let mut quality_issues=Vec::<String>::new();
        if !script_ok{quality_issues.push(format!("Script score {script_score}/100 is below the 70-point publish threshold."));}
        if !visuals_ok{quality_issues.push(format!("Matched visual coverage is {visual_coverage}% (70% required)."));}
        if !captions_ok{quality_issues.push("A non-empty caption file was not produced.".into());}
        if !duration_ok{quality_issues.push(format!("Long-form duration {:.1}s is outside the target window for {}s.",result.duration,seconds));}
        let publish_ready=script_ok&&visuals_ok&&captions_ok&&duration_ok;
        let upload_requested=should_upload(&body,config.boolean("UPLOAD"));
        let review_required=upload_requested&&!publish_ready;
        let quality_report=json!({"script_score":script_score,"script_ok":script_ok,"visual_coverage":visual_coverage,
            "visual_matches":visual_matches,"visual_total":visual_total,"visuals_ok":visuals_ok,"captions_ok":captions_ok,
            "duration_ok":duration_ok,"publish_ready":publish_ready,"issues":quality_issues});
        let _=tokio::fs::write(out_dir.join("quality_report.json"),serde_json::to_vec_pretty(&quality_report).unwrap_or_default()).await;
        fields.insert("quality_report".into(),quality_report.clone());
        fields.insert("publish_ready".into(),json!(publish_ready));
        fields.insert("description".into(),json!(description));
        if let Some((path,at))=cover{fields.insert("cover_path".into(),json!(path));fields.insert("cover_at".into(),json!(at));}
        fields.insert("captions_path".into(),json!(captions_path.display().to_string()));
        fields.insert("tags".into(),json!(project.script.tags));fields.insert("video_path".into(),json!(result.output_path));
        fields.insert("duration".into(),json!(result.duration));fields.insert("resolution".into(),json!(format!("{w}x{h}")));fields.insert("resolution_quality".into(),json!(if quality.eq_ignore_ascii_case("4k"){"4k"}else{"1080p"}));fields.insert("status".into(),json!(if review_required{"review"}else{"rendered"}));
        if review_required{fields.insert("approval_status".into(),json!("needs-review"));}
        let privacy=body.get("privacy").and_then(Value::as_str).filter(|v|["public","unlisted","private"].contains(v)).unwrap_or(config.string("PRIVACY").or_else(||config.string("YT_PRIVACY")).unwrap_or("private"));
        fields.insert("privacy".into(),json!(privacy));
        let publish_to=body.get("publish_to").and_then(Value::as_array).cloned().unwrap_or_else(||config.list("PUBLISH_TO").into_iter().map(Value::String).collect());
        fields.insert("publish_to".into(),Value::Array(publish_to));
        let publish_times=body.get("publish_times").and_then(Value::as_array).cloned().unwrap_or_else(||config.list("PUBLISH_TIMES").into_iter().map(Value::String).collect());
        fields.insert("publish_times".into(),Value::Array(publish_times));
        let mature=body.get("mature_tone").and_then(Value::as_bool).unwrap_or(false)||config.boolean("MATURE_TONE");
        let offline_demo=body.get("offline_demo").and_then(Value::as_bool).unwrap_or(false)||config.boolean("OFFLINE");
        fields.insert("mature_tone".into(),json!(mature));
        if offline_demo{fields.insert("source".into(),json!("offline_demo"));}
        if mature||offline_demo{
            fields.insert("privacy".into(),json!("private"));
            fields.insert("approval_status".into(),json!("private-only"));
        }
        fields.insert("folder".into(),json!(out_dir.display().to_string()));
        match history.add_video(&fields){
         Ok(video_id)=>{
          let mut saved_script=project.script.clone();
          let localizations=match localize_video_metadata(&config,&saved_script).await{
           Ok(items)=>{if !items.is_empty(){tracing::info!("Localized YouTube metadata for {} language(s)",items.len());}items},
           Err(error)=>{tracing::warn!("Metadata localization failed; keeping the original-language metadata: {error:#}");Vec::new()}
          };
          let mut source_references=Vec::<Value>::new();
          if let Some(url)=source_url{source_references.push(json!({"type":"article","url":url}));}
          if let Some(source)=body.get("_topic_source").and_then(Value::as_str){source_references.push(json!({"type":source,"key":body.get("_topic_key").cloned().unwrap_or(Value::Null)}));}
          if !source_references.is_empty(){saved_script.extra.insert("source_references".into(),json!(source_references));let _=saved_script.save_atomic(Path::new(&project.script_path));}
          let mut saved_script_value=serde_json::to_value(&saved_script).unwrap_or_else(|_|json!({}));
          saved_script_value["localizations"]=json!(localizations);
          let _=history.set_meta(&format!("video_{video_id}_script"),Some(&saved_script_value.to_string()));
          let media_keys=project.visuals.iter().filter_map(|v|if v.media_key.is_empty(){None}else{Some(v.media_key.clone())}).collect::<Vec<_>>();
          let _=history.mark_media(&media_keys);
          let shot_plan=director::direct(&saved_script);
          let (animation_key,animation_prompt)=director::animation_style(&saved_script);
          let director_notes=director::notes_markdown(&saved_script,&shot_plan);
          let director_payload=json!({"version":1,"title":saved_script.title,"topic":saved_script.topic,"mode":"local_advisory","visual_treatment":shot_plan.first().and_then(|v|v.get("visual_treatment")).cloned().unwrap_or(json!("none")),"scenes":shot_plan});
          let _=tokio::fs::write(out_dir.join("director.json"),serde_json::to_vec_pretty(&director_payload).unwrap_or_default()).await;
          let _=tokio::fs::write(out_dir.join("director_notes.md"),director_notes.as_bytes()).await;
          let metadata=json!({"warnings":project.warnings,"script_path":project.script_path,"renderer":"rust","duration":result.duration,"visuals":project.visuals,"source_references":source_references,"background_video":result.background_path,"director_plan":shot_plan,"director_notes":director_notes,"animation_style":{"key":animation_key,"prompt":animation_prompt},"quality_report":quality_report,"localizations":localizations});
          let _=history.set_meta(&format!("video_{video_id}_metadata"),Some(&metadata.to_string()));
          idea_lease.complete(video_id);
          if let Some(key)=body.get("_topic_key").and_then(Value::as_str).filter(|v|!v.is_empty()){let _=history.mark_topic_used(key);}
          notify_event(&config,if review_required{"review_required"}else{"rendered"},json!({"title":project.script.title,"detail":if review_required{"Video rendered but held for quality review".to_owned()}else{format!("Video #{video_id} rendered successfully")}}));
          let upload_job=if upload_requested&&publish_ready{spawn_youtube_upload(upload_state.clone(),video_id).ok()}else{None};
          let mut translation_jobs=Vec::new();
          if let Some(languages)=body.get("also_languages").and_then(Value::as_array){
           for language in languages.iter().filter_map(Value::as_str).map(str::trim).filter(|v|!v.is_empty()).take(8){
            if let Ok(Json(result))=translate_video(State(upload_state.clone()),axum::extract::Path(video_id),Json(json!({"language":language}))).await{
             if let Some(job)=result["job"].as_u64(){translation_jobs.push(json!({"language":language,"job":job}));}
            }
           }
          }
          jobs.finish(id,json!({"id":video_id,"title":project.script.title,"video_path":result.output_path,"duration":result.duration,"bytes":result.bytes,"script":project.script,"warnings":project.warnings,"upload_job":upload_job,"translation_jobs":translation_jobs,"publish_ready":publish_ready,"review_required":review_required,"quality_report":quality_report}));
         },
         Err(e)=>jobs.fail(id,format!("Video rendered but history save failed: {e:#}"))
        }
       },
       Err(e)=>{notify_event(&config,"failed",json!({"title":topic,"detail":"Video rendering failed"}));jobs.fail(id,format!("Render failed: {e:#}"));}
      }
    },
    Err(e)=>jobs.fail(id,format!("{e:#}"))
   }
 });
 Ok(Json(json!({"job":id})))
}

fn sample_default_niches(mut pool:Vec<String>,limit:usize)->Vec<String>{
 let mut seed=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos() as u64;
 for index in (1..pool.len()).rev(){
  seed^=seed<<13;seed^=seed>>7;seed^=seed<<17;
  let selected=(seed as usize)%(index+1);
  pool.swap(index,selected);
 }
 pool.truncate(limit);
 pool
}

async fn enqueue_plan(State(state):State<AppState>,Json(body):Json<Value>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 let count=body.get("count").and_then(Value::as_u64).unwrap_or(10).clamp(1,50) as usize;
 let niches=body.get("niches").and_then(Value::as_array).map(|items|items.iter().filter_map(Value::as_str).map(|v|v.trim().to_owned()).filter(|v|!v.is_empty()).take(30).collect::<Vec<_>>()).unwrap_or_default();
 let niche=if niches.is_empty(){body.get("niche").and_then(Value::as_str).unwrap_or("").trim().to_owned()}else{niches.join("; ")};
 let selected_default_niches=if niches.is_empty()&&niche.is_empty(){sample_default_niches(state.config.list("NICHES"),3)}else{Vec::new()};
 let search_niches_override=if !niches.is_empty(){niches.clone()}else if !niche.is_empty(){vec![niche.clone()]}else{selected_default_niches.clone()};
 let (id,token)=state.jobs.create_with_input("plan",&format!("Plan {count} ideas"),body.clone());
 let jobs=state.jobs.clone();let slots=state.jobs.clone();let history=state.history.clone();let config=state.config.clone();
 tokio::spawn(async move{
  let permit=tokio::select!{_=token.cancelled()=>{jobs.fail(id,"Cancelled".into());return;},p=slots.acquire()=>p};
  let Some(_permit)=permit else{jobs.fail(id,"Job queue is shutting down".into());return;};
  jobs.update(id,"running",8,"research","Collecting existing topics and preparing a non-repeating idea slate");
  if token.is_cancelled(){jobs.fail(id,"Cancelled".into());return;}
  let mut avoid=history.recent_titles(60).unwrap_or_default();
  avoid.extend(history.ideas("pending",10000).unwrap_or_default().into_iter().map(|i|i.subject));
  let mut seen=avoid.iter().map(|v|v.trim().to_lowercase()).collect::<std::collections::HashSet<_>>();
  let niche_text=if niche.is_empty(){if selected_default_niches.is_empty(){"interesting facts".to_owned()}else{selected_default_niches.join("; ")}}else{niche};
  let avoid_text=avoid.iter().take(80).map(|v|format!("- {v}")).collect::<Vec<_>>().join("\n");
  // Feed the same real YouTube autocomplete demand and saved creator-learning evidence
  // used by the Python planner into Rust planning, without making either a hard dependency.
  let mut searches=Vec::<String>::new();
  if config.boolean("SEO_KEYWORDS")&&!config.boolean("OFFLINE"){
   let search_niches=search_niches_override.clone();
   for item in search_niches.iter().take(8){
    if token.is_cancelled(){jobs.fail(id,"Cancelled".into());return;}
    for phrase in crate::topic::youtube_keywords_with_limit(item,&config,10).await{
     if searches.len()>=30{break;}
     if !searches.iter().any(|v|v.eq_ignore_ascii_case(&phrase)){searches.push(phrase);}
    }
    if searches.len()>=30{break;}
   }
  }
  let learning=if config.boolean("LEARN_FROM_STATS"){crate::learning::read(&history)}else{json!({})};
  let learning_notes=learning.get("prompt_notes").and_then(Value::as_str).unwrap_or("").chars().take(5000).collect::<String>();
  let search_text=searches.iter().take(30).map(|v|format!("- {v}")).collect::<Vec<_>>().join("\n");
  let styles=["auto","fantasy","facts","gaming","story","listicle","myth","quiz","motivational","news","explainer","dialogue","chat","reddit","mystery","comedy","whatif","adventure","longform"];
  let style_text=styles.join(", ");
  let prompt=format!("Plan exactly {count} distinct YouTube Shorts ideas for these channel niches: {niche_text}.\nAudience: {}. The configured video language is used by the downstream script writer; write idea subjects and angles in English.\nEach idea must be a specific, surprising, searchable topic, not a broad theme. Return fields subject, style and angle. Choose the best-fitting style from: {style_text}. Mix formats; use each at most {} times unless count is small. The angle is one sentence describing the hook or twist.\nPrefer answering a real question people search for, and naturally reuse its exact wording in the subject when relevant. Do not force unrelated keywords.\nIdeas must be truthful and checkable: real events, science, places and people for factual styles. No miracle health, diet or money claims, conspiracies, or invented facts. Fictional chat/Reddit/story ideas must be clearly fictional.\nCreator performance evidence and prior learning (use as guidance, never as a reason to repeat a topic):\n{}\nReal YouTube autocomplete searches, roughly in provider relevance order:\n{}\nNever repeat or closely paraphrase these previously made or pending topics:\n{}\nReturn ONLY valid JSON in the form {{\"ideas\":[{{\"subject\":\"...\",\"style\":\"...\",\"angle\":\"...\"}}]}}. Return at least {count} candidates so duplicates can be discarded.",config.string("AUDIENCE").unwrap_or("general audience"),(count/3).max(2),if learning_notes.is_empty(){"(no saved learning evidence yet)"}else{&learning_notes},if search_text.is_empty(){"(autocomplete unavailable or disabled)"}else{&search_text},if avoid_text.is_empty(){"(none)"}else{&avoid_text});
  let provider=match providers::resolve_provider(&config){Ok(p)=>p,Err(e)=>{jobs.fail(id,format!("Idea planning needs a configured LLM provider: {e:#}"));return;}};
  let llm=match ProviderClient::new(config.http_timeout(),8){Ok(v)=>v,Err(e)=>{jobs.fail(id,format!("Could not initialize planning client: {e:#}"));return;}};
  let messages=[ChatMessage{role:"system".into(),content:"You are a careful YouTube content strategist. Output one valid JSON object only; do not use markdown fences.".into()},ChatMessage{role:"user".into(),content:prompt}];
  let raw=tokio::select!{_=token.cancelled()=>{jobs.fail(id,"Cancelled".into());return;},r=llm.complete_with_fallback(&config,&provider,&messages,0.65,6000)=>r};
  let raw=match raw{Ok(v)=>v,Err(e)=>{jobs.fail(id,format!("Idea planning failed: {e:#}"));return;}};
  let cleaned=raw.trim().trim_start_matches("\x60\x60\x60json").trim_start_matches("\x60\x60\x60").trim_end_matches("\x60\x60\x60").trim();
  // Providers occasionally wrap otherwise valid JSON in commentary. Accept the
  // complete object when present, but never attempt to salvage partial/malformed JSON.
  let parsed=serde_json::from_str::<Value>(cleaned).or_else(|_|{
   if let Some(start)=cleaned.find('{'){
    if let Some(end)=cleaned.rfind('}'){
     if end>=start{return serde_json::from_str::<Value>(&cleaned[start..=end]);}
    }
   }
   serde_json::from_str::<Value>("")
  });
  let data=match parsed{Ok(v)=>v,Err(e)=>{jobs.fail(id,format!("Planner returned invalid JSON: {e}"));return;}};
  let candidates=match data.get("ideas").and_then(Value::as_array){Some(v)=>v,None=>{jobs.fail(id,"Planner response did not contain an ideas array".into());return;}};
  let mut saved=Vec::new();
  for idea in candidates{
   if token.is_cancelled(){jobs.fail(id,"Cancelled".into());return;}
   if saved.len()>=count{break;}
   let subject=idea.get("subject").and_then(Value::as_str).unwrap_or("").trim();
   if subject.chars().count()<4||subject.chars().count()>300||!seen.insert(subject.to_lowercase()){continue;}
   if history.topic_used(subject).unwrap_or(false)||avoid.iter().any(|old|idea_is_near_duplicate(subject,old)){continue;}
   let style=idea.get("style").and_then(Value::as_str).filter(|v|styles.contains(v)).unwrap_or("");
   let angle=idea.get("angle").and_then(Value::as_str).unwrap_or("").trim();
   let notes=angle.chars().take(500).collect::<String>();
   match history.add_idea(subject,style,&notes){Ok(idea_id)=>{let _=history.mark_topic_used(subject);saved.push(json!({"id":idea_id,"subject":subject,"style":style,"notes":notes}));},Err(e)=>{jobs.fail(id,format!("Could not save planned idea: {e:#}"));return;}}
  }
  jobs.finish(id,json!({"ideas":saved.len(),"items":saved,"requested":count,"niches":niche_text}));
 });
 Ok(Json(json!({"job":id})))
}
async fn set_approval(State(state):State<AppState>,axum::extract::Path(id):axum::extract::Path<i64>,Json(body):Json<Value>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 let approved=body.get("approved").and_then(Value::as_bool).ok_or_else(||(StatusCode::BAD_REQUEST,Json(json!({"error":"approved must be a boolean"}))))?;
 match state.history.get_video(id){
  Ok(Some(row)) if is_private_only_record(&row)=>return Err((StatusCode::FORBIDDEN,Json(json!({"error":"This video is private-only and cannot be approved for publishing"})))),
  Ok(Some(row))=>{
   let path=row.get("video_path").and_then(Value::as_str).unwrap_or("");
   if path.is_empty()||!Path::new(path).is_file(){return Err((StatusCode::NOT_FOUND,Json(json!({"error":"video or local file not found"}))));}
  },
  Ok(None)=>return Err((StatusCode::NOT_FOUND,Json(json!({"error":"video not found"})))),
  Err(e)=>return Err((StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))))
 }
 state.history.set_approval(id,approved).map_err(|e|(StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))))?;
 Ok(Json(json!({"ok":true,"id":id,"approval_status":if approved{"approved"}else{"pending"}})))
}
async fn set_schedule(State(state):State<AppState>,axum::extract::Path(id):axum::extract::Path<i64>,Json(body):Json<Value>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 let value=body.get("publish_at").and_then(Value::as_str).unwrap_or("").trim();
 let row=match state.history.get_video(id){
  Ok(Some(row))=>row,
  Ok(None)=>return Err((StatusCode::NOT_FOUND,Json(json!({"error":"video not found"})))),
  Err(e)=>return Err((StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))))
 };
 let path=row.get("video_path").and_then(Value::as_str).unwrap_or("");
 if path.is_empty()||!Path::new(path).is_file(){return Err((StatusCode::CONFLICT,Json(json!({"error":"Video file is missing; render it again before scheduling."}))));}
 if is_private_only_record(&row){return Err((StatusCode::FORBIDDEN,Json(json!({"error":"Dark & Mature projects are private-only and cannot be scheduled or published."}))));}
 if row.get("youtube_id").and_then(Value::as_str).is_some_and(|v|!v.is_empty()){
  return Err((StatusCode::CONFLICT,Json(json!({"error":"This video is already on YouTube; edit its schedule on YouTube Studio."}))));
 }
 let publish_at=if value.is_empty(){None}else{
  let parsed=chrono::DateTime::parse_from_rfc3339(value).map_err(|_|(StatusCode::BAD_REQUEST,Json(json!({"error":"Enter a valid date and time with a timezone."}))))?.with_timezone(&chrono::Utc);
  if parsed<chrono::Utc::now()+chrono::Duration::minutes(15){return Err((StatusCode::BAD_REQUEST,Json(json!({"error":"Choose a publish time at least 15 minutes in the future (required by YouTube scheduling)."}))));}
  let current=row.get("publish_at").and_then(Value::as_str).and_then(|v|chrono::DateTime::parse_from_rfc3339(v).ok()).map(|v|v.with_timezone(&chrono::Utc));
  for reserved in state.history.scheduled_times().unwrap_or_default(){
   if let Ok(dt)=chrono::DateTime::parse_from_rfc3339(&reserved){
    let dt=dt.with_timezone(&chrono::Utc);
    if dt.timestamp()==parsed.timestamp()&&current.as_ref().map(|v|v.timestamp())!=Some(dt.timestamp()){
     return Err((StatusCode::CONFLICT,Json(json!({"error":"Another video already reserves that publish time. Choose a different slot."}))));
    }
   }
  }
  Some(parsed.to_rfc3339_opts(chrono::SecondsFormat::Secs,true))
 };
 state.history.set_publish_at(id,publish_at.as_deref()).map_err(|e|(StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))))?;
 let _=state.history.set_approval(id,false);
 let status=if publish_at.is_some(){"scheduled"}else{"rendered"};
 let _=state.history.update_video(id,&serde_json::Map::from_iter([("status".into(),json!(status))]));
 Ok(Json(json!({"ok":true,"id":id,"publish_at":publish_at,"status":status})))
}
async fn three_d_plan(State(state):State<AppState>,Json(body):Json<Value>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 let prompt=body.get("prompt").and_then(Value::as_str).unwrap_or("").trim();
 if prompt.is_empty(){return Err((StatusCode::BAD_REQUEST,Json(json!({"error":"Describe the 3D scene first"}))));}
 if prompt.chars().count()>1200{return Err((StatusCode::BAD_REQUEST,Json(json!({"error":"Scene brief is too long (maximum 1,200 characters)"}))));}
 let provider=providers::resolve_provider(&state.config).map_err(|e|(StatusCode::SERVICE_UNAVAILABLE,Json(json!({"error":format!("3D scene planning needs a configured LLM: {e:#}")}))))?;
 let client=ProviderClient::new(state.config.http_timeout(),8).map_err(|e|(StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))))?;
 let system="You are a professional 3D scene director. Return ONLY valid JSON, no markdown. Schema: {\"title\":string,\"camera_motion\":\"orbit|push_in|pull_out|pan_left|pan_right|static\",\"objects\":[{\"id\":string,\"label\":string,\"shape\":\"box|sphere|cylinder|torus|cone\",\"size\":[number,number,number],\"position\":[number,number,number],\"explode\":[number,number,number],\"color\":\"#RRGGBB\"}]}. Include 4-12 meaningful separate components, coherent proportions, balanced positions, restrained palette and an exploded-view animation direction. Keep every number between -5 and 5; size values between 0.1 and 5. This is illustrative browser geometry, not engineering CAD.";
 let messages=[ChatMessage{role:"system".into(),content:system.into()},ChatMessage{role:"user".into(),content:format!("Create a polished, coherent Three.js scene plan for this brief:\n{prompt}")}];
 let raw=client.complete(&provider,&messages,0.35,1800).await.map_err(|e|(StatusCode::BAD_GATEWAY,Json(json!({"error":format!("3D director failed: {e:#}")}))))?;
 let clean=raw.trim().trim_start_matches("```json").trim_start_matches("```").trim_end_matches("```").trim();
 let parsed=if let Ok(value)=serde_json::from_str::<Value>(clean){value}else if let (Some(a),Some(b))=(clean.find('{'),clean.rfind('}')){
  serde_json::from_str::<Value>(&clean[a..=b]).map_err(|e|(StatusCode::BAD_GATEWAY,Json(json!({"error":format!("3D director returned invalid JSON: {e}")}))))?
 }else{return Err((StatusCode::BAD_GATEWAY,Json(json!({"error":"3D director did not return a JSON object"}))));};
 let mut plan=parsed;
 let objects=plan.get_mut("objects").and_then(Value::as_array_mut).ok_or_else(||(StatusCode::BAD_GATEWAY,Json(json!({"error":"3D director did not return an objects array"}))))?;
 objects.retain(|v|v.is_object());
 if objects.len()<2{return Err((StatusCode::BAD_GATEWAY,Json(json!({"error":"3D director must return at least two scene components"}))));}
 objects.truncate(18);
 for (i,obj) in objects.iter_mut().enumerate(){
  if !obj.is_object(){continue;}
  if !obj.get("id").is_some_and(Value::is_string){obj["id"]=json!(format!("part-{}",i+1));}
  if !obj.get("label").is_some_and(Value::is_string){let fallback=obj["id"].clone();obj["label"]=fallback;}
  if !matches!(obj.get("shape").and_then(Value::as_str),Some("box"|"sphere"|"cylinder"|"torus"|"cone")){obj["shape"]=json!("box");}
  for key in ["size","position","explode"]{
   let valid=obj.get(key).and_then(Value::as_array).is_some_and(|a|a.len()==3&&a.iter().all(Value::is_number));
   if !valid{obj[key]=if key=="size"{json!([1.0,1.0,1.0])}else if key=="explode"{json!([0.0,0.5,0.0])}else{json!([0.0,0.0,0.0])};}
   if let Some(a)=obj.get_mut(key).and_then(Value::as_array_mut){for n in a{let v=n.as_f64().unwrap_or(0.0);*n=json!(if key=="size"{v.clamp(0.1,5.0)}else{v.clamp(-5.0,5.0)});}}
  }
  if !obj.get("color").and_then(Value::as_str).is_some_and(|v|v.len()==7&&v.starts_with('#')){obj["color"]=json!(if i%3==0{"#4AA9FF"}else if i%3==1{"#D6A85F"}else{"#8AA5BD"});}
 }
 if !matches!(plan.get("camera_motion").and_then(Value::as_str),Some("orbit"|"push_in"|"pull_out"|"pan_left"|"pan_right"|"static")){plan["camera_motion"]=json!("orbit");}
 if !plan.get("title").is_some_and(Value::is_string){plan["title"]=json!("Directed 3D scene");}
 Ok(Json(json!({"plan":plan,"model":provider.model,"provider":provider.name})))
}

fn clip_batch_limits(requested_count:usize,duration:f64,clip_len:f64,requested_ideas:usize)->(usize,usize){
 let count=requested_count.clamp(1,10);
 let actual=count.min((duration/5.0).floor().max(1.0) as usize);
 let ideas=requested_ideas.clamp(count,10);
 let possible=(duration/(clip_len*0.65).max(1.0)).floor().max(actual as f64) as usize;
 (actual,ideas.min(possible.max(actual)))
}

async fn clip_video(State(state):State<AppState>,Json(body):Json<Value>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 let source=body.get("source").and_then(Value::as_str).unwrap_or("").trim().to_owned();
 if source.is_empty(){return Err((StatusCode::BAD_REQUEST,Json(json!({"error":"source video path or HTTPS URL is required"}))));}
 let count=body.get("count").and_then(Value::as_u64).unwrap_or(3).clamp(1,10) as usize;
 let (id,token)=state.jobs.create_with_input("clip",&format!("Clip {source}"),body.clone());
 let jobs=state.jobs.clone();let slots=state.jobs.clone();let history=state.history.clone();let media=state.media.clone();let config=state.config.clone();
 tokio::spawn(async move{
  let permit=tokio::select!{
   _=token.cancelled()=>{jobs.fail(id,"Cancelled".into());return;},
   p=slots.acquire()=>p,
  };
  let Some(_permit)=permit else{jobs.fail(id,"Job queue is shutting down".into());return;};
  if token.is_cancelled(){jobs.fail(id,"Cancelled".into());return;}
  jobs.update(id,"running",5,"source","Preparing source video");
  let output_root=Path::new(config.string("OUTPUT_DIR").unwrap_or("output_videos")).to_path_buf();
  let source_path=if source.starts_with("https://")||source.starts_with("http://"){
   let dir=output_root.join("assets");let _=tokio::fs::create_dir_all(&dir).await;
   let template=dir.join(format!("clip-source-{id}.%(ext)s"));
   let downloaded=tokio::select!{
    _=token.cancelled()=>{jobs.fail(id,"Cancelled".into());return;},
    result=tokio::process::Command::new("yt-dlp")
     .args(["--no-playlist","--no-warnings","-f","bv*[height<=1080]+ba/b[height<=1080]","--merge-output-format","mp4","--print","after_move:filepath","-o"])
     .arg(&template).arg(&source).kill_on_drop(true).output()=>result,
   };
   match downloaded{
    Ok(o)if o.status.success()=>{
     let path=String::from_utf8_lossy(&o.stdout).lines().last().unwrap_or("").trim().to_owned();
     if !path.is_empty()&&Path::new(&path).is_file(){Path::new(&path).to_path_buf()}else{
      match tokio::select!{_=token.cancelled()=>{jobs.fail(id,"Cancelled".into());return;},result=media.download(&source,&dir)=>result}{
       Ok(p)=>p,Err(e)=>{jobs.fail(id,format!("yt-dlp returned no file and direct download failed: {e:#}"));return;}
      }
     }
    },
    _=>match tokio::select!{_=token.cancelled()=>{jobs.fail(id,"Cancelled".into());return;},result=media.download(&source,&dir)=>result}{
     Ok(p)=>p,Err(e)=>{jobs.fail(id,format!("Could not download source with yt-dlp or direct HTTPS: {e:#}"));return;}
    }
   }
  }else{Path::new(&source).to_path_buf()};
  if !source_path.is_file(){jobs.fail(id,format!("Source video does not exist: {}",source_path.display()));return;}
  let source_path_text=source_path.to_string_lossy().to_string();
  let source_record=history.all_videos().unwrap_or_default().into_iter().find(|row|row.get("video_path").and_then(Value::as_str)==Some(source_path_text.as_str()));
  let source_private=source_record.as_ref().is_some_and(is_private_only_record);
  let source_mature=source_record.as_ref().is_some_and(is_mature_record);
  if token.is_cancelled(){jobs.fail(id,"Cancelled".into());return;}
  jobs.update(id,"running",15,"probe","Reading source duration");
  let source_probe=match tokio::select!{_=token.cancelled()=>{jobs.fail(id,"Cancelled".into());return;},result=crate::process::probe(&source_path)=>result}{
   Ok(value)=>value,Err(error)=>{jobs.fail(id,format!("Could not inspect source video: {error:#}"));return;}
  };
  if !source_probe.has_video{jobs.fail(id,"Source file does not contain a video stream".into());return;}
  let duration=source_probe.duration;
  if !duration.is_finite()||duration<5.0{jobs.fail(id,"Source video must be at least five seconds long".into());return;}
  let min_seconds=body.get("min_seconds").and_then(Value::as_f64).unwrap_or(20.0).clamp(5.0,170.0);
  let max_seconds=body.get("max_seconds").and_then(Value::as_f64).unwrap_or(58.0).clamp(min_seconds,170.0);
  let planned_count=count.min((duration/5.0).floor().max(1.0) as usize);
  let clip_len=(duration/planned_count as f64).clamp(min_seconds,max_seconds).min(duration);
  let requested_ideas=body.get("idea_count").and_then(Value::as_u64).unwrap_or(10) as usize;
  let (actual,candidate_count)=clip_batch_limits(count,duration,clip_len,requested_ideas);
  jobs.update(id,"running",18,"analyse_scenes","Finding scene-change boundaries");
  let scan=tokio::select!{
   _=token.cancelled()=>{jobs.fail(id,"Cancelled".into());return;},
   result=tokio::process::Command::new(crate::process::ffmpeg_bin().unwrap_or_else(|_|std::path::PathBuf::from("ffmpeg")) ).kill_on_drop(true).args(["-hide_banner","-loglevel","info","-i"]).arg(&source_path)
    .args(["-vf","select='gt(scene,0.25)',showinfo","-an","-f","null","-"]).output()=>result,
  };
  let mut scene_times=Vec::<f64>::new();
  if let Ok(output)=scan{
   for line in String::from_utf8_lossy(&output.stderr).lines(){
    if let Some((_,tail))=line.split_once("pts_time:"){
     if let Some(value)=tail.split_whitespace().next().and_then(|v|v.parse::<f64>().ok()){
      if value.is_finite()&&value>=0.0&&value<duration{scene_times.push(value);}
     }
    }
   }
  }
  scene_times.sort_by(f64::total_cmp);scene_times.dedup_by(|a,b|(*a-*b).abs()<0.25);
  let analysis_work=output_root.join("clips").join(format!("job-{id}")).join("analysis");
  if let Err(e)=tokio::fs::create_dir_all(&analysis_work).await{jobs.fail(id,format!("Could not create clip analysis folder: {e}"));return;}
  let mut native_features=crate::clip_analysis::native_visual_features(&source_path,duration,&analysis_work,1.5,240,&token).await.unwrap_or_default();
  let native_context=tokio::select!{
   _=token.cancelled()=>{jobs.fail(id,"Cancelled".into());return;},
   result=crate::clip_analysis::enrich_native_visual_context(&source_path,duration,&analysis_work,&mut native_features,2.0,180,&token)
    =>result.unwrap_or_else(|_|json!({})),
  };
  let brief=body.get("brief").or_else(||body.get("prompt")).and_then(Value::as_str).unwrap_or("").trim();
  let semantic=crate::clip_analysis::semantic_starts(&config,&source_path,&analysis_work,duration,clip_len,min_seconds,max_seconds,candidate_count,brief,&token).await.ok().flatten();
  let transcript_path=if source_path.with_extension("srt").is_file(){source_path.with_extension("srt")}else{analysis_work.join("transcript.srt")};
  let transcript_raw=tokio::fs::read_to_string(&transcript_path).await.ok();
  let existing_word_audio=analysis_work.join("transcript-audio.wav");
  let word_audio=if existing_word_audio.is_file(){Some(existing_word_audio)}else{
   let path=analysis_work.join("clip-word-timing.wav");
   let extracted=tokio::select!{_=token.cancelled()=>{jobs.fail(id,"Cancelled".into());return;},
    r=tokio::process::Command::new(crate::process::ffmpeg_bin().unwrap_or_else(|_|std::path::PathBuf::from("ffmpeg")) ).kill_on_drop(true).args(["-hide_banner","-loglevel","error","-y","-i"]).arg(&source_path)
     .args(["-vn","-ac","1","-ar","16000","-c:a","pcm_s16le"]).arg(&path).output()=>r};
   extracted.ok().filter(|o|o.status.success()&&path.is_file()).map(|_|path)
  };
  let transcript_words=if let Some(audio)=word_audio.as_ref(){
   tokio::select!{
    _=token.cancelled()=>{jobs.fail(id,"Cancelled".into());return;},
    result=crate::audio::transcribe_words_for_clipper(audio,config.string("LANGUAGE").unwrap_or("en"),&config)=>result,
   }
  }else{None};
  let semantic_used=semantic.is_some();
  let mut chosen_starts=semantic.unwrap_or_default();
  let native_moments=crate::clip_analysis::rank_native_visual_moments(&native_features,duration,candidate_count,min_seconds,clip_len);
  let mut native_used=false;
  if !semantic_used{
   if !native_moments.is_empty(){chosen_starts.extend(native_moments.iter().map(|v|v.start));native_used=true;}
  }else if chosen_starts.len()<candidate_count{
   for moment in &native_moments{
    if chosen_starts.len()>=candidate_count{break;}
    if chosen_starts.iter().all(|old|(*old-moment.start).abs()>=clip_len*0.65){
     chosen_starts.push(moment.start);native_used=true;
    }
   }
  }
  if !semantic_used&&!native_used{
   for index in 0..candidate_count{
    if chosen_starts.len()>=candidate_count{break;}
    let base=(duration-clip_len).max(0.0)*index as f64/(candidate_count.saturating_sub(1).max(1) as f64);
    let window=(duration/candidate_count as f64*0.45).max(2.0);
    let candidate=scene_times.iter().copied().filter(|t|(*t-base).abs()<=window&&chosen_starts.iter().all(|old|(*old-*t).abs()>=clip_len*0.65))
     .min_by(|a,b|(*a-base).abs().total_cmp(&(*b-base).abs()));
    let value=candidate.unwrap_or(base).clamp(0.0,(duration-clip_len).max(0.0));
    if chosen_starts.iter().all(|old|(*old-value).abs()>=clip_len*0.65){chosen_starts.push(value);}
   }
  }
  if chosen_starts.len()<candidate_count{
   for index in 0..candidate_count{
    if chosen_starts.len()>=candidate_count{break;}
    let base=(duration-clip_len).max(0.0)*index as f64/(candidate_count.saturating_sub(1).max(1) as f64);
    if chosen_starts.iter().all(|old|(*old-base).abs()>=clip_len*0.65){chosen_starts.push(base);}
   }
  }

  let candidate_durations=chosen_starts.iter().map(|start|{
   native_moments.iter().filter(|m|(m.start-*start).abs()<0.75)
    .map(|m|m.end-m.start).min_by(|a,b|(a-clip_len).abs().total_cmp(&(b-clip_len).abs()))
    .unwrap_or(clip_len).clamp(min_seconds.min(duration),max_seconds.min(duration))
  }).collect::<Vec<_>>();
  let metadata_by_candidate=crate::clip_analysis::enrich_clip_metadata(&config,transcript_raw.as_deref().unwrap_or(""),&chosen_starts,&candidate_durations,clip_len,brief,config.string("LANGUAGE").unwrap_or("und"),&token).await.unwrap_or_default();
  let mut ranked_candidates=chosen_starts.into_iter().enumerate().map(|(index,start)|{
   let visual_duration=candidate_durations.get(index).copied().unwrap_or(clip_len);
   (start,visual_duration,metadata_by_candidate.get(index).cloned().unwrap_or(Value::Null))
  }).collect::<Vec<_>>();
  ranked_candidates.sort_by(|a,b|b.2["score"].as_i64().unwrap_or(0).cmp(&a.2["score"].as_i64().unwrap_or(0)));
  let clip_ideas=ranked_candidates.iter().enumerate().map(|(index,(start,span,metadata))|json!({
   "rank":index+1,"start":(*start*100.0).round()/100.0,"end":((*start+*span)*100.0).round()/100.0,"duration":*span,
   "title":metadata["title"].as_str().filter(|v|!v.trim().is_empty()).unwrap_or("Visual moment"),
   "hook_text":metadata["hook_text"].as_str().unwrap_or(""),"score":metadata["score"].as_i64().unwrap_or(0).clamp(0,100),
   "reason":metadata["reason"].as_str().unwrap_or("Selected by visual/transcript analysis"),
   "description":metadata["description"].as_str().unwrap_or(""),
   "hashtags":metadata["hashtags"].as_array().cloned().unwrap_or_default(),"tags":metadata["tags"].as_array().cloned().unwrap_or_default()
  })).collect::<Vec<_>>();
  let chosen_starts=ranked_candidates.iter().take(actual).map(|(start,_,_)|*start).collect::<Vec<_>>();
  let chosen_durations=ranked_candidates.iter().take(actual).map(|(_,span,_)|*span).collect::<Vec<_>>();
  let clip_metadata=ranked_candidates.into_iter().take(actual).map(|(_,_,metadata)|metadata).collect::<Vec<_>>();
  let crop=match body.get("crop").and_then(Value::as_str).unwrap_or("center"){"center"|"blur"|"face"=>body.get("crop").and_then(Value::as_str).unwrap_or("center"),_=>"center"};
  let style=match body.get("edit_style").and_then(Value::as_str).unwrap_or("auto"){"auto"|"cinematic"|"hype"|"manga"=>body.get("edit_style").and_then(Value::as_str).unwrap_or("auto"),_=>"auto"};
  let zoom=body.get("zoom").and_then(Value::as_bool).unwrap_or_else(||config.value("CLIP_ZOOM").and_then(Value::as_bool).unwrap_or(true));
  let jump_cuts=body.get("jump_cuts").and_then(Value::as_bool).unwrap_or_else(||config.value("CLIP_JUMP_CUTS").and_then(Value::as_bool).unwrap_or(true));
  let mut results=Vec::new();
  let mut face_tracked=0usize;
  for index in 0..actual{
   if token.is_cancelled(){jobs.fail(id,"Cancelled".into());return;}
   let start=chosen_starts.get(index).copied().unwrap_or(0.0);
   let clip_duration=chosen_durations.get(index).copied().unwrap_or(clip_len).min(duration-start);
   // Python keeps a quarter-second source tail so the final spoken word/breath is not clipped.
   let source_window=(clip_duration+0.25).min((duration-start).max(0.0));
   let clip_style=if style=="auto"{match index%3{0=>"cinematic",1=>"hype",_=>"manga"}}else{style};
   let clip_fps=config.number("FPS").unwrap_or(30.0).round().clamp(1.0,60.0) as u32;
   let clip_fps_text=clip_fps.to_string();
   let temp_folder=output_root.join("clips").join(format!("job-{id}")).join(format!("clip-{}",index+1));
   if let Err(e)=tokio::fs::create_dir_all(&temp_folder).await{jobs.fail(id,format!("Could not create temporary clip folder: {e}"));return;}
   let temp_output=temp_folder.join("video.mp4");
   let face_filter=if crop=="face"{
    tokio::select!{
     _=token.cancelled()=>{let _=tokio::fs::remove_dir_all(&temp_folder).await;jobs.fail(id,"Cancelled".into());return;},
     result=crate::clip_analysis::face_crop_filter(&source_path,start,source_window,1080,1920,&config.cache_dir)=>result.ok().flatten(),
    }
   }else{None};
   if face_filter.is_some(){face_tracked+=1;}
   let output_filter=if crop=="blur"{
    "[0:v]split=2[bg][fg];[bg]scale=1080:1920:force_original_aspect_ratio=increase:flags=lanczos,crop=1080:1920,setsar=1,boxblur=24:3,eq=brightness=-0.10[bg];[fg]scale=1080:1920:force_original_aspect_ratio=decrease:flags=lanczos[fg];[bg][fg]overlay=(W-w)/2:(H-h)/2".to_owned()
   }else if let Some(tracked)=face_filter.as_ref(){
    tracked.clone()
   }else{
    let mut f="scale=1080:1920:force_original_aspect_ratio=increase:flags=lanczos,crop=1080:1920,setsar=1".to_owned();
    if zoom{f.push_str(",scale=iw*1.035:ih*1.035,crop=1080:1920");}
    f
   };
   let mut filters=output_filter;
   if clip_style=="manga"{filters.push_str(",hue=s=0,eq=contrast=1.38:brightness=0.02,unsharp=5:5:0.8");}
   else if clip_style=="cinematic"{filters.push_str(",eq=contrast=1.08:saturation=0.90:gamma=0.97,colorbalance=rs=-0.04:bs=0.05:rh=0.05:bh=-0.04,vignette=PI/5");}
   else if clip_style=="hype"{filters.push_str(",eq=contrast=1.06:saturation=1.20");}
   jobs.update(id,"running",20+(index as u8*65/actual as u8),"rendering",&format!("Rendering clip {} of {actual}",index+1));
   let local_transcript_words=transcript_words.as_ref().map(|words|words.iter().filter(|w|w.end>start&&w.start<start+clip_duration)
    .map(|w|crate::clipper_parity::TimedWord{start:((w.start-start)*1000.0).round()/1000.0,end:((w.end-start)*1000.0).round()/1000.0,text:w.text.clone()})
    .filter(|w|w.end>w.start).collect::<Vec<_>>()).unwrap_or_default();
   let word_keep=if transcript_words.is_some(){Some(crate::clipper_parity::keep_ranges(&local_transcript_words,source_window,clip_fps,config.number("CLIP_MAX_PAUSE").unwrap_or(0.6),0.15))}else{None};
   // Python does not invent silence cuts when a transcript is unavailable; only
   // word-timed EDLs may shorten the clip, otherwise preserve the full source window.
   let keep_ranges=if jump_cuts{word_keep.filter(|v|!v.is_empty()).unwrap_or_else(||vec![(0.0,source_window)])}else{vec![(0.0,source_window)]};
   let retimed_words=crate::clipper_parity::retime_words(&local_transcript_words,&keep_ranges);
   let dynamic_zoom_filter=if zoom&&crop!="blur"&&!retimed_words.is_empty(){
    let output_duration=keep_ranges.iter().map(|(a,b)|b-a).sum::<f64>();
    let plan=crate::clipper_parity::sentence_zoom_plan(&retimed_words,output_duration,1.12,2.0);
    crate::clipper_parity::sentence_zoom_filter(&plan,1080,1920,clip_fps)
   }else{String::new()};
   if !dynamic_zoom_filter.is_empty()&&crop!="blur"{
    filters=filters.replace(",scale=iw*1.035:ih*1.035,crop=1080:1920","");
    filters.push_str(&dynamic_zoom_filter);
   }
   let captions_path=temp_folder.join("captions.srt");
   let caption_text=if !retimed_words.is_empty(){
    crate::clipper_parity::captions_srt_from_words(&retimed_words,config.number("CAPTION_MAX_WORDS").unwrap_or(4.0) as usize)
   }else{
    transcript_raw.as_ref().map(|raw|crate::clip_analysis::clip_captions_srt(raw,start,&keep_ranges)).unwrap_or_default()
   };
   let planned=clip_metadata.get(index).filter(|v|!v.is_null()).cloned().unwrap_or(Value::Null);
   let planned_hook=planned["hook_text"].as_str().unwrap_or("").trim();
   let hook_text=if planned_hook.is_empty(){planned["title"].as_str().filter(|v|!v.trim().is_empty()).unwrap_or("Untitled clip").to_owned()}else{planned_hook.to_owned()};
   let end_cta=body.get("end_cta").and_then(Value::as_str).filter(|value|!value.trim().is_empty()).or_else(||config.string("END_CTA")).unwrap_or("");
   let has_captions=!caption_text.trim().is_empty()&&tokio::fs::write(&captions_path,&caption_text).await.is_ok();
   let clip_render_duration=keep_ranges.iter().map(|(a,b)|(b-a).max(0.0)).sum::<f64>();
   let pillow_assets=tokio::select!{
    _=token.cancelled()=>{let _=tokio::fs::remove_dir_all(&temp_folder).await;jobs.fail(id,"Cancelled".into());return;},
    result=crate::render::build_clip_overlay_assets(&retimed_words,clip_render_duration,1080,1920,clip_fps,
     config.string("LANGUAGE").unwrap_or("en"),&temp_folder,&hook_text,end_cta,config.boolean("HOOK_OVERLAY"),clip_style)
     =>result.unwrap_or_default(),
   };
   let subtitle_filter=if (has_captions||pillow_assets.captions_ass.is_some())&&pillow_assets.captions.is_none(){
    if let Some((ass,fonts))=pillow_assets.captions_ass.as_ref(){
     let ass=ass.to_string_lossy().replace('\\',"\\\\").replace(':',"\\:").replace("'","\\'");
     let fonts=fonts.to_string_lossy().replace('\\',"\\\\").replace(':',"\\:").replace("'","\\'");
     format!(",subtitles=filename='{}':fontsdir='{}'",ass,fonts)
    }else{
     let escaped=captions_path.to_string_lossy().replace('\\',"\\\\").replace(':',"\\:").replace("'","\\'");
     format!(",subtitles=filename='{}':force_style='FontName=Arial,FontSize=22,PrimaryColour=&H00FFFFFF,OutlineColour=&H80000000,BorderStyle=1,Outline=2,Shadow=1,Alignment=2,MarginV=90'",escaped)
    }
   }else{String::new()};
   let ffmpeg_path=crate::process::ffmpeg_bin().unwrap_or_else(|_|std::path::PathBuf::from("ffmpeg"));
   let mut command=tokio::process::Command::new(ffmpeg_path);
   command.kill_on_drop(true);
   command.args(["-hide_banner","-loglevel","error","-y","-ss"]).arg(format!("{start:.3}")).arg("-i").arg(&source_path);
   // Video-only sources still receive the silent soundtrack that Python builds for them.
   let audio_input=if source_probe.has_audio{0}else{
    command.args(["-f","lavfi","-t"]).arg(format!("{source_window:.3}")).args(["-i","anullsrc=channel_layout=mono:sample_rate=48000"]);
    1
   };
   let mut next_input=audio_input+1;
   let caption_input=if let Some((path,_))=pillow_assets.captions.as_ref(){
    let index=next_input;next_input+=1;
    command.args(["-f","concat","-safe","0","-i"]).arg(path);
    Some(index)
   }else{None};
   let mut overlay_inputs=Vec::<(usize,usize)>::new();
   for (overlay_index,asset) in pillow_assets.overlays.iter().enumerate(){
    let input_index=next_input;next_input+=1;
    command.args(["-loop","1","-t"]).arg(format!("{source_window:.3}")).arg("-i").arg(&asset.path);
    overlay_inputs.push((overlay_index,input_index));
   }
   if keep_ranges.len()>1{
    let mut complex=String::new();let mut labels=String::new();
    for (n,(a,b)) in keep_ranges.iter().enumerate(){
     let face_prefix=if crop=="face"{face_filter.as_deref().map(|v|format!("{v},")).unwrap_or_default()}else{String::new()};
     complex.push_str(&format!("[0:v]{face_prefix}trim=start={a:.6}:end={b:.6},setpts=PTS-STARTPTS[v{n}];[{audio_input}:a]atrim=start={a:.6}:end={b:.6},asetpts=PTS-STARTPTS,aresample=48000,aformat=channel_layouts=mono[a{n}];"));
     labels.push_str(&format!("[v{n}][a{n}]"));
    }
    complex.push_str(&format!("{labels}concat=n={}:v=1:a=1[vcat][acat];",keep_ranges.len()));
    if crop=="blur"{let fg=if !dynamic_zoom_filter.is_empty(){format!("scale=1080:1920:force_original_aspect_ratio=increase:flags=lanczos,crop=1080:1920,setsar=1{dynamic_zoom_filter}")}else{"scale=1080:1920:force_original_aspect_ratio=decrease:flags=lanczos".to_owned()};complex.push_str(&format!("[vcat]split=2[bg][fg];[bg]scale=1080:1920:force_original_aspect_ratio=increase:flags=lanczos,crop=1080:1920,setsar=1,boxblur=24:3,eq=brightness=-0.10[bg2];[fg]{fg}[fg2];[bg2][fg2]overlay=(W-w)/2:(H-h)/2"));complex.push_str(&subtitle_filter);}
    else{let base=if crop=="face"&&face_filter.is_some(){if dynamic_zoom_filter.is_empty(){"null".to_owned()}else{dynamic_zoom_filter.clone()}}else if !dynamic_zoom_filter.is_empty(){format!("scale=1080:1920:force_original_aspect_ratio=increase:flags=lanczos,crop=1080:1920,setsar=1{dynamic_zoom_filter}")}else if zoom{"scale=1080:1920:force_original_aspect_ratio=increase:flags=lanczos,crop=1080:1920,setsar=1,scale=iw*1.035:ih*1.035,crop=1080:1920".to_owned()}else{"scale=1080:1920:force_original_aspect_ratio=increase:flags=lanczos,crop=1080:1920,setsar=1".to_owned()};complex.push_str(&format!("[vcat]{base}"));}
    if clip_style=="manga"{complex.push_str(",hue=s=0,eq=contrast=1.38:brightness=0.02,unsharp=5:5:0.8");}
    else if clip_style=="cinematic"{complex.push_str(",eq=contrast=1.08:saturation=0.90:gamma=0.97,colorbalance=rs=-0.04:bs=0.05:rh=0.05:bh=-0.04,vignette=PI/5");}
    else if clip_style=="hype"{complex.push_str(",eq=contrast=1.06:saturation=1.20");}
    complex.push_str(&subtitle_filter);
    complex.push_str("[outv];[acat]anull[outa]");
    let mut video_label="outv".to_owned();
    if let (Some(caption_i),Some((_,y)))=(caption_input,pillow_assets.captions.as_ref()){
     complex.push_str(&format!(";[{caption_i}:v]format=yuva420p[clipcap];[{video_label}][clipcap]overlay=x=0:y={y}:eof_action=pass:format=yuv420[clipcaption]"));
     video_label="clipcaption".into();
    }
    for (overlay_index,input_i) in &overlay_inputs{
     let asset=&pillow_assets.overlays[*overlay_index];
     let start=asset.start.clamp(0.0,clip_render_duration);
     let end=(start+asset.duration.max(0.1)).min(clip_render_duration);
     let label=format!("clipoverlay{overlay_index}");
     let out_label=format!("clipoverlayout{overlay_index}");
     complex.push_str(&format!(";[{input_i}:v]setpts=PTS+{start:.3}/TB,format=yuva420p,fade=t=in:st={start:.3}:d=0.12:alpha=1,fade=t=out:st={:.3}:d=0.12:alpha=1[{label}];[{video_label}][{label}]overlay=x={}:y={}:enable='between(t\\,{start:.3}\\,{end:.3})':eof_action=pass:format=yuv420[{out_label}]",
      (end-0.12).max(start),asset.x,asset.y));
     video_label=out_label;
    }
    command.args(["-filter_complex",&complex,"-map",&format!("[{video_label}]"),"-map","[outa]"]);
   }else if crop=="blur"{
    let fg=if !dynamic_zoom_filter.is_empty(){format!("scale=1080:1920:force_original_aspect_ratio=increase:flags=lanczos,crop=1080:1920,setsar=1{dynamic_zoom_filter}")}else{"scale=1080:1920:force_original_aspect_ratio=decrease:flags=lanczos".to_owned()};
    let mut complex=format!("[0:v]split=2[bg][fg];[bg]scale=1080:1920:force_original_aspect_ratio=increase:flags=lanczos,crop=1080:1920,setsar=1,boxblur=24:3,eq=brightness=-0.10[bg];[fg]{fg}[fg2];[bg][fg2]overlay=(W-w)/2:(H-h)/2");
    if clip_style=="manga"{complex.push_str(",hue=s=0,eq=contrast=1.38:brightness=0.02,unsharp=5:5:0.8");}
    else if clip_style=="cinematic"{complex.push_str(",eq=contrast=1.08:saturation=0.90:gamma=0.97,colorbalance=rs=-0.04:bs=0.05:rh=0.05:bh=-0.04,vignette=PI/5");}
    else if clip_style=="hype"{complex.push_str(",eq=contrast=1.06:saturation=1.20");}
    complex.push_str(&subtitle_filter);
    complex.push_str("[out]");
    let mut video_label="out".to_owned();
    if let (Some(caption_i),Some((_,y)))=(caption_input,pillow_assets.captions.as_ref()){
     complex.push_str(&format!(";[{caption_i}:v]format=yuva420p[clipcap];[{video_label}][clipcap]overlay=x=0:y={y}:eof_action=pass:format=yuv420[clipcaption]"));
     video_label="clipcaption".into();
    }
    for (overlay_index,input_i) in &overlay_inputs{
     let asset=&pillow_assets.overlays[*overlay_index];let start=asset.start.clamp(0.0,clip_render_duration);let end=(start+asset.duration.max(0.1)).min(clip_render_duration);
     let label=format!("clipoverlay{overlay_index}");let out_label=format!("clipoverlayout{overlay_index}");
     complex.push_str(&format!(";[{input_i}:v]setpts=PTS+{start:.3}/TB,format=yuva420p,fade=t=in:st={start:.3}:d=0.12:alpha=1,fade=t=out:st={:.3}:d=0.12:alpha=1[{label}];[{video_label}][{label}]overlay=x={}:y={}:enable='between(t\\,{start:.3}\\,{end:.3})':eof_action=pass:format=yuv420[{out_label}]",
      (end-0.12).max(start),asset.x,asset.y));
     video_label=out_label;
    }
    command.args(["-filter_complex",&complex,"-map",&format!("[{video_label}]"),"-map",&format!("{audio_input}:a:0")]);
   }else if caption_input.is_some()||!overlay_inputs.is_empty(){
    let mut complex=format!("[0:v]{filters}[clipbase]");
    let mut video_label="clipbase".to_owned();
    if let (Some(caption_i),Some((_,y)))=(caption_input,pillow_assets.captions.as_ref()){
     complex.push_str(&format!(";[{caption_i}:v]format=yuva420p[clipcap];[{video_label}][clipcap]overlay=x=0:y={y}:eof_action=pass:format=yuv420[clipcaption]"));
     video_label="clipcaption".into();
    }
    for (overlay_index,input_i) in &overlay_inputs{
     let asset=&pillow_assets.overlays[*overlay_index];let start=asset.start.clamp(0.0,clip_render_duration);let end=(start+asset.duration.max(0.1)).min(clip_render_duration);
     let label=format!("clipoverlay{overlay_index}");let out_label=format!("clipoverlayout{overlay_index}");
     complex.push_str(&format!(";[{input_i}:v]setpts=PTS+{start:.3}/TB,format=yuva420p,fade=t=in:st={start:.3}:d=0.12:alpha=1,fade=t=out:st={:.3}:d=0.12:alpha=1[{label}];[{video_label}][{label}]overlay=x={}:y={}:enable='between(t\\,{start:.3}\\,{end:.3})':eof_action=pass:format=yuv420[{out_label}]",
      (end-0.12).max(start),asset.x,asset.y));
     video_label=out_label;
    }
    command.args(["-filter_complex",&complex,"-map",&format!("[{video_label}]"),"-map",&format!("{audio_input}:a:0")]);
   }else{filters.push_str(&subtitle_filter);command.args(["-vf",&filters,"-map","0:v:0","-map",&format!("{audio_input}:a:0")]);}
   if keep_ranges.len()<=1{command.args(["-af","aresample=48000,aformat=channel_layouts=mono"]);}
   let encoder=config.string("VIDEO_ENCODER").unwrap_or("libx264").to_ascii_lowercase();
   let encoder=if encoder=="auto"{if cfg!(target_os="macos"){"h264_videotoolbox".to_owned()}else{"libx264".to_owned()}}else{encoder};
   let crf=config.number("CRF").unwrap_or(21.0).round().clamp(0.0,35.0).to_string();
   let preset=config.string("PRESET").unwrap_or("veryfast").to_owned();
   let threads=if std::env::var_os("ANDROID_ROOT").is_some()||std::env::var_os("ANDROID_DATA").is_some(){"4"}else{"2"};
   let encoder_args=match encoder.as_str(){
    "h264_nvenc"=>vec!["-c:v".into(),"h264_nvenc".into(),"-preset".into(),"p5".into(),"-rc".into(),"vbr".into(),"-cq".into(),crf.clone(),"-b:v".into(),"0".into(),"-profile:v".into(),"high".into(),"-pix_fmt".into(),"yuv420p".into()],
    "h264_videotoolbox"=>vec!["-c:v".into(),"h264_videotoolbox".into(),"-b:v".into(),"12M".into(),"-maxrate".into(),"16M".into(),"-bufsize".into(),"24M".into(),"-profile:v".into(),"high".into(),"-pix_fmt".into(),"yuv420p".into()],
    "libx264"=>vec!["-c:v".into(),"libx264".into(),"-preset".into(),preset,"-crf".into(),crf,"-profile:v".into(),"high".into(),"-pix_fmt".into(),"yuv420p".into(),"-g".into(),(clip_fps*2).to_string(),"-threads".into(),threads.into()],
    other=>{tracing::warn!("Clip {} skipped: unsupported VIDEO_ENCODER '{other}'",index+1);let _=tokio::fs::remove_dir_all(&temp_folder).await;results.push(json!({"ok":false,"index":index+1,"start":start,"duration":clip_duration,"error":format!("Unsupported VIDEO_ENCODER '{other}'")}));continue;}
   };
   command.args(["-r",clip_fps_text.as_str(),"-t"]).arg(format!("{source_window:.3}")).args(&encoder_args)
    .args(["-c:a","aac","-b:a","192k","-ar","48000","-movflags","+faststart"]).arg(&temp_output);
   command.kill_on_drop(true);
   let rendered=tokio::select!{
    _=token.cancelled()=>{let _=tokio::fs::remove_dir_all(&temp_folder).await;jobs.fail(id,"Cancelled".into());return;},
    result=command.output()=>result,
   };
   match rendered{
    Ok(o)if o.status.success()&&temp_output.is_file()=>{
     let measured_duration=tokio::select!{
      _=token.cancelled()=>{let _=tokio::fs::remove_dir_all(&temp_folder).await;jobs.fail(id,"Cancelled".into());return;},
      result=crate::process::duration(&temp_output)=>result.unwrap_or_else(|_|keep_ranges.iter().map(|(a,b)|(b-a).max(0.0)).sum::<f64>()),
     };
     let transcript_title=crate::clipper_parity::title_from_words(&retimed_words);
     let fallback_title=if transcript_title.is_empty(){format!("Clip {} — {}",index+1,source_path.file_stem().and_then(|v|v.to_str()).unwrap_or("Video"))}else{transcript_title};
     let planned_title=planned["title"].as_str().unwrap_or("").trim();
     let raw_title=if planned_title.is_empty(){fallback_title}else{planned_title.to_owned()};
     let clip_title=if raw_title.chars().count()+8<=100{format!("{raw_title} #shorts")}else{
      let mut out=String::new();for word in raw_title.split_whitespace(){let next=if out.is_empty(){word.to_owned()}else{format!("{out} {word}")};if next.chars().count()>100{break;}out=next;}out
     };
     let planned_description=planned["description"].as_str().unwrap_or("").trim();
     let description_base=if planned_description.is_empty(){if brief.is_empty(){clip_title.clone()}else{brief.to_owned()}}else{planned_description.to_owned()};
     let mut tag_candidates=planned["tags"].as_array().map(|a|a.iter().filter_map(Value::as_str).map(str::to_owned).collect::<Vec<_>>()).unwrap_or_default();
     tag_candidates.push(raw_title.clone());tag_candidates.push("shorts".into());
     let mut tags=Vec::new();let mut seen_tags=std::collections::HashSet::new();let mut tag_chars=0usize;
     for raw in tag_candidates{
      let cleaned=raw.chars().filter(|c|!matches!(c,'<'|'>'|'"'|'#')&&(c.is_ascii()||c.is_alphanumeric())).take(60).collect::<String>().trim().to_owned();
      let key=cleaned.to_lowercase();let cost=cleaned.chars().count()+(if cleaned.chars().any(char::is_whitespace){2}else{0})+1;
      if !cleaned.is_empty()&&seen_tags.insert(key)&&tag_chars+cost<=450{tag_chars+=cost;tags.push(cleaned);}
     }
     let mut hashtags=vec!["#shorts".to_owned()];
     let mut seen_hashtags=std::collections::HashSet::new();
     seen_hashtags.insert("#shorts".to_owned());
     for raw in planned["hashtags"].as_array().into_iter().flatten().filter_map(Value::as_str){
      let clean=raw.chars().filter(|c|c.is_alphanumeric()||*c=='_').collect::<String>();
      if !clean.is_empty(){let tag=format!("#{clean}");if seen_hashtags.insert(tag.to_lowercase())&&hashtags.len()<6{hashtags.push(tag);}}
     }
     if hashtags.len()<6{
      let stop=["with","from","that","this","about","your","have","what","when"];
      for word in raw_title.split(|c:char|!c.is_ascii_alphanumeric()).filter(|w|w.len()>=4&&!stop.contains(&w.to_ascii_lowercase().as_str())){
       let tag=format!("#{}",word.to_ascii_lowercase());if seen_hashtags.insert(tag.clone()){hashtags.push(tag);}if hashtags.len()>=6{break;}
      }
     }
     for tag in ["#learnsomething","#didyouknow","#interestingfacts","#explained"]{
      if hashtags.len()>=6{break;}if seen_hashtags.insert(tag.to_owned()){hashtags.push(tag.to_owned());}
     }
     let description=if hashtags.is_empty(){description_base}else{format!("{description_base}\n\n{}",hashtags.join(" "))};
     // Native pixel heuristics belong in clip_ideas.json; do not promote them
     // into the video's AI/script score when no LLM retention score exists.
     let clip_score=planned["score"].as_i64().map(|v|v.clamp(0,100) as f64);
     let clip_reason=planned["reason"].as_str().filter(|v|!v.trim().is_empty()).map(str::to_owned).unwrap_or_else(||if semantic_used{"Transcript-semantic selection with visual evidence and complete sentence boundaries".into()}else if native_used{"Native visual activity ranking with scene/silence analysis".into()}else{"Scene-change-assisted fallback selection".into()});
     let mut fields=serde_json::Map::new();
     fields.insert("subject".into(),json!(if brief.is_empty(){clip_title.as_str()}else{brief}));
     fields.insert("source".into(),json!(source));fields.insert("topic".into(),json!(if brief.is_empty(){clip_title.as_str()}else{brief}));
     fields.insert("description".into(),json!(description));fields.insert("tags".into(),json!(tags));fields.insert("hashtags".into(),json!(hashtags));fields.insert("hook_text".into(),json!(hook_text));fields.insert("clip_start".into(),json!(start));fields.insert("clip_end".into(),json!(start+clip_duration));fields.insert("clip_score".into(),json!(clip_score));fields.insert("clip_reason".into(),json!(clip_reason));
     fields.insert("style".into(),json!(clip_style));fields.insert("language".into(),json!(config.string("LANGUAGE").unwrap_or("und")));
     fields.insert("title".into(),json!(clip_title));
     fields.insert("folder".into(),json!(temp_folder.display().to_string()));fields.insert("video_path".into(),json!(temp_output.display().to_string()));
     fields.insert("duration".into(),json!(measured_duration));fields.insert("status".into(),json!("rendered"));
     fields.insert("mature_tone".into(),json!(source_mature));
     if source_private||source_mature{
      fields.insert("privacy".into(),json!("private"));
      fields.insert("approval_status".into(),json!("private-only"));
     }
     let video_id=match history.add_video(&fields){Ok(v)=>v,Err(e)=>{tracing::warn!("Clip {} could not be saved; continuing batch: {e:#}",index+1);let _=tokio::fs::remove_dir_all(&temp_folder).await;results.push(json!({"ok":false,"index":index+1,"start":start,"duration":clip_duration,"error":format!("Could not save clip in library: {e:#}")}));continue;}};
     let library_folder=output_root.join(video_id.to_string());
     if let Err(e)=tokio::fs::create_dir_all(&library_folder).await{let _=history.delete_video(video_id);tracing::warn!("Clip {} library folder could not be created; continuing batch: {e}",index+1);let _=tokio::fs::remove_dir_all(&temp_folder).await;results.push(json!({"ok":false,"index":index+1,"start":start,"duration":clip_duration,"error":format!("Could not create clip library folder: {e}")}));continue;}
     let output=library_folder.join("video.mp4");
     if let Err(e)=tokio::fs::copy(&temp_output,&output).await{let _=history.delete_video(video_id);let _=tokio::fs::remove_dir_all(&library_folder).await;tracing::warn!("Clip {} could not be copied into library; continuing batch: {e}",index+1);let _=tokio::fs::remove_dir_all(&temp_folder).await;results.push(json!({"ok":false,"index":index+1,"start":start,"duration":clip_duration,"error":format!("Could not copy clip into library: {e}")}));continue;}
     if has_captions{let _=tokio::fs::copy(&captions_path,library_folder.join("captions.srt")).await;}
     // Native FFmpeg thumbnail selection replaces the Python/Pillow frame-scoring bridge.
     // The thumbnail filter chooses the most representative frame from a bounded sample.
     let cover_path=library_folder.join("cover.jpg");
     let cover_at=0.8_f64.min((measured_duration/3.0).max(0.0));
     let cover_start=0.35_f64.min(measured_duration/4.0);
     let cover_span=(3.0_f64.min(measured_duration*0.4).max(0.4)).min((measured_duration-cover_start).max(0.1));
     let cover_rate=4.0_f64;
     let cover_filter=format!("fps={cover_rate},scale=270:-2:flags=lanczos,thumbnail=12");
     let cover_result=tokio::select!{
      _=token.cancelled()=>{
       let _=history.delete_video(video_id);let _=tokio::fs::remove_dir_all(&library_folder).await;
       let _=tokio::fs::remove_dir_all(&temp_folder).await;jobs.fail(id,"Cancelled".into());return;
      },
      result=tokio::process::Command::new(crate::process::ffmpeg_bin().unwrap_or_else(|_|std::path::PathBuf::from("ffmpeg")))
       .kill_on_drop(true).args(["-hide_banner","-loglevel","error","-y","-ss"])
       .arg(format!("{cover_start:.3}")).arg("-t").arg(format!("{cover_span:.3}"))
       .arg("-i").arg(&output).args(["-vf",&cover_filter,"-frames:v","1","-q:v","2"])
       .arg(&cover_path).output()=>result,
     };
     let has_cover=cover_result.is_ok_and(|result|result.status.success()&&cover_path.is_file());
     let mut patch=serde_json::Map::new();patch.insert("folder".into(),json!(library_folder.display().to_string()));patch.insert("video_path".into(),json!(output.display().to_string()));
     if has_cover{patch.insert("cover_path".into(),json!(cover_path.display().to_string()));}
     if let Err(e)=history.update_video(video_id,&patch){let _=history.delete_video(video_id);let _=tokio::fs::remove_dir_all(&library_folder).await;tracing::warn!("Clip {} library record update failed; continuing batch: {e}",index+1);let _=tokio::fs::remove_dir_all(&temp_folder).await;results.push(json!({"ok":false,"index":index+1,"start":start,"duration":clip_duration,"error":format!("Clip rendered but library record update failed: {e}")}));continue;}
     let ideas_path=library_folder.join("clip_ideas.json");
     let _=tokio::fs::write(&ideas_path,serde_json::to_vec_pretty(&clip_ideas).unwrap_or_default()).await;
     let analysis_mode=if semantic_used&&native_used{"transcript_semantic_with_native_visual_fill"}else if semantic_used{"transcript_semantic"}else if native_used{"native_pixel_ranked"}else if scene_times.is_empty(){"uniform_segments"}else{"scene_change_assisted"};
     let metadata=json!({"title":clip_title,"description":description,"tags":tags,"category_id":"24","clip_ideas":clip_ideas.clone(),
      "clip_analysis":analysis_mode,"edit_style":clip_style,
      "native_vision":{"frames_scanned":native_features.len(),"scene_changes":native_context["scene_changes"],"face_frames":native_context["face_frames"],"face_tracks":native_context["face_tracks"],"eye_frames":native_context["eye_frames"],"ocr_frames":native_context["ocr_frames"],"detected_text":native_context["texts"]},
      "cover_at":if has_cover{json!(cover_at)}else{Value::Null},"cover_path":if has_cover{json!("cover.jpg")}else{Value::Null},"clipper":{"source":source,"start":start,"end":start+clip_duration,"duration":measured_duration,"framing":if crop=="face"{if face_filter.is_some(){"face_tracked"}else{"center_crop_fallback"}}else{crop},
       "look":clip_style,"zoom":zoom,"pause_removal":keep_ranges.len()>1,"word_timing_available":transcript_words.is_some(),
       "jump_cut_method":if transcript_words.is_some(){"word_level_filler_and_pause_edl"}else{"no_transcript_no_speculative_cuts"},
       "analysis":analysis_mode,"note":body.get("brief").and_then(Value::as_str).unwrap_or(""),
       "source_video_id":source_record.as_ref().and_then(|v|v["id"].as_i64()),"private_only_inherited":source_private,
       "captions_burned_in":has_captions,"captions_sidecar":if has_captions{json!("captions.srt")}else{Value::Null},
       "hook_text":hook_text,"hashtags":hashtags,"tags":tags,"clip_idea_score":fields.get("clip_score").cloned().unwrap_or(Value::Null),
       "clip_reason":fields.get("clip_reason").cloned().unwrap_or(Value::Null)}});
     let metadata_text=serde_json::to_vec_pretty(&metadata).unwrap_or_default();
     if let Err(e)=tokio::fs::write(library_folder.join("metadata.json"),&metadata_text).await{
      let _=history.delete_video(video_id);let _=tokio::fs::remove_dir_all(&library_folder).await;
      tracing::warn!("Clip {} metadata sidecar could not be written; continuing batch: {e}",index+1);
      let _=tokio::fs::remove_dir_all(&temp_folder).await;
      results.push(json!({"ok":false,"index":index+1,"start":start,"duration":clip_duration,"error":format!("Could not write clip metadata: {e}")}));
      continue;
     }
     let _=history.set_meta(&format!("video_{video_id}_metadata"),Some(&metadata.to_string()));
     let upload_requested=body.get("upload").and_then(Value::as_bool).unwrap_or_else(||config.boolean("UPLOAD"));
     let upload_blocked=source_private||source_mature;
     let upload_job=if upload_requested&&!upload_blocked{spawn_youtube_upload(state.clone(),video_id).ok()}else{None};
     if upload_requested&&upload_blocked{
      tracing::warn!("Clip {} remains private because its source is marked private-only or mature.",index+1);
     }
     let _=tokio::fs::remove_dir_all(&temp_folder).await;
     results.push(json!({"id":video_id,"title":planned["title"].as_str().unwrap_or("Clip"),"score":planned["score"],"reason":planned["reason"].as_str().unwrap_or(""),"path":output.display().to_string(),"duration":measured_duration,"start":start,"ok":true,"privacy":if upload_blocked{"private"}else{config.string("YT_PRIVACY").unwrap_or("private")},"upload_blocked":upload_requested&&upload_blocked,"upload_job":upload_job}));
    },
    Ok(o)=>{
     let detail=String::from_utf8_lossy(&o.stderr).chars().rev().take(1200).collect::<String>().chars().rev().collect::<String>();
     tracing::warn!("Clip {} render failed; continuing the batch: {}",index+1,detail);
     let _=tokio::fs::remove_dir_all(&temp_folder).await;
     results.push(json!({"ok":false,"index":index+1,"start":start,"duration":clip_duration,"error":format!("FFmpeg failed: {detail}")}));
     continue;
    },
    Err(e)=>{
     tracing::warn!("Clip {} FFmpeg invocation failed; continuing the batch: {e}",index+1);
     let _=tokio::fs::remove_dir_all(&temp_folder).await;
     results.push(json!({"ok":false,"index":index+1,"start":start,"duration":clip_duration,"error":format!("Could not run FFmpeg: {e}")}));
     continue;
    }
   }
  }
  jobs.finish(id,json!({"clips":results,"count":results.len(),"analysis":if semantic_used&&native_used{"transcript_semantic_with_native_visual_fill_and_silence_scan"}else if semantic_used{"transcript_semantic"}else if native_used{"native_pixel_ranked_with_silence_scan"}else if scene_times.is_empty(){"uniform_segments_with_silence_scan"}else{"scene_change_assisted_with_silence_scan"},"scene_changes_detected":scene_times.len(),"native_frames_scanned":native_features.len(),"native_context":native_context,"framing":if crop=="face"{if face_tracked>0{"face_tracking_native_rust_heuristic"}else{"center_crop_fallback"}}else{crop},"face_tracked_clips":face_tracked,"pause_removal":if jump_cuts{"silence_detected_and_removed_with_audio_video_sync_when_present"}else if crop=="face"{"disabled_for_face_tracking_to_keep_tracking_time_aligned"}else{"disabled"},"notice":"When a local SRT or whisper.cpp transcript and a configured LLM are available, excerpts are ranked for hook, context and payoff; otherwise scene-change-assisted sampling is used. Face framing follows anonymous skin-region centre tracks using native Rust pixel heuristics; otherwise it uses a centre crop. Silence removal is disabled in face mode so the tracking timeline remains synchronized. No upload was attempted."}));
 });
 Ok(Json(json!({"job":id})))
}
async fn make_next(State(state):State<AppState>,Json(mut body):Json<Value>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 if let Some(workers)=body.get("workers").and_then(Value::as_u64){state.jobs.set_limit((workers as usize).clamp(1,8));}
 if body.get("topic").and_then(Value::as_str).is_some_and(|v|!v.trim().is_empty()){
  return enqueue_make(State(state.clone()),Json(body)).await;
 }
 let source_override=body.get("source").and_then(Value::as_str);
 if source_override.is_none()||source_override==Some("queue"){
  let idea=state.history.take_next_idea().map_err(|e|(StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))))?;
  if let Some(idea)=idea {
   body["_idea_id"]=json!(idea.id);
   body["topic"]=json!(format!("{}{}",idea.subject,if idea.notes.is_empty(){String::new()}else{format!(" (angle: {})",idea.notes)}));
   body["style"]=json!(if idea.style.is_empty(){state.config.string("SCRIPT_STYLE").unwrap_or("auto")}else{&idea.style});
   return match enqueue_make(State(state.clone()),Json(body)).await{
    Ok(v)=>Ok(v),
    Err(e)=>{let _=state.history.release_idea(idea.id);Err(e)}
   };
  }
 }
 // Use Python's weighted, deduplicated topic source rotation when the idea queue is empty.
 let mut topic_config=(*state.config).clone();
 let requested_niches=body.get("niches").and_then(Value::as_array)
  .map(|items|items.iter().filter_map(Value::as_str).map(str::trim).filter(|v|!v.is_empty()).take(30).map(str::to_owned).collect::<Vec<_>>())
  .unwrap_or_default();
 let requested_niches=if requested_niches.is_empty(){
  body.get("niche").and_then(Value::as_str).map(str::trim).filter(|v|!v.is_empty()).map(|v|vec![v.to_owned()]).unwrap_or_default()
 }else{requested_niches};
 if !requested_niches.is_empty(){topic_config.settings.insert("NICHES".into(),json!(requested_niches));}
 let source_for_picker=source_override.filter(|v|*v!="queue");
 let pick=crate::topic::pick_from(&topic_config,&state.history,source_for_picker).await;
 body["topic"]=json!(pick.subject);
 body["_topic_source"]=json!(pick.source);
 if !pick.context.is_empty(){body["_topic_context"]=json!(pick.context);}
 if !pick.keywords.is_empty(){body["_topic_keywords"]=json!(pick.keywords);}
 let style=body.get("style").and_then(Value::as_str).unwrap_or(state.config.string("STYLE").unwrap_or("auto")).to_owned();
 body["style"]=json!(style);
 match enqueue_make(State(state.clone()),Json(body)).await{
  Ok(response)=>Ok(response),
  Err(error)=>Err(error)
 }
}
#[derive(serde::Deserialize,Default)]
struct AssetFilter {q:Option<String>,kind:Option<String>,limit:Option<usize>}
async fn list_assets(State(state):State<AppState>,axum::extract::Query(filter):axum::extract::Query<AssetFilter>)->Json<Value>{
 let dir=state.config.cache_dir.join("visuals");
 let q=filter.q.unwrap_or_default().to_lowercase();
 let mut items=Vec::new();
 let mut usage=std::collections::HashMap::<String,u64>::new();
 for row in state.history.all_videos().unwrap_or_default(){
  if let Some(id)=row.get("id").and_then(Value::as_i64){
   if let Some(raw)=state.history.get_meta(&format!("video_{id}_metadata")).ok().flatten(){
    if let Ok(meta)=serde_json::from_str::<Value>(&raw){
     if let Some(visuals)=meta.get("visuals").and_then(Value::as_array){
      for visual in visuals{if let Some(path)=visual.get("path").and_then(Value::as_str){*usage.entry(path.to_owned()).or_insert(0)+=1;}}
     }
    }
   }
  }
 }
 if let Ok(mut entries)=tokio::fs::read_dir(&dir).await{
  while let Ok(Some(entry))=entries.next_entry().await{
   let path=entry.path();let ext=path.extension().and_then(|v|v.to_str()).unwrap_or("").to_ascii_lowercase();
   if !["png","jpg","jpeg","webp"].contains(&ext.as_str()){continue;}
   let id=path.file_stem().and_then(|v|v.to_str()).unwrap_or("").to_owned();
   let manifest_path=path.with_extension("json");
   let manifest=tokio::fs::read(&manifest_path).await.ok().and_then(|b|serde_json::from_slice::<Value>(&b).ok()).unwrap_or_else(||json!({}));
   let prompt=manifest.get("prompt").and_then(Value::as_str).unwrap_or(&id);
   let searchable=format!("{} {} {} {}",manifest.get("query").and_then(Value::as_str).unwrap_or(""),prompt,
    manifest.get("character").and_then(Value::as_str).unwrap_or(""),manifest.get("style_key").and_then(Value::as_str).unwrap_or(""));
   if !q.is_empty()&&!searchable.to_lowercase().contains(&q){continue;}
   let meta=entry.metadata().await.ok();
   items.push(json!({"id":format!("{id}.{ext}"),"path":path.display().to_string(),"visual_type":"generated","query":prompt,
    "prompt":prompt,"model":manifest.get("model").cloned().unwrap_or(Value::Null),"uses":usage.get(&path.display().to_string()).copied().unwrap_or(0),"width":manifest.get("width").cloned().unwrap_or(Value::Null),"height":manifest.get("height").cloned().unwrap_or(Value::Null),"bytes":meta.map(|m|m.len()).unwrap_or(0)}));
  }
 }
 // Generate and list the reusable character collection through the native Rust SVG library.
 let character_root=Path::new(state.config.string("MEDIA_DIR").unwrap_or("media")).join(".purffle_assets");
 let (cw,ch)=crate::config::parse_resolution(state.config.string("RESOLUTION").unwrap_or("1080x1920"));
 match crate::asset_library::ensure_character_collection(&character_root,cw,ch){
  Ok(records)=>for record in records{
   let asset_path=if Path::new(&record.path).is_absolute(){PathBuf::from(&record.path)}else{character_root.join(&record.path)};
   let canonical=["purffle_narrator","purffle_detective","purffle_scientist","purffle_explorer","purffle_mystery"].contains(&record.style_key.as_str());
   items.push(json!({"id":record.key,"path":asset_path.display().to_string(),
    "url":format!("/character-assets/{}",asset_path.file_name().and_then(|v|v.to_str()).unwrap_or("character.svg")),
    "canonical":canonical,"visual_type":"character","query":record.query,"prompt":record.prompt,
    "character":record.character,"style_key":record.style_key,"width":record.width,"height":record.height,
    "uses":record.uses,"created_at":record.created_at,"last_used_at":record.last_used_at}));
  },
  Err(error)=>tracing::warn!("Native character collection could not be generated: {error:#}"),
 }
 let kind=filter.kind.unwrap_or_default().to_lowercase();
 let items=items.into_iter().filter(|v|{
  if !q.is_empty(){
   let searchable=format!("{} {} {} {}",v.get("query").and_then(Value::as_str).unwrap_or(""),
    v.get("prompt").and_then(Value::as_str).unwrap_or(""),v.get("character").and_then(Value::as_str).unwrap_or(""),
    v.get("style_key").and_then(Value::as_str).unwrap_or(""));
   if !searchable.to_lowercase().contains(&q){return false;}
  }
  if kind.is_empty(){return true;}
  let ty=v.get("visual_type").and_then(Value::as_str).unwrap_or("").to_lowercase();
  let prompt=v.get("prompt").and_then(Value::as_str).unwrap_or("").to_lowercase();
  if kind=="character"{v.get("canonical").and_then(Value::as_bool).unwrap_or(false)
    ||["purffle_narrator","purffle_detective","purffle_scientist","purffle_explorer","purffle_mystery"].contains(&v.get("style_key").and_then(Value::as_str).unwrap_or(""))}
  else if kind=="diagram"{prompt.contains("diagram")||prompt.contains("chart")||prompt.contains("flow")}
  else if kind=="illustration"{prompt.contains("illustration")||prompt.contains("illustrated")||prompt.contains("art")}
  else{ty==kind}
 }).collect::<Vec<_>>();
 let limit=filter.limit.unwrap_or(500).clamp(1,500);
 Json(json!(items.into_iter().take(limit).collect::<Vec<_>>()))
}
async fn voices(axum::extract::Query(q):axum::extract::Query<std::collections::HashMap<String,String>>)->Json<Value>{
 static CATALOG:std::sync::OnceLock<tokio::sync::OnceCell<Vec<Value>>>=std::sync::OnceLock::new();
 const URL:&str="https://speech.platform.bing.com/consumer/speech/synthesize/readaloud/voices/list?trustedclienttoken=6A5AA1D4EAFF4E9FB37E23D68491D6F4";
 let catalog=CATALOG.get_or_init(tokio::sync::OnceCell::new);
 let fetched=catalog.get_or_try_init(||async{
  let client=reqwest::Client::builder().timeout(std::time::Duration::from_secs(8)).build()?;
  let rows=client.get(URL).header("User-Agent","Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/143.0.0.0 Safari/537.36 Edg/143.0.0.0")
   .header("Accept","*/*").send().await?.error_for_status()?.json::<Vec<Value>>().await?;
  Ok::<Vec<Value>,reqwest::Error>(rows)
 }).await;
 let fallback=[
  ("en-US-AriaNeural","female","en-US"),("en-US-GuyNeural","male","en-US"),("en-US-JennyNeural","female","en-US"),("en-US-DavisNeural","male","en-US"),
  ("en-GB-SoniaNeural","female","en-GB"),("en-GB-RyanNeural","male","en-GB"),("en-AU-NatashaNeural","female","en-AU"),("en-AU-WilliamNeural","male","en-AU"),
  ("hi-IN-SwaraNeural","female","hi-IN"),("hi-IN-MadhurNeural","male","hi-IN"),
  ("es-ES-ElviraNeural","female","es-ES"),("es-ES-AlvaroNeural","male","es-ES"),("es-MX-DaliaNeural","female","es-MX"),("es-MX-JorgeNeural","male","es-MX"),
  ("fr-FR-DeniseNeural","female","fr-FR"),("fr-FR-HenriNeural","male","fr-FR"),
  ("de-DE-KatjaNeural","female","de-DE"),("de-DE-ConradNeural","male","de-DE"),
  ("it-IT-ElsaNeural","female","it-IT"),("it-IT-DiegoNeural","male","it-IT"),
  ("pt-BR-FranciscaNeural","female","pt-BR"),("pt-BR-AntonioNeural","male","pt-BR"),
  ("ja-JP-NanamiNeural","female","ja-JP"),("ja-JP-KeitaNeural","male","ja-JP"),
  ("ko-KR-SunHiNeural","female","ko-KR"),("ko-KR-InJoonNeural","male","ko-KR"),
  ("zh-CN-XiaoxiaoNeural","female","zh-CN"),("zh-CN-YunxiNeural","male","zh-CN"),
  ("ar-SA-ZariyahNeural","female","ar-SA"),("ar-SA-HamedNeural","male","ar-SA"),
  ("ru-RU-SvetlanaNeural","female","ru-RU"),("ru-RU-DmitryNeural","male","ru-RU"),
  ("bn-IN-TanishaaNeural","female","bn-IN"),("bn-IN-BashkarNeural","male","bn-IN"),
  ("ta-IN-PallaviNeural","female","ta-IN"),("ta-IN-ValluvarNeural","male","ta-IN"),
 ];
 let fallback_rows=fallback.into_iter().map(|(name,gender,locale)|json!({"ShortName":name,"Gender":gender,"Locale":locale,"FriendlyName":name})).collect::<Vec<_>>();
 let rows=match fetched.as_ref(){Ok(rows) if !rows.is_empty()=>rows.as_slice(),_=>fallback_rows.as_slice()};
 let lang=q.get("lang").map(|v|v.to_ascii_lowercase());
 let mut filtered=rows.iter().filter_map(|row|{
  let name=row.get("ShortName").or_else(||row.get("Name"))?.as_str()?;
  let locale=row.get("Locale").and_then(Value::as_str).unwrap_or("");
  if lang.as_ref().is_some_and(|lang|!lang.is_empty()&&!locale.to_ascii_lowercase().starts_with(lang)){return None;}
  let gender=row.get("Gender").and_then(Value::as_str).unwrap_or("").to_ascii_lowercase();
  let friendly=row.get("FriendlyName").and_then(Value::as_str).unwrap_or(name);
  Some(json!({"name":name,"gender":gender,"locale":locale,"full_name":friendly}))
 }).collect::<Vec<_>>();
 filtered.sort_by(|a,b|a["locale"].as_str().cmp(&b["locale"].as_str()).then_with(||a["name"].as_str().cmp(&b["name"].as_str())));
 Json(json!(filtered))
}

async fn enqueue_draft(State(state):State<AppState>,Json(mut body):Json<Value>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 body["draft_only"]=json!(true);enqueue_make(State(state),Json(body)).await
}

async fn translate_video(State(state):State<AppState>,axum::extract::Path(source_id):axum::extract::Path<i64>,Json(body):Json<Value>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 let language=body.get("language").and_then(Value::as_str).unwrap_or("").trim().to_owned();
 if language.is_empty()||language.len()>32{return Err((StatusCode::BAD_REQUEST,Json(json!({"error":"Provide a target language code, for example es, hi, or ja"}))));}
 let source=state.history.get_video(source_id).map_err(|e|(StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))))?
  .ok_or_else(||(StatusCode::NOT_FOUND,Json(json!({"error":"Source video not found"}))))?;
 let raw_script=state.history.get_meta(&format!("video_{source_id}_script")).map_err(|e|(StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))))?
  .ok_or_else(||(StatusCode::CONFLICT,Json(json!({"error":"The source video has no saved script to translate"}))))?;
 let source_script=ScriptDocument::from_json(&raw_script).map_err(|e|(StatusCode::CONFLICT,Json(json!({"error":format!("Saved source script is invalid: {e}")}))))?;
 if language.eq_ignore_ascii_case(&source_script.language){
  return Err((StatusCode::BAD_REQUEST,Json(json!({"error":"The requested language is already the source language"}))));
 }
 let raw_meta=state.history.get_meta(&format!("video_{source_id}_metadata")).ok().flatten().unwrap_or_else(||"{}".into());
 let metadata=serde_json::from_str::<Value>(&raw_meta).unwrap_or_else(|_|json!({}));
 let visuals=metadata.get("visuals").and_then(Value::as_array).cloned().unwrap_or_default();
 let background_video=metadata.get("background_video").and_then(Value::as_str).filter(|p|Path::new(p).is_file()).map(str::to_owned);
 if visuals.is_empty()&&background_video.is_none(){return Err((StatusCode::CONFLICT,Json(json!({"error":"Source video has no reusable scene-visual manifest or background video"}))));}
 let missing=if background_video.is_some(){0}else{source_script.scenes.iter().enumerate().filter(|(i,_)|!visuals.iter().any(|v|v["scene"].as_u64()==Some((*i+1) as u64)&&v["path"].as_str().is_some_and(|p|Path::new(p).is_file()))).count()};
 if missing>0{return Err((StatusCode::CONFLICT,Json(json!({"error":format!("{missing} source scene visuals are missing; translated variants require the original visual files")}))));}
 let provider=providers::resolve_provider(&state.config).map_err(|e|(StatusCode::BAD_GATEWAY,Json(json!({"error":format!("{e:#}")}))))?;
 let llm=ProviderClient::new(state.config.http_timeout(),8).map_err(|e|(StatusCode::BAD_GATEWAY,Json(json!({"error":format!("{e:#}")}))))?;
 let response_language=language.clone();
 let (job_id,token)=state.jobs.create_with_input("translate",&format!("Translate video #{source_id} to {language}"),json!({"source_id":source_id,"language":language.clone()}));
 let jobs=state.jobs.clone();let slots=state.jobs.clone();let history=state.history.clone();let speech=state.speech.clone();let config=state.config.clone();
 tokio::spawn(async move{
  let permit=tokio::select!{_=token.cancelled()=>{jobs.fail(job_id,"Cancelled".into());return;},p=slots.acquire()=>p};
  let Some(_permit)=permit else{jobs.fail(job_id,"Job queue is shutting down".into());return;};
  jobs.update(job_id,"running",8,"translating_script",&format!("Translating every narration and dialogue line to {language}"));
  let mut value=json!({"scenes":[]});
  let mut all_scenes=Vec::<Value>::new();
  for (chunk_index,chunk) in source_script.scenes.chunks(6).enumerate(){
   if token.is_cancelled(){jobs.fail(job_id,"Cancelled".into());return;}
   let payload=json!({"title":source_script.title,"hook_text":source_script.hook_text,"cast":source_script.cast,"category":source_script.category,
    "description":source_script.description,"hashtags":source_script.hashtags,"tags":source_script.tags,
    "scenes":chunk,"overlays":if chunk_index==0{source_script.extra.get("overlays").cloned().unwrap_or(json!([]))}else{json!([])}});
   let prompt=format!("Translate this script segment into language {language}. Return ONLY JSON with title, hook_text, cast, description, hashtags, tags, scenes and overlays. Translate title, hook_text, cast names and descriptive text naturally; for Reddit-style handles keep the exact r/ and u/ identifiers. This segment contains exactly {} scenes: return exactly that many in the same order. Translate narration and dialogue naturally while preserving meaning, jokes, tone, names and factual details. Preserve speaker labels, scene duration, search_query, visual_prompt and all non-language metadata unchanged. Translate visible overlay text/secondary/body in the first segment. Do not summarize, omit, add or merge scenes. Preserve numbers and proper nouns. Segment {}/{}:\n{}",
    chunk.len(),chunk_index+1,source_script.scenes.len().div_ceil(6),serde_json::to_string(&payload).unwrap_or_default());
   let messages=[ChatMessage{role:"system".into(),content:"You are a professional audiovisual localization translator. Translate faithfully, naturally and completely. Output valid JSON only.".into()},ChatMessage{role:"user".into(),content:prompt}];
   let translated=tokio::select!{_=token.cancelled()=>{jobs.fail(job_id,"Cancelled".into());return;},r=llm.complete(&provider,&messages,0.2,4200)=>r};
   let translated=match translated{Ok(v)=>v,Err(e)=>{jobs.fail(job_id,format!("Script translation failed in segment {}: {e:#}",chunk_index+1));return;}};
   let cleaned=translated.trim().trim_start_matches("```json").trim_start_matches("```").trim_end_matches("```").trim();
   let part=match serde_json::from_str::<Value>(cleaned){Ok(v)=>v,Err(e)=>{jobs.fail(job_id,format!("Translator returned invalid JSON in segment {}: {e}",chunk_index+1));return;}};
   let scenes=match part["scenes"].as_array(){Some(rows) if rows.len()==chunk.len()=>rows,_=>{jobs.fail(job_id,format!("Translation segment {} did not preserve its {} source scenes.",chunk_index+1,chunk.len()));return;}};
   if chunk_index==0{
    for key in ["title","hook_text","cast","description","hashtags","tags","overlays"]{if !part[key].is_null(){value[key]=part[key].clone();}}
   }
   all_scenes.extend(scenes.iter().cloned());
   let pct=8+((chunk_index+1)*18/source_script.scenes.len().div_ceil(6)) as u8;
   jobs.update(job_id,"running",pct.min(28),"translating_script",&format!("Translated segment {} of {}",chunk_index+1,source_script.scenes.len().div_ceil(6)));
  }
  value["scenes"]=json!(all_scenes);
  let mut script=source_script.clone();
  if let Some(v)=value["title"].as_str(){script.title=v.to_owned();}
  if let Some(v)=value["hook_text"].as_str(){script.hook_text=v.to_owned();}
  if let Some(v)=value["cast"].as_array(){if script.style!="reddit"{script.cast=v.iter().filter_map(Value::as_str).map(str::to_owned).collect();}}
  if let Some(v)=value["category"].as_str(){script.category=v.to_owned();}
  if let Some(v)=value["description"].as_str(){script.description=v.to_owned();}
  if let Some(v)=value["hashtags"].as_array(){script.hashtags=v.iter().filter_map(Value::as_str).map(str::to_owned).collect();}
  if let Some(v)=value["tags"].as_array(){script.tags=v.iter().filter_map(Value::as_str).map(str::to_owned).collect();}
  let translated_scenes=match value["scenes"].as_array(){Some(v) if v.len()==script.scenes.len()=>v,_=>{jobs.fail(job_id,"Translation did not preserve the source scene count; no partial variant was created.".into());return;}};
  for (scene,item) in script.scenes.iter_mut().zip(translated_scenes){
   let narration=item["narration"].as_str().unwrap_or("").trim();
   let dialogue=item["dialogue"].as_str().unwrap_or("").trim();
   if (!scene.narration.trim().is_empty()&&narration.is_empty())||(!scene.dialogue.trim().is_empty()&&dialogue.is_empty()){
    jobs.fail(job_id,"Translation omitted narration or dialogue from a scene; no partial variant was created.".into());return;
   }
   scene.narration=narration.to_owned();scene.dialogue=dialogue.to_owned();
   if script.style=="fantasy"&&!scene.dialogue.trim().is_empty(){scene.narration=scene.dialogue.clone();}
   let translated_text=format!("{} {}",narration,dialogue).to_lowercase();
   scene.emphasis=item["emphasis"].as_array().map(|items|items.iter().filter_map(Value::as_str)
    .map(str::trim).filter(|word|!word.is_empty()&&translated_text.contains(word.to_lowercase().as_str()))
    .map(str::to_owned).take(5).collect()).unwrap_or_default();
  }
  if let Some(overlays)=value["overlays"].as_array(){script.extra.insert("overlays".into(),json!(overlays));}
  script.language=language.clone();script.extra.insert("translation_of".into(),json!(source_id));
  if let Err(e)=script.validate(){jobs.fail(job_id,format!("Translated script failed validation: {e:#}"));return;}
  if token.is_cancelled(){jobs.fail(job_id,"Cancelled".into());return;}
  jobs.update(job_id,"running",32,"voice","Generating localized narration and dialogue");
  let output_root=Path::new(config.string("OUTPUT_DIR").unwrap_or("output_videos")).to_path_buf();
  let folder=output_root.join(format!("translated-{source_id}-{}",language.chars().filter(|c|c.is_ascii_alphanumeric()||*c=='-').take(32).collect::<String>()));
  let audio_dir=folder.join("audio");
  if let Err(e)=tokio::fs::create_dir_all(&audio_dir).await{jobs.fail(job_id,format!("Could not create translation output folder: {e}"));return;}
  let audio=tokio::select!{_=token.cancelled()=>{jobs.fail(job_id,"Cancelled".into());return;},r=speech.synthesize_script_with_options(&script,&audio_dir,None,Some(""),Some(""))=>r};
  let audio=match audio{Ok(v)=>v,Err(e)=>{jobs.fail(job_id,format!("Localized voice generation failed: {e:#}"));return;}};
  let mut scenes=Vec::new();
  let shot_plan=director::direct(&script);
  let translation_total=audio.duration+if config.string("END_CTA").is_some_and(|v|!v.trim().is_empty()){1.8}else{0.6};
  let translation_texts=script.scenes.iter().map(|scene|format!("{} {}",scene.narration,scene.dialogue)).collect::<Vec<_>>();
  let translation_chat=script.style.eq_ignore_ascii_case("chat");
  let translation_timeline=crate::timing::scene_timeline(&translation_texts,&audio.words,translation_total,&language,None,if translation_chat{4.5}else{1.2});
  let translation_precise_timeline=crate::timing::scene_timeline(&translation_texts,&audio.words,translation_total,&language,None,0.0);
  let translation_shots=crate::timing::split_shots(&translation_timeline,&audio.words,if translation_chat{0.0}else{config.number("MAX_SHOT_SECONDS").unwrap_or(3.5)},1.6);
  let translation_effects=crate::effects::choose_effects(&script,&translation_shots);
  if background_video.is_none(){for (shot_index,shot) in translation_shots.iter().enumerate(){
   let asset=visuals.iter().find(|v|v["scene"].as_u64()==Some((shot.index+1) as u64)&&v["part"].as_u64()==Some(shot.part as u64))
    .or_else(||visuals.iter().find(|v|v["scene"].as_u64()==Some((shot.index+1) as u64)&&v["part"].as_u64().unwrap_or(0)==0));
   if let Some(asset)=asset{
    let path=asset["path"].as_str().unwrap_or("").to_owned();
    let mut camera=shot_plan.get(shot.index).and_then(|v|v.get("camera")).and_then(Value::as_str).unwrap_or("push_in").to_owned();
    if script.style.eq_ignore_ascii_case("fantasy")||shot.part>0{camera=["push_in","pan_left","pull_out","pan_right","tilt_up","tilt_down"][(shot.index+shot.part)%6].to_owned();}
    let effect=translation_effects.get(shot_index).map(|v|v.id.clone()).unwrap_or_default();
    scenes.push(RenderScene{path,duration:(shot.end-shot.start).max(0.1),is_image:asset["is_image"].as_bool().unwrap_or(false),effect,camera,join_previous:shot_index>0&&translation_shots.get(shot_index-1).is_some_and(|previous|previous.index==shot.index)});
   }
  }}
  let out=folder.join("video.mp4");
  let subtitle_path=folder.join("captions.ass");
  let subtitle_fonts_dir=ensure_caption_fonts(&config,&language).await;
  let emphasis_words=script_emphasis_keys(&script);
  let subtitle_text=captions_ass(&audio.words,&config,crate::config::parse_resolution(config.string("RESOLUTION").unwrap_or("1080x1920")).1,None,None,&language,&emphasis_words);
  let captions_path=folder.join("captions.srt");
  let _=tokio::fs::write(&captions_path,speech_captions_srt(&audio.words,config.number("CAPTION_MAX_WORDS").unwrap_or(4.0) as usize,translation_total)).await;
  let subtitles=if !subtitle_text.trim().is_empty()&&tokio::fs::write(&subtitle_path,subtitle_text).await.is_ok(){Some(subtitle_path.display().to_string())}else{None};
  let mut overlays=serde_json::from_value::<Vec<RenderOverlay>>(script.extra.get("overlays").cloned().unwrap_or(json!([]))).unwrap_or_default();
  if config.boolean("CAPTION_EMOJI"){
   for timing in &translation_precise_timeline{
    let Some(scene)=script.scenes.get(timing.index)else{continue;};
    let text=format!("{} {}",scene.narration,scene.dialogue);
    let emoji=if !scene.emoji.trim().is_empty(){Some(scene.emoji.trim().to_owned())}else{caption_emoji(&text).map(str::to_owned)};
    if let Some(emoji)=emoji{
     let at=timing.start+0.35;
     if !overlays.iter().any(|v|v.kind=="emoji"&&(v.start-at).abs()<1.0){
      let emoji_image=cached_twemoji(&config,&emoji).await;
      overlays.push(RenderOverlay{kind:"emoji".into(),text:emoji,secondary:String::new(),body:String::new(),start:at,duration:1.25,position:"center".into(),accent:"#172033".into(),animation:"pop".into(),messages:Vec::new(),message_speakers:Vec::new(),message_times:Vec::new(),emoji_image});
     }
    }
    if overlays.iter().filter(|v|v.kind=="emoji").count()>=8{break;}
   }
  }
  let (default_w,default_h)=crate::config::parse_resolution(config.string("RESOLUTION").unwrap_or("1080x1920"));
  let (w,h)=metadata.get("resolution").and_then(Value::as_str).map(crate::config::parse_resolution)
   .unwrap_or((default_w,default_h));
  let music_path={
   let music_dir=Path::new(config.string("MUSIC_DIR").unwrap_or("music"));
   let mut tracks=std::fs::read_dir(music_dir).ok().into_iter().flatten().filter_map(std::result::Result::ok).map(|e|e.path())
    .filter(|p|p.extension().and_then(|x|x.to_str()).is_some_and(|x|["mp3","wav","m4a","aac","ogg"].contains(&x.to_ascii_lowercase().as_str()))).collect::<Vec<_>>();
   if tracks.is_empty(){None}else{let seed=chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default().unsigned_abs() as usize;Some(tracks.swap_remove(seed%tracks.len()))}
  };
  let sfx_starts=translation_timeline.iter().map(|scene|scene.start).collect::<Vec<_>>();
  let sfx_file=folder.join("sound-design.wav");
  let chat_timeline=script.style.eq_ignore_ascii_case("chat");
  let director_sounds=shot_plan.iter().map(|beat|beat["sound"].as_str().unwrap_or("none").to_owned()).collect::<Vec<_>>();
  let sfx_path=crate::sfx::build_with_director(&sfx_starts,&director_sounds,translation_total,&sfx_file,config.boolean("SOUND_EFFECTS"),
   config.number("SFX_VOLUME").unwrap_or(0.65),chat_timeline).await.ok().flatten();
  if chat_timeline&&!overlays.iter().any(|v|v.kind=="chat"){
   let mut messages=Vec::new();let mut message_speakers=Vec::new();let mut message_times=Vec::new();
   for timing in &translation_timeline{
    let Some(scene)=script.scenes.get(timing.index)else{continue;};
    let message=if !scene.dialogue.trim().is_empty(){scene.dialogue.trim()}else{scene.narration.trim()};
    if !message.is_empty(){messages.push(message.to_owned());message_speakers.push(scene.speaker.clone());message_times.push(timing.start);}
   }
   if !messages.is_empty(){overlays.push(RenderOverlay{kind:"chat".into(),text:messages[0].clone(),secondary:"Conversation".into(),body:String::new(),
    start:0.0,duration:translation_total.max(1.0),position:"center".into(),accent:"#5268D8".into(),animation:"slide_left".into(),
    messages,message_speakers,message_times,emoji_image:None});}
  }
  let request=RenderRequest{scenes,audio_path:audio.audio_path.clone(),output_path:out.display().to_string(),total_duration:Some(translation_total),width:w,height:h,
   fps:config.number("FPS").unwrap_or(30.0) as u32,crf:config.number("CRF").unwrap_or(21.0) as u32,subtitles,subtitle_fonts_dir,music_path:music_path.map(|p|p.display().to_string()),
   music_volume:config.number("MUSIC_VOLUME").unwrap_or(0.12) as f32,sfx_path,sfx_volume:config.number("SFX_VOLUME").unwrap_or(0.65) as f32,
   overlay_text:None,overlay_start:0.0,overlay_duration:0.0,overlay_position:"center".into(),
   language:language.clone(),caption_words:audio.words.clone(),
   caption_style:config.string("CAPTION_STYLE").unwrap_or("auto").into(),caption_position:config.string("CAPTION_POSITION").unwrap_or("center").into(),
   caption_font:config.string("CAPTION_FONT").unwrap_or("").into(),caption_fontsize:config.number("CAPTION_FONTSIZE").unwrap_or(0.0).max(0.0) as u32,
   caption_max_words:config.number("CAPTION_MAX_WORDS").unwrap_or(4.0).clamp(1.0,12.0) as usize,
   caption_uppercase:config.boolean("CAPTION_UPPERCASE"),caption_emphasis:config.boolean("CAPTION_EMPHASIS"),
   caption_emphasis_words:script_emphasis_keys(&script).into_iter().collect(),script_style:script.style.clone(),narrator_topic:Some(script.topic.clone()),
   transition:config.string("TRANSITION").unwrap_or("random").into(),transition_seconds:config.number("TRANSITION_SECONDS").unwrap_or(0.35),
   grade:body.get("grade").and_then(Value::as_str).or_else(||config.string("COLOR_GRADE")).unwrap_or("").into(),ken_burns:config.boolean("KEN_BURNS"),
   title:if config.boolean("HOOK_OVERLAY"){Some(script.title.clone())}else{None},
   watermark:config.string("WATERMARK").filter(|v|!v.trim().is_empty()).map(str::to_owned),
   end_cta:config.string("END_CTA").unwrap_or("").to_owned(),
   progress_bar:config.boolean("PROGRESS_BAR"),voice_volume:config.number("VOICE_VOLUME").unwrap_or(1.0) as f32,voice_enhance:config.boolean("VOICE_ENHANCE"),
   music_ducking:config.boolean("MUSIC_DUCKING"),loudness_lufs:config.number("LOUDNESS_LUFS").unwrap_or(-14.0) as f32,overlays:overlays.clone(),
   background_path:background_video.clone(),background_layout:config.string("BACKGROUND_LAYOUT").unwrap_or("full").into(),
   encoder:config.string("VIDEO_ENCODER").unwrap_or("libx264").into(),preset:config.string("PRESET").unwrap_or("veryfast").into()};
  jobs.update(job_id,"running",68,"rendering","Rendering localized video with the original visual sequence");
  let rendered=tokio::select!{_=token.cancelled()=>{jobs.fail(job_id,"Cancelled".into());return;},r=render_video(request)=>r};
  match rendered{
   Ok(result)=>{
    let cover_avoid=translation_shots.iter().skip(1).map(|shot|shot.start).collect::<Vec<_>>();
    let cover=generate_cover(&config,&result.output_path,out.parent().unwrap_or_else(||Path::new(".")),result.duration,(result.duration*0.4).min(2.8),&cover_avoid).await;
    let mature=is_mature_record(&source);
    let private_only=is_private_only_record(&source);
    let mut fields=serde_json::Map::new();
    fields.insert("created_at".into(),json!(chrono::Utc::now().to_rfc3339()));
    fields.insert("subject".into(),source["subject"].clone());fields.insert("source".into(),json!("translated_variant"));
    fields.insert("resolution".into(),json!(format!("{w}x{h}")));
    fields.insert("resolution_quality".into(),json!(if w>=2160||h>=2160{"4k"}else{"1080p"}));
    fields.insert("topic".into(),json!(script.topic));fields.insert("style".into(),json!(script.style));
    fields.insert("language".into(),json!(language));fields.insert("title".into(),json!(final_title(&script.title,w<=h)));
    let mut extra=Vec::new();
    if overlays.iter().any(|overlay|overlay.kind=="emoji"&&overlay.emoji_image.is_some()){extra.push("Emoji: Twemoji (CC-BY 4.0)".into());}
    let credits=visuals.iter().filter_map(|v|v["credit"].as_str().map(str::to_owned)).collect::<Vec<_>>();
    let description=final_description(&script.description,&script.hashtags,w<=h,&credits,config.boolean("CREDIT_FOOTAGE"),&extra);
    let description=longform_chapter_description_timed(&description,&script,result.duration,&translation_timeline);
    fields.insert("description".into(),json!(description));
    if let Some((path,at))=cover{fields.insert("cover_path".into(),json!(path));fields.insert("cover_at".into(),json!(at));}
    fields.insert("captions_path".into(),json!(captions_path.display().to_string()));
    fields.insert("tags".into(),json!(script.tags));fields.insert("folder".into(),json!(folder.display().to_string()));
    fields.insert("video_path".into(),json!(result.output_path));fields.insert("duration".into(),json!(result.duration));
    fields.insert("status".into(),json!("rendered"));fields.insert("parent_id".into(),json!(source_id));
    fields.insert("mature_tone".into(),json!(mature));if private_only{fields.insert("approval_status".into(),json!("private-only"));}
    match history.add_video(&fields){
     Ok(video_id)=>{
      let _=script.save_atomic(&folder.join("script.json"));
      let localizations=match localize_video_metadata(&config,&script).await{
       Ok(items)=>items,
       Err(error)=>{tracing::warn!("Translated-video metadata localization failed; retaining source-language metadata: {error:#}");Vec::new()}
      };
      let mut translated_script_value=serde_json::to_value(&script).unwrap_or_else(|_|json!({}));
      translated_script_value["localizations"]=json!(localizations);
      let _=history.set_meta(&format!("video_{video_id}_script"),Some(&translated_script_value.to_string()));
      let _=history.set_meta(&format!("video_{video_id}_metadata"),Some(&json!({"renderer":"rust","translation_of":source_id,"visuals":visuals,"duration":result.duration,"localizations":localizations}).to_string()));
      jobs.finish(job_id,json!({"id":video_id,"parent_id":source_id,"language":language,"title":script.title,"video_path":result.output_path,"duration":result.duration,"bytes":result.bytes,"script":script}));
     },
     Err(e)=>jobs.fail(job_id,format!("Translated video rendered but history save failed: {e:#}"))
    }
   },
   Err(e)=>jobs.fail(job_id,format!("Translated video render failed: {e:#}"))
  }
 });
 Ok(Json(json!({"job":job_id,"source_video_id":source_id,"target_language":response_language})))
}

#[axum::debug_handler]
async fn synthesize(State(state):State<AppState>,Json(request):Json<SpeechRequest>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 let output_dir=Path::new(state.config.string("OUTPUT_DIR").unwrap_or("output_videos")).join("audio");
 let alternate=state.config.string("TTS_VOICE_B");
 match state.speech.synthesize_with_fallback(request,&output_dir,alternate).await{
  Ok(result)=>Ok(Json(json!(result))),
  Err(error)=>{tracing::error!("speech synthesis failed: {error:#}");Err((StatusCode::BAD_GATEWAY,Json(json!({"error":format!("{error:#}")}))))}
 }
}

async fn tts_status(State(state):State<AppState>)->Json<Value>{
  let config=&state.config;
  let engine=config.string("TTS_ENGINE").unwrap_or("edge");
  let mut engines=serde_json::Map::new();
  engines.insert("edge".into(),json!({"installed":true,"module":"native-rust-websocket","install_command":Value::Null}));
  for (name,key) in [("kokoro","KOKORO_TTS_URL"),("coqui","COQUI_TTS_URL")] {
   let endpoint=config.string(key).filter(|v|!v.trim().is_empty());
   let native_ready=if name=="kokoro"{
    let model=config.string("KOKORO_MODEL_PATH").filter(|v|!v.trim().is_empty()).map(PathBuf::from).unwrap_or_else(||config.cache_dir.join("models/kokoro/model_quantized.onnx"));
    let voices=config.string("KOKORO_VOICES_DIR").filter(|v|!v.trim().is_empty()).map(PathBuf::from).unwrap_or_else(||config.cache_dir.join("models/kokoro/voices"));
    cfg!(feature="native-kokoro")&&model.is_file()&&voices.exists()
   }else{false};
   engines.insert(name.into(),json!({"installed":endpoint.is_some()||native_ready,"native_onnx":native_ready,"module":if native_ready{"native-rust-onnx"}else{"local-http-inference"},
    "endpoint_config":key,"install_command":Value::Null,"note":"Kokoro supports native ONNX model/voice packs or a local HTTP endpoint; Coqui uses a local HTTP endpoint or the compatibility Python worker."}));
  }
  let model=if engine=="kokoro"{config.string("KOKORO_MODEL_PATH").filter(|v|!v.trim().is_empty()).unwrap_or("model_quantized.onnx")}
   else{config.string("TTS_MODEL").unwrap_or(if engine=="coqui"{"tts_models/en/ljspeech/vits"}else{""})};
  let model_cache=config.cache_dir.join("models");
  let legacy_cache=model_cache.join(if engine=="kokoro"{"huggingface"}else{"coqui"});
  let native_kokoro_model=config.string("KOKORO_MODEL_PATH").filter(|v|!v.trim().is_empty()).map(PathBuf::from).unwrap_or_else(||model_cache.join("kokoro/model_quantized.onnx"));
  let native_kokoro_voices=config.string("KOKORO_VOICES_DIR").filter(|v|!v.trim().is_empty()).map(PathBuf::from).unwrap_or_else(||model_cache.join("kokoro/voices"));
  let native_kokoro_ready=cfg!(feature="native-kokoro")&&native_kokoro_model.is_file()&&native_kokoro_voices.exists();
  let cache_exists=if engine=="kokoro"{native_kokoro_ready||legacy_cache.is_dir()}else{legacy_cache.is_dir()};
  let active=engines.get(engine).and_then(|v|v["installed"].as_bool())
   .unwrap_or(matches!(engine,"openai"|"elevenlabs"|"system"|"silent"));
  let key_ready=match engine{
   "openai"=>config.string("OPENAI_API_KEY").is_some_and(|v|!v.trim().is_empty()),
   "elevenlabs"=>config.string("ELEVENLABS_API_KEY").or_else(||config.string("XI_API_KEY")).is_some_and(|v|!v.trim().is_empty()),
   _=>true
  };
  Json(json!({"engine":engine,"voice":config.string("TTS_VOICE").unwrap_or(""),"language":config.string("LANGUAGE").unwrap_or("en"),
   "model":model,"ready":active&&key_ready,"credential_ready":key_ready,"engines":engines,
   "model_cache_dir":model_cache.display().to_string(),"model_cache_present":cache_exists,
   "notes":"Kokoro uses native Rust ONNX when model/voice packs exist, then a local HTTP endpoint or compatibility Python worker; Coqui uses a local HTTP endpoint or compatibility Python worker."}))
}

async fn asset_library_list(State(state):State<AppState>,axum::extract::Query(q):axum::extract::Query<std::collections::HashMap<String,String>>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 let root=Path::new(state.config.string("MEDIA_DIR").unwrap_or("media")).join(".purffle_assets");
 let limit=q.get("limit").and_then(|v|v.parse::<usize>().ok()).unwrap_or(100);
 match crate::asset_library::list(&root,limit){
  Ok(items)=>Ok(Json(json!({"items":items,"count":items.len()}))),
  Err(e)=>Err((StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":format!("{e:#}")}))))
 }
}

async fn asset_library_delete(State(state):State<AppState>,axum::extract::Query(q):axum::extract::Query<std::collections::HashMap<String,String>>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 let Some(key)=q.get("key")else{return Err((StatusCode::BAD_REQUEST,Json(json!({"error":"key is required"}))));};
 let root=Path::new(state.config.string("MEDIA_DIR").unwrap_or("media")).join(".purffle_assets");
 match crate::asset_library::remove(&root,key,false){
  Ok(removed)=>Ok(Json(json!({"ok":removed,"key":key}))),
  Err(e)=>Err((StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":format!("{e:#}")}))))
 }
}
async fn asset_library_characters(State(state):State<AppState>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 let root=Path::new(state.config.string("MEDIA_DIR").unwrap_or("media")).join(".purffle_assets");
 match crate::asset_library::ensure_character_collection(&root,1080,1920){
  Ok(items)=>Ok(Json(json!({"items":items,"count":items.len()}))),
  Err(e)=>Err((StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":format!("{e:#}")}))))
 }
}
async fn visual_preview(Json(spec):Json<crate::visual_library::VisualSpec>)->Json<Value>{
 let svg=crate::visual_library::make_visual(&spec);
 Json(json!({"format":"svg","svg":svg,"png_data_url":Value::Null,
  "visual_type":crate::visual_library::visual_type(&spec.query,&spec.prompt),
  "character_kind":crate::visual_library::character_kind(&spec.query)}))
}

async fn direct(Json(script):Json<ScriptDocument>)->Json<Value>{ Json(json!({"scenes":director::direct(&script)})) }
async fn render(State(_state):State<AppState>,Json(request):Json<RenderRequest>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
    match render_video(request).await { Ok(result)=>Ok(Json(json!(result))),Err(error)=>{tracing::error!("render failed: {error:#}");Err((StatusCode::BAD_GATEWAY,Json(json!({"error":format!("{error:#}")}))))} }
}
async fn download_media(State(state):State<AppState>,Json(v):Json<Value>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
 let url=v.get("url").and_then(Value::as_str).unwrap_or("").trim();
 let dir=Path::new(state.config.string("OUTPUT_DIR").unwrap_or("output_videos")).join("assets");
 match state.media.download(url,&dir).await{
  Ok(path)=>{
   let name=path.file_name().and_then(|x|x.to_str()).unwrap_or("asset");
   Ok(Json(json!({"ok":true,"path":path.display().to_string(),"url":format!("/files/assets/{name}"),"filename":name})))
  },
  Err(e)=>Err((StatusCode::BAD_GATEWAY,Json(json!({"error":format!("{e:#}")}))))
 }
}
async fn search_media(State(state):State<AppState>,Json(request):Json<MediaSearch>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
    match state.media.search(request).await{
        Ok(items)=>Ok(Json(json!({"items":items,"count":items.len()}))),
        Err(error)=>{tracing::error!("media search failed: {error:#}");Err((StatusCode::BAD_GATEWAY,Json(json!({"error":format!("{error:#}")}))))}
    }
}

fn start_publish_scheduler(state:AppState){
 tokio::spawn(async move{
  let mut ticker=tokio::time::interval(std::time::Duration::from_secs(20));
  loop{
   ticker.tick().await;
   if !state.config.boolean("UPLOAD"){continue;}
   let youtube_ready=youtube::status(&state.config).await.connected;
   let relay_ready=state.config.string("UPLOAD_POST_API_KEY").is_some_and(|v|!v.trim().is_empty())&&state.config.string("UPLOAD_POST_USER").is_some_and(|v|!v.trim().is_empty());
   if !youtube_ready&&!relay_ready{continue;}
   let rows=state.history.pending_uploads(&["scheduled","queued"]).unwrap_or_default();
   for row in rows{
    if row["youtube_id"].as_str().is_some_and(|v|!v.is_empty()){continue;}
    if row["approval_status"].as_str()!=Some("approved"){continue;}
    if row["status"].as_str()==Some("queued"){
     if !youtube_ready{continue;}
     let id=row["id"].as_i64().unwrap_or_default();
     let retry_at=state.history.get_meta(&format!("video_{id}_metadata")).ok().flatten()
      .and_then(|raw|serde_json::from_str::<Value>(&raw).ok())
      .and_then(|meta|meta["quota_retry_after"].as_str().map(str::to_owned));
     let due=retry_at.as_deref().and_then(|v|chrono::DateTime::parse_from_rfc3339(v).ok())
      .is_some_and(|at|at.with_timezone(&chrono::Utc)<=chrono::Utc::now());
     if !due{continue;}
    }
    if let Some(id)=row["id"].as_i64(){let _=state.history.update_video(id,&serde_json::Map::from_iter([("status".into(),json!("uploading"))]));let _=spawn_youtube_upload(state.clone(),id);}
   }
  }
 });
}

pub async fn serve(host:&str,port:u16,config:EngineConfig)->anyhow::Result<()>{
    let address:SocketAddr=format!("{host}:{port}").parse()?;
    let config=Arc::new(config);
    let generation=GenerationEngine::new(config.clone())?;
    let speech=SpeechEngine::new((*config).clone())?;
    let media=MediaClient::new(config.http_timeout())?;
    let history_path=Path::new(config.string("DATA_DIR").unwrap_or(".purffle_assets")).join("history.db");
    let history=History::open(&history_path)?;
    let asset_dir=config.cache_dir.join("visuals");
    let character_asset_dir=Path::new(config.string("MEDIA_DIR").unwrap_or("media")).join(".purffle_assets");
    let job_registry=JobRegistry::with_history(config.worker_limit,history.clone());
    let heartbeat_jobs=job_registry.clone();
    tokio::spawn(async move{
     let mut ticker=tokio::time::interval(std::time::Duration::from_secs(15));
     loop{ticker.tick().await;heartbeat_jobs.heartbeat();}
    });
    let state=AppState{config,generation,speech,media,history,jobs:job_registry};
    start_publish_scheduler(state.clone());
    let app=Router::new()
        .route("/",get(studio_index))
        .route("/health",get(health))
        .route("/api/info",get(info))
        .route("/api/options",get(provider_list))
        .route("/api/channel",get(channel))
        .route("/api/stats",get(stats).post(refresh_youtube_stats))
         .route("/api/refresh",post(refresh_all))
        .route("/api/growth",get(growth))
        .route("/api/growth/refresh",post(growth_refresh))
        .route("/api/learning/refresh",post(learning_refresh))
        .route("/api/upload/{id}",post(upload_video))
        .route("/api/upload/pending",post(upload_pending))
        .route("/api/youtube/auth",get(youtube_auth_status).post(youtube_auth_start))
        .route("/oauth/youtube/callback",get(youtube_auth_callback))
        .route("/api/jobs",get(jobs))
        .route("/api/jobs/history",get(job_history))
        .route("/api/jobs/{id}/retry",post(retry_job))
        .route("/api/jobs/{id}",get(job_detail))
        .route("/api/jobs/{id}/cancel",post(job_cancel))
        .route("/api/events",get(events))
        .route("/api/make",post(enqueue_make))
        .route("/api/clip",post(clip_video))
        .route("/api/3d/plan",post(three_d_plan))
        .route("/api/make-next",post(make_next))
        .route("/api/plan",post(enqueue_plan))
        .route("/api/assets",get(list_assets))
        .route("/api/asset-library",get(asset_library_list).delete(asset_library_delete))
        .route("/api/asset-library/characters",get(asset_library_characters))
        .route("/api/visual/preview",post(visual_preview))
        .route("/api/voices",get(voices))
        .route("/api/draft",post(enqueue_draft))
        .route("/api/doctor",get(doctor))
        .route("/api/videos",get(list_videos))
        .route("/api/videos/page",get(list_videos_page))
        .route("/api/videos/{id}",get(get_video).delete(delete_video))
        .route("/files/{id}/{name}",get(serve_video_file))
        .route("/files/assets/{name}",get(serve_output_asset))
        .route("/api/videos/{id}/translate",post(translate_video))
        .route("/api/videos/{id}/delete",post(delete_video))
        .route("/api/videos/{id}/approval",post(set_approval))
        .route("/api/videos/{id}/schedule",post(set_schedule))
        .route("/api/ideas",get(list_ideas).post(add_idea))
        .route("/api/ideas/{id}",axum::routing::delete(delete_idea))
        .route("/api/ideas/{id}/delete",post(delete_idea))
        .route("/api/ideas/clear",post(clear_ideas))
        .route("/api/learning",get(learning))
        .route("/api/learning/notes",post(save_learning))
        .route("/api/providers",get(provider_list))
        .route("/api/effects",get(effect_list))
        .route("/api/generate",post(generate))
        .route("/api/tts",post(synthesize))
        .route("/api/tts/status",get(tts_status))
        .route("/api/media/search",post(search_media))
        .route("/api/media/download",post(download_media)) 
        .route("/api/director",post(direct))
        .route("/api/render",post(render))
        .nest_service("/static", ServeDir::new(Path::new(env!("CARGO_MANIFEST_DIR")).join("web")))
        .nest_service("/assets", ServeDir::new(asset_dir))
        .nest_service("/character-assets", ServeDir::new(character_asset_dir.clone()))
        .nest_service("/library-assets", ServeDir::new(character_asset_dir))
        .route_layer(middleware::from_fn(require_studio_token))
        .with_state(state)
        .layer(TraceLayer::new_for_http());
    let listener=TcpListener::bind(address).await?;
    tracing::info!("Purffle Rust engine listening on http://{address}");
    axum::serve(listener,app).await?;
    Ok(())
}

#[cfg(test)]
mod publishing_intent_tests{
 use super::*;
 #[test]
 fn mcp_generation_never_inherits_global_upload_without_explicit_opt_in(){
  assert!(!should_upload(&json!({"_mcp_explicit_upload":true,"upload":false}),true));
  assert!(should_upload(&json!({"_mcp_explicit_upload":true,"upload":true}),false));
  assert!(should_upload(&json!({}),true));
  assert!(!should_upload(&json!({}),false));
 }
}

#[cfg(test)]
mod video_filter_tests {
 use super::*;
 #[test]
 fn video_filters_are_case_insensitive_and_combinable(){
  let video=json!({"title":"The Hidden Ocean","status":"rendered","style":"facts","language":"en"});
  let filter=VideoFilter{q:Some("hidden".into()),status:Some("rendered".into()),style:Some("FACTS".into()),language:Some("EN".into()),limit:Some(40),offset:Some(0)};
  assert!(video_filter_match(&video,&filter,"hidden"));
  assert!(!video_filter_match(&video,&filter,"desert"));
  let wrong=VideoFilter{status:Some("failed".into()),..filter};
  assert!(!video_filter_match(&video,&wrong,"hidden"));
 }
}

#[cfg(test)]
mod caption_format_tests {
    use super::*;
    #[test]
    fn caption_fonts_follow_script_language_and_region_tags() {
        assert_eq!(caption_font_for_language("hi-IN"), "Noto Sans Devanagari");
        assert_eq!(caption_font_for_language("ta"), "Noto Sans Tamil");
        assert_eq!(caption_font_for_language("ja-JP"), "Noto Sans JP");
        assert_eq!(caption_font_for_language("en-US"), "Anton");
    }
    #[test]
    fn ass_timestamp_uses_centisecond_precision() {
        assert_eq!(ass_timestamp(61.239), "0:01:01.24");
        assert_eq!(ass_timestamp(-2.0), "0:00:00.00");
    }
    #[test]
    fn ass_escape_prevents_override_tag_injection() {
        assert_eq!(ass_escape("safe {tag}\ntext"), "safe \\{tag\\} text");
    }
    #[test]
    fn srt_sidecar_keeps_word_order() {
        let words = vec![
            crate::timing::Word::new("First", 0.0, 0.3),
            crate::timing::Word::new("second.", 0.3, 0.8),
        ];
        let srt = captions_srt(&words, 2);
        assert!(srt.contains("First second."));
        assert!(srt.contains("00:00:00,000 --> 00:00:00,800"));
    }
 #[test]fn article_extraction_prefers_og_title_and_editorial_blocks(){
  let html=r#"<html><head><title>Old title | Publisher</title><meta property="og:title" content="Better article title"></head><body><header>Site header</header><nav>Menu item</nav><aside>Related links</aside><h1>A useful heading</h1><p>This is a sufficiently long paragraph explaining the main idea with details that belong in the article body.</p><footer>Copyright</footer></body></html>"#;
  let text=clean_article_html(html);
  assert!(text.starts_with("Article title: Better article title"));
  assert!(text.contains("A useful heading"));
  assert!(text.contains("main idea"));
  assert!(!text.contains("Menu item"));
  assert!(!text.contains("Related links"));
  assert!(!text.contains("Copyright"));
 }
 #[test]fn article_extraction_handles_meta_attribute_order_and_heading_only_pages(){
  let html=r#"<html><head><meta content="Metadata title" property="og:title"></head><body><h2>Section heading</h2><p>Enough readable article text that belongs in the page and explains the section.</p></body></html>"#;
  let text=clean_article_html(html);
  assert!(text.starts_with("Article title: Metadata title"));
  assert!(text.contains("Section heading"));
 }
 #[test]fn reddit_atom_source_extracts_post_title_and_body(){
  let xml=r#"<feed xmlns="http://www.w3.org/2005/Atom"><entry><title>TIL a surprising fact</title><content type="html">&lt;p&gt;A useful post body with enough readable detail.&lt;/p&gt;&lt;p&gt;submitted by /u/example on Reddit&lt;/p&gt;</content></entry></feed>"#;
  let prompt=parse_reddit_atom(xml,"https://www.reddit.com/r/todayilearned/comments/abc/post").unwrap();
  assert!(prompt.contains("Reddit story format"));
  assert!(prompt.contains("TIL a surprising fact"));
  assert!(prompt.contains("useful post body"));
  assert!(!prompt.contains("submitted by"));
 }
 #[test]fn reddit_atom_html_entities_are_decoded_and_tags_removed(){
  let xml=r#"<feed xmlns="http://www.w3.org/2005/Atom"><entry><title>Example &amp; test</title><content type="html">&lt;p&gt;A useful &amp; readable post body.&lt;/p&gt;</content></entry></feed>"#;
  let prompt=parse_reddit_atom(xml,"https://reddit.com/r/x/comments/a").unwrap();
  assert!(prompt.contains("Example & test"));
  assert!(prompt.contains("useful & readable post body"));
  assert!(!prompt.contains("&lt;p&gt;"));
 }
 #[test]fn reddit_atom_without_entry_returns_clear_error(){
  assert!(parse_reddit_atom("<feed></feed>","https://reddit.com/r/x/comments/a").unwrap_err().to_string().contains("no post entry"));
 }
 #[test]fn article_extraction_does_not_duplicate_repeated_blocks(){
  let html="<html><body><p>This is a repeated article paragraph that contains enough readable words to be included.</p><p>This is a repeated article paragraph that contains enough readable words to be included.</p></body></html>";
  let text=clean_article_html(html);
  assert_eq!(text.matches("repeated article paragraph").count(),1);
 }

}

#[cfg(test)]
mod clip_batch_limit_tests{
 use super::*;
 #[test]fn batch_count_never_exceeds_requested_or_video_capacity(){
  assert_eq!(clip_batch_limits(5,30.0,20.0,10),(5,5));
  assert_eq!(clip_batch_limits(10,9.0,9.0,10),(1,1));
 }
 #[test]fn idea_count_is_at_least_output_count_and_at_most_ten(){
  assert_eq!(clip_batch_limits(3,120.0,30.0,1),(3,3));
  assert_eq!(clip_batch_limits(3,120.0,30.0,99),(3,6));
 }
}

#[cfg(test)]
mod studio_surface_regression_tests{
 use super::*;
 const UI:&str=include_str!("../web/app.js");
 const CSS:&str=include_str!("../web/app.css");
 const HTML:&str=include_str!("../web/index.html");
 #[test]fn every_studio_static_api_used_by_the_browser_is_registered(){
  for path in ["/api/info","/api/options","/api/channel","/api/refresh","/api/growth",
   "/api/learning","/api/learning/notes","/api/learning/refresh","/api/youtube/auth","/api/jobs","/api/jobs/history",
   "/api/events","/api/make","/api/draft","/api/make-next","/api/clip","/api/3d/plan","/api/plan","/api/assets",
   "/api/voices","/api/doctor","/api/videos/page","/api/ideas","/api/tts/status"]{
   assert!(UI.contains(path),"Studio JS calls {path}, but it is missing from the UI bundle");
   assert!(include_str!("server.rs").contains(&format!(".route(\"{path}\"")),"Studio endpoint {path} is not registered");
  }
 }
 #[test]fn studio_dynamic_routes_and_file_mounts_match_browser_actions(){
  for path in ["/api/jobs/{id}","/api/jobs/{id}/cancel","/api/jobs/{id}/retry","/api/videos/{id}",
   "/api/videos/{id}/translate","/api/videos/{id}/approval","/api/videos/{id}/schedule",
   "/api/videos/{id}/delete","/api/upload/{id}","/api/ideas/{id}/delete"]{
   assert!(include_str!("server.rs").contains(&format!(".route(\"{path}\"")),"Missing dynamic Studio route {path}");
  }
  assert!(include_str!("server.rs").contains(".route(\"/files/{id}/{name}\""));
  assert!(include_str!("server.rs").contains(".route(\"/files/assets/{name}\""));
  assert!(include_str!("server.rs").contains(".nest_service(\"/static\""));
 }
 #[test]fn studio_shell_keeps_mobile_viewport_and_responsive_layout(){
  assert!(HTML.contains("name=\"viewport\""));
  assert!(HTML.contains("/static/app.css")&&HTML.contains("/static/app.js"));
  assert!(CSS.contains("@media (max-width: 520px)")||CSS.contains("@media(max-width:520px)"));
  assert!(CSS.contains("@media(max-width:760px)")||CSS.contains("@media (max-width: 760px)"));
 }
}
