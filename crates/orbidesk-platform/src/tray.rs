//! Native Windows System Tray icon & menu for Orbidesk (zero external crates).
//! Keeps the E2EE host listener and Cloudflare/LAN relay active in the background
//! when the desktop window is closed or launched with `--background`.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    ShowWindow,
    ToggleWindow,
    Quit,
}

#[cfg(windows)]
mod imp {
    use super::TrayAction;
    use std::ffi::c_void;
    use std::sync::OnceLock;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
        DIB_RGB_COLORS, HGDIOBJ,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
        DestroyIcon, DestroyMenu, DispatchMessageW, GetCursorPos, GetMessageW, LoadIconW,
        PostQuitMessage, RegisterClassW, SetForegroundWindow, TrackPopupMenu, TranslateMessage,
        HICON, ICONINFO, IDI_APPLICATION, MF_SEPARATOR, MF_STRING, MSG, TPM_BOTTOMALIGN,
        TPM_LEFTALIGN, WM_COMMAND, WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP,
        WM_USER, WNDCLASSW,
    };

    const WM_TRAYICON: u32 = WM_USER + 48;
    const TRAY_UID: u32 = 2001;
    const CMD_SHOW: usize = 3001;
    const CMD_QUIT: usize = 3002;

    type TrayCallback = Box<dyn Fn(TrayAction) + Send + Sync + 'static>;
    static CALLBACK: OnceLock<TrayCallback> = OnceLock::new();

    /// Create a 32x32 Orbidesk orbital ring icon in memory (dark badge + Rust-orange ring + core).
    unsafe fn create_orbidesk_icon() -> HICON {
        const SIZE: i32 = 32;
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: SIZE,
                biHeight: -SIZE, // top-down BGRA
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits: *mut c_void = std::ptr::null_mut();
        // SAFETY: `bmi` is initialized and `bits` receives OS-allocated DIB memory on success.
        let color_bmp = match CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
            Ok(b) if !bits.is_null() => b,
            _ => return LoadIconW(None, IDI_APPLICATION).unwrap_or_default(),
        };

        // SAFETY: `bits` points to `SIZE * SIZE * 4` writable bytes allocated by `CreateDIBSection`.
        let pixels = std::slice::from_raw_parts_mut(bits as *mut u8, (SIZE * SIZE * 4) as usize);
        let cx = 15.5_f32;
        let cy = 15.5_f32;

        for y in 0..SIZE {
            for x in 0..SIZE {
                let dx = x as f32 - cx;
                let dy = y as f32 - cy;
                let dist = (dx * dx + dy * dy).sqrt();
                let idx = ((y * SIZE + x) * 4) as usize;

                // Dark obsidian badge (#0D0F12) + Rust-orange orbital ring (#F97316) + bright core (#E8ECF2)
                let (r, g, b, a) = if dist <= 4.0 {
                    (0xE8, 0xEC, 0xF2, 0xFF)
                } else if (8.2..=11.8).contains(&dist) {
                    (0xF9, 0x73, 0x16, 0xFF)
                } else if dist <= 14.5 {
                    (0x0D, 0x0F, 0x12, 0xFF)
                } else if dist <= 15.5 {
                    (0x29, 0x2F, 0x38, 0xCC)
                } else {
                    (0, 0, 0, 0)
                };

                pixels[idx] = b;
                pixels[idx + 1] = g;
                pixels[idx + 2] = r;
                pixels[idx + 3] = a;
            }
        }

        // SAFETY: GDI bitmap/icon handles are valid and destroyed immediately after creating HICON.
        let mask_bmp = CreateBitmap(SIZE, SIZE, 1, 1, None);
        let icon_info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bmp,
            hbmColor: color_bmp,
        };
        let icon = CreateIconIndirect(&icon_info)
            .unwrap_or_else(|_| LoadIconW(None, IDI_APPLICATION).unwrap_or_default());
        let _ = DeleteObject(HGDIOBJ(color_bmp.0));
        let _ = DeleteObject(HGDIOBJ(mask_bmp.0));
        icon
    }

    unsafe fn show_context_menu(hwnd: HWND) {
        // SAFETY: Standard Win32 popup menu lifecycle paired with `DestroyMenu`.
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };
        let _ = AppendMenuW(menu, MF_STRING, CMD_SHOW, w!("Open Orbidesk"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, CMD_QUIT, w!("Quit Orbidesk"));

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let _ = TrackPopupMenu(
            menu,
            TPM_BOTTOMALIGN | TPM_LEFTALIGN,
            pt.x,
            pt.y,
            0,
            hwnd,
            None,
        );
        let _ = DestroyMenu(menu);
    }

    unsafe extern "system" fn tray_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_TRAYICON => {
                let ev = (lparam.0 & 0xFFFF) as u32;
                match ev {
                    WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                        if let Some(cb) = CALLBACK.get() {
                            cb(TrayAction::ToggleWindow);
                        }
                    }
                    WM_RBUTTONUP => {
                        // SAFETY: `hwnd` is the valid hidden tray window owned by this thread.
                        show_context_menu(hwnd);
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            WM_COMMAND => {
                let id = wparam.0 & 0xFFFF;
                if let Some(cb) = CALLBACK.get() {
                    match id {
                        CMD_SHOW => cb(TrayAction::ShowWindow),
                        CMD_QUIT => {
                            cb(TrayAction::Quit);
                            PostQuitMessage(0);
                        }
                        _ => {}
                    }
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    pub fn spawn_tray<F>(tooltip: String, on_action: F)
    where
        F: Fn(TrayAction) + Send + Sync + 'static,
    {
        let _ = CALLBACK.set(Box::new(on_action));

        std::thread::spawn(move || {
            // SAFETY: Hidden message-only window and Shell_NotifyIconW run exclusively on this thread
            // and clean up the tray icon and HICON before thread exit.
            unsafe {
                let hinstance = GetModuleHandleW(None).unwrap_or_default();
                let class_name = w!("OrbideskTrayClass");

                let wc = WNDCLASSW {
                    lpfnWndProc: Some(tray_wnd_proc),
                    hInstance: hinstance.into(),
                    lpszClassName: class_name,
                    ..Default::default()
                };
                RegisterClassW(&wc);

                let Ok(hwnd) = CreateWindowExW(
                    Default::default(),
                    class_name,
                    w!("Orbidesk Tray"),
                    Default::default(),
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    hinstance,
                    None,
                ) else {
                    return;
                };

                let icon = create_orbidesk_icon();
                let mut nid = NOTIFYICONDATAW {
                    cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                    hWnd: hwnd,
                    uID: TRAY_UID,
                    uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
                    uCallbackMessage: WM_TRAYICON,
                    hIcon: icon,
                    ..Default::default()
                };

                let wide_tip: Vec<u16> = tooltip.encode_utf16().take(127).collect();
                for (i, ch) in wide_tip.into_iter().enumerate() {
                    nid.szTip[i] = ch;
                }

                let _ = Shell_NotifyIconW(NIM_ADD, &nid);
                TRAY_HWND.store(hwnd.0 as isize, std::sync::atomic::Ordering::SeqCst);

                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }

                TRAY_HWND.store(0, std::sync::atomic::Ordering::SeqCst);
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                let _ = DestroyIcon(icon);
            }
        });
    }

    static TRAY_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

    /// Display a native Windows System Tray balloon/toast notification visible anywhere in the OS.
    pub fn show_tray_notification(title: &str, body: &str) {
        let raw = TRAY_HWND.load(std::sync::atomic::Ordering::SeqCst);
        if raw == 0 {
            return;
        }
        use windows::Win32::UI::Shell::{NIF_INFO, NIIF_INFO, NIM_MODIFY};
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: HWND(raw as *mut c_void),
            uID: TRAY_UID,
            uFlags: NIF_INFO,
            dwInfoFlags: NIIF_INFO,
            ..Default::default()
        };
        for (i, ch) in title.encode_utf16().take(63).enumerate() {
            nid.szInfoTitle[i] = ch;
        }
        for (i, ch) in body.encode_utf16().take(255).enumerate() {
            nid.szInfo[i] = ch;
        }
        // SAFETY: `TRAY_HWND` holds the live hidden tray HWND while the tray thread is active.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::TrayAction;
    pub fn spawn_tray<F>(_tooltip: String, _on_action: F)
    where
        F: Fn(TrayAction) + Send + Sync + 'static,
    {
    }

    pub fn show_tray_notification(_title: &str, _body: &str) {}
}

pub use imp::{show_tray_notification, spawn_tray};
