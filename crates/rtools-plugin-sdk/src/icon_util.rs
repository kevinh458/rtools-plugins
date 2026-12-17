use cpui::Bitmap;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, GetObjectW, HBITMAP, SelectObject,
};
use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows_sys::Win32::UI::Shell::{
    SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_SMALLICON, SHGFI_USEFILEATTRIBUTES,
    SHGetFileInfoW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};

static ICON_CACHE: OnceLock<Mutex<HashMap<String, Option<Bitmap>>>> = OnceLock::new();
const PULSE_LOGO_PNG: &[u8] = include_bytes!("../assets/pulse-search.png");

fn cache() -> &'static Mutex<HashMap<String, Option<Bitmap>>> {
    ICON_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn ensure_com_init() {
    thread_local! {
        static COM_INIT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    COM_INIT.with(|init| {
        if !init.get() {
            unsafe {
                CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
            }
            init.set(true);
        }
    });
}

pub fn get_path_icon(path: &str) -> Option<Bitmap> {
    if path.is_empty() {
        return None;
    }
    let key = format!("path:{path}");
    if let Ok(g) = cache().lock()
        && let Some(cached) = g.get(&key)
    {
        return cached.clone();
    }
    ensure_com_init();
    let bmp = extract_shell_icon(path, 0, SHGFI_ICON | SHGFI_LARGEICON);
    if let Ok(mut g) = cache().lock() {
        if g.len() > 1000 {
            g.clear();
        }
        g.insert(key, bmp.clone());
    }
    bmp
}

pub fn get_file_icon_fast(path: &str, is_dir: bool) -> Option<Bitmap> {
    if is_dir {
        let key = "ext:__dir__".to_string();
        if let Ok(g) = cache().lock()
            && let Some(cached) = g.get(&key)
        {
            return cached.clone();
        }
        ensure_com_init();
        let bmp = extract_shell_icon(
            "folder",
            FILE_ATTRIBUTE_DIRECTORY,
            SHGFI_ICON | SHGFI_SMALLICON | SHGFI_USEFILEATTRIBUTES,
        );
        if let Ok(mut g) = cache().lock() {
            g.insert(key, bmp.clone());
        }
        return bmp;
    }

    let ext = Path::new(path)
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    if matches!(ext.as_str(), "exe" | "lnk" | "ico" | "msc" | "cpl") {
        return get_path_icon(path);
    }

    let key = format!("ext:.{ext}");
    if let Ok(g) = cache().lock()
        && let Some(cached) = g.get(&key)
    {
        return cached.clone();
    }
    ensure_com_init();
    let dummy = if ext.is_empty() {
        "file".to_string()
    } else {
        format!("file.{ext}")
    };
    let bmp = extract_shell_icon(
        &dummy,
        FILE_ATTRIBUTE_NORMAL,
        SHGFI_ICON | SHGFI_SMALLICON | SHGFI_USEFILEATTRIBUTES,
    );
    if let Ok(mut g) = cache().lock() {
        if g.len() > 1000 {
            g.clear();
        }
        g.insert(key, bmp.clone());
    }
    bmp
}

pub fn get_plugin_bitmap(plugin_id: &str) -> Bitmap {
    let key = format!("plugin:{plugin_id}");
    if let Ok(g) = cache().lock()
        && let Some(Some(bmp)) = g.get(&key)
    {
        return bmp.clone();
    }

    let bmp = match plugin_id {
        "pulse-search" => Bitmap::from_png(PULSE_LOGO_PNG)
            .unwrap_or_else(|_| Bitmap::from_rgba(64, 64, render_store_cube_icon(64)).unwrap()),
        "remote-desktop" => Bitmap::from_rgba(64, 64, render_remote_monitor_icon(64)).unwrap(),
        "json-editor" => Bitmap::from_rgba(64, 64, render_json_braces_icon(64)).unwrap(),
        "screen-recorder" => Bitmap::from_rgba(64, 64, render_camera_rec_icon(64)).unwrap(),
        "hosts-switcher" => Bitmap::from_rgba(64, 64, render_hosts_globe_icon(64)).unwrap(),
        "kill-process" => Bitmap::from_rgba(64, 64, render_kill_process_icon(64)).unwrap(),
        "secret-reader" => Bitmap::from_rgba(64, 64, render_secret_reader_icon(64)).unwrap(),
        _ => Bitmap::from_rgba(64, 64, render_store_cube_icon(64)).unwrap(),
    };

    if let Ok(mut g) = cache().lock() {
        g.insert(key, Some(bmp.clone()));
    }
    bmp
}

fn sample_icon<F>(size: u32, shader: F) -> Vec<u8>
where
    F: Fn(f32, f32) -> Option<(f32, f32, f32, f32)>,
{
    let s = size as f32;
    let mut out = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let (mut r, mut g, mut b, mut a) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for sy in 0..2 {
                for sx in 0..2 {
                    let nx = (x as f32 + (sx as f32 + 0.5) * 0.5) / s;
                    let ny = (y as f32 + (sy as f32 + 0.5) * 0.5) / s;
                    if let Some((cr, cg, cb, ca)) = shader(nx, ny) {
                        r += cr * ca;
                        g += cg * ca;
                        b += cb * ca;
                        a += ca;
                    }
                }
            }
            let idx = ((y * size + x) * 4) as usize;
            if a > 0.001 {
                out[idx] = (r / a).round().clamp(0.0, 255.0) as u8;
                out[idx + 1] = (g / a).round().clamp(0.0, 255.0) as u8;
                out[idx + 2] = (b / a).round().clamp(0.0, 255.0) as u8;
                out[idx + 3] = ((a / 4.0) * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

fn render_remote_monitor_icon(size: u32) -> Vec<u8> {
    sample_icon(size, |nx, ny| {
        let gdist = ((nx - 0.78).powi(2) + (ny - 0.78).powi(2)).sqrt();
        if gdist <= 0.18 {
            let in_arr = ((ny - 0.74).abs() <= 0.025 && (0.68..=0.86).contains(&nx))
                || ((ny - 0.82).abs() <= 0.025 && (0.70..=0.88).contains(&nx));
            return Some(if in_arr {
                (255.0, 255.0, 255.0, 1.0)
            } else {
                (34.0, 197.0, 94.0, 1.0)
            });
        }
        let in_bezel = in_rrect(nx, ny, 0.06, 0.10, 0.84, 0.58, 0.08);
        let in_screen = in_rrect(nx, ny, 0.12, 0.16, 0.72, 0.45, 0.04);
        let in_neck = (0.41..=0.55).contains(&nx) && (0.68..=0.81).contains(&ny);
        let in_base = in_rrect(nx, ny, 0.26, 0.79, 0.44, 0.09, 0.04);
        if in_screen {
            let t = ((nx + ny) * 0.55).clamp(0.0, 1.0);
            Some((24.0 + 36.0 * t, 144.0 - 20.0 * t, 255.0 - 15.0 * t, 1.0))
        } else if in_bezel {
            Some((203.0, 213.0, 225.0, 1.0))
        } else if in_neck || in_base {
            Some((148.0, 163.0, 184.0, 1.0))
        } else {
            None
        }
    })
}

fn render_json_braces_icon(size: u32) -> Vec<u8> {
    sample_icon(size, |nx, ny| {
        let mx = if nx <= 0.5 { nx } else { 1.0 - nx };
        let d1 = ((nx - 0.42).powi(2) + (ny - 0.50).powi(2)).sqrt();
        let d2 = ((nx - 0.58).powi(2) + (ny - 0.50).powi(2)).sqrt();
        if d1 <= 0.065 || d2 <= 0.065 {
            return Some((253.0, 224.0, 71.0, 1.0));
        }
        let upper_stem = in_rrect(mx, ny, 0.21, 0.14, 0.13, 0.30, 0.05);
        let lower_stem = in_rrect(mx, ny, 0.21, 0.56, 0.13, 0.30, 0.05);
        let top_hook = in_rrect(mx, ny, 0.23, 0.10, 0.21, 0.12, 0.05);
        let bot_hook = in_rrect(mx, ny, 0.23, 0.78, 0.21, 0.12, 0.05);
        let mid_dx = (mx - 0.14).abs();
        let mid_dy = (ny - 0.50).abs();
        let in_notch = mx >= 0.07 && mx <= 0.31 && mid_dy <= 0.14 && (mid_dx + mid_dy * 1.1) <= 0.18;
        if upper_stem || lower_stem || top_hook || bot_hook || in_notch {
            let t = ny.clamp(0.0, 1.0);
            Some((245.0 - 20.0 * t, 158.0 - 45.0 * t, 11.0 + 6.0 * t, 1.0))
        } else {
            None
        }
    })
}

fn render_camera_rec_icon(size: u32) -> Vec<u8> {
    sample_icon(size, |nx, ny| {
        let in_body = in_rrect(nx, ny, 0.07, 0.22, 0.58, 0.56, 0.12);
        let lens_half_h = 0.11 + ((nx - 0.64).max(0.0) / 0.28) * 0.17;
        let in_lens = (0.64..=0.92).contains(&nx) && (ny - 0.50).abs() <= lens_half_h;
        if in_body {
            let rd = ((nx - 0.36).powi(2) + (ny - 0.50).powi(2)).sqrt();
            if rd <= 0.11 {
                return Some((255.0, 255.0, 255.0, 1.0));
            }
            let t = ny.clamp(0.0, 1.0);
            Some((244.0 - 30.0 * t, 63.0 - 22.0 * t, 94.0 - 20.0 * t, 1.0))
        } else if in_lens {
            Some((225.0, 29.0, 72.0, 1.0))
        } else {
            None
        }
    })
}

fn render_hosts_globe_icon(size: u32) -> Vec<u8> {
    sample_icon(size, |nx, ny| {
        let dx = nx - 0.50;
        let dy = ny - 0.50;
        let dist = (dx * dx + dy * dy).sqrt();
        if dist > 0.43 {
            return None;
        }
        let ring_outer = dist >= 0.365;
        let eq = (ny - 0.50).abs() <= 0.032;
        let meridian = ((dx / 0.22).powi(2) + (dy / 0.40).powi(2) - 1.0).abs() <= 0.22;
        let lat_top = (ny - 0.30).abs() <= 0.026 && dx.abs() <= 0.34;
        let lat_bot = (ny - 0.70).abs() <= 0.026 && dx.abs() <= 0.34;
        if ring_outer || eq || meridian || lat_top || lat_bot {
            Some((236.0, 253.0, 245.0, 1.0))
        } else {
            let t = ny.clamp(0.0, 1.0);
            Some((16.0 - 6.0 * t, 185.0 - 35.0 * t, 129.0 - 25.0 * t, 1.0))
        }
    })
}

fn render_kill_process_icon(size: u32) -> Vec<u8> {
    sample_icon(size, |nx, ny| {
        let dx = (nx - 0.50).abs();
        let dy = (ny - 0.50).abs();
        let in_oct = dx <= 0.43 && dy <= 0.43 && (dx + dy) <= 0.66;
        if !in_oct {
            return None;
        }
        let d1 = ((nx - 0.50) - (ny - 0.50)).abs();
        let d2 = ((nx - 0.50) + (ny - 0.50)).abs();
        let in_x = dx <= 0.22 && dy <= 0.22 && (d1 <= 0.075 || d2 <= 0.075);
        if in_x {
            Some((255.0, 255.0, 255.0, 1.0))
        } else {
            let t = ny.clamp(0.0, 1.0);
            Some((239.0 - 25.0 * t, 68.0 - 24.0 * t, 68.0 - 18.0 * t, 1.0))
        }
    })
}

fn render_secret_reader_icon(size: u32) -> Vec<u8> {
    sample_icon(size, |nx, ny| {
        let in_ribbon = (0.64..=0.77).contains(&nx)
            && ny >= 0.08
            && ny <= 0.44
            && !(ny > 0.35 && ((nx - 0.705).abs() < (ny - 0.35) * 0.75));
        if in_ribbon {
            let t = ny.clamp(0.0, 1.0);
            return Some((251.0 - 16.0 * t, 191.0 - 46.0 * t, 36.0 - 14.0 * t, 1.0));
        }
        let left_cover = in_rrect(nx, ny, 0.06, 0.17, 0.43, 0.69, 0.08);
        let right_cover = in_rrect(nx, ny, 0.51, 0.17, 0.43, 0.69, 0.08);
        let spine = in_rrect(nx, ny, 0.45, 0.21, 0.10, 0.65, 0.04);
        let left_page = in_rrect(nx, ny, 0.11, 0.22, 0.36, 0.57, 0.04);
        let right_page = in_rrect(nx, ny, 0.53, 0.22, 0.36, 0.57, 0.04);
        if left_page || right_page {
            let in_left_lines = left_page
                && (0.16..=0.41).contains(&nx)
                && ((0.33..=0.37).contains(&ny)
                    || (0.45..=0.49).contains(&ny)
                    || (0.57..=0.61).contains(&ny)
                    || ((0.16..=0.33).contains(&nx) && (0.68..=0.72).contains(&ny)));
            let in_right_lines = right_page
                && (0.59..=0.84).contains(&nx)
                && ((0.48..=0.52).contains(&ny)
                    || (0.59..=0.63).contains(&ny)
                    || ((0.59..=0.77).contains(&nx) && (0.69..=0.73).contains(&ny)));
            if in_left_lines || in_right_lines {
                return Some((100.0, 116.0, 139.0, 1.0));
            }
            let shade = if left_page { 248.0 } else { 241.0 };
            return Some((shade, shade + 2.0, 252.0, 1.0));
        }
        if left_cover || right_cover || spine {
            let t = (nx * 0.4 + ny * 0.6).clamp(0.0, 1.0);
            if spine && !left_cover && !right_cover {
                return Some((15.0, 118.0, 110.0, 1.0));
            }
            return Some((13.0 + 18.0 * t, 148.0 - 26.0 * t, 136.0 + 30.0 * t, 1.0));
        }
        None
    })
}

fn render_store_cube_icon(size: u32) -> Vec<u8> {
    sample_icon(size, |nx, ny| {
        let cx = nx - 0.50;
        let cy = ny - 0.50;
        if cx.abs() > 0.40 || cy < -0.43 || cy > 0.43 {
            return None;
        }
        let roof_limit = -0.43 + cx.abs() * 0.52;
        let floor_limit = 0.43 - cx.abs() * 0.52;
        if cy < roof_limit || cy > floor_limit {
            return None;
        }
        let mid_y = -0.02 + cx.abs() * 0.52;
        if cy < mid_y {
            Some((167.0, 139.0, 250.0, 1.0))
        } else if cx < 0.0 {
            Some((124.0, 58.0, 237.0, 1.0))
        } else {
            Some((79.0, 70.0, 229.0, 1.0))
        }
    })
}

fn in_rrect(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, r: f32) -> bool {
    if px < x || px > x + w || py < y || py > y + h {
        return false;
    }
    let rx = if px < x + r {
        (x + r) - px
    } else if px > x + w - r {
        px - (x + w - r)
    } else {
        0.0
    };
    let ry = if py < y + r {
        (y + r) - py
    } else if py > y + h - r {
        py - (y + h - r)
    } else {
        0.0
    };
    rx * rx + ry * ry <= r * r
}

fn extract_shell_icon(target: &str, file_attrs: u32, flags: u32) -> Option<Bitmap> {
    let wide: Vec<u16> = OsStr::new(target)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut info: SHFILEINFOW = unsafe { std::mem::zeroed() };
    let res = unsafe {
        SHGetFileInfoW(
            wide.as_ptr(),
            file_attrs,
            &mut info,
            std::mem::size_of::<SHFILEINFOW>() as u32,
            flags,
        )
    };
    if res == 0 || info.hIcon.is_null() {
        return None;
    }
    let bmp = hicon_to_bitmap(info.hIcon);
    unsafe {
        DestroyIcon(info.hIcon);
    }
    bmp
}

fn hicon_to_bitmap(hicon: HICON) -> Option<Bitmap> {
    let mut icon_info: ICONINFO = unsafe { std::mem::zeroed() };
    if unsafe { GetIconInfo(hicon, &mut icon_info) } == 0 {
        return None;
    }
    let color_bmp = icon_info.hbmColor;
    let mask_bmp = icon_info.hbmMask;
    let result = if !color_bmp.is_null() {
        read_hbitmap_rgba(color_bmp, mask_bmp)
    } else {
        None
    };
    unsafe {
        if !color_bmp.is_null() {
            DeleteObject(color_bmp as _);
        }
        if !mask_bmp.is_null() {
            DeleteObject(mask_bmp as _);
        }
    }
    result
}

fn read_hbitmap_rgba(color_bmp: HBITMAP, mask_bmp: HBITMAP) -> Option<Bitmap> {
    let mut bm: BITMAP = unsafe { std::mem::zeroed() };
    let got = unsafe {
        GetObjectW(
            color_bmp as _,
            std::mem::size_of::<BITMAP>() as i32,
            &mut bm as *mut _ as *mut _,
        )
    };
    if got == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 {
        return None;
    }
    let w = bm.bmWidth as u32;
    let h = bm.bmHeight as u32;
    let mut bi: BITMAPINFO = unsafe { std::mem::zeroed() };
    bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bi.bmiHeader.biWidth = bm.bmWidth;
    bi.bmiHeader.biHeight = -bm.bmHeight;
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    bi.bmiHeader.biCompression = BI_RGB;

    let mut bgra = vec![0u8; (w * h * 4) as usize];
    let hdc = unsafe { CreateCompatibleDC(std::ptr::null_mut()) };
    if hdc.is_null() {
        return None;
    }
    let old = unsafe { SelectObject(hdc, color_bmp as _) };
    let lines = unsafe {
        GetDIBits(
            hdc,
            color_bmp,
            0,
            h,
            bgra.as_mut_ptr() as *mut _,
            &mut bi,
            DIB_RGB_COLORS,
        )
    };
    unsafe {
        SelectObject(hdc, old);
    }
    if lines == 0 {
        unsafe {
            DeleteDC(hdc);
        }
        return None;
    }

    let has_alpha = bgra.chunks_exact(4).any(|px| px[3] != 0);
    let mut rgba = vec![0u8; bgra.len()];
    if has_alpha {
        for (src, dst) in bgra.chunks_exact(4).zip(rgba.chunks_exact_mut(4)) {
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
            dst[3] = src[3];
        }
    } else if !mask_bmp.is_null() {
        let mut mask_bgra = vec![0u8; (w * h * 4) as usize];
        let old2 = unsafe { SelectObject(hdc, mask_bmp as _) };
        let mlines = unsafe {
            GetDIBits(
                hdc,
                mask_bmp,
                0,
                h,
                mask_bgra.as_mut_ptr() as *mut _,
                &mut bi,
                DIB_RGB_COLORS,
            )
        };
        unsafe {
            SelectObject(hdc, old2);
        }
        for ((src, msk), dst) in bgra
            .chunks_exact(4)
            .zip(mask_bgra.chunks_exact(4))
            .zip(rgba.chunks_exact_mut(4))
        {
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
            dst[3] = if mlines > 0 && msk[0] == 255 { 0 } else { 255 };
        }
    } else {
        for (src, dst) in bgra.chunks_exact(4).zip(rgba.chunks_exact_mut(4)) {
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
            dst[3] = 255;
        }
    }
    unsafe {
        DeleteDC(hdc);
    }
    Bitmap::from_rgba(w, h, rgba)
}
