//! Serves the backup status API and the built dashboard.

use std::net::{IpAddr, SocketAddr};
use std::path::{self, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use axum::extract::{ConnectInfo, Extension, FromRef, Path, Request, State};
use axum::http::uri::Authority;
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use chrono::Utc;
use serde::Serialize;
use serde_json::{Value, json};
use synology_nas_check::auth::{
    self, Account, AccountChange, Auth, Credentials, NewAccount, PasswordChange, Role, SESSION_DAYS,
};
use synology_nas_check::collector::Collector;
use synology_nas_check::config::Config;
use synology_nas_check::connections::{Input, Refusal};
use tower_http::services::ServeDir;
use tracing_subscriber::EnvFilter;

const SESSION_COOKIE: &str = "nas_session";

#[derive(Clone)]
struct App {
    collector: Arc<Collector>,
    auth: Arc<Auth>,
}

impl FromRef<App> for Arc<Collector> {
    fn from_ref(app: &App) -> Self {
        Arc::clone(&app.collector)
    }
}

impl FromRef<App> for Arc<Auth> {
    fn from_ref(app: &App) -> Self {
        Arc::clone(&app.auth)
    }
}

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
    let collector = Collector::start(config, database_url.as_deref()).await?;
    let app = App {
        auth: Arc::new(Auth::new(collector.database())),
        collector,
    };
    let app = router(app, &web_dir).into_make_service_with_connect_info::<SocketAddr>();
    tracing::info!("listening on http://{listen}");
    axum::serve(listener, app).await?;
    Ok(())
}

fn router(app: App, web_dir: &path::Path) -> Router {
    let accounts = Router::new()
        .route("/accounts", get(accounts).post(add_account))
        .route("/accounts/{id}", put(update_account).delete(remove_account))
        .layer(middleware::from_fn(check_admin));
    let api = Router::new()
        .route("/backups", get(backups))
        .route("/refresh", post(refresh))
        .route("/connections", post(add_connection))
        .route("/connections/batch", post(add_connections))
        .route(
            "/connections/{id}",
            put(update_connection).delete(remove_connection),
        )
        .route("/password", put(change_password))
        .merge(accounts)
        .layer(middleware::from_fn_with_state(app.clone(), check_login))
        .route("/session", get(session).post(login).delete(logout))
        .route("/account", post(create_account))
        .layer(middleware::from_fn(check_host))
        .with_state(app);
    Router::new()
        .route("/healthz", get(async || Json(json!({"healthz": "ok"}))))
        .nest("/api/v1", api)
        .fallback_service(ServeDir::new(web_dir))
        .layer(middleware::from_fn(check_peer))
}

/// The dashboard never answers the internet, even if a firewall or router lets a
/// request through.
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

fn is_this_computer(peer: SocketAddr) -> bool {
    peer.ip().to_canonical().is_loopback()
}

/// Who is asking. `None` only without a database, because there are no accounts then.
type User = Option<Account>;

/// Without accounts, only people at this computer may change connections.
fn can_edit(user: &User, peer: SocketAddr) -> bool {
    match user {
        Some(account) => account.role == Role::Admin,
        None => is_this_computer(peer),
    }
}

async fn check_admin(Extension(user): Extension<User>, request: Request, next: Next) -> Response {
    match user {
        Some(account) if account.role == Role::Admin => next.run(request).await,
        _ => fail(StatusCode::FORBIDDEN, "admin_only"),
    }
}

async fn check_login(
    State(auth): State<Arc<Auth>>,
    headers: HeaderMap,
    mut request: Request,
    next: Next,
) -> Response {
    let mut user: User = None;
    if auth.enabled() {
        match current_account(&auth, &headers).await {
            Ok(Some(account)) => user = Some(account),
            Ok(None) => return fail(StatusCode::UNAUTHORIZED, "login_required"),
            Err(error) => return refused(error),
        }
    }
    request.extensions_mut().insert(user);
    next.run(request).await
}

fn session_token(headers: &HeaderMap) -> Option<&str> {
    let cookies = headers.get_all(header::COOKIE).into_iter();
    cookies
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|cookie| cookie.trim().split_once('='))
        .find_map(|(name, value)| (name == SESSION_COOKIE).then_some(value))
}

async fn current_account(auth: &Auth, headers: &HeaderMap) -> Result<User, auth::Refusal> {
    match session_token(headers) {
        Some(token) => auth.account(token).await,
        None => Ok(None),
    }
}

fn refused(refusal: auth::Refusal) -> Response {
    match refusal {
        auth::Refusal::Invalid(key) => fail(StatusCode::BAD_REQUEST, key),
        auth::Refusal::TooMany => fail(StatusCode::TOO_MANY_REQUESTS, "too_many_attempts"),
        error => {
            tracing::error!("{error}");
            fail(StatusCode::INTERNAL_SERVER_ERROR, "database_failed")
        }
    }
}

/// Not marked `Secure`, because the dashboard is served over plain HTTP.
fn with_cookie(token: &str, max_age: i64) -> Response {
    let cookie =
        format!("{SESSION_COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={max_age}");
    ([(header::SET_COOKIE, cookie)], ok(Value::Null)).into_response()
}

/// What the page needs to choose between the dashboard, the login and the setup.
async fn session(
    State(auth): State<Arc<Auth>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    if !auth.enabled() {
        return ok(json!({"login": false})).into_response();
    }
    let state = async {
        let account = current_account(&auth, &headers).await?;
        let setup = account.is_none() && !auth.has_account().await?;
        Ok(json!({
            "login": true, "account": account,
            "setup": setup, "can_setup": is_this_computer(peer),
        }))
    };
    state
        .await
        .map_or_else(refused, |state| ok(state).into_response())
}

async fn login(
    State(auth): State<Arc<Auth>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(input): Json<Credentials>,
) -> Response {
    match auth.login(input, peer.ip().to_canonical()).await {
        Ok(token) => with_cookie(&token, i64::from(SESSION_DAYS) * 24 * 3600),
        Err(refusal) => refused(refusal),
    }
}

async fn logout(State(auth): State<Arc<Auth>>, headers: HeaderMap) -> Response {
    if let Some(token) = session_token(&headers)
        && let Err(refusal) = auth.logout(token).await
    {
        return refused(refusal);
    }
    with_cookie("", 0)
}

async fn accounts(State(auth): State<Arc<Auth>>) -> Response {
    let accounts = auth.accounts().await;
    accounts.map_or_else(refused, |list| ok(list).into_response())
}

fn done(result: Result<(), auth::Refusal>) -> Response {
    result.map_or_else(refused, |()| ok(Value::Null).into_response())
}

async fn add_account(State(auth): State<Arc<Auth>>, Json(input): Json<NewAccount>) -> Response {
    done(auth.add(input).await)
}

async fn update_account(
    State(auth): State<Arc<Auth>>,
    Path(id): Path<i64>,
    Json(input): Json<AccountChange>,
) -> Response {
    done(auth.update(id, input).await)
}

async fn remove_account(State(auth): State<Arc<Auth>>, Path(id): Path<i64>) -> Response {
    done(auth.remove(id).await)
}

async fn change_password(
    State(auth): State<Arc<Auth>>,
    Extension(user): Extension<User>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(input): Json<PasswordChange>,
) -> Response {
    let (Some(account), Some(token)) = (user, session_token(&headers)) else {
        return fail(StatusCode::BAD_REQUEST, "login_disabled");
    };
    let peer = peer.ip().to_canonical();
    done(auth.change_password(&account, token, input, peer).await)
}

/// Otherwise anyone in the network could claim the dashboard before its owner.
async fn create_account(
    State(auth): State<Arc<Auth>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(input): Json<Credentials>,
) -> Response {
    if !is_this_computer(peer) {
        return fail(StatusCode::FORBIDDEN, "setup_elsewhere");
    }
    done(auth.create_first(input).await)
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
    Extension(user): Extension<User>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
) -> Json<Value> {
    ok(collector.overview(Utc::now().timestamp(), can_edit(&user, peer)))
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
async fn change(
    user: User,
    peer: SocketAddr,
    work: impl Future<Output = Result<(), Refusal>>,
) -> Response {
    if !can_edit(&user, peer) {
        let reason = user.map_or("edit_disabled", |_| "admin_only");
        return fail(StatusCode::FORBIDDEN, reason);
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
    Extension(user): Extension<User>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(input): Json<Input>,
) -> Response {
    change(user, peer, collector.add(input)).await
}

async fn add_connections(
    State(collector): State<Arc<Collector>>,
    Extension(user): Extension<User>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(inputs): Json<Vec<Input>>,
) -> Response {
    change(user, peer, collector.add_all(inputs)).await
}

async fn update_connection(
    State(collector): State<Arc<Collector>>,
    Extension(user): Extension<User>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Path(id): Path<u64>,
    Json(input): Json<Input>,
) -> Response {
    change(user, peer, collector.update(id, input)).await
}

async fn remove_connection(
    State(collector): State<Arc<Collector>>,
    Extension(user): Extension<User>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Path(id): Path<u64>,
) -> Response {
    change(user, peer, collector.remove(id)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peers() {
        let peer = |ip: &str| SocketAddr::new(ip.parse().unwrap(), 50000);
        for ip in ["127.0.0.1", "::1", "::ffff:127.0.0.1"] {
            assert!(is_lan(peer(ip).ip()) && is_this_computer(peer(ip)), "{ip}");
        }
        for ip in ["192.168.0.20", "10.1.2.3", "::ffff:192.168.0.20", "fe80::1"] {
            assert!(is_lan(peer(ip).ip()) && !is_this_computer(peer(ip)), "{ip}");
        }
        for ip in ["8.8.8.8", "172.32.0.1", "::ffff:8.8.8.8", "2001:4860::1"] {
            assert!(!is_lan(peer(ip).ip()), "{ip}");
        }
        // Without accounts, the network may look but not edit.
        assert!(can_edit(&None, peer("127.0.0.1")) && !can_edit(&None, peer("192.168.0.20")));
    }

    async fn start(name: &str, database_url: Option<&str>) -> (String, PathBuf) {
        let dir = std::env::temp_dir().join(format!("nas-http-{name}-{}", std::process::id()));
        let config = Config {
            data_dir: dir.clone(),
            ..Config::default()
        };
        let collector = Collector::start(config, database_url).await.unwrap();
        let app = App {
            auth: Arc::new(Auth::new(collector.database())),
            collector,
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/api/v1", listener.local_addr().unwrap());
        let service = router(app, &dir).into_make_service_with_connect_info::<SocketAddr>();
        tokio::spawn(async { axum::serve(listener, service).await });
        (url, dir)
    }

    async fn send(request: reqwest::RequestBuilder) -> (u16, Value) {
        let response = request.send().await.unwrap();
        (response.status().as_u16(), response.json().await.unwrap())
    }

    #[tokio::test]
    async fn no_login_without_a_database() {
        let (url, dir) = start("file", None).await;
        let client = reqwest::Client::new();
        let (_, body) = send(client.get(format!("{url}/session"))).await;
        assert_eq!(body["data"], json!({"login": false}));
        let (status, body) = send(client.get(format!("{url}/backups"))).await;
        assert!(status == 200 && body["data"]["can_edit"] == true);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Needs a database without accounts, see `connections.rs`.
    #[tokio::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn everything_needs_the_login() {
        let database = std::env::var("TEST_DATABASE_URL").unwrap();
        let (url, dir) = start("database", Some(&database)).await;
        let new = || {
            reqwest::Client::builder()
                .cookie_store(true)
                .build()
                .unwrap()
        };
        let (client, stranger) = (new(), new());
        let account = |name: &str, password: &str| json!({"name": name, "password": password});
        let post = |client: &reqwest::Client, path: &str, body: Value| {
            client.post(format!("{url}/{path}")).json(&body)
        };

        let (_, body) = send(client.get(format!("{url}/session"))).await;
        assert!(body["data"]["setup"] == true && body["data"]["can_setup"] == true);
        let (_, body) = send(post(&client, "account", account("Neil", "short"))).await;
        assert_eq!(body["msg"], "password_short");
        let created = send(post(&client, "account", account("Neil", "long enough"))).await;
        assert_eq!(created.0, 200);
        let (_, body) = send(post(&client, "account", account("Other", "long enough"))).await;
        assert_eq!(body["msg"], "account_exists");

        for (name, password) in [("Neil", "wrong password"), ("Nobody", "long enough")] {
            let (status, body) = send(post(&client, "session", account(name, password))).await;
            assert!(status == 400 && body["msg"] == "login_failed", "{name}");
        }
        assert_eq!(send(client.get(format!("{url}/backups"))).await.0, 401);
        let entered = send(post(&client, "session", account("neil", "long enough"))).await;
        assert_eq!(entered.0, 200);
        let (_, body) = send(client.get(format!("{url}/session"))).await;
        assert_eq!(body["data"]["account"]["name"], "Neil");
        assert_eq!(body["data"]["account"]["role"], "admin");
        let (status, body) = send(client.get(format!("{url}/backups"))).await;
        assert!(status == 200 && body["data"]["can_edit"] == true);

        for request in [
            stranger.get(format!("{url}/backups")),
            stranger.post(format!("{url}/refresh")),
            post(&stranger, "connections", json!({})),
            post(&stranger, "connections/batch", json!([])),
            stranger
                .put(format!("{url}/connections/1"))
                .json(&json!({})),
            stranger.delete(format!("{url}/connections/1")),
            stranger.get(format!("{url}/accounts")),
            post(&stranger, "accounts", json!({})),
            stranger.put(format!("{url}/accounts/1")).json(&json!({})),
            stranger.delete(format!("{url}/accounts/1")),
            stranger.put(format!("{url}/password")).json(&json!({})),
        ] {
            let (status, body) = send(request).await;
            assert!(status == 401 && body["msg"] == "login_required");
        }

        // An old cookie must not work after the logout.
        let login = post(&stranger, "session", account("Neil", "long enough"));
        let cookie = login.send().await.unwrap().headers()["set-cookie"].clone();
        assert!(
            cookie
                .to_str()
                .unwrap()
                .contains("HttpOnly; SameSite=Strict")
        );
        assert_eq!(send(stranger.delete(format!("{url}/session"))).await.0, 200);
        let old = new().get(format!("{url}/backups")).header("cookie", cookie);
        assert_eq!(send(old).await.0, 401);
        assert_eq!(send(client.get(format!("{url}/backups"))).await.0, 200);

        // Accounts and what each role may do.
        let person =
            |name: &str, role: &str| json!({"name": name, "password": "long enough", "role": role});
        let (_, body) = send(post(&client, "accounts", person("NEIL", "maintainer"))).await;
        assert_eq!(body["msg"], "name_used");
        let unknown_role = post(&client, "accounts", person("X", "root"));
        assert_eq!(unknown_role.send().await.unwrap().status(), 422);
        let added = send(post(&client, "accounts", person("Mia", "maintainer"))).await;
        assert_eq!(added.0, 200);
        let (_, body) = send(client.get(format!("{url}/accounts"))).await;
        let id = |name: &str| {
            let list = body["data"].as_array().unwrap();
            list.iter().find(|a| a["name"] == name).unwrap()["id"].clone()
        };
        let (neil, mia) = (id("Neil"), id("Mia"));
        assert!(!body.to_string().contains("argon2"));

        let maintainer = new();
        send(post(&maintainer, "session", account("Mia", "long enough"))).await;
        let (status, body) = send(maintainer.get(format!("{url}/backups"))).await;
        assert!(status == 200 && body["data"]["can_edit"] == false);
        assert_eq!(send(maintainer.post(format!("{url}/refresh"))).await.0, 200);
        let nas = json!({"company": "A", "type": "lan", "address": "127.0.0.1",
            "port": 1, "user": "u", "password": "p"});
        let role = |role: &str, password: &str| json!({"role": role, "password": password});
        for request in [
            post(&maintainer, "connections", nas.clone()),
            post(&maintainer, "connections/batch", json!([nas])),
            maintainer.put(format!("{url}/connections/1")).json(&nas),
            maintainer.delete(format!("{url}/connections/1")),
            maintainer.get(format!("{url}/accounts")),
            post(&maintainer, "accounts", person("Eve", "admin")),
            maintainer
                .put(format!("{url}/accounts/{mia}"))
                .json(&role("admin", "")),
            maintainer.delete(format!("{url}/accounts/{neil}")),
        ] {
            let (status, body) = send(request).await;
            assert!(status == 403 && body["msg"] == "admin_only");
        }

        // There is always an admin left.
        let change =
            |id: &Value, input: Value| client.put(format!("{url}/accounts/{id}")).json(&input);
        for request in [
            change(&neil, role("maintainer", "")),
            client.delete(format!("{url}/accounts/{neil}")),
        ] {
            assert_eq!(send(request).await.1["msg"], "last_admin");
        }

        // The own password: this session stays, others end.
        let other = new();
        send(post(&other, "session", account("Mia", "long enough"))).await;
        let own = |current: &str| {
            let input = json!({"current": current, "password": "even longer"});
            maintainer.put(format!("{url}/password")).json(&input)
        };
        assert_eq!(send(own("wrong")).await.1["msg"], "current_password_wrong");
        assert_eq!(send(own("long enough")).await.0, 200);
        assert_eq!(send(maintainer.get(format!("{url}/backups"))).await.0, 200);
        assert_eq!(send(other.get(format!("{url}/backups"))).await.0, 401);

        // A new role counts at once, a password set by an admin ends the sessions.
        assert_eq!(send(change(&mia, role("admin", ""))).await.0, 200);
        assert_eq!(send(maintainer.get(format!("{url}/accounts"))).await.0, 200);
        assert_eq!(
            send(change(&mia, role("admin", "set by admin"))).await.0,
            200
        );
        assert_eq!(send(maintainer.get(format!("{url}/backups"))).await.0, 401);
        send(post(&maintainer, "session", account("Mia", "set by admin"))).await;
        assert_eq!(
            send(client.delete(format!("{url}/accounts/{mia}"))).await.0,
            200
        );
        assert_eq!(send(maintainer.get(format!("{url}/backups"))).await.0, 401);
        assert_eq!(
            send(change(&mia, role("admin", ""))).await.1["msg"],
            "account_gone"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
