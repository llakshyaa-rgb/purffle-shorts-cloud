use axum::{Json, Router, body::Body, extract::State, http::{Request, StatusCode}, middleware::{self, Next}, response::Response, routing::{get, post}};
use serde::Serialize;
use serde_json::{Value, json};
use std::{net::SocketAddr, sync::Arc, path::Path};
use tokio::net::TcpListener;
use tower_http::{trace::TraceLayer, services::ServeDir};
use crate::{config::EngineConfig, effects, generation::{GenerateRequest, GenerationEngine}, audio::{SpeechEngine, SpeechRequest}, media::{MediaClient,MediaSearch}, story::ScriptDocument, director, render::{RenderRequest,render as render_video}, providers, history::History, VERSION};

#[derive(Clone)]
struct AppState { config:Arc<EngineConfig>, generation:GenerationEngine, speech:SpeechEngine, media:MediaClient, history:History }
#[derive(Serialize)]
struct Health { status:&'static str,engine:&'static str,version:&'static str,workers:usize }
async fn require_studio_token(request: Request<Body>, next: Next)->Result<Response,(StatusCode,Json<Value>)>{
    let expected=std::env::var("STUDIO_TOKEN").unwrap_or_default();
    if !expected.is_empty() {
        let supplied=request.headers().get("X-Studio-Token").and_then(|v|v.to_str().ok()).unwrap_or("");
        if supplied != expected { return Err((StatusCode::FORBIDDEN,Json(json!({"error":"bad token"})))); }
    }
    Ok(next.run(request).await)
}
async fn studio_index()->axum::response::Html<String>{
    let html=include_str!("../web/index.html").replace("__TOKEN__", &std::env::var("STUDIO_TOKEN").unwrap_or_default()).replace("__VERSION__", VERSION);
    axum::response::Html(html)
}
async fn health(State(state):State<AppState>)->(StatusCode,Json<Health>){
    (StatusCode::OK,Json(Health{status:"ok",engine:"rust",version:VERSION,workers:state.config.worker_limit}))
}
async fn info(State(state):State<AppState>)->Json<Value>{
    let rows=state.history.recent(5000).unwrap_or_default();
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
        "upload":false,"learn_from_stats":state.config.boolean("LEARN_FROM_STATS"),
        "publish_to":state.config.list("PUBLISH_TO"),"privacy":state.config.string("PRIVACY").unwrap_or("private")
    }))
}
async fn list_videos(State(state):State<AppState>)->Json<Value>{
    Json(json!({"videos":state.history.recent(100).unwrap_or_default()}))
}
async fn get_video(State(state):State<AppState>,axum::extract::Path(id):axum::extract::Path<i64>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
    match state.history.get_video(id){Ok(Some(v))=>Ok(Json(v)),Ok(None)=>Err((StatusCode::NOT_FOUND,Json(json!({"error":"video not found"})))),Err(e)=>Err((StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))))}
}
async fn delete_video(State(state):State<AppState>,axum::extract::Path(id):axum::extract::Path<i64>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
    match state.history.delete_video(id){Ok(())=>Ok(Json(json!({"ok":true,"id":id}))),Err(e)=>Err((StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))))}
}
async fn list_ideas(State(state):State<AppState>)->Json<Value>{
    let ideas=state.history.ideas("pending",200).unwrap_or_default();
    Json(json!({"ideas":ideas.iter().map(|i|json!({"id":i.id,"subject":i.subject,"style":i.style,"notes":i.notes})).collect::<Vec<_>>()}))
}
async fn add_idea(State(state):State<AppState>,Json(v):Json<Value>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
    let subject=v.get("subject").and_then(Value::as_str).unwrap_or("").trim();
    if subject.is_empty(){return Err((StatusCode::BAD_REQUEST,Json(json!({"error":"subject is required"}))));}
    match state.history.add_idea(subject,v.get("style").and_then(Value::as_str).unwrap_or(""),v.get("notes").and_then(Value::as_str).unwrap_or("")){
        Ok(id)=>Ok(Json(json!({"ok":true,"id":id}))),Err(e)=>Err((StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))))}
}
async fn delete_idea(State(state):State<AppState>,axum::extract::Path(id):axum::extract::Path<i64>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
    match state.history.delete_idea(id){Ok(())=>Ok(Json(json!({"ok":true,"id":id}))),Err(e)=>Err((StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))))}
}
async fn learning(State(state):State<AppState>)->Json<Value>{
    let notes=state.history.get_meta("learning_notes").ok().flatten().unwrap_or_default();
    let rows=state.history.recent(1000).unwrap_or_default();
    let uploaded=rows.iter().filter(|v|v.get("youtube_id").and_then(Value::as_str).is_some_and(|s|!s.is_empty())).count();
    let with_stats=rows.iter().filter(|v|v.get("views").and_then(Value::as_i64).unwrap_or(0)>0).count();
    let with_retention=rows.iter().filter(|v|v.get("average_view_percentage").and_then(Value::as_f64).unwrap_or(0.0)>0.0).count();
    Json(json!({"notes":notes,"manual_notes":notes,"enabled":state.config.boolean("LEARN_FROM_STATS"),
        "tracked_videos":uploaded,"videos_with_stats":with_stats,"videos_with_retention":with_retention,
        "mature_videos":with_stats,"stats_updated":0,"updated_at":null,"calibration":null}))
}
async fn save_learning(State(state):State<AppState>,Json(v):Json<Value>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
    let notes=v.get("notes").and_then(Value::as_str).unwrap_or("");
    match state.history.set_meta("learning_notes",Some(notes)){Ok(())=>Ok(Json(json!({"ok":true,"notes":notes}))),Err(e)=>Err((StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))))}
}
async fn channel(State(state):State<AppState>)->Json<Value>{
    let rows=state.history.recent(1000).unwrap_or_default();
    let report=crate::analytics::report(&rows);
    let mut videos=rows.iter().filter(|v|v.get("youtube_id").and_then(Value::as_str).is_some_and(|s|!s.is_empty())).cloned().collect::<Vec<_>>();
    videos.sort_by(|a,b|b.get("views").and_then(Value::as_i64).unwrap_or(0).cmp(&a.get("views").and_then(Value::as_i64).unwrap_or(0)));
    let by_style=report.get("styles").and_then(Value::as_array).cloned().unwrap_or_default().into_iter().map(|v|json!({
        "style":v.get("style").cloned().unwrap_or(json!("auto")),
        "avg_views":v.get("average_views").cloned().unwrap_or(json!(0))
    })).collect::<Vec<_>>();
    Json(json!({"connected":false,"synced":null,"engine":"rust","videos":videos,"by_style":by_style,
        "calibration":null,"message":"YouTube OAuth sync and publishing are not yet implemented in the Rust engine. Showing locally recorded upload metadata only."}))
}
async fn growth(State(state):State<AppState>)->Json<Value>{
    let rows=state.history.recent(1000).unwrap_or_default();
    Json(crate::analytics::report(&rows))
}
async fn stats(State(state):State<AppState>)->Json<Value>{
    Json(json!({"videos":state.history.recent(500).unwrap_or_default().len(),"by_status":state.history.stats().unwrap_or_default()}))
}
async fn jobs()->Json<Value>{Json(json!([]))}
async fn doctor(State(state):State<AppState>)->Json<Value>{
    let ffmpeg=std::process::Command::new("ffmpeg").arg("-version").output().ok();
    let ffmpeg_ok=ffmpeg.as_ref().map(|o|o.status.success()).unwrap_or(false);
    let ffmpeg_version=ffmpeg.and_then(|o|String::from_utf8(o.stdout).ok()).and_then(|v|v.lines().next().map(str::to_owned)).unwrap_or_else(||"not found".into());
    Json(json!({"engine":"rust","version":VERSION,"checks":[{"ok":true,"label":"Rust engine","detail":VERSION},{"ok":ffmpeg_ok,"label":"FFmpeg","detail":ffmpeg_version},{"ok":state.config.cloudflare_account_id.is_some() && state.config.cloudflare_api_token.is_some(),"label":"Cloudflare Images","detail":state.config.cloudflare_image_model},{"ok":std::env::var("PEXELS_API_KEY").is_ok() || std::env::var("PIXABAY_API_KEY").is_ok(),"label":"Stock footage","detail":"Pexels / Pixabay keys are optional; Wikimedia Commons is also searched"}] ,"settings":state.config.public_settings()}))
}
async fn provider_list()->Json<Value>{
    let presets=providers::PRESETS.iter().map(|p|json!({"name":p.name,"label":p.label,"default_model":p.default_model,"kind":p.kind,"local":p.local})).collect::<Vec<_>>();
    Json(json!({"providers":presets,"configured":providers::available_provider_names()}))
}
async fn effect_list()->Json<Value>{Json(json!({"count":120,"effects":effects::library()}))}
async fn generate(State(state):State<AppState>,Json(request):Json<GenerateRequest>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
    match state.generation.generate(request).await{
        Ok(project)=>Ok(Json(serde_json::to_value(project).unwrap_or_else(|_|json!({"error":"serialization failed"})))),
        Err(error)=>{tracing::error!("generation request failed: {error:#}");Err((StatusCode::BAD_GATEWAY,Json(json!({"error":format!("{error:#}")}))))}
    }
}
async fn synthesize(State(state):State<AppState>,Json(request):Json<SpeechRequest>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
    let out=Path::new(state.config.string("OUTPUT_DIR").unwrap_or("output_videos")).join("audio");
    match state.speech.synthesize(request,&out).await{
        Ok(result)=>Ok(Json(serde_json::to_value(result).unwrap_or_else(|_|json!({"error":"serialization failed"})))),
        Err(error)=>{tracing::error!("speech synthesis failed: {error:#}");Err((StatusCode::BAD_GATEWAY,Json(json!({"error":format!("{error:#}")}))))}
    }
}
async fn direct(Json(script):Json<ScriptDocument>)->Json<Value>{ Json(json!({"scenes":director::direct(&script)})) }
async fn render(State(_state):State<AppState>,Json(request):Json<RenderRequest>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
    match render_video(request).await { Ok(result)=>Ok(Json(json!(result))),Err(error)=>{tracing::error!("render failed: {error:#}");Err((StatusCode::BAD_GATEWAY,Json(json!({"error":format!("{error:#}")}))))} }
}
async fn download_media(State(state):State<AppState>,Json(v):Json<Value>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
    let url=v.get("url").and_then(Value::as_str).unwrap_or("");
    let dir=Path::new(state.config.string("OUTPUT_DIR").unwrap_or("output_videos")).join("assets");
    match state.media.download(url,&dir).await {Ok(path)=>Ok(Json(json!({"ok":true,"path":path}))),Err(e)=>Err((StatusCode::BAD_GATEWAY,Json(json!({"error":format!("{e:#}")}))))}
}
async fn search_media(State(state):State<AppState>,Json(request):Json<MediaSearch>)->Result<Json<Value>,(StatusCode,Json<Value>)>{
    match state.media.search(request).await{
        Ok(items)=>Ok(Json(json!({"items":items,"count":items.len()}))),
        Err(error)=>{tracing::error!("media search failed: {error:#}");Err((StatusCode::BAD_GATEWAY,Json(json!({"error":format!("{error:#}")}))))}
    }
}
pub async fn serve(host:&str,port:u16,config:EngineConfig)->anyhow::Result<()>{
    let address:SocketAddr=format!("{host}:{port}").parse()?;
    let config=Arc::new(config);
    let generation=GenerationEngine::new(config.clone())?;
    let speech=SpeechEngine::new((*config).clone())?;
    let media=MediaClient::new(config.http_timeout())?;
    let history_path=Path::new(config.string("DATA_DIR").unwrap_or(".purffle_assets")).join("history.db");
    let history=History::open(&history_path)?;
    let state=AppState{config,generation,speech,media,history};
    let app=Router::new()
        .route("/",get(studio_index))
        .route("/health",get(health))
        .route("/api/info",get(info))
        .route("/api/options",get(provider_list))
        .route("/api/channel",get(channel))
        .route("/api/stats",get(stats))
        .route("/api/growth",get(growth))
        .route("/api/jobs",get(jobs))
        .route("/api/doctor",get(doctor))
        .route("/api/videos",get(list_videos))
        .route("/api/videos/{id}",get(get_video).delete(delete_video))
        .route("/api/ideas",get(list_ideas).post(add_idea))
        .route("/api/ideas/{id}",axum::routing::delete(delete_idea))
        .route("/api/ideas/{id}/delete",post(delete_idea))
        .route("/api/learning",get(learning))
        .route("/api/learning/notes",post(save_learning))
        .route("/api/providers",get(provider_list))
        .route("/api/effects",get(effect_list))
        .route("/api/generate",post(generate))
        .route("/api/tts",post(synthesize))
        .route("/api/media/search",post(search_media))
        .route("/api/media/download",post(download_media)) 
        .route("/api/director",post(direct))
        .route("/api/render",post(render))
        .nest_service("/static", ServeDir::new("rust/web"))
        .route_layer(middleware::from_fn(require_studio_token))
        .with_state(state)
        .layer(TraceLayer::new_for_http());
    let listener=TcpListener::bind(address).await?;
    tracing::info!("Purffle Rust engine listening on http://{address}");
    axum::serve(listener,app).await?;
    Ok(())
}
