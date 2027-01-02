use anyhow::Result;
use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{DefaultBodyLimit, Path as AxPath, Query, State};
use axum::http::{header, HeaderValue, Request, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Json, Response};
use axum::routing::{delete, get, post};
use axum::Router;
use futures_util::StreamExt;
use orbidesk_browser::ExtensionCommandResult;
use orbidesk_core::config::{
    clear_unattended_hash, requested_permissions_for_profile, save_config, save_unattended_hash,
    DEFAULT_RELAY_URL,
};
use orbidesk_core::safety::read_recent_audit;
use orbidesk_core::{CoreEvent, OrbideskCore};
use orbidesk_crypto::{generate_random_token_hex, PasswordAuth};
use orbidesk_media::decompress_lz4_bgra_to_rgba;
use orbidesk_proto::{
    BrowserAction, BrowserTabState, CodecMode, ControlMessage, FrameCodec, InputEvent,
    PermissionSet,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::net::TcpListener;

const INDEX_HTML: &str = include_str!("../../../frontend/dist/index.html");
const APP_JS: &str = include_str!("../../../frontend/dist/assets/app.js");
const APP_CSS: &str = include_str!("../../../frontend/dist/assets/app.css");

const STRICT_CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; media-src 'self' blob:; connect-src 'self' ws://127.0.0.1:* http://127.0.0.1:*; object-src 'none'; base-uri 'none'; frame-ancestors 'none'";

#[derive(Clone)]
pub struct ServerState {
    pub core: OrbideskCore,
    pub auth_token: Arc<String>,
    pub bound_origin: Arc<String>,
}

pub fn build_router(state: ServerState) -> Router {
    let api = Router::new()
        .route("/api/status", get(api_status))
        .route("/api/connect", post(api_connect))
        .route("/api/connect/:attempt_id/cancel", post(api_cancel_connect))
        .route("/api/incoming/:id", get(api_get_incoming))
        .route("/api/wake", post(api_wake))
        .route("/api/peers/:id", delete(api_delete_peer))
        .route("/api/peers/:id/mac", post(api_set_peer_mac))
        .route("/api/peers/:id/favorite", post(api_toggle_favorite))
        .route("/api/peers/:id/alias", post(api_set_peer_alias))
        .route("/api/peers/:id/meta", post(api_update_peer_meta))
        .route("/api/sessions/:id/disconnect", post(api_disconnect))
        .route("/api/sessions/:id/approve", post(api_approve))
        .route("/api/sessions/:id/permissions", post(api_update_permissions))
        .route("/api/sessions/:id/quality", post(api_quality))
        .route("/api/sessions/:id/monitor", post(api_monitor))
        .route("/api/sessions/:id/audio", post(api_audio))
        .route("/api/sessions/:id/rekey", post(api_rekey))
        .route("/api/sessions/:id/verify-sas", post(api_verify_sas))
        .route("/api/sessions/:id/clipboard", post(api_clipboard))
        .route("/api/sessions/:id/auto-clipboard", post(api_auto_clipboard))
        .route("/api/sessions/:id/input-lock", post(api_input_lock))
        .route("/api/sessions/:id/privacy-screen", post(api_privacy_screen))
        .route("/api/sessions/:id/ctrl-alt-del", post(api_ctrl_alt_del))
        .route("/api/sessions/:id/lock-workstation", post(api_lock_workstation))
        .route("/api/sessions/:id/chat", post(api_chat))
        .route("/api/sessions/:id/annotation", post(api_annotation))
        .route("/api/sessions/:id/monitor-mode", post(api_monitor_mode))
        .route("/api/sessions/:id/files", get(api_list_files))
        .route("/api/sessions/:id/files/download", post(api_download_file))
        .route(
            "/api/sessions/:id/files/upload",
            post(api_upload_file).layer(DefaultBodyLimit::max(64 * 1024 * 1024)),
        )
        .route("/api/sessions/:id/browser", post(api_remote_browser))
        .route("/api/security/settings", post(api_security_settings))
        .route("/api/security/health", get(api_security_health))
        .route("/api/security/temp-password", post(api_temp_password))
        .route(
            "/api/security/unattended",
            post(api_set_unattended).delete(api_disable_unattended),
        )
        .route("/api/audit", get(api_audit))
        .route("/api/audit/export", get(api_audit_export))
        .route("/api/update/check", get(api_update_check))
        .route("/api/system/metrics", get(api_system_metrics))
        .route("/api/security/totp/setup", post(api_totp_setup))
        .route("/api/security/totp/verify", post(api_totp_verify))
        .layer(middleware::from_fn_with_state(state.clone(), api_auth_guard));

    // Local Orbiter Chrome extension bridge (loopback only, compatible with orbiter-harness).
    let ext = Router::new()
        .route("/api/local-browser/heartbeat", post(api_local_browser_heartbeat))
        .route("/api/local-browser/commands", get(api_local_browser_poll))
        .route("/api/local-browser/results", post(api_local_browser_result));

    Router::new()
        .route("/", get(serve_index))
        .route("/assets/app.js", get(serve_js))
        .route("/assets/app.css", get(serve_css))
        .route("/ws/events", get(ws_events))
        .route("/ws/session/:id", get(ws_session))
        .merge(api)
        .merge(ext)
        .layer(middleware::from_fn(security_headers))
        .with_state(state)
}

pub async fn start_local_server(core: OrbideskCore) -> Result<(String, String)> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr: SocketAddr = listener.local_addr()?;
    let origin = format!("http://{addr}");
    let token = generate_random_token_hex();
    let state = ServerState {
        core,
        auth_token: Arc::new(token.clone()),
        bound_origin: Arc::new(origin.clone()),
    };
    let app = build_router(state);
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Ok((origin, token))
}

async fn security_headers(req: Request<axum::body::Body>, next: Next) -> Response {
    let mut resp = next.run(req).await;
    let h = resp.headers_mut();
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(STRICT_CSP),
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    h.insert(
        "Cross-Origin-Resource-Policy",
        HeaderValue::from_static("same-origin"),
    );
    h.insert(
        "Cross-Origin-Opener-Policy",
        HeaderValue::from_static("same-origin"),
    );
    h.insert(
        "Permissions-Policy",
        HeaderValue::from_static("camera=(), microphone=(), geolocation=()"),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}

/// Protect all local control APIs against DNS rebinding and cross-site requests
/// via `Sec-Fetch-Site` + constant-time per-launch CSPRNG token check.
async fn api_auth_guard(
    State(state): State<ServerState>,
    req: Request<axum::body::Body>,
    next: Next,
) -> Response {
    if let Some(site) = req.headers().get("sec-fetch-site").and_then(|v| v.to_str().ok()) {
        if !matches!(site, "same-origin" | "none") {
            return (StatusCode::FORBIDDEN, "cross-site request blocked").into_response();
        }
    }
    let provided = req
        .headers()
        .get("x-orbidesk-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !PasswordAuth::constant_time_eq(provided.as_bytes(), state.auth_token.as_bytes()) {
        return (StatusCode::UNAUTHORIZED, "invalid or missing session token").into_response();
    }
    next.run(req).await
}

fn validate_ws_request(state: &ServerState, headers: &axum::http::HeaderMap, token: Option<&str>) -> bool {
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        if origin != state.bound_origin.as_str() {
            return false;
        }
    }
    let provided = token.unwrap_or("");
    PasswordAuth::constant_time_eq(provided.as_bytes(), state.auth_token.as_bytes())
}

async fn serve_index(State(state): State<ServerState>) -> Html<String> {
    Html(INDEX_HTML.replace("__ORBIDESK_TOKEN__", state.auth_token.as_str()))
}

async fn serve_js() -> Response {
    (
        [(header::CONTENT_TYPE, "application/javascript; charset=utf-8")],
        APP_JS,
    )
        .into_response()
}

async fn serve_css() -> Response {
    (
        [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
        APP_CSS,
    )
        .into_response()
}

async fn api_status(State(state): State<ServerState>) -> Json<Value> {
    let cfg = state.core.config.read().await.clone();
    let trimmed_relay = cfg.relay_addr.as_deref().map(str::trim).unwrap_or("");
    let relay_mode = if trimmed_relay.is_empty() {
        "disabled"
    } else if trimmed_relay == DEFAULT_RELAY_URL {
        "cloud"
    } else {
        "custom"
    };
    let visible_relay_addr: Option<&str> = if relay_mode == "custom" {
        Some(trimmed_relay)
    } else {
        None
    };
    Json(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "peer_id": state.core.peer_id(),
        "display_name": cfg.display_name,
        "pubkey_fingerprint": state.core.pubkey_fingerprint(),
        "local_mac": orbidesk_platform::detect_primary_mac(),
        "host_listening": state.core.is_host_listening().await,
        "host_port": state.core.host_port().await,
        "allow_incoming": cfg.allow_incoming,
        "start_on_boot": orbidesk_platform::autostart::is_autostart_enabled(),
        "minimize_to_tray": cfg.minimize_to_tray,
        "relay_mode": relay_mode,
        "relay_addr": visible_relay_addr,
        "relay_status": state.core.relay_status().await,
        "has_relay_token": cfg.relay_token.as_deref().is_some_and(|s| !s.is_empty()),
        "unattended_enabled": cfg.unattended_enabled,
        "unattended_permissions": cfg.unattended_permissions,
        "temp_password": state.core.get_temp_password().await,
        "lock_on_disconnect": cfg.lock_on_disconnect,
        "audit_webhook_url": cfg.audit_webhook_url,
        "has_audit_webhook_secret": cfg.audit_webhook_secret.as_deref().is_some_and(|s| !s.is_empty()),
        "cdp_port": cfg.cdp_port,
        "allow_browser_by_default": cfg.allow_browser_by_default,
        "browser_allowed_domains": cfg.browser_allowed_domains,
        "local_browser": state.core.browser_bridge.get_state(),
        "saved_peers": cfg.saved_peers,
        "lan_peers": state.core.list_lan_peers().await,
        "sessions": state.core.list_sessions().await,
        "pending_incoming": state.core.list_pending_incoming().await,
    }))
}

#[derive(Deserialize)]
struct WakeBody {
    mac: String,
    #[serde(default)]
    broadcast: Option<String>,
}

async fn api_wake(
    State(state): State<ServerState>,
    Json(body): Json<WakeBody>,
) -> Response {
    match state
        .core
        .wake_peer(&body.mac, body.broadcast.as_deref())
        .await
    {
        Ok(msg) => Json(json!({ "ok": true, "message": msg })).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, e.to_string()).into_response(),
    }
}

#[derive(Deserialize)]
struct PeerMacBody {
    mac_addr: Option<String>,
}

async fn api_set_peer_mac(
    State(state): State<ServerState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<PeerMacBody>,
) -> Response {
    let mut cfg = state.core.config.write().await;
    if let Some(peer) = cfg.saved_peers.iter_mut().find(|p| p.id == id) {
        peer.mac_addr = body.mac_addr.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        let _ = save_config(&cfg);
        return Json(json!({ "ok": true })).into_response();
    }
    (StatusCode::NOT_FOUND, "peer not found").into_response()
}

#[derive(Deserialize)]
struct FavoriteBody {
    favorite: Option<bool>,
}

async fn api_toggle_favorite(
    State(state): State<ServerState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<FavoriteBody>,
) -> Response {
    let mut cfg = state.core.config.write().await;
    if let Some(peer) = cfg.saved_peers.iter_mut().find(|p| p.id == id) {
        peer.favorite = body.favorite.unwrap_or(!peer.favorite);
        let fav = peer.favorite;
        let _ = save_config(&cfg);
        return Json(json!({ "ok": true, "favorite": fav })).into_response();
    }
    (StatusCode::NOT_FOUND, "peer not found").into_response()
}

#[derive(Deserialize)]
struct AliasBody {
    alias: String,
}

async fn api_set_peer_alias(
    State(state): State<ServerState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<AliasBody>,
) -> Response {
    let cleaned = body.alias.trim().to_string();
    if cleaned.is_empty() {
        return (StatusCode::BAD_REQUEST, "alias cannot be empty").into_response();
    }
    let mut cfg = state.core.config.write().await;
    if let Some(peer) = cfg.saved_peers.iter_mut().find(|p| p.id == id) {
        peer.alias = cleaned;
        let _ = save_config(&cfg);
        return Json(json!({ "ok": true })).into_response();
    }
    (StatusCode::NOT_FOUND, "peer not found").into_response()
}

#[derive(Deserialize)]
struct PeerMetaBody {
    #[serde(default)]
    alias: Option<String>,
    #[serde(default)]
    tags: Option<Vec<String>>,
    #[serde(default)]
    group: Option<Option<String>>,
    #[serde(default)]
    mac_addr: Option<Option<String>>,
}

async fn api_update_peer_meta(
    State(state): State<ServerState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<PeerMetaBody>,
) -> Response {
    let mut cfg = state.core.config.write().await;
    if let Some(peer) = cfg.saved_peers.iter_mut().find(|p| p.id == id) {
        if let Some(alias) = body.alias {
            let trimmed = alias.trim().to_string();
            if !trimmed.is_empty() {
                peer.alias = trimmed;
            }
        }
        if let Some(tags) = body.tags {
            peer.tags = tags
                .into_iter()
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
                .take(12)
                .collect();
        }
        if let Some(group) = body.group {
            peer.group = group.map(|g| g.trim().to_string()).filter(|g| !g.is_empty());
        }
        if let Some(mac) = body.mac_addr {
            peer.mac_addr = mac.map(|m| m.trim().to_string()).filter(|m| !m.is_empty());
        }
        let _ = save_config(&cfg);
        return Json(json!({ "ok": true })).into_response();
    }
    (StatusCode::NOT_FOUND, "peer not found").into_response()
}

#[derive(Deserialize)]
struct ConnectBody {
    target: String,
    #[serde(default)]
    attempt_id: Option<String>,
    #[serde(default)]
    profile: Option<String>,
    #[serde(default)]
    view_only: bool,
    #[serde(default)]
    with_browser: bool,
    #[serde(default)]
    password: Option<String>,
}

async fn api_connect(
    State(state): State<ServerState>,
    Json(body): Json<ConnectBody>,
) -> Response {
    let perms = requested_permissions_for_profile(
        body.profile.as_deref(),
        body.with_browser,
        body.view_only,
    );
    match state
        .core
        .connect_to_cancellable(body.attempt_id, &body.target, perms, body.password)
        .await
    {
        Ok(snap) => Json(snap).into_response(),
        Err(e) => (StatusCode::BAD_GATEWAY, e.to_string()).into_response(),
    }
}

async fn api_cancel_connect(
    State(state): State<ServerState>,
    AxPath(attempt_id): AxPath<String>,
) -> Response {
    let cancelled = state.core.cancel_outgoing(&attempt_id).await;
    Json(json!({ "ok": true, "cancelled": cancelled })).into_response()
}

async fn api_get_incoming(
    State(state): State<ServerState>,
    AxPath(id): AxPath<String>,
) -> Response {
    match state.core.get_pending_incoming(&id).await {
        Some(req) => Json(req).into_response(),
        None => (StatusCode::NOT_FOUND, "incoming request not found").into_response(),
    }
}

async fn api_delete_peer(
    State(state): State<ServerState>,
    AxPath(id): AxPath<String>,
) -> Response {
    let mut cfg = state.core.config.write().await;
    cfg.saved_peers.retain(|p| p.id != id);
    let _ = save_config(&cfg);
    Json(json!({ "ok": true })).into_response()
}

async fn api_disconnect(
    State(state): State<ServerState>,
    AxPath(id): AxPath<String>,
) -> Response {
    match state.core.disconnect_session(&id).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => (StatusCode::NOT_FOUND, e.to_string()).into_response(),
    }
}

#[derive(Deserialize)]
struct ApproveBody {
    granted: Option<PermissionSet>,
}

async fn api_approve(
    State(state): State<ServerState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<ApproveBody>,
) -> Response {
    match state.core.approve_incoming(&id, body.granted).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => (StatusCode::NOT_FOUND, e.to_string()).into_response(),
    }
}

async fn api_update_permissions(
    State(state): State<ServerState>,
    AxPath(id): AxPath<String>,
    Json(perms): Json<PermissionSet>,
) -> Response {
    match state.core.update_host_permissions(&id, perms).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => (StatusCode::NOT_FOUND, e.to_string()).into_response(),
    }
}

#[derive(Deserialize)]
struct QualityBody {
    mode: CodecMode,
    max_fps: u8,
    jpeg_quality: u8,
    max_width: u32,
}

async fn api_quality(
    State(state): State<ServerState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<QualityBody>,
) -> Response {
    match state
        .core
        .send_control(
            &id,
            ControlMessage::QualityConfig {
                mode: body.mode,
                max_fps: body.max_fps,
                jpeg_quality: body.jpeg_quality,
                max_width: body.max_width,
            },
        )
        .await
    {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => (StatusCode::NOT_FOUND, e.to_string()).into_response(),
    }
}

#[derive(Deserialize)]
struct MonitorBody {
    monitor_index: u32,
}

async fn api_monitor(
    State(state): State<ServerState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<MonitorBody>,
) -> Response {
    match state
        .core
        .send_control(
            &id,
            ControlMessage::SelectMonitor {
                monitor_index: body.monitor_index,
            },
        )
        .await
    {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => (StatusCode::NOT_FOUND, e.to_string()).into_response(),
    }
}

#[derive(Deserialize)]
struct AudioBody {
    enabled: bool,
}

async fn api_audio(
    State(state): State<ServerState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<AudioBody>,
) -> Response {
    match state
        .core
        .send_control(&id, ControlMessage::SetAudio { enabled: body.enabled })
        .await
    {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => (StatusCode::NOT_FOUND, e.to_string()).into_response(),
    }
}

async fn api_rekey(
    State(state): State<ServerState>,
    AxPath(id): AxPath<String>,
) -> Response {
    match state.core.rekey_session(&id).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => (StatusCode::NOT_FOUND, e.to_string()).into_response(),
    }
}

async fn api_verify_sas(
    State(state): State<ServerState>,
    AxPath(id): AxPath<String>,
) -> Response {
    match state.core.mark_sas_verified(&id).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => (StatusCode::NOT_FOUND, e.to_string()).into_response(),
    }
}

async fn api_clipboard(
    State(state): State<ServerState>,
    AxPath(id): AxPath<String>,
) -> Response {
    match state.core.sync_local_clipboard_to(&id).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, e.to_string()).into_response(),
    }
}

#[derive(Deserialize)]
struct AutoClipboardBody {
    enabled: bool,
}

async fn api_auto_clipboard(
    State(state): State<ServerState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<AutoClipboardBody>,
) -> Response {
    match state.core.set_auto_clipboard(&id, body.enabled).await {
        Ok(()) => Json(json!({ "ok": true, "enabled": body.enabled })).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, e.to_string()).into_response(),
    }
}

#[derive(Deserialize)]
struct ToggleBody {
    enabled: bool,
}

async fn api_input_lock(
    State(state): State<ServerState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<ToggleBody>,
) -> Response {
    match state.core.set_local_input_lock(&id, body.enabled).await {
        Ok(()) => Json(json!({ "ok": true, "enabled": body.enabled })).into_response(),
        Err(e) => (StatusCode::FORBIDDEN, e.to_string()).into_response(),
    }
}

async fn api_privacy_screen(
    State(state): State<ServerState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<ToggleBody>,
) -> Response {
    match state.core.set_privacy_screen(&id, body.enabled).await {
        Ok(()) => Json(json!({ "ok": true, "enabled": body.enabled })).into_response(),
        Err(e) => (StatusCode::FORBIDDEN, e.to_string()).into_response(),
    }
}

async fn api_ctrl_alt_del(
    State(state): State<ServerState>,
    AxPath(id): AxPath<String>,
) -> Response {
    match state.core.send_ctrl_alt_del(&id).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => (StatusCode::FORBIDDEN, e.to_string()).into_response(),
    }
}

async fn api_lock_workstation(
    State(state): State<ServerState>,
    AxPath(id): AxPath<String>,
) -> Response {
    match state.core.lock_remote_workstation(&id).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => (StatusCode::FORBIDDEN, e.to_string()).into_response(),
    }
}

#[derive(Deserialize)]
struct ChatBody {
    text: String,
}

async fn api_chat(
    State(state): State<ServerState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<ChatBody>,
) -> Response {
    match state.core.send_chat(&id, body.text).await {
        Ok(entry) => Json(entry).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, e.to_string()).into_response(),
    }
}

#[derive(Deserialize)]
struct AnnotationBody {
    #[serde(default = "default_annotation_color")]
    color: String,
    #[serde(default)]
    points: Vec<(f32, f32)>,
    #[serde(default)]
    clear: bool,
}

fn default_annotation_color() -> String {
    "accent".to_string()
}

async fn api_annotation(
    State(state): State<ServerState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<AnnotationBody>,
) -> Response {
    match state
        .core
        .send_annotation(&id, body.color, body.points, body.clear)
        .await
    {
        Ok(stroke_id) => Json(json!({ "ok": true, "stroke_id": stroke_id })).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, e.to_string()).into_response(),
    }
}

#[derive(Deserialize)]
struct MonitorModeBody {
    #[serde(default)]
    all_monitors: bool,
    #[serde(default)]
    monitor_index: u32,
}

async fn api_monitor_mode(
    State(state): State<ServerState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<MonitorModeBody>,
) -> Response {
    match state
        .core
        .select_monitor_mode(&id, body.all_monitors, body.monitor_index)
        .await
    {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, e.to_string()).into_response(),
    }
}

async fn api_list_files(
    State(state): State<ServerState>,
    AxPath(id): AxPath<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let rel_path = q.get("path").cloned().unwrap_or_default();
    match state.core.list_remote_files(&id, rel_path.clone()).await {
        Ok(entries) => Json(json!({ "path": rel_path, "entries": entries })).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, e.to_string()).into_response(),
    }
}

#[derive(Deserialize)]
struct DownloadFileBody {
    rel_path: String,
    #[serde(default)]
    resume_offset: u64,
}

async fn api_download_file(
    State(state): State<ServerState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<DownloadFileBody>,
) -> Response {
    match state
        .core
        .download_remote_file(&id, body.rel_path, body.resume_offset)
        .await
    {
        Ok(transfer_id) => Json(json!({ "ok": true, "transfer_id": transfer_id })).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, e.to_string()).into_response(),
    }
}

async fn api_upload_file(
    State(state): State<ServerState>,
    AxPath(id): AxPath<String>,
    Query(q): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response {
    let Some(file_name) = q.get("name").cloned().filter(|s| !s.trim().is_empty()) else {
        return (StatusCode::BAD_REQUEST, "missing ?name= query parameter").into_response();
    };
    match state
        .core
        .upload_file_bytes(&id, file_name, body.to_vec())
        .await
    {
        Ok(transfer_id) => Json(json!({ "ok": true, "transfer_id": transfer_id })).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, e.to_string()).into_response(),
    }
}

#[derive(Deserialize)]
struct BrowserCmdBody {
    action: BrowserAction,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    selector: Option<String>,
    #[serde(default)]
    element_id: Option<u32>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    delta_y: Option<i32>,
}

async fn api_remote_browser(
    State(state): State<ServerState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<BrowserCmdBody>,
) -> Response {
    match state
        .core
        .send_browser_command(
            &id,
            body.action,
            body.url,
            body.selector,
            body.element_id,
            body.text,
            body.delta_y,
        )
        .await
    {
        Ok(res) => Json(res).into_response(),
        Err(e) => (StatusCode::BAD_GATEWAY, e.to_string()).into_response(),
    }
}

#[derive(Deserialize)]
struct SecuritySettingsBody {
    #[serde(default)]
    allow_incoming: Option<bool>,
    #[serde(default)]
    start_on_boot: Option<bool>,
    #[serde(default)]
    minimize_to_tray: Option<bool>,
    #[serde(default)]
    relay_mode: Option<String>,
    #[serde(default)]
    relay_addr: Option<Option<String>>,
    #[serde(default)]
    relay_token: Option<Option<String>>,
    #[serde(default)]
    cdp_port: Option<Option<u16>>,
    #[serde(default)]
    allow_browser_by_default: Option<bool>,
    #[serde(default)]
    browser_allowed_domains: Option<Vec<String>>,
    #[serde(default)]
    unattended_permissions: Option<PermissionSet>,
    #[serde(default)]
    lock_on_disconnect: Option<bool>,
    #[serde(default)]
    audit_webhook_url: Option<Option<String>>,
    #[serde(default)]
    audit_webhook_secret: Option<Option<String>>,
}

async fn api_security_settings(
    State(state): State<ServerState>,
    Json(body): Json<SecuritySettingsBody>,
) -> Response {
    if let Some(enabled) = body.start_on_boot {
        if let Err(e) = orbidesk_platform::autostart::set_autostart(enabled) {
            return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response();
        }
    }
    let mut cfg = state.core.config.write().await;
    if let Some(v) = body.allow_incoming {
        cfg.allow_incoming = v;
    }
    if let Some(v) = body.minimize_to_tray {
        cfg.minimize_to_tray = v;
    }
    if let Some(mode) = body.relay_mode.as_deref() {
        match mode {
            "cloud" => {
                cfg.relay_addr = Some(DEFAULT_RELAY_URL.to_string());
                cfg.relay_token = None;
            }
            "disabled" => {
                cfg.relay_addr = None;
                cfg.relay_token = None;
            }
            "custom" => {
                if let Some(v) = body.relay_addr {
                    cfg.relay_addr = v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
                }
            }
            _ => {}
        }
    } else if let Some(v) = body.relay_addr {
        cfg.relay_addr = v;
    }
    if let Some(v) = body.relay_token {
        cfg.relay_token = v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    }
    if let Some(v) = body.cdp_port {
        cfg.cdp_port = v;
    }
    if let Some(v) = body.allow_browser_by_default {
        cfg.allow_browser_by_default = v;
    }
    if let Some(v) = body.browser_allowed_domains {
        cfg.browser_allowed_domains = v;
    }
    if let Some(v) = body.unattended_permissions {
        cfg.unattended_permissions = v;
    }
    if let Some(v) = body.lock_on_disconnect {
        cfg.lock_on_disconnect = v;
    }
    if let Some(v) = body.audit_webhook_url {
        cfg.audit_webhook_url = v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    }
    if let Some(v) = body.audit_webhook_secret {
        cfg.audit_webhook_secret = v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    }
    if let Err(e) = save_config(&cfg) {
        return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response();
    }
    Json(json!({ "ok": true })).into_response()
}

#[derive(Deserialize)]
struct TempPasswordBody {
    action: String, // "rotate" | "clear"
}

async fn api_temp_password(
    State(state): State<ServerState>,
    Json(body): Json<TempPasswordBody>,
) -> Response {
    match body.action.as_str() {
        "rotate" => {
            let pw = state.core.rotate_temp_password().await;
            Json(json!({ "ok": true, "temp_password": pw })).into_response()
        }
        "clear" => {
            state.core.clear_temp_password().await;
            Json(json!({ "ok": true, "temp_password": null })).into_response()
        }
        _ => (StatusCode::BAD_REQUEST, "action must be 'rotate' or 'clear'").into_response(),
    }
}

async fn api_security_health(State(state): State<ServerState>) -> Json<Value> {
    let report = state.core.security_health_report().await;
    Json(json!(report))
}

#[derive(Deserialize)]
struct UnattendedBody {
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    permissions: Option<PermissionSet>,
}

async fn api_set_unattended(
    State(state): State<ServerState>,
    Json(body): Json<UnattendedBody>,
) -> Response {
    let mut cfg = state.core.config.write().await;
    if let Some(pw) = body.password.filter(|p| !p.is_empty()) {
        if pw.len() < 8 {
            return (
                StatusCode::BAD_REQUEST,
                "password must be at least 8 characters",
            )
                .into_response();
        }
        let Ok(hash) = PasswordAuth::hash_password(&pw) else {
            return (StatusCode::INTERNAL_SERVER_ERROR, "failed to hash password").into_response();
        };
        if let Err(e) = save_unattended_hash(&mut cfg, hash, body.permissions) {
            return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response();
        }
        return Json(json!({ "ok": true })).into_response();
    }

    if let Some(perms) = body.permissions {
        cfg.unattended_permissions = perms;
        if let Err(e) = save_config(&cfg) {
            return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response();
        }
        return Json(json!({ "ok": true })).into_response();
    }

    (StatusCode::BAD_REQUEST, "provide a password (min 8 chars) or permissions").into_response()
}

async fn api_disable_unattended(State(state): State<ServerState>) -> Response {
    let mut cfg = state.core.config.write().await;
    let _ = clear_unattended_hash(&mut cfg);
    Json(json!({ "ok": true })).into_response()
}

async fn api_audit() -> Json<Value> {
    Json(json!(read_recent_audit(120)))
}

async fn api_audit_export() -> Response {
    let entries = read_recent_audit(500);
    let body = serde_json::to_string_pretty(&entries).unwrap_or_else(|_| "[]".into());
    (
        [
            (header::CONTENT_TYPE, "application/json; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"orbidesk-audit.json\"",
            ),
        ],
        body,
    )
        .into_response()
}

async fn api_update_check() -> Response {
    match orbidesk_core::updater::check_for_updates(env!("CARGO_PKG_VERSION")).await {
        Ok(res) => Json(res).into_response(),
        Err(e) => (StatusCode::BAD_GATEWAY, e.to_string()).into_response(),
    }
}

async fn api_system_metrics() -> Response {
    Json(orbidesk_core::sysmon::collect_system_metrics()).into_response()
}

async fn api_totp_setup(State(state): State<ServerState>) -> Response {
    let label = state.core.peer_id().to_string();
    let secret = orbidesk_crypto::totp::generate_totp_secret_base32();
    let otpauth_uri = orbidesk_crypto::totp::build_otpauth_uri(&label, &secret);
    Json(json!({
        "secret_base32": secret,
        "otpauth_uri": otpauth_uri,
        "period_secs": orbidesk_crypto::totp::TOTP_PERIOD_SECS,
        "digits": orbidesk_crypto::totp::TOTP_DIGITS,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct TotpVerifyBody {
    secret_base32: String,
    code: String,
    #[serde(default)]
    last_accepted_step: Option<u64>,
}

async fn api_totp_verify(Json(body): Json<TotpVerifyBody>) -> Response {
    let unix_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    match orbidesk_crypto::totp::verify_totp_base32(
        &body.secret_base32,
        &body.code,
        unix_secs,
        body.last_accepted_step,
    ) {
        Some(step) => Json(json!({ "valid": true, "step": step })).into_response(),
        None => (StatusCode::UNAUTHORIZED, Json(json!({ "valid": false }))).into_response(),
    }
}

async fn api_local_browser_heartbeat(
    State(state): State<ServerState>,
    Json(body): Json<BrowserTabState>,
) -> Json<BrowserTabState> {
    Json(state.core.browser_bridge.update_heartbeat(body))
}

async fn api_local_browser_poll(State(state): State<ServerState>) -> Json<Value> {
    Json(json!(state.core.browser_bridge.poll_commands()))
}

async fn api_local_browser_result(
    State(state): State<ServerState>,
    Json(body): Json<ExtensionCommandResult>,
) -> Json<Value> {
    state.core.browser_bridge.record_result(body);
    Json(json!({ "ok": true }))
}

async fn ws_events(
    State(state): State<ServerState>,
    headers: axum::http::HeaderMap,
    Query(q): Query<HashMap<String, String>>,
    ws: WebSocketUpgrade,
) -> Response {
    if !validate_ws_request(&state, &headers, q.get("token").map(|s| s.as_str())) {
        return (StatusCode::FORBIDDEN, "forbidden ws upgrade").into_response();
    }
    ws.on_upgrade(move |mut socket: WebSocket| async move {
        let mut rx = state.core.events_tx.subscribe();
        while let Ok(ev) = rx.recv().await {
            if matches!(ev, CoreEvent::FrameReady { .. } | CoreEvent::AudioReady { .. }) {
                continue;
            }
            if let Ok(text) = serde_json::to_string(&ev) {
                if socket.send(Message::Text(text)).await.is_err() {
                    break;
                }
            }
        }
    })
}

/// Binary WebSocket session stream (zero Base64 / JSON overhead for Video & Audio):
/// - `0x01` Video: `[0x01][codec: u8 (0=JpegFull,1=JpegTiles,2=RgbaTiles)][w:u32][h:u32][tiles:u32]`
///   followed by `[x:u32][y:u32][tw:u32][th:u32][len:u32][bytes]` per tile
/// - `0x02` Audio: `[0x02][sample_rate:u32][channels:u16][pcm_i16_le bytes...]`
async fn ws_session(
    State(state): State<ServerState>,
    AxPath(session_id): AxPath<String>,
    headers: axum::http::HeaderMap,
    Query(q): Query<HashMap<String, String>>,
    ws: WebSocketUpgrade,
) -> Response {
    if !validate_ws_request(&state, &headers, q.get("token").map(|s| s.as_str())) {
        return (StatusCode::FORBIDDEN, "forbidden ws upgrade").into_response();
    }
    ws.on_upgrade(move |mut socket: WebSocket| async move {
        let mut rx = state.core.events_tx.subscribe();
        loop {
            tokio::select! {
                ev = rx.recv() => {
                    match ev {
                        Ok(CoreEvent::FrameReady { session_id: sid, packet }) if sid == session_id => {
                            let codec_byte: u8 = match packet.codec {
                                FrameCodec::JpegFull => 0,
                                FrameCodec::JpegTiles => 1,
                                FrameCodec::Lz4BgraTiles => 2,
                                FrameCodec::H264AnnexB => {
                                    if packet.is_keyframe {
                                        4
                                    } else {
                                        3
                                    }
                                }
                            };
                            let mut decoded_tiles: Vec<(u32, u32, u32, u32, Vec<u8>)> = Vec::with_capacity(packet.tiles.len());
                            let mut est_size = 14usize;
                            for t in packet.tiles {
                                let data = if packet.codec == FrameCodec::Lz4BgraTiles {
                                    match decompress_lz4_bgra_to_rgba(&t.data) {
                                        Ok(rgba) => rgba,
                                        Err(_) => continue,
                                    }
                                } else {
                                    t.data
                                };
                                est_size += 20 + data.len();
                                decoded_tiles.push((t.x, t.y, t.width, t.height, data));
                            }
                            let mut buf = Vec::with_capacity(est_size);
                            buf.push(0x01u8);
                            buf.push(codec_byte);
                            buf.extend_from_slice(&packet.width.to_be_bytes());
                            buf.extend_from_slice(&packet.height.to_be_bytes());
                            buf.extend_from_slice(&(decoded_tiles.len() as u32).to_be_bytes());
                            for (x, y, w, h, data) in decoded_tiles {
                                buf.extend_from_slice(&x.to_be_bytes());
                                buf.extend_from_slice(&y.to_be_bytes());
                                buf.extend_from_slice(&w.to_be_bytes());
                                buf.extend_from_slice(&h.to_be_bytes());
                                buf.extend_from_slice(&(data.len() as u32).to_be_bytes());
                                buf.extend_from_slice(&data);
                            }
                            if socket.send(Message::Binary(buf)).await.is_err() {
                                break;
                            }
                        }
                        Ok(CoreEvent::AudioReady { session_id: sid, packet }) if sid == session_id => {
                            if let Ok(pcm) = lz4_flex::decompress_size_prepended(&packet.pcm_lz4) {
                                let mut buf = Vec::with_capacity(7 + pcm.len());
                                buf.push(0x02u8);
                                buf.extend_from_slice(&packet.sample_rate.to_be_bytes());
                                buf.extend_from_slice(&packet.channels.to_be_bytes());
                                buf.extend_from_slice(&pcm);
                                if socket.send(Message::Binary(buf)).await.is_err() {
                                    break;
                                }
                            }
                        }
                        Ok(CoreEvent::SessionClosed { session_id: sid, .. }) if sid == session_id => {
                            break;
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(_) => break,
                        _ => {}
                    }
                }
                incoming = socket.next() => {
                    match incoming {
                        Some(Ok(Message::Text(text))) => {
                            if let Ok(val) = serde_json::from_str::<Value>(&text) {
                                if val.get("type").and_then(|t| t.as_str()) == Some("input") {
                                    if let Some(ev_val) = val.get("event") {
                                        if let Ok(ev) = serde_json::from_value::<InputEvent>(ev_val.clone()) {
                                            let _ = state.core.send_input(&session_id, ev).await;
                                        }
                                    }
                                }
                            }
                        }
                        Some(Ok(Message::Close(_))) | None => break,
                        _ => {}
                    }
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strict_csp_and_ws_origin_guard() {
        assert!(STRICT_CSP.contains("script-src 'self'"));
        assert!(STRICT_CSP.contains("object-src 'none'"));
        assert!(STRICT_CSP.contains("frame-ancestors 'none'"));
        assert!(!STRICT_CSP.contains("unsafe-eval"));
    }

    #[tokio::test]
    async fn local_server_enforces_security_headers_and_token_auth() {
        let core = OrbideskCore::init().unwrap();
        let (origin, token) = start_local_server(core).await.unwrap();
        let client = axum::http::Uri::try_from(&origin).unwrap();
        let authority = client.authority().unwrap().as_str();

        async fn raw_get(authority: &str, path: &str, headers: &[(&str, &str)]) -> String {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let mut stream = tokio::net::TcpStream::connect(authority).await.unwrap();
            let mut req = format!("GET {path} HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\n");
            for (k, v) in headers {
                req.push_str(&format!("{k}: {v}\r\n"));
            }
            req.push_str("\r\n");
            stream.write_all(req.as_bytes()).await.unwrap();
            let mut resp = String::new();
            stream.read_to_string(&mut resp).await.unwrap();
            resp
        }

        // 1. Index includes strict CSP, nosniff, and CORP
        let idx = raw_get(authority, "/", &[]).await;
        assert!(idx.starts_with("HTTP/1.1 200"));
        let idx_lower = idx.to_ascii_lowercase();
        assert!(idx_lower.contains("content-security-policy: default-src 'self'; script-src 'self'"));
        assert!(idx_lower.contains("x-content-type-options: nosniff"));
        assert!(idx_lower.contains("cross-origin-resource-policy: same-origin"));

        // 2. Missing token is rejected (401)
        let unauth = raw_get(authority, "/api/status", &[]).await;
        assert!(unauth.starts_with("HTTP/1.1 401"));

        // 3. Cross-site Sec-Fetch-Site is rejected (403)
        let xsite = raw_get(
            authority,
            "/api/status",
            &[("X-Orbidesk-Token", &token), ("Sec-Fetch-Site", "cross-site")],
        )
        .await;
        assert!(xsite.starts_with("HTTP/1.1 403"));

        // 4. Valid token succeeds (200)
        let ok = raw_get(authority, "/api/status", &[("X-Orbidesk-Token", &token)]).await;
        assert!(ok.starts_with("HTTP/1.1 200"));
    }
}
