//! Default-deny Remote IT Terminal (`remote_terminal`) and Expiring/Single-Use Temporary Passwords.
//!
//! 100% safe Rust (`#![forbid(unsafe_code)]`). Every spawned shell subprocess sets
//! `kill_on_drop(true)` so closing the session or triggering `Esc × 2` deterministically
//! terminates the child shell process.

#![forbid(unsafe_code)]

use anyhow::{anyhow, Result};
use orbidesk_proto::PermissionSet;
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, Command};

/// Hard cap per single remote terminal I/O chunk (16 KiB).
pub const MAX_TERMINAL_CHUNK: usize = 16 * 1024;

/// RAII wrapper around an interactive shell subprocess.
/// Automatically kills the child process when dropped.
pub struct RemoteTerminalSession {
    child: Child,
}

impl RemoteTerminalSession {
    /// Spawn a remote shell ONLY if `perms.remote_terminal == true`.
    pub fn spawn(perms: &PermissionSet) -> Result<Self> {
        if !perms.remote_terminal {
            return Err(anyhow!(
                "remote_terminal permission is denied (default-deny)"
            ));
        }

        #[cfg(windows)]
        let mut cmd = {
            let mut c = Command::new("powershell.exe");
            c.args(["-NoLogo", "-NoProfile", "-Command", "-"]);
            c
        };

        #[cfg(not(windows))]
        let mut cmd = {
            let mut c = Command::new("/bin/sh");
            c.arg("-i");
            c
        };

        cmd.stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);

        let child = cmd.spawn()?;
        Ok(Self { child })
    }

    /// Execute a single bounded command on stdin and read available output.
    pub async fn send_input(&mut self, data: &str) -> Result<()> {
        if data.len() > MAX_TERMINAL_CHUNK {
            return Err(anyhow!("terminal input exceeds 16 KiB cap"));
        }
        let stdin = self
            .child
            .stdin
            .as_mut()
            .ok_or_else(|| anyhow!("terminal stdin closed"))?;
        stdin.write_all(data.as_bytes()).await?;
        stdin.flush().await?;
        Ok(())
    }

    /// Read a single chunk of stdout if available.
    pub async fn read_stdout_chunk(&mut self) -> Result<String> {
        let stdout = self
            .child
            .stdout
            .as_mut()
            .ok_or_else(|| anyhow!("terminal stdout closed"))?;
        let mut buf = vec![0u8; MAX_TERMINAL_CHUNK];
        let n = stdout.read(&mut buf).await?;
        Ok(String::from_utf8_lossy(&buf[..n]).into_owned())
    }

    pub async fn close(&mut self) {
        let _ = self.child.kill().await;
    }
}

/// Expiring and/or single-use temporary session password (stored strictly in RAM).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TempPasswordEntry {
    pub secret: String,
    pub created_at_ms: u64,
    pub expires_at_ms: u64,
    /// `0` means unlimited uses until expiry; `1` means single-use.
    pub max_uses: u32,
    pub uses: u32,
}

impl TempPasswordEntry {
    pub fn new(secret: String, now_ms: u64, ttl_secs: u64, max_uses: u32) -> Self {
        let clamped_ttl = ttl_secs.clamp(60, 24 * 3600);
        Self {
            secret,
            created_at_ms: now_ms,
            expires_at_ms: now_ms.saturating_add(clamped_ttl * 1000),
            max_uses,
            uses: 0,
        }
    }

    pub fn is_expired(&self, now_ms: u64) -> bool {
        now_ms >= self.expires_at_ms || (self.max_uses > 0 && self.uses >= self.max_uses)
    }

    /// Constant-time verify and consume one use if valid and unexpired.
    pub fn verify_and_consume(&mut self, candidate: &str, now_ms: u64) -> bool {
        if self.is_expired(now_ms) {
            return false;
        }
        let eq = self.secret.as_bytes().ct_eq(candidate.as_bytes());
        if bool::from(eq) {
            self.uses = self.uses.saturating_add(1);
            true
        } else {
            false
        }
    }
}

/// Validate a ZIP entry path to prevent Zip-Slip directory traversal attacks.
pub fn is_safe_zip_entry_path(entry_name: &str) -> bool {
    if entry_name.is_empty()
        || entry_name.starts_with('/')
        || entry_name.starts_with('\\')
        || entry_name.contains('\0')
        || entry_name.contains(':')
    {
        return false;
    }
    for part in entry_name.split(['/', '\\']) {
        if part == ".." {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_terminal_rejects_default_deny_permissions() {
        let perms = PermissionSet::standard_control();
        assert!(!perms.remote_terminal);
        assert!(RemoteTerminalSession::spawn(&perms).is_err());
    }

    #[test]
    fn temp_password_enforces_ttl_and_single_use() {
        let mut entry = TempPasswordEntry::new("ABCD-1234".into(), 1_000, 900, 1);
        assert!(!entry.verify_and_consume("WRONG", 2_000));
        assert!(entry.verify_and_consume("ABCD-1234", 2_000));
        // Second attempt must fail because max_uses == 1
        assert!(!entry.verify_and_consume("ABCD-1234", 2_500));

        let mut expiring = TempPasswordEntry::new("EFGH-5678".into(), 1_000, 60, 0);
        // After 60s (61_000 ms), must fail
        assert!(!expiring.verify_and_consume("EFGH-5678", 61_000));
    }

    #[test]
    fn zip_slip_validator_blocks_traversal_and_absolute_paths() {
        assert!(is_safe_zip_entry_path("folder/sub/report.pdf"));
        assert!(!is_safe_zip_entry_path("../evil.exe"));
        assert!(!is_safe_zip_entry_path("a/../../etc/passwd"));
        assert!(!is_safe_zip_entry_path("/etc/shadow"));
        assert!(!is_safe_zip_entry_path("C:\\Windows\\System32\\cmd.exe"));
    }
}
