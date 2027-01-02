#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use std::fmt;
use thiserror::Error;
use uuid::Uuid;

/// Current wire protocol version.
pub const PROTOCOL_VERSION: u16 = 1;

/// Hard anti-OOM upper bound for any single framed protocol message (16 MiB).
pub const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;

/// Maximum clipboard text payload accepted over the wire (1 MiB).
pub const MAX_CLIPBOARD_BYTES: usize = 1024 * 1024;

/// Maximum single file transfer chunk size (256 KiB).
pub const MAX_FILE_CHUNK_BYTES: usize = 256 * 1024;

#[derive(Debug, Error)]
pub enum ProtoError {
    #[error("frame length {0} exceeds maximum allowed {MAX_FRAME_BYTES} bytes")]
    FrameTooLarge(usize),
    #[error("incomplete frame header")]
    IncompleteHeader,
    #[error("incomplete frame payload: expected {expected} bytes, got {actual}")]
    IncompletePayload { expected: usize, actual: usize },
    #[error("invalid peer id: {0}")]
    InvalidPeerId(String),
    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),
    #[error("unsupported protocol version: {0} (expected {PROTOCOL_VERSION})")]
    UnsupportedVersion(u16),
}

/// 9-digit Peer ID deterministically derived from `BLAKE3(ed25519_pubkey)`.
/// Formatted as `"XXX XXX XXX"`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PeerId(String);

impl PeerId {
    /// Derive a 9-digit Peer ID deterministically from an Ed25519 public key.
    pub fn from_pubkey(pubkey: &[u8]) -> Self {
        let hash = blake3::hash(pubkey);
        let bytes = hash.as_bytes();
        let raw = u64::from_be_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ]);
        // Map into [100_000_000, 999_999_999] so it always reads naturally as 9 digits without leading zero ambiguity.
        let num = 100_000_000 + (raw % 900_000_000);
        Self::format_num(num)
    }

    fn format_num(num: u64) -> Self {
        let s = format!("{num:09}");
        Self(format!("{} {} {}", &s[0..3], &s[3..6], &s[6..9]))
    }

    /// Parse and normalize a user-supplied Peer ID (strips spaces/dashes).
    pub fn parse(input: &str) -> Result<Self, ProtoError> {
        let digits: String = input.chars().filter(|c| c.is_ascii_digit()).collect();
        if digits.len() != 9 {
            return Err(ProtoError::InvalidPeerId(input.to_string()));
        }
        Ok(Self(format!(
            "{} {} {}",
            &digits[0..3],
            &digits[3..6],
            &digits[6..9]
        )))
    }

    /// Compact 9-digit string without spaces.
    pub fn compact(&self) -> String {
        self.0.chars().filter(|c| c.is_ascii_digit()).collect()
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PeerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Logical channel identifiers carried over QUIC or multiplexed transports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum StreamKind {
    Control = 0,
    Video = 1,
    Input = 2,
    Browser = 3,
    File = 4,
    Audio = 5,
}

impl StreamKind {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Control),
            1 => Some(Self::Video),
            2 => Some(Self::Input),
            3 => Some(Self::Browser),
            4 => Some(Self::File),
            5 => Some(Self::Audio),
            _ => None,
        }
    }
}

/// Granular per-session permissions. Default-deny for sensitive capabilities.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionSet {
    pub view_screen: bool,
    pub input_control: bool,
    pub clipboard: bool,
    pub file_transfer: bool,
    /// Remote system audio streaming (destination PC loopback).
    #[serde(default)]
    pub audio: bool,
    /// Remote browser automation for Orbiter — MUST default to false.
    #[serde(default)]
    pub remote_browser: bool,
    /// Elevated UAC interaction — MUST default to false.
    #[serde(default)]
    pub elevated_uac: bool,
    /// Lock local user keyboard/mouse during IT session — MUST default to false.
    #[serde(default)]
    pub lock_local_input: bool,
    /// Direct remote IT shell/terminal — MUST default to false.
    #[serde(default)]
    pub remote_terminal: bool,
    /// Allowed domains when remote_browser is enabled (empty = current tab only or host scope).
    #[serde(default)]
    pub browser_allowed_domains: Vec<String>,
}

impl Default for PermissionSet {
    fn default() -> Self {
        Self::default_deny()
    }
}

impl PermissionSet {
    pub fn default_deny() -> Self {
        Self {
            view_screen: false,
            input_control: false,
            clipboard: false,
            file_transfer: false,
            audio: false,
            remote_browser: false,
            elevated_uac: false,
            lock_local_input: false,
            remote_terminal: false,
            browser_allowed_domains: Vec::new(),
        }
    }

    pub fn view_only() -> Self {
        Self {
            view_screen: true,
            ..Self::default_deny()
        }
    }

    pub fn standard_control() -> Self {
        Self {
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
        }
    }

    pub fn control_with_browser(allowed_domains: Vec<String>) -> Self {
        Self {
            view_screen: true,
            input_control: true,
            clipboard: true,
            file_transfer: false,
            audio: true,
            remote_browser: true,
            elevated_uac: false,
            lock_local_input: false,
            remote_terminal: false,
            browser_allowed_domains: allowed_domains,
        }
    }

    /// Explicit opt-in preset for IT / unattended server administration.
    /// Never used as a default; must be explicitly enabled by the host administrator.
    pub fn full_it_access(allowed_domains: Vec<String>) -> Self {
        Self {
            view_screen: true,
            input_control: true,
            clipboard: true,
            file_transfer: true,
            audio: true,
            remote_browser: true,
            elevated_uac: true,
            lock_local_input: true,
            remote_terminal: true,
            browser_allowed_domains: allowed_domains,
        }
    }

    /// Computes effective permissions as the strict intersection of requested and granted.
    pub fn intersect(&self, granted: &Self) -> Self {
        let domains = if self.remote_browser && granted.remote_browser {
            granted.browser_allowed_domains.clone()
        } else {
            Vec::new()
        };
        Self {
            view_screen: self.view_screen && granted.view_screen,
            input_control: self.input_control && granted.input_control,
            clipboard: self.clipboard && granted.clipboard,
            file_transfer: self.file_transfer && granted.file_transfer,
            audio: self.audio && granted.audio,
            remote_browser: self.remote_browser && granted.remote_browser,
            elevated_uac: self.elevated_uac && granted.elevated_uac,
            lock_local_input: self.lock_local_input && granted.lock_local_input,
            remote_terminal: self.remote_terminal && granted.remote_terminal,
            browser_allowed_domains: domains,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MonitorInfo {
    pub index: u32,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f32,
    pub is_primary: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CodecMode {
    /// Hardware-accelerated H.264 60 FPS low-latency stream (Windows Media Foundation -> WebCodecs),
    /// with transparent fallback to `Balanced` if GPU H.264 is unavailable.
    Hd60,
    /// Lossless LZ4 dirty-tile mode — sharp text for code, terminals, browsers.
    CrispText,
    /// Adaptive JPEG dirty-tile mode — balanced sharpness & bandwidth.
    #[default]
    Balanced,
    /// Full-frame adaptive JPEG — lowest CPU for high-motion video/scrolling.
    Fast,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FrameCodec {
    JpegFull,
    JpegTiles,
    Lz4BgraTiles,
    H264AnnexB,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TransportMode {
    DirectLan,
    DirectP2p,
    RelayE2ee,
}

impl fmt::Display for TransportMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DirectLan => f.write_str("Direct LAN"),
            Self::DirectP2p => f.write_str("Direct P2P"),
            Self::RelayE2ee => f.write_str("Relay E2EE"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum AuthProof {
    /// Interactive approval requested from the host user.
    Interactive,
    /// Unattended password authentication (tag computed after challenge nonce).
    Password { password: String },
    /// Trusted peer Ed25519 signature over the Noise handshake hash.
    TrustedKey { signature_b64: String },
}

/// Hard upper bound on points per ephemeral whiteboard annotation stroke.
pub const MAX_ANNOTATION_POINTS: usize = 512;

/// Native host cursor shape transmitted without re-encoding pixels.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CursorKind {
    #[default]
    Arrow,
    IBeam,
    Pointer,
    ResizeNS,
    ResizeEW,
    Crosshair,
    Wait,
}

impl CursorKind {
    pub fn as_css_cursor(self) -> &'static str {
        match self {
            Self::Arrow => "default",
            Self::IBeam => "text",
            Self::Pointer => "pointer",
            Self::ResizeNS => "ns-resize",
            Self::ResizeEW => "ew-resize",
            Self::Crosshair => "crosshair",
            Self::Wait => "wait",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum TerminalOp {
    Open { cols: u16, rows: u16 },
    Input { data: String },
    Output { data: String },
    Resize { cols: u16, rows: u16 },
    Close,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessStat {
    pub pid: u32,
    pub name: String,
    pub mem_mb: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemMetrics {
    pub cpu_pct: f32,
    pub mem_used_mb: u64,
    pub mem_total_mb: u64,
    pub uptime_secs: u64,
    pub top_processes: Vec<ProcessStat>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ControlMessage {
    Hello {
        protocol_version: u16,
        peer_id: PeerId,
        display_name: String,
        requested_permissions: PermissionSet,
        auth_proof: AuthProof,
    },
    AuthChallenge {
        nonce: [u8; 32],
    },
    AuthResponse {
        password_tag: Option<String>,
        pubkey_signature_b64: Option<String>,
    },
    SessionDecision {
        accepted: bool,
        granted_permissions: PermissionSet,
        reason: Option<String>,
        monitors: Vec<MonitorInfo>,
    },
    PermissionsUpdated {
        granted: PermissionSet,
    },
    SelectMonitor {
        monitor_index: u32,
    },
    QualityConfig {
        mode: CodecMode,
        max_fps: u8,
        jpeg_quality: u8,
        max_width: u32,
    },
    ClipboardUpdate {
        text: String,
    },
    SetAutoClipboard {
        enabled: bool,
    },
    ChatMessage {
        id: Uuid,
        sender: String,
        text: String,
        ts_ms: u64,
    },
    SetAudio {
        enabled: bool,
    },
    SetLocalInputLock {
        enabled: bool,
    },
    SetPrivacyScreen {
        enabled: bool,
    },
    SendSasCtrlAltDel,
    LockWorkstation,
    RekeyNotice {
        epoch: u64,
    },
    CursorShape {
        kind: CursorKind,
        visible: bool,
    },
    AnnotationStroke {
        stroke_id: Uuid,
        color: String,
        points: Vec<(f32, f32)>,
        clear: bool,
    },
    SelectMonitorMode {
        all_monitors: bool,
        monitor_index: u32,
    },
    Terminal(TerminalOp),
    SystemMetrics(SystemMetrics),
    Ping {
        seq: u64,
        ts_ms: u64,
    },
    Pong {
        seq: u64,
        ts_ms: u64,
    },
    Disconnect {
        reason: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirtyTile {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoFramePacket {
    pub frame_id: u64,
    pub monitor_index: u32,
    pub width: u32,
    pub height: u32,
    pub codec: FrameCodec,
    pub tiles: Vec<DirtyTile>,
    pub is_keyframe: bool,
    pub captured_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioFramePacket {
    pub seq: u64,
    pub sample_rate: u32,
    pub channels: u16,
    /// LZ4 size-prepended little-endian i16 PCM audio samples.
    pub pcm_lz4: Vec<u8>,
    pub captured_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MouseBtn {
    Left,
    Right,
    Middle,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum InputEvent {
    MouseMove { x_norm: f32, y_norm: f32 },
    MouseButton { button: MouseBtn, pressed: bool },
    MouseWheel { delta_x: i32, delta_y: i32 },
    Key { code: String, pressed: bool },
    TypeText { text: String },
    Hotkey { keys: Vec<String> },
    ReleaseAll,
}

/// Interactive DOM element matching Orbiter Harness's browser bridge schema.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DomElement {
    pub id: u32,
    pub tag: String,
    pub role: String,
    pub label: String,
    pub selector: String,
    #[serde(default)]
    pub redacted: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BrowserTabState {
    pub connected: bool,
    pub extension_version: Option<String>,
    pub browser_name: Option<String>,
    pub tab_id: Option<i64>,
    pub title: String,
    pub url: String,
    pub selection: String,
    pub text_preview: String,
    pub screenshot_data_url: Option<String>,
    #[serde(default)]
    pub dom_elements: Vec<DomElement>,
    pub last_seen: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserAction {
    State,
    Navigate,
    ReadPage,
    DomMap,
    DomClick,
    DomType,
    Scroll,
    Screenshot,
    ClearMarks,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserWireRequest {
    pub request_id: Uuid,
    pub action: BrowserAction,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub selector: Option<String>,
    #[serde(default)]
    pub element_id: Option<u32>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub delta_y: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserWireResponse {
    pub request_id: Uuid,
    pub ok: bool,
    pub blocked: bool,
    pub message: String,
    #[serde(default)]
    pub state: Option<BrowserTabState>,
    #[serde(default)]
    pub dom_elements: Option<Vec<DomElement>>,
    #[serde(default)]
    pub text_preview: Option<String>,
    #[serde(default)]
    pub screenshot_data_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum FileOp {
    ListReq {
        request_id: Uuid,
        rel_path: String,
    },
    ListRes {
        request_id: Uuid,
        rel_path: String,
        ok: bool,
        error: Option<String>,
        entries: Vec<FileEntry>,
    },
    DownloadReq {
        transfer_id: Uuid,
        rel_path: String,
        resume_offset: u64,
    },
    TransferAck {
        transfer_id: Uuid,
        ok: bool,
        next_offset: u64,
        error: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileChunk {
    pub transfer_id: Uuid,
    pub file_name: String,
    pub total_size: u64,
    pub sha256_hex: String,
    pub offset: u64,
    pub data: Vec<u8>,
    pub eof: bool,
}

/// Top-level envelope sent over encrypted streams or framed sessions.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum WireMessage {
    Control(ControlMessage),
    Video(VideoFramePacket),
    Audio(AudioFramePacket),
    Input(InputEvent),
    BrowserReq(BrowserWireRequest),
    BrowserRes(Box<BrowserWireResponse>),
    File(FileChunk),
    FileOp(FileOp),
}

const WIRE_TAG_JSON: u8 = 0x01;
const WIRE_TAG_VIDEO_BIN: u8 = 0x02;
const WIRE_TAG_AUDIO_BIN: u8 = 0x03;

/// Encode a `WireMessage` using compact binary framing for Video/Audio packets
/// (eliminating ~3.5x JSON array overhead on pixel/PCM buffers) and JSON for control messages.
pub fn encode_wire_binary(msg: &WireMessage) -> Result<Vec<u8>, ProtoError> {
    match msg {
        WireMessage::Video(pkt) => {
            let tiles_bytes: usize = pkt.tiles.iter().map(|t| 20 + t.data.len()).sum();
            let total = 1 + 8 + 4 + 4 + 4 + 1 + 1 + 8 + 4 + tiles_bytes;
            if total > MAX_FRAME_BYTES {
                return Err(ProtoError::FrameTooLarge(total));
            }
            let mut out = Vec::with_capacity(total);
            out.push(WIRE_TAG_VIDEO_BIN);
            out.extend_from_slice(&pkt.frame_id.to_be_bytes());
            out.extend_from_slice(&pkt.monitor_index.to_be_bytes());
            out.extend_from_slice(&pkt.width.to_be_bytes());
            out.extend_from_slice(&pkt.height.to_be_bytes());
            let codec_byte = match pkt.codec {
                FrameCodec::JpegFull => 0u8,
                FrameCodec::JpegTiles => 1u8,
                FrameCodec::Lz4BgraTiles => 2u8,
                FrameCodec::H264AnnexB => 3u8,
            };
            out.push(codec_byte);
            out.push(u8::from(pkt.is_keyframe));
            out.extend_from_slice(&pkt.captured_ms.to_be_bytes());
            out.extend_from_slice(&(pkt.tiles.len() as u32).to_be_bytes());
            for tile in &pkt.tiles {
                out.extend_from_slice(&tile.x.to_be_bytes());
                out.extend_from_slice(&tile.y.to_be_bytes());
                out.extend_from_slice(&tile.width.to_be_bytes());
                out.extend_from_slice(&tile.height.to_be_bytes());
                out.extend_from_slice(&(tile.data.len() as u32).to_be_bytes());
                out.extend_from_slice(&tile.data);
            }
            Ok(out)
        }
        WireMessage::Audio(pkt) => {
            let total = 1 + 8 + 4 + 2 + 8 + 4 + pkt.pcm_lz4.len();
            if total > MAX_FRAME_BYTES {
                return Err(ProtoError::FrameTooLarge(total));
            }
            let mut out = Vec::with_capacity(total);
            out.push(WIRE_TAG_AUDIO_BIN);
            out.extend_from_slice(&pkt.seq.to_be_bytes());
            out.extend_from_slice(&pkt.sample_rate.to_be_bytes());
            out.extend_from_slice(&pkt.channels.to_be_bytes());
            out.extend_from_slice(&pkt.captured_ms.to_be_bytes());
            out.extend_from_slice(&(pkt.pcm_lz4.len() as u32).to_be_bytes());
            out.extend_from_slice(&pkt.pcm_lz4);
            Ok(out)
        }
        _ => {
            let json = serde_json::to_vec(msg)?;
            if 1 + json.len() > MAX_FRAME_BYTES {
                return Err(ProtoError::FrameTooLarge(1 + json.len()));
            }
            let mut out = Vec::with_capacity(1 + json.len());
            out.push(WIRE_TAG_JSON);
            out.extend_from_slice(&json);
            Ok(out)
        }
    }
}

/// Decode a `WireMessage` produced by `encode_wire_binary` (with backwards-compatible JSON fallback).
pub fn decode_wire_binary(payload: &[u8]) -> Result<WireMessage, ProtoError> {
    if payload.is_empty() {
        return Err(ProtoError::IncompleteHeader);
    }
    if payload.len() > MAX_FRAME_BYTES {
        return Err(ProtoError::FrameTooLarge(payload.len()));
    }
    match payload[0] {
        WIRE_TAG_JSON => Ok(serde_json::from_slice(&payload[1..])?),
        b'{' => Ok(serde_json::from_slice(payload)?),
        WIRE_TAG_VIDEO_BIN => {
            if payload.len() < 35 {
                return Err(ProtoError::IncompleteHeader);
            }
            let frame_id = u64::from_be_bytes(payload[1..9].try_into().unwrap());
            let monitor_index = u32::from_be_bytes(payload[9..13].try_into().unwrap());
            let width = u32::from_be_bytes(payload[13..17].try_into().unwrap());
            let height = u32::from_be_bytes(payload[17..21].try_into().unwrap());
            let codec = match payload[21] {
                0 => FrameCodec::JpegFull,
                1 => FrameCodec::JpegTiles,
                2 => FrameCodec::Lz4BgraTiles,
                3 => FrameCodec::H264AnnexB,
                _ => return Err(ProtoError::IncompleteHeader),
            };
            let is_keyframe = payload[22] != 0;
            let captured_ms = u64::from_be_bytes(payload[23..31].try_into().unwrap());
            let tile_count = u32::from_be_bytes(payload[31..35].try_into().unwrap()) as usize;
            if tile_count > 4096 {
                return Err(ProtoError::FrameTooLarge(tile_count));
            }
            let mut pos = 35usize;
            let mut tiles = Vec::with_capacity(tile_count);
            for _ in 0..tile_count {
                if pos + 20 > payload.len() {
                    return Err(ProtoError::IncompletePayload {
                        expected: pos + 20,
                        actual: payload.len(),
                    });
                }
                let x = u32::from_be_bytes(payload[pos..pos + 4].try_into().unwrap());
                let y = u32::from_be_bytes(payload[pos + 4..pos + 8].try_into().unwrap());
                let tw = u32::from_be_bytes(payload[pos + 8..pos + 12].try_into().unwrap());
                let th = u32::from_be_bytes(payload[pos + 12..pos + 16].try_into().unwrap());
                let data_len = u32::from_be_bytes(payload[pos + 16..pos + 20].try_into().unwrap()) as usize;
                pos += 20;
                if pos + data_len > payload.len() {
                    return Err(ProtoError::IncompletePayload {
                        expected: pos + data_len,
                        actual: payload.len(),
                    });
                }
                let data = payload[pos..pos + data_len].to_vec();
                pos += data_len;
                tiles.push(DirtyTile {
                    x,
                    y,
                    width: tw,
                    height: th,
                    data,
                });
            }
            Ok(WireMessage::Video(VideoFramePacket {
                frame_id,
                monitor_index,
                width,
                height,
                codec,
                tiles,
                is_keyframe,
                captured_ms,
            }))
        }
        WIRE_TAG_AUDIO_BIN => {
            if payload.len() < 27 {
                return Err(ProtoError::IncompleteHeader);
            }
            let seq = u64::from_be_bytes(payload[1..9].try_into().unwrap());
            let sample_rate = u32::from_be_bytes(payload[9..13].try_into().unwrap());
            let channels = u16::from_be_bytes(payload[13..15].try_into().unwrap());
            let captured_ms = u64::from_be_bytes(payload[15..23].try_into().unwrap());
            let data_len = u32::from_be_bytes(payload[23..27].try_into().unwrap()) as usize;
            if 27 + data_len > payload.len() {
                return Err(ProtoError::IncompletePayload {
                    expected: 27 + data_len,
                    actual: payload.len(),
                });
            }
            Ok(WireMessage::Audio(AudioFramePacket {
                seq,
                sample_rate,
                channels,
                pcm_lz4: payload[27..27 + data_len].to_vec(),
                captured_ms,
            }))
        }
        _ => Err(ProtoError::IncompleteHeader),
    }
}

/// Encode a payload with a big-endian `u32` length prefix, enforcing `MAX_FRAME_BYTES`.
pub fn encode_frame(payload: &[u8]) -> Result<Vec<u8>, ProtoError> {
    if payload.len() > MAX_FRAME_BYTES {
        return Err(ProtoError::FrameTooLarge(payload.len()));
    }
    let mut out = Vec::with_capacity(4 + payload.len());
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(payload);
    Ok(out)
}

/// Decode a single length-prefixed payload from a byte buffer.
/// Returns `(payload_slice, total_bytes_consumed)`.
pub fn decode_frame(buf: &[u8]) -> Result<(&[u8], usize), ProtoError> {
    if buf.len() < 4 {
        return Err(ProtoError::IncompleteHeader);
    }
    let len = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
    if len > MAX_FRAME_BYTES {
        return Err(ProtoError::FrameTooLarge(len));
    }
    if buf.len() < 4 + len {
        return Err(ProtoError::IncompletePayload {
            expected: len,
            actual: buf.len() - 4,
        });
    }
    Ok((&buf[4..4 + len], 4 + len))
}

pub fn encode_message(msg: &WireMessage) -> Result<Vec<u8>, ProtoError> {
    let raw = encode_wire_binary(msg)?;
    encode_frame(&raw)
}

pub fn decode_message(payload: &[u8]) -> Result<WireMessage, ProtoError> {
    decode_wire_binary(payload)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peer_id_is_deterministic_and_formatted() {
        let pk1 = [42u8; 32];
        let pk2 = [43u8; 32];
        let id1a = PeerId::from_pubkey(&pk1);
        let id1b = PeerId::from_pubkey(&pk1);
        let id2 = PeerId::from_pubkey(&pk2);
        assert_eq!(id1a, id1b);
        assert_ne!(id1a, id2);
        assert_eq!(id1a.as_str().len(), 11); // "XXX XXX XXX"
        assert_eq!(PeerId::parse(&id1a.compact()).unwrap(), id1a);
        assert!(PeerId::parse("12345").is_err());
    }

    #[test]
    fn permissions_default_deny_and_intersect() {
        let def = PermissionSet::default_deny();
        assert!(!def.view_screen);
        assert!(!def.input_control);
        assert!(!def.audio);
        assert!(!def.remote_browser);
        assert!(!def.elevated_uac);
        assert!(!def.lock_local_input);

        let req = PermissionSet::control_with_browser(vec!["example.com".into()]);
        let granted = PermissionSet::view_only();
        let effective = req.intersect(&granted);
        assert!(effective.view_screen);
        assert!(!effective.input_control);
        assert!(!effective.audio);
        assert!(!effective.remote_browser);
        assert!(effective.browser_allowed_domains.is_empty());

        let it = PermissionSet::full_it_access(vec!["*.corp.local".into()]);
        assert!(it.view_screen && it.input_control && it.audio && it.remote_browser && it.elevated_uac);
    }

    #[test]
    fn frame_roundtrip_and_oversized_rejection() {
        let msg = WireMessage::Control(ControlMessage::Ping { seq: 7, ts_ms: 99 });
        let framed = encode_message(&msg).unwrap();
        let (payload, consumed) = decode_frame(&framed).unwrap();
        assert_eq!(consumed, framed.len());
        match decode_message(payload).unwrap() {
            WireMessage::Control(ControlMessage::Ping { seq, ts_ms }) => {
                assert_eq!(seq, 7);
                assert_eq!(ts_ms, 99);
            }
            _ => panic!("unexpected variant"),
        }

        let huge_header = ((MAX_FRAME_BYTES as u32) + 1).to_be_bytes();
        assert!(matches!(
            decode_frame(&huge_header),
            Err(ProtoError::FrameTooLarge(_))
        ));
    }

    #[test]
    fn binary_video_and_audio_roundtrip() {
        let v_msg = WireMessage::Video(VideoFramePacket {
            frame_id: 42,
            monitor_index: 1,
            width: 1920,
            height: 1080,
            codec: FrameCodec::JpegTiles,
            tiles: vec![DirtyTile {
                x: 128,
                y: 256,
                width: 128,
                height: 128,
                data: vec![0xFF, 0xD8, 0x01, 0x02, 0xFF, 0xD9],
            }],
            is_keyframe: true,
            captured_ms: 123_456,
        });
        let raw = encode_wire_binary(&v_msg).unwrap();
        match decode_wire_binary(&raw).unwrap() {
            WireMessage::Video(p) => {
                assert_eq!(p.frame_id, 42);
                assert_eq!(p.monitor_index, 1);
                assert_eq!(p.tiles.len(), 1);
                assert_eq!(p.tiles[0].data, vec![0xFF, 0xD8, 0x01, 0x02, 0xFF, 0xD9]);
            }
            _ => panic!("expected video"),
        }

        let a_msg = WireMessage::Audio(AudioFramePacket {
            seq: 9,
            sample_rate: 48_000,
            channels: 2,
            pcm_lz4: vec![1, 2, 3, 4, 5],
            captured_ms: 999,
        });
        let raw_a = encode_wire_binary(&a_msg).unwrap();
        match decode_wire_binary(&raw_a).unwrap() {
            WireMessage::Audio(a) => {
                assert_eq!(a.seq, 9);
                assert_eq!(a.sample_rate, 48_000);
                assert_eq!(a.channels, 2);
                assert_eq!(a.pcm_lz4, vec![1, 2, 3, 4, 5]);
            }
            _ => panic!("expected audio"),
        }
    }

    #[test]
    fn malformed_bytes_fail_cleanly() {
        assert!(matches!(
            decode_frame(&[0, 1]),
            Err(ProtoError::IncompleteHeader)
        ));
        assert!(matches!(
            decode_frame(&[0, 0, 0, 10, 1, 2]),
            Err(ProtoError::IncompletePayload { .. })
        ));
        assert!(decode_message(b"{not valid json").is_err());
    }
}
