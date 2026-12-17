#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ffmpeg_mgr;
mod region_picker;
mod wasapi_loopback;

use chrono::Local;
use cpui::{Color, CursorIcon, FileDialog, IconName, Ui, Waker};
use rtools_plugin_sdk::db::PluginDb;
use rtools_plugin_sdk::host::{PluginCtx, WindowPlugin, WindowPluginMeta, run_window_plugin};
use rtools_plugin_sdk::win_util::{self, CREATE_NO_WINDOW, DesktopWindowInfo, DisplayMonitorInfo};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use ffmpeg_mgr::{DownloadUpdate, FfmpegStatus};
use wasapi_loopback::LoopbackSession;

const PLUGIN_ID: &str = "screen-recorder";
const DIALOG_PICK_FFMPEG: &str = "pick_ffmpeg_exe";
const DIALOG_PICK_OUT_DIR: &str = "pick_output_dir";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
enum CaptureMode {
    #[default]
    FullScreen,
    Window,
    Region,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RecordingHistoryItem {
    path: String,
    mode_label: String,
    duration_secs: u64,
    created_at: String,
    audio_label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AudioDeviceInfo {
    display_name: String,
    dshow_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RecorderConfig {
    ffmpeg_path: String,
    output_dir: String,
    #[serde(default)]
    mode: CaptureMode,
    #[serde(default)]
    monitor_index: usize,
    fps: usize,
    format: usize,
    #[serde(default = "default_quality")]
    quality: usize,
    #[serde(default = "default_true")]
    draw_mouse: bool,
    #[serde(default)]
    hide_on_start: bool,
    #[serde(default)]
    countdown_secs: usize,
    #[serde(default)]
    record_speaker: bool,
    #[serde(default)]
    record_mic: bool,
    #[serde(default)]
    selected_mic_id: String,
    #[serde(default = "default_true")]
    window_capture_by_rect: bool,
    offset_x: String,
    offset_y: String,
    width: String,
    height: String,
    #[serde(default)]
    recent_files: Vec<String>,
    #[serde(default)]
    history: Vec<RecordingHistoryItem>,
}

fn default_true() -> bool {
    true
}

fn default_quality() -> usize {
    1
}

impl Default for RecorderConfig {
    fn default() -> Self {
        let output_dir = std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Videos")
            .join("RTools-Recordings");
        Self {
            ffmpeg_path: String::new(),
            output_dir: output_dir.to_string_lossy().into_owned(),
            mode: CaptureMode::FullScreen,
            monitor_index: 0,
            fps: 2,
            format: 0,
            quality: 1,
            draw_mouse: true,
            hide_on_start: false,
            countdown_secs: 0,
            record_speaker: true,
            record_mic: false,
            selected_mic_id: String::new(),
            window_capture_by_rect: true,
            offset_x: "0".to_string(),
            offset_y: "0".to_string(),
            width: "1280".to_string(),
            height: "720".to_string(),
            recent_files: Vec::new(),
            history: Vec::new(),
        }
    }
}

struct ActiveRecording {
    child: Child,
    loopback: Option<LoopbackSession>,
    output_file: PathBuf,
    started_at: Instant,
    mode_label: String,
    audio_label: String,
}

enum BgEvent {
    MicList(Vec<AudioDeviceInfo>),
    RegionPicked(Option<(i32, i32, u32, u32)>),
    FfmpegProbed(FfmpegStatus),
    FfmpegDownload(DownloadUpdate),
}

struct ScreenRecorderPlugin {
    cfg: RecorderConfig,
    recording: Option<ActiveRecording>,
    countdown_until: Option<Instant>,
    last_error: Option<String>,

    // FFmpeg environment & fast downloader state
    ffmpeg_status: FfmpegStatus,
    probing_ffmpeg: bool,
    downloading_ffmpeg: bool,
    download_progress: f32,
    download_label: String,

    monitors: Vec<DisplayMonitorInfo>,
    windows: Vec<DesktopWindowInfo>,
    selected_window_idx: usize,
    mics: Vec<AudioDeviceInfo>,
    loading_mics: bool,
    picking_region: bool,
    show_advanced: bool,

    bg_tx: Sender<BgEvent>,
    bg_rx: Receiver<BgEvent>,
}

impl ScreenRecorderPlugin {
    fn new() -> Self {
        let db = PluginDb::new(PLUGIN_ID);
        let mut cfg: RecorderConfig = db.load_or_migrate("config", "screen_recorder.json");
        if cfg.output_dir.trim().is_empty() {
            cfg.output_dir = RecorderConfig::default().output_dir;
        }
        if cfg.history.is_empty() && !cfg.recent_files.is_empty() {
            for f in cfg.recent_files.drain(..) {
                cfg.history.push(RecordingHistoryItem {
                    path: f,
                    mode_label: "录屏".to_string(),
                    duration_secs: 0,
                    created_at: String::new(),
                    audio_label: String::new(),
                });
            }
        }

        let ffmpeg_status = ffmpeg_mgr::probe_ffmpeg(&cfg.ffmpeg_path);
        if ffmpeg_status.available && cfg.ffmpeg_path.trim().is_empty() {
            cfg.ffmpeg_path = ffmpeg_status.resolved_path.clone();
        }
        let show_advanced = !ffmpeg_status.available;

        let (bg_tx, bg_rx) = mpsc::channel();
        Self {
            cfg,
            recording: None,
            countdown_until: None,
            last_error: None,
            ffmpeg_status,
            probing_ffmpeg: false,
            downloading_ffmpeg: false,
            download_progress: 0.0,
            download_label: String::new(),
            monitors: Vec::new(),
            windows: Vec::new(),
            selected_window_idx: 0,
            mics: Vec::new(),
            loading_mics: false,
            picking_region: false,
            show_advanced,
            bg_tx,
            bg_rx,
        }
    }

    fn save_cfg(&self) {
        let db = PluginDb::new(PLUGIN_ID);
        let _ = db.set_item("config", &self.cfg);
    }

    fn probe_ffmpeg_async(&mut self, waker: Option<Waker>) {
        if self.probing_ffmpeg {
            return;
        }
        self.probing_ffmpeg = true;
        let configured = self.cfg.ffmpeg_path.clone();
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let status = ffmpeg_mgr::probe_ffmpeg(&configured);
            let _ = tx.send(BgEvent::FfmpegProbed(status));
            if let Some(w) = waker {
                w.wake();
            }
        });
    }

    fn start_ffmpeg_download(&mut self, waker: Option<Waker>) {
        if self.downloading_ffmpeg {
            return;
        }
        self.downloading_ffmpeg = true;
        self.download_progress = 0.0;
        self.download_label = "正在准备从国内极速 CDN 下载 FFmpeg (约 28 MB)…".to_string();
        self.last_error = None;

        let (dl_tx, dl_rx) = mpsc::channel::<DownloadUpdate>();
        let bg_tx = self.bg_tx.clone();
        let waker_fwd = waker.clone();
        std::thread::spawn(move || {
            while let Ok(upd) = dl_rx.recv() {
                let done = matches!(upd, DownloadUpdate::Finished(_));
                let _ = bg_tx.send(BgEvent::FfmpegDownload(upd));
                if let Some(ref w) = waker_fwd {
                    w.wake();
                }
                if done {
                    break;
                }
            }
        });
        ffmpeg_mgr::spawn_ffmpeg_download(dl_tx, waker);
    }

    fn refresh_sources(&mut self, waker: Option<Waker>) {
        self.monitors = win_util::list_display_monitors();
        if self.cfg.monitor_index >= self.monitors.len() {
            self.cfg.monitor_index = 0;
        }
        self.windows = win_util::list_visible_windows();
        if self.selected_window_idx >= self.windows.len() {
            self.selected_window_idx = 0;
        }
        if self.ffmpeg_status.available {
            self.refresh_mics_async(waker);
        }
    }

    fn refresh_mics_async(&mut self, waker: Option<Waker>) {
        if self.loading_mics || !self.ffmpeg_status.available {
            return;
        }
        self.loading_mics = true;
        let ffmpeg = self.ffmpeg_bin();
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let mics = enumerate_dshow_mics(&ffmpeg);
            let _ = tx.send(BgEvent::MicList(mics));
            if let Some(w) = waker {
                w.wake();
            }
        });
    }

    fn launch_region_picker(&mut self, waker: Option<Waker>) {
        if self.picking_region {
            return;
        }
        self.picking_region = true;
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(80));
            let picked = region_picker::pick_screen_region_blocking();
            let _ = tx.send(BgEvent::RegionPicked(picked));
            if let Some(w) = waker {
                w.wake();
            }
        });
    }

    fn ffmpeg_bin(&self) -> String {
        if !self.ffmpeg_status.resolved_path.is_empty() {
            return self.ffmpeg_status.resolved_path.clone();
        }
        let s = self.cfg.ffmpeg_path.trim();
        if s.is_empty() {
            "ffmpeg.exe".to_string()
        } else {
            s.to_string()
        }
    }

    fn fps_value(&self) -> u32 {
        match self.cfg.fps {
            0 => 15,
            1 => 24,
            3 => 60,
            _ => 30,
        }
    }

    fn crf_value(&self) -> &'static str {
        match self.cfg.quality {
            0 => "18",
            2 => "28",
            _ => "23",
        }
    }

    fn request_start(&mut self, ctx: &mut PluginCtx) {
        if self.recording.is_some() || self.countdown_until.is_some() {
            return;
        }
        if !self.ffmpeg_status.available {
            self.last_error = Some(
                "尚未检测到可用的 FFmpeg，请点击上方「一键快速下载 FFmpeg」或选择本地 ffmpeg.exe。"
                    .to_string(),
            );
            return;
        }
        let secs = match self.cfg.countdown_secs {
            1 => 3,
            2 => 5,
            _ => 0,
        };
        if secs > 0 {
            self.countdown_until = Some(Instant::now() + Duration::from_secs(secs));
            ctx.toast(format!("{secs} 秒后自动开始录屏…"));
        } else {
            self.start_recording_now(ctx);
        }
    }

    fn start_recording_now(&mut self, ctx: &mut PluginCtx) {
        if self.recording.is_some() {
            return;
        }
        self.countdown_until = None;

        let out_dir = PathBuf::from(self.cfg.output_dir.trim());
        if let Err(e) = std::fs::create_dir_all(&out_dir) {
            self.last_error = Some(format!("创建输出目录失败: {e}"));
            return;
        }

        let ext = match self.cfg.format {
            1 => "gif",
            2 => "webm",
            3 => "mkv",
            _ => "mp4",
        };
        let is_gif = self.cfg.format == 1;
        let ts = Local::now().format("%Y%m%d_%H%M%S");
        let output_file = out_dir.join(format!("rec_{ts}.{ext}"));
        let fps = self.fps_value().to_string();

        let mut args: Vec<String> = vec![
            "-y".into(),
            "-thread_queue_size".into(),
            "512".into(),
            "-f".into(),
            "gdigrab".into(),
            "-framerate".into(),
            fps,
            "-draw_mouse".into(),
            if self.cfg.draw_mouse { "1" } else { "0" }.into(),
        ];

        let mode_label = match self.cfg.mode {
            CaptureMode::FullScreen => {
                if let Some(mon) = self.monitors.get(self.cfg.monitor_index) {
                    let w_even = (mon.width.max(64) as u32) & !1;
                    let h_even = (mon.height.max(64) as u32) & !1;
                    args.extend([
                        "-offset_x".into(),
                        mon.x.to_string(),
                        "-offset_y".into(),
                        mon.y.to_string(),
                        "-video_size".into(),
                        format!("{w_even}x{h_even}"),
                        "-i".into(),
                        "desktop".into(),
                    ]);
                    format!("全屏 {}", mon.name)
                } else {
                    args.extend(["-i".into(), "desktop".into()]);
                    "全屏".to_string()
                }
            }
            CaptureMode::Window => {
                let Some(win) = self.windows.get(self.selected_window_idx).cloned() else {
                    self.last_error = Some("请先刷新并选择要录制的目标窗口".to_string());
                    return;
                };
                if self.cfg.window_capture_by_rect {
                    win_util::force_focus_hwnd(win.hwnd, false);
                    let (wx, wy, ww, wh) = win_util::get_window_rect(win.hwnd)
                        .unwrap_or((win.x, win.y, win.width, win.height));
                    let w_even = (ww.max(64) as u32) & !1;
                    let h_even = (wh.max(64) as u32) & !1;
                    args.extend([
                        "-offset_x".into(),
                        wx.to_string(),
                        "-offset_y".into(),
                        wy.to_string(),
                        "-video_size".into(),
                        format!("{w_even}x{h_even}"),
                        "-i".into(),
                        "desktop".into(),
                    ]);
                } else {
                    args.extend(["-i".into(), format!("title={}", win.title)]);
                }
                format!("窗口: {}", truncate_chars(&win.title, 18))
            }
            CaptureMode::Region => {
                let ox = self.cfg.offset_x.trim().parse::<i32>().unwrap_or(0);
                let oy = self.cfg.offset_y.trim().parse::<i32>().unwrap_or(0);
                let w = self.cfg.width.trim().parse::<u32>().unwrap_or(1280).max(64);
                let h = self.cfg.height.trim().parse::<u32>().unwrap_or(720).max(64);
                let w_even = w & !1;
                let h_even = h & !1;
                args.extend([
                    "-offset_x".into(),
                    ox.to_string(),
                    "-offset_y".into(),
                    oy.to_string(),
                    "-video_size".into(),
                    format!("{w_even}x{h_even}"),
                    "-i".into(),
                    "desktop".into(),
                ]);
                format!("区域 {w_even}×{h_even}")
            }
        };

        let mut loopback: Option<LoopbackSession> = None;
        let mut audio_inputs = 0usize;
        let mut audio_tags: Vec<&str> = Vec::new();

        if !is_gif && self.cfg.record_speaker {
            match LoopbackSession::start() {
                Ok(sess) => {
                    args.extend([
                        "-thread_queue_size".into(),
                        "512".into(),
                        "-f".into(),
                        "f32le".into(),
                        "-ar".into(),
                        sess.sample_rate.to_string(),
                        "-ac".into(),
                        sess.channels.to_string(),
                        "-i".into(),
                        sess.pipe_path.clone(),
                    ]);
                    loopback = Some(sess);
                    audio_inputs += 1;
                    audio_tags.push("扬声器");
                }
                Err(e) => {
                    self.last_error = Some(format!("开启系统扬声器采集失败: {e}"));
                    return;
                }
            }
        }

        if !is_gif && self.cfg.record_mic {
            let mic_target = if !self.cfg.selected_mic_id.trim().is_empty() {
                Some(self.cfg.selected_mic_id.trim().to_string())
            } else {
                self.mics.first().map(|m| m.dshow_id.clone())
            };
            if let Some(mic_id) = mic_target {
                args.extend([
                    "-thread_queue_size".into(),
                    "512".into(),
                    "-f".into(),
                    "dshow".into(),
                    "-i".into(),
                    format!("audio={mic_id}"),
                ]);
                audio_inputs += 1;
                audio_tags.push("麦克风");
            } else {
                ctx.toast("未检测到可用麦克风设备，已跳过麦克风音轨");
            }
        }

        if audio_inputs == 2 {
            args.extend([
                "-filter_complex".into(),
                "[1:a][2:a]amix=inputs=2:duration=longest:dropout_transition=2[aout]".into(),
                "-map".into(),
                "0:v".into(),
                "-map".into(),
                "[aout]".into(),
            ]);
        } else if audio_inputs == 1 {
            args.extend(["-map".into(), "0:v".into(), "-map".into(), "1:a".into()]);
        }

        match self.cfg.format {
            1 => {
                args.extend([
                    "-vf".into(),
                    "fps=15,scale=min(1080\\,iw):-1:flags=lanczos".into(),
                ]);
            }
            2 => {
                args.extend(["-c:v".into(), "libvpx".into(), "-b:v".into(), "3M".into()]);
                if audio_inputs > 0 {
                    args.extend(["-c:a".into(), "libopus".into(), "-b:a".into(), "128k".into()]);
                }
            }
            _ => {
                args.extend([
                    "-c:v".into(),
                    "libx264".into(),
                    "-preset".into(),
                    "ultrafast".into(),
                    "-crf".into(),
                    self.crf_value().into(),
                    "-pix_fmt".into(),
                    "yuv420p".into(),
                    "-vf".into(),
                    "pad=ceil(iw/2)*2:ceil(ih/2)*2".into(),
                ]);
                if audio_inputs > 0 {
                    args.extend(["-c:a".into(), "aac".into(), "-b:a".into(), "160k".into()]);
                }
            }
        }

        args.push(output_file.to_string_lossy().into_owned());

        let ffmpeg = self.ffmpeg_bin();
        match Command::new(&ffmpeg)
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
        {
            Ok(child) => {
                let audio_label = if audio_tags.is_empty() {
                    "静音".to_string()
                } else {
                    audio_tags.join("+")
                };
                self.last_error = None;
                self.recording = Some(ActiveRecording {
                    child,
                    loopback,
                    output_file,
                    started_at: Instant::now(),
                    mode_label: mode_label.clone(),
                    audio_label: audio_label.clone(),
                });
                self.save_cfg();
                ctx.toast(format!("已开始录屏 ({mode_label} · {audio_label})"));
            }
            Err(e) => {
                if let Some(lb) = loopback {
                    lb.stop();
                }
                self.last_error = Some(format!(
                    "无法启动 ffmpeg ({ffmpeg}): {e}。可点击上方「一键快速下载 FFmpeg」或重新指定路径。"
                ));
            }
        }
    }

    fn stop_recording(&mut self, ctx: &mut PluginCtx) {
        self.countdown_until = None;
        let Some(mut rec) = self.recording.take() else {
            return;
        };
        let duration_secs = rec.started_at.elapsed().as_secs();
        let path_str = rec.output_file.to_string_lossy().into_owned();

        if let Some(mut stdin) = rec.child.stdin.take() {
            let _ = stdin.write_all(b"q\n");
            let _ = stdin.flush();
        }
        let lb = rec.loopback.take();
        std::thread::spawn(move || {
            if let Some(sess) = lb {
                sess.stop();
            }
            for _ in 0..50 {
                if let Ok(Some(_)) = rec.child.try_wait() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            let _ = rec.child.kill();
        });

        self.cfg.history.retain(|x| x.path != path_str);
        self.cfg.history.insert(
            0,
            RecordingHistoryItem {
                path: path_str.clone(),
                mode_label: rec.mode_label,
                duration_secs,
                created_at: Local::now().format("%m-%d %H:%M").to_string(),
                audio_label: rec.audio_label,
            },
        );
        self.cfg.history.truncate(20);
        self.save_cfg();
        ctx.toast(format!("录屏已保存: {path_str}"));
    }
}

impl Drop for ScreenRecorderPlugin {
    fn drop(&mut self) {
        if let Some(mut rec) = self.recording.take() {
            if let Some(mut stdin) = rec.child.stdin.take() {
                let _ = stdin.write_all(b"q\n");
            }
            if let Some(lb) = rec.loopback.take() {
                lb.stop();
            }
            let _ = rec.child.wait();
        }
    }
}

impl WindowPlugin for ScreenRecorderPlugin {
    fn meta(&self) -> WindowPluginMeta {
        WindowPluginMeta {
            id: PLUGIN_ID,
            name: "录屏助手",
            uses_sub_input: false,
            sub_input_placeholder: "",
            default_size: (860, 620),
            min_size: (680, 460),
        }
    }

    fn on_enter(&mut self, _initial_query: &str, ctx: &mut PluginCtx) {
        self.refresh_sources(ctx.waker.clone());
    }

    fn poll(&mut self, ctx: &mut PluginCtx) {
        while let Ok(evt) = self.bg_rx.try_recv() {
            match evt {
                BgEvent::MicList(list) => {
                    self.loading_mics = false;
                    self.mics = list;
                    if (self.cfg.selected_mic_id.is_empty()
                        || !self.mics.iter().any(|m| m.dshow_id == self.cfg.selected_mic_id))
                        && let Some(first) = self.mics.first()
                    {
                        self.cfg.selected_mic_id = first.dshow_id.clone();
                    }
                }
                BgEvent::RegionPicked(picked) => {
                    self.picking_region = false;
                    if let Some((x, y, w, h)) = picked {
                        self.cfg.mode = CaptureMode::Region;
                        self.cfg.offset_x = x.to_string();
                        self.cfg.offset_y = y.to_string();
                        self.cfg.width = w.to_string();
                        self.cfg.height = h.to_string();
                        self.save_cfg();
                        ctx.toast(format!("已框选区域: {w}×{h} (X:{x}, Y:{y})"));
                    } else {
                        ctx.toast("已取消区域框选");
                    }
                }
                BgEvent::FfmpegProbed(status) => {
                    self.probing_ffmpeg = false;
                    let became_available = !self.ffmpeg_status.available && status.available;
                    if status.available && self.cfg.ffmpeg_path.trim().is_empty() {
                        self.cfg.ffmpeg_path = status.resolved_path.clone();
                        self.save_cfg();
                    }
                    self.ffmpeg_status = status;
                    if became_available {
                        self.last_error = None;
                        self.refresh_mics_async(ctx.waker.clone());
                    }
                }
                BgEvent::FfmpegDownload(upd) => match upd {
                    DownloadUpdate::Progress {
                        downloaded_bytes,
                        total_bytes,
                        speed_mbps,
                        phase,
                    } => {
                        let dl_mb = downloaded_bytes as f64 / (1024.0 * 1024.0);
                        if total_bytes > 0 {
                            let tot_mb = total_bytes as f64 / (1024.0 * 1024.0);
                            self.download_progress =
                                (downloaded_bytes as f32 / total_bytes as f32).clamp(0.0, 1.0);
                            if speed_mbps > 0.05 {
                                self.download_label = format!(
                                    "{phase}  {dl_mb:.1} / {tot_mb:.1} MB ({:.0}% · {speed_mbps:.1} MB/s)",
                                    self.download_progress * 100.0
                                );
                            } else {
                                self.download_label =
                                    format!("{phase}  {dl_mb:.1} / {tot_mb:.1} MB");
                            }
                        } else {
                            self.download_label = phase;
                        }
                    }
                    DownloadUpdate::Finished(Ok(exe_path)) => {
                        self.downloading_ffmpeg = false;
                        self.download_progress = 1.0;
                        let p = exe_path.to_string_lossy().into_owned();
                        self.cfg.ffmpeg_path = p.clone();
                        self.save_cfg();
                        self.ffmpeg_status = ffmpeg_mgr::probe_ffmpeg(&p);
                        self.last_error = None;
                        self.download_label = format!("✓ FFmpeg 已就绪：{p}");
                        ctx.toast("✓ FFmpeg 下载并校验完成，现在可以开始录屏！");
                        self.refresh_mics_async(ctx.waker.clone());
                    }
                    DownloadUpdate::Finished(Err(e)) => {
                        self.downloading_ffmpeg = false;
                        self.download_progress = 0.0;
                        self.download_label = format!("✗ 下载失败：{e}");
                        self.last_error = Some(format!("FFmpeg 快速下载失败：{e}"));
                        ctx.toast("FFmpeg 下载失败，可重试或手动指定本地 ffmpeg.exe");
                    }
                },
            }
        }

        if let Some(target) = self.countdown_until
            && Instant::now() >= target
        {
            self.start_recording_now(ctx);
        }
    }

    fn ui(&mut self, ui: &mut Ui<'_>, ctx: &mut PluginCtx) {
        let t = ui.theme();
        let is_recording = self.recording.is_some();
        let is_counting = self.countdown_until.is_some();
        if is_recording || is_counting || self.downloading_ffmpeg {
            ui.request_repaint_after(Duration::from_millis(200));
        }

        // Handle native Windows FileDialog results (custom ffmpeg.exe & output folder)
        if let Some([chosen]) = ui.file_dialog_result(DIALOG_PICK_FFMPEG) {
            let path_str = chosen.to_string_lossy().into_owned();
            self.cfg.ffmpeg_path = path_str.clone();
            self.save_cfg();
            self.ffmpeg_status = ffmpeg_mgr::probe_ffmpeg(&path_str);
            if self.ffmpeg_status.available {
                self.last_error = None;
                ctx.toast(format!("✓ 已指定 FFmpeg：{path_str}"));
                self.refresh_mics_async(ctx.waker.clone());
            } else {
                self.last_error = Some(format!("所选文件不是有效的 ffmpeg.exe：{path_str}"));
            }
        }
        if let Some([chosen_dir]) = ui.file_dialog_result(DIALOG_PICK_OUT_DIR) {
            let dir_str = chosen_dir.to_string_lossy().into_owned();
            self.cfg.output_dir = dir_str.clone();
            self.save_cfg();
            ctx.toast(format!("保存目录已设为：{dir_str}"));
        }

        // 1. Top Control Bar
        ui.row()
            .w_fill()
            .px(16)
            .py(10)
            .gap(10)
            .items_center()
            .bg(t.surface)
            .children(|ui| {
                if let Some(ref rec) = self.recording {
                    let secs = rec.started_at.elapsed().as_secs();
                    let mm = secs / 60;
                    let ss = secs % 60;
                    ui.text(format_args!("● REC  {mm:02}:{ss:02}"))
                        .font_semibold()
                        .text_color(Color::hex(0xef4444));
                    ui.badge(&rec.mode_label).primary();
                    ui.badge(&rec.audio_label);
                    ui.spacer();
                    if ui.button("■ 停止并保存").danger().clicked() {
                        self.stop_recording(ctx);
                    }
                } else if let Some(until) = self.countdown_until {
                    let left = until
                        .saturating_duration_since(Instant::now())
                        .as_secs()
                        + 1;
                    ui.text(format_args!("准备开始录屏：{left} 秒…"))
                        .font_semibold()
                        .text_color(Color::hex(0xf59e0b));
                    ui.spacer();
                    if ui.button("取消").outline().small().clicked() {
                        self.countdown_until = None;
                    }
                } else {
                    let modes = [
                        (CaptureMode::FullScreen, "全屏录制"),
                        (CaptureMode::Window, "窗口录制"),
                        (CaptureMode::Region, "区域录制"),
                    ];
                    for (m, label) in modes {
                        let btn = ui.button(label).small();
                        let clicked = if self.cfg.mode == m {
                            btn.primary().clicked()
                        } else {
                            btn.outline().clicked()
                        };
                        if clicked {
                            self.cfg.mode = m;
                            if m == CaptureMode::Window {
                                self.windows = win_util::list_visible_windows();
                            }
                            self.save_cfg();
                        }
                    }

                    ui.spacer();

                    if ui.button("保存目录").outline().small().clicked() {
                        let _ = std::fs::create_dir_all(self.cfg.output_dir.trim());
                        let _ = win_util::shell_open(self.cfg.output_dir.trim());
                    }
                    if ui.button("● 开始录屏").primary().clicked() {
                        self.request_start(ctx);
                    }
                }
            });

        ui.separator();

        // 2. Scrollable Configuration & History Body
        let managed_exe_str = ffmpeg_mgr::managed_ffmpeg_exe().to_string_lossy().into_owned();
        let managed_dir_str = ffmpeg_mgr::managed_ffmpeg_dir().to_string_lossy().into_owned();

        ui.scroll().fill().children(|ui| {
            ui.column().w_fill().p(14).gap(12).children(|ui| {
                // Prominent FFmpeg Dependency Card (always tells user where FFmpeg lives + custom path + 1-click fast download!)
                if !self.ffmpeg_status.available || self.downloading_ffmpeg {
                    ui.column()
                        .w_fill()
                        .p(14)
                        .gap(8)
                        .rounded_lg()
                        .bg(if t.is_dark() {
                            Color::hex(0x30261b)
                        } else {
                            Color::hex(0xfffbeb)
                        })
                        .border(1.0, Color::hex(0xf59e0b).alpha(0.55))
                        .children(|ui| {
                            ui.row().w_fill().items_center().gap(8).children(|ui| {
                                ui.text(if self.downloading_ffmpeg {
                                    "正在极速下载 FFmpeg 录屏组件…"
                                } else {
                                    "⚠ 未检测到 FFmpeg 录屏引擎"
                                })
                                .font_semibold()
                                .text_color(Color::hex(0xf59e0b));
                                ui.spacer();
                                if !self.downloading_ffmpeg {
                                    if ui
                                        .button("⬇ 一键快速下载 FFmpeg (约 28 MB)")
                                        .primary()
                                        .small()
                                        .clicked()
                                    {
                                        self.start_ffmpeg_download(ctx.waker.clone());
                                    }
                                    if ui.button("选择本地 ffmpeg.exe…").outline().small().clicked() {
                                        ui.show_file_dialog(
                                            DIALOG_PICK_FFMPEG,
                                            FileDialog::open_file()
                                                .title("选择 ffmpeg.exe")
                                                .filter("FFmpeg 可执行文件", &["exe"]),
                                        );
                                    }
                                    if ui.button("打开存放目录").ghost().small().clicked() {
                                        let _ = win_util::shell_open(&managed_dir_str);
                                    }
                                }
                            });

                            ui.text(format_args!("默认存放位置：{managed_exe_str}"))
                                .text_sm()
                                .muted();
                            ui.text("可点击「一键快速下载」自动从国内 CDN 拉取并解压，或将已有 ffmpeg.exe 放入上述目录 / 点击「选择本地」指定自定义位置。")
                                .text_sm()
                                .muted();

                            if self.downloading_ffmpeg {
                                ui.progress(self.download_progress as f64).w_fill();
                                ui.text(&self.download_label).text_sm();
                            }
                        });
                } else {
                    // Compact Green Ready Strip showing exact FFmpeg location & quick actions
                    ui.row()
                        .w_fill()
                        .px(12)
                        .py(8)
                        .gap(8)
                        .items_center()
                        .rounded_lg()
                        .bg(t.surface)
                        .children(|ui| {
                            ui.badge("✓ FFmpeg 就绪").success();
                            ui.badge(self.ffmpeg_status.source_label);
                            ui.text(&self.ffmpeg_status.resolved_path)
                                .text_sm()
                                .muted()
                                .w_fill()
                                .truncate();
                            if ui.button("更换路径").ghost().small().clicked() {
                                ui.show_file_dialog(
                                    DIALOG_PICK_FFMPEG,
                                    FileDialog::open_file()
                                        .title("选择自定义 ffmpeg.exe")
                                        .filter("FFmpeg 可执行文件", &["exe"]),
                                );
                            }
                            if ui.button("所在目录").ghost().small().clicked() {
                                let p = Path::new(&self.ffmpeg_status.resolved_path);
                                if p.is_file() {
                                    let _ = win_util::reveal_in_explorer(
                                        &self.ffmpeg_status.resolved_path,
                                    );
                                } else {
                                    let _ = win_util::shell_open(&managed_dir_str);
                                }
                            }
                        });
                }

                if let Some(ref err) = self.last_error {
                    ui.alert(err).danger();
                }

                // Capture Target Panel
                ui.column()
                    .w_fill()
                    .p(12)
                    .gap(10)
                    .rounded_lg()
                    .bg(t.surface)
                    .children(|ui| match self.cfg.mode {
                        CaptureMode::FullScreen => {
                            ui.row().w_fill().gap(10).items_center().children(|ui| {
                                ui.text("目标显示器:").text_sm().font_medium().w(80);
                                if self.monitors.is_empty() {
                                    ui.text("默认主显示器").text_sm().muted();
                                } else {
                                    let opts: Vec<(usize, &str)> = self
                                        .monitors
                                        .iter()
                                        .enumerate()
                                        .map(|(i, m)| (i, m.name.as_str()))
                                        .collect();
                                    ui.select(&mut self.cfg.monitor_index, &opts).small().w(240);
                                }
                                if ui.button("刷新屏幕").ghost().small().clicked() {
                                    self.monitors = win_util::list_display_monitors();
                                }
                                ui.spacer();
                                ui.checkbox(&mut self.cfg.draw_mouse, "录制鼠标指针");
                            });
                        }
                        CaptureMode::Window => {
                            ui.row().w_fill().gap(8).items_center().children(|ui| {
                                ui.text("目标窗口:").text_sm().font_medium().w(70);
                                if self.windows.is_empty() {
                                    ui.text("未找到可见窗口，请点击刷新")
                                        .text_sm()
                                        .muted()
                                        .w_fill();
                                } else {
                                    let labels: Vec<String> = self
                                        .windows
                                        .iter()
                                        .map(|w| {
                                            let proc_tag = if w.process_name.is_empty() {
                                                String::new()
                                            } else {
                                                format!(" [{}]", w.process_name)
                                            };
                                            format!(
                                                "{}{} ({}×{})",
                                                truncate_chars(&w.title, 26),
                                                proc_tag,
                                                w.width,
                                                w.height
                                            )
                                        })
                                        .collect();
                                    let opts: Vec<(usize, &str)> = labels
                                        .iter()
                                        .enumerate()
                                        .map(|(i, s)| (i, s.as_str()))
                                        .collect();
                                    ui.select(&mut self.selected_window_idx, &opts)
                                        .small()
                                        .w_fill();
                                }
                                if ui
                                    .button("刷新窗口")
                                    .icon(IconName::Refresh)
                                    .outline()
                                    .small()
                                    .clicked()
                                {
                                    self.windows = win_util::list_visible_windows();
                                    if self.selected_window_idx >= self.windows.len() {
                                        self.selected_window_idx = 0;
                                    }
                                }
                            });
                            ui.row().w_fill().gap(14).items_center().children(|ui| {
                                ui.checkbox(
                                    &mut self.cfg.window_capture_by_rect,
                                    "智能置前按窗口坐标录（兼容 Chrome / Electron / 硬件加速窗口）",
                                );
                                ui.spacer();
                                ui.checkbox(&mut self.cfg.draw_mouse, "录制光标");
                            });
                        }
                        CaptureMode::Region => {
                            ui.row().w_fill().gap(8).items_center().children(|ui| {
                                if ui
                                    .button(if self.picking_region {
                                        "正在框选…"
                                    } else {
                                        "🖱 鼠标框选屏幕区域"
                                    })
                                    .primary()
                                    .small()
                                    .clicked()
                                    && !self.picking_region
                                {
                                    self.launch_region_picker(ctx.waker.clone());
                                }
                                ui.text("预设:").text_sm().muted();
                                for (lbl, rw, rh) in [
                                    ("1080p", "1920", "1080"),
                                    ("720p", "1280", "720"),
                                    ("小窗", "800", "600"),
                                ] {
                                    if ui.button(lbl).outline().small().clicked() {
                                        self.cfg.width = rw.to_string();
                                        self.cfg.height = rh.to_string();
                                        self.save_cfg();
                                    }
                                }
                                ui.spacer();
                                ui.checkbox(&mut self.cfg.draw_mouse, "录制光标");
                            });
                            ui.row().w_fill().gap(8).items_center().children(|ui| {
                                ui.text("X:").text_sm().muted();
                                ui.text_input(&mut self.cfg.offset_x).small().w(68);
                                ui.text("Y:").text_sm().muted();
                                ui.text_input(&mut self.cfg.offset_y).small().w(68);
                                ui.text("宽:").text_sm().muted();
                                ui.text_input(&mut self.cfg.width).small().w(76);
                                ui.text("高:").text_sm().muted();
                                ui.text_input(&mut self.cfg.height).small().w(76);
                                ui.text("（自动对齐偶数像素）").text_sm().muted();
                            });
                        }
                    });

                // Audio Panel
                let is_gif = self.cfg.format == 1;
                ui.column()
                    .w_fill()
                    .p(12)
                    .gap(10)
                    .rounded_lg()
                    .bg(t.surface)
                    .children(|ui| {
                        ui.row().w_fill().gap(14).items_center().children(|ui| {
                            ui.text("声音来源:").text_sm().font_semibold();
                            let prev_spk = self.cfg.record_speaker;
                            let prev_mic = self.cfg.record_mic;
                            ui.checkbox(&mut self.cfg.record_speaker, "录制扬声器（系统声音）");
                            ui.checkbox(&mut self.cfg.record_mic, "录制麦克风");
                            if self.cfg.record_speaker != prev_spk
                                || self.cfg.record_mic != prev_mic
                            {
                                self.save_cfg();
                            }
                            ui.spacer();
                            if is_gif {
                                ui.badge("GIF 模式不包含音轨");
                            } else if self.cfg.record_speaker && self.cfg.record_mic {
                                ui.badge("双轨实时混音").primary();
                            } else if self.cfg.record_speaker {
                                ui.badge("WASAPI 原生回环").success();
                            }
                        });

                        if self.cfg.record_mic && !is_gif {
                            ui.row().w_fill().gap(8).items_center().children(|ui| {
                                ui.text("麦克风设备:").text_sm().muted().w(78);
                                if self.mics.is_empty() {
                                    ui.text(if self.loading_mics {
                                        "正在检测麦克风设备…"
                                    } else {
                                        "未检测到 DirectShow 麦克风设备"
                                    })
                                    .text_sm()
                                    .muted()
                                    .w_fill();
                                } else {
                                    let mut mic_idx = self
                                        .mics
                                        .iter()
                                        .position(|m| m.dshow_id == self.cfg.selected_mic_id)
                                        .unwrap_or(0);
                                    let opts: Vec<(usize, &str)> = self
                                        .mics
                                        .iter()
                                        .enumerate()
                                        .map(|(i, m)| (i, m.display_name.as_str()))
                                        .collect();
                                    ui.select(&mut mic_idx, &opts).small().w_fill();
                                    if let Some(m) = self.mics.get(mic_idx)
                                        && m.dshow_id != self.cfg.selected_mic_id
                                    {
                                        self.cfg.selected_mic_id = m.dshow_id.clone();
                                        self.save_cfg();
                                    }
                                }
                                if ui.button("刷新设备").ghost().small().clicked() {
                                    self.refresh_mics_async(ctx.waker.clone());
                                }
                            });
                        }
                    });

                // Encoding & FFmpeg / Output Path Settings
                ui.column()
                    .w_fill()
                    .p(12)
                    .gap(10)
                    .rounded_lg()
                    .bg(t.surface)
                    .children(|ui| {
                        ui.row().w_fill().gap(10).items_center().children(|ui| {
                            ui.text("格式:").text_sm().muted();
                            let fmt_opts = [
                                (0usize, "MP4 (H.264)"),
                                (1usize, "GIF 动图"),
                                (2usize, "WebM"),
                                (3usize, "MKV"),
                            ];
                            ui.select(&mut self.cfg.format, &fmt_opts).small().w(122);

                            ui.text("帧率:").text_sm().muted();
                            let fps_opts = [
                                (0usize, "15 FPS"),
                                (1usize, "24 FPS"),
                                (2usize, "30 FPS"),
                                (3usize, "60 FPS"),
                            ];
                            ui.select(&mut self.cfg.fps, &fps_opts).small().w(86);

                            ui.text("画质:").text_sm().muted();
                            let q_opts = [(0usize, "超清"), (1usize, "高清"), (2usize, "省空间")];
                            ui.select(&mut self.cfg.quality, &q_opts).small().w(82);

                            ui.text("倒计时:").text_sm().muted();
                            let cd_opts = [(0usize, "立即"), (1usize, "3 秒"), (2usize, "5 秒")];
                            ui.select(&mut self.cfg.countdown_secs, &cd_opts)
                                .small()
                                .w(72);

                            ui.spacer();
                            if ui
                                .button(if self.show_advanced {
                                    "收起路径与 FFmpeg"
                                } else {
                                    "路径与 FFmpeg 设置"
                                })
                                .ghost()
                                .small()
                                .clicked()
                            {
                                self.show_advanced = !self.show_advanced;
                            }
                        });

                        if self.show_advanced {
                            ui.separator();
                            ui.row().w_fill().gap(8).items_center().children(|ui| {
                                ui.text("视频保存:").text_sm().muted().w(68);
                                ui.text_input(&mut self.cfg.output_dir).small().w_fill();
                                if ui.button("选择目录…").outline().small().clicked() {
                                    ui.show_file_dialog(
                                        DIALOG_PICK_OUT_DIR,
                                        FileDialog::open_folder().title("选择录屏输出文件夹"),
                                    );
                                }
                            });
                            ui.row().w_fill().gap(8).items_center().children(|ui| {
                                ui.text("FFmpeg:").text_sm().muted().w(68);
                                ui.text_input(&mut self.cfg.ffmpeg_path)
                                    .placeholder(&managed_exe_str)
                                    .small()
                                    .w_fill();
                                if ui.button("选择…").outline().small().clicked() {
                                    ui.show_file_dialog(
                                        DIALOG_PICK_FFMPEG,
                                        FileDialog::open_file()
                                            .title("选择 ffmpeg.exe")
                                            .filter("FFmpeg 可执行文件", &["exe"]),
                                    );
                                }
                                if ui.button("保存并检测").primary().small().clicked() {
                                    self.save_cfg();
                                    self.probe_ffmpeg_async(ctx.waker.clone());
                                    ctx.toast("已保存路径并重新检测 FFmpeg");
                                }
                            });
                            ui.row().w_fill().gap(8).items_center().children(|ui| {
                                ui.text(format_args!("默认托管目录: {managed_dir_str}"))
                                    .text_sm()
                                    .muted()
                                    .w_fill()
                                    .truncate();
                                if ui.button("打开托管目录").ghost().small().clicked() {
                                    let _ = win_util::shell_open(&managed_dir_str);
                                }
                                if ui.button("自动检测").ghost().small().clicked() {
                                    self.cfg.ffmpeg_path.clear();
                                    self.save_cfg();
                                    self.probe_ffmpeg_async(ctx.waker.clone());
                                    ctx.toast("正在自动检测托管目录与系统 PATH 中的 FFmpeg…");
                                }
                                if !self.downloading_ffmpeg
                                    && ui.button("⬇ 重新下载 FFmpeg").outline().small().clicked()
                                {
                                    self.start_ffmpeg_download(ctx.waker.clone());
                                }
                            });
                            if !self.ffmpeg_status.version_line.is_empty() {
                                ui.text(&self.ffmpeg_status.version_line)
                                    .text_sm()
                                    .muted()
                                    .truncate();
                            }
                        }
                    });

                // Recording History
                ui.row().w_fill().items_center().children(|ui| {
                    ui.text(format_args!("最近录制记录 ({})", self.cfg.history.len()))
                        .font_semibold();
                    ui.spacer();
                    if !self.cfg.history.is_empty()
                        && ui.button("清空列表").ghost().small().clicked()
                    {
                        self.cfg.history.clear();
                        self.save_cfg();
                    }
                });

                if self.cfg.history.is_empty() {
                    ui.text("暂无录制记录 · 选择全屏 / 窗口 / 区域并勾选音轨后点击「● 开始录屏」")
                        .text_sm()
                        .muted();
                } else {
                    let items = self.cfg.history.clone();
                    let mut open_path: Option<String> = None;
                    let mut reveal_path: Option<String> = None;
                    let mut copy_file_path: Option<String> = None;
                    let mut remove_idx: Option<usize> = None;

                    for (i, item) in items.iter().enumerate() {
                        let fname = PathBuf::from(&item.path)
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or(&item.path)
                            .to_string();
                        let meta_line = format!(
                            "{} · {} · {:02}:{:02} · {}",
                            item.created_at,
                            item.mode_label,
                            item.duration_secs / 60,
                            item.duration_secs % 60,
                            item.audio_label
                        );

                        ui.row()
                            .w_fill()
                            .px(10)
                            .py(7)
                            .gap(8)
                            .items_center()
                            .rounded_md()
                            .bg(t.surface)
                            .children(|ui| {
                                ui.column().w_fill().gap(1).children(|ui| {
                                    ui.text(&fname).text_sm().font_medium().truncate();
                                    ui.text(&meta_line).text_sm().muted().truncate();
                                });
                                let play_resp = ui.button("播放").primary().small().response();
                                if play_resp.hovered() {
                                    ui.set_cursor(CursorIcon::Pointer);
                                }
                                if play_resp.clicked() {
                                    open_path = Some(item.path.clone());
                                }
                                if ui.button("定位").outline().small().clicked() {
                                    reveal_path = Some(item.path.clone());
                                }
                                if ui.button("复制文件").outline().small().clicked() {
                                    copy_file_path = Some(item.path.clone());
                                }
                                if ui.button("×").ghost().small().clicked() {
                                    remove_idx = Some(i);
                                }
                            });
                    }

                    if let Some(p) = open_path {
                        let _ = win_util::shell_open(&p);
                    }
                    if let Some(p) = reveal_path {
                        let _ = win_util::reveal_in_explorer(&p);
                    }
                    if let Some(p) = copy_file_path {
                        match win_util::copy_file_to_clipboard(&p) {
                            Ok(()) => {
                                ctx.toast("已复制视频文件，可直接 Ctrl+V 发送到微信/资源管理器")
                            }
                            Err(e) => ctx.toast(format!("复制文件失败: {e}")),
                        }
                    }
                    if let Some(ri) = remove_idx {
                        self.cfg.history.remove(ri);
                        self.save_cfg();
                    }
                }
            });
        });
    }
}

fn enumerate_dshow_mics(ffmpeg: &str) -> Vec<AudioDeviceInfo> {
    let Ok(out) = Command::new(ffmpeg)
        .args(["-list_devices", "true", "-f", "dshow", "-i", "dummy"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    else {
        return Vec::new();
    };
    let stderr = String::from_utf8_lossy(&out.stderr);
    let mut devices: Vec<AudioDeviceInfo> = Vec::new();
    let mut pending_audio_name: Option<String> = None;

    for line in stderr.lines() {
        let trimmed = line.trim();
        if trimmed.contains("(audio)")
            && let Some(first_q) = trimmed.find('"')
            && let Some(end_q) = trimmed[first_q + 1..].find('"')
        {
            if let Some(prev_name) = pending_audio_name.take() {
                devices.push(AudioDeviceInfo {
                    display_name: prev_name.clone(),
                    dshow_id: prev_name,
                });
            }
            let name = trimmed[first_q + 1..first_q + 1 + end_q].to_string();
            pending_audio_name = Some(name);
        } else if trimmed.contains("Alternative name")
            && let Some(display_name) = pending_audio_name.take()
            && let Some(first_q) = trimmed.find('"')
            && let Some(end_q) = trimmed[first_q + 1..].find('"')
        {
            let alt = trimmed[first_q + 1..first_q + 1 + end_q].to_string();
            devices.push(AudioDeviceInfo {
                display_name,
                dshow_id: alt,
            });
        } else if trimmed.contains("(video)") {
            pending_audio_name = None;
        }
    }

    if let Some(last_name) = pending_audio_name {
        devices.push(AudioDeviceInfo {
            display_name: last_name.clone(),
            dshow_id: last_name,
        });
    }
    devices
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i >= max_chars {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

fn main() -> Result<(), cpui::Error> {
    run_window_plugin(ScreenRecorderPlugin::new())
}
