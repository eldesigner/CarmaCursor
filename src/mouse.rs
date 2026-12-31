use std::cell::RefCell;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, SetWindowsHookExW, UnhookWindowsHookEx, HHOOK, MSLLHOOKSTRUCT, WH_MOUSE_LL,
    WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_RBUTTONDOWN,
};

#[derive(Debug, Clone, Copy)]
pub enum MouseEvent {
    Move { x: i32, y: i32, time_ms: u32 },
    Click { x: i32, y: i32 },
}

const MAX_BUFFERED_EVENTS: usize = 512;

thread_local! {
    static EVENTS: RefCell<Vec<MouseEvent>> = RefCell::new(Vec::with_capacity(64));
}

pub fn drain_events() -> Vec<MouseEvent> {
    EVENTS.with(|cell| {
        let mut v = cell.borrow_mut();
        if v.is_empty() {
            Vec::new()
        } else {
            std::mem::take(&mut *v)
        }
    })
}

unsafe extern "system" fn mouse_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && lparam != 0 {
        let info = &*(lparam as *const MSLLHOOKSTRUCT);
        let msg = wparam as u32;
        let ev = match msg {
            WM_MOUSEMOVE => Some(MouseEvent::Move {
                x: info.pt.x,
                y: info.pt.y,
                time_ms: info.time,
            }),
            WM_LBUTTONDOWN | WM_RBUTTONDOWN => Some(MouseEvent::Click {
                x: info.pt.x,
                y: info.pt.y,
            }),
            _ => None,
        };
        if let Some(ev) = ev {
            EVENTS.with(|cell| {
                let mut v = cell.borrow_mut();
                if v.len() >= MAX_BUFFERED_EVENTS {
                    v.remove(0);
                }
                v.push(ev);
            });
        }
    }
    CallNextHookEx(null_mut(), code, wparam, lparam)
}

pub struct MouseHook {
    hook: HHOOK,
}

impl MouseHook {
    pub fn install() -> Option<Self> {
        unsafe {
            let hmod = GetModuleHandleW(null_mut());
            let hook = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook_proc), hmod, 0);
            if hook.is_null() {
                None
            } else {
                Some(Self { hook })
            }
        }
    }
}

impl Drop for MouseHook {
    fn drop(&mut self) {
        unsafe {
            if !self.hook.is_null() {
                UnhookWindowsHookEx(self.hook);
                self.hook = null_mut();
            }
        }
    }
}
