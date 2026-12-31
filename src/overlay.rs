use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SetWindowPos, ShowWindow, HWND_TOPMOST, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SW_HIDE, SW_SHOWNA,
};

use crate::blood::BloodSim;
use crate::config::BloodColor;
use crate::gpu::{GpuCore, GpuOverlay, HandPose};

pub struct OverlaySurface {
    hwnd: HWND,
    gpu: GpuOverlay,
    visible: bool,
}

impl OverlaySurface {
    pub fn new(hwnd: HWND) -> Result<Self, String> {
        let (vx, vy, vw, vh) = virtual_screen_rect();
        unsafe {
            SetWindowPos(hwnd, HWND_TOPMOST, vx, vy, vw, vh, SWP_NOACTIVATE);
        }
        let gpu = GpuOverlay::new(hwnd, vx, vy, vw, vh)?;
        Ok(Self {
            hwnd,
            gpu,
            visible: false,
        })
    }

    pub fn gpu_core(&self) -> &GpuCore {
        &self.gpu.core
    }

    pub fn bounds(&self) -> (i32, i32, i32, i32) {
        self.gpu.bounds()
    }

    pub fn recreate_for_virtual_desktop(&mut self) {
        let (vx, vy, vw, vh) = virtual_screen_rect();
        unsafe {
            SetWindowPos(self.hwnd, HWND_TOPMOST, vx, vy, vw, vh, SWP_NOACTIVATE);
        }
        self.gpu.resize(vx, vy, vw, vh);
    }

    pub fn keep_topmost(&self) {
        if !self.visible {
            return;
        }
        unsafe {
            SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    pub fn set_visible(&mut self, visible: bool) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        unsafe {
            ShowWindow(self.hwnd, if visible { SW_SHOWNA } else { SW_HIDE });
        }
        if visible {
            self.keep_topmost();
        }
    }

    pub fn present(
        &mut self,
        blood: &mut BloodSim,
        droplet_scale: f32,
        hand: Option<&HandPose>,
        blood_color: BloodColor,
    ) {
        if !self.visible {
            return;
        }
        let (vx, vy, vw, vh) = self.gpu.bounds();
        let (capsules, blood_bounds) = blood.build_gpu_capsules(vx, vy, vw, vh, droplet_scale);
        self.gpu
            .render_frame(capsules, blood_bounds, hand, blood_color);
    }
}

fn virtual_screen_rect() -> (i32, i32, i32, i32) {
    unsafe {
        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1);
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1);
        (vx, vy, vw, vh)
    }
}
