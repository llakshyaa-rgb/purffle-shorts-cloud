use axum::{Json, Router, extract::State, http::StatusCode, routing::get};
use serde::Serialize;
use std::{net::SocketAddr, sync::Arc};
use tokio::net::TcpListener;
use tower_http::trace::TraceLayer;
use crate::{config::EngineConfig, VERSION};

#[derive(Clone)]
struct AppState { config: Arc<EngineConfig> }

#[derive(Serialize)]
struct Health { status: &'static str, engine: &'static str, version: &'static str, workers: usize }

async fn health(State(state): State<AppState>) -> (StatusCode, Json<Health>) {
    (StatusCode::OK, Json(Health {
        status: "ok", engine: "rust", version: VERSION, workers: state.config.worker_limit,
    }))
}

pub async fn serve(host: &str, port: u16, config: EngineConfig) -> anyhow::Result<()> {
    let address: SocketAddr = format!("{host}:{port}").parse()?;
    let state = AppState { config: Arc::new(config) };
    let app = Router::new().route("/health", get(health)).with_state(state).layer(TraceLayer::new_for_http());
    let listener = TcpListener::bind(address).await?;
    tracing::info!("Purffle Rust engine listening on http://{address}");
    axum::serve(listener, app).await?;
    Ok(())
}
