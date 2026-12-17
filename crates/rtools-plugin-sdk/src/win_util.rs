use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;

use windows_sys::Win32::Foundation::{BOOL, CloseHandle, HWND, LPARAM, RECT};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_TRANSITIONS_FORCEDISABLED, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
};
use windows_sys::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThreadId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, SetActiveWindow,
    SetFocus,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, BringWindowToTop, EnumWindows, GWL_EXSTYLE,
    GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, HWND_NOTOPMOST, HWND_TOPMOST, IsIconic, IsWindowVisible, SW_RESTORE,
    SWP_NOMOVE, SWP_NOSIZE, SetForegroundWindow, SetWindowPos, ShowWindow, WS_EX_TOOLWINDOW,
};

pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn shell_open(target: &str) -> Result<(), String> {
    let mut cmd = Command::new("cmd");
    cmd.args(["/C", "start", "", target])
        .creation_flags(CREATE_NO_WINDOW);
    cmd.spawn().map_err(|e| format!("打开失败: {e}"))?;
    Ok(())
}

pub fn spawn_detached(exe: &str, args: &[&str]) -> Result<(), String> {
    let mut cmd = Command::new(exe);
    cmd.args(args).creation_flags(CREATE_NO_WINDOW);
    cmd.spawn().map_err(|e| format!("启动 {exe} 失败: {e}"))?;
    Ok(())
}

pub fn reveal_in_explorer(path: &str) -> Result<(), String> {
    let arg = format!("/select,{path}");
    spawn_detached("explorer.exe", &[&arg])
}

pub fn open_terminal_at(path: &str, is_dir: bool) -> Result<(), String> {
    let dir = if is_dir {
        path.to_string()
    } else {
        Path::new(path)
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string())
    };
    if Command::new("wt.exe")
        .args(["-d", &dir])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .is_ok()
    {
        return Ok(());
    }
    let escaped = dir.replace('\'', "''");
    Command::new("powershell.exe")
        .args([
            "-NoExit",
            "-Command",
            &format!("Set-Location -LiteralPath '{escaped}'"),
        ])
        .spawn()
        .map_err(|e| format!("无法打开终端: {e}"))?;
    Ok(())
}

pub fn copy_file_to_clipboard(path: &str) -> Result<(), String> {
    let escaped = path.replace('\'', "''");
    let out = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-STA",
            "-Command",
            &format!("Set-Clipboard -Path '{escaped}'"),
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("复制文件失败: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

pub fn flush_dns() -> Result<String, String> {
    let out = Command::new("ipconfig.exe")
        .arg("/flushdns")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("执行 ipconfig 失败: {e}"))?;
    if out.status.success() {
        Ok("DNS 缓存已刷新".to_string())
    } else {
        Err("刷新 DNS 缓存失败".to_string())
    }
}

pub fn write_file_elevated(dest_path: &str, content: &str) -> Result<(), String> {
    if std::fs::write(dest_path, content).is_ok() {
        return Ok(());
    }

    let tmp = std::env::temp_dir().join(format!("rtools_elevated_{}.tmp", std::process::id()));
    std::fs::write(&tmp, content).map_err(|e| format!("写入临时文件失败: {e}"))?;

    let src_esc = tmp.to_string_lossy().replace('\'', "''");
    let dst_esc = dest_path.replace('\'', "''");
    let ps_cmd = format!(
        "$p = Start-Process -FilePath 'powershell.exe' -Verb RunAs -WindowStyle Hidden -Wait -PassThru -ArgumentList @('-NoProfile','-Command','Copy-Item -LiteralPath ''{src_esc}'' -Destination ''{dst_esc}'' -Force; ipconfig /flushdns | Out-Null'); exit $p.ExitCode"
    );

    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-Command", &ps_cmd])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("提权写入失败: {e}"))?;

    let _ = std::fs::remove_file(&tmp);

    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if err.is_empty() {
            Err("用户取消了管理员授权或写入失败".to_string())
        } else {
            Err(format!("提权写入失败: {err}"))
        }
    }
}

pub fn configure_plugin_window(hwnd_raw: isize) {
    if hwnd_raw == 0 {
        return;
    }
    let hwnd = hwnd_raw as HWND;
    unsafe {
        let corner_pref: u32 = DWMWCP_ROUND as u32;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            &corner_pref as *const u32 as *const _,
            std::mem::size_of::<u32>() as u32,
        );
        let disable_transitions: BOOL = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_TRANSITIONS_FORCEDISABLED as u32,
            &disable_transitions as *const BOOL as *const _,
            std::mem::size_of::<BOOL>() as u32,
        );
    }
}

pub fn force_focus_hwnd(hwnd_raw: isize, keep_topmost: bool) -> bool {
    if hwnd_raw == 0 {
        return false;
    }
    let hwnd = hwnd_raw as HWND;
    unsafe {
        if IsIconic(hwnd) != 0 {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let fg = GetForegroundWindow();
        let fg_tid = if !fg.is_null() {
            GetWindowThreadProcessId(fg, std::ptr::null_mut())
        } else {
            0
        };
        let cur_tid = GetCurrentThreadId();
        let attached =
            fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(cur_tid, fg_tid, 1) != 0;

        let _ = SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
        if !keep_topmost {
            let _ = SetWindowPos(hwnd, HWND_NOTOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
        }

        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetActiveWindow(hwnd);
        let _ = SetFocus(hwnd);
        if attached {
            let _ = AttachThreadInput(cur_tid, fg_tid, 0);
        }

        if GetForegroundWindow() != hwnd {
            let dummy = INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: 0xFF,
                        wScan: 0,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            };
            let _ = SendInput(1, &dummy, std::mem::size_of::<INPUT>() as i32);
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            let _ = BringWindowToTop(hwnd);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetActiveWindow(hwnd);
            let _ = SetFocus(hwnd);
        }

        GetForegroundWindow() == hwnd
    }
}

#[derive(Debug, Clone)]
pub struct DisplayMonitorInfo {
    pub index: usize,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub is_primary: bool,
}

#[derive(Debug, Clone)]
pub struct DesktopWindowInfo {
    pub hwnd: isize,
    pub title: String,
    pub process_name: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

pub fn list_display_monitors() -> Vec<DisplayMonitorInfo> {
    unsafe extern "system" fn enum_cb(
        hmon: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        unsafe {
            let list = &mut *(lparam as *mut Vec<DisplayMonitorInfo>);
            let mut info: MONITORINFOEXW = std::mem::zeroed();
            info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
            if GetMonitorInfoW(hmon, &mut info.monitorInfo as *mut _) != 0 {
                let r = info.monitorInfo.rcMonitor;
                let primary = (info.monitorInfo.dwFlags & 1) != 0;
                let idx = list.len();
                let w = r.right - r.left;
                let h = r.bottom - r.top;
                let name = if primary {
                    format!("主显示器 ({w}×{h})")
                } else {
                    format!("显示器 {} ({w}×{h})", idx + 1)
                };
                list.push(DisplayMonitorInfo {
                    index: idx,
                    name,
                    x: r.left,
                    y: r.top,
                    width: w,
                    height: h,
                    is_primary: primary,
                });
            }
            1
        }
    }

    let mut list: Vec<DisplayMonitorInfo> = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(enum_cb),
            (&mut list as *mut Vec<DisplayMonitorInfo>) as LPARAM,
        );
    }
    list
}

pub fn list_visible_windows() -> Vec<DesktopWindowInfo> {
    unsafe extern "system" fn enum_win_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        unsafe {
            if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
                return 1;
            }
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            if (ex & (WS_EX_TOOLWINDOW as isize)) != 0 {
                return 1;
            }
            let len = GetWindowTextLengthW(hwnd);
            if len <= 0 {
                return 1;
            }
            let mut buf = vec![0u16; (len + 1) as usize];
            let got = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
            if got <= 0 {
                return 1;
            }
            let title = String::from_utf16_lossy(&buf[..got as usize])
                .trim()
                .to_string();
            if title.is_empty()
                || title == "Program Manager"
                || title == "Windows Input Experience"
                || title == "RTools"
                || title.ends_with(" - RTools")
            {
                return 1;
            }
            let mut rect: RECT = std::mem::zeroed();
            if GetWindowRect(hwnd, &mut rect) == 0 {
                return 1;
            }
            let w = rect.right - rect.left;
            let h = rect.bottom - rect.top;
            if w < 120 || h < 80 {
                return 1;
            }

            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            let process_name = query_process_name(pid).unwrap_or_default();

            let list = &mut *(lparam as *mut Vec<DesktopWindowInfo>);
            list.push(DesktopWindowInfo {
                hwnd: hwnd as isize,
                title,
                process_name,
                x: rect.left,
                y: rect.top,
                width: w,
                height: h,
            });
            1
        }
    }

    let mut list: Vec<DesktopWindowInfo> = Vec::new();
    unsafe {
        EnumWindows(
            Some(enum_win_cb),
            (&mut list as *mut Vec<DesktopWindowInfo>) as LPARAM,
        );
    }
    list
}

pub fn get_window_rect(hwnd_raw: isize) -> Option<(i32, i32, i32, i32)> {
    if hwnd_raw == 0 {
        return None;
    }
    unsafe {
        let mut rect: RECT = std::mem::zeroed();
        if GetWindowRect(hwnd_raw as HWND, &mut rect) == 0 {
            return None;
        }
        let w = rect.right - rect.left;
        let h = rect.bottom - rect.top;
        if w > 0 && h > 0 {
            Some((rect.left, rect.top, w, h))
        } else {
            None
        }
    }
}

fn query_process_name(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut buf = vec![0u16; 512];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut size);
        CloseHandle(h);
        if ok == 0 || size == 0 {
            return None;
        }
        let full = String::from_utf16_lossy(&buf[..size as usize]);
        Path::new(&full)
            .file_name()
            .and_then(|s| s.to_str())
            .map(|s| s.to_string())
    }
}
