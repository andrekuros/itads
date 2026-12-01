//! HTTP API: WebSocket (calls, events, external plugins), REST calls,
//! Server-Sent Events, OpenAPI and a human-readable API page, plus the
//! embedded web UI, plugin UI folders and recorded files.

use std::collections::HashMap;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use axum::body::Body;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, Path as AxPath, Query, State};
use axum::http::{header, HeaderMap, StatusCode, Uri};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::{SinkExt, Stream, StreamExt};
use itads_sdk::HostHandle;
use rust_embed::RustEmbed;
use serde_json::{json, Value};
use tokio::sync::mpsc;
use tower_http::compression::CompressionLayer;
use tower_http::cors::CorsLayer;
use tower_http::services::ServeDir;

use crate::router::RouterMsg;

#[derive(RustEmbed)]
#[folder = "../../ui/dist"]
struct Assets;

#[derive(Clone)]
pub struct ApiState {
    pub router: mpsc::UnboundedSender<RouterMsg>,
    pub host: HostHandle,
    pub next_client: Arc<AtomicU64>,
    pub token: Option<String>,
    /// External plugin id → its folder (UI files are served from it).
    pub plugin_dirs: Arc<HashMap<String, PathBuf>>,
}

fn authorized(st: &ApiState, peer: &SocketAddr, headers: &HeaderMap, query_token: Option<&str>) -> bool {
    let Some(tok) = &st.token else { return true };
    if peer.ip().is_loopback() {
        return true;
    }
    let bearer = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer "));
    bearer == Some(tok.as_str()) || query_token == Some(tok.as_str())
}

pub fn router(st: ApiState, extra: Vec<Router>) -> Router {
    let mut app: Router = Router::new()
        .route("/api/v1/ws", get(ws_handler))
        .route("/api/v1/call/{method}", post(rest_call))
        .route("/api/v1/events", get(sse))
        .route("/api/v1/plugins", get(|s: State<ApiState>| host_get(s, "host.plugins")))
        .route("/api/v1/methods", get(|s: State<ApiState>| host_get(s, "host.methods")))
        .route("/api/v1/vehicles", get(|s: State<ApiState>| host_get(s, "host.vehicles")))
        .route("/api/v1/openapi.json", get(openapi))
        .route("/api/v1/docs", get(docs))
        .route("/plugins/{id}/{*path}", get(plugin_file))
        .nest_service("/files", ServeDir::new(&st.host.data_dir))
        .with_state(st);
    for r in extra {
        app = app.merge(r);
    }
    app.fallback(static_handler).layer(CompressionLayer::new()).layer(CorsLayer::permissive())
}

// ------------------------------------------------------------ WebSocket

#[derive(serde::Deserialize)]
struct TokenQ {
    token: Option<String>,
    topics: Option<String>,
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    State(st): State<ApiState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Query(q): Query<TokenQ>,
) -> Response {
    if !authorized(&st, &peer, &headers, q.token.as_deref()) {
        return (StatusCode::UNAUTHORIZED, "token required").into_response();
    }
    ws.max_message_size(64 << 20).on_upgrade(move |socket| client(socket, st)).into_response()
}

async fn client(socket: WebSocket, st: ApiState) {
    let cid = st.next_client.fetch_add(1, Ordering::Relaxed);
    let (tx, mut rx) = mpsc::channel::<String>(4096);
    let (mut sink, mut stream) = socket.split();
    if st.router.send(RouterMsg::ClientOpen { cid, tx, subs: vec![] }).is_err() {
        return;
    }
    let writer = tokio::spawn(async move {
        while let Some(s) = rx.recv().await {
            if sink.send(Message::Text(s.into())).await.is_err() {
                break;
            }
        }
    });
    while let Some(Ok(msg)) = stream.next().await {
        match msg {
            Message::Text(t) => match serde_json::from_str::<Value>(&t) {
                Ok(msg) => {
                    let _ = st.router.send(RouterMsg::ClientMsg { cid, msg });
                }
                Err(e) => tracing::debug!("client {cid}: bad JSON: {e}"),
            },
            Message::Close(_) => break,
            _ => {}
        }
    }
    let _ = st.router.send(RouterMsg::ClientClose { cid });
    writer.abort();
}

// ------------------------------------------------------------ REST & SSE

async fn rest_call(
    State(st): State<ApiState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Query(q): Query<TokenQ>,
    AxPath(method): AxPath<String>,
    body: Option<Json<Value>>,
) -> Response {
    if !authorized(&st, &peer, &headers, q.token.as_deref()) {
        return (StatusCode::UNAUTHORIZED, Json(json!({"ok": false, "error": "token required"}))).into_response();
    }
    let params = body.map(|b| b.0).unwrap_or(json!({}));
    match st.host.call(&method, params).await {
        Ok(r) => Json(json!({"ok": true, "result": r})).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({"ok": false, "error": e}))).into_response(),
    }
}

async fn host_get(State(st): State<ApiState>, m: &'static str) -> Response {
    match st.host.call(m, json!({})).await {
        Ok(r) => Json(r).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    }
}

/// `GET /api/v1/events?topics=telemetry.state,vehicle.text` — a live stream for curl,
/// dashboards and scripts that only need to listen.
async fn sse(
    State(st): State<ApiState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Query(q): Query<TokenQ>,
) -> Response {
    if !authorized(&st, &peer, &headers, q.token.as_deref()) {
        return (StatusCode::UNAUTHORIZED, "token required").into_response();
    }
    let subs: Vec<String> = q.topics.unwrap_or_else(|| "*".into()).split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    let cid = st.next_client.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = mpsc::channel::<String>(4096);
    let _ = st.router.send(RouterMsg::ClientOpen { cid, tx, subs });
    let router = st.router.clone();
    let stream = SseStream { rx, cid, router };
    Sse::new(stream).keep_alive(KeepAlive::default()).into_response()
}

struct SseStream {
    rx: mpsc::Receiver<String>,
    cid: u64,
    router: mpsc::UnboundedSender<RouterMsg>,
}
impl Stream for SseStream {
    type Item = Result<Event, Infallible>;
    fn poll_next(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<Option<Self::Item>> {
        self.rx.poll_recv(cx).map(|o| {
            o.map(|s| {
                let topic = serde_json::from_str::<Value>(&s).ok().and_then(|v| v.get("topic").and_then(|t| t.as_str()).map(String::from)).unwrap_or_else(|| "message".into());
                Ok(Event::default().event(topic).data(s))
            })
        })
    }
}
impl Drop for SseStream {
    fn drop(&mut self) {
        let _ = self.router.send(RouterMsg::ClientClose { cid: self.cid });
    }
}

// ------------------------------------------------------------ OpenAPI & docs

async fn openapi(State(st): State<ApiState>) -> Response {
    let methods = st.host.call("host.methods", json!({})).await.unwrap_or(json!([]));
    let mut paths = serde_json::Map::new();
    for m in methods.as_array().cloned().unwrap_or_default() {
        let name = m["method"].as_str().unwrap_or("").to_string();
        let mut props = serde_json::Map::new();
        let mut required = vec![];
        for p in m["params"].as_array().cloned().unwrap_or_default() {
            let n = p["name"].as_str().unwrap_or("").to_string();
            props.insert(n.clone(), json!({"type": p["type"], "description": p["description"]}));
            if p["required"].as_bool().unwrap_or(false) {
                required.push(n);
            }
        }
        paths.insert(
            format!("/api/v1/call/{name}"),
            json!({"post": {
                "tags": [m["plugin"]],
                "summary": m["description"],
                "operationId": name.replace('.', "_"),
                "requestBody": {"content": {"application/json": {"schema": {"type": "object", "properties": props, "required": required}}}},
                "responses": {"200": {"description": m["returns"].as_str().filter(|s| !s.is_empty()).unwrap_or("ok: true, result")}, "400": {"description": "ok: false, error"}}
            }}),
        );
    }
    Json(json!({
        "openapi": "3.0.3",
        "info": {"title": "ITA-DS API", "version": env!("CARGO_PKG_VERSION"), "description": "ITA Drone Suite. Every plugin method is POST /api/v1/call/<plugin>.<method>. Live events: GET /api/v1/events?topics=… (SSE) or the WebSocket /api/v1/ws."},
        "paths": paths
    }))
    .into_response()
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

async fn docs(State(st): State<ApiState>) -> Html<String> {
    let methods = st.host.call("host.methods", json!({})).await.unwrap_or(json!([]));
    let plugins = st.host.call("host.plugins", json!({})).await.unwrap_or(json!([]));
    let mut h = String::from("<!doctype html><meta charset=utf-8><title>ITA-DS API</title><style>body{font:14px system-ui;background:#0d1117;color:#d6dde6;max-width:1100px;margin:auto;padding:20px}code{color:#7dd3fc}td,th{border-bottom:1px solid #2a3441;padding:4px 8px;text-align:left;vertical-align:top}table{border-collapse:collapse;width:100%}h2{margin-top:32px}.m{color:#8b97a6}</style><h1>ITA-DS API</h1><p>Call any method with <code>POST /api/v1/call/&lt;method&gt;</code> and a JSON body, or over the WebSocket <code>/api/v1/ws</code>. Listen with <code>GET /api/v1/events?topics=telemetry.*,vehicle.text</code> (Server-Sent Events). Machine-readable: <a href=/api/v1/openapi.json style=color:#38bdf8>openapi.json</a>.</p>");
    for p in plugins.as_array().cloned().unwrap_or_default() {
        let id = p["id"].as_str().unwrap_or("");
        h += &format!("<h2>{} <span class=m>({}, {})</span></h2><p>{}</p>", esc(p["name"].as_str().unwrap_or(id)), esc(id), esc(p["kind"].as_str().unwrap_or("")), esc(p["description"].as_str().unwrap_or("")));
        let pubs: Vec<String> = p["publishes"].as_array().cloned().unwrap_or_default().iter().filter_map(|t| t.as_str().map(|s| format!("<code>{}</code>", esc(s)))).collect();
        if !pubs.is_empty() {
            h += &format!("<p class=m>Publishes: {}</p>", pubs.join(", "));
        }
        h += "<table><tr><th>Method</th><th>Parameters</th><th>Description</th></tr>";
        for m in methods.as_array().cloned().unwrap_or_default().iter().filter(|m| m["plugin"] == id) {
            let ps: Vec<String> = m["params"].as_array().cloned().unwrap_or_default().iter().map(|q| format!("<code>{}</code>{}: {} <span class=m>{}</span>", esc(q["name"].as_str().unwrap_or("")), if q["required"].as_bool().unwrap_or(false) { "" } else { "?" }, esc(q["type"].as_str().unwrap_or("")), esc(q["description"].as_str().unwrap_or("")))).collect();
            h += &format!("<tr><td><code>{}</code></td><td>{}</td><td>{}</td></tr>", esc(m["method"].as_str().unwrap_or("")), ps.join("<br>"), esc(m["description"].as_str().unwrap_or("")));
        }
        h += "</table>";
    }
    Html(h)
}

// ------------------------------------------------------------ static files

async fn plugin_file(State(st): State<ApiState>, AxPath((id, path)): AxPath<(String, String)>) -> Response {
    let Some(dir) = st.plugin_dirs.get(&id) else { return StatusCode::NOT_FOUND.into_response() };
    if path.split('/').any(|seg| seg == ".." || seg.is_empty()) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    match tokio::fs::read(dir.join(&path)).await {
        Ok(b) => {
            let mime = mime_guess::from_path(&path).first_or_octet_stream();
            Response::builder().header(header::CONTENT_TYPE, mime.as_ref()).header(header::CACHE_CONTROL, "no-cache").body(Body::from(b)).unwrap()
        }
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn static_handler(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    let (f, p) = match Assets::get(path) {
        Some(f) => (f, path),
        None => match Assets::get("index.html") {
            Some(f) => (f, "index.html"),
            None => return StatusCode::NOT_FOUND.into_response(),
        },
    };
    let mime = mime_guess::from_path(Path::new(p)).first_or_octet_stream();
    Response::builder().header(header::CONTENT_TYPE, mime.as_ref()).body(Body::from(f.data.into_owned())).unwrap()
}
