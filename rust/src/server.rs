use axum::{Json, Router, extract::State, http::StatusCode, routing::{get, post}};
use serde::Serialize;
use serde_json::{Value, json};
use std::{net::SocketAddr, sync::Arc, path::Path};
use tokio::net::TcpListener;
use tower_http::{trace::TraceLayer, services::ServeDir};
use crate::{config::EngineConfig, effects, generation::{GenerateRequest, GenerationEngine}, audio::{SpeechEngine, SpeechRequest}, media::{MediaClient,MediaSearch}, story::ScriptDocument, director, render::{RenderRequest,render as render_video}, providers, VERSION};

#[derive(Clone)]
struct AppState { config:Arc<EngineConfig>, generation:GenerationEngine, speech:SpeechEngine, media:MediaClient }
#[derive(Serialize)]
struct Health { status:&'static str,engine:&'static str,version:&'static str,workers:usize }
async fn studio_index()->axum::response::Html<String>{
    let html=include_str!("../web/index.html").replace("__TOKEN__", &std::env::var("STUDIO_TOKEN").unwrap_or_default()).replace("__VERSION__", VERSION);
    axum::response::Html(html)
}
async fn health(State(state):State<AppState>)->(StatusCode,Json<Health>){
    (StatusCode::OK,Json(Health{status:"ok",engine:"rust",version:VERSION,workers:state.config.worker_limit}))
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
    let state=AppState{config,generation,speech,media};
    let app=Router::new()
        .route("/",get(studio_index))
        .route("/health",get(health))
        .route("/api/providers",get(provider_list))
        .route("/api/effects",get(effect_list))
        .route("/api/generate",post(generate))
        .route("/api/tts",post(synthesize))
        .route("/api/media/search",post(search_media)) 
        .route("/api/director",post(direct))
        .route("/api/render",post(render))
        .nest_service("/static", ServeDir::new("rust/web"))
        .with_state(state)
        .layer(TraceLayer::new_for_http());
    let listener=TcpListener::bind(address).await?;
    tracing::info!("Purffle Rust engine listening on http://{address}");
    axum::serve(listener,app).await?;
    Ok(())
}
