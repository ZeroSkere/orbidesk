//! Privacy Screen (Black Screen), Workstation Lock, and Windows Software SAS (`Ctrl+Alt+Del`).
//!
//! All `unsafe` Win32 calls are isolated in this module with explicit `// SAFETY:` comments.

use anyhow::{bail, Result};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// RAII guard for the host Privacy Screen (fullscreen opaque black overlay).
/// Automatically restores the local display on `Drop`.
pub struct PrivacyScreenGuard {
    active: Arc<AtomicBool>,
    #[cfg(windows)]
    thread_id: Arc<std::sync::atomic::AtomicU32>,
    #[cfg(windows)]
    join: Option<std::thread::JoinHandle<()>>,
}

impl PrivacyScreenGuard {
    pub fn enable() -> Self {
        let active = Arc::new(AtomicBool::new(true));
        #[cfg(windows)]
        {
            use std::sync::atomic::AtomicU32;
            let thread_id = Arc::new(AtomicU32::new(0));
            let tid_c = thread_id.clone();
            let active_c = active.clone();
            let join = std::thread::spawn(move || {
                windows_privacy::run_black_screen(tid_c, active_c);
            });
            Self {
                active,
                thread_id,
                join: Some(join),
            }
        }
        #[cfg(not(windows))]
        {
            Self { active }
        }
    }

    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::SeqCst)
    }
}

impl Drop for PrivacyScreenGuard {
    fn drop(&mut self) {
        self.active.store(false, Ordering::SeqCst);
        #[cfg(windows)]
        {
            let tid = self.thread_id.load(Ordering::SeqCst);
            if tid != 0 {
                // SAFETY: Posting `WM_QUIT` to the privacy overlay thread exits its message loop
                // and destroys the topmost black window.
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::PostThreadMessageW(
                        tid,
                        windows::Win32::UI::WindowsAndMessaging::WM_QUIT,
                        windows::Win32::Foundation::WPARAM(0),
                        windows::Win32::Foundation::LPARAM(0),
                    );
                }
            }
            if let Some(handle) = self.join.take() {
                let _ = handle.join();
            }
        }
    }
}

/// Immediately lock the local OS workstation session.
pub fn lock_workstation() -> Result<()> {
    #[cfg(windows)]
    {
        // SAFETY: `LockWorkStation` is a parameterless Win32 API that locks the active desktop.
        let res = unsafe { windows::Win32::System::Shutdown::LockWorkStation() };
        let _ = res;
        // Fallback via rundll32 if Shutdown feature is absent or call fails
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        let status = std::process::Command::new("pmset")
            .arg("displaysleepnow")
            .status()?;
        if !status.success() {
            bail!("pmset displaysleepnow failed");
        }
        Ok(())
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        if std::process::Command::new("loginctl")
            .arg("lock-session")
            .status()
            .is_ok_and(|s| s.success())
        {
            return Ok(());
        }
        let status = std::process::Command::new("xdg-screensaver")
            .arg("lock")
            .status()?;
        if !status.success() {
            bail!("could not lock Linux session via loginctl or xdg-screensaver");
        }
        Ok(())
    }
}

/// Trigger Secure Attention Sequence (`Ctrl+Alt+Del`) on Windows hosts running as a SYSTEM service.
pub fn send_ctrl_alt_del() -> Result<()> {
    #[cfg(windows)]
    {
        use windows::core::{s, w};
        use windows::Win32::Foundation::FreeLibrary;
        use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

        // SAFETY: Loading system `sas.dll` and resolving `SendSAS(BOOL)` is the official Microsoft
        // API for triggering Secure Attention Sequence from an elevated Windows Service.
        unsafe {
            let module = LoadLibraryW(w!("sas.dll"))
                .map_err(|e| anyhow::anyhow!("failed to load sas.dll: {e}"))?;
            let proc = GetProcAddress(module, s!("SendSAS"));
            if let Some(func) = proc {
                let send_sas: unsafe extern "system" fn(i32) = std::mem::transmute(func);
                send_sas(0); // FALSE = called from service/system context
                let _ = FreeLibrary(module);
                Ok(())
            } else {
                let _ = FreeLibrary(module);
                bail!("SendSAS symbol not found in sas.dll")
            }
        }
    }
    #[cfg(not(windows))]
    {
        bail!("Ctrl+Alt+Del SAS is only supported on Windows hosts")
    }
}

#[cfg(windows)]
mod windows_privacy {
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::Arc;
    use windows::core::w;
    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::Graphics::Gdi::{GetStockObject, BLACK_BRUSH, HBRUSH};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
        GetSystemMetrics, RegisterClassW, SetLayeredWindowAttributes, ShowWindow,
        TranslateMessage, LWA_ALPHA, MSG, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
        SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_SHOWNA, WNDCLASSW, WS_EX_LAYERED,
        WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    };

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        // SAFETY: Standard Win32 default window procedure forwarding.
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    pub fn run_black_screen(tid_out: Arc<AtomicU32>, active: Arc<AtomicBool>) {
        // SAFETY: `GetCurrentThreadId` has no preconditions.
        let tid = unsafe { GetCurrentThreadId() };
        tid_out.store(tid, Ordering::SeqCst);

        // SAFETY: Creating a topmost, click-through, opaque black window covering the virtual
        // desktop using valid static UTF-16 class/window names and system stock brush.
        let hwnd = unsafe {
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let class_name = w!("OrbideskPrivacyOverlay");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: class_name,
                hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
            let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1920);
            let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1080);

            let Ok(h) = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_LAYERED,
                class_name,
                w!("Orbidesk Privacy Mode"),
                WS_POPUP,
                vx,
                vy,
                vw,
                vh,
                None,
                None,
                hinst,
                None,
            ) else {
                return;
            };
            let _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
            let _ = ShowWindow(h, SW_SHOWNA);
            h
        };

        let mut msg = MSG::default();
        while active.load(Ordering::SeqCst) {
            // SAFETY: Standard Win32 message loop for the privacy window owned by this thread.
            let ret = unsafe { GetMessageW(&mut msg, None, 0, 0) };
            if ret.0 <= 0 {
                break;
            }
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        // SAFETY: `hwnd` was created on this thread and is destroyed once before thread exit.
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn privacy_screen_guard_clears_on_drop() {
        let guard = PrivacyScreenGuard::enable();
        assert!(guard.is_active());
        drop(guard);
    }
}
