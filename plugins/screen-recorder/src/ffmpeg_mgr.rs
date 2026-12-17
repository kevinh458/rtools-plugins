use cpui::Waker;
use flate2::read::GzDecoder;
use rtools_plugin_sdk::db::plugin_local_data_dir;
use rtools_plugin_sdk::win_util::CREATE_NO_WINDOW;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

const PLUGIN_ID: &str = "screen-recorder";

/// Fast download sources (mainland China Alibaba npmmirror CDN first, then GitHub mirrors & direct).
const FFMPEG_DOWNLOAD_SOURCES: &[(&str, &str)] = &[
    (
        "npmmirror 国内极速 CDN",
        "https://cdn.npmmirror.com/binaries/ffmpeg-static/b6.1.1/ffmpeg-win32-x64.gz",
    ),
    (
        "GitHub 加速镜像 (ghfast)",
        "https://ghfast.top/https://github.com/eugeneware/ffmpeg-static/releases/latest/download/ffmpeg-win32-x64.gz",
    ),
    (
        "GitHub 加速镜像 (gh-proxy)",
        "https://gh-proxy.com/https://github.com/eugeneware/ffmpeg-static/releases/latest/download/ffmpeg-win32-x64.gz",
    ),
    (
        "GitHub Releases 官方源",
        "https://github.com/eugeneware/ffmpeg-static/releases/latest/download/ffmpeg-win32-x64.gz",
    ),
];

#[derive(Debug, Clone)]
pub struct FfmpegStatus {
    pub available: bool,
    pub resolved_path: String,
    pub source_label: &'static str,
    pub version_line: String,
}

#[derive(Debug, Clone)]
pub enum DownloadUpdate {
    Progress {
        downloaded_bytes: u64,
        total_bytes: u64,
        speed_mbps: f64,
        phase: String,
    },
    Finished(Result<PathBuf, String>),
}

/// Default managed directory where RTools Screen Recorder stores downloaded FFmpeg:
/// `%LOCALAPPDATA%\RTools\local_data\screen-recorder\ffmpeg`
pub fn managed_ffmpeg_dir() -> PathBuf {
    let dir = plugin_local_data_dir(PLUGIN_ID).join("ffmpeg");
    let _ = fs::create_dir_all(&dir);
    dir
}

/// Default managed executable path:
/// `%LOCALAPPDATA%\RTools\local_data\screen-recorder\ffmpeg\ffmpeg.exe`
pub fn managed_ffmpeg_exe() -> PathBuf {
    managed_ffmpeg_dir().join("ffmpeg.exe")
}

/// Checks configured path -> managed plugin folder -> system PATH -> common install locations.
pub fn probe_ffmpeg(configured: &str) -> FfmpegStatus {
    let cfg = configured.trim();
    if !cfg.is_empty() && !cfg.eq_ignore_ascii_case("ffmpeg.exe") && !cfg.eq_ignore_ascii_case("ffmpeg") {
        if Path::new(cfg).is_file()
            && let Some(ver) = check_ffmpeg_version(cfg)
        {
            let managed = managed_ffmpeg_exe();
            let source_label = if paths_equal(Path::new(cfg), &managed) {
                "RTools 托管目录"
            } else {
                "自定义路径"
            };
            return FfmpegStatus {
                available: true,
                resolved_path: cfg.to_string(),
                source_label,
                version_line: ver,
            };
        }
    }

    // 2. Managed RTools plugin directory
    let managed = managed_ffmpeg_exe();
    if managed.is_file() {
        let p = managed.to_string_lossy().into_owned();
        if let Some(ver) = check_ffmpeg_version(&p) {
            return FfmpegStatus {
                available: true,
                resolved_path: p,
                source_label: "RTools 托管目录",
                version_line: ver,
            };
        }
    }

    // 3. System PATH (`where.exe ffmpeg`)
    if let Some(p) = find_in_system_path()
        && let Some(ver) = check_ffmpeg_version(&p)
    {
        return FfmpegStatus {
            available: true,
            resolved_path: p,
            source_label: "系统 PATH",
            version_line: ver,
        };
    }

    // 4. Common Windows manual/package-manager locations
    let mut common_candidates = vec![
        r"C:\ffmpeg\bin\ffmpeg.exe".to_string(),
        r"C:\Program Files\ffmpeg\bin\ffmpeg.exe".to_string(),
        r"C:\ProgramData\chocolatey\bin\ffmpeg.exe".to_string(),
    ];
    if let Ok(home) = std::env::var("USERPROFILE") {
        common_candidates.push(format!(r"{home}\scoop\shims\ffmpeg.exe"));
        common_candidates.push(format!(r"{home}\scoop\apps\ffmpeg\current\bin\ffmpeg.exe"));
    }
    for c in common_candidates {
        if Path::new(&c).is_file()
            && let Some(ver) = check_ffmpeg_version(&c)
        {
            return FfmpegStatus {
                available: true,
                resolved_path: c,
                source_label: "系统常见路径",
                version_line: ver,
            };
        }
    }

    FfmpegStatus {
        available: false,
        resolved_path: String::new(),
        source_label: "未安装",
        version_line: String::new(),
    }
}

pub fn check_ffmpeg_version(exe: &str) -> Option<String> {
    let out = Command::new(exe)
        .arg("-version")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let first = String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .unwrap_or("ffmpeg")
        .trim()
        .to_string();
    Some(first)
}

fn find_in_system_path() -> Option<String> {
    let out = Command::new("where.exe")
        .arg("ffmpeg")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && Path::new(l).is_file())
        .map(|s| s.to_string())
}

fn paths_equal(a: &Path, b: &Path) -> bool {
    a.to_string_lossy()
        .eq_ignore_ascii_case(&b.to_string_lossy())
}

/// Downloads Windows x64 static `ffmpeg.exe` into `%LOCALAPPDATA%\RTools\local_data\screen-recorder\ffmpeg\ffmpeg.exe`,
/// trying domestic CDN first and automatically falling back to GitHub mirrors / official release.
pub fn spawn_ffmpeg_download(tx: Sender<DownloadUpdate>, waker: Option<Waker>) {
    std::thread::spawn(move || {
        let res = download_ffmpeg_blocking(&tx, &waker);
        let _ = tx.send(DownloadUpdate::Finished(res));
        if let Some(ref w) = waker {
            w.wake();
        }
    });
}

fn download_ffmpeg_blocking(
    tx: &Sender<DownloadUpdate>,
    waker: &Option<Waker>,
) -> Result<PathBuf, String> {
    let target_dir = managed_ffmpeg_dir();
    fs::create_dir_all(&target_dir).map_err(|e| format!("创建 FFmpeg 目录失败: {e}"))?;
    let gz_tmp = target_dir.join("ffmpeg-download.gz.tmp");
    let exe_tmp = target_dir.join("ffmpeg.exe.tmp");
    let final_exe = managed_ffmpeg_exe();

    let mut last_err = String::new();
    let mut downloaded_ok = false;

    for &(label, url) in FFMPEG_DOWNLOAD_SOURCES {
        let _ = tx.send(DownloadUpdate::Progress {
            downloaded_bytes: 0,
            total_bytes: 0,
            speed_mbps: 0.0,
            phase: format!("正在连接 {label}…"),
        });
        if let Some(w) = waker {
            w.wake();
        }

        let resp = match ureq::get(url)
            .set("User-Agent", "RTools-ScreenRecorder/1.0")
            .timeout(Duration::from_secs(20))
            .call()
        {
            Ok(r) => r,
            Err(e) => {
                last_err = format!("{label}: {e}");
                continue;
            }
        };

        let total_bytes = resp
            .header("Content-Length")
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(29_581_307);

        let mut reader = resp.into_reader();
        let mut out_file = match File::create(&gz_tmp) {
            Ok(f) => f,
            Err(e) => {
                last_err = format!("创建临时文件失败: {e}");
                continue;
            }
        };

        let mut buf = vec![0u8; 64 * 1024];
        let mut downloaded = 0u64;
        let started = Instant::now();
        let mut last_emit = Instant::now() - Duration::from_secs(1);
        let mut read_failed = false;

        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if let Err(e) = out_file.write_all(&buf[..n]) {
                        last_err = format!("写入临时文件失败: {e}");
                        read_failed = true;
                        break;
                    }
                    downloaded += n as u64;
                    if last_emit.elapsed() >= Duration::from_millis(120) {
                        let secs = started.elapsed().as_secs_f64().max(0.05);
                        let mbps = (downloaded as f64 / (1024.0 * 1024.0)) / secs;
                        let _ = tx.send(DownloadUpdate::Progress {
                            downloaded_bytes: downloaded,
                            total_bytes,
                            speed_mbps: mbps,
                            phase: format!("正在从 {label} 下载…"),
                        });
                        if let Some(w) = waker {
                            w.wake();
                        }
                        last_emit = Instant::now();
                    }
                }
                Err(e) => {
                    last_err = format!("{label} 传输中断: {e}");
                    read_failed = true;
                    break;
                }
            }
        }

        drop(out_file);
        if !read_failed && downloaded > 5 * 1024 * 1024 {
            downloaded_ok = true;
            let _ = tx.send(DownloadUpdate::Progress {
                downloaded_bytes: downloaded,
                total_bytes: downloaded.max(total_bytes),
                speed_mbps: 0.0,
                phase: "下载完成，正在解压并校验 ffmpeg.exe…".to_string(),
            });
            if let Some(w) = waker {
                w.wake();
            }
            break;
        }
        let _ = fs::remove_file(&gz_tmp);
    }

    if !downloaded_ok {
        return Err(format!("所有下载源均失败（最后错误: {last_err}）"));
    }

    // Decompress .gz -> ffmpeg.exe.tmp
    let gz_file = File::open(&gz_tmp).map_err(|e| format!("打开下载缓存失败: {e}"))?;
    let mut decoder = GzDecoder::new(gz_file);
    let mut exe_file = File::create(&exe_tmp).map_err(|e| format!("创建目标文件失败: {e}"))?;
    let mut header_checked = false;
    let mut buf = vec![0u8; 128 * 1024];
    loop {
        let n = decoder
            .read(&mut buf)
            .map_err(|e| format!("解压 FFmpeg 失败: {e}"))?;
        if n == 0 {
            break;
        }
        if !header_checked {
            if n < 2 || &buf[0..2] != b"MZ" {
                let _ = fs::remove_file(&gz_tmp);
                let _ = fs::remove_file(&exe_tmp);
                return Err("解压后的文件不是有效的 Windows 可执行文件".to_string());
            }
            header_checked = true;
        }
        exe_file
            .write_all(&buf[..n])
            .map_err(|e| format!("写入 ffmpeg.exe 失败: {e}"))?;
    }
    drop(exe_file);
    let _ = fs::remove_file(&gz_tmp);

    if final_exe.exists() {
        let _ = fs::remove_file(&final_exe);
    }
    fs::rename(&exe_tmp, &final_exe).map_err(|e| {
        let _ = fs::remove_file(&exe_tmp);
        format!("保存 ffmpeg.exe 失败: {e}")
    })?;

    let final_str = final_exe.to_string_lossy().into_owned();
    if check_ffmpeg_version(&final_str).is_none() {
        return Err("ffmpeg.exe 已保存但无法正常运行，请检查杀毒软件拦截".to_string());
    }

    Ok(final_exe)
}
