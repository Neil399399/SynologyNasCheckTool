//! Serves the backup status API and the built dashboard.

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use axum::extract::{ConnectInfo, Path, Request, State};
use axum::http::uri::Authority;
use axum::http::{StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use chrono::Utc;
use serde::Serialize;
use serde_json::{Value, json};
use synology_nas_check::collector::Collector;
use synology_nas_check::config::Config;
use synology_nas_check::connections::{Input, Refusal};
use tower_http::services::ServeDir;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> ExitCode {
    // May set DATABASE_URL, and the passwords for the import of old [[nas]] entries.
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
    let database_url = std::env::var("DATABASE_URL")
        .ok()
        .filter(|url| !url.is_empty());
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
    let api = Router::new()
        .route("/backups", get(backups))
        .route("/refresh", post(refresh))
        .route("/connections", post(add_connection))
        .route("/connections/batch", post(add_connections))
        .route(
            "/connections/{id}",
            put(update_connection).delete(remove_connection),
        )
        .layer(middleware::from_fn(check_host))
        .with_state(Collector::start(config, database_url.as_deref()).await?);
    let app = Router::new()
        .route("/healthz", get(async || Json(json!({"healthz": "ok"}))))
        .nest("/api/v1", api)
        .fallback_service(ServeDir::new(web_dir))
        .layer(middleware::from_fn(check_peer));
    tracing::info!("listening on http://{listen}");
    let app = app.into_make_service_with_connect_info::<SocketAddr>();
    axum::serve(listener, app).await?;
    Ok(())
}

/// There is no login, so the dashboard never answers the internet, even if a
/// firewall or router lets a request through.
async fn check_peer(
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    request: Request,
    next: Next,
) -> Response {
    if is_lan(peer.ip()) {
        next.run(request).await
    } else {
        fail(StatusCode::FORBIDDEN, "peer_not_allowed")
    }
}

fn is_lan(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
    }
}

/// Without a login, only people at this computer may change connections.
fn can_edit(peer: SocketAddr) -> bool {
    peer.ip().to_canonical().is_loopback()
}

/// Stops DNS rebinding: a website whose name suddenly points to this computer could
/// otherwise use the API from the visitor's browser.
async fn check_host(request: Request, next: Next) -> Response {
    let host = request.headers().get(header::HOST);
    let allowed = host
        .and_then(|host| host.to_str().ok())
        .and_then(|host| host.parse::<Authority>().ok())
        .is_some_and(|host| {
            let host = host.host();
            let ip = host.trim_start_matches('[').trim_end_matches(']');
            host == "localhost" || ip.parse::<IpAddr>().is_ok()
        });
    if allowed {
        next.run(request).await
    } else {
        fail(StatusCode::FORBIDDEN, "host_not_allowed")
    }
}

/// Same envelope as the Hephaestus API.
fn ok(data: impl Serialize) -> Json<Value> {
    Json(json!({"code": 200, "msg": "ok", "data": data}))
}

async fn backups(
    State(collector): State<Arc<Collector>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
) -> Json<Value> {
    ok(collector.overview(Utc::now().timestamp(), can_edit(peer)))
}

async fn refresh(State(collector): State<Arc<Collector>>) -> Json<Value> {
    collector.refresh();
    ok(Value::Null)
}

fn fail(status: StatusCode, key: &str) -> Response {
    let body = json!({"code": status.as_u16(), "msg": key});
    (status, Json(body)).into_response()
}

/// The change only runs if it is awaited, so not for people who may not edit.
async fn change(peer: SocketAddr, work: impl Future<Output = Result<(), Refusal>>) -> Response {
    if !can_edit(peer) {
        return fail(StatusCode::FORBIDDEN, "edit_disabled");
    }
    match work.await {
        Ok(()) => ok(Value::Null).into_response(),
        Err(Refusal::Invalid(key)) => fail(StatusCode::BAD_REQUEST, key),
        Err(Refusal::Rows(rows)) => {
            let body = json!({"code": 400, "msg": "rows_invalid", "data": rows});
            (StatusCode::BAD_REQUEST, Json(body)).into_response()
        }
        Err(Refusal::NotFound) => fail(StatusCode::NOT_FOUND, "not_found"),
        Err(Refusal::Storage(error)) => {
            tracing::error!("{error}");
            fail(StatusCode::INTERNAL_SERVER_ERROR, "save_failed")
        }
    }
}

async fn add_connection(
    State(collector): State<Arc<Collector>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(input): Json<Input>,
) -> Response {
    change(peer, collector.add(input)).await
}

async fn add_connections(
    State(collector): State<Arc<Collector>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(inputs): Json<Vec<Input>>,
) -> Response {
    change(peer, collector.add_all(inputs)).await
}

async fn update_connection(
    State(collector): State<Arc<Collector>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Path(id): Path<u64>,
    Json(input): Json<Input>,
) -> Response {
    change(peer, collector.update(id, input)).await
}

async fn remove_connection(
    State(collector): State<Arc<Collector>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Path(id): Path<u64>,
) -> Response {
    change(peer, collector.remove(id)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lan_may_look_but_only_this_computer_may_edit() {
        let peer = |ip: &str| SocketAddr::new(ip.parse().unwrap(), 50000);
        for ip in ["127.0.0.1", "::1", "::ffff:127.0.0.1"] {
            assert!(is_lan(peer(ip).ip()) && can_edit(peer(ip)), "{ip}");
        }
        for ip in ["192.168.0.20", "10.1.2.3", "::ffff:192.168.0.20", "fe80::1"] {
            assert!(is_lan(peer(ip).ip()) && !can_edit(peer(ip)), "{ip}");
        }
        for ip in ["8.8.8.8", "172.32.0.1", "::ffff:8.8.8.8", "2001:4860::1"] {
            assert!(!is_lan(peer(ip).ip()) && !can_edit(peer(ip)), "{ip}");
        }
    }
}
