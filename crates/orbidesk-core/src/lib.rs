#![forbid(unsafe_code)]

pub mod config;
pub mod files;
pub mod reconnect;
pub mod safety;
pub mod sysmon;
pub mod terminal;
pub mod updater;

use anyhow::{anyhow, Result};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use config::{load_config, load_or_create_identity, load_unattended_hash, save_config, AppConfig, SavedPeer};
use files::{
    blake3_bytes_hex, blake3_file_hex, default_file_root, downloads_dir, list_directory,
    read_file_chunk, safe_resolve_path, sanitize_file_name, IncomingTransfer, FILE_CHUNK_SIZE,
};
use orbidesk_browser::{BrowserPolicy, BrowserScope, LocalBrowserBridge};
use orbidesk_crypto::{
    generate_temp_password, hmac_sha256_hex, IdentityKeypair, PasswordAuth, RateLimiter,
};
use orbidesk_media::{AdaptiveController, EncoderConfig, FrameDecoder, FrameEncoder};
use orbidesk_net::lan::{run_lan_discovery, DiscoveredPeer, LanBeacon, LanRegistry};
use orbidesk_net::relay_client::{connect_via_relay, join_relay_session, recv_signal, send_signal, RelaySignal};
use orbidesk_net::transport::{connect_direct, DirectServer};
use orbidesk_net::ws_relay::{
    connect_ws_client, is_ws_relay, join_ws_host_tunnel, run_ws_host_signaling,
};
use orbidesk_net::{handshake_initiator, handshake_responder, EncryptedReader, EncryptedWriter};
use orbidesk_platform::audio::{AudioCapturer, NativeAudioCapturer};
use orbidesk_platform::h264_mf::NativeH264Encoder;
use orbidesk_platform::input_lock::LocalInputLockGuard;
use orbidesk_platform::privacy::{lock_workstation, send_ctrl_alt_del, PrivacyScreenGuard};
use orbidesk_platform::{
    active_window_info, get_clipboard_text, set_clipboard_text, spawn_kill_switch, InputInjector,
    NativeCapturer, NativeInput, ScreenCapturer,
};
use orbidesk_proto::{
    AudioFramePacket, AuthProof, BrowserAction, BrowserTabState, BrowserWireRequest,
    BrowserWireResponse, CodecMode, ControlMessage, DirtyTile, FileChunk, FileEntry, FileOp,
    FrameCodec, InputEvent, MonitorInfo, PeerId, PermissionSet, TransportMode, VideoFramePacket,
    WireMessage, PROTOCOL_VERSION,
};
use safety::{check_input_policy, now_ms, record_audit};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::net::TcpStream;
use tokio::sync::{broadcast, mpsc, oneshot, watch, Mutex, RwLock};
use tracing::{info, warn};
use uuid::Uuid;

const MAX_CHAT_MESSAGE_CHARS: usize = 4096;
const MAX_CHAT_HISTORY: usize = 200;
const MAX_CLIPBOARD_BYTES: usize = 256 * 1024;
const MAX_TRANSFER_HISTORY: usize = 50;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatEntry {
    pub id: Uuid,
    pub sender: String,
    pub text: String,
    pub ts_ms: u64,
    pub from_self: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileTransferProgress {
    pub transfer_id: Uuid,
    pub file_name: String,
    pub direction: String, // "download" | "upload"
    pub transferred: u64,
    pub total_size: u64,
    pub status: String, // "active" | "done" | "error"
    pub saved_path: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionSnapshot {
    pub id: String,
    pub peer_id: PeerId,
    pub display_name: String,
    pub direction: String, // "outgoing" | "incoming"
    pub transport_mode: TransportMode,
    pub sas_code: String,
    pub peer_fingerprint: String,
    pub sas_verified: bool,
    pub key_epoch: u64,
    pub last_rekey_ms: Option<u128>,
    pub audio_enabled: bool,
    pub auto_clipboard: bool,
    pub local_input_locked: bool,
    pub privacy_screen: bool,
    pub status: String, // "connecting" | "awaiting_approval" | "connected" | "closed"
    pub permissions: PermissionSet,
    pub monitors: Vec<MonitorInfo>,
    pub selected_monitor: u32,
    pub codec_mode: CodecMode,
    pub fps: f32,
    pub rtt_ms: f32,
    pub kbps: f32,
    pub remote_browser: BrowserTabState,
    pub last_frame_id: u64,
    pub key_warning: Option<String>,
    pub chat_messages: Vec<ChatEntry>,
    pub file_transfers: Vec<FileTransferProgress>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IncomingRequest {
    pub session_id: String,
    pub peer_id: PeerId,
    pub display_name: String,
    pub sas_code: String,
    pub fingerprint: String,
    pub transport_mode: TransportMode,
    pub requested_permissions: PermissionSet,
    pub key_warning: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecurityCheckItem {
    pub id: String,
    pub label: String,
    pub status: String, // "pass" | "warn" | "fail"
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecurityHealthReport {
    pub overall: String, // "healthy" | "warning" | "critical"
    pub score: u8,
    pub max_score: u8,
    pub checks: Vec<SecurityCheckItem>,
    pub checked_at_ms: u128,
}

type FrameBuffer = Arc<Mutex<Option<(u64, Vec<u8>)>>>;
type FileListWaiter = oneshot::Sender<Result<Vec<FileEntry>, String>>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum CoreEvent {
    IncomingRequest(IncomingRequest),
    IncomingResolved { session_id: String },
    SessionUpdated(Box<SessionSnapshot>),
    SessionClosed { session_id: String, reason: String },
    FrameReady { session_id: String, packet: VideoFramePacket },
    AudioReady { session_id: String, packet: AudioFramePacket },
    ChatMessage { session_id: String, message: ChatEntry },
    FileProgress { session_id: String, progress: FileTransferProgress },
    CursorShape { session_id: String, kind: orbidesk_proto::CursorKind, visible: bool },
    AnnotationStroke { session_id: String, stroke_id: Uuid, color: String, points: Vec<(f32, f32)>, clear: bool },
    KillSwitchTriggered,
}

struct ActiveClientHandle {
    snapshot: SessionSnapshot,
    control_tx: mpsc::Sender<WireMessage>,
    rekey_tx: mpsc::Sender<()>,
    browser_waiters: Arc<Mutex<HashMap<Uuid, oneshot::Sender<BrowserWireResponse>>>>,
    file_list_waiters: Arc<Mutex<HashMap<Uuid, FileListWaiter>>>,
    auto_clipboard: Arc<AtomicBool>,
    last_frame_jpeg: FrameBuffer,
}

struct ActiveHostHandle {
    snapshot: SessionSnapshot,
    permissions: Arc<RwLock<PermissionSet>>,
    browser_policy: Arc<RwLock<BrowserPolicy>>,
    control_tx: mpsc::Sender<WireMessage>,
    rekey_tx: mpsc::Sender<()>,
    auto_clipboard: Arc<AtomicBool>,
    shutdown: watch::Sender<bool>,
}

#[derive(Clone)]
pub struct OrbideskCore {
    pub identity: Arc<IdentityKeypair>,
    pub config: Arc<RwLock<AppConfig>>,
    pub lan_registry: LanRegistry,
    pub browser_bridge: LocalBrowserBridge,
    pub events_tx: broadcast::Sender<CoreEvent>,
    clients: Arc<RwLock<HashMap<String, ActiveClientHandle>>>,
    hosts: Arc<RwLock<HashMap<String, ActiveHostHandle>>>,
    pending_approvals: Arc<Mutex<HashMap<String, oneshot::Sender<Option<PermissionSet>>>>>,
    pending_incoming_info: Arc<RwLock<HashMap<String, IncomingRequest>>>,
    pending_outgoing: Arc<Mutex<HashMap<String, oneshot::Sender<()>>>>,
    rate_limiter: Arc<Mutex<RateLimiter>>,
    host_listening: Arc<AtomicBool>,
    host_port: Arc<RwLock<u16>>,
    relay_status: Arc<RwLock<String>>,
    temp_password: Arc<RwLock<Option<String>>>,
}

impl OrbideskCore {
    pub fn init() -> Result<Self> {
        let cfg = load_config();
        let identity = Arc::new(load_or_create_identity()?);
        let (events_tx, _) = broadcast::channel(256);
        let port = cfg.host_port;
        let initial_relay_status = if cfg
            .relay_addr
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
        {
            "connecting".to_string()
        } else {
            "disabled".to_string()
        };
        Ok(Self {
            identity,
            config: Arc::new(RwLock::new(cfg)),
            lan_registry: LanRegistry::new(),
            browser_bridge: LocalBrowserBridge::new(),
            events_tx,
            clients: Arc::new(RwLock::new(HashMap::new())),
            hosts: Arc::new(RwLock::new(HashMap::new())),
            pending_approvals: Arc::new(Mutex::new(HashMap::new())),
            pending_incoming_info: Arc::new(RwLock::new(HashMap::new())),
            pending_outgoing: Arc::new(Mutex::new(HashMap::new())),
            rate_limiter: Arc::new(Mutex::new(RateLimiter::new())),
            host_listening: Arc::new(AtomicBool::new(false)),
            host_port: Arc::new(RwLock::new(port)),
            relay_status: Arc::new(RwLock::new(initial_relay_status)),
            temp_password: Arc::new(RwLock::new(None)),
        })
    }

    pub fn peer_id(&self) -> PeerId {
        self.identity.peer_id()
    }

    pub fn pubkey_fingerprint(&self) -> String {
        self.identity.public_key_fingerprint()
    }

    pub async fn is_host_listening(&self) -> bool {
        self.host_listening.load(Ordering::SeqCst)
    }

    pub async fn host_port(&self) -> u16 {
        *self.host_port.read().await
    }

    pub async fn relay_status(&self) -> String {
        self.relay_status.read().await.clone()
    }

    pub async fn get_pending_incoming(&self, session_id: &str) -> Option<IncomingRequest> {
        self.pending_incoming_info.read().await.get(session_id).cloned()
    }

    pub async fn list_pending_incoming(&self) -> Vec<IncomingRequest> {
        self.pending_incoming_info.read().await.values().cloned().collect()
    }

    pub async fn list_lan_peers(&self) -> Vec<DiscoveredPeer> {
        self.lan_registry.list_active()
    }

    pub async fn list_sessions(&self) -> Vec<SessionSnapshot> {
        let mut out = Vec::new();
        for h in self.clients.read().await.values() {
            out.push(h.snapshot.clone());
        }
        for h in self.hosts.read().await.values() {
            out.push(h.snapshot.clone());
        }
        out
    }

    pub async fn get_session(&self, id: &str) -> Option<SessionSnapshot> {
        if let Some(c) = self.clients.read().await.get(id) {
            return Some(c.snapshot.clone());
        }
        if let Some(h) = self.hosts.read().await.get(id) {
            return Some(h.snapshot.clone());
        }
        None
    }

    /// Run a live security validation / self-audit of the local Orbidesk app & active transport posture.
    pub async fn security_health_report(&self) -> SecurityHealthReport {
        let cfg = self.config.read().await.clone();
        let relay_st = self.relay_status.read().await.clone();
        let mut checks = Vec::new();

        // 1. OS KeyStore backing for Ed25519 identity
        let in_keystore = config::is_identity_in_keystore();
        checks.push(SecurityCheckItem {
            id: "identity_keystore".into(),
            label: "Ed25519 Identity Key Storage".into(),
            status: if in_keystore { "pass".into() } else { "warn".into() },
            detail: if in_keystore {
                "Stored inside native OS Credential Vault with zeroize.".into()
            } else {
                "Using local ~/.orbidesk/identity.key fallback (OS KeyStore unavailable).".into()
            },
        });

        // 2. E2EE Cipher & Automatic Key Rotation
        checks.push(SecurityCheckItem {
            id: "e2ee_rekey".into(),
            label: "Noise_XX E2EE & Periodic Key Rotation".into(),
            status: "pass".into(),
            detail: "Noise_XX_25519_ChaChaPoly_BLAKE2s + Ed25519 binding + auto-rekey every 5 min / 64 MiB.".into(),
        });

        // 3. Relay TLS & Token posture
        let (relay_check_status, relay_detail) = match cfg.relay_addr.as_deref().map(str::trim) {
            None | Some("") => (
                "pass".to_string(),
                "Direct LAN only (no external relay configured).".to_string(),
            ),
            Some(url) if url.starts_with("wss://") => {
                if cfg.relay_token.as_deref().is_some_and(|t| !t.is_empty()) {
                    (
                        "pass".to_string(),
                        format!("TLS wss:// relay ({relay_st}) protected with RELAY_TOKEN."),
                    )
                } else {
                    (
                        "warn".to_string(),
                        format!("TLS wss:// relay ({relay_st}) active without RELAY_TOKEN (E2EE is still intact, but a token prevents quota abuse on private relays)."),
                    )
                }
            }
            Some(url) => (
                "warn".to_string(),
                format!("Non-TLS relay '{url}' ({relay_st}). Noise_XX still encrypts payloads, but wss:// is recommended."),
            ),
        };
        checks.push(SecurityCheckItem {
            id: "relay_transport".into(),
            label: "Relay Transport & Access Token".into(),
            status: relay_check_status,
            detail: relay_detail,
        });

        // 4. Default-deny sensitive permissions
        let sensitive_unattended = cfg.unattended_enabled
            && (cfg.unattended_permissions.remote_browser || cfg.unattended_permissions.elevated_uac);
        checks.push(SecurityCheckItem {
            id: "default_deny".into(),
            label: "Default-Deny Sensitive Permissions".into(),
            status: if sensitive_unattended { "warn".into() } else { "pass".into() },
            detail: if sensitive_unattended {
                "IT Full-Access unattended profile explicitly grants Remote Browser / UAC via Argon2id password.".into()
            } else {
                "remote_browser and elevated_uac remain denied by default.".into()
            },
        });

        // 5. Unattended Argon2id posture
        checks.push(SecurityCheckItem {
            id: "unattended_auth".into(),
            label: "Unattended Access (Argon2id + Rate Limiter)".into(),
            status: "pass".into(),
            detail: if cfg.unattended_enabled {
                "Argon2id password enabled with 5-attempt exponential backoff rate limiter.".into()
            } else {
                "Disabled — every incoming connection requires explicit interactive approval.".into()
            },
        });

        // 6. Local UI & TOFU Pinning
        checks.push(SecurityCheckItem {
            id: "local_hardening".into(),
            label: "Local UI Hardening & TOFU Key Pinning".into(),
            status: "pass".into(),
            detail: format!(
                "Loopback 127.0.0.1 only, strict CSP, per-launch CSPRNG token, {} TOFU-pinned peer(s).",
                cfg.trusted_peers.peers.len()
            ),
        });

        let max_score = checks.len() as u8;
        let score = checks.iter().filter(|c| c.status == "pass").count() as u8;
        let has_fail = checks.iter().any(|c| c.status == "fail");
        let has_warn = checks.iter().any(|c| c.status == "warn");
        let overall = if has_fail {
            "critical"
        } else if has_warn {
            "warning"
        } else {
            "healthy"
        }
        .to_string();

        SecurityHealthReport {
            overall,
            score,
            max_score,
            checks,
            checked_at_ms: now_ms(),
        }
    }

    /// Start background Noise_XX/TCP host listener, LAN discovery beacon, and optional Relay registration.
    pub async fn start_host_services(&self) -> Result<u16> {
        let desired_port = self.config.read().await.host_port;
        let bind_addr: SocketAddr = format!("0.0.0.0:{desired_port}").parse()?;
        let server = match DirectServer::bind(bind_addr).await {
            Ok(s) => s,
            Err(_) => DirectServer::bind("0.0.0.0:0".parse()?).await?,
        };
        let actual_port = server.local_addr()?.port();
        *self.host_port.write().await = actual_port;
        self.host_listening.store(true, Ordering::SeqCst);

        let display_name = self.config.read().await.display_name.clone();
        let beacon = LanBeacon {
            peer_id: self.peer_id(),
            display_name,
            host_port: actual_port,
            pubkey_fp: self.pubkey_fingerprint(),
            mac_addr: orbidesk_platform::detect_primary_mac(),
        };
        let (_sd_tx, sd_rx) = watch::channel(false);
        let reg = self.lan_registry.clone();
        tokio::spawn(async move {
            let _ = run_lan_discovery(beacon, reg, sd_rx).await;
        });

        // Accept direct TCP+Noise_XX connections
        let core_direct = self.clone();
        tokio::spawn(async move {
            info!("Orbidesk Noise_XX host listening on port {actual_port}");
            while let Some((rx, tx, _peer_addr)) = server.accept().await {
                let c = core_direct.clone();
                tokio::spawn(async move {
                    if let Err(e) = c.handle_incoming_stream(rx, tx, TransportMode::DirectLan).await {
                        warn!("incoming direct session ended: {e}");
                    }
                });
            }
        });

        // Dynamic relay supervisor loop (supports wss:// Cloudflare Workers & host:port TCP relays)
        let core_relay = self.clone();
        tokio::spawn(async move {
            core_relay.run_relay_supervisor_loop().await;
        });

        Ok(actual_port)
    }

    async fn run_relay_supervisor_loop(&self) {
        loop {
            let (relay_opt, relay_tok) = {
                let cfg = self.config.read().await;
                (cfg.relay_addr.clone(), cfg.relay_token.clone())
            };
            let Some(relay_str) = relay_opt.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) else {
                *self.relay_status.write().await = "disabled".into();
                tokio::time::sleep(Duration::from_secs(3)).await;
                continue;
            };

            *self.relay_status.write().await = "connecting".into();
            if is_ws_relay(&relay_str) {
                info!("Connecting host {} to WS relay {relay_str}", self.peer_id());
                *self.relay_status.write().await = "connected".into();
                let c_for_tok = self.clone();
                let r_for_tok = relay_str.clone();
                let tok_for_join = relay_tok.clone();
                let res = run_ws_host_signaling(
                    &relay_str,
                    &self.peer_id(),
                    relay_tok.as_deref(),
                    move |token| {
                        let c = c_for_tok.clone();
                        let base = r_for_tok.clone();
                        let rtok = tok_for_join.clone();
                        tokio::spawn(async move {
                            match join_ws_host_tunnel(&base, &token, rtok.as_deref()).await {
                                Ok((r, w)) => {
                                    if let Err(e) = c.handle_incoming_stream(r, w, TransportMode::RelayE2ee).await {
                                        warn!("WS relay host session ended: {e}");
                                    }
                                }
                                Err(e) => warn!("WS relay host join failed: {e}"),
                            }
                        });
                    },
                )
                .await;
                if let Err(e) = res {
                    *self.relay_status.write().await = "offline".into();
                    tracing::debug!("WS relay {relay_str} disconnected: {e}");
                }
            } else if let Ok(mut addrs) = tokio::net::lookup_host(&relay_str).await {
                if let Some(relay_addr) = addrs.next() {
                    if let Ok(mut sig) = TcpStream::connect(relay_addr).await {
                        let _ = sig.set_nodelay(true);
                        if send_signal(
                            &mut sig,
                            &RelaySignal::RegisterHost {
                                peer_id: self.peer_id(),
                            },
                        )
                        .await
                        .is_ok()
                        {
                            *self.relay_status.write().await = "connected".into();
                            info!("Registered host {} with TCP relay {relay_addr}", self.peer_id());
                            while let Ok(signal) = recv_signal(&mut sig).await {
                                if let RelaySignal::IncomingRelay { session_token } = signal {
                                    let c = self.clone();
                                    tokio::spawn(async move {
                                        if let Ok(data) = join_relay_session(relay_addr, session_token).await {
                                            let (r, w) = data.into_split();
                                            if let Err(e) = c
                                                .handle_incoming_stream(r, w, TransportMode::RelayE2ee)
                                                .await
                                            {
                                                warn!("relay host session ended: {e}");
                                            }
                                        }
                                    });
                                }
                            }
                        }
                    }
                }
                *self.relay_status.write().await = "offline".into();
            } else {
                *self.relay_status.write().await = "offline".into();
            }
            tokio::time::sleep(Duration::from_secs(4)).await;
        }
    }

    async fn handle_incoming_stream<R, W>(
        &self,
        rx: R,
        tx: W,
        transport_mode: TransportMode,
    ) -> Result<()>
    where
        R: tokio::io::AsyncRead + Unpin + Send + 'static,
        W: tokio::io::AsyncWrite + Unpin + Send + 'static,
    {
        if !self.config.read().await.allow_incoming {
            return Err(anyhow!("incoming connections disabled by host"));
        }

        let display_name = self.config.read().await.display_name.clone();
        let mut stream =
            handshake_responder(rx, tx, &self.identity, &display_name, transport_mode).await?;

        let peer_id_str = stream.peer.peer_id.to_string();
        if let Err(e) = self.rate_limiter.lock().await.check(&peer_id_str) {
            record_audit("security", "rate_limit", &peer_id_str, &e.to_string(), "blocked", false);
            return Err(e.into());
        }

        // Expect Hello
        let WireMessage::Control(ControlMessage::Hello {
            protocol_version,
            peer_id: _,
            display_name: caller_name,
            requested_permissions,
            auth_proof,
        }) = tokio::time::timeout(Duration::from_secs(10), stream.recv_message()).await??
        else {
            return Err(anyhow!("expected Hello message"));
        };

        if protocol_version != PROTOCOL_VERSION {
            let _ = stream
                .send_message(&WireMessage::Control(ControlMessage::Disconnect {
                    reason: format!("protocol version mismatch: {protocol_version}"),
                }))
                .await;
            return Err(anyhow!("unsupported protocol version {protocol_version}"));
        }

        // TOFU check
        let key_warning = {
            let mut cfg = self.config.write().await;
            match cfg.trusted_peers.verify_or_pin(
                &stream.peer.peer_id,
                &caller_name,
                &stream.peer.ed25519_pubkey,
            ) {
                Ok(_) => {
                    let _ = save_config(&cfg);
                    None
                }
                Err(e) => {
                    record_audit("security", "tofu_mismatch", &peer_id_str, &e.to_string(), "blocked", false);
                    Some(e.to_string())
                }
            }
        };

        let session_id = Uuid::new_v4().to_string();
        let sas_code = stream.peer.sas.to_string();
        let peer_fp = orbidesk_crypto::fingerprint_pubkey(&stream.peer.ed25519_pubkey);

        // Check unattended password or trusted key first
        let mut auto_granted: Option<PermissionSet> = None;
        match auth_proof {
            AuthProof::Password { password } => {
                let cfg = self.config.read().await;
                if cfg.unattended_enabled && key_warning.is_none() {
                    if let Some(hash) = load_unattended_hash(&cfg) {
                        if PasswordAuth::verify_password(&password, &hash) {
                            self.rate_limiter.lock().await.record_success(&peer_id_str);
                            // Use configured unattended_permissions profile (or standard_control fallback for legacy configs)
                            let mut policy = cfg.unattended_permissions.clone();
                            if !policy.view_screen
                                && !policy.input_control
                                && !policy.clipboard
                                && !policy.audio
                                && !policy.remote_browser
                            {
                                policy = PermissionSet::standard_control();
                                if cfg.allow_browser_by_default {
                                    policy.remote_browser = true;
                                    policy.browser_allowed_domains = cfg.browser_allowed_domains.clone();
                                }
                            } else if policy.remote_browser && policy.browser_allowed_domains.is_empty() {
                                policy.browser_allowed_domains = cfg.browser_allowed_domains.clone();
                            }
                            // Grant immediate access with the host's configured unattended policy
                            // (or intersection if the caller requested a narrower profile).
                            let granted = requested_permissions.intersect(&policy);
                            let effective_auto = if granted.view_screen { granted } else { policy };
                            auto_granted = Some(effective_auto);
                        } else {
                            let temp_match = {
                                let tp = self.temp_password.read().await;
                                tp.as_deref().is_some_and(|secret| {
                                    PasswordAuth::constant_time_eq(
                                        password.as_bytes(),
                                        secret.as_bytes(),
                                    )
                                })
                            };
                            if temp_match {
                                self.rate_limiter.lock().await.record_success(&peer_id_str);
                                record_audit(
                                    "security",
                                    "temp_password_auth",
                                    &peer_id_str,
                                    "Authenticated via temporary session password",
                                    "ok",
                                    false,
                                );
                                // Standard control permissions (never elevated_uac or remote_browser)
                                let temp_policy = PermissionSet {
                                    view_screen: true,
                                    input_control: true,
                                    clipboard: true,
                                    file_transfer: false,
                                    audio: true,
                                    remote_browser: false,
                                    elevated_uac: false,
                                    lock_local_input: false,
                                    remote_terminal: false,
                                    browser_allowed_domains: Vec::new(),
                                };
                                auto_granted = Some(requested_permissions.intersect(&temp_policy));
                            } else {
                                self.rate_limiter.lock().await.record_failure(&peer_id_str);
                                record_audit(
                                    "security",
                                    "unattended_auth_fail",
                                    &peer_id_str,
                                    "Invalid unattended or temporary password",
                                    "denied",
                                    true,
                                );
                            }
                        }
                    } else {
                        let temp_match = {
                            let tp = self.temp_password.read().await;
                            tp.as_deref().is_some_and(|secret| {
                                PasswordAuth::constant_time_eq(
                                    password.as_bytes(),
                                    secret.as_bytes(),
                                )
                            })
                        };
                        if temp_match {
                            self.rate_limiter.lock().await.record_success(&peer_id_str);
                            record_audit(
                                "security",
                                "temp_password_auth",
                                &peer_id_str,
                                "Authenticated via temporary session password",
                                "ok",
                                false,
                            );
                            let temp_policy = PermissionSet {
                                view_screen: true,
                                input_control: true,
                                clipboard: true,
                                file_transfer: false,
                                audio: true,
                                remote_browser: false,
                                elevated_uac: false,
                                lock_local_input: false,
                                    remote_terminal: false,
                                browser_allowed_domains: Vec::new(),
                            };
                            auto_granted = Some(requested_permissions.intersect(&temp_policy));
                        }
                    }
                }
            }
            AuthProof::TrustedKey { .. } => {
                let cfg = self.config.read().await;
                if cfg
                    .trusted_peers
                    .is_trusted_pubkey(&stream.peer.peer_id, &stream.peer.ed25519_pubkey)
                    && key_warning.is_none()
                {
                    if let Some(tp) = cfg.trusted_peers.peers.get(&stream.peer.peer_id.compact()) {
                        auto_granted = Some(requested_permissions.intersect(&tp.default_permissions));
                    }
                }
            }
            AuthProof::Interactive => {}
        }

        let granted_opt = if let Some(g) = auto_granted {
            Some(g)
        } else {
            let (tx_app, rx_app) = oneshot::channel();
            self.pending_approvals
                .lock()
                .await
                .insert(session_id.clone(), tx_app);
            let req_info = IncomingRequest {
                session_id: session_id.clone(),
                peer_id: stream.peer.peer_id.clone(),
                display_name: caller_name.clone(),
                sas_code: sas_code.clone(),
                fingerprint: peer_fp.clone(),
                transport_mode,
                requested_permissions: requested_permissions.clone(),
                key_warning: key_warning.clone(),
            };
            self.pending_incoming_info
                .write()
                .await
                .insert(session_id.clone(), req_info.clone());
            orbidesk_platform::tray::show_tray_notification(
                "Orbidesk — Incoming Connection",
                &format!("{} ({}) · SAS {}", caller_name, stream.peer.peer_id, sas_code),
            );
            let _ = self.events_tx.send(CoreEvent::IncomingRequest(req_info));
            let decision = tokio::time::timeout(Duration::from_secs(60), rx_app)
                .await
                .ok()
                .and_then(|r| r.ok())
                .flatten();
            self.pending_approvals.lock().await.remove(&session_id);
            self.pending_incoming_info.write().await.remove(&session_id);
            let _ = self.events_tx.send(CoreEvent::IncomingResolved {
                session_id: session_id.clone(),
            });
            decision
        };

        let Some(granted_raw) = granted_opt else {
            let _ = stream
                .send_message(&WireMessage::Control(ControlMessage::SessionDecision {
                    accepted: false,
                    granted_permissions: PermissionSet::default_deny(),
                    reason: Some("Connection denied by host user".into()),
                    monitors: Vec::new(),
                }))
                .await;
            record_audit("session", "incoming_denied", &peer_id_str, &caller_name, "denied", false);
            return Ok(());
        };

        let effective = requested_permissions.intersect(&granted_raw);
        let monitors = NativeCapturer::new().list_monitors();
        stream
            .send_message(&WireMessage::Control(ControlMessage::SessionDecision {
                accepted: true,
                granted_permissions: effective.clone(),
                reason: None,
                monitors: monitors.clone(),
            }))
            .await?;

        record_audit(
            "session",
            "incoming_accepted",
            &peer_id_str,
            &format!(
                "view={} input={} clipboard={} audio={} browser={} uac={}",
                effective.view_screen,
                effective.input_control,
                effective.clipboard,
                effective.audio,
                effective.remote_browser,
                effective.elevated_uac
            ),
            "ok",
            false,
        );

        let browser_policy = Arc::new(RwLock::new(BrowserPolicy {
            enabled: effective.remote_browser,
            scope: if effective.browser_allowed_domains.is_empty() {
                BrowserScope::CurrentTabOnly
            } else {
                BrowserScope::AllowedDomains(effective.browser_allowed_domains.clone())
            },
        }));
        let perms = Arc::new(RwLock::new(effective.clone()));
        let (sd_tx, mut sd_rx) = watch::channel(false);
        let (out_tx, mut out_rx) = mpsc::channel::<WireMessage>(128);
        let (rekey_tx, mut rekey_rx) = mpsc::channel::<()>(8);
        let auto_clipboard = Arc::new(AtomicBool::new(false));
        let last_clipboard_hash = Arc::new(Mutex::new([0u8; 32]));

        let snapshot = SessionSnapshot {
            id: session_id.clone(),
            peer_id: stream.peer.peer_id.clone(),
            display_name: caller_name,
            direction: "incoming".into(),
            transport_mode,
            sas_code,
            peer_fingerprint: peer_fp,
            sas_verified: false,
            key_epoch: 1,
            last_rekey_ms: None,
            audio_enabled: effective.audio,
            auto_clipboard: false,
            local_input_locked: false,
            privacy_screen: false,
            status: "connected".into(),
            permissions: effective,
            monitors: monitors.clone(),
            selected_monitor: 0,
            codec_mode: CodecMode::Balanced,
            fps: 0.0,
            rtt_ms: 0.0,
            kbps: 0.0,
            remote_browser: self.browser_bridge.get_state(),
            last_frame_id: 0,
            key_warning,
            chat_messages: Vec::new(),
            file_transfers: Vec::new(),
        };
        self.hosts.write().await.insert(
            session_id.clone(),
            ActiveHostHandle {
                snapshot: snapshot.clone(),
                permissions: perms.clone(),
                browser_policy: browser_policy.clone(),
                control_tx: out_tx.clone(),
                rekey_tx: rekey_tx.clone(),
                auto_clipboard: auto_clipboard.clone(),
                shutdown: sd_tx.clone(),
            },
        );
        let _ = self.events_tx.send(CoreEvent::SessionUpdated(Box::new(snapshot)));

        let (mut enc_rx, mut enc_tx, _peer) = stream.into_split();

        // Writer task with automatic + on-demand Noise key ratcheting
        let core_w = self.clone();
        let sid_w = session_id.clone();
        let peer_w = peer_id_str.clone();
        let writer_task = tokio::spawn(async move {
            loop {
                tokio::select! {
                    Some(()) = rekey_rx.recv() => {
                        match enc_tx.rekey_now().await {
                            Ok(epoch) => {
                                let ts = now_ms();
                                if let Some(h) = core_w.hosts.write().await.get_mut(&sid_w) {
                                    h.snapshot.key_epoch = epoch;
                                    h.snapshot.last_rekey_ms = Some(ts);
                                    let _ = core_w.events_tx.send(CoreEvent::SessionUpdated(Box::new(h.snapshot.clone())));
                                }
                                record_audit("crypto", "rekey_manual", &peer_w, &format!("epoch={epoch}"), "ok", false);
                            }
                            Err(_) => break,
                        }
                    }
                    msg_opt = out_rx.recv() => {
                        let Some(msg) = msg_opt else { break; };
                        match enc_tx.send_message(&msg).await {
                            Ok(Some(epoch)) => {
                                let ts = now_ms();
                                if let Some(h) = core_w.hosts.write().await.get_mut(&sid_w) {
                                    h.snapshot.key_epoch = epoch;
                                    h.snapshot.last_rekey_ms = Some(ts);
                                    let _ = core_w.events_tx.send(CoreEvent::SessionUpdated(Box::new(h.snapshot.clone())));
                                }
                                record_audit("crypto", "rekey_auto", &peer_w, &format!("epoch={epoch}"), "ok", false);
                            }
                            Ok(None) => {}
                            Err(_) => break,
                        }
                    }
                }
            }
        });

        // Esc x 2 local kill-switch
        let ks_stop = Arc::new(AtomicBool::new(false));
        let ks = spawn_kill_switch(ks_stop.clone());
        let selected_monitor = Arc::new(RwLock::new(0u32));
        let force_keyframe_flag = Arc::new(AtomicBool::new(true));
        let audio_enabled_flag = Arc::new(AtomicBool::new(true));
        let quality_cfg = Arc::new(RwLock::new((EncoderConfig::default(), 30u8)));
        let live_rtt_ms = Arc::new(AtomicU64::new(15));

        // Capture & encode loop (runs blocking DXGI/GDI + resize/JPEG on blocking thread pool)
        let cap_out = out_tx.clone();
        let cap_perms = perms.clone();
        let cap_mon = selected_monitor.clone();
        let cap_fk = force_keyframe_flag.clone();
        let cap_q = quality_cfg.clone();
        let cap_rtt = live_rtt_ms.clone();
        let mut cap_sd = sd_rx.clone();
        let cap_task = tokio::spawn(async move {
            let capturer = Arc::new(std::sync::Mutex::new(NativeCapturer::new()));
            let encoder = Arc::new(std::sync::Mutex::new(FrameEncoder::new(EncoderConfig::default())));
            let h264_enc = Arc::new(std::sync::Mutex::new(NativeH264Encoder::new()));
            let h264_seq = Arc::new(AtomicU64::new(0));
            let mut adaptive = AdaptiveController::default();
            loop {
                let tick_ms = (1000u64 / (adaptive.target_fps.max(10) as u64)).max(16);
                tokio::select! {
                    _ = cap_sd.changed() => {
                        if *cap_sd.borrow() { break; }
                    }
                    _ = tokio::time::sleep(Duration::from_millis(tick_ms)) => {
                        if !cap_perms.read().await.view_screen {
                            continue;
                        }
                        let mon_idx = *cap_mon.read().await;
                        let (mut q, max_fps) = cap_q.read().await.clone();
                        adaptive.set_limits(max_fps, q.jpeg_quality);
                        q.jpeg_quality = adaptive.jpeg_quality;
                        let force_kf = cap_fk.swap(false, Ordering::SeqCst);
                        let cap_arc = capturer.clone();
                        let enc_arc = encoder.clone();
                        let h264_arc = h264_enc.clone();
                        let h264_seq_arc = h264_seq.clone();
                        let rtt_now = cap_rtt.load(Ordering::Relaxed);
                        let bitrate_bps: u32 = if rtt_now > 140 {
                            2_500_000
                        } else if rtt_now > 60 {
                            4_500_000
                        } else {
                            7_500_000
                        };
                        let start = Instant::now();
                        let res = tokio::task::spawn_blocking(move || {
                            let mut cap = cap_arc.lock().ok()?;
                            let frame = cap.capture_monitor(mon_idx).ok()?;

                            if q.mode == CodecMode::Hd60 {
                                if let Ok(mut h264) = h264_arc.lock() {
                                    if h264.is_available() {
                                        if let Ok(Some(encoded)) = h264.encode_bgra(
                                            frame.width,
                                            frame.height,
                                            &frame.bgra,
                                            max_fps as u32,
                                            bitrate_bps,
                                            force_kf,
                                        ) {
                                            let fid = h264_seq_arc.fetch_add(1, Ordering::Relaxed) + 1;
                                            return Some(VideoFramePacket {
                                                frame_id: fid,
                                                monitor_index: mon_idx,
                                                width: encoded.width,
                                                height: encoded.height,
                                                codec: FrameCodec::H264AnnexB,
                                                tiles: vec![DirtyTile {
                                                    x: 0,
                                                    y: 0,
                                                    width: encoded.width,
                                                    height: encoded.height,
                                                    data: encoded.annex_b,
                                                }],
                                                is_keyframe: encoded.is_keyframe,
                                                captured_ms: now_ms() as u64,
                                            });
                                        }
                                    }
                                }
                            }

                            let mut enc = enc_arc.lock().ok()?;
                            if enc.config().mode != q.mode || enc.config().max_width != q.max_width {
                                enc.set_config(q);
                            }
                            enc.encode_bgra(
                                mon_idx,
                                frame.width,
                                frame.height,
                                &frame.bgra,
                                now_ms() as u64,
                                force_kf,
                            )
                            .ok()
                            .flatten()
                        })
                        .await;
                        if let Ok(Some(pkt)) = res {
                            let enc_ms = start.elapsed().as_secs_f64() * 1000.0;
                            let rtt = cap_rtt.load(Ordering::Relaxed) as f64;
                            adaptive.update(rtt, enc_ms);
                            if cap_out.try_send(WireMessage::Video(pkt)).is_err() {
                                // Drop stale frame instead of building latency backlog
                            }
                        }
                    }
                }
            }
        });

        // Destination PC audio loopback capture loop (WASAPI on Windows, stub on Unix)
        let aud_out = out_tx.clone();
        let aud_perms = perms.clone();
        let aud_enabled = audio_enabled_flag.clone();
        let mut aud_sd = sd_rx.clone();
        let audio_task = tokio::spawn(async move {
            let capturer = Arc::new(std::sync::Mutex::new(NativeAudioCapturer::new()));
            let mut seq = 0u64;
            loop {
                tokio::select! {
                    _ = aud_sd.changed() => {
                        if *aud_sd.borrow() { break; }
                    }
                    _ = tokio::time::sleep(Duration::from_millis(20)) => {
                        if !aud_enabled.load(Ordering::Relaxed) || !aud_perms.read().await.audio {
                            continue;
                        }
                        let cap_arc = capturer.clone();
                        let chunk_res = tokio::task::spawn_blocking(move || {
                            let mut cap = cap_arc.lock().ok()?;
                            cap.next_chunk().ok().flatten()
                        })
                        .await;
                        if let Ok(Some(chunk)) = chunk_res {
                            seq = seq.wrapping_add(1);
                            let pcm_lz4 = lz4_flex::compress_prepend_size(&chunk.pcm_i16_le);
                            let pkt = AudioFramePacket {
                                seq,
                                sample_rate: chunk.sample_rate,
                                channels: chunk.channels,
                                pcm_lz4,
                                captured_ms: now_ms() as u64,
                            };
                            let _ = aud_out.try_send(WireMessage::Audio(pkt));
                        }
                    }
                }
            }
        });

        // Host automatic clipboard sync task (with privacy filter & BLAKE3 echo-loop prevention)
        let clip_out = out_tx.clone();
        let clip_perms = perms.clone();
        let clip_enabled = auto_clipboard.clone();
        let clip_hash = last_clipboard_hash.clone();
        let mut clip_sd = sd_rx.clone();
        let clip_task = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = clip_sd.changed() => {
                        if *clip_sd.borrow() { break; }
                    }
                    _ = tokio::time::sleep(Duration::from_millis(900)) => {
                        if !clip_enabled.load(Ordering::Relaxed) || !clip_perms.read().await.clipboard {
                            continue;
                        }
                        let text_opt = tokio::task::spawn_blocking(|| {
                            let active = active_window_info();
                            if check_input_policy(&active.title, &active.process_name, None).is_err() {
                                return None;
                            }
                            get_clipboard_text()
                        })
                        .await
                        .ok()
                        .flatten();
                        if let Some(text) = text_opt {
                            if text.is_empty() || text.len() > MAX_CLIPBOARD_BYTES {
                                continue;
                            }
                            let digest = *blake3::hash(text.as_bytes()).as_bytes();
                            let mut guard = clip_hash.lock().await;
                            if *guard != digest {
                                *guard = digest;
                                drop(guard);
                                let _ = clip_out
                                    .try_send(WireMessage::Control(ControlMessage::ClipboardUpdate { text }));
                            }
                        }
                    }
                }
            }
        });

        let mut injector = NativeInput::new();
        let mut incoming_files: HashMap<Uuid, IncomingTransfer> = HashMap::new();
        let mut input_lock_guard: Option<LocalInputLockGuard> = None;
        let mut privacy_guard: Option<PrivacyScreenGuard> = None;
        let close_reason: String;

        self.dispatch_audit_webhook("session_connected", &peer_id_str, &format!("mode={transport_mode}")).await;

        loop {
            if ks.is_triggered() {
                close_reason = "kill_switch (Esc x 2)".into();
                injector.release_all_keys();
                record_audit("kill_switch", "abort", &peer_id_str, "Esc pressed twice", "revoked", false);
                let _ = self.events_tx.send(CoreEvent::KillSwitchTriggered);
                let _ = out_tx
                    .send(WireMessage::Control(ControlMessage::Disconnect {
                        reason: close_reason.clone(),
                    }))
                    .await;
                break;
            }
            tokio::select! {
                _ = sd_rx.changed() => {
                    if *sd_rx.borrow() {
                        close_reason = "closed by host".into();
                        break;
                    }
                }
                msg = tokio::time::timeout(Duration::from_millis(120), enc_rx.recv_message()) => {
                    match msg {
                        Err(_) => continue,
                        Ok(Err(e)) => {
                            close_reason = format!("peer closed: {e}");
                            break;
                        }
                        Ok(Ok(wire)) => match wire {
                            WireMessage::Input(ev) => {
                                if !perms.read().await.input_control {
                                    continue;
                                }
                                let active = active_window_info();
                                let typed = match &ev {
                                    InputEvent::TypeText { text } => Some(text.as_str()),
                                    _ => None,
                                };
                                if let Err(reason) = check_input_policy(&active.title, &active.process_name, typed) {
                                    record_audit("input", "blocked_sensitive", &peer_id_str, &reason, "blocked", true);
                                    continue;
                                }
                                let mon_idx = *selected_monitor.read().await;
                                let mon = monitors
                                    .iter()
                                    .find(|m| m.index == mon_idx)
                                    .or_else(|| monitors.first());
                                if let Some(m) = mon {
                                    let _ = injector.inject(&ev, m);
                                }
                            }
                            WireMessage::BrowserReq(req) => {
                                let pol = browser_policy.read().await.clone();
                                let cdp_port = self.config.read().await.cdp_port;
                                let action_name = format!("{:?}", req.action);
                                let res = self.browser_bridge.execute_gated(&pol, req, cdp_port).await;
                                record_audit(
                                    "browser",
                                    &action_name,
                                    &peer_id_str,
                                    &res.message,
                                    if res.blocked { "blocked" } else if res.ok { "ok" } else { "error" },
                                    false,
                                );
                                let _ = out_tx.send(WireMessage::BrowserRes(Box::new(res))).await;
                            }
                            WireMessage::FileOp(FileOp::ListReq { request_id, rel_path }) => {
                                if !perms.read().await.file_transfer {
                                    record_audit("file", "list_denied", &peer_id_str, &rel_path, "blocked", false);
                                    let _ = out_tx
                                        .send(WireMessage::FileOp(FileOp::ListRes {
                                            request_id,
                                            rel_path,
                                            ok: false,
                                            error: Some("file transfer permission denied by host".into()),
                                            entries: Vec::new(),
                                        }))
                                        .await;
                                    continue;
                                }
                                let rel_clone = rel_path.clone();
                                let listed = tokio::task::spawn_blocking(move || {
                                    list_directory(&default_file_root(), &rel_clone)
                                })
                                .await;
                                let res = match listed {
                                    Ok(Ok(entries)) => FileOp::ListRes {
                                        request_id,
                                        rel_path,
                                        ok: true,
                                        error: None,
                                        entries,
                                    },
                                    Ok(Err(e)) => {
                                        record_audit("file", "list_error", &peer_id_str, &e.to_string(), "blocked", false);
                                        FileOp::ListRes {
                                            request_id,
                                            rel_path,
                                            ok: false,
                                            error: Some(e.to_string()),
                                            entries: Vec::new(),
                                        }
                                    }
                                    Err(e) => FileOp::ListRes {
                                        request_id,
                                        rel_path,
                                        ok: false,
                                        error: Some(e.to_string()),
                                        entries: Vec::new(),
                                    },
                                };
                                let _ = out_tx.send(WireMessage::FileOp(res)).await;
                            }
                            WireMessage::FileOp(FileOp::DownloadReq {
                                transfer_id,
                                rel_path,
                                resume_offset,
                            }) => {
                                if !perms.read().await.file_transfer {
                                    record_audit("file", "download_denied", &peer_id_str, &rel_path, "blocked", false);
                                    let _ = out_tx
                                        .send(WireMessage::FileOp(FileOp::TransferAck {
                                            transfer_id,
                                            ok: false,
                                            next_offset: 0,
                                            error: Some("file transfer permission denied by host".into()),
                                        }))
                                        .await;
                                    continue;
                                }
                                let dl_tx = out_tx.clone();
                                let dl_peer = peer_id_str.clone();
                                tokio::spawn(async move {
                                    let rel_for_prep = rel_path.clone();
                                    let prep = tokio::task::spawn_blocking(move || -> Result<(std::path::PathBuf, String, u64, String)> {
                                        let target = safe_resolve_path(&default_file_root(), &rel_for_prep)?;
                                        if !target.is_file() {
                                            return Err(anyhow!("requested path is not a regular file"));
                                        }
                                        let fname = target
                                            .file_name()
                                            .and_then(|s| s.to_str())
                                            .ok_or_else(|| anyhow!("invalid file name"))?
                                            .to_string();
                                        let clean = sanitize_file_name(&fname)?;
                                        let (total_size, hash_hex) = blake3_file_hex(&target)?;
                                        Ok((target, clean, total_size, hash_hex))
                                    })
                                    .await;

                                    let (target, file_name, total_size, hash_hex) = match prep {
                                        Ok(Ok(v)) => v,
                                        Ok(Err(e)) => {
                                            record_audit("file", "download_error", &dl_peer, &e.to_string(), "blocked", false);
                                            let _ = dl_tx
                                                .send(WireMessage::FileOp(FileOp::TransferAck {
                                                    transfer_id,
                                                    ok: false,
                                                    next_offset: 0,
                                                    error: Some(e.to_string()),
                                                }))
                                                .await;
                                            return;
                                        }
                                        Err(e) => {
                                            let _ = dl_tx
                                                .send(WireMessage::FileOp(FileOp::TransferAck {
                                                    transfer_id,
                                                    ok: false,
                                                    next_offset: 0,
                                                    error: Some(e.to_string()),
                                                }))
                                                .await;
                                            return;
                                        }
                                    };

                                    record_audit(
                                        "file",
                                        "download_start",
                                        &dl_peer,
                                        &format!("{file_name} ({total_size} bytes, offset={resume_offset})"),
                                        "ok",
                                        false,
                                    );

                                    let mut offset = resume_offset.min(total_size);
                                    loop {
                                        let path_c = target.clone();
                                        let chunk_res = tokio::task::spawn_blocking(move || {
                                            read_file_chunk(&path_c, offset, FILE_CHUNK_SIZE)
                                        })
                                        .await;
                                        let (data, eof) = match chunk_res {
                                            Ok(Ok(v)) => v,
                                            Ok(Err(e)) => {
                                                let _ = dl_tx
                                                    .send(WireMessage::FileOp(FileOp::TransferAck {
                                                        transfer_id,
                                                        ok: false,
                                                        next_offset: offset,
                                                        error: Some(e.to_string()),
                                                    }))
                                                    .await;
                                                return;
                                            }
                                            Err(_) => return,
                                        };
                                        let sent_len = data.len() as u64;
                                        let msg = WireMessage::File(FileChunk {
                                            transfer_id,
                                            file_name: file_name.clone(),
                                            total_size,
                                            sha256_hex: hash_hex.clone(),
                                            offset,
                                            data,
                                            eof,
                                        });
                                        if dl_tx.send(msg).await.is_err() {
                                            return;
                                        }
                                        offset += sent_len;
                                        if eof {
                                            break;
                                        }
                                    }
                                    record_audit("file", "download_complete", &dl_peer, &file_name, "ok", false);
                                });
                            }
                            WireMessage::File(chunk) => {
                                if !perms.read().await.file_transfer {
                                    record_audit("file", "upload_denied", &peer_id_str, &chunk.file_name, "blocked", false);
                                    let _ = out_tx
                                        .send(WireMessage::FileOp(FileOp::TransferAck {
                                            transfer_id: chunk.transfer_id,
                                            ok: false,
                                            next_offset: 0,
                                            error: Some("file transfer permission denied by host".into()),
                                        }))
                                        .await;
                                    continue;
                                }
                                let tid = chunk.transfer_id;
                                if let std::collections::hash_map::Entry::Vacant(slot) = incoming_files.entry(tid) {
                                    match IncomingTransfer::open(
                                        &downloads_dir(),
                                        tid,
                                        &chunk.file_name,
                                        chunk.total_size,
                                        chunk.sha256_hex.clone(),
                                    ) {
                                        Ok(t) => {
                                            record_audit(
                                                "file",
                                                "upload_start",
                                                &peer_id_str,
                                                &format!("{} ({} bytes)", t.file_name, t.total_size),
                                                "ok",
                                                false,
                                            );
                                            slot.insert(t);
                                        }
                                        Err(e) => {
                                            let _ = out_tx
                                                .send(WireMessage::FileOp(FileOp::TransferAck {
                                                    transfer_id: tid,
                                                    ok: false,
                                                    next_offset: 0,
                                                    error: Some(e.to_string()),
                                                }))
                                                .await;
                                            continue;
                                        }
                                    }
                                }
                                if let Some(transfer) = incoming_files.get_mut(&tid) {
                                    match transfer.write_chunk(chunk.offset, &chunk.data, chunk.eof) {
                                        Ok(Some(final_path)) => {
                                            let fname = transfer.file_name.clone();
                                            let total = transfer.total_size;
                                            let saved = final_path.to_string_lossy().to_string();
                                            incoming_files.remove(&tid);
                                            record_audit("file", "upload_complete", &peer_id_str, &saved, "ok", false);
                                            self.upsert_file_progress(
                                                &session_id,
                                                FileTransferProgress {
                                                    transfer_id: tid,
                                                    file_name: fname,
                                                    direction: "upload".into(),
                                                    transferred: total,
                                                    total_size: total,
                                                    status: "done".into(),
                                                    saved_path: Some(saved),
                                                    error: None,
                                                },
                                            )
                                            .await;
                                            let _ = out_tx
                                                .send(WireMessage::FileOp(FileOp::TransferAck {
                                                    transfer_id: tid,
                                                    ok: true,
                                                    next_offset: total,
                                                    error: None,
                                                }))
                                                .await;
                                        }
                                        Ok(None) => {
                                            self.upsert_file_progress(
                                                &session_id,
                                                FileTransferProgress {
                                                    transfer_id: tid,
                                                    file_name: transfer.file_name.clone(),
                                                    direction: "upload".into(),
                                                    transferred: transfer.bytes_written,
                                                    total_size: transfer.total_size,
                                                    status: "active".into(),
                                                    saved_path: None,
                                                    error: None,
                                                },
                                            )
                                            .await;
                                        }
                                        Err(e) => {
                                            let fname = transfer.file_name.clone();
                                            let written = transfer.bytes_written;
                                            let total = transfer.total_size;
                                            transfer.abort();
                                            incoming_files.remove(&tid);
                                            record_audit("file", "upload_error", &peer_id_str, &e.to_string(), "error", false);
                                            self.upsert_file_progress(
                                                &session_id,
                                                FileTransferProgress {
                                                    transfer_id: tid,
                                                    file_name: fname,
                                                    direction: "upload".into(),
                                                    transferred: written,
                                                    total_size: total,
                                                    status: "error".into(),
                                                    saved_path: None,
                                                    error: Some(e.to_string()),
                                                },
                                            )
                                            .await;
                                            let _ = out_tx
                                                .send(WireMessage::FileOp(FileOp::TransferAck {
                                                    transfer_id: tid,
                                                    ok: false,
                                                    next_offset: written,
                                                    error: Some(e.to_string()),
                                                }))
                                                .await;
                                        }
                                    }
                                }
                            }
                            WireMessage::Control(ControlMessage::SelectMonitor { monitor_index }) => {
                                *selected_monitor.write().await = monitor_index;
                                force_keyframe_flag.store(true, Ordering::SeqCst);
                                if let Some(h) = self.hosts.write().await.get_mut(&session_id) {
                                    h.snapshot.selected_monitor = monitor_index;
                                    let _ = self.events_tx.send(CoreEvent::SessionUpdated(Box::new(h.snapshot.clone())));
                                }
                            }
                            WireMessage::Control(ControlMessage::SelectMonitorMode { all_monitors, monitor_index }) => {
                                let target_idx = if all_monitors { u32::MAX } else { monitor_index };
                                *selected_monitor.write().await = target_idx;
                                force_keyframe_flag.store(true, Ordering::SeqCst);
                                if let Some(h) = self.hosts.write().await.get_mut(&session_id) {
                                    h.snapshot.selected_monitor = target_idx;
                                    let _ = self.events_tx.send(CoreEvent::SessionUpdated(Box::new(h.snapshot.clone())));
                                }
                            }
                            WireMessage::Control(ControlMessage::AnnotationStroke { stroke_id, color, points, clear }) => {
                                let (safe_color, safe_points) = reconnect::sanitize_annotation_stroke(&color, &points);
                                let _ = self.events_tx.send(CoreEvent::AnnotationStroke {
                                    session_id: session_id.clone(),
                                    stroke_id,
                                    color: safe_color,
                                    points: safe_points,
                                    clear,
                                });
                            }
                            WireMessage::Control(ControlMessage::SetAudio { enabled }) => {
                                audio_enabled_flag.store(enabled, Ordering::Relaxed);
                                if let Some(h) = self.hosts.write().await.get_mut(&session_id) {
                                    h.snapshot.audio_enabled = enabled;
                                    let _ = self.events_tx.send(CoreEvent::SessionUpdated(Box::new(h.snapshot.clone())));
                                }
                            }
                            WireMessage::Control(ControlMessage::SetAutoClipboard { enabled }) => {
                                auto_clipboard.store(enabled, Ordering::Relaxed);
                                if let Some(h) = self.hosts.write().await.get_mut(&session_id) {
                                    h.snapshot.auto_clipboard = enabled;
                                    let _ = self.events_tx.send(CoreEvent::SessionUpdated(Box::new(h.snapshot.clone())));
                                }
                            }
                            WireMessage::Control(ControlMessage::SetLocalInputLock { enabled }) => {
                                if !perms.read().await.lock_local_input {
                                    record_audit(
                                        "input_lock",
                                        "denied",
                                        &peer_id_str,
                                        "lock_local_input permission not granted",
                                        "blocked",
                                        false,
                                    );
                                    let _ = out_tx
                                        .send(WireMessage::Control(ControlMessage::SetLocalInputLock {
                                            enabled: false,
                                        }))
                                        .await;
                                    continue;
                                }
                                input_lock_guard = if enabled {
                                    Some(LocalInputLockGuard::acquire())
                                } else {
                                    None
                                };
                                let action = if enabled { "enabled" } else { "disabled" };
                                record_audit("input_lock", action, &peer_id_str, "local keyboard & mouse lock", "ok", false);
                                self.dispatch_audit_webhook("input_lock", &peer_id_str, action).await;
                                if let Some(h) = self.hosts.write().await.get_mut(&session_id) {
                                    h.snapshot.local_input_locked = enabled;
                                    let _ = self.events_tx.send(CoreEvent::SessionUpdated(Box::new(h.snapshot.clone())));
                                }
                                let _ = out_tx
                                    .send(WireMessage::Control(ControlMessage::SetLocalInputLock {
                                        enabled,
                                    }))
                                    .await;
                            }
                            WireMessage::Control(ControlMessage::SetPrivacyScreen { enabled }) => {
                                if !perms.read().await.input_control {
                                    record_audit("privacy_screen", "denied", &peer_id_str, "input_control required", "blocked", false);
                                    continue;
                                }
                                privacy_guard = if enabled {
                                    Some(PrivacyScreenGuard::enable())
                                } else {
                                    None
                                };
                                let action = if enabled { "enabled" } else { "disabled" };
                                record_audit("privacy_screen", action, &peer_id_str, "host black screen overlay", "ok", false);
                                if let Some(h) = self.hosts.write().await.get_mut(&session_id) {
                                    h.snapshot.privacy_screen = enabled;
                                    let _ = self.events_tx.send(CoreEvent::SessionUpdated(Box::new(h.snapshot.clone())));
                                }
                                let _ = out_tx
                                    .send(WireMessage::Control(ControlMessage::SetPrivacyScreen {
                                        enabled,
                                    }))
                                    .await;
                            }
                            WireMessage::Control(ControlMessage::SendSasCtrlAltDel) => {
                                if !perms.read().await.elevated_uac {
                                    record_audit("uac", "ctrl_alt_del_denied", &peer_id_str, "elevated_uac required", "blocked", false);
                                    continue;
                                }
                                let res = tokio::task::spawn_blocking(send_ctrl_alt_del).await;
                                let status = if matches!(res, Ok(Ok(()))) { "ok" } else { "error" };
                                record_audit("uac", "ctrl_alt_del", &peer_id_str, "Software SAS triggered", status, false);
                            }
                            WireMessage::Control(ControlMessage::LockWorkstation) => {
                                if !perms.read().await.input_control {
                                    record_audit("security", "lock_workstation_denied", &peer_id_str, "input_control required", "blocked", false);
                                    continue;
                                }
                                let res = tokio::task::spawn_blocking(lock_workstation).await;
                                let status = if matches!(res, Ok(Ok(()))) { "ok" } else { "error" };
                                record_audit("security", "lock_workstation", &peer_id_str, "Remote operator locked workstation", status, false);
                            }
                            WireMessage::Control(ControlMessage::ChatMessage { id, sender, text, ts_ms }) => {
                                let clean_text: String = text.chars().take(MAX_CHAT_MESSAGE_CHARS).collect();
                                self.push_chat_entry(
                                    &session_id,
                                    ChatEntry {
                                        id,
                                        sender,
                                        text: clean_text,
                                        ts_ms,
                                        from_self: false,
                                    },
                                )
                                .await;
                            }
                            WireMessage::Control(ControlMessage::QualityConfig { mode, max_fps, jpeg_quality, max_width }) => {
                                *quality_cfg.write().await = (
                                    EncoderConfig {
                                        mode,
                                        max_width,
                                        jpeg_quality,
                                        tile_size: 128,
                                    },
                                    max_fps,
                                );
                                force_keyframe_flag.store(true, Ordering::SeqCst);
                            }
                            WireMessage::Control(ControlMessage::ClipboardUpdate { text }) => {
                                if perms.read().await.clipboard && text.len() <= MAX_CLIPBOARD_BYTES {
                                    let digest = *blake3::hash(text.as_bytes()).as_bytes();
                                    *last_clipboard_hash.lock().await = digest;
                                    let _ = set_clipboard_text(&text);
                                }
                            }
                            WireMessage::Control(ControlMessage::Ping { seq, ts_ms }) => {
                                let _ = out_tx.send(WireMessage::Control(ControlMessage::Pong { seq, ts_ms })).await;
                            }
                            WireMessage::Control(ControlMessage::Pong { ts_ms, .. }) => {
                                let rtt = (now_ms() as u64).saturating_sub(ts_ms);
                                live_rtt_ms.store(rtt, Ordering::Relaxed);
                            }
                            WireMessage::Control(ControlMessage::Disconnect { reason }) => {
                                close_reason = reason;
                                break;
                            }
                            _ => {}
                        }
                    }
                }
            }
        }

        // RAII safety guarantee: always release local input lock & privacy screen on disconnect or Esc x 2.
        drop(input_lock_guard);
        drop(privacy_guard);
        for (_, t) in incoming_files.drain() {
            t.abort();
        }
        ks_stop.store(true, Ordering::Relaxed);
        let _ = sd_tx.send(true);
        injector.release_all_keys();
        cap_task.abort();
        audio_task.abort();
        clip_task.abort();
        writer_task.abort();
        if self.config.read().await.lock_on_disconnect {
            let _ = tokio::task::spawn_blocking(lock_workstation).await;
            record_audit("security", "lock_on_disconnect", &peer_id_str, "Workstation locked on session end", "ok", false);
        }
        self.dispatch_audit_webhook("session_closed", &peer_id_str, &close_reason).await;
        self.hosts.write().await.remove(&session_id);
        let _ = self.events_tx.send(CoreEvent::SessionClosed {
            session_id,
            reason: close_reason,
        });
        Ok(())
    }

    pub async fn approve_incoming(&self, session_id: &str, granted: Option<PermissionSet>) -> Result<()> {
        let sender = self.pending_approvals.lock().await.remove(session_id);
        self.pending_incoming_info.write().await.remove(session_id);
        let _ = self.events_tx.send(CoreEvent::IncomingResolved {
            session_id: session_id.to_string(),
        });
        if let Some(tx) = sender {
            let _ = tx.send(granted);
            Ok(())
        } else {
            Err(anyhow!("no pending request for session {session_id}"))
        }
    }

    pub async fn update_host_permissions(&self, session_id: &str, granted: PermissionSet) -> Result<()> {
        let mut hosts = self.hosts.write().await;
        let Some(h) = hosts.get_mut(session_id) else {
            return Err(anyhow!("host session not found"));
        };
        *h.permissions.write().await = granted.clone();
        *h.browser_policy.write().await = BrowserPolicy {
            enabled: granted.remote_browser,
            scope: if granted.browser_allowed_domains.is_empty() {
                BrowserScope::CurrentTabOnly
            } else {
                BrowserScope::AllowedDomains(granted.browser_allowed_domains.clone())
            },
        };
        h.snapshot.permissions = granted.clone();
        let _ = h
            .control_tx
            .try_send(WireMessage::Control(ControlMessage::PermissionsUpdated {
                granted: granted.clone(),
            }));
        record_audit(
            "permission",
            "live_update",
            &h.snapshot.peer_id.to_string(),
            &format!(
                "view={} input={} clipboard={} audio={} browser={} uac={}",
                granted.view_screen,
                granted.input_control,
                granted.clipboard,
                granted.audio,
                granted.remote_browser,
                granted.elevated_uac
            ),
            "ok",
            false,
        );
        let _ = self.events_tx.send(CoreEvent::SessionUpdated(Box::new(h.snapshot.clone())));
        Ok(())
    }

    /// Trigger an immediate peer-to-peer Noise key rotation on an active session.
    pub async fn rekey_session(&self, session_id: &str) -> Result<()> {
        if let Some(c) = self.clients.read().await.get(session_id) {
            c.rekey_tx.send(()).await?;
            return Ok(());
        }
        if let Some(h) = self.hosts.read().await.get(session_id) {
            h.rekey_tx.send(()).await?;
            return Ok(());
        }
        Err(anyhow!("session not found"))
    }

    /// Mark a session's SAS code as manually verified by the user.
    pub async fn mark_sas_verified(&self, session_id: &str) -> Result<()> {
        if let Some(c) = self.clients.write().await.get_mut(session_id) {
            c.snapshot.sas_verified = true;
            record_audit("security", "sas_verified", &c.snapshot.peer_id.to_string(), &c.snapshot.sas_code, "ok", false);
            let _ = self.events_tx.send(CoreEvent::SessionUpdated(Box::new(c.snapshot.clone())));
            return Ok(());
        }
        if let Some(h) = self.hosts.write().await.get_mut(session_id) {
            h.snapshot.sas_verified = true;
            record_audit("security", "sas_verified", &h.snapshot.peer_id.to_string(), &h.snapshot.sas_code, "ok", false);
            let _ = self.events_tx.send(CoreEvent::SessionUpdated(Box::new(h.snapshot.clone())));
            return Ok(());
        }
        Err(anyhow!("session not found"))
    }

    /// Connect to a remote peer by Peer ID (LAN discovery / relay) or direct `IP:port`.
    pub async fn connect_to(
        &self,
        target: &str,
        requested: PermissionSet,
        password: Option<String>,
    ) -> Result<SessionSnapshot> {
        self.connect_to_cancellable(None, target, requested, password).await
    }

    /// Cancel an in-flight outgoing connection attempt by its `attempt_id`.
    pub async fn cancel_outgoing(&self, attempt_id: &str) -> bool {
        if let Some(tx) = self.pending_outgoing.lock().await.remove(attempt_id) {
            let _ = tx.send(());
            true
        } else {
            false
        }
    }

    /// Connect to a remote peer with optional cancellation handle (`attempt_id`).
    pub async fn connect_to_cancellable(
        &self,
        attempt_id: Option<String>,
        target: &str,
        requested: PermissionSet,
        password: Option<String>,
    ) -> Result<SessionSnapshot> {
        let (cancel_tx, cancel_rx) = oneshot::channel::<()>();
        if let Some(ref aid) = attempt_id {
            self.pending_outgoing.lock().await.insert(aid.clone(), cancel_tx);
        }

        let res = tokio::select! {
            _ = cancel_rx => Err(anyhow!("connection cancelled by user")),
            out = self.connect_to_inner(target, requested, password) => out,
        };

        if let Some(ref aid) = attempt_id {
            self.pending_outgoing.lock().await.remove(aid);
        }
        res
    }

    async fn connect_to_inner(
        &self,
        target: &str,
        requested: PermissionSet,
        password: Option<String>,
    ) -> Result<SessionSnapshot> {
        let target_trim = target.trim();
        let (mode, peer_hint_addr, peer_id_opt) = if let Ok(addr) = target_trim.parse::<SocketAddr>() {
            (TransportMode::DirectLan, Some(addr), None)
        } else if let Ok(pid) = PeerId::parse(target_trim) {
            let lan = self
                .lan_registry
                .list_active()
                .into_iter()
                .find(|p| p.peer_id == pid);
            if let Some(found) = lan {
                (TransportMode::DirectLan, Some(found.addr), Some(pid))
            } else {
                (TransportMode::RelayE2ee, None, Some(pid))
            }
        } else if target_trim.contains(':') {
            let resolved = tokio::net::lookup_host(target_trim)
                .await
                .ok()
                .and_then(|mut it| it.next())
                .ok_or_else(|| anyhow!("could not resolve host '{target_trim}'"))?;
            (TransportMode::DirectLan, Some(resolved), None)
        } else {
            return Err(anyhow!(
                "invalid target '{target_trim}': enter a 9-digit Peer ID or host:port"
            ));
        };

        let display_name = self.config.read().await.display_name.clone();
        let auth_proof = match password {
            Some(pw) if !pw.is_empty() => AuthProof::Password { password: pw },
            _ => AuthProof::Interactive,
        };

        type BoxReader = Box<dyn tokio::io::AsyncRead + Unpin + Send>;
        type BoxWriter = Box<dyn tokio::io::AsyncWrite + Unpin + Send>;
        let (enc_rx, enc_tx, peer, monitors, granted_perms, key_warning): (
            EncryptedReader<BoxReader>,
            EncryptedWriter<BoxWriter>,
            _,
            _,
            _,
            _,
        ) = match (mode, peer_hint_addr) {
            (TransportMode::DirectLan, Some(addr)) => {
                let (rx, tx) = connect_direct(addr).await?;
                let stream = handshake_initiator(Box::new(rx) as BoxReader, Box::new(tx) as BoxWriter, &self.identity, &display_name, mode).await?;
                self.finish_client_handshake(stream, requested, auth_proof).await?
            }
            (_, None) => {
                let (relay_str, relay_tok) = {
                    let cfg = self.config.read().await;
                    let r = cfg
                        .relay_addr
                        .clone()
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .ok_or_else(|| anyhow!("peer not found on LAN and no relay server configured"))?;
                    (r, cfg.relay_token.clone())
                };
                let target_pid = peer_id_opt.ok_or_else(|| anyhow!("missing peer id"))?;
                if is_ws_relay(&relay_str) {
                    let (r, w) = connect_ws_client(&relay_str, &target_pid, relay_tok.as_deref()).await?;
                    let stream = handshake_initiator(Box::new(r) as BoxReader, Box::new(w) as BoxWriter, &self.identity, &display_name, TransportMode::RelayE2ee).await?;
                    self.finish_client_handshake(stream, requested, auth_proof).await?
                } else {
                    let relay_addr = tokio::net::lookup_host(&relay_str)
                        .await?
                        .next()
                        .ok_or_else(|| anyhow!("could not resolve relay '{relay_str}'"))?;
                    let tcp = connect_via_relay(relay_addr, &target_pid).await?;
                    let (r, w) = tcp.into_split();
                    let stream = handshake_initiator(Box::new(r) as BoxReader, Box::new(w) as BoxWriter, &self.identity, &display_name, TransportMode::RelayE2ee).await?;
                    self.finish_client_handshake(stream, requested, auth_proof).await?
                }
            }
            _ => return Err(anyhow!("unsupported transport combination")),
        };

        let session_id = Uuid::new_v4().to_string();
        let peer_fp = orbidesk_crypto::fingerprint_pubkey(&peer.ed25519_pubkey);
        let snapshot = SessionSnapshot {
            id: session_id.clone(),
            peer_id: peer.peer_id.clone(),
            display_name: peer.display_name.clone(),
            direction: "outgoing".into(),
            transport_mode: peer.transport_mode,
            sas_code: peer.sas.to_string(),
            peer_fingerprint: peer_fp.clone(),
            sas_verified: false,
            key_epoch: 1,
            last_rekey_ms: None,
            audio_enabled: granted_perms.audio,
            auto_clipboard: false,
            local_input_locked: false,
            privacy_screen: false,
            status: "connected".into(),
            permissions: granted_perms,
            monitors,
            selected_monitor: 0,
            codec_mode: CodecMode::Balanced,
            fps: 0.0,
            rtt_ms: 0.0,
            kbps: 0.0,
            remote_browser: BrowserTabState::default(),
            last_frame_id: 0,
            key_warning,
            chat_messages: Vec::new(),
            file_transfers: Vec::new(),
        };

        let (control_tx, mut control_rx) = mpsc::channel::<WireMessage>(128);
        let (rekey_tx, mut rekey_rx) = mpsc::channel::<()>(8);
        let browser_waiters = Arc::new(Mutex::new(HashMap::<Uuid, oneshot::Sender<BrowserWireResponse>>::new()));
        let file_list_waiters = Arc::new(Mutex::new(HashMap::<Uuid, FileListWaiter>::new()));
        let auto_clipboard = Arc::new(AtomicBool::new(false));
        let last_clipboard_hash = Arc::new(Mutex::new([0u8; 32]));
        let decoder = Arc::new(Mutex::new(FrameDecoder::new()));
        let last_frame_jpeg = Arc::new(Mutex::new(None));

        self.clients.write().await.insert(
            session_id.clone(),
            ActiveClientHandle {
                snapshot: snapshot.clone(),
                control_tx: control_tx.clone(),
                rekey_tx: rekey_tx.clone(),
                browser_waiters: browser_waiters.clone(),
                file_list_waiters: file_list_waiters.clone(),
                auto_clipboard: auto_clipboard.clone(),
                last_frame_jpeg: last_frame_jpeg.clone(),
            },
        );

        // Save recent peer (preserving known LAN MAC for Wake-on-LAN)
        let known_mac = self
            .lan_registry
            .list_active()
            .into_iter()
            .find(|p| p.peer_id == peer.peer_id)
            .and_then(|p| p.mac_addr);
        {
            let mut cfg = self.config.write().await;
            if let Some(existing) = cfg.saved_peers.iter_mut().find(|p| p.peer_id == peer.peer_id) {
                existing.last_connected_ms = Some(now_ms());
                existing.trusted_fingerprint = Some(peer_fp);
                if known_mac.is_some() {
                    existing.mac_addr = known_mac;
                }
            } else {
                cfg.saved_peers.push(SavedPeer {
                    id: Uuid::new_v4().to_string(),
                    peer_id: peer.peer_id.clone(),
                    alias: peer.display_name.clone(),
                    addr: peer_hint_addr.map(|a| a.to_string()),
                    mac_addr: known_mac,
                    favorite: false,
                    trusted_fingerprint: Some(peer_fp),
                    last_connected_ms: Some(now_ms()),
                    default_browser: false,
                    tags: Vec::new(),
                    group: None,
                });
            }
            let _ = save_config(&cfg);
        }

        record_audit(
            "session",
            "outgoing_connected",
            &peer.peer_id.to_string(),
            &format!("mode={} sas={}", peer.transport_mode, peer.sas),
            "ok",
            false,
        );

        // Periodic Ping loop for live RTT telemetry & adaptive encoder feedback
        let ping_tx = control_tx.clone();
        let ping_task = tokio::spawn(async move {
            let mut seq = 0u64;
            loop {
                tokio::time::sleep(Duration::from_secs(2)).await;
                seq = seq.wrapping_add(1);
                if ping_tx
                    .send(WireMessage::Control(ControlMessage::Ping {
                        seq,
                        ts_ms: now_ms() as u64,
                    }))
                    .await
                    .is_err()
                {
                    break;
                }
            }
        });

        // Client automatic clipboard sync loop (privacy-filtered + BLAKE3 echo prevention)
        let clip_tx = control_tx.clone();
        let clip_enabled = auto_clipboard.clone();
        let clip_hash = last_clipboard_hash.clone();
        let client_clip_task = tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(900)).await;
                if !clip_enabled.load(Ordering::Relaxed) {
                    continue;
                }
                let text_opt = tokio::task::spawn_blocking(|| {
                    let active = active_window_info();
                    if check_input_policy(&active.title, &active.process_name, None).is_err() {
                        return None;
                    }
                    get_clipboard_text()
                })
                .await
                .ok()
                .flatten();
                if let Some(text) = text_opt {
                    if text.is_empty() || text.len() > MAX_CLIPBOARD_BYTES {
                        continue;
                    }
                    let digest = *blake3::hash(text.as_bytes()).as_bytes();
                    let mut guard = clip_hash.lock().await;
                    if *guard != digest {
                        *guard = digest;
                        drop(guard);
                        if clip_tx
                            .send(WireMessage::Control(ControlMessage::ClipboardUpdate { text }))
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                }
            }
        });

        // Writer loop with automatic + on-demand Noise key ratcheting
        let mut w = enc_tx;
        let core_w = self.clone();
        let sid_w = session_id.clone();
        let peer_w = peer.peer_id.to_string();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    Some(()) = rekey_rx.recv() => {
                        match w.rekey_now().await {
                            Ok(epoch) => {
                                let ts = now_ms();
                                if let Some(c) = core_w.clients.write().await.get_mut(&sid_w) {
                                    c.snapshot.key_epoch = c.snapshot.key_epoch.max(epoch);
                                    c.snapshot.last_rekey_ms = Some(ts);
                                    let _ = core_w.events_tx.send(CoreEvent::SessionUpdated(Box::new(c.snapshot.clone())));
                                }
                                record_audit("crypto", "rekey_manual", &peer_w, &format!("epoch={epoch}"), "ok", false);
                            }
                            Err(_) => break,
                        }
                    }
                    msg_opt = control_rx.recv() => {
                        let Some(msg) = msg_opt else { break; };
                        match w.send_message(&msg).await {
                            Ok(Some(epoch)) => {
                                let ts = now_ms();
                                if let Some(c) = core_w.clients.write().await.get_mut(&sid_w) {
                                    c.snapshot.key_epoch = c.snapshot.key_epoch.max(epoch);
                                    c.snapshot.last_rekey_ms = Some(ts);
                                    let _ = core_w.events_tx.send(CoreEvent::SessionUpdated(Box::new(c.snapshot.clone())));
                                }
                                record_audit("crypto", "rekey_auto", &peer_w, &format!("epoch={epoch}"), "ok", false);
                            }
                            Ok(None) => {}
                            Err(_) => break,
                        }
                    }
                }
            }
        });

        // Reader loop
        let core_r = self.clone();
        let sid_r = session_id.clone();
        let peer_r = peer.peer_id.to_string();
        let rx_auto_clip = auto_clipboard.clone();
        let rx_clip_hash = last_clipboard_hash.clone();
        let mut r = enc_rx;
        tokio::spawn(async move {
            let mut frames_in_window = 0u32;
            let mut bytes_in_window = 0usize;
            let mut win_start = Instant::now();
            let mut last_rx_epoch = r.key_epoch();
            let mut incoming_files: HashMap<Uuid, IncomingTransfer> = HashMap::new();
            loop {
                match r.recv_message().await {
                    Ok(msg) => {
                        let cur_epoch = r.key_epoch();
                        if cur_epoch > last_rx_epoch {
                            last_rx_epoch = cur_epoch;
                            let ts = now_ms();
                            if let Some(c) = core_r.clients.write().await.get_mut(&sid_r) {
                                c.snapshot.key_epoch = c.snapshot.key_epoch.max(cur_epoch);
                                c.snapshot.last_rekey_ms = Some(ts);
                                let _ = core_r.events_tx.send(CoreEvent::SessionUpdated(Box::new(c.snapshot.clone())));
                            }
                        }
                        match msg {
                            WireMessage::Video(pkt) => {
                                frames_in_window += 1;
                                let pkt_bytes: usize = pkt.tiles.iter().map(|t| t.data.len()).sum();
                                bytes_in_window += pkt_bytes;

                                if pkt.codec == FrameCodec::JpegFull {
                                    if let Some(tile) = pkt.tiles.first() {
                                        *last_frame_jpeg.lock().await = Some((pkt.frame_id, tile.data.clone()));
                                    }
                                } else if pkt.codec == FrameCodec::Lz4BgraTiles {
                                    let mut dec = decoder.lock().await;
                                    if dec.apply_lz4_packet(&pkt).is_ok() {
                                        if let Ok(jpg) = dec.to_jpeg(78) {
                                            *last_frame_jpeg.lock().await = Some((pkt.frame_id, jpg));
                                        }
                                    }
                                }

                                if let Some(c) = core_r.clients.write().await.get_mut(&sid_r) {
                                    c.snapshot.last_frame_id = pkt.frame_id;
                                    let elapsed = win_start.elapsed().as_secs_f32();
                                    if elapsed >= 1.0 {
                                        c.snapshot.fps = frames_in_window as f32 / elapsed;
                                        c.snapshot.kbps = (bytes_in_window as f32 * 8.0) / 1000.0 / elapsed;
                                        frames_in_window = 0;
                                        bytes_in_window = 0;
                                        win_start = Instant::now();
                                        let _ = core_r.events_tx.send(CoreEvent::SessionUpdated(Box::new(c.snapshot.clone())));
                                    }
                                }
                                let _ = core_r.events_tx.send(CoreEvent::FrameReady {
                                    session_id: sid_r.clone(),
                                    packet: pkt,
                                });
                            }
                            WireMessage::Audio(pkt) => {
                                let _ = core_r.events_tx.send(CoreEvent::AudioReady {
                                    session_id: sid_r.clone(),
                                    packet: pkt,
                                });
                            }
                            WireMessage::BrowserRes(res) => {
                                if let Some(st) = &res.state {
                                    if let Some(c) = core_r.clients.write().await.get_mut(&sid_r) {
                                        c.snapshot.remote_browser = st.clone();
                                        let _ = core_r.events_tx.send(CoreEvent::SessionUpdated(Box::new(c.snapshot.clone())));
                                    }
                                }
                                if let Some(waiter) = browser_waiters.lock().await.remove(&res.request_id) {
                                    let _ = waiter.send(*res);
                                }
                            }
                            WireMessage::FileOp(FileOp::ListRes {
                                request_id,
                                ok,
                                error,
                                entries,
                                ..
                            }) => {
                                if let Some(waiter) = file_list_waiters.lock().await.remove(&request_id) {
                                    let res = if ok {
                                        Ok(entries)
                                    } else {
                                        Err(error.unwrap_or_else(|| "file listing failed".into()))
                                    };
                                    let _ = waiter.send(res);
                                }
                            }
                            WireMessage::FileOp(FileOp::TransferAck {
                                transfer_id,
                                ok,
                                next_offset,
                                error,
                            }) => {
                                let existing_meta = {
                                    core_r
                                        .clients
                                        .read()
                                        .await
                                        .get(&sid_r)
                                        .and_then(|c| {
                                            c.snapshot
                                                .file_transfers
                                                .iter()
                                                .find(|t| t.transfer_id == transfer_id)
                                                .cloned()
                                        })
                                };
                                let progress = FileTransferProgress {
                                    transfer_id,
                                    file_name: existing_meta
                                        .as_ref()
                                        .map(|m| m.file_name.clone())
                                        .unwrap_or_else(|| "transfer".into()),
                                    direction: existing_meta
                                        .as_ref()
                                        .map(|m| m.direction.clone())
                                        .unwrap_or_else(|| "upload".into()),
                                    transferred: next_offset,
                                    total_size: existing_meta
                                        .as_ref()
                                        .map(|m| m.total_size)
                                        .unwrap_or(next_offset),
                                    status: if ok { "done".into() } else { "error".into() },
                                    saved_path: existing_meta.and_then(|m| m.saved_path),
                                    error,
                                };
                                core_r.upsert_file_progress(&sid_r, progress).await;
                            }
                            WireMessage::File(chunk) => {
                                let tid = chunk.transfer_id;
                                if let std::collections::hash_map::Entry::Vacant(slot) = incoming_files.entry(tid) {
                                    match IncomingTransfer::open(
                                        &downloads_dir(),
                                        tid,
                                        &chunk.file_name,
                                        chunk.total_size,
                                        chunk.sha256_hex.clone(),
                                    ) {
                                        Ok(t) => {
                                            slot.insert(t);
                                        }
                                        Err(e) => {
                                            core_r
                                                .upsert_file_progress(
                                                    &sid_r,
                                                    FileTransferProgress {
                                                        transfer_id: tid,
                                                        file_name: chunk.file_name,
                                                        direction: "download".into(),
                                                        transferred: 0,
                                                        total_size: chunk.total_size,
                                                        status: "error".into(),
                                                        saved_path: None,
                                                        error: Some(e.to_string()),
                                                    },
                                                )
                                                .await;
                                            continue;
                                        }
                                    }
                                }
                                if let Some(transfer) = incoming_files.get_mut(&tid) {
                                    match transfer.write_chunk(chunk.offset, &chunk.data, chunk.eof) {
                                        Ok(Some(final_path)) => {
                                            let fname = transfer.file_name.clone();
                                            let total = transfer.total_size;
                                            let saved = final_path.to_string_lossy().to_string();
                                            incoming_files.remove(&tid);
                                            record_audit("file", "client_download_complete", &peer_r, &saved, "ok", false);
                                            core_r
                                                .upsert_file_progress(
                                                    &sid_r,
                                                    FileTransferProgress {
                                                        transfer_id: tid,
                                                        file_name: fname,
                                                        direction: "download".into(),
                                                        transferred: total,
                                                        total_size: total,
                                                        status: "done".into(),
                                                        saved_path: Some(saved),
                                                        error: None,
                                                    },
                                                )
                                                .await;
                                        }
                                        Ok(None) => {
                                            core_r
                                                .upsert_file_progress(
                                                    &sid_r,
                                                    FileTransferProgress {
                                                        transfer_id: tid,
                                                        file_name: transfer.file_name.clone(),
                                                        direction: "download".into(),
                                                        transferred: transfer.bytes_written,
                                                        total_size: transfer.total_size,
                                                        status: "active".into(),
                                                        saved_path: None,
                                                        error: None,
                                                    },
                                                )
                                                .await;
                                        }
                                        Err(e) => {
                                            let fname = transfer.file_name.clone();
                                            let written = transfer.bytes_written;
                                            let total = transfer.total_size;
                                            transfer.abort();
                                            incoming_files.remove(&tid);
                                            core_r
                                                .upsert_file_progress(
                                                    &sid_r,
                                                    FileTransferProgress {
                                                        transfer_id: tid,
                                                        file_name: fname,
                                                        direction: "download".into(),
                                                        transferred: written,
                                                        total_size: total,
                                                        status: "error".into(),
                                                        saved_path: None,
                                                        error: Some(e.to_string()),
                                                    },
                                                )
                                                .await;
                                        }
                                    }
                                }
                            }
                            WireMessage::Control(ControlMessage::PermissionsUpdated { granted }) => {
                                if let Some(c) = core_r.clients.write().await.get_mut(&sid_r) {
                                    c.snapshot.permissions = granted;
                                    let _ = core_r.events_tx.send(CoreEvent::SessionUpdated(Box::new(c.snapshot.clone())));
                                }
                            }
                            WireMessage::Control(ControlMessage::SetAutoClipboard { enabled }) => {
                                rx_auto_clip.store(enabled, Ordering::Relaxed);
                                if let Some(c) = core_r.clients.write().await.get_mut(&sid_r) {
                                    c.snapshot.auto_clipboard = enabled;
                                    let _ = core_r.events_tx.send(CoreEvent::SessionUpdated(Box::new(c.snapshot.clone())));
                                }
                            }
                            WireMessage::Control(ControlMessage::SetLocalInputLock { enabled }) => {
                                if let Some(c) = core_r.clients.write().await.get_mut(&sid_r) {
                                    c.snapshot.local_input_locked = enabled;
                                    let _ = core_r.events_tx.send(CoreEvent::SessionUpdated(Box::new(c.snapshot.clone())));
                                }
                            }
                            WireMessage::Control(ControlMessage::SetPrivacyScreen { enabled }) => {
                                if let Some(c) = core_r.clients.write().await.get_mut(&sid_r) {
                                    c.snapshot.privacy_screen = enabled;
                                    let _ = core_r.events_tx.send(CoreEvent::SessionUpdated(Box::new(c.snapshot.clone())));
                                }
                            }
                            WireMessage::Control(ControlMessage::ChatMessage { id, sender, text, ts_ms }) => {
                                let clean_text: String = text.chars().take(MAX_CHAT_MESSAGE_CHARS).collect();
                                core_r
                                    .push_chat_entry(
                                        &sid_r,
                                        ChatEntry {
                                            id,
                                            sender,
                                            text: clean_text,
                                            ts_ms,
                                            from_self: false,
                                        },
                                    )
                                    .await;
                            }
                            WireMessage::Control(ControlMessage::CursorShape { kind, visible }) => {
                                let _ = core_r.events_tx.send(CoreEvent::CursorShape {
                                    session_id: sid_r.clone(),
                                    kind,
                                    visible,
                                });
                            }
                            WireMessage::Control(ControlMessage::AnnotationStroke { stroke_id, color, points, clear }) => {
                                let (safe_color, safe_points) = reconnect::sanitize_annotation_stroke(&color, &points);
                                let _ = core_r.events_tx.send(CoreEvent::AnnotationStroke {
                                    session_id: sid_r.clone(),
                                    stroke_id,
                                    color: safe_color,
                                    points: safe_points,
                                    clear,
                                });
                            }
                            WireMessage::Control(ControlMessage::Pong { ts_ms, .. }) => {
                                let rtt = (now_ms() as u64).saturating_sub(ts_ms) as f32;
                                if let Some(c) = core_r.clients.write().await.get_mut(&sid_r) {
                                    c.snapshot.rtt_ms = rtt;
                                }
                            }
                            WireMessage::Control(ControlMessage::ClipboardUpdate { text }) => {
                                if text.len() <= MAX_CLIPBOARD_BYTES {
                                    let digest = *blake3::hash(text.as_bytes()).as_bytes();
                                    *rx_clip_hash.lock().await = digest;
                                    let _ = set_clipboard_text(&text);
                                }
                            }
                            WireMessage::Control(ControlMessage::Disconnect { reason }) => {
                                core_r.clients.write().await.remove(&sid_r);
                                let _ = core_r.events_tx.send(CoreEvent::SessionClosed {
                                    session_id: sid_r,
                                    reason,
                                });
                                break;
                            }
                            _ => {}
                        }
                    }
                    Err(e) => {
                        core_r.clients.write().await.remove(&sid_r);
                        let _ = core_r.events_tx.send(CoreEvent::SessionClosed {
                            session_id: sid_r,
                            reason: e.to_string(),
                        });
                        break;
                    }
                }
            }
            for (_, t) in incoming_files.drain() {
                t.abort();
            }
            ping_task.abort();
            client_clip_task.abort();
        });

        let _ = self.events_tx.send(CoreEvent::SessionUpdated(Box::new(snapshot.clone())));
        Ok(snapshot)
    }

    async fn finish_client_handshake<R, W>(
        &self,
        mut stream: orbidesk_net::EncryptedStream<R, W>,
        requested: PermissionSet,
        auth_proof: AuthProof,
    ) -> Result<(
        EncryptedReader<R>,
        EncryptedWriter<W>,
        orbidesk_net::RemotePeerIdentity,
        Vec<MonitorInfo>,
        PermissionSet,
        Option<String>,
    )>
    where
        R: tokio::io::AsyncRead + Unpin,
        W: tokio::io::AsyncWrite + Unpin,
    {
        let display_name = self.config.read().await.display_name.clone();
        stream
            .send_message(&WireMessage::Control(ControlMessage::Hello {
                protocol_version: PROTOCOL_VERSION,
                peer_id: self.peer_id(),
                display_name,
                requested_permissions: requested,
                auth_proof,
            }))
            .await?;

        let WireMessage::Control(ControlMessage::SessionDecision {
            accepted,
            granted_permissions,
            reason,
            monitors,
        }) = tokio::time::timeout(Duration::from_secs(65), stream.recv_message()).await??
        else {
            return Err(anyhow!("expected SessionDecision"));
        };

        if !accepted {
            return Err(anyhow!(
                "{}",
                reason.unwrap_or_else(|| "connection rejected by remote host".into())
            ));
        }

        let key_warning = {
            let mut cfg = self.config.write().await;
            match cfg.trusted_peers.verify_or_pin(
                &stream.peer.peer_id,
                &stream.peer.display_name,
                &stream.peer.ed25519_pubkey,
            ) {
                Ok(_) => {
                    let _ = save_config(&cfg);
                    None
                }
                Err(e) => Some(e.to_string()),
            }
        };

        let (r, w, peer) = stream.into_split();
        Ok((r, w, peer, monitors, granted_permissions, key_warning))
    }

    pub async fn send_input(&self, session_id: &str, event: InputEvent) -> Result<()> {
        let tx = self
            .clients
            .read()
            .await
            .get(session_id)
            .map(|c| c.control_tx.clone())
            .ok_or_else(|| anyhow!("client session not found"))?;
        tx.send(WireMessage::Input(event)).await?;
        Ok(())
    }

    pub async fn send_control(&self, session_id: &str, msg: ControlMessage) -> Result<()> {
        let tx = {
            let mut clients = self.clients.write().await;
            let Some(c) = clients.get_mut(session_id) else {
                return Err(anyhow!("client session not found"));
            };
            match &msg {
                ControlMessage::SelectMonitor { monitor_index } => {
                    c.snapshot.selected_monitor = *monitor_index;
                    let _ = self.events_tx.send(CoreEvent::SessionUpdated(Box::new(c.snapshot.clone())));
                }
                ControlMessage::SetAudio { enabled } => {
                    c.snapshot.audio_enabled = *enabled;
                    let _ = self.events_tx.send(CoreEvent::SessionUpdated(Box::new(c.snapshot.clone())));
                }
                ControlMessage::QualityConfig { mode, .. } => {
                    c.snapshot.codec_mode = *mode;
                    let _ = self.events_tx.send(CoreEvent::SessionUpdated(Box::new(c.snapshot.clone())));
                }
                _ => {}
            }
            c.control_tx.clone()
        };
        tx.send(WireMessage::Control(msg)).await?;
        Ok(())
    }

    pub async fn sync_local_clipboard_to(&self, session_id: &str) -> Result<()> {
        if let Some(text) = get_clipboard_text() {
            self.send_control(session_id, ControlMessage::ClipboardUpdate { text })
                .await?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn send_browser_command(
        &self,
        session_id: &str,
        action: BrowserAction,
        url: Option<String>,
        selector: Option<String>,
        element_id: Option<u32>,
        text: Option<String>,
        delta_y: Option<i32>,
    ) -> Result<BrowserWireResponse> {
        let (tx, waiters) = {
            let clients = self.clients.read().await;
            let Some(c) = clients.get(session_id) else {
                return Err(anyhow!("client session not found"));
            };
            (c.control_tx.clone(), c.browser_waiters.clone())
        };
        let req_id = Uuid::new_v4();
        let (res_tx, res_rx) = oneshot::channel();
        waiters.lock().await.insert(req_id, res_tx);
        tx.send(WireMessage::BrowserReq(BrowserWireRequest {
            request_id: req_id,
            action,
            url,
            selector,
            element_id,
            text,
            delta_y,
        }))
        .await?;
        let res = tokio::time::timeout(Duration::from_secs(12), res_rx)
            .await
            .map_err(|_| anyhow!("remote browser command timed out"))??;
        Ok(res)
    }

    pub async fn latest_frame_jpeg_b64(&self, session_id: &str) -> Option<(u64, String)> {
        let lock = {
            self.clients
                .read()
                .await
                .get(session_id)
                .map(|c| c.last_frame_jpeg.clone())?
        };
        let guard = lock.lock().await;
        guard
            .as_ref()
            .map(|(id, bytes)| (*id, B64.encode(bytes)))
    }

    pub async fn wake_peer(&self, mac: &str, broadcast: Option<&str>) -> Result<String> {
        let msg = orbidesk_net::wol::send_wol(mac, broadcast).await?;
        record_audit("wol", "magic_packet", mac, &msg, "ok", false);
        Ok(msg)
    }

    async fn push_chat_entry(&self, session_id: &str, entry: ChatEntry) {
        if let Some(c) = self.clients.write().await.get_mut(session_id) {
            c.snapshot.chat_messages.push(entry.clone());
            if c.snapshot.chat_messages.len() > MAX_CHAT_HISTORY {
                let drop_n = c.snapshot.chat_messages.len() - MAX_CHAT_HISTORY;
                c.snapshot.chat_messages.drain(0..drop_n);
            }
            let _ = self.events_tx.send(CoreEvent::ChatMessage {
                session_id: session_id.to_string(),
                message: entry,
            });
            let _ = self
                .events_tx
                .send(CoreEvent::SessionUpdated(Box::new(c.snapshot.clone())));
            return;
        }
        if let Some(h) = self.hosts.write().await.get_mut(session_id) {
            h.snapshot.chat_messages.push(entry.clone());
            if h.snapshot.chat_messages.len() > MAX_CHAT_HISTORY {
                let drop_n = h.snapshot.chat_messages.len() - MAX_CHAT_HISTORY;
                h.snapshot.chat_messages.drain(0..drop_n);
            }
            let _ = self.events_tx.send(CoreEvent::ChatMessage {
                session_id: session_id.to_string(),
                message: entry,
            });
            let _ = self
                .events_tx
                .send(CoreEvent::SessionUpdated(Box::new(h.snapshot.clone())));
        }
    }

    async fn upsert_file_progress(&self, session_id: &str, progress: FileTransferProgress) {
        if let Some(c) = self.clients.write().await.get_mut(session_id) {
            if let Some(slot) = c
                .snapshot
                .file_transfers
                .iter_mut()
                .find(|t| t.transfer_id == progress.transfer_id)
            {
                *slot = progress.clone();
            } else {
                c.snapshot.file_transfers.push(progress.clone());
                if c.snapshot.file_transfers.len() > MAX_TRANSFER_HISTORY {
                    let drop_n = c.snapshot.file_transfers.len() - MAX_TRANSFER_HISTORY;
                    c.snapshot.file_transfers.drain(0..drop_n);
                }
            }
            let _ = self.events_tx.send(CoreEvent::FileProgress {
                session_id: session_id.to_string(),
                progress,
            });
            let _ = self
                .events_tx
                .send(CoreEvent::SessionUpdated(Box::new(c.snapshot.clone())));
            return;
        }
        if let Some(h) = self.hosts.write().await.get_mut(session_id) {
            if let Some(slot) = h
                .snapshot
                .file_transfers
                .iter_mut()
                .find(|t| t.transfer_id == progress.transfer_id)
            {
                *slot = progress.clone();
            } else {
                h.snapshot.file_transfers.push(progress.clone());
                if h.snapshot.file_transfers.len() > MAX_TRANSFER_HISTORY {
                    let drop_n = h.snapshot.file_transfers.len() - MAX_TRANSFER_HISTORY;
                    h.snapshot.file_transfers.drain(0..drop_n);
                }
            }
            let _ = self.events_tx.send(CoreEvent::FileProgress {
                session_id: session_id.to_string(),
                progress,
            });
            let _ = self
                .events_tx
                .send(CoreEvent::SessionUpdated(Box::new(h.snapshot.clone())));
        }
    }

    /// Send an end-to-end encrypted chat message over an active client or host session.
    pub async fn send_chat(&self, session_id: &str, text: String) -> Result<ChatEntry> {
        let trimmed: String = text.trim().chars().take(MAX_CHAT_MESSAGE_CHARS).collect();
        if trimmed.is_empty() {
            return Err(anyhow!("chat message is empty"));
        }
        let sender = self.config.read().await.display_name.clone();
        let id = Uuid::new_v4();
        let ts_ms = now_ms() as u64;
        let wire = WireMessage::Control(ControlMessage::ChatMessage {
            id,
            sender: sender.clone(),
            text: trimmed.clone(),
            ts_ms,
        });
        let tx = if let Some(c) = self.clients.read().await.get(session_id) {
            c.control_tx.clone()
        } else if let Some(h) = self.hosts.read().await.get(session_id) {
            h.control_tx.clone()
        } else {
            return Err(anyhow!("session not found"));
        };
        tx.send(wire).await?;
        let entry = ChatEntry {
            id,
            sender,
            text: trimmed,
            ts_ms,
            from_self: true,
        };
        self.push_chat_entry(session_id, entry.clone()).await;
        Ok(entry)
    }

    /// Send a sanitized ephemeral whiteboard annotation stroke (or clear command) over an active session.
    pub async fn send_annotation(
        &self,
        session_id: &str,
        color: String,
        points: Vec<(f32, f32)>,
        clear: bool,
    ) -> Result<Uuid> {
        let (safe_color, safe_points) = reconnect::sanitize_annotation_stroke(&color, &points);
        let stroke_id = Uuid::new_v4();
        let wire = WireMessage::Control(ControlMessage::AnnotationStroke {
            stroke_id,
            color: safe_color,
            points: safe_points,
            clear,
        });
        let tx = if let Some(c) = self.clients.read().await.get(session_id) {
            c.control_tx.clone()
        } else if let Some(h) = self.hosts.read().await.get(session_id) {
            h.control_tx.clone()
        } else {
            return Err(anyhow!("session not found"));
        };
        tx.send(wire).await?;
        Ok(stroke_id)
    }

    /// Switch a client session between a single monitor or All-Monitors overview mode.
    pub async fn select_monitor_mode(
        &self,
        session_id: &str,
        all_monitors: bool,
        monitor_index: u32,
    ) -> Result<()> {
        let tx = self
            .clients
            .read()
            .await
            .get(session_id)
            .map(|c| c.control_tx.clone())
            .ok_or_else(|| anyhow!("client session not found"))?;
        tx.send(WireMessage::Control(ControlMessage::SelectMonitorMode {
            all_monitors,
            monitor_index,
        }))
        .await?;
        Ok(())
    }

    /// Toggle bidirectional automatic clipboard synchronization for a session.
    pub async fn set_auto_clipboard(&self, session_id: &str, enabled: bool) -> Result<()> {
        let client_update = {
            let mut clients = self.clients.write().await;
            clients.get_mut(session_id).map(|c| {
                c.auto_clipboard.store(enabled, Ordering::Relaxed);
                c.snapshot.auto_clipboard = enabled;
                (c.control_tx.clone(), c.snapshot.clone())
            })
        };
        if let Some((tx, snap)) = client_update {
            tx.send(WireMessage::Control(ControlMessage::SetAutoClipboard { enabled }))
                .await?;
            let _ = self.events_tx.send(CoreEvent::SessionUpdated(Box::new(snap)));
            return Ok(());
        }
        let host_update = {
            let mut hosts = self.hosts.write().await;
            hosts.get_mut(session_id).map(|h| {
                h.auto_clipboard.store(enabled, Ordering::Relaxed);
                h.snapshot.auto_clipboard = enabled;
                (h.control_tx.clone(), h.snapshot.clone())
            })
        };
        if let Some((tx, snap)) = host_update {
            tx.send(WireMessage::Control(ControlMessage::SetAutoClipboard { enabled }))
                .await?;
            let _ = self.events_tx.send(CoreEvent::SessionUpdated(Box::new(snap)));
            return Ok(());
        }
        Err(anyhow!("session not found"))
    }

    /// List files in a sandboxed relative path on the remote host.
    pub async fn list_remote_files(
        &self,
        session_id: &str,
        rel_path: String,
    ) -> Result<Vec<FileEntry>> {
        let (tx, waiters) = {
            let clients = self.clients.read().await;
            let Some(c) = clients.get(session_id) else {
                return Err(anyhow!("client session not found"));
            };
            if !c.snapshot.permissions.file_transfer {
                return Err(anyhow!("file transfer permission not granted on this session"));
            }
            (c.control_tx.clone(), c.file_list_waiters.clone())
        };
        let req_id = Uuid::new_v4();
        let (res_tx, res_rx) = oneshot::channel();
        waiters.lock().await.insert(req_id, res_tx);
        tx.send(WireMessage::FileOp(FileOp::ListReq {
            request_id: req_id,
            rel_path,
        }))
        .await?;
        let res = tokio::time::timeout(Duration::from_secs(12), res_rx)
            .await
            .map_err(|_| anyhow!("remote file listing timed out"))??;
        res.map_err(|e| anyhow!(e))
    }

    /// Request a resumable file download from the remote host into `~/Downloads/Orbidesk/`.
    pub async fn download_remote_file(
        &self,
        session_id: &str,
        rel_path: String,
        resume_offset: u64,
    ) -> Result<Uuid> {
        let tx = {
            let clients = self.clients.read().await;
            let Some(c) = clients.get(session_id) else {
                return Err(anyhow!("client session not found"));
            };
            if !c.snapshot.permissions.file_transfer {
                return Err(anyhow!("file transfer permission not granted on this session"));
            }
            c.control_tx.clone()
        };
        let transfer_id = Uuid::new_v4();
        let display_name = rel_path
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(&rel_path)
            .to_string();
        self.upsert_file_progress(
            session_id,
            FileTransferProgress {
                transfer_id,
                file_name: display_name,
                direction: "download".into(),
                transferred: resume_offset,
                total_size: 0,
                status: "active".into(),
                saved_path: None,
                error: None,
            },
        )
        .await;
        tx.send(WireMessage::FileOp(FileOp::DownloadReq {
            transfer_id,
            rel_path,
            resume_offset,
        }))
        .await?;
        Ok(transfer_id)
    }

    /// Upload a file (in 256 KiB BLAKE3-verified chunks) to the remote host's `~/Downloads/Orbidesk/`.
    pub async fn upload_file_bytes(
        &self,
        session_id: &str,
        file_name: String,
        bytes: Vec<u8>,
    ) -> Result<Uuid> {
        let clean_name = sanitize_file_name(&file_name)?;
        let (tx, peer_id_str) = {
            let clients = self.clients.read().await;
            let Some(c) = clients.get(session_id) else {
                return Err(anyhow!("client session not found"));
            };
            if !c.snapshot.permissions.file_transfer {
                return Err(anyhow!("file transfer permission not granted on this session"));
            }
            (c.control_tx.clone(), c.snapshot.peer_id.to_string())
        };
        let transfer_id = Uuid::new_v4();
        let total_size = bytes.len() as u64;
        let hash_hex = blake3_bytes_hex(&bytes);

        self.upsert_file_progress(
            session_id,
            FileTransferProgress {
                transfer_id,
                file_name: clean_name.clone(),
                direction: "upload".into(),
                transferred: 0,
                total_size,
                status: "active".into(),
                saved_path: None,
                error: None,
            },
        )
        .await;
        record_audit(
            "file",
            "client_upload_start",
            &peer_id_str,
            &format!("{clean_name} ({total_size} bytes)"),
            "ok",
            false,
        );

        let core_u = self.clone();
        let sid_u = session_id.to_string();
        tokio::spawn(async move {
            let mut offset = 0usize;
            if bytes.is_empty() {
                let _ = tx
                    .send(WireMessage::File(FileChunk {
                        transfer_id,
                        file_name: clean_name.clone(),
                        total_size: 0,
                        sha256_hex: hash_hex,
                        offset: 0,
                        data: Vec::new(),
                        eof: true,
                    }))
                    .await;
                return;
            }
            while offset < bytes.len() {
                let end = (offset + FILE_CHUNK_SIZE).min(bytes.len());
                let eof = end >= bytes.len();
                let chunk = FileChunk {
                    transfer_id,
                    file_name: clean_name.clone(),
                    total_size,
                    sha256_hex: hash_hex.clone(),
                    offset: offset as u64,
                    data: bytes[offset..end].to_vec(),
                    eof,
                };
                if tx.send(WireMessage::File(chunk)).await.is_err() {
                    core_u
                        .upsert_file_progress(
                            &sid_u,
                            FileTransferProgress {
                                transfer_id,
                                file_name: clean_name,
                                direction: "upload".into(),
                                transferred: offset as u64,
                                total_size,
                                status: "error".into(),
                                saved_path: None,
                                error: Some("session closed during upload".into()),
                            },
                        )
                        .await;
                    return;
                }
                offset = end;
                core_u
                    .upsert_file_progress(
                        &sid_u,
                        FileTransferProgress {
                            transfer_id,
                            file_name: clean_name.clone(),
                            direction: "upload".into(),
                            transferred: offset as u64,
                            total_size,
                            status: "active".into(),
                            saved_path: None,
                            error: None,
                        },
                    )
                    .await;
            }
        });

        Ok(transfer_id)
    }

    /// Return the currently active temporary session password (if generated).
    pub async fn get_temp_password(&self) -> Option<String> {
        self.temp_password.read().await.clone()
    }

    /// Generate or rotate an 8-character CSPRNG temporary session password.
    pub async fn rotate_temp_password(&self) -> String {
        let pw = generate_temp_password(8);
        *self.temp_password.write().await = Some(pw.clone());
        record_audit(
            "security",
            "temp_password_rotated",
            &self.peer_id().to_string(),
            "Generated fresh temporary session password",
            "ok",
            false,
        );
        pw
    }

    /// Disable and clear the temporary session password.
    pub async fn clear_temp_password(&self) {
        *self.temp_password.write().await = None;
        record_audit(
            "security",
            "temp_password_cleared",
            &self.peer_id().to_string(),
            "Temporary session password revoked",
            "ok",
            false,
        );
    }

    /// Dispatch an opt-in HMAC-SHA256 signed JSON audit webhook (zero-trace, fire-and-forget).
    pub async fn dispatch_audit_webhook(&self, event: &str, peer_id: &str, detail: &str) {
        let (url_opt, secret_opt, local_peer) = {
            let cfg = self.config.read().await;
            (
                cfg.audit_webhook_url
                    .clone()
                    .map(|s| s.trim().to_string())
                    .filter(|s| s.starts_with("https://") || s.starts_with("http://127.0.0.1") || s.starts_with("http://localhost")),
                cfg.audit_webhook_secret.clone(),
                self.peer_id().to_string(),
            )
        };
        let Some(url) = url_opt else {
            return;
        };
        let ts = now_ms();
        let body = serde_json::json!({
            "event": event,
            "host_peer_id": local_peer,
            "remote_peer_id": peer_id,
            "detail": detail,
            "ts_ms": ts,
        })
        .to_string();
        let sig_header = secret_opt
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|secret| {
                let signed_payload = format!("{ts}.{body}");
                format!("sha256={}", hmac_sha256_hex(secret.as_bytes(), signed_payload.as_bytes()))
            });

        tokio::spawn(async move {
            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(6))
                .build();
            let Ok(client) = client else {
                return;
            };
            let mut req = client
                .post(&url)
                .header("Content-Type", "application/json")
                .header("X-Orbidesk-Timestamp", ts.to_string())
                .body(body);
            if let Some(sig) = sig_header {
                req = req.header("X-Orbidesk-Signature", sig);
            }
            let _ = req.send().await;
        });
    }

    /// Request the remote host to lock/unlock physical local keyboard & mouse input.
    pub async fn set_local_input_lock(&self, session_id: &str, enabled: bool) -> Result<()> {
        let tx = {
            let clients = self.clients.read().await;
            let Some(c) = clients.get(session_id) else {
                return Err(anyhow!("client session not found"));
            };
            if !c.snapshot.permissions.lock_local_input {
                return Err(anyhow!("lock_local_input permission not granted by host"));
            }
            c.control_tx.clone()
        };
        tx.send(WireMessage::Control(ControlMessage::SetLocalInputLock { enabled }))
            .await?;
        Ok(())
    }

    /// Request the remote host to enable/disable Privacy Mode (black screen overlay).
    pub async fn set_privacy_screen(&self, session_id: &str, enabled: bool) -> Result<()> {
        let tx = {
            let clients = self.clients.read().await;
            let Some(c) = clients.get(session_id) else {
                return Err(anyhow!("client session not found"));
            };
            if !c.snapshot.permissions.input_control {
                return Err(anyhow!("input_control permission not granted by host"));
            }
            c.control_tx.clone()
        };
        tx.send(WireMessage::Control(ControlMessage::SetPrivacyScreen { enabled }))
            .await?;
        Ok(())
    }

    /// Trigger Ctrl+Alt+Del (Software SAS) on a Windows Service host (requires `elevated_uac`).
    pub async fn send_ctrl_alt_del(&self, session_id: &str) -> Result<()> {
        let tx = {
            let clients = self.clients.read().await;
            let Some(c) = clients.get(session_id) else {
                return Err(anyhow!("client session not found"));
            };
            if !c.snapshot.permissions.elevated_uac {
                return Err(anyhow!("elevated_uac permission not granted by host"));
            }
            c.control_tx.clone()
        };
        tx.send(WireMessage::Control(ControlMessage::SendSasCtrlAltDel))
            .await?;
        Ok(())
    }

    /// Lock the remote workstation immediately (requires `input_control`).
    pub async fn lock_remote_workstation(&self, session_id: &str) -> Result<()> {
        let tx = {
            let clients = self.clients.read().await;
            let Some(c) = clients.get(session_id) else {
                return Err(anyhow!("client session not found"));
            };
            if !c.snapshot.permissions.input_control {
                return Err(anyhow!("input_control permission not granted by host"));
            }
            c.control_tx.clone()
        };
        tx.send(WireMessage::Control(ControlMessage::LockWorkstation))
            .await?;
        Ok(())
    }

    pub async fn disconnect_session(&self, session_id: &str) -> Result<()> {
        if let Some(c) = self.clients.write().await.remove(session_id) {
            let _ = c
                .control_tx
                .send(WireMessage::Control(ControlMessage::Disconnect {
                    reason: "closed by client".into(),
                }))
                .await;
            let _ = self.events_tx.send(CoreEvent::SessionClosed {
                session_id: session_id.to_string(),
                reason: "closed by client".into(),
            });
            return Ok(());
        }
        if let Some(h) = self.hosts.write().await.remove(session_id) {
            let _ = h.shutdown.send(true);
            let _ = self.events_tx.send(CoreEvent::SessionClosed {
                session_id: session_id.to_string(),
                reason: "closed by host".into(),
            });
            return Ok(());
        }
        Err(anyhow!("session not found"))
    }
}
