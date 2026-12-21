//! Cross-platform OS autostart manager (starts Orbidesk minimized with `--background`).
//! - Windows: `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` ("Orbidesk")
//! - macOS: `~/Library/LaunchAgents/com.orbidesk.agent.plist`
//! - Linux: `~/.config/autostart/orbidesk.desktop`

use anyhow::Result;

#[cfg(windows)]
mod imp {
    use anyhow::{anyhow, Result};
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::{w, PCWSTR};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
        HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ,
    };

    const RUN_SUBKEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    const VALUE_NAME: PCWSTR = w!("Orbidesk");

    pub fn is_autostart_enabled() -> bool {
        let mut hkey = HKEY::default();
        // SAFETY: Read-only HKCU registry open paired with `RegCloseKey`.
        let opened = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, RUN_SUBKEY, 0, KEY_READ, &mut hkey) };
        if opened.is_err() {
            return false;
        }
        let mut size = 0u32;
        // SAFETY: Querying value size with null buffer returns ERROR_SUCCESS if the value exists.
        let exists = unsafe {
            RegQueryValueExW(hkey, VALUE_NAME, None, None, None, Some(&mut size)).is_ok()
        };
        // SAFETY: `hkey` is a valid open registry handle.
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        exists && size > 0
    }

    pub fn set_autostart(enabled: bool) -> Result<()> {
        let mut hkey = HKEY::default();
        // SAFETY: Opens HKCU Run key for write; closed before returning.
        let opened =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, RUN_SUBKEY, 0, KEY_WRITE, &mut hkey) };
        if opened.is_err() {
            return Err(anyhow!("failed to open HKCU Run registry key"));
        }

        let res = if enabled {
            let exe = std::env::current_exe()?;
            let cmd = format!("\"{}\" --background", exe.display());
            let wide: Vec<u16> = OsStr::new(&cmd).encode_wide().chain(Some(0)).collect();
            let bytes = std::mem::size_of_val(wide.as_slice());
            // SAFETY: `wide` is null-terminated UTF-16 and lives for the duration of `RegSetValueExW`.
            let slice =
                unsafe { std::slice::from_raw_parts(wide.as_ptr() as *const u8, bytes) };
            // SAFETY: Valid open key handle and null-terminated REG_SZ payload.
            let set_res = unsafe { RegSetValueExW(hkey, VALUE_NAME, 0, REG_SZ, Some(slice)) };
            if set_res.is_ok() {
                Ok(())
            } else {
                Err(anyhow!("RegSetValueExW failed with {:?}", set_res))
            }
        } else {
            // SAFETY: Deleting absent value is harmless; ignore error if already removed.
            unsafe {
                let _ = RegDeleteValueW(hkey, VALUE_NAME);
            }
            Ok(())
        };

        // SAFETY: `hkey` is a valid open registry handle.
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        res
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use anyhow::Result;
    use std::fs;
    use std::path::PathBuf;

    fn plist_path() -> PathBuf {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
        PathBuf::from(home).join("Library/LaunchAgents/com.orbidesk.agent.plist")
    }

    pub fn is_autostart_enabled() -> bool {
        plist_path().exists()
    }

    pub fn set_autostart(enabled: bool) -> Result<()> {
        let path = plist_path();
        if enabled {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            let exe = std::env::current_exe()?;
            let content = format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>com.orbidesk.agent</string>
  <key>ProgramArguments</key>
  <array>
    <string>{}</string>
    <string>--background</string>
  </array>
  <key>RunAtLoad</key><true/>
</dict>
</plist>
"#,
                exe.display()
            );
            fs::write(path, content)?;
        } else if path.exists() {
            fs::remove_file(path)?;
        }
        Ok(())
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod imp {
    use anyhow::Result;
    use std::fs;
    use std::path::PathBuf;

    fn desktop_path() -> PathBuf {
        let base = std::env::var("XDG_CONFIG_HOME")
            .unwrap_or_else(|_| format!("{}/.config", std::env::var("HOME").unwrap_or_default()));
        PathBuf::from(base).join("autostart/orbidesk.desktop")
    }

    pub fn is_autostart_enabled() -> bool {
        desktop_path().exists()
    }

    pub fn set_autostart(enabled: bool) -> Result<()> {
        let path = desktop_path();
        if enabled {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            let exe = std::env::current_exe()?;
            let content = format!(
                "[Desktop Entry]\nType=Application\nName=Orbidesk\nExec=\"{}\" --background\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
                exe.display()
            );
            fs::write(path, content)?;
        } else if path.exists() {
            fs::remove_file(path)?;
        }
        Ok(())
    }
}

pub fn is_autostart_enabled() -> bool {
    imp::is_autostart_enabled()
}

pub fn set_autostart(enabled: bool) -> Result<()> {
    imp::set_autostart(enabled)
}
