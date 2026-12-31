#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod blood;
mod config;
mod cursor;
mod fullscreen;
mod gpu;
mod i18n;
mod mouse;
mod overlay;
mod tray;

use std::cell::RefCell;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetCursorPos, GetMessageW, KillTimer,
    PostQuitMessage, RegisterClassW, SetTimer, TranslateMessage, MSG, WNDCLASSW, WM_COMMAND,
    WM_DESTROY, WM_DISPLAYCHANGE, WM_ENDSESSION, WM_LBUTTONDBLCLK, WM_RBUTTONUP, WM_TIMER,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};

use blood::BloodSim;
use config::{BloodColor, Config, Intensity, Language};
use cursor::{CursorManager, SystemCursorMode};
use gpu::HandPose;
use mouse::{drain_events, MouseEvent, MouseHook};
use overlay::OverlaySurface;
use tray::{
    TrayIcon, ID_COLOR_BRIGHT_SCARLET, ID_COLOR_CRIMSON, ID_COLOR_SCARLET, ID_COLOR_VENOUS,
    ID_COLOR_ZOMBIE_GREEN, ID_EXIT, ID_INTENSITY_HIGH, ID_INTENSITY_LOW, ID_INTENSITY_MEDIUM,
    ID_LANG_EN, ID_LANG_RU, ID_OPEN_CUSTOM, ID_SCALE_1, ID_SCALE_2, ID_SCALE_3, ID_SIZE_128,
    ID_SIZE_160, ID_SIZE_96, ID_TOGGLE_ENABLED, ID_TOGGLE_FULLSCREEN, ID_TOGGLE_LIVE_3D,
    ID_WIPE_BLOOD, WM_TRAY_ICON,
};

const TIMER_FRAME: usize = 1;
const TIMER_FULLSCREEN: usize = 2;

/// Damped spring-inertia state for the real-time 3D severed hand.
#[derive(Default)]
struct HandPhysics {
    cursor_x: i32,
    cursor_y: i32,
    prev_x: i32,
    prev_y: i32,
    initialized: bool,
    pitch: f32,
    roll: f32,
    pitch_vel: f32,
    roll_vel: f32,
    click_anim: f32,
    elapsed_sec: f32,
    was_resting: bool,
}

impl HandPhysics {
    fn sync_cursor_pos(&mut self) -> bool {
        let mut pt = POINT {
            x: self.cursor_x,
            y: self.cursor_y,
        };
        unsafe {
            GetCursorPos(&mut pt);
        }
        if !self.initialized {
            self.cursor_x = pt.x;
            self.cursor_y = pt.y;
            self.prev_x = pt.x;
            self.prev_y = pt.y;
            self.initialized = true;
            return true;
        }
        let moved = pt.x != self.cursor_x || pt.y != self.cursor_y;
        self.cursor_x = pt.x;
        self.cursor_y = pt.y;
        moved
    }

    fn trigger_click(&mut self) {
        self.click_anim = 1.0;
        self.pitch_vel -= 2.4;
        self.was_resting = false;
    }

    fn step(&mut self, dt: f32) -> bool {
        let dt = dt.clamp(0.001, 0.05);
        self.elapsed_sec = (self.elapsed_sec + dt) % 10000.0;

        let dx = (self.cursor_x - self.prev_x) as f32;
        let dy = (self.cursor_y - self.prev_y) as f32;
        self.prev_x = self.cursor_x;
        self.prev_y = self.cursor_y;

        let vx = dx / dt;
        let vy = dy / dt;

        let target_roll = (vx * 0.00022).clamp(-0.42, 0.42);
        let target_pitch = (-vy * 0.00022).clamp(-0.42, 0.42);

        let stiffness = 140.0;
        let damping = 16.5;

        let acc_pitch = (target_pitch - self.pitch) * stiffness - self.pitch_vel * damping;
        let acc_roll = (target_roll - self.roll) * stiffness - self.roll_vel * damping;

        self.pitch_vel += acc_pitch * dt;
        self.roll_vel += acc_roll * dt;
        self.pitch = (self.pitch + self.pitch_vel * dt).clamp(-0.50, 0.50);
        self.roll = (self.roll + self.roll_vel * dt).clamp(-0.50, 0.50);

        if self.click_anim > 0.0 {
            self.click_anim = (self.click_anim - dt * 5.5).max(0.0);
        }

        let moving_now = dx.abs() > 0.0
            || dy.abs() > 0.0
            || self.pitch.abs() > 0.002
            || self.roll.abs() > 0.002
            || self.pitch_vel.abs() > 0.01
            || self.roll_vel.abs() > 0.01
            || self.click_anim > 0.001;

        if moving_now {
            self.was_resting = false;
            true
        } else if !self.was_resting {
            self.pitch = 0.0;
            self.roll = 0.0;
            self.pitch_vel = 0.0;
            self.roll_vel = 0.0;
            self.was_resting = true;
            true
        } else {
            false
        }
    }
}

struct AppState {
    hwnd: HWND,
    cfg: Config,
    blood: BloodSim,
    overlay: OverlaySurface,
    cursor_mgr: CursorManager,
    tray: TrayIcon,
    _mouse_hook: Option<MouseHook>,
    hand_phys: HandPhysics,
    force_hardware_cursor: bool,
    tray_menu_open: bool,
    custom_cursor_present: bool,
    fullscreen_paused: bool,
    last_tick_ms: u64,
    frame_counter: u32,
}

impl AppState {
    fn is_effect_active(&self) -> bool {
        self.cfg.enabled && !self.fullscreen_paused
    }

    fn use_live_overlay_hand(&self) -> bool {
        self.is_effect_active()
            && self.cfg.live_3d_hand
            && !self.custom_cursor_present
            && !self.force_hardware_cursor
            && !self.tray_menu_open
    }

    fn desired_system_cursor_mode(&self) -> SystemCursorMode {
        if !self.is_effect_active() {
            SystemCursorMode::DefaultWindows
        } else if self.use_live_overlay_hand() {
            SystemCursorMode::HiddenForLiveOverlay
        } else {
            SystemCursorMode::Hardware3D {
                size: self.cfg.cursor_size,
                color: self.cfg.blood_color,
            }
        }
    }

    fn current_pose(&self) -> Option<HandPose> {
        if self.use_live_overlay_hand() {
            Some(HandPose {
                cursor_x: self.hand_phys.cursor_x,
                cursor_y: self.hand_phys.cursor_y,
                quad_size: self.current_hand_quad_size(),
                pitch: self.hand_phys.pitch,
                roll: self.hand_phys.roll,
                click_anim: self.hand_phys.click_anim,
                time: self.hand_phys.elapsed_sec,
            })
        } else {
            None
        }
    }

    fn present_now(&mut self) {
        let pose = self.current_pose();
        self.overlay.present(
            &mut self.blood,
            self.cfg.droplet_scale(),
            pose.as_ref(),
            self.cfg.blood_color,
        );
    }

    fn sync_cursor_and_overlay(&mut self) {
        self.custom_cursor_present = cursor::has_custom_cursor_file();
        let active = self.is_effect_active();
        let mode = self.desired_system_cursor_mode();
        self.cursor_mgr.set_mode(mode, self.overlay.gpu_core());
        self.overlay.set_visible(active);

        if !active {
            self.blood.clear();
            self.overlay.present(
                &mut self.blood,
                self.cfg.droplet_scale(),
                None,
                self.cfg.blood_color,
            );
        } else {
            self.hand_phys.was_resting = false;
        }
    }

    fn set_blood_color(&mut self, color: BloodColor) {
        self.cfg.blood_color = color;
        self.tray.update_color(self.overlay.gpu_core(), color);
        self.sync_cursor_and_overlay();
        self.present_now();
    }

    fn current_hand_quad_size(&self) -> f32 {
        // Match baked hardware cursor size 1:1 so switching over menus/Start Menu has zero jump.
        self.cfg.cursor_size as f32
    }

    fn on_frame_tick(&mut self) {
        let now = unsafe { GetTickCount64() };
        let dt = ((now.saturating_sub(self.last_tick_ms)) as f32) / 1000.0;
        self.last_tick_ms = now;

        let events = drain_events();
        if !self.is_effect_active() {
            return;
        }

        let moved_pos = self.hand_phys.sync_cursor_pos();
        self.frame_counter = self.frame_counter.wrapping_add(1);

        // Every ~4 frames (~48ms), check if cursor is over Start Menu, Taskbar,
        // popup menus (#32768), XAML flyouts, other topmost windows, or Admin windows.
        if self.cfg.live_3d_hand && (self.frame_counter % 4 == 0) {
            let need_hw = cursor::should_use_hardware_cursor_at(
                (self.hand_phys.cursor_x, self.hand_phys.cursor_y),
                self.hwnd,
            );
            if need_hw != self.force_hardware_cursor {
                self.force_hardware_cursor = need_hw;
                let mode = self.desired_system_cursor_mode();
                self.cursor_mgr.set_mode(mode, self.overlay.gpu_core());
                self.hand_phys.was_resting = false;
                self.present_now();
            }
        }

        let quad_size = self.current_hand_quad_size();
        let wrist = gpu::wrist_offset_3d(quad_size, self.hand_phys.pitch, self.hand_phys.roll);

        for ev in events {
            match ev {
                MouseEvent::Move { x, y, time_ms } => {
                    self.blood.on_move(x, y, time_ms, wrist, self.cfg.intensity);
                }
                MouseEvent::Click { x, y } => {
                    self.hand_phys.trigger_click();
                    self.blood.on_click(x, y, wrist, self.cfg.intensity);
                }
            }
        }

        let hand_animated = self.hand_phys.step(dt);
        let blood_active = !self.blood.is_clean();
        if blood_active {
            self.blood.update(dt, self.overlay.bounds());
        }

        let show_live_hand = self.use_live_overlay_hand();
        if (blood_active || show_live_hand) && (self.frame_counter % 4 == 0) {
            self.overlay.keep_topmost();
        }
        if !blood_active && (!show_live_hand || (!moved_pos && !hand_animated)) {
            return;
        }

        self.present_now();
    }

    fn on_fullscreen_tick(&mut self) {
        let new_paused = if self.cfg.pause_fullscreen {
            fullscreen::is_fullscreen_app_active(self.hwnd)
        } else {
            false
        };
        if new_paused != self.fullscreen_paused {
            self.fullscreen_paused = new_paused;
            self.sync_cursor_and_overlay();
        }
    }

    fn on_command(&mut self, id: usize) {
        let mut save = true;
        match id {
            ID_TOGGLE_ENABLED => {
                self.cfg.enabled = !self.cfg.enabled;
                self.sync_cursor_and_overlay();
            }
            ID_TOGGLE_LIVE_3D => {
                self.cfg.live_3d_hand = !self.cfg.live_3d_hand;
                self.sync_cursor_and_overlay();
                self.present_now();
            }
            ID_TOGGLE_FULLSCREEN => {
                self.cfg.pause_fullscreen = !self.cfg.pause_fullscreen;
                self.on_fullscreen_tick();
            }
            ID_LANG_EN => self.cfg.language = Language::En,
            ID_LANG_RU => self.cfg.language = Language::Ru,
            ID_COLOR_BRIGHT_SCARLET => self.set_blood_color(BloodColor::BrightScarlet),
            ID_COLOR_SCARLET => self.set_blood_color(BloodColor::Scarlet),
            ID_COLOR_CRIMSON => self.set_blood_color(BloodColor::Crimson),
            ID_COLOR_VENOUS => self.set_blood_color(BloodColor::Venous),
            ID_COLOR_ZOMBIE_GREEN => self.set_blood_color(BloodColor::ZombieGreen),
            ID_INTENSITY_LOW => self.cfg.intensity = Intensity::Low,
            ID_INTENSITY_MEDIUM => self.cfg.intensity = Intensity::Medium,
            ID_INTENSITY_HIGH => self.cfg.intensity = Intensity::High,
            ID_SCALE_1 => {
                self.cfg.pixel_scale = 1;
                self.present_now();
            }
            ID_SCALE_2 => {
                self.cfg.pixel_scale = 2;
                self.present_now();
            }
            ID_SCALE_3 => {
                self.cfg.pixel_scale = 3;
                self.present_now();
            }
            ID_SIZE_96 => {
                self.cfg.cursor_size = 96;
                self.sync_cursor_and_overlay();
                self.present_now();
            }
            ID_SIZE_128 => {
                self.cfg.cursor_size = 128;
                self.sync_cursor_and_overlay();
                self.present_now();
            }
            ID_SIZE_160 => {
                self.cfg.cursor_size = 160;
                self.sync_cursor_and_overlay();
                self.present_now();
            }
            ID_WIPE_BLOOD => {
                save = false;
                self.blood.clear();
                self.present_now();
            }
            ID_EXIT => {
                self.cfg.save();
                self.cursor_mgr.restore();
                unsafe { PostQuitMessage(0) };
                return;
            }
            _ => save = false,
        }
        if save {
            self.cfg.save();
        }
    }
}

thread_local! {
    static APP: RefCell<Option<AppState>> = const { RefCell::new(None) };
}

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

unsafe extern "system" fn console_ctrl_handler(_ctrl_type: u32) -> BOOL {
    cursor::restore_system_cursors();
    0
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_TIMER => {
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    if wparam == TIMER_FRAME {
                        app.on_frame_tick();
                    } else if wparam == TIMER_FULLSCREEN {
                        app.on_fullscreen_tick();
                    }
                }
            });
            0
        }
        WM_TRAY_ICON => {
            let sub = lparam as u32;
            if sub == WM_RBUTTONUP {
                let snapshot = APP.with(|cell| {
                    if let Some(app) = cell.borrow_mut().as_mut() {
                        // Switch to Hardware3D cursor BEFORE opening the popup menu so the 3D hand
                        // always renders above the tray menu and all its submenus.
                        app.tray_menu_open = true;
                        let mode = app.desired_system_cursor_mode();
                        app.cursor_mgr.set_mode(mode, app.overlay.gpu_core());
                        app.present_now();
                        Some((app.hwnd, app.cfg.clone(), app.fullscreen_paused))
                    } else {
                        None
                    }
                });
                if let Some((hwnd, cfg, fullscreen_paused)) = snapshot {
                    tray::show_menu(hwnd, &cfg, fullscreen_paused);
                }
                APP.with(|cell| {
                    if let Some(app) = cell.borrow_mut().as_mut() {
                        app.tray_menu_open = false;
                        app.sync_cursor_and_overlay();
                        app.present_now();
                    }
                });
            } else if sub == WM_LBUTTONDBLCLK {
                APP.with(|cell| {
                    if let Some(app) = cell.borrow_mut().as_mut() {
                        app.on_command(ID_TOGGLE_ENABLED);
                    }
                });
            }
            0
        }
        WM_COMMAND => {
            let id = wparam & 0xFFFF;
            if id == ID_OPEN_CUSTOM {
                tray::open_custom_folder(hwnd);
            } else {
                APP.with(|cell| {
                    if let Some(app) = cell.borrow_mut().as_mut() {
                        app.on_command(id);
                    }
                });
            }
            0
        }
        WM_DISPLAYCHANGE => {
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    app.overlay.recreate_for_virtual_desktop();
                    app.hand_phys.was_resting = false;
                }
            });
            0
        }
        WM_ENDSESSION => {
            cursor::restore_system_cursors();
            0
        }
        WM_DESTROY => {
            KillTimer(hwnd, TIMER_FRAME);
            KillTimer(hwnd, TIMER_FULLSCREEN);
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn main() {
    std::panic::set_hook(Box::new(|info| {
        cursor::restore_system_cursors();
        eprintln!("CarmaCursor panic: {info}");
    }));

    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        SetConsoleCtrlHandler(Some(console_ctrl_handler), 1);

        let hinstance = GetModuleHandleW(null_mut());
        let class_name = wide("CarmaCursorDCompOverlay");

        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance,
            lpszClassName: class_name.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassW(&wc);

        let ex_style = WS_EX_NOREDIRECTIONBITMAP
            | WS_EX_LAYERED
            | WS_EX_TRANSPARENT
            | WS_EX_TOPMOST
            | WS_EX_TOOLWINDOW
            | WS_EX_NOACTIVATE;

        let hwnd = CreateWindowExW(
            ex_style,
            class_name.as_ptr(),
            class_name.as_ptr(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            null_mut(),
            null_mut(),
            hinstance,
            null_mut(),
        );
        if hwnd.is_null() {
            return;
        }

        let overlay = match OverlaySurface::new(hwnd) {
            Ok(o) => o,
            Err(err) => {
                eprintln!("Failed to initialize Direct3D 11 overlay: {err}");
                return;
            }
        };

        let cfg = Config::load();
        cursor::ensure_custom_dir();
        let tray = TrayIcon::new(hwnd, overlay.gpu_core(), cfg.blood_color);
        let mut hand_phys = HandPhysics::default();
        hand_phys.sync_cursor_pos();

        let mut app = AppState {
            hwnd,
            cfg,
            blood: BloodSim::default(),
            overlay,
            cursor_mgr: CursorManager::new(),
            tray,
            _mouse_hook: MouseHook::install(),
            hand_phys,
            force_hardware_cursor: false,
            tray_menu_open: false,
            custom_cursor_present: cursor::has_custom_cursor_file(),
            fullscreen_paused: false,
            last_tick_ms: GetTickCount64(),
            frame_counter: 0,
        };
        app.on_fullscreen_tick();
        app.sync_cursor_and_overlay();
        app.on_frame_tick();

        APP.with(|cell| {
            *cell.borrow_mut() = Some(app);
        });

        SetTimer(hwnd, TIMER_FRAME, 12, None);
        SetTimer(hwnd, TIMER_FULLSCREEN, 500, None);

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        APP.with(|cell| {
            if let Some(mut app) = cell.borrow_mut().take() {
                app.cfg.save();
                app.cursor_mgr.restore();
            }
        });
        cursor::restore_system_cursors();
    }
}
