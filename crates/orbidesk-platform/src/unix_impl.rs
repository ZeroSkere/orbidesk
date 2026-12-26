use crate::{ActiveWindowInfo, CapturedFrame, InputInjector, KillSwitchHandle, ScreenCapturer};
use anyhow::{anyhow, Result};
use orbidesk_proto::{InputEvent, MonitorInfo};
use std::sync::Arc;

pub struct UnixCapturer;

impl Default for UnixCapturer {
    fn default() -> Self {
        Self
    }
}

impl UnixCapturer {
    pub fn new() -> Self {
        Self
    }
}

impl ScreenCapturer for UnixCapturer {
    fn list_monitors(&self) -> Vec<MonitorInfo> {
        vec![MonitorInfo {
            index: 0,
            name: "Primary Display".into(),
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            scale_factor: 1.0,
            is_primary: true,
        }]
    }

    fn capture_monitor(&mut self, _monitor_index: u32) -> Result<CapturedFrame> {
        Err(anyhow!("native screen capture backend not yet implemented for this OS"))
    }
}

pub struct UnixInput;

impl Default for UnixInput {
    fn default() -> Self {
        Self
    }
}

impl UnixInput {
    pub fn new() -> Self {
        Self
    }
}

impl InputInjector for UnixInput {
    fn inject(&mut self, _event: &InputEvent, _monitor: &MonitorInfo) -> Result<()> {
        Err(anyhow!("native input backend not yet implemented for this OS"))
    }

    fn release_all_keys(&mut self) {}
}

pub fn active_window_info() -> ActiveWindowInfo {
    ActiveWindowInfo::default()
}

pub fn get_clipboard_text() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let out = std::process::Command::new("/usr/bin/pbpaste").output().ok()?;
        if out.status.success() {
            return String::from_utf8(out.stdout).ok();
        }
    }
    None
}

pub fn set_clipboard_text(text: &str) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let mut child = Command::new("/usr/bin/pbcopy")
            .stdin(Stdio::piped())
            .spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(text.as_bytes())?;
        }
        let _ = child.wait();
    }
    #[cfg(not(target_os = "macos"))]
    let _ = text;
    Ok(())
}

pub fn spawn_kill_switch(_stop: Arc<std::sync::atomic::AtomicBool>) -> KillSwitchHandle {
    KillSwitchHandle::new()
}

pub fn detach_console() {}
