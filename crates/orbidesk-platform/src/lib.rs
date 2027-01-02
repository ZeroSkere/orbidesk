//! Isolated platform layer for Orbidesk.
//!
//! This is the ONLY crate in the workspace permitted to call `unsafe` OS FFI APIs.
//! Every `unsafe` block must document its safety invariants with a `// SAFETY:` comment.

pub mod audio;
pub mod autostart;
pub mod cursor;
pub mod h264_mf;
pub mod input_lock;
pub mod keystore;
pub mod privacy;
pub mod service;
pub mod tray;

#[cfg(windows)]
pub mod windows_impl;

#[cfg(not(windows))]
pub mod unix_impl;

use anyhow::Result;
use orbidesk_proto::{InputEvent, MonitorInfo};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirtyRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone)]
pub struct CapturedFrame {
    pub width: u32,
    pub height: u32,
    /// Tightly packed BGRA32 pixels (`width * height * 4` bytes).
    pub bgra: Vec<u8>,
    pub dirty_rects: Vec<DirtyRect>,
    pub frame_hash: u64,
    pub backend: &'static str,
}

#[derive(Debug, Clone, Default)]
pub struct ActiveWindowInfo {
    pub title: String,
    pub process_name: String,
}

pub trait ScreenCapturer: Send {
    fn list_monitors(&self) -> Vec<MonitorInfo>;
    fn capture_monitor(&mut self, monitor_index: u32) -> Result<CapturedFrame>;
}

pub trait InputInjector: Send {
    fn inject(&mut self, event: &InputEvent, monitor: &MonitorInfo) -> Result<()>;
    fn release_all_keys(&mut self);
}

#[cfg(windows)]
pub use windows_impl::{
    active_window_info, detach_console, get_clipboard_text, set_clipboard_text, spawn_kill_switch,
    WindowsCapturer as NativeCapturer, WindowsInput as NativeInput,
};

#[cfg(not(windows))]
pub use unix_impl::{
    active_window_info, detach_console, get_clipboard_text, set_clipboard_text, spawn_kill_switch,
    UnixCapturer as NativeCapturer, UnixInput as NativeInput,
};

/// Fast non-cryptographic frame hash for dirty-frame / `skip_if_unchanged` detection.
pub fn fast_frame_hash(bgra: &[u8]) -> u64 {
    // Sample every 256th byte for sub-millisecond change detection on 1080p/4K frames.
    let mut h: u64 = 0xcbf29ce484222325;
    let step = (bgra.len() / 16_384).max(1);
    let mut i = 0usize;
    while i < bgra.len() {
        h ^= bgra[i] as u64;
        h = h.wrapping_mul(0x100000001b3);
        i += step;
    }
    h
}

/// Detect the primary active network interface MAC address (`AA:BB:CC:DD:EE:FF`)
/// for Wake-on-LAN advertising on the LAN.
pub fn detect_primary_mac() -> Option<String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let out = std::process::Command::new("getmac")
            .args(["/fo", "csv", "/nh"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines() {
            let first = line.split(',').next()?.trim().trim_matches('"');
            let normalized = first.replace('-', ":").to_ascii_uppercase();
            if normalized.len() == 17
                && normalized != "00:00:00:00:00:00"
                && normalized.split(':').count() == 6
                && normalized
                    .split(':')
                    .all(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_hexdigit()))
            {
                return Some(normalized);
            }
        }
        None
    }
    #[cfg(target_os = "macos")]
    {
        let out = std::process::Command::new("/sbin/ifconfig")
            .arg("en0")
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("ether ") {
                let mac = rest.split_whitespace().next()?.to_ascii_uppercase();
                if mac.len() == 17 && mac != "00:00:00:00:00:00" {
                    return Some(mac);
                }
            }
        }
        None
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        let Ok(entries) = std::fs::read_dir("/sys/class/net") else {
            return None;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name == "lo" || name.starts_with("docker") || name.starts_with("veth") {
                continue;
            }
            if let Ok(raw) = std::fs::read_to_string(entry.path().join("address")) {
                let mac = raw.trim().to_ascii_uppercase();
                if mac.len() == 17 && mac != "00:00:00:00:00:00" {
                    return Some(mac);
                }
            }
        }
        None
    }
}

/// Shared handle that signals when the user triggers the local Esc x 2 kill-switch.
#[derive(Clone, Default)]
pub struct KillSwitchHandle {
    triggered: Arc<AtomicBool>,
}

impl KillSwitchHandle {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn flag(&self) -> Arc<AtomicBool> {
        self.triggered.clone()
    }

    pub fn is_triggered(&self) -> bool {
        self.triggered.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub fn trigger(&self) {
        self.triggered.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn reset(&self) {
        self.triggered.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}
