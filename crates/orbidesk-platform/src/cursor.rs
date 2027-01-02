//! Native host cursor shape reader (`GetCursorInfo` on Windows).
//!
//! All `unsafe` Win32 calls are isolated here inside `orbidesk-platform`
//! with explicit `// SAFETY:` comments.

use orbidesk_proto::CursorKind;

/// Capture the current OS cursor shape and visibility without grabbing pixels.
pub fn capture_cursor_shape() -> (CursorKind, bool) {
    #[cfg(windows)]
    {
        win_impl::capture_cursor_shape_win()
    }
    #[cfg(not(windows))]
    {
        (CursorKind::Arrow, true)
    }
}

#[cfg(windows)]
mod win_impl {
    use orbidesk_proto::CursorKind;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetCursorInfo, LoadCursorW, CURSORINFO, CURSOR_SHOWING, IDC_ARROW, IDC_CROSS, IDC_HAND,
        IDC_IBEAM, IDC_SIZENS, IDC_SIZEWE, IDC_WAIT,
    };

    pub fn capture_cursor_shape_win() -> (CursorKind, bool) {
        let mut ci = CURSORINFO {
            cbSize: std::mem::size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: `ci.cbSize` is initialized to the exact struct size as required by Win32 `GetCursorInfo`.
        let ok = unsafe { GetCursorInfo(&mut ci) }.is_ok();
        if !ok {
            return (CursorKind::Arrow, true);
        }
        let visible = (ci.flags.0 & CURSOR_SHOWING.0) != 0;
        if !visible {
            return (CursorKind::Arrow, false);
        }

        // SAFETY: `LoadCursorW(None, IDC_*)` returns shared system cursor handles that must not be destroyed.
        let kind = unsafe {
            if LoadCursorW(None, IDC_IBEAM).ok() == Some(ci.hCursor) {
                CursorKind::IBeam
            } else if LoadCursorW(None, IDC_HAND).ok() == Some(ci.hCursor) {
                CursorKind::Pointer
            } else if LoadCursorW(None, IDC_SIZENS).ok() == Some(ci.hCursor) {
                CursorKind::ResizeNS
            } else if LoadCursorW(None, IDC_SIZEWE).ok() == Some(ci.hCursor) {
                CursorKind::ResizeEW
            } else if LoadCursorW(None, IDC_CROSS).ok() == Some(ci.hCursor) {
                CursorKind::Crosshair
            } else if LoadCursorW(None, IDC_WAIT).ok() == Some(ci.hCursor) {
                CursorKind::Wait
            } else {
                let _ = LoadCursorW(None, IDC_ARROW);
                CursorKind::Arrow
            }
        };
        (kind, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_cursor_shape_returns_valid_kind() {
        let (kind, _visible) = capture_cursor_shape();
        assert!(!kind.as_css_cursor().is_empty());
    }
}
