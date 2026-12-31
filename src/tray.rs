use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::UI::Shell::{
    ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos, PostMessageW,
    SetForegroundWindow, TrackPopupMenuEx, HICON, HMENU, MF_CHECKED, MF_GRAYED, MF_POPUP,
    MF_SEPARATOR, MF_STRING, MF_UNCHECKED, SW_SHOWNORMAL, TPM_BOTTOMALIGN, TPM_LEFTALIGN,
    TPM_RIGHTBUTTON, WM_APP, WM_NULL,
};

use crate::config::{BloodColor, Config, Intensity, Language};
use crate::cursor;
use crate::gpu::GpuCore;
use crate::i18n;

pub const WM_TRAY_ICON: u32 = WM_APP + 1;
const TRAY_ICON_ID: u32 = 1;

pub const ID_TOGGLE_ENABLED: usize = 1001;
pub const ID_TOGGLE_LIVE_3D: usize = 1003;
pub const ID_TOGGLE_FULLSCREEN: usize = 1004;

pub const ID_INTENSITY_LOW: usize = 1010;
pub const ID_INTENSITY_MEDIUM: usize = 1011;
pub const ID_INTENSITY_HIGH: usize = 1012;

pub const ID_SCALE_1: usize = 1020;
pub const ID_SCALE_2: usize = 1021;
pub const ID_SCALE_3: usize = 1022;

pub const ID_SIZE_96: usize = 1030;
pub const ID_SIZE_128: usize = 1031;
pub const ID_SIZE_160: usize = 1032;

pub const ID_COLOR_BRIGHT_SCARLET: usize = 1050;
pub const ID_COLOR_SCARLET: usize = 1051;
pub const ID_COLOR_CRIMSON: usize = 1052;
pub const ID_COLOR_VENOUS: usize = 1053;
pub const ID_COLOR_ZOMBIE_GREEN: usize = 1054;

pub const ID_LANG_EN: usize = 1060;
pub const ID_LANG_RU: usize = 1061;

pub const ID_WIPE_BLOOD: usize = 1040;
pub const ID_OPEN_CUSTOM: usize = 1041;
pub const ID_EXIT: usize = 1099;

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

pub struct TrayIcon {
    hwnd: HWND,
    hicon: HICON,
    added: bool,
}

impl TrayIcon {
    pub fn new(hwnd: HWND, gpu: &GpuCore, color: BloodColor) -> Self {
        let hicon = cursor::load_tray_icon(gpu, color).unwrap_or(null_mut());
        let mut tray = Self {
            hwnd,
            hicon,
            added: false,
        };
        tray.add();
        tray
    }

    pub fn update_color(&mut self, gpu: &GpuCore, color: BloodColor) {
        let Some(new_icon) = cursor::load_tray_icon(gpu, color) else {
            return;
        };
        let old = self.hicon;
        self.hicon = new_icon;
        if self.added {
            let nid = self.nid();
            unsafe {
                Shell_NotifyIconW(NIM_MODIFY, &nid);
            }
        }
        if !old.is_null() {
            unsafe {
                DestroyIcon(old);
            }
        }
    }

    fn nid(&self) -> NOTIFYICONDATAW {
        let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = self.hwnd;
        nid.uID = TRAY_ICON_ID;
        nid.uFlags = NIF_MESSAGE | NIF_TIP | if !self.hicon.is_null() { NIF_ICON } else { 0 };
        nid.uCallbackMessage = WM_TRAY_ICON;
        nid.hIcon = self.hicon;

        let tip = wide("CarmaCursor 3D — Carmageddon");
        let len = tip.len().min(nid.szTip.len());
        nid.szTip[..len].copy_from_slice(&tip[..len]);
        nid
    }

    fn add(&mut self) {
        let nid = self.nid();
        unsafe {
            self.added = Shell_NotifyIconW(NIM_ADD, &nid) != 0;
        }
    }
}

/// Shows the tray popup menu without holding any `RefCell` borrow across `TrackPopupMenuEx`.
pub fn show_menu(hwnd: HWND, cfg: &Config, fullscreen_paused: bool) {
    let t = i18n::strings(cfg.language);
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }

        let status = if !cfg.enabled {
            t.status_disabled
        } else if fullscreen_paused {
            t.status_fullscreen_paused
        } else {
            t.status_active
        };
        let status_w = wide(status);
        AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, status_w.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, null_mut());

        append_check(menu, ID_TOGGLE_ENABLED, t.toggle_enabled, cfg.enabled);
        append_check(menu, ID_TOGGLE_LIVE_3D, t.toggle_live_3d, cfg.live_3d_hand);
        append_check(menu, ID_TOGGLE_FULLSCREEN, t.toggle_fullscreen, cfg.pause_fullscreen);
        AppendMenuW(menu, MF_SEPARATOR, 0, null_mut());

        let color_menu = CreatePopupMenu();
        if !color_menu.is_null() {
            append_check(
                color_menu,
                ID_COLOR_BRIGHT_SCARLET,
                t.color_bright_scarlet,
                cfg.blood_color == BloodColor::BrightScarlet,
            );
            append_check(
                color_menu,
                ID_COLOR_SCARLET,
                t.color_scarlet,
                cfg.blood_color == BloodColor::Scarlet,
            );
            append_check(
                color_menu,
                ID_COLOR_CRIMSON,
                t.color_crimson,
                cfg.blood_color == BloodColor::Crimson,
            );
            append_check(
                color_menu,
                ID_COLOR_VENOUS,
                t.color_venous,
                cfg.blood_color == BloodColor::Venous,
            );
            append_check(
                color_menu,
                ID_COLOR_ZOMBIE_GREEN,
                t.color_zombie_green,
                cfg.blood_color == BloodColor::ZombieGreen,
            );
            let label = wide(t.menu_blood_color);
            AppendMenuW(menu, MF_POPUP, color_menu as usize, label.as_ptr());
        }

        let int_menu = CreatePopupMenu();
        if !int_menu.is_null() {
            append_check(int_menu, ID_INTENSITY_LOW, t.intensity_low, cfg.intensity == Intensity::Low);
            append_check(
                int_menu,
                ID_INTENSITY_MEDIUM,
                t.intensity_medium,
                cfg.intensity == Intensity::Medium,
            );
            append_check(
                int_menu,
                ID_INTENSITY_HIGH,
                t.intensity_high,
                cfg.intensity == Intensity::High,
            );
            let label = wide(t.menu_intensity);
            AppendMenuW(menu, MF_POPUP, int_menu as usize, label.as_ptr());
        }

        let scale_menu = CreatePopupMenu();
        if !scale_menu.is_null() {
            append_check(scale_menu, ID_SCALE_1, t.scale_small, cfg.pixel_scale == 1);
            append_check(scale_menu, ID_SCALE_2, t.scale_medium, cfg.pixel_scale == 2);
            append_check(scale_menu, ID_SCALE_3, t.scale_large, cfg.pixel_scale == 3);
            let label = wide(t.menu_droplet_size);
            AppendMenuW(menu, MF_POPUP, scale_menu as usize, label.as_ptr());
        }

        let size_menu = CreatePopupMenu();
        if !size_menu.is_null() {
            append_check(size_menu, ID_SIZE_96, t.size_96, cfg.cursor_size == 96);
            append_check(size_menu, ID_SIZE_128, t.size_128, cfg.cursor_size == 128);
            append_check(size_menu, ID_SIZE_160, t.size_160, cfg.cursor_size == 160);
            let label = wide(t.menu_hand_size);
            AppendMenuW(menu, MF_POPUP, size_menu as usize, label.as_ptr());
        }

        let lang_menu = CreatePopupMenu();
        if !lang_menu.is_null() {
            append_check(lang_menu, ID_LANG_EN, t.lang_en, cfg.language == Language::En);
            append_check(lang_menu, ID_LANG_RU, t.lang_ru, cfg.language == Language::Ru);
            let label = wide(t.menu_language);
            AppendMenuW(menu, MF_POPUP, lang_menu as usize, label.as_ptr());
        }

        AppendMenuW(menu, MF_SEPARATOR, 0, null_mut());
        append_item(menu, ID_WIPE_BLOOD, t.wipe_blood);
        append_item(menu, ID_OPEN_CUSTOM, t.open_custom);
        AppendMenuW(menu, MF_SEPARATOR, 0, null_mut());
        append_item(menu, ID_EXIT, t.exit);

        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        TrackPopupMenuEx(
            menu,
            TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            hwnd,
            null_mut(),
        );
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
    }
}

pub fn open_custom_folder(hwnd: HWND) {
    let dir = cursor::ensure_custom_dir();
    let verb = wide("open");
    let path: Vec<u16> = dir.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    unsafe {
        ShellExecuteW(
            hwnd,
            verb.as_ptr(),
            path.as_ptr(),
            null_mut(),
            null_mut(),
            SW_SHOWNORMAL,
        );
    }
}

unsafe fn append_item(menu: HMENU, id: usize, text: &str) {
    let w = wide(text);
    AppendMenuW(menu, MF_STRING, id, w.as_ptr());
}

unsafe fn append_check(menu: HMENU, id: usize, text: &str, checked: bool) {
    let w = wide(text);
    let flags = MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED };
    AppendMenuW(menu, flags, id, w.as_ptr());
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        unsafe {
            if self.added {
                let nid = self.nid();
                Shell_NotifyIconW(NIM_DELETE, &nid);
                self.added = false;
            }
            if !self.hicon.is_null() {
                DestroyIcon(self.hicon);
                self.hicon = null_mut();
            }
        }
    }
}
