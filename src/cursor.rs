use std::ffi::OsStr;
use std::fs::{self, File};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ACCESS_DENIED, HWND, POINT};
use windows_sys::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, GetDC, ReleaseDC, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS, HBITMAP,
};
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_INFORMATION};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, DestroyCursor, GetAncestor, GetClassNameW, GetWindowLongW,
    GetWindowThreadProcessId, LoadImageW, SetSystemCursor, SystemParametersInfoW, WindowFromPoint,
    GA_ROOT, GWL_EXSTYLE, HCURSOR, HICON, ICONINFO, IMAGE_CURSOR, LR_LOADFROMFILE, OCR_APPSTARTING,
    OCR_CROSS, OCR_HAND, OCR_IBEAM, OCR_NO, OCR_NORMAL, OCR_SIZEALL, OCR_SIZENESW, OCR_SIZENS,
    OCR_SIZENWSE, OCR_SIZEWE, OCR_UP, OCR_WAIT, SPI_SETCURSORS, WS_EX_TOPMOST,
};

use crate::config::BloodColor;
use crate::gpu::GpuCore;

pub fn custom_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("custom")))
        .unwrap_or_else(|| PathBuf::from("custom"))
}

pub fn has_custom_cursor_file() -> bool {
    let dir = custom_dir();
    dir.join("cursor.cur").is_file() || dir.join("cursor.png").is_file()
}

pub fn ensure_custom_dir() -> PathBuf {
    let dir = custom_dir();
    let _ = fs::create_dir_all(&dir);
    let readme = dir.join("README.txt");
    if !readme.exists() {
        let text = concat!(
            "CarmaCursor — Custom Cursor / Пользовательский курсор\r\n",
            "=====================================================\r\n",
            "\r\n",
            "[EN]\r\n",
            "By default, CarmaCursor uses a procedural 3D severed hand model (Direct3D 11).\r\n",
            "To override it with your own image, place one of these files in this folder:\r\n",
            "  - cursor.cur  (priority, standard Windows cursor)\r\n",
            "  - cursor.png  (PNG image with transparency)\r\n",
            "\r\n",
            "Then switch cursor size or restart CarmaCursor.\r\n",
            "\r\n",
            "[RU]\r\n",
            "По умолчанию используется процедурная 3D-модель отрубленной руки (Direct3D 11).\r\n",
            "Если хотите заменить её своим изображением, положите в эту папку один из файлов:\r\n",
            "  - cursor.cur  (приоритетный, стандартный курсор Windows)\r\n",
            "  - cursor.png  (изображение PNG с прозрачностью)\r\n",
            "\r\n",
            "Затем переключите размер курсора или перезапустите CarmaCursor.\r\n",
        );
        let _ = fs::write(&readme, text);
    }
    dir
}

pub fn restore_system_cursors() {
    unsafe {
        SystemParametersInfoW(SPI_SETCURSORS, 0, null_mut(), 0);
    }
}

pub fn create_hcursor_from_rgba(
    rgba: &[u8],
    width: u32,
    height: u32,
    hot_x: u32,
    hot_y: u32,
) -> Option<HCURSOR> {
    create_icon_or_cursor_from_rgba(rgba, width, height, false, hot_x, hot_y)
}

pub fn create_tray_icon_from_rgba(rgba: &[u8], width: u32, height: u32) -> Option<HICON> {
    create_icon_or_cursor_from_rgba(rgba, width, height, true, 0, 0)
}

fn create_transparent_cursor() -> Option<HCURSOR> {
    // 32x32 completely transparent cursor so only the live D3D11 3D hand is visible
    let rgba = vec![0u8; 32 * 32 * 4];
    create_hcursor_from_rgba(&rgba, 32, 32, 0, 0)
}

fn create_icon_or_cursor_from_rgba(
    rgba: &[u8],
    width: u32,
    height: u32,
    is_icon: bool,
    hot_x: u32,
    hot_y: u32,
) -> Option<HICON> {
    if width == 0 || height == 0 || rgba.len() != (width * height * 4) as usize {
        return None;
    }

    unsafe {
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32), // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [std::mem::zeroed()],
        };

        let mut bits: *mut std::ffi::c_void = null_mut();
        let hdc = GetDC(null_mut());
        let hbm_color: HBITMAP =
            CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        ReleaseDC(null_mut(), hdc);

        if hbm_color.is_null() || bits.is_null() {
            if !hbm_color.is_null() {
                DeleteObject(hbm_color);
            }
            return None;
        }

        let dst = std::slice::from_raw_parts_mut(bits as *mut u8, (width * height * 4) as usize);
        for (s, d) in rgba.chunks_exact(4).zip(dst.chunks_exact_mut(4)) {
            d[0] = s[2]; // B
            d[1] = s[1]; // G
            d[2] = s[0]; // R
            d[3] = s[3]; // A
        }

        // For 32bpp alpha cursors, AND mask should be 0 where opaque/alpha-blended,
        // and 0xFF when fully transparent so older Win32 paths never invert pixels.
        let mask_stride = (((width + 15) / 16) * 2) as usize;
        let mut mask_bytes = vec![0xFFu8; mask_stride * (height as usize)];
        for y in 0..height as usize {
            for x in 0..width as usize {
                let a = rgba[(y * width as usize + x) * 4 + 3];
                if a > 0 {
                    let byte_idx = y * mask_stride + (x / 8);
                    let bit = 7 - (x % 8);
                    mask_bytes[byte_idx] &= !(1u8 << bit);
                }
            }
        }

        let hbm_mask: HBITMAP = CreateBitmap(
            width as i32,
            height as i32,
            1,
            1,
            mask_bytes.as_ptr() as *const _,
        );
        if hbm_mask.is_null() {
            DeleteObject(hbm_color);
            return None;
        }

        let ii = ICONINFO {
            fIcon: if is_icon { 1 } else { 0 },
            xHotspot: hot_x,
            yHotspot: hot_y,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };

        let handle = CreateIconIndirect(&ii);
        DeleteObject(hbm_mask);
        DeleteObject(hbm_color);

        if handle.is_null() {
            None
        } else {
            Some(handle)
        }
    }
}

fn to_wide_null(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

fn load_custom_cur(path: &Path, size: u32) -> Option<HCURSOR> {
    if !path.is_file() {
        return None;
    }
    let wide = to_wide_null(path.as_os_str());
    unsafe {
        let handle = LoadImageW(
            null_mut(),
            wide.as_ptr(),
            IMAGE_CURSOR,
            size as i32,
            size as i32,
            LR_LOADFROMFILE,
        );
        if handle.is_null() {
            None
        } else {
            Some(handle)
        }
    }
}

fn load_custom_png(path: &Path, target_size: u32) -> Option<HCURSOR> {
    let file = File::open(path).ok()?;
    let mut decoder = png::Decoder::new(file);
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let src_w = info.width;
    let src_h = info.height;
    let bytes = &buf[..info.buffer_size()];

    let rgba = match info.color_type {
        png::ColorType::Rgba => bytes.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((src_w * src_h * 4) as usize);
            for c in bytes.chunks_exact(3) {
                out.extend_from_slice(&[c[0], c[1], c[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity((src_w * src_h * 4) as usize);
            for c in bytes.chunks_exact(2) {
                out.extend_from_slice(&[c[0], c[0], c[0], c[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity((src_w * src_h * 4) as usize);
            for &g in bytes {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        png::ColorType::Indexed => return None,
    };

    let scaled = if src_w == target_size && src_h == target_size {
        rgba
    } else {
        resize_bilinear(&rgba, src_w, src_h, target_size, target_size)
    };

    let (hx, hy) = find_hotspot(&scaled, target_size, target_size);
    create_hcursor_from_rgba(&scaled, target_size, target_size, hx, hy)
}

fn resize_bilinear(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    let mut dst = vec![0u8; (dw * dh * 4) as usize];
    for y in 0..dh {
        let fy = (y as f32 + 0.5) * (sh as f32 / dh as f32) - 0.5;
        let y0 = fy.floor().clamp(0.0, (sh - 1) as f32) as u32;
        let y1 = (y0 + 1).min(sh - 1);
        let wy = (fy - y0 as f32).clamp(0.0, 1.0);
        for x in 0..dw {
            let fx = (x as f32 + 0.5) * (sw as f32 / dw as f32) - 0.5;
            let x0 = fx.floor().clamp(0.0, (sw - 1) as f32) as u32;
            let x1 = (x0 + 1).min(sw - 1);
            let wx = (fx - x0 as f32).clamp(0.0, 1.0);

            let p00 = ((y0 * sw + x0) * 4) as usize;
            let p10 = ((y0 * sw + x1) * 4) as usize;
            let p01 = ((y1 * sw + x0) * 4) as usize;
            let p11 = ((y1 * sw + x1) * 4) as usize;
            let d_idx = ((y * dw + x) * 4) as usize;

            for c in 0..4 {
                let top = src[p00 + c] as f32 * (1.0 - wx) + src[p10 + c] as f32 * wx;
                let bot = src[p01 + c] as f32 * (1.0 - wx) + src[p11 + c] as f32 * wx;
                dst[d_idx + c] = (top * (1.0 - wy) + bot * wy).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    dst
}

fn find_hotspot(rgba: &[u8], w: u32, h: u32) -> (u32, u32) {
    for y in 0..h {
        for x in 0..w {
            let idx = ((y * w + x) * 4 + 3) as usize;
            if rgba[idx] > 32 {
                return (x, y);
            }
        }
    }
    (0, 0)
}

pub fn load_tray_icon(gpu: &GpuCore, color: BloodColor) -> Option<HICON> {
    let (rgba, _) = gpu.bake_hand_rgba(32, color).ok()?;
    create_tray_icon_from_rgba(&rgba, 32, 32)
}

/// All standard Windows cursor slots replaced while Live 3D overlay is active,
/// preventing browser links (`OCR_HAND`), text fields (`OCR_IBEAM`), spinners, etc.
/// from drawing a second cursor on top of our 3D severed hand.
const ALL_SYSTEM_CURSORS: &[u32] = &[
    OCR_NORMAL,
    OCR_IBEAM,
    OCR_WAIT,
    OCR_CROSS,
    OCR_UP,
    OCR_SIZENWSE,
    OCR_SIZENESW,
    OCR_SIZEWE,
    OCR_SIZENS,
    OCR_SIZEALL,
    OCR_NO,
    OCR_HAND,
    OCR_APPSTARTING,
];

/// Primary pointer slots replaced with our GPU-baked 3D hand in Hardware3D mode
/// (used over Start Menu, Taskbar, popup menus, and elevated Admin windows).
const HARDWARE_3D_CURSORS: &[u32] = &[
    OCR_NORMAL,
    OCR_HAND,
    OCR_IBEAM,
    OCR_APPSTARTING,
    OCR_WAIT,
    OCR_CROSS,
    OCR_NO,
    OCR_SIZEALL,
];

/// Detects if the window beneath `pt` can cover our non-elevated topmost overlay:
/// - Elevated (Admin) windows (Windows UIPI)
/// - Start Menu, Search, Taskbar, Action Center, XAML flyouts
/// - Win32 popup menus & submenus (`#32768`), tooltips, or any other `WS_EX_TOPMOST` window
pub fn should_use_hardware_cursor_at(pt: (i32, i32), overlay_hwnd: HWND) -> bool {
    unsafe {
        let hwnd = WindowFromPoint(POINT { x: pt.0, y: pt.1 });
        if hwnd.is_null() {
            return false;
        }
        let root = GetAncestor(hwnd, GA_ROOT);
        let target = if root.is_null() { hwnd } else { root };
        if target == overlay_hwnd {
            return false;
        }

        // Check both the direct hit window and its root for topmost / menu / shell classes
        for &w in &[hwnd, target] {
            if w.is_null() || w == overlay_hwnd {
                continue;
            }
            let ex = GetWindowLongW(w, GWL_EXSTYLE) as u32;
            if (ex & WS_EX_TOPMOST) != 0 {
                return true;
            }

            let mut class_buf = [0u16; 64];
            let len = GetClassNameW(w, class_buf.as_mut_ptr(), class_buf.len() as i32);
            if len > 0 {
                let name = String::from_utf16_lossy(&class_buf[..len as usize]);
                if matches!(
                    name.as_str(),
                    "#32768"
                        | "Shell_TrayWnd"
                        | "Shell_SecondaryTrayWnd"
                        | "Windows.UI.Core.CoreWindow"
                        | "NotifyIconOverflowWindow"
                        | "Xaml_WindowedPopupClass"
                        | "TopLevelWindowForOverflowXamlIsland"
                        | "TaskListThumbnailWnd"
                        | "MultitaskingViewFrame"
                        | "ForegroundStaging"
                        | "tooltips_class32"
                ) {
                    return true;
                }
            }
        }

        let mut pid: u32 = 0;
        GetWindowThreadProcessId(target, &mut pid);
        if pid <= 4 {
            return false;
        }
        let hproc = OpenProcess(PROCESS_QUERY_INFORMATION, 0, pid);
        if hproc.is_null() {
            GetLastError() == ERROR_ACCESS_DENIED
        } else {
            CloseHandle(hproc);
            false
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemCursorMode {
    /// Normal Windows arrow restored.
    DefaultWindows,
    /// Hardware HCURSOR baked from our 3D hand shader (or custom PNG/CUR).
    Hardware3D { size: u32, color: BloodColor },
    /// Transparent HCURSOR so the live D3D11 3D tilting/clicking overlay hand shows with no double-image.
    HiddenForLiveOverlay,
}

pub struct CursorManager {
    mode: SystemCursorMode,
    baked_cache: Option<((u32, BloodColor), Vec<u8>, (u32, u32))>,
}

impl Default for CursorManager {
    fn default() -> Self {
        Self::new()
    }
}

impl CursorManager {
    pub fn new() -> Self {
        Self {
            mode: SystemCursorMode::DefaultWindows,
            baked_cache: None,
        }
    }

    pub fn set_mode(&mut self, target: SystemCursorMode, gpu: &GpuCore) {
        if self.mode == target {
            return;
        }
        match target {
            SystemCursorMode::DefaultWindows => {
                self.restore();
            }
            SystemCursorMode::HiddenForLiveOverlay => {
                let mut any_ok = false;
                for &ocr_id in ALL_SYSTEM_CURSORS {
                    if let Some(hcur) = create_transparent_cursor() {
                        unsafe {
                            if SetSystemCursor(hcur, ocr_id) != 0 {
                                any_ok = true;
                            } else {
                                DestroyCursor(hcur);
                            }
                        }
                    }
                }
                if any_ok {
                    self.mode = target;
                }
            }
            SystemCursorMode::Hardware3D { size, color } => {
                // First restore non-pointer resize cursors if coming from HiddenForLiveOverlay,
                // then populate all primary pointer slots with our 3D hand HCURSOR.
                if self.mode == SystemCursorMode::HiddenForLiveOverlay {
                    restore_system_cursors();
                }
                let mut any_ok = false;
                for &ocr_id in HARDWARE_3D_CURSORS {
                    if let Some(hcur) = self.load_or_bake_3d_cursor(size, color, gpu) {
                        unsafe {
                            if SetSystemCursor(hcur, ocr_id) != 0 {
                                any_ok = true;
                            } else {
                                DestroyCursor(hcur);
                            }
                        }
                    }
                }
                if any_ok {
                    self.mode = target;
                }
            }
        }
    }

    fn load_or_bake_3d_cursor(
        &mut self,
        cursor_size: u32,
        color: BloodColor,
        gpu: &GpuCore,
    ) -> Option<HCURSOR> {
        let dir = custom_dir();
        let hw_size = cursor_size;
        if let Some(c) = load_custom_cur(&dir.join("cursor.cur"), hw_size) {
            return Some(c);
        }
        if let Some(c) = load_custom_png(&dir.join("cursor.png"), hw_size) {
            return Some(c);
        }

        let need_bake = match &self.baked_cache {
            Some((cached_key, _, _)) => *cached_key != (hw_size, color),
            None => true,
        };
        if need_bake {
            if let Ok((rgba, hotspot)) = gpu.bake_hand_rgba(hw_size, color) {
                self.baked_cache = Some(((hw_size, color), rgba, hotspot));
            }
        }

        if let Some(((sz, _), ref rgba, (hx, hy))) = self.baked_cache {
            create_hcursor_from_rgba(rgba, sz, sz, hx, hy)
        } else {
            None
        }
    }

    pub fn restore(&mut self) {
        if self.mode != SystemCursorMode::DefaultWindows {
            restore_system_cursors();
            self.mode = SystemCursorMode::DefaultWindows;
        }
    }
}

impl Drop for CursorManager {
    fn drop(&mut self) {
        self.restore();
    }
}
