//! Windows Service (`SYSTEM`) management helpers for unattended Login/UAC/Ctrl+Alt+Del access.

use anyhow::{bail, Result};

pub const WINDOWS_SERVICE_NAME: &str = "OrbideskService";

/// Install Orbidesk as an automatic Windows Service running under `LocalSystem`.
pub fn install_windows_service() -> Result<String> {
    #[cfg(windows)]
    {
        let exe = std::env::current_exe()?;
        let bin_path = format!("\"{}\" host", exe.display());
        let out = std::process::Command::new("sc.exe")
            .args([
                "create",
                WINDOWS_SERVICE_NAME,
                &format!("binPath= {bin_path}"),
                "start= auto",
                "DisplayName= Orbidesk Remote Desktop Service",
            ])
            .output()?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let stdout = String::from_utf8_lossy(&out.stdout);
            bail!(
                "sc.exe create failed (run as Administrator): {} {}",
                stdout.trim(),
                stderr.trim()
            );
        }
        let _ = std::process::Command::new("sc.exe")
            .args([
                "description",
                WINDOWS_SERVICE_NAME,
                "Orbidesk zero-knowledge E2EE remote desktop host service.",
            ])
            .output();
        Ok(format!(
            "Installed Windows Service '{WINDOWS_SERVICE_NAME}' ({bin_path}). Start with: sc start {WINDOWS_SERVICE_NAME}"
        ))
    }
    #[cfg(not(windows))]
    {
        bail!("Windows Service installation is only supported on Windows (use systemd/launchd on Linux/macOS)")
    }
}

/// Stop and remove the Orbidesk Windows Service.
pub fn uninstall_windows_service() -> Result<String> {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("sc.exe")
            .args(["stop", WINDOWS_SERVICE_NAME])
            .output();
        let out = std::process::Command::new("sc.exe")
            .args(["delete", WINDOWS_SERVICE_NAME])
            .output()?;
        if !out.status.success() {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            bail!(
                "sc.exe delete failed (run as Administrator): {} {}",
                stdout.trim(),
                stderr.trim()
            );
        }
        Ok(format!("Removed Windows Service '{WINDOWS_SERVICE_NAME}'."))
    }
    #[cfg(not(windows))]
    {
        bail!("Windows Service removal is only supported on Windows")
    }
}

/// Query current Windows Service status.
pub fn windows_service_status() -> Result<String> {
    #[cfg(windows)]
    {
        let out = std::process::Command::new("sc.exe")
            .args(["query", WINDOWS_SERVICE_NAME])
            .output()?;
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if out.status.success() {
            Ok(stdout)
        } else {
            Ok(format!("Service '{WINDOWS_SERVICE_NAME}' is not installed."))
        }
    }
    #[cfg(not(windows))]
    {
        Ok("Windows Service is only applicable on Windows hosts.".into())
    }
}
