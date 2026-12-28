#![forbid(unsafe_code)]

//! Safe Rust FFI facade for native iOS (SwiftUI + VideoToolbox/Metal) and
//! Android (Jetpack Compose + MediaCodec/SurfaceView) Orbidesk mobile clients.
//!
//! All types exposed here are strictly value-typed and UniFFI-compatible,
//! sharing 100% of `orbidesk-core`'s `Noise_XX` E2EE, automatic key rotation,
//! H.264 HD 60 FPS, audio, chat, and default-deny permission enforcement.

use anyhow::{anyhow, Result};
use orbidesk_core::config::requested_permissions_for_profile;
use orbidesk_core::{CoreEvent, OrbideskCore, SessionSnapshot};
use orbidesk_proto::{CodecMode, ControlMessage, FrameCodec, InputEvent, MouseBtn, PermissionSet};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::runtime::Runtime;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MobileConnectionProfile {
    ViewOnly,
    Control,
    ItFull,
}

impl MobileConnectionProfile {
    pub fn to_permissions(self) -> PermissionSet {
        match self {
            Self::ViewOnly => requested_permissions_for_profile(Some("view"), false, true),
            Self::Control => requested_permissions_for_profile(Some("control"), false, false),
            Self::ItFull => requested_permissions_for_profile(Some("it_full"), false, false),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MobileSessionInfo {
    pub session_id: String,
    pub peer_id: String,
    pub display_name: String,
    pub transport_mode: String,
    pub sas_code: String,
    pub peer_fingerprint: String,
    pub key_epoch: u64,
    pub fps: f32,
    pub rtt_ms: f32,
    pub kbps: f32,
    pub local_input_locked: bool,
    pub privacy_screen: bool,
    pub monitor_count: u32,
    pub selected_monitor: u32,
}

impl From<&SessionSnapshot> for MobileSessionInfo {
    fn from(s: &SessionSnapshot) -> Self {
        Self {
            session_id: s.id.clone(),
            peer_id: s.peer_id.to_string(),
            display_name: s.display_name.clone(),
            transport_mode: s.transport_mode.to_string(),
            sas_code: s.sas_code.clone(),
            peer_fingerprint: s.peer_fingerprint.clone(),
            key_epoch: s.key_epoch,
            fps: s.fps,
            rtt_ms: s.rtt_ms,
            kbps: s.kbps,
            local_input_locked: s.local_input_locked,
            privacy_screen: s.privacy_screen,
            monitor_count: s.monitors.len() as u32,
            selected_monitor: s.selected_monitor,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MobileVideoFrame {
    pub session_id: String,
    pub frame_id: u64,
    pub width: u32,
    pub height: u32,
    /// `"h264"` (Annex-B for MediaCodec / VideoToolbox), `"jpeg"`, or `"lz4"`.
    pub codec: String,
    pub is_keyframe: bool,
    pub payload: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MobileAudioChunk {
    pub session_id: String,
    pub sample_rate: u32,
    pub channels: u16,
    pub pcm_lz4: Vec<u8>,
}

/// Callback implemented natively in Swift (`OrbideskCoreBridge.swift`) and Kotlin (`OrbideskCoreBridge.kt`).
pub trait MobileEventCallback: Send + Sync {
    fn on_video_frame(&self, frame: MobileVideoFrame);
    fn on_audio_chunk(&self, chunk: MobileAudioChunk);
    fn on_session_updated(&self, info: MobileSessionInfo);
    fn on_session_closed(&self, session_id: String, reason: String);
    fn on_chat_message(&self, session_id: String, sender: String, text: String, from_self: bool);
}

/// Thread-safe mobile engine owning a Tokio runtime and `OrbideskCore`.
pub struct OrbideskMobileEngine {
    rt: Runtime,
    core: OrbideskCore,
}

impl OrbideskMobileEngine {
    pub fn new() -> Result<Self> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?;
        let core = OrbideskCore::init()?;
        Ok(Self { rt, core })
    }

    pub fn peer_id(&self) -> String {
        self.core.peer_id().to_string()
    }

    pub fn pubkey_fingerprint(&self) -> String {
        self.core.pubkey_fingerprint()
    }

    /// Register a native Swift/Kotlin event callback to stream hardware-decodable H.264 frames,
    /// PCM audio, chat messages, and live session telemetry.
    pub fn subscribe_events(&self, callback: Arc<dyn MobileEventCallback>) {
        let mut rx = self.core.events_tx.subscribe();
        self.rt.spawn(async move {
            while let Ok(ev) = rx.recv().await {
                match ev {
                    CoreEvent::FrameReady { session_id, packet } => {
                        let codec = match packet.codec {
                            FrameCodec::H264AnnexB => "h264",
                            FrameCodec::JpegFull | FrameCodec::JpegTiles => "jpeg",
                            FrameCodec::Lz4BgraTiles => "lz4",
                        }
                        .to_string();
                        if let Some(first) = packet.tiles.into_iter().next() {
                            callback.on_video_frame(MobileVideoFrame {
                                session_id,
                                frame_id: packet.frame_id,
                                width: packet.width,
                                height: packet.height,
                                codec,
                                is_keyframe: packet.is_keyframe,
                                payload: first.data,
                            });
                        }
                    }
                    CoreEvent::AudioReady { session_id, packet } => {
                        callback.on_audio_chunk(MobileAudioChunk {
                            session_id,
                            sample_rate: packet.sample_rate,
                            channels: packet.channels,
                            pcm_lz4: packet.pcm_lz4,
                        });
                    }
                    CoreEvent::SessionUpdated(snap) => {
                        callback.on_session_updated(MobileSessionInfo::from(snap.as_ref()));
                    }
                    CoreEvent::SessionClosed { session_id, reason } => {
                        callback.on_session_closed(session_id, reason);
                    }
                    CoreEvent::ChatMessage { session_id, message } => {
                        callback.on_chat_message(
                            session_id,
                            message.sender,
                            message.text,
                            message.from_self,
                        );
                    }
                    _ => {}
                }
            }
        });
    }

    pub fn connect(
        &self,
        attempt_id: Option<String>,
        target: String,
        profile: MobileConnectionProfile,
        password: Option<String>,
    ) -> Result<MobileSessionInfo> {
        let core = self.core.clone();
        let snap = self.rt.block_on(async move {
            core.connect_to_cancellable(attempt_id, &target, profile.to_permissions(), password)
                .await
        })?;
        Ok(MobileSessionInfo::from(&snap))
    }

    pub fn cancel_connect(&self, attempt_id: String) -> bool {
        let core = self.core.clone();
        self.rt.block_on(async move { core.cancel_outgoing(&attempt_id).await })
    }

    pub fn disconnect(&self, session_id: String) -> Result<()> {
        let core = self.core.clone();
        self.rt
            .block_on(async move { core.disconnect_session(&session_id).await })
    }

    pub fn send_mouse_move(&self, session_id: String, x_norm: f32, y_norm: f32) -> Result<()> {
        let core = self.core.clone();
        self.rt.block_on(async move {
            core.send_input(&session_id, InputEvent::MouseMove { x_norm, y_norm })
                .await
        })
    }

    pub fn send_mouse_button(
        &self,
        session_id: String,
        button: String,
        pressed: bool,
    ) -> Result<()> {
        let btn = match button.as_str() {
            "right" => MouseBtn::Right,
            "middle" => MouseBtn::Middle,
            _ => MouseBtn::Left,
        };
        let core = self.core.clone();
        self.rt.block_on(async move {
            core.send_input(
                &session_id,
                InputEvent::MouseButton {
                    button: btn,
                    pressed,
                },
            )
            .await
        })
    }

    pub fn send_key(&self, session_id: String, code: String, pressed: bool) -> Result<()> {
        let core = self.core.clone();
        self.rt.block_on(async move {
            core.send_input(&session_id, InputEvent::Key { code, pressed })
                .await
        })
    }

    pub fn set_codec_mode(&self, session_id: String, mode: String, max_width: u32) -> Result<()> {
        let codec_mode = match mode.as_str() {
            "hd60" => CodecMode::Hd60,
            "crisp" => CodecMode::CrispText,
            "fast" => CodecMode::Fast,
            _ => CodecMode::Balanced,
        };
        let max_fps = if codec_mode == CodecMode::Hd60 { 60 } else { 30 };
        let core = self.core.clone();
        self.rt.block_on(async move {
            core.send_control(
                &session_id,
                ControlMessage::QualityConfig {
                    mode: codec_mode,
                    max_fps,
                    jpeg_quality: 75,
                    max_width: max_width.clamp(640, 3840),
                },
            )
            .await
        })
    }

    pub fn select_monitor(&self, session_id: String, monitor_index: u32) -> Result<()> {
        let core = self.core.clone();
        self.rt.block_on(async move {
            core.send_control(&session_id, ControlMessage::SelectMonitor { monitor_index })
                .await
        })
    }

    pub fn set_audio(&self, session_id: String, enabled: bool) -> Result<()> {
        let core = self.core.clone();
        self.rt.block_on(async move {
            core.send_control(&session_id, ControlMessage::SetAudio { enabled })
                .await
        })
    }

    pub fn set_local_input_lock(&self, session_id: String, enabled: bool) -> Result<()> {
        let core = self.core.clone();
        self.rt
            .block_on(async move { core.set_local_input_lock(&session_id, enabled).await })
    }

    pub fn send_chat(&self, session_id: String, text: String) -> Result<()> {
        let core = self.core.clone();
        self.rt.block_on(async move {
            core.send_chat(&session_id, text).await?;
            Ok(())
        })
    }

    pub fn rekey_now(&self, session_id: String) -> Result<()> {
        let core = self.core.clone();
        self.rt
            .block_on(async move { core.rekey_session(&session_id).await })
    }

    pub fn security_health_json(&self) -> Result<String> {
        let core = self.core.clone();
        let report = self
            .rt
            .block_on(async move { core.security_health_report().await });
        serde_json::to_string(&report).map_err(|e| anyhow!(e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mobile_profiles_respect_default_deny_for_sensitive_perms() {
        let view = MobileConnectionProfile::ViewOnly.to_permissions();
        assert!(view.view_screen);
        assert!(!view.input_control);
        assert!(!view.remote_browser);
        assert!(!view.elevated_uac);
        assert!(!view.lock_local_input);

        let ctrl = MobileConnectionProfile::Control.to_permissions();
        assert!(ctrl.view_screen && ctrl.input_control);
        assert!(!ctrl.remote_browser);
        assert!(!ctrl.elevated_uac);
        assert!(!ctrl.lock_local_input);

        let it = MobileConnectionProfile::ItFull.to_permissions();
        assert!(it.view_screen && it.input_control && it.file_transfer && it.lock_local_input);
    }

    #[test]
    fn mobile_engine_initializes_and_reports_health_json() {
        let engine = OrbideskMobileEngine::new().unwrap();
        assert_eq!(engine.peer_id().len(), 11); // "XXX XXX XXX"
        assert!(!engine.pubkey_fingerprint().is_empty());
        let health = engine.security_health_json().unwrap();
        assert!(health.contains("Noise_XX"));
    }
}
