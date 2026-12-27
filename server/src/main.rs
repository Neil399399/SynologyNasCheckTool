//! Serves the backup status API and the built dashboard.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use axum::extract::State;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::Utc;
use serde::Serialize;
use serde_json::{Value, json};
use synology_nas_check::collector::Collector;
use synology_nas_check::config::Config;
use tower_http::services::ServeDir;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> ExitCode {
    // A broken .env would otherwise only show up as missing passwords.
    let dotenv = dotenvy::dotenv();
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();
    if let Err(error) = dotenv
        && !error.not_found()
    {
        tracing::error!("cannot read .env: {}", describe(&error));
        return ExitCode::FAILURE;
    }
    match serve().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("{error}");
            ExitCode::FAILURE
        }
    }
}

/// The error's own text quotes the line, which may hold a password.
fn describe(error: &dotenvy::Error) -> String {
    match error {
        dotenvy::Error::LineParse(_, _) => "a line has invalid syntax".into(),
        other => other.to_string(),
    }
}

async fn serve() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::var_os("NAS_CONFIG").map_or("config.toml".into(), PathBuf::from);
    let config = Config::load(&path)?;
    let (listen, web_dir) = (config.listen, config.web_dir.clone());
    if !web_dir.join("index.html").is_file() {
        tracing::warn!(
            "no dashboard in {}; run `yarn build` in web/",
            web_dir.display()
        );
    }

    let listener = tokio::net::TcpListener::bind(listen)
        .await
        .map_err(|e| format!("cannot listen on {listen}: {e}"))?;
    let collector = Arc::new(Collector::new(config));
    collector.start();
    let app = Router::new()
        .route("/healthz", get(async || Json(json!({"healthz": "ok"}))))
        .route("/api/v1/backups", get(backups))
        .route("/api/v1/refresh", post(refresh))
        .fallback_service(ServeDir::new(web_dir))
        .with_state(collector);
    tracing::info!("listening on http://{listen}");
    axum::serve(listener, app).await?;
    Ok(())
}

/// Same envelope as the Hephaestus API.
fn ok(data: impl Serialize) -> Json<Value> {
    Json(json!({"code": 200, "msg": "ok", "data": data}))
}

async fn backups(State(collector): State<Arc<Collector>>) -> Json<Value> {
    ok(collector.overview(Utc::now().timestamp()))
}

async fn refresh(State(collector): State<Arc<Collector>>) -> Json<Value> {
    collector.refresh();
    ok(Value::Null)
}
