use anyhow::Result;
use zeroize::Zeroizing;

#[cfg(any(windows, target_os = "macos"))]
const CRED_PREFIX: &str = "Orbidesk:";

/// OS-backed secret storage (Windows Credential Manager on Windows, Keychain on macOS).
pub struct KeyStore;

impl KeyStore {
    #[cfg(windows)]
    pub fn save_secret(name: &str, secret: &[u8]) -> Result<()> {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PWSTR;
        use windows::Win32::Security::Credentials::{
            CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
        };

        let target: Vec<u16> = OsStr::new(&format!("{CRED_PREFIX}{name}"))
            .encode_wide()
            .chain(Some(0))
            .collect();
        let mut blob = secret.to_vec();
        let cred = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(target.as_ptr() as *mut u16),
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        // SAFETY: `target` is null-terminated UTF-16 and `blob` stays alive across `CredWriteW`.
        let res = unsafe { CredWriteW(&cred, 0) };
        zeroize::Zeroize::zeroize(&mut blob);
        res?;
        Ok(())
    }

    #[cfg(windows)]
    pub fn load_secret(name: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::Security::Credentials::{
            CredFree, CredReadW, CREDENTIALW, CRED_TYPE_GENERIC,
        };

        let target: Vec<u16> = OsStr::new(&format!("{CRED_PREFIX}{name}"))
            .encode_wide()
            .chain(Some(0))
            .collect();
        let mut cred_ptr: *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: `target` is null-terminated UTF-16; `cred_ptr` receives an OS-allocated struct freed with `CredFree`.
        let ok = unsafe { CredReadW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, 0, &mut cred_ptr) };
        if ok.is_err() || cred_ptr.is_null() {
            return Ok(None);
        }
        // SAFETY: `cred_ptr` is non-null and initialized by `CredReadW` until `CredFree`.
        let secret = unsafe {
            let cred = &*cred_ptr;
            let len = cred.CredentialBlobSize as usize;
            let slice = if len == 0 || cred.CredentialBlob.is_null() {
                &[]
            } else {
                std::slice::from_raw_parts(cred.CredentialBlob, len)
            };
            let out = Zeroizing::new(slice.to_vec());
            CredFree(cred_ptr as *const _);
            out
        };
        Ok(Some(secret))
    }

    #[cfg(windows)]
    pub fn delete_secret(name: &str) -> Result<()> {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::Security::Credentials::{CredDeleteW, CRED_TYPE_GENERIC};

        let target: Vec<u16> = OsStr::new(&format!("{CRED_PREFIX}{name}"))
            .encode_wide()
            .chain(Some(0))
            .collect();
        // SAFETY: `target` is a valid null-terminated UTF-16 string.
        let _ = unsafe { CredDeleteW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, 0) };
        Ok(())
    }

    #[cfg(target_os = "macos")]
    pub fn save_secret(name: &str, secret: &[u8]) -> Result<()> {
        let account = format!("{CRED_PREFIX}{name}");
        let hex_val: String = secret.iter().map(|b| format!("{b:02x}")).collect();
        let status = std::process::Command::new("/usr/bin/security")
            .args([
                "add-generic-password",
                "-U",
                "-s",
                "Orbidesk",
                "-a",
                &account,
                "-w",
                &hex_val,
            ])
            .status()?;
        if status.success() {
            Ok(())
        } else {
            Err(anyhow::anyhow!("macOS Keychain save failed"))
        }
    }

    #[cfg(target_os = "macos")]
    pub fn load_secret(name: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
        let account = format!("{CRED_PREFIX}{name}");
        let out = std::process::Command::new("/usr/bin/security")
            .args(["find-generic-password", "-s", "Orbidesk", "-a", &account, "-w"])
            .output()?;
        if !out.status.success() {
            return Ok(None);
        }
        let hex_str = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if hex_str.len() % 2 != 0 || hex_str.is_empty() {
            return Ok(None);
        }
        let mut bytes = Vec::with_capacity(hex_str.len() / 2);
        for i in (0..hex_str.len()).step_by(2) {
            if let Ok(b) = u8::from_str_radix(&hex_str[i..i + 2], 16) {
                bytes.push(b);
            } else {
                return Ok(None);
            }
        }
        Ok(Some(Zeroizing::new(bytes)))
    }

    #[cfg(target_os = "macos")]
    pub fn delete_secret(name: &str) -> Result<()> {
        let account = format!("{CRED_PREFIX}{name}");
        let _ = std::process::Command::new("/usr/bin/security")
            .args(["delete-generic-password", "-s", "Orbidesk", "-a", &account])
            .status();
        Ok(())
    }

    #[cfg(all(not(windows), not(target_os = "macos")))]
    pub fn save_secret(_name: &str, _secret: &[u8]) -> Result<()> {
        Err(anyhow::anyhow!("native OS KeyStore not available; using local file fallback"))
    }

    #[cfg(all(not(windows), not(target_os = "macos")))]
    pub fn load_secret(_name: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
        Ok(None)
    }

    #[cfg(all(not(windows), not(target_os = "macos")))]
    pub fn delete_secret(_name: &str) -> Result<()> {
        Ok(())
    }
}
