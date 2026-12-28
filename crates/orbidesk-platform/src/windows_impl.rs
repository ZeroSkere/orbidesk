use crate::{
    fast_frame_hash, ActiveWindowInfo, CapturedFrame, DirtyRect, InputInjector, KillSwitchHandle,
    ScreenCapturer,
};
use anyhow::{anyhow, Result};
use orbidesk_proto::{InputEvent, MonitorInfo, MouseBtn};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::Interface;
use windows::Win32::Foundation::{BOOL, LPARAM, RECT};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_CPU_ACCESS_READ,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIAdapter, IDXGIDevice, IDXGIOutput1, IDXGIOutputDuplication, DXGI_ERROR_ACCESS_LOST,
    DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject,
    EnumDisplayMonitors, GetDC, GetDIBits, GetMonitorInfoW, ReleaseDC, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HDC, HMONITOR, MONITORINFOEXW, SRCCOPY,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT,
    KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL,
    MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP,
    MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK,
    MOUSEEVENTF_WHEEL, MOUSEINPUT, VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END,
    VK_ESCAPE, VK_F1, VK_F10, VK_F11, VK_F12, VK_F2, VK_F3, VK_F4, VK_F5, VK_F6, VK_F7, VK_F8,
    VK_F9, VK_HOME, VK_LEFT, VK_LWIN, VK_MENU, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SHIFT,
    VK_SPACE, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetSystemMetrics, GetWindowTextW, GetWindowThreadProcessId,
    SM_CXSCREEN, SM_CXVIRTUALSCREEN, SM_CYSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN,
};

const CF_UNICODETEXT_FMT: u32 = 13;

struct DxgiState {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    duplication: IDXGIOutputDuplication,
    staging: Option<ID3D11Texture2D>,
    width: u32,
    height: u32,
    monitor_index: u32,
}

pub struct WindowsCapturer {
    dxgi: Option<DxgiState>,
    last_bgra: Option<Vec<u8>>,
}

impl Default for WindowsCapturer {
    fn default() -> Self {
        Self::new()
    }
}

impl WindowsCapturer {
    pub fn new() -> Self {
        Self {
            dxgi: None,
            last_bgra: None,
        }
    }

    fn init_dxgi(&mut self, monitor_index: u32) -> Result<()> {
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        // SAFETY: Standard D3D11 device creation with valid out-pointers.
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                None,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
        }
        let device = device.ok_or_else(|| anyhow!("D3D11 device unavailable"))?;
        let context = context.ok_or_else(|| anyhow!("D3D11 context unavailable"))?;

        let dxgi_device: IDXGIDevice = device.cast()?;
        // SAFETY: `dxgi_device` is a valid COM interface produced by `D3D11CreateDevice`.
        let adapter: IDXGIAdapter = unsafe { dxgi_device.GetAdapter()? };
        // SAFETY: Enumerates requested monitor output index on the active GPU adapter.
        let output = unsafe { adapter.EnumOutputs(monitor_index)? };
        let output1: IDXGIOutput1 = output.cast()?;
        // SAFETY: Creates desktop duplication interface bound to `device`.
        let duplication = unsafe { output1.DuplicateOutput(&device)? };
        // SAFETY: Queries valid output description from DXGI output.
        let desc = unsafe { output.GetDesc()? };
        let w = (desc.DesktopCoordinates.right - desc.DesktopCoordinates.left).max(1) as u32;
        let h = (desc.DesktopCoordinates.bottom - desc.DesktopCoordinates.top).max(1) as u32;

        self.dxgi = Some(DxgiState {
            device,
            context,
            duplication,
            staging: None,
            width: w,
            height: h,
            monitor_index,
        });
        Ok(())
    }

    fn capture_dxgi(&mut self, monitor_index: u32) -> Result<Option<CapturedFrame>> {
        if self
            .dxgi
            .as_ref()
            .is_none_or(|d| d.monitor_index != monitor_index)
        {
            self.dxgi = None;
            self.init_dxgi(monitor_index)?;
        }

        let state = self.dxgi.as_mut().ok_or_else(|| anyhow!("no dxgi state"))?;
        let mut frame_info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource = None;
        // SAFETY: Valid COM duplication object with 16ms non-blocking timeout.
        let res = unsafe { state.duplication.AcquireNextFrame(16, &mut frame_info, &mut resource) };
        if let Err(err) = res {
            if err.code() == DXGI_ERROR_WAIT_TIMEOUT {
                if let Some(prev) = &self.last_bgra {
                    return Ok(Some(CapturedFrame {
                        width: state.width,
                        height: state.height,
                        bgra: prev.clone(),
                        dirty_rects: Vec::new(),
                        frame_hash: fast_frame_hash(prev),
                        backend: "dxgi-cached",
                    }));
                }
                return Ok(None);
            }
            if err.code() == DXGI_ERROR_ACCESS_LOST {
                self.dxgi = None;
            }
            return Err(err.into());
        }

        let result = (|| -> Result<CapturedFrame> {
            let tex: ID3D11Texture2D = resource
                .ok_or_else(|| anyhow!("DXGI returned null resource"))?
                .cast()?;
            let mut tex_desc = D3D11_TEXTURE2D_DESC::default();
            // SAFETY: Valid COM texture interface.
            unsafe { tex.GetDesc(&mut tex_desc) };

            let w = tex_desc.Width;
            let h = tex_desc.Height;
            if state.staging.is_none() || state.width != w || state.height != h {
                let mut staging_desc = tex_desc;
                staging_desc.Usage = D3D11_USAGE_STAGING;
                staging_desc.BindFlags = 0;
                staging_desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
                staging_desc.MiscFlags = 0;
                let mut staging = None;
                // SAFETY: Valid D3D11 staging descriptor for CPU readback.
                unsafe { state.device.CreateTexture2D(&staging_desc, None, Some(&mut staging))? };
                state.staging = staging;
                state.width = w;
                state.height = h;
            }

            let staging = state
                .staging
                .as_ref()
                .ok_or_else(|| anyhow!("staging texture missing"))?;
            // SAFETY: Both textures are valid and same dimensions/format.
            unsafe { state.context.CopyResource(staging, &tex) };

            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            // SAFETY: Staging texture created with D3D11_CPU_ACCESS_READ.
            unsafe { state.context.Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))? };

            let row_bytes = (w as usize) * 4;
            let mut bgra = vec![0u8; row_bytes * (h as usize)];
            let pitch = mapped.RowPitch as usize;
            // SAFETY: `mapped.pData` is valid for `h` rows of `pitch` bytes while mapped.
            unsafe {
                let src = mapped.pData as *const u8;
                for y in 0..h as usize {
                    std::ptr::copy_nonoverlapping(
                        src.add(y * pitch),
                        bgra.as_mut_ptr().add(y * row_bytes),
                        row_bytes,
                    );
                }
                state.context.Unmap(staging, 0);
            }

            // Query real DXGI dirty rectangles from GPU compositor metadata (bounded to 64 KiB)
            let mut dirty_rects = Vec::new();
            let meta_bytes = (frame_info.TotalMetadataBufferSize as usize).min(64 * 1024);
            let rect_size = std::mem::size_of::<RECT>();
            if meta_bytes >= rect_size {
                let max_rects = meta_bytes / rect_size;
                let mut raw_rects = vec![RECT::default(); max_rects];
                let mut required: u32 = 0;
                // SAFETY: `raw_rects` has capacity for `max_rects * size_of::<RECT>()` writable bytes
                // and `state.duplication` holds the currently acquired frame until `ReleaseFrame`.
                let ok = unsafe {
                    state.duplication.GetFrameDirtyRects(
                        (max_rects * rect_size) as u32,
                        raw_rects.as_mut_ptr(),
                        &mut required,
                    )
                };
                if ok.is_ok() {
                    let count = ((required as usize) / rect_size).min(max_rects);
                    for r in &raw_rects[..count] {
                        let rx = r.left.max(0) as u32;
                        let ry = r.top.max(0) as u32;
                        let rw = (r.right - r.left).max(0) as u32;
                        let rh = (r.bottom - r.top).max(0) as u32;
                        if rw > 0 && rh > 0 {
                            dirty_rects.push(DirtyRect {
                                x: rx.min(w),
                                y: ry.min(h),
                                width: rw.min(w.saturating_sub(rx)),
                                height: rh.min(h.saturating_sub(ry)),
                            });
                        }
                    }
                }
            }
            if dirty_rects.is_empty() {
                dirty_rects.push(DirtyRect {
                    x: 0,
                    y: 0,
                    width: w,
                    height: h,
                });
            }

            let frame_hash = fast_frame_hash(&bgra);
            self.last_bgra = Some(bgra.clone());
            Ok(CapturedFrame {
                width: w,
                height: h,
                bgra,
                dirty_rects,
                frame_hash,
                backend: "dxgi",
            })
        })();

        // SAFETY: Always pair `AcquireNextFrame` with `ReleaseFrame`.
        let _ = unsafe { state.duplication.ReleaseFrame() };
        result.map(Some)
    }

    fn capture_gdi(&mut self, monitor: &MonitorInfo) -> Result<CapturedFrame> {
        let w = monitor.width.max(1);
        let h = monitor.height.max(1);
        // SAFETY: GDI capture handles are created and paired with DeleteObject/DeleteDC/ReleaseDC.
        unsafe {
            let screen_dc = GetDC(None);
            if screen_dc.is_invalid() {
                return Err(anyhow!("GetDC returned invalid handle"));
            }
            let mem_dc = CreateCompatibleDC(screen_dc);
            let bmp = CreateCompatibleBitmap(screen_dc, w as i32, h as i32);
            let old = SelectObject(mem_dc, bmp);
            let blt = BitBlt(
                mem_dc,
                0,
                0,
                w as i32,
                h as i32,
                screen_dc,
                monitor.x,
                monitor.y,
                SRCCOPY,
            );
            let mut bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32), // top-down BGRA
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bgra = vec![0u8; (w as usize) * (h as usize) * 4];
            let copied = GetDIBits(
                mem_dc,
                bmp,
                0,
                h,
                Some(bgra.as_mut_ptr() as *mut _),
                &mut bi,
                DIB_RGB_COLORS,
            );
            SelectObject(mem_dc, old);
            let _ = DeleteObject(bmp);
            let _ = DeleteDC(mem_dc);
            ReleaseDC(None, screen_dc);

            if blt.is_err() || copied == 0 {
                return Err(anyhow!("GDI BitBlt/GetDIBits failed"));
            }
            let frame_hash = fast_frame_hash(&bgra);
            self.last_bgra = Some(bgra.clone());
            Ok(CapturedFrame {
                width: w,
                height: h,
                bgra,
                dirty_rects: vec![DirtyRect {
                    x: 0,
                    y: 0,
                    width: w,
                    height: h,
                }],
                frame_hash,
                backend: "gdi",
            })
        }
    }
}

extern "system" fn enum_monitor_cb(
    hmon: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    data: LPARAM,
) -> BOOL {
    // SAFETY: `data.0` points to a `&mut Vec<MonitorInfo>` live for the duration of `EnumDisplayMonitors`.
    let out = unsafe { &mut *(data.0 as *mut Vec<MonitorInfo>) };
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: `info` has `cbSize` set and is valid writable memory.
    if unsafe { GetMonitorInfoW(hmon, &mut info.monitorInfo as *mut _ as *mut _) }.as_bool() {
        let rc = info.monitorInfo.rcMonitor;
        let is_primary = (info.monitorInfo.dwFlags & 1) != 0;
        let len = info
            .szDevice
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(info.szDevice.len());
        let name = String::from_utf16_lossy(&info.szDevice[..len]);
        let idx = out.len() as u32;
        out.push(MonitorInfo {
            index: idx,
            name: if name.is_empty() {
                format!("Display {}", idx + 1)
            } else {
                name
            },
            x: rc.left,
            y: rc.top,
            width: (rc.right - rc.left).max(1) as u32,
            height: (rc.bottom - rc.top).max(1) as u32,
            scale_factor: 1.0,
            is_primary,
        });
    }
    BOOL(1)
}

impl ScreenCapturer for WindowsCapturer {
    fn list_monitors(&self) -> Vec<MonitorInfo> {
        let mut monitors: Vec<MonitorInfo> = Vec::new();
        // SAFETY: Callback receives pointer to local `monitors` live for the call.
        unsafe {
            let _ = EnumDisplayMonitors(
                None,
                None,
                Some(enum_monitor_cb),
                LPARAM(&mut monitors as *mut _ as isize),
            );
        }
        if monitors.is_empty() {
            // SAFETY: Read-only OS metric queries.
            let (w, h) = unsafe {
                (
                    GetSystemMetrics(SM_CXSCREEN).max(1) as u32,
                    GetSystemMetrics(SM_CYSCREEN).max(1) as u32,
                )
            };
            monitors.push(MonitorInfo {
                index: 0,
                name: "Primary Display".into(),
                x: 0,
                y: 0,
                width: w,
                height: h,
                scale_factor: 1.0,
                is_primary: true,
            });
        }
        monitors
    }

    fn capture_monitor(&mut self, monitor_index: u32) -> Result<CapturedFrame> {
        if let Ok(Some(frame)) = self.capture_dxgi(monitor_index) {
            return Ok(frame);
        }
        let monitors = self.list_monitors();
        let target = monitors
            .iter()
            .find(|m| m.index == monitor_index)
            .or_else(|| monitors.first())
            .ok_or_else(|| anyhow!("no monitors found"))?;
        self.capture_gdi(target)
    }
}

pub struct WindowsInput {
    held_vks: Vec<VIRTUAL_KEY>,
}

impl Default for WindowsInput {
    fn default() -> Self {
        Self::new()
    }
}

impl WindowsInput {
    pub fn new() -> Self {
        Self {
            held_vks: Vec::new(),
        }
    }

    fn send_inputs(inputs: &[INPUT]) {
        if inputs.is_empty() {
            return;
        }
        // SAFETY: `inputs` is a valid contiguous slice of initialized `INPUT` structs.
        unsafe {
            let _ = SendInput(inputs, std::mem::size_of::<INPUT>() as i32);
        }
    }

    fn make_mouse(mi: MOUSEINPUT) -> INPUT {
        INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 { mi },
        }
    }

    fn make_key(ki: KEYBDINPUT) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki },
        }
    }

    fn map_key_code(code: &str) -> Option<VIRTUAL_KEY> {
        match code.to_ascii_lowercase().as_str() {
            "enter" | "return" => Some(VK_RETURN),
            "escape" | "esc" => Some(VK_ESCAPE),
            "backspace" => Some(VK_BACK),
            "tab" => Some(VK_TAB),
            "space" | " " => Some(VK_SPACE),
            "delete" | "del" => Some(VK_DELETE),
            "arrowup" | "up" => Some(VK_UP),
            "arrowdown" | "down" => Some(VK_DOWN),
            "arrowleft" | "left" => Some(VK_LEFT),
            "arrowright" | "right" => Some(VK_RIGHT),
            "home" => Some(VK_HOME),
            "end" => Some(VK_END),
            "pageup" => Some(VK_PRIOR),
            "pagedown" => Some(VK_NEXT),
            "control" | "ctrl" | "controlleft" | "controlright" => Some(VK_CONTROL),
            "shift" | "shiftleft" | "shiftright" => Some(VK_SHIFT),
            "alt" | "altleft" | "altright" => Some(VK_MENU),
            "meta" | "win" | "metaleft" => Some(VK_LWIN),
            "f1" => Some(VK_F1),
            "f2" => Some(VK_F2),
            "f3" => Some(VK_F3),
            "f4" => Some(VK_F4),
            "f5" => Some(VK_F5),
            "f6" => Some(VK_F6),
            "f7" => Some(VK_F7),
            "f8" => Some(VK_F8),
            "f9" => Some(VK_F9),
            "f10" => Some(VK_F10),
            "f11" => Some(VK_F11),
            "f12" => Some(VK_F12),
            s if s.starts_with("key") && s.len() == 4 => {
                let ch = s.as_bytes()[3].to_ascii_uppercase();
                Some(VIRTUAL_KEY(ch as u16))
            }
            s if s.starts_with("digit") && s.len() == 6 => {
                let ch = s.as_bytes()[5];
                Some(VIRTUAL_KEY(ch as u16))
            }
            s if s.len() == 1 => {
                let ch = s.as_bytes()[0].to_ascii_uppercase();
                if ch.is_ascii_alphanumeric() {
                    Some(VIRTUAL_KEY(ch as u16))
                } else {
                    None
                }
            }
            _ => None,
        }
    }
}

impl InputInjector for WindowsInput {
    fn inject(&mut self, event: &InputEvent, monitor: &MonitorInfo) -> Result<()> {
        match event {
            InputEvent::MouseMove { x_norm, y_norm } => {
                // SAFETY: Read-only virtual desktop metrics.
                let (vx, vy, vw, vh) = unsafe {
                    (
                        GetSystemMetrics(SM_XVIRTUALSCREEN),
                        GetSystemMetrics(SM_YVIRTUALSCREEN),
                        GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1),
                        GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1),
                    )
                };
                let abs_x_px = monitor.x as f64 + (x_norm.clamp(0.0, 1.0) as f64) * (monitor.width.max(1) as f64 - 1.0);
                let abs_y_px = monitor.y as f64 + (y_norm.clamp(0.0, 1.0) as f64) * (monitor.height.max(1) as f64 - 1.0);
                let norm_x = (((abs_x_px - vx as f64) / vw as f64) * 65535.0).clamp(0.0, 65535.0) as i32;
                let norm_y = (((abs_y_px - vy as f64) / vh as f64) * 65535.0).clamp(0.0, 65535.0) as i32;
                Self::send_inputs(&[Self::make_mouse(MOUSEINPUT {
                    dx: norm_x,
                    dy: norm_y,
                    dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                    ..Default::default()
                })]);
            }
            InputEvent::MouseButton { button, pressed } => {
                let flag = match (button, pressed) {
                    (MouseBtn::Left, true) => MOUSEEVENTF_LEFTDOWN,
                    (MouseBtn::Left, false) => MOUSEEVENTF_LEFTUP,
                    (MouseBtn::Right, true) => MOUSEEVENTF_RIGHTDOWN,
                    (MouseBtn::Right, false) => MOUSEEVENTF_RIGHTUP,
                    (MouseBtn::Middle, true) => MOUSEEVENTF_MIDDLEDOWN,
                    (MouseBtn::Middle, false) => MOUSEEVENTF_MIDDLEUP,
                };
                Self::send_inputs(&[Self::make_mouse(MOUSEINPUT {
                    dwFlags: flag,
                    ..Default::default()
                })]);
            }
            InputEvent::MouseWheel { delta_x, delta_y } => {
                let mut inputs = Vec::new();
                if *delta_y != 0 {
                    inputs.push(Self::make_mouse(MOUSEINPUT {
                        mouseData: *delta_y as u32,
                        dwFlags: MOUSEEVENTF_WHEEL,
                        ..Default::default()
                    }));
                }
                if *delta_x != 0 {
                    inputs.push(Self::make_mouse(MOUSEINPUT {
                        mouseData: *delta_x as u32,
                        dwFlags: MOUSEEVENTF_HWHEEL,
                        ..Default::default()
                    }));
                }
                Self::send_inputs(&inputs);
            }
            InputEvent::Key { code, pressed } => {
                if let Some(vk) = Self::map_key_code(code) {
                    let flags = if *pressed {
                        if !self.held_vks.contains(&vk) {
                            self.held_vks.push(vk);
                        }
                        Default::default()
                    } else {
                        self.held_vks.retain(|k| *k != vk);
                        KEYEVENTF_KEYUP
                    };
                    Self::send_inputs(&[Self::make_key(KEYBDINPUT {
                        wVk: vk,
                        dwFlags: flags,
                        ..Default::default()
                    })]);
                } else if *pressed && code.chars().count() == 1 {
                    if let Some(ch) = code.encode_utf16().next() {
                        Self::send_inputs(&[
                            Self::make_key(KEYBDINPUT {
                                wScan: ch,
                                dwFlags: KEYEVENTF_UNICODE,
                                ..Default::default()
                            }),
                            Self::make_key(KEYBDINPUT {
                                wScan: ch,
                                dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                                ..Default::default()
                            }),
                        ]);
                    }
                }
            }
            InputEvent::TypeText { text } => {
                let mut batch = Vec::with_capacity(text.len() * 2);
                for code_unit in text.encode_utf16() {
                    batch.push(Self::make_key(KEYBDINPUT {
                        wScan: code_unit,
                        dwFlags: KEYEVENTF_UNICODE,
                        ..Default::default()
                    }));
                    batch.push(Self::make_key(KEYBDINPUT {
                        wScan: code_unit,
                        dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                        ..Default::default()
                    }));
                }
                Self::send_inputs(&batch);
            }
            InputEvent::Hotkey { keys } => {
                let vks: Vec<VIRTUAL_KEY> =
                    keys.iter().filter_map(|k| Self::map_key_code(k)).collect();
                let mut batch = Vec::with_capacity(vks.len() * 2);
                for &vk in &vks {
                    batch.push(Self::make_key(KEYBDINPUT {
                        wVk: vk,
                        ..Default::default()
                    }));
                }
                for &vk in vks.iter().rev() {
                    batch.push(Self::make_key(KEYBDINPUT {
                        wVk: vk,
                        dwFlags: KEYEVENTF_KEYUP,
                        ..Default::default()
                    }));
                }
                Self::send_inputs(&batch);
            }
            InputEvent::ReleaseAll => {
                self.release_all_keys();
            }
        }
        Ok(())
    }

    fn release_all_keys(&mut self) {
        let mut batch: Vec<INPUT> = self
            .held_vks
            .drain(..)
            .map(|vk| {
                Self::make_key(KEYBDINPUT {
                    wVk: vk,
                    dwFlags: KEYEVENTF_KEYUP,
                    ..Default::default()
                })
            })
            .collect();
        batch.push(Self::make_mouse(MOUSEINPUT {
            dwFlags: MOUSEEVENTF_LEFTUP | MOUSEEVENTF_RIGHTUP | MOUSEEVENTF_MIDDLEUP,
            ..Default::default()
        }));
        Self::send_inputs(&batch);
    }
}

pub fn active_window_info() -> ActiveWindowInfo {
    // SAFETY: Standard Win32 queries with fixed-size stack buffer.
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return ActiveWindowInfo::default();
        }
        let mut title_buf = [0u16; 512];
        let len = GetWindowTextW(hwnd, &mut title_buf);
        let title = if len > 0 {
            String::from_utf16_lossy(&title_buf[..len as usize])
        } else {
            String::new()
        };
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let process_name = query_process_name(pid).unwrap_or_default();
        ActiveWindowInfo {
            title,
            process_name,
        }
    }
}

fn query_process_name(pid: u32) -> Option<String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    if pid == 0 {
        return None;
    }
    // SAFETY: Opens limited handle, queries name into stack buffer, and closes handle before returning.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 512];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_FORMAT(0),
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut size,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if !ok {
            return None;
        }
        let full = String::from_utf16_lossy(&buf[..size as usize]);
        full.rsplit(['\\', '/']).next().map(|s| s.to_string())
    }
}

pub fn get_clipboard_text() -> Option<String> {
    // SAFETY: Opens clipboard, reads null-terminated UTF-16 memory while locked, closes clipboard.
    unsafe {
        if OpenClipboard(None).is_err() {
            return None;
        }
        let res = (|| -> Option<String> {
            let handle = GetClipboardData(CF_UNICODETEXT_FMT).ok()?;
            let ptr = GlobalLock(windows::Win32::Foundation::HGLOBAL(handle.0)) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0usize;
            while *ptr.add(len) != 0 && len < 512_000 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(ptr, len);
            let s = String::from_utf16_lossy(slice);
            let _ = GlobalUnlock(windows::Win32::Foundation::HGLOBAL(handle.0));
            Some(s)
        })();
        let _ = CloseClipboard();
        res
    }
}

pub fn set_clipboard_text(text: &str) -> Result<()> {
    let utf16: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    let bytes = utf16.len() * 2;
    // SAFETY: Allocates moveable global memory transferred to Windows clipboard on success.
    unsafe {
        OpenClipboard(None)?;
        let _ = EmptyClipboard();
        let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes)?;
        let dst = GlobalLock(hmem) as *mut u16;
        if dst.is_null() {
            let _ = CloseClipboard();
            return Err(anyhow!("GlobalLock returned null"));
        }
        std::ptr::copy_nonoverlapping(utf16.as_ptr(), dst, utf16.len());
        let _ = GlobalUnlock(hmem);
        let _ = SetClipboardData(CF_UNICODETEXT_FMT, windows::Win32::Foundation::HANDLE(hmem.0));
        let _ = CloseClipboard();
    }
    Ok(())
}

/// Spawn a lightweight background thread detecting `Esc` pressed twice within 600 ms.
pub fn spawn_kill_switch(stop: Arc<std::sync::atomic::AtomicBool>) -> KillSwitchHandle {
    let handle = KillSwitchHandle::new();
    let flag = handle.flag();
    std::thread::spawn(move || {
        let mut was_down = false;
        let mut last_press: Option<Instant> = None;
        while !stop.load(Ordering::Relaxed) {
            // SAFETY: Read-only keyboard state query.
            let down = unsafe { (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0 };
            if down && !was_down {
                let now = Instant::now();
                if let Some(prev) = last_press {
                    if now.duration_since(prev) <= Duration::from_millis(600) {
                        flag.store(true, Ordering::SeqCst);
                        last_press = None;
                    } else {
                        last_press = Some(now);
                    }
                } else {
                    last_press = Some(now);
                }
            }
            was_down = down;
            std::thread::sleep(Duration::from_millis(25));
        }
    });
    handle
}

/// Detach from the console window when launching in desktop GUI mode
/// so users don't see a black terminal behind the WebView2 window.
pub fn detach_console() {
    use windows::Win32::System::Console::FreeConsole;
    // SAFETY: Detaching from the calling process's console has no memory-safety preconditions;
    // errors (e.g. when no console is attached) are intentionally ignored.
    unsafe {
        let _ = FreeConsole();
    }
}
