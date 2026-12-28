//! Local user keyboard & mouse input lock (RAII-guarded) for IT maintenance sessions.
//!
//! Security invariants:
//! 1. Remote IT operator input injected via `SendInput` (`LLKHF_INJECTED` / `LLMHF_INJECTED`)
//!    is ALWAYS passed through so the operator retains full control.
//! 2. Physical `VK_ESCAPE` (`0x1B`) is ALWAYS passed through so the local user's
//!    `Esc x 2` kill-switch can never be blocked or bypassed.
//! 3. `Drop` deterministically clears the lock flag and unhooks both Win32 hooks,
//!    preventing permanent lockout on disconnect, timeout, or panic.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

static GLOBAL_INPUT_LOCKED: AtomicBool = AtomicBool::new(false);

/// Pure-Rust decision helper (unit-tested on all platforms) for keyboard hook filtering.
/// Returns `true` if the physical event should be blocked.
pub fn should_block_keyboard_event(locked: bool, vk_code: u32, flags: u32) -> bool {
    const VK_ESCAPE: u32 = 0x1B;
    const LLKHF_INJECTED: u32 = 0x10;
    if !locked {
        return false;
    }
    // Always allow remote injected input and the local Esc kill-switch.
    if (flags & LLKHF_INJECTED) != 0 || vk_code == VK_ESCAPE {
        return false;
    }
    true
}

/// Pure-Rust decision helper (unit-tested on all platforms) for mouse hook filtering.
/// Returns `true` if the physical event should be blocked.
pub fn should_block_mouse_event(locked: bool, flags: u32) -> bool {
    const LLMHF_INJECTED: u32 = 0x01;
    if !locked {
        return false;
    }
    if (flags & LLMHF_INJECTED) != 0 {
        return false;
    }
    true
}

/// RAII guard that locks local physical keyboard & mouse input while held,
/// and guarantees automatic unlock on `Drop`.
pub struct LocalInputLockGuard {
    active: Arc<AtomicBool>,
    #[cfg(windows)]
    thread_id: Arc<std::sync::atomic::AtomicU32>,
    #[cfg(windows)]
    join: Option<std::thread::JoinHandle<()>>,
}

impl LocalInputLockGuard {
    /// Activate local physical input lock. Automatically releases on `Drop`.
    pub fn acquire() -> Self {
        let active = Arc::new(AtomicBool::new(true));
        GLOBAL_INPUT_LOCKED.store(true, Ordering::SeqCst);

        #[cfg(windows)]
        {
            use std::sync::atomic::AtomicU32;
            let thread_id = Arc::new(AtomicU32::new(0));
            let tid_c = thread_id.clone();
            let active_c = active.clone();
            let join = std::thread::spawn(move || {
                windows_hooks::run_hook_loop(tid_c, active_c);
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

    pub fn is_locked(&self) -> bool {
        self.active.load(Ordering::SeqCst)
    }
}

impl Drop for LocalInputLockGuard {
    fn drop(&mut self) {
        self.active.store(false, Ordering::SeqCst);
        GLOBAL_INPUT_LOCKED.store(false, Ordering::SeqCst);
        #[cfg(windows)]
        {
            let tid = self.thread_id.load(Ordering::SeqCst);
            if tid != 0 {
                // SAFETY: `PostThreadMessageW` with `WM_QUIT` on a valid Win32 thread ID
                // cleanly exits the hook thread's `GetMessageW` loop so both hooks are unhooked.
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

#[cfg(windows)]
mod windows_hooks {
    use super::{should_block_keyboard_event, should_block_mouse_event, GLOBAL_INPUT_LOCKED};
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::Arc;
    use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, GetMessageW, SetWindowsHookExW, UnhookWindowsHookEx, KBDLLHOOKSTRUCT,
        MSG, MSLLHOOKSTRUCT, WH_KEYBOARD_LL, WH_MOUSE_LL,
    };

    unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code >= 0 && lparam.0 != 0 {
            // SAFETY: Win32 guarantees `lparam` points to a valid `KBDLLHOOKSTRUCT`
            // whenever `code >= 0` in a `WH_KEYBOARD_LL` callback.
            let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
            let locked = GLOBAL_INPUT_LOCKED.load(Ordering::SeqCst);
            if should_block_keyboard_event(locked, info.vkCode, info.flags.0) {
                return LRESULT(1);
            }
        }
        // SAFETY: Passing hook parameters verbatim to `CallNextHookEx` with null HHOOK is
        // the documented Win32 low-level hook chaining protocol.
        unsafe { CallNextHookEx(None, code, wparam, lparam) }
    }

    unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code >= 0 && lparam.0 != 0 {
            // SAFETY: Win32 guarantees `lparam` points to a valid `MSLLHOOKSTRUCT`
            // whenever `code >= 0` in a `WH_MOUSE_LL` callback.
            let info = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
            let locked = GLOBAL_INPUT_LOCKED.load(Ordering::SeqCst);
            if should_block_mouse_event(locked, info.flags) {
                return LRESULT(1);
            }
        }
        // SAFETY: Passing hook parameters verbatim to `CallNextHookEx` with null HHOOK is
        // the documented Win32 low-level hook chaining protocol.
        unsafe { CallNextHookEx(None, code, wparam, lparam) }
    }

    pub fn run_hook_loop(tid_out: Arc<AtomicU32>, active: Arc<AtomicBool>) {
        // SAFETY: `GetCurrentThreadId` has no preconditions and returns the current Win32 TID.
        let tid = unsafe { GetCurrentThreadId() };
        tid_out.store(tid, Ordering::SeqCst);

        // SAFETY: Installing global low-level hooks with `None` HINSTANCE and threadId 0
        // is valid for `WH_KEYBOARD_LL` and `WH_MOUSE_LL` on a thread that pumps messages.
        let kb_hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), None, 0) };
        let ms_hook = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), None, 0) };

        let mut msg = MSG::default();
        while active.load(Ordering::SeqCst) {
            // SAFETY: `GetMessageW` writes into valid stack `MSG` and returns <= 0 on `WM_QUIT`/error.
            let ret = unsafe { GetMessageW(&mut msg, None, 0, 0) };
            if ret.0 <= 0 {
                break;
            }
        }

        if let Ok(h) = kb_hook {
            // SAFETY: `h` was returned by `SetWindowsHookExW` on this thread and is unhooked once.
            unsafe {
                let _ = UnhookWindowsHookEx(h);
            }
        }
        if let Ok(h) = ms_hook {
            // SAFETY: `h` was returned by `SetWindowsHookExW` on this thread and is unhooked once.
            unsafe {
                let _ = UnhookWindowsHookEx(h);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_filter_blocks_local_keys_but_allows_injected_and_escape() {
        // Locked + physical 'A' -> blocked
        assert!(should_block_keyboard_event(true, 0x41, 0));
        // Locked + injected 'A' (LLKHF_INJECTED = 0x10) -> allowed
        assert!(!should_block_keyboard_event(true, 0x41, 0x10));
        // Locked + physical Esc (0x1B) -> ALWAYS allowed for Esc x 2 kill-switch!
        assert!(!should_block_keyboard_event(true, 0x1B, 0));
        // Unlocked -> allowed
        assert!(!should_block_keyboard_event(false, 0x41, 0));
    }

    #[test]
    fn mouse_filter_blocks_local_mouse_but_allows_injected() {
        assert!(should_block_mouse_event(true, 0));
        assert!(!should_block_mouse_event(true, 0x01)); // LLMHF_INJECTED
        assert!(!should_block_mouse_event(false, 0));
    }

    #[test]
    fn raii_guard_auto_unlocks_on_drop() {
        let guard = LocalInputLockGuard::acquire();
        assert!(guard.is_locked());
        assert!(GLOBAL_INPUT_LOCKED.load(Ordering::SeqCst));
        drop(guard);
        assert!(!GLOBAL_INPUT_LOCKED.load(Ordering::SeqCst));
    }
}
