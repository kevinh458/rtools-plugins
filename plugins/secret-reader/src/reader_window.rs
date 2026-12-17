use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use cpui::Waker;
use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER,
    BLENDFUNCTION, CLIP_DEFAULT_PRECIS, CreateCompatibleDC, CreateDIBSection, CreateFontW,
    DEFAULT_CHARSET, DEFAULT_PITCH, DIB_RGB_COLORS, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX,
    DT_RIGHT, DT_SINGLELINE, DT_TOP, DT_WORDBREAK, DeleteDC, DeleteObject, DrawTextW,
    EnumFontFamiliesExW, FF_DONTCARE, FW_BOLD, FW_NORMAL, GetDC, HBITMAP, HDC, LOGFONTW,
    OUT_DEFAULT_PRECIS, ReleaseDC, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, RegisterHotKey, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT,
    TrackMouseEvent, UnregisterHotKey, VK_ESCAPE, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CS_DBLCLKS, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
    DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, GetWindowLongPtrW, GetWindowRect,
    GWL_EXSTYLE, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCLIENT, HTLEFT, HTRIGHT, HTTOP,
    HTTOPLEFT, HTTOPRIGHT, HWND_NOTOPMOST, HWND_TOPMOST, IDC_ARROW, KillTimer, LoadCursorW,
    MF_CHECKED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, PM_REMOVE, PeekMessageW, PostMessageW,
    PostQuitMessage, RegisterClassW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    TPM_NONOTIFY, TPM_RETURNCMD, TrackPopupMenu, TranslateMessage, ULW_ALPHA, UpdateLayeredWindow,
    WM_APP, WM_DESTROY, WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCHITTEST, WM_RBUTTONUP,
    WM_SIZE, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::book_parser::LoadedBook;
use crate::config::{QuickHideMode, ReaderConfig, parse_global_hotkey, parse_hex_rgb, parse_vk_token};

const WM_APP_CMD: u32 = WM_APP + 17;
const WM_MOUSELEAVE: u32 = 0x02A3;
const TIMER_AUTO_PAGE: usize = 101;
const TIMER_HOVER_CHECK: usize = 102;
const TIMER_SAVE_DEBOUNCE: usize = 103;

const HK_BOSS_TOGGLE: i32 = 1;
const HK_PREV_PAGE: i32 = 2;
const HK_NEXT_PAGE: i32 = 3;
const HK_PREV_CHAPTER: i32 = 4;
const HK_NEXT_CHAPTER: i32 = 5;
const HK_TOGGLE_AUTO: i32 = 6;
const HK_TOGGLE_MOVE: i32 = 7;
const HK_CLOSE_READER: i32 = 8;

const MENU_BOOKSHELF: u32 = 1001;
const MENU_SETTINGS: u32 = 1002;
const MENU_CHAPTERS: u32 = 1003;
const MENU_SEARCH: u32 = 1004;
const MENU_TOGGLE_AUTO: u32 = 1005;
const MENU_TOGGLE_MOVE: u32 = 1006;
const MENU_BOSS_HIDE: u32 = 1007;
const MENU_CLOSE_READER: u32 = 1008;

#[derive(Debug, Clone)]
pub enum ReaderCmd {
    OpenBook {
        book_id: String,
        book: Arc<LoadedBook>,
        char_offset: usize,
        config: ReaderConfig,
    },
    ApplyConfig(ReaderConfig),
    JumpTo(usize),
    PrevPage,
    NextPage,
    PrevChapter,
    NextChapter,
    ToggleBossHide,
    ToggleAutoPage,
    ToggleWindowMove,
    CloseReader,
    Shutdown,
}

#[derive(Debug, Clone)]
pub enum ReaderEvent {
    ProgressChanged {
        book_id: String,
        char_offset: usize,
        current_chapter: String,
    },
    GeometryChanged {
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    },
    AutoPageChanged(bool),
    WindowMoveChanged(bool),
    BossHiddenChanged,
    BossToggleMainWindow,
    OpenBookshelf,
    OpenSettings,
    OpenChapters,
    OpenSearch,
    ReaderClosed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VisualHideState {
    Visible,
    FullHidden,
    PercentOnly,
    MiniIcon,
}

pub struct ReaderController {
    cmd_tx: Sender<ReaderCmd>,
    evt_rx: Receiver<ReaderEvent>,
    hwnd: Arc<AtomicIsize>,
    active: Arc<AtomicBool>,
    boss_hidden: Arc<AtomicBool>,
    _thread: Option<JoinHandle<()>>,
}

impl ReaderController {
    pub fn spawn(waker: Option<Waker>) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel::<ReaderCmd>();
        let (evt_tx, evt_rx) = mpsc::channel::<ReaderEvent>();
        let hwnd_atomic = Arc::new(AtomicIsize::new(0));
        let active_atomic = Arc::new(AtomicBool::new(false));
        let boss_hidden_atomic = Arc::new(AtomicBool::new(false));

        let hwnd_clone = hwnd_atomic.clone();
        let active_clone = active_atomic.clone();
        let boss_clone = boss_hidden_atomic.clone();

        let handle = thread::spawn(move || {
            run_win32_reader_thread(
                cmd_rx,
                evt_tx,
                waker,
                hwnd_clone,
                active_clone,
                boss_clone,
            );
        });

        Self {
            cmd_tx,
            evt_rx,
            hwnd: hwnd_atomic,
            active: active_atomic,
            boss_hidden: boss_hidden_atomic,
            _thread: Some(handle),
        }
    }

    pub fn send(&self, cmd: ReaderCmd) {
        let _ = self.cmd_tx.send(cmd);
        let raw = self.hwnd.load(Ordering::SeqCst);
        if raw != 0 {
            unsafe {
                let _ = PostMessageW(raw as HWND, WM_APP_CMD, 0, 0);
            }
        }
    }

    pub fn drain_events(&self) -> Vec<ReaderEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.evt_rx.try_recv() {
            out.push(ev);
        }
        out
    }

    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::SeqCst)
    }

    pub fn is_boss_hidden(&self) -> bool {
        self.boss_hidden.load(Ordering::SeqCst)
    }
}

/// Enumerates installed Windows font families, putting common Chinese/code fonts first.
pub fn enumerate_system_fonts() -> Vec<String> {
    unsafe extern "system" fn enum_font_cb(
        lpelfe: *const LOGFONTW,
        _lpntme: *const windows_sys::Win32::Graphics::Gdi::TEXTMETRICW,
        _font_type: u32,
        lparam: LPARAM,
    ) -> i32 {
        unsafe {
            if lpelfe.is_null() || lparam == 0 {
                return 1;
            }
            let lf = &*lpelfe;
            let len = lf
                .lfFaceName
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(lf.lfFaceName.len());
            if len > 0 {
                let name = String::from_utf16_lossy(&lf.lfFaceName[..len]);
                // Skip vertical `@` fonts
                if !name.is_empty() && !name.starts_with('@') {
                    let set = &mut *(lparam as *mut BTreeSet<String>);
                    set.insert(name);
                }
            }
            1
        }
    }

    let mut set = BTreeSet::new();
    unsafe {
        let hdc = GetDC(std::ptr::null_mut());
        if !hdc.is_null() {
            let mut lf: LOGFONTW = std::mem::zeroed();
            lf.lfCharSet = DEFAULT_CHARSET as u8;
            EnumFontFamiliesExW(
                hdc,
                &mut lf,
                Some(enum_font_cb),
                (&mut set as *mut BTreeSet<String>) as LPARAM,
                0,
            );
            ReleaseDC(std::ptr::null_mut(), hdc);
        }
    }

    let preferred = [
        "Microsoft YaHei UI",
        "Microsoft YaHei",
        "PingFang SC",
        "Noto Sans SC",
        "Source Han Sans SC",
        "SimSun",
        "SimHei",
        "KaiTi",
        "FangSong",
        "Consolas",
        "Cascadia Code",
        "JetBrains Mono",
        "Segoe UI",
    ];
    let mut out = Vec::new();
    for p in preferred {
        if set.remove(p) {
            out.push(p.to_string());
        }
    }
    for rest in set {
        out.push(rest);
    }
    if out.is_empty() {
        out.push("Microsoft YaHei UI".to_string());
    }
    out
}

// ---------------------------------------------------------------------------
// Internal Win32 Reader Thread State
// ---------------------------------------------------------------------------

struct ReaderRuntime {
    hwnd: HWND,
    cmd_rx: Receiver<ReaderCmd>,
    evt_tx: Sender<ReaderEvent>,
    waker: Option<Waker>,
    active_flag: Arc<AtomicBool>,
    boss_flag: Arc<AtomicBool>,

    config: ReaderConfig,
    book_id: Option<String>,
    book: Option<Arc<LoadedBook>>,
    char_offset: usize,
    page_history: Vec<usize>,
    last_rendered_next_offset: usize,
    last_page_len: usize,

    is_open: bool,
    boss_hidden: bool,
    visual_hide: VisualHideState,
    mouse_inside: bool,
    tracking_leave: bool,

    // Custom drag tracking
    lbtn_down: bool,
    dragging: bool,
    drag_start_cursor: POINT,
    drag_start_win: POINT,
    geometry_dirty: bool,
}

static RUNTIME_PTR: Mutex<usize> = Mutex::new(0);

impl ReaderRuntime {
    fn emit(&self, ev: ReaderEvent) {
        let _ = self.evt_tx.send(ev);
        if let Some(ref w) = self.waker {
            w.wake();
        }
    }

    fn effective_chars_per_page(&self) -> usize {
        if !self.config.auto_fit_page {
            return self.config.chars_per_page.clamp(10, 2000);
        }
        let pad = self.config.padding.clamp(2, 48);
        let footer_h = if self.config.show_progress || self.config.show_chapter {
            if self.config.single_line_mode { 0 } else { 20 }
        } else {
            0
        };
        let avail_w = (self.config.win_w - pad * 2).max(40);
        let avail_h = (self.config.win_h - pad * 2 - footer_h).max(16);
        let font_px = self.config.font_size.clamp(10, 48);
        let line_h = (font_px + self.config.line_spacing.clamp(0, 24) + 3).max(12);
        let chars_per_line = (avail_w as f32 / (font_px as f32 * 0.96)).floor().max(4.0) as usize;
        if self.config.single_line_mode {
            return chars_per_line.saturating_sub(if self.config.show_progress { 6 } else { 0 }).max(6);
        }
        let lines = (avail_h / line_h).max(1) as usize;
        (chars_per_line * lines).clamp(12, 2400)
    }

    fn current_chapter_title(&self) -> String {
        self.book
            .as_ref()
            .and_then(|b| b.chapter_at(self.char_offset))
            .map(|(_, c)| c.title.clone())
            .unwrap_or_default()
    }

    fn notify_progress(&self) {
        if let Some(ref id) = self.book_id {
            self.emit(ReaderEvent::ProgressChanged {
                book_id: id.clone(),
                char_offset: self.char_offset,
                current_chapter: self.current_chapter_title(),
            });
        }
    }

    fn next_page(&mut self) {
        let Some(ref book) = self.book else {
            return;
        };
        let total = book.total_chars();
        if total == 0 {
            return;
        }
        let next = self.last_rendered_next_offset;
        if next > self.char_offset && next < total {
            self.page_history.push(self.char_offset);
            if self.page_history.len() > 200 {
                self.page_history.remove(0);
            }
            self.char_offset = next;
            self.notify_progress();
            self.render();
        }
    }

    fn prev_page(&mut self) {
        let Some(ref book) = self.book else {
            return;
        };
        if let Some(prev) = self.page_history.pop() {
            self.char_offset = prev;
        } else {
            let step = self.last_page_len.max(self.effective_chars_per_page());
            self.char_offset = book.prev_page_offset(self.char_offset, step);
        }
        self.notify_progress();
        self.render();
    }

    fn prev_chapter(&mut self) {
        let Some(ref book) = self.book else {
            return;
        };
        self.page_history.clear();
        self.char_offset = book.prev_chapter_offset(self.char_offset);
        self.notify_progress();
        self.render();
    }

    fn next_chapter(&mut self) {
        let Some(ref book) = self.book else {
            return;
        };
        self.page_history.clear();
        self.char_offset = book.next_chapter_offset(self.char_offset);
        self.notify_progress();
        self.render();
    }

    fn jump_to(&mut self, offset: usize) {
        let Some(ref book) = self.book else {
            return;
        };
        self.page_history.clear();
        self.char_offset = offset.min(book.total_chars().saturating_sub(1));
        self.notify_progress();
        self.render();
    }

    fn toggle_boss_hide(&mut self) {
        if !self.is_open {
            // No floating reader open yet: toggle hiding/showing the bookshelf main window!
            self.emit(ReaderEvent::BossToggleMainWindow);
            return;
        }
        self.boss_hidden = !self.boss_hidden;
        self.boss_flag.store(self.boss_hidden, Ordering::SeqCst);
        unsafe {
            if self.boss_hidden {
                ShowWindow(self.hwnd, SW_HIDE);
            } else {
                self.visual_hide = VisualHideState::Visible;
                ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                self.render();
            }
        }
        self.sync_timers();
        self.emit(ReaderEvent::BossHiddenChanged);
    }

    fn toggle_auto_page(&mut self) {
        self.config.auto_page_enabled = !self.config.auto_page_enabled;
        self.sync_timers();
        self.emit(ReaderEvent::AutoPageChanged(self.config.auto_page_enabled));
        self.render();
    }

    fn toggle_window_move(&mut self) {
        self.config.window_move_enabled = !self.config.window_move_enabled;
        self.emit(ReaderEvent::WindowMoveChanged(self.config.window_move_enabled));
        self.render();
    }

    fn close_reader(&mut self) {
        self.notify_progress();
        self.flush_geometry_if_dirty();
        self.is_open = false;
        self.boss_hidden = false;
        self.active_flag.store(false, Ordering::SeqCst);
        self.boss_flag.store(false, Ordering::SeqCst);
        self.sync_global_hotkeys();
        self.stop_all_timers();
        unsafe {
            ShowWindow(self.hwnd, SW_HIDE);
        }
        self.emit(ReaderEvent::ReaderClosed);
    }

    fn apply_window_styles_and_geometry(&mut self, move_and_size: bool) {
        unsafe {
            let mut ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            ex |= WS_EX_LAYERED as isize;
            if self.config.hide_from_taskbar {
                ex |= WS_EX_TOOLWINDOW as isize;
            } else {
                ex &= !(WS_EX_TOOLWINDOW as isize);
            }
            SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, ex);

            let insert_after = if self.config.always_on_top {
                HWND_TOPMOST
            } else {
                HWND_NOTOPMOST
            };
            if move_and_size {
                let w = self.config.win_w.clamp(120, 2200);
                let h = self.config.win_h.clamp(28, 1400);
                self.config.win_w = w;
                self.config.win_h = h;
                SetWindowPos(
                    self.hwnd,
                    insert_after,
                    self.config.win_x,
                    self.config.win_y,
                    w,
                    h,
                    SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            } else {
                SetWindowPos(
                    self.hwnd,
                    insert_after,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
        }
    }

    fn unregister_all_hotkeys(&self) {
        unsafe {
            for id in HK_BOSS_TOGGLE..=HK_CLOSE_READER {
                let _ = UnregisterHotKey(self.hwnd, id);
            }
        }
    }

    fn sync_global_hotkeys(&self) {
        self.unregister_all_hotkeys();
        if !self.config.global_hotkeys_enabled {
            return;
        }
        // Always register Boss Key even before opening a book so Alt+H works anytime!
        unsafe {
            if let Some((mods, vk)) = parse_global_hotkey(&self.config.hk_boss_toggle) {
                let _ = RegisterHotKey(self.hwnd, HK_BOSS_TOGGLE, mods, vk);
            }
        }
        if !self.is_open {
            return;
        }
        let pairs: [(i32, &str); 7] = [
            (HK_PREV_PAGE, &self.config.hk_prev_page),
            (HK_NEXT_PAGE, &self.config.hk_next_page),
            (HK_PREV_CHAPTER, &self.config.hk_prev_chapter),
            (HK_NEXT_CHAPTER, &self.config.hk_next_chapter),
            (HK_TOGGLE_AUTO, &self.config.hk_toggle_auto),
            (HK_TOGGLE_MOVE, &self.config.hk_toggle_move),
            (HK_CLOSE_READER, &self.config.hk_close_reader),
        ];
        unsafe {
            for (id, spec) in pairs {
                if let Some((mods, vk)) = parse_global_hotkey(spec) {
                    let _ = RegisterHotKey(self.hwnd, id, mods, vk);
                }
            }
        }
    }

    fn stop_all_timers(&self) {
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_AUTO_PAGE);
            let _ = KillTimer(self.hwnd, TIMER_HOVER_CHECK);
            let _ = KillTimer(self.hwnd, TIMER_SAVE_DEBOUNCE);
        }
    }

    fn sync_timers(&self) {
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_AUTO_PAGE);
            if self.is_open && !self.boss_hidden && self.config.auto_page_enabled {
                let ms = (self.config.auto_page_interval_secs.clamp(0.5, 120.0) * 1000.0) as u32;
                let _ = SetTimer(self.hwnd, TIMER_AUTO_PAGE, ms.max(500), None);
            }
            let _ = KillTimer(self.hwnd, TIMER_HOVER_CHECK);
            if self.is_open && !self.boss_hidden && self.config.quick_hide_mode.is_enabled() {
                let _ = SetTimer(self.hwnd, TIMER_HOVER_CHECK, 120, None);
            }
        }
    }

    fn flush_geometry_if_dirty(&mut self) {
        if !self.geometry_dirty {
            return;
        }
        self.geometry_dirty = false;
        self.emit(ReaderEvent::GeometryChanged {
            x: self.config.win_x,
            y: self.config.win_y,
            w: self.config.win_w,
            h: self.config.win_h,
        });
    }

    fn update_quick_hide_on_leave(&mut self) {
        if !self.is_open || self.boss_hidden || self.dragging {
            return;
        }
        let target = match self.config.quick_hide_mode {
            QuickHideMode::Off => VisualHideState::Visible,
            QuickHideMode::MouseLeaveFullHideHoverShow
            | QuickHideMode::MouseLeaveFullHideDblClickShow => VisualHideState::FullHidden,
            QuickHideMode::MouseLeaveKeepPercentHoverShow => VisualHideState::PercentOnly,
            QuickHideMode::MouseLeaveMiniIconHoverShow
            | QuickHideMode::MouseLeaveMiniIconDblClickShow => VisualHideState::MiniIcon,
        };
        if self.visual_hide != target {
            self.visual_hide = target;
            self.render();
        }
    }

    fn update_quick_hide_on_enter(&mut self) {
        if !self.is_open || self.boss_hidden {
            return;
        }
        match self.config.quick_hide_mode {
            QuickHideMode::Off
            | QuickHideMode::MouseLeaveFullHideHoverShow
            | QuickHideMode::MouseLeaveKeepPercentHoverShow
            | QuickHideMode::MouseLeaveMiniIconHoverShow => {
                if self.visual_hide != VisualHideState::Visible {
                    self.visual_hide = VisualHideState::Visible;
                    self.render();
                }
            }
            QuickHideMode::MouseLeaveMiniIconDblClickShow
            | QuickHideMode::MouseLeaveFullHideDblClickShow => {
                // Double-click required to restore
            }
        }
    }

    fn process_commands(&mut self) -> bool {
        let mut keep_running = true;
        while let Ok(cmd) = self.cmd_rx.try_recv() {
            match cmd {
                ReaderCmd::OpenBook {
                    book_id,
                    book,
                    char_offset,
                    config,
                } => {
                    self.book_id = Some(book_id);
                    self.char_offset = char_offset.min(book.total_chars().saturating_sub(1));
                    self.book = Some(book);
                    self.page_history.clear();
                    self.config = config;
                    self.is_open = true;
                    self.boss_hidden = false;
                    self.visual_hide = VisualHideState::Visible;
                    self.active_flag.store(true, Ordering::SeqCst);
                    self.boss_flag.store(false, Ordering::SeqCst);
                    self.apply_window_styles_and_geometry(true);
                    self.sync_global_hotkeys();
                    self.sync_timers();
                    unsafe {
                        ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                    }
                    self.render();
                    self.emit(ReaderEvent::BossHiddenChanged);
                }
                ReaderCmd::ApplyConfig(new_cfg) => {
                    let geom_changed = new_cfg.win_w != self.config.win_w
                        || new_cfg.win_h != self.config.win_h
                        || new_cfg.win_x != self.config.win_x
                        || new_cfg.win_y != self.config.win_y;
                    self.config = new_cfg;
                    if !self.config.quick_hide_mode.is_enabled() {
                        self.visual_hide = VisualHideState::Visible;
                    }
                    self.sync_global_hotkeys();
                    if self.is_open {
                        self.apply_window_styles_and_geometry(geom_changed);
                        self.sync_timers();
                        self.render();
                    }
                }
                ReaderCmd::JumpTo(off) => {
                    if self.is_open {
                        if self.boss_hidden {
                            self.toggle_boss_hide();
                        }
                        self.visual_hide = VisualHideState::Visible;
                        self.jump_to(off);
                    }
                }
                ReaderCmd::PrevPage => {
                    if self.is_open && !self.boss_hidden {
                        self.prev_page();
                    }
                }
                ReaderCmd::NextPage => {
                    if self.is_open && !self.boss_hidden {
                        self.next_page();
                    }
                }
                ReaderCmd::PrevChapter => {
                    if self.is_open && !self.boss_hidden {
                        self.prev_chapter();
                    }
                }
                ReaderCmd::NextChapter => {
                    if self.is_open && !self.boss_hidden {
                        self.next_chapter();
                    }
                }
                ReaderCmd::ToggleBossHide => self.toggle_boss_hide(),
                ReaderCmd::ToggleAutoPage => {
                    if self.is_open {
                        self.toggle_auto_page();
                    }
                }
                ReaderCmd::ToggleWindowMove => {
                    if self.is_open {
                        self.toggle_window_move();
                    }
                }
                ReaderCmd::CloseReader => {
                    if self.is_open {
                        self.close_reader();
                    }
                }
                ReaderCmd::Shutdown => {
                    if self.is_open {
                        self.close_reader();
                    }
                    keep_running = false;
                }
            }
        }
        keep_running
    }

    fn show_context_menu(&mut self) {
        unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return;
            }
            let append = |id: u32, text: &str, flags: u32| {
                let w = to_wide(text);
                AppendMenuW(menu, flags, id as usize, w.as_ptr());
            };
            append(MENU_BOOKSHELF, "打开书架主界面", MF_STRING);
            append(MENU_SETTINGS, "阅读器设置...", MF_STRING);
            append(MENU_CHAPTERS, "章节跳转...", MF_STRING);
            append(MENU_SEARCH, "全文搜索跳转...", MF_STRING);
            AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            append(
                MENU_TOGGLE_AUTO,
                "自动翻页",
                MF_STRING
                    | if self.config.auto_page_enabled {
                        MF_CHECKED
                    } else {
                        MF_UNCHECKED
                    },
            );
            append(
                MENU_TOGGLE_MOVE,
                "允许拖动窗口",
                MF_STRING
                    | if self.config.window_move_enabled {
                        MF_CHECKED
                    } else {
                        MF_UNCHECKED
                    },
            );
            AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            append(MENU_BOSS_HIDE, "立即隐藏（老板键）", MF_STRING);
            append(MENU_CLOSE_READER, "关闭阅读器", MF_STRING);

            let mut pt = POINT { x: 0, y: 0 };
            GetCursorPos(&mut pt);
            let chosen = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY,
                pt.x,
                pt.y,
                0,
                self.hwnd,
                std::ptr::null(),
            ) as u32;
            DestroyMenu(menu);

            match chosen {
                MENU_BOOKSHELF => self.emit(ReaderEvent::OpenBookshelf),
                MENU_SETTINGS => self.emit(ReaderEvent::OpenSettings),
                MENU_CHAPTERS => self.emit(ReaderEvent::OpenChapters),
                MENU_SEARCH => self.emit(ReaderEvent::OpenSearch),
                MENU_TOGGLE_AUTO => self.toggle_auto_page(),
                MENU_TOGGLE_MOVE => self.toggle_window_move(),
                MENU_BOSS_HIDE => self.toggle_boss_hide(),
                MENU_CLOSE_READER => self.close_reader(),
                _ => {}
            }
        }
    }

    /// Renders the stealth floating reader window into a 32-bit premultiplied ARGB DIB
    /// and commits it with `UpdateLayeredWindow` for crisp anti-aliased text at ANY opacity.
    fn render(&mut self) {
        if !self.is_open || self.boss_hidden {
            return;
        }
        let w = self.config.win_w.clamp(120, 2200);
        let h = self.config.win_h.clamp(28, 1400);

        let (page_text, pct_str, chapter_str) = if let Some(ref book) = self.book {
            let max_chars = self.effective_chars_per_page();
            let (txt, next_off) = book.page_slice(
                self.char_offset,
                max_chars,
                self.config.single_line_mode,
            );
            self.last_rendered_next_offset = next_off;
            self.last_page_len = next_off.saturating_sub(self.char_offset).max(1);
            let pct = book.progress_pct(self.char_offset);
            let ch = book
                .chapter_at(self.char_offset)
                .map(|(_, c)| c.title.clone())
                .unwrap_or_default();
            (txt, format!("{pct:.2}%"), ch)
        } else {
            (
                "尚未打开书籍，请从书架点击封面开始阅读".to_string(),
                "0.00%".to_string(),
                String::new(),
            )
        };

        let (bg_r, bg_g, bg_b) = parse_hex_rgb(&self.config.bg_hex, (43, 43, 43));
        let (tx_r, tx_g, tx_b) = parse_hex_rgb(&self.config.text_hex, (169, 183, 198));
        let bg_alpha = ((self.config.bg_opacity as u32 * 255) / 100) as u8;
        let tx_alpha = ((self.config.text_opacity.clamp(20, 100) as u32 * 255) / 100) as u8;

        unsafe {
            let screen_dc = GetDC(std::ptr::null_mut());
            if screen_dc.is_null() {
                return;
            }

            let Some((final_dc, final_bmp, final_old, final_ptr)) =
                create_argb_dib(screen_dc, w, h)
            else {
                ReleaseDC(std::ptr::null_mut(), screen_dc);
                return;
            };

            let pixel_count = (w as usize) * (h as usize);
            let final_pixels = std::slice::from_raw_parts_mut(final_ptr, pixel_count * 4);

            match self.visual_hide {
                VisualHideState::FullHidden => {
                    // Alpha = 1/255: visually completely invisible, yet preserves Windows hover & double-click hit-testing!
                    for px in final_pixels.chunks_exact_mut(4) {
                        px[0] = 0;
                        px[1] = 0;
                        px[2] = 0;
                        px[3] = 1;
                    }
                }
                VisualHideState::MiniIcon => {
                    // Transparent click-through everywhere except a tiny 22x22 stealth indicator dot in bottom-right
                    final_pixels.fill(0);
                    let icon_sz = 20.min(w).min(h);
                    let ix0 = (w - icon_sz - 2).max(0);
                    let iy0 = (h - icon_sz - 2).max(0);
                    let cx = ix0 as f32 + icon_sz as f32 * 0.5;
                    let cy = iy0 as f32 + icon_sz as f32 * 0.5;
                    let r = (icon_sz as f32 * 0.46).max(4.0);
                    for y in iy0..(iy0 + icon_sz).min(h) {
                        for x in ix0..(ix0 + icon_sz).min(w) {
                            let dx = x as f32 + 0.5 - cx;
                            let dy = y as f32 + 0.5 - cy;
                            let d = (dx * dx + dy * dy).sqrt();
                            if d <= r {
                                let idx = ((y * w + x) as usize) * 4;
                                let (cr, cg, cb, ca) = if d <= r * 0.42 {
                                    (tx_r, tx_g, tx_b, 210u8)
                                } else {
                                    (bg_r, bg_g, bg_b, bg_alpha.max(130))
                                };
                                write_premul_bgra(&mut final_pixels[idx..idx + 4], cr, cg, cb, ca);
                            }
                        }
                    }
                }
                VisualHideState::PercentOnly => {
                    // Invisible hit-zone everywhere + crisp subtle percentage in bottom-right corner
                    for px in final_pixels.chunks_exact_mut(4) {
                        px[0] = 0;
                        px[1] = 0;
                        px[2] = 0;
                        px[3] = 1;
                    }
                    draw_text_onto_argb(
                        screen_dc,
                        final_pixels,
                        w,
                        h,
                        &pct_str,
                        &self.config.font_family,
                        12,
                        false,
                        RECT {
                            left: 4,
                            top: (h - 20).max(0),
                            right: (w - 6).max(4),
                            bottom: h,
                        },
                        DT_RIGHT | DT_SINGLELINE | DT_NOPREFIX,
                        (tx_r, tx_g, tx_b),
                        (tx_alpha / 2).max(90),
                    );
                }
                VisualHideState::Visible => {
                    // Even at 0% opacity, keep alpha=1 inside the window so hover/wheel/click still work!
                    let eff_bg_alpha = bg_alpha.max(1);
                    let premul_b = ((bg_b as u32 * eff_bg_alpha as u32) / 255) as u8;
                    let premul_g = ((bg_g as u32 * eff_bg_alpha as u32) / 255) as u8;
                    let premul_r = ((bg_r as u32 * eff_bg_alpha as u32) / 255) as u8;
                    for px in final_pixels.chunks_exact_mut(4) {
                        px[0] = premul_b;
                        px[1] = premul_g;
                        px[2] = premul_r;
                        px[3] = eff_bg_alpha;
                    }

                    // Optional subtle 1px border (or very faint resize hint when border enabled)
                    if self.config.show_border {
                        let br_a = 90u8;
                        for x in 0..w {
                            for y in [0, h - 1] {
                                let idx = ((y * w + x) as usize) * 4;
                                blend_over_bgra(
                                    &mut final_pixels[idx..idx + 4],
                                    tx_r,
                                    tx_g,
                                    tx_b,
                                    br_a,
                                );
                            }
                        }
                        for y in 1..(h - 1) {
                            for x in [0, w - 1] {
                                let idx = ((y * w + x) as usize) * 4;
                                blend_over_bgra(
                                    &mut final_pixels[idx..idx + 4],
                                    tx_r,
                                    tx_g,
                                    tx_b,
                                    br_a,
                                );
                            }
                        }
                    }

                    let pad = self.config.padding.clamp(2, 48);
                    let show_footer =
                        !self.config.single_line_mode && (self.config.show_progress || self.config.show_chapter);
                    let footer_h = if show_footer { 18 } else { 0 };

                    if self.config.single_line_mode {
                        let right_reserve = if self.config.show_progress { 56 } else { 0 };
                        let text_rect = RECT {
                            left: pad,
                            top: ((h - self.config.font_size - 4) / 2).max(2),
                            right: (w - pad - right_reserve).max(pad + 16),
                            bottom: (h - 2).max(pad + 8),
                        };
                        draw_text_onto_argb(
                            screen_dc,
                            final_pixels,
                            w,
                            h,
                            &page_text,
                            &self.config.font_family,
                            self.config.font_size,
                            self.config.font_bold,
                            text_rect,
                            DT_LEFT | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                            (tx_r, tx_g, tx_b),
                            tx_alpha,
                        );
                        if self.config.show_progress {
                            let pct_rect = RECT {
                                left: (w - pad - 54).max(pad),
                                top: ((h - 14) / 2).max(2),
                                right: (w - pad).max(pad + 8),
                                bottom: h,
                            };
                            draw_text_onto_argb(
                                screen_dc,
                                final_pixels,
                                w,
                                h,
                                &pct_str,
                                &self.config.font_family,
                                12,
                                false,
                                pct_rect,
                                DT_RIGHT | DT_SINGLELINE | DT_NOPREFIX,
                                (tx_r, tx_g, tx_b),
                                ((tx_alpha as u32 * 70) / 100) as u8,
                            );
                        }
                    } else {
                        let body_rect = RECT {
                            left: pad,
                            top: pad,
                            right: (w - pad).max(pad + 20),
                            bottom: (h - pad - footer_h).max(pad + 14),
                        };
                        draw_multiline_text_onto_argb(
                            screen_dc,
                            final_pixels,
                            w,
                            h,
                            &page_text,
                            &self.config.font_family,
                            self.config.font_size,
                            self.config.font_bold,
                            self.config.line_spacing,
                            body_rect,
                            (tx_r, tx_g, tx_b),
                            tx_alpha,
                        );

                        if show_footer {
                            let foot_top = (h - footer_h - (pad / 2).min(4)).max(pad);
                            let footer_alpha = ((tx_alpha as u32 * 65) / 100) as u8;
                            if self.config.show_chapter && !chapter_str.is_empty() {
                                let mut left_label = chapter_str.clone();
                                if self.config.auto_page_enabled {
                                    left_label.push_str("  [自动]");
                                }
                                let ch_rect = RECT {
                                    left: pad,
                                    top: foot_top,
                                    right: (w - pad - 62).max(pad + 10),
                                    bottom: h - 2,
                                };
                                draw_text_onto_argb(
                                    screen_dc,
                                    final_pixels,
                                    w,
                                    h,
                                    &left_label,
                                    &self.config.font_family,
                                    12,
                                    false,
                                    ch_rect,
                                    DT_LEFT | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                                    (tx_r, tx_g, tx_b),
                                    footer_alpha,
                                );
                            }
                            if self.config.show_progress {
                                let pct_rect = RECT {
                                    left: (w - pad - 60).max(pad),
                                    top: foot_top,
                                    right: (w - pad).max(pad + 10),
                                    bottom: h - 2,
                                };
                                draw_text_onto_argb(
                                    screen_dc,
                                    final_pixels,
                                    w,
                                    h,
                                    &pct_str,
                                    &self.config.font_family,
                                    12,
                                    false,
                                    pct_rect,
                                    DT_RIGHT | DT_SINGLELINE | DT_NOPREFIX,
                                    (tx_r, tx_g, tx_b),
                                    footer_alpha,
                                );
                            }
                        }
                    }
                }
            }

            let pt_dst = POINT {
                x: self.config.win_x,
                y: self.config.win_y,
            };
            let size = SIZE { cx: w, cy: h };
            let pt_src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };

            UpdateLayeredWindow(
                self.hwnd,
                screen_dc,
                &pt_dst,
                &size,
                final_dc,
                &pt_src,
                0,
                &blend,
                ULW_ALPHA,
            );

            SelectObject(final_dc, final_old);
            DeleteObject(final_bmp as _);
            DeleteDC(final_dc);
            ReleaseDC(std::ptr::null_mut(), screen_dc);
        }
    }
}

fn run_win32_reader_thread(
    cmd_rx: Receiver<ReaderCmd>,
    evt_tx: Sender<ReaderEvent>,
    waker: Option<Waker>,
    hwnd_atomic: Arc<AtomicIsize>,
    active_atomic: Arc<AtomicBool>,
    boss_atomic: Arc<AtomicBool>,
) {
    let class_name = to_wide("RToolsSecretReaderFloatingClass");
    let title = to_wide("SecretReader");

    unsafe {
        let wc = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(reader_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: std::ptr::null_mut(),
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class_name.as_ptr(),
        };
        RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            260,
            680,
            520,
            126,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return;
        }

        let mut rt = Box::new(ReaderRuntime {
            hwnd,
            cmd_rx,
            evt_tx,
            waker,
            active_flag: active_atomic,
            boss_flag: boss_atomic,
            config: ReaderConfig::default(),
            book_id: None,
            book: None,
            char_offset: 0,
            page_history: Vec::new(),
            last_rendered_next_offset: 0,
            last_page_len: 120,
            is_open: false,
            boss_hidden: false,
            visual_hide: VisualHideState::Visible,
            mouse_inside: false,
            tracking_leave: false,
            lbtn_down: false,
            dragging: false,
            drag_start_cursor: POINT { x: 0, y: 0 },
            drag_start_win: POINT { x: 0, y: 0 },
            geometry_dirty: false,
        });

        let raw_ptr = (&mut *rt as *mut ReaderRuntime) as usize;
        if let Ok(mut guard) = RUNTIME_PTR.lock() {
            *guard = raw_ptr;
        }
        hwnd_atomic.store(hwnd as isize, Ordering::SeqCst);

        // Register default Boss Key immediately & process any queued startup commands
        rt.sync_global_hotkeys();
        if !rt.process_commands() {
            DestroyWindow(hwnd);
            if let Ok(mut guard) = RUNTIME_PTR.lock() {
                *guard = 0;
            }
            hwnd_atomic.store(0, Ordering::SeqCst);
            return;
        }

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        if let Ok(mut guard) = RUNTIME_PTR.lock() {
            *guard = 0;
        }
        hwnd_atomic.store(0, Ordering::SeqCst);
        let _ = rt;
    }
}

unsafe fn with_runtime<F, R>(f: F) -> Option<R>
where
    F: FnOnce(&mut ReaderRuntime) -> R,
{
    let ptr = RUNTIME_PTR.lock().ok().map(|g| *g).unwrap_or(0);
    if ptr == 0 {
        return None;
    }
    let rt = unsafe { &mut *(ptr as *mut ReaderRuntime) };
    Some(f(rt))
}

unsafe extern "system" fn reader_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        match msg {
            WM_APP_CMD => {
                let keep = with_runtime(|rt| rt.process_commands()).unwrap_or(false);
                if !keep {
                    DestroyWindow(hwnd);
                    PostQuitMessage(0);
                }
                0
            }
            WM_HOTKEY => {
                let id = wparam as i32;
                let _ = with_runtime(|rt| match id {
                    HK_BOSS_TOGGLE => rt.toggle_boss_hide(),
                    HK_PREV_PAGE => {
                        if rt.is_open && !rt.boss_hidden {
                            rt.prev_page();
                        }
                    }
                    HK_NEXT_PAGE => {
                        if rt.is_open && !rt.boss_hidden {
                            rt.next_page();
                        }
                    }
                    HK_PREV_CHAPTER => {
                        if rt.is_open && !rt.boss_hidden {
                            rt.prev_chapter();
                        }
                    }
                    HK_NEXT_CHAPTER => {
                        if rt.is_open && !rt.boss_hidden {
                            rt.next_chapter();
                        }
                    }
                    HK_TOGGLE_AUTO => {
                        if rt.is_open {
                            rt.toggle_auto_page();
                        }
                    }
                    HK_TOGGLE_MOVE => {
                        if rt.is_open {
                            rt.toggle_window_move();
                        }
                    }
                    HK_CLOSE_READER => {
                        if rt.is_open {
                            rt.close_reader();
                        }
                    }
                    _ => {}
                });
                0
            }
            WM_TIMER => {
                let tid = wparam;
                let _ = with_runtime(|rt| match tid {
                    TIMER_AUTO_PAGE => {
                        if rt.is_open
                            && !rt.boss_hidden
                            && rt.config.auto_page_enabled
                            && rt.visual_hide == VisualHideState::Visible
                        {
                            rt.next_page();
                        }
                    }
                    TIMER_HOVER_CHECK => {
                        if rt.is_open && !rt.boss_hidden && rt.config.quick_hide_mode.is_enabled() {
                            let mut pt = POINT { x: 0, y: 0 };
                            let mut rc: RECT = std::mem::zeroed();
                            if GetCursorPos(&mut pt) != 0 && GetWindowRect(hwnd, &mut rc) != 0 {
                                let inside = pt.x >= rc.left
                                    && pt.x < rc.right
                                    && pt.y >= rc.top
                                    && pt.y < rc.bottom;
                                if !inside && rt.mouse_inside {
                                    rt.mouse_inside = false;
                                    rt.tracking_leave = false;
                                    rt.update_quick_hide_on_leave();
                                } else if inside && !rt.mouse_inside {
                                    rt.mouse_inside = true;
                                    rt.update_quick_hide_on_enter();
                                }
                            }
                        }
                    }
                    TIMER_SAVE_DEBOUNCE => {
                        let _ = KillTimer(hwnd, TIMER_SAVE_DEBOUNCE);
                        rt.flush_geometry_if_dirty();
                    }
                    _ => {}
                });
                0
            }
            WM_NCHITTEST => {
                // Allow crisp 6px edge/corner resizing whenever reader is visible and not in hidden/mini mode
                let hit = with_runtime(|rt| {
                    if !rt.is_open
                        || rt.boss_hidden
                        || rt.visual_hide != VisualHideState::Visible
                    {
                        return HTCLIENT as isize;
                    }
                    // Allow resizing whenever quick_hide is Off OR custom_drag is enabled
                    if rt.config.quick_hide_mode.is_enabled() && !rt.config.custom_drag_enabled {
                        return HTCLIENT as isize;
                    }
                    let sx = (lparam as u32 & 0xFFFF) as i16 as i32;
                    let sy = ((lparam as u32 >> 16) & 0xFFFF) as i16 as i32;
                    let mut rc: RECT = std::mem::zeroed();
                    if GetWindowRect(hwnd, &mut rc) == 0 {
                        return HTCLIENT as isize;
                    }
                    let b = 6;
                    let left = sx - rc.left < b;
                    let right = rc.right - sx < b;
                    let top = sy - rc.top < b;
                    let bottom = rc.bottom - sy < b;
                    match (left, right, top, bottom) {
                        (true, _, true, _) => HTTOPLEFT as isize,
                        (_, true, true, _) => HTTOPRIGHT as isize,
                        (true, _, _, true) => HTBOTTOMLEFT as isize,
                        (_, true, _, true) => HTBOTTOMRIGHT as isize,
                        (true, _, _, _) => HTLEFT as isize,
                        (_, true, _, _) => HTRIGHT as isize,
                        (_, _, true, _) => HTTOP as isize,
                        (_, _, _, true) => HTBOTTOM as isize,
                        _ => HTCLIENT as isize,
                    }
                })
                .unwrap_or(HTCLIENT as isize);
                hit
            }
            WM_SIZE => {
                let _ = with_runtime(|rt| {
                    let mut rc: RECT = std::mem::zeroed();
                    if GetWindowRect(hwnd, &mut rc) != 0 {
                        let nw = (rc.right - rc.left).clamp(120, 2200);
                        let nh = (rc.bottom - rc.top).clamp(28, 1400);
                        rt.config.win_x = rc.left;
                        rt.config.win_y = rc.top;
                        rt.config.win_w = nw;
                        rt.config.win_h = nh;
                        rt.geometry_dirty = true;
                        let _ = SetTimer(hwnd, TIMER_SAVE_DEBOUNCE, 600, None);
                        rt.render();
                    }
                });
                0
            }
            WM_MOUSEMOVE => {
                let _ = with_runtime(|rt| {
                    if !rt.tracking_leave {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut tme);
                        rt.tracking_leave = true;
                    }
                    if !rt.mouse_inside {
                        rt.mouse_inside = true;
                        rt.update_quick_hide_on_enter();
                    }
                    if rt.lbtn_down && rt.config.window_move_enabled {
                        let mut pt = POINT { x: 0, y: 0 };
                        if GetCursorPos(&mut pt) != 0 {
                            let dx = pt.x - rt.drag_start_cursor.x;
                            let dy = pt.y - rt.drag_start_cursor.y;
                            if !rt.dragging && (dx.abs() > 4 || dy.abs() > 4) {
                                rt.dragging = true;
                            }
                            if rt.dragging {
                                let nx = rt.drag_start_win.x + dx;
                                let ny = rt.drag_start_win.y + dy;
                                rt.config.win_x = nx;
                                rt.config.win_y = ny;
                                rt.geometry_dirty = true;
                                SetWindowPos(
                                    hwnd,
                                    std::ptr::null_mut(),
                                    nx,
                                    ny,
                                    0,
                                    0,
                                    SWP_NOSIZE | SWP_NOACTIVATE | 0x0004, // SWP_NOZORDER
                                );
                            }
                        }
                    }
                });
                0
            }
            WM_MOUSELEAVE => {
                let _ = with_runtime(|rt| {
                    rt.tracking_leave = false;
                    rt.mouse_inside = false;
                    rt.update_quick_hide_on_leave();
                });
                0
            }
            WM_LBUTTONDOWN => {
                let _ = with_runtime(|rt| {
                    let mut pt = POINT { x: 0, y: 0 };
                    GetCursorPos(&mut pt);
                    let mut rc: RECT = std::mem::zeroed();
                    GetWindowRect(hwnd, &mut rc);
                    rt.lbtn_down = true;
                    rt.dragging = false;
                    rt.drag_start_cursor = pt;
                    rt.drag_start_win = POINT {
                        x: rc.left,
                        y: rc.top,
                    };
                    SetCapture(hwnd);
                });
                0
            }
            WM_LBUTTONUP => {
                let _ = with_runtime(|rt| {
                    let was_dragging = rt.dragging;
                    let was_down = rt.lbtn_down;
                    rt.lbtn_down = false;
                    rt.dragging = false;
                    ReleaseCapture();
                    if was_dragging {
                        rt.flush_geometry_if_dirty();
                    } else if was_down
                        && rt.visual_hide == VisualHideState::Visible
                        && rt.config.mouse_page_turn
                    {
                        if rt.config.reverse_mouse_page {
                            rt.prev_page();
                        } else {
                            rt.next_page();
                        }
                    }
                });
                0
            }
            WM_LBUTTONDBLCLK => {
                let _ = with_runtime(|rt| {
                    if rt.visual_hide != VisualHideState::Visible {
                        rt.visual_hide = VisualHideState::Visible;
                        rt.render();
                    } else if rt.config.mouse_page_turn {
                        if rt.config.reverse_mouse_page {
                            rt.prev_page();
                        } else {
                            rt.next_page();
                        }
                    }
                });
                0
            }
            WM_RBUTTONUP => {
                let _ = with_runtime(|rt| {
                    let shift_held = (GetKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0;
                    if rt.visual_hide == VisualHideState::Visible
                        && rt.config.mouse_page_turn
                        && !shift_held
                    {
                        if rt.config.reverse_mouse_page {
                            rt.next_page();
                        } else {
                            rt.prev_page();
                        }
                    } else {
                        rt.show_context_menu();
                    }
                });
                0
            }
            WM_MBUTTONUP => {
                let _ = with_runtime(|rt| {
                    rt.show_context_menu();
                });
                0
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam >> 16) as u16) as i16;
                let _ = with_runtime(|rt| {
                    if rt.is_open
                        && !rt.boss_hidden
                        && rt.visual_hide == VisualHideState::Visible
                        && rt.config.wheel_page_turn
                    {
                        if delta < 0 {
                            rt.next_page();
                        } else if delta > 0 {
                            rt.prev_page();
                        }
                    }
                });
                0
            }
            WM_KEYDOWN => {
                let vk = wparam as u32;
                let _ = with_runtime(|rt| {
                    if !rt.is_open || rt.boss_hidden {
                        return;
                    }
                    if vk == VK_ESCAPE as u32 {
                        rt.toggle_boss_hide();
                        return;
                    }
                    if parse_vk_token(&rt.config.key_prev_page) == Some(vk) {
                        rt.prev_page();
                    } else if parse_vk_token(&rt.config.key_next_page) == Some(vk) {
                        rt.next_page();
                    } else if parse_vk_token(&rt.config.key_prev_chapter) == Some(vk) {
                        rt.prev_chapter();
                    } else if parse_vk_token(&rt.config.key_next_chapter) == Some(vk) {
                        rt.next_chapter();
                    }
                });
                0
            }
            WM_DESTROY => {
                let _ = with_runtime(|rt| {
                    rt.unregister_all_hotkeys();
                    rt.stop_all_timers();
                });
                // Flush pending messages cleanly
                let mut tmp: MSG = std::mem::zeroed();
                while PeekMessageW(&mut tmp, hwnd, 0, 0, PM_REMOVE) != 0 {}
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

// ---------------------------------------------------------------------------
// High-craft Per-Pixel Alpha DIB & Text Compositing Helpers
// ---------------------------------------------------------------------------

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn rgb_colorref(r: u8, g: u8, b: u8) -> COLORREF {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

fn write_premul_bgra(dst: &mut [u8], r: u8, g: u8, b: u8, a: u8) {
    let a32 = a as u32;
    dst[0] = ((b as u32 * a32) / 255) as u8;
    dst[1] = ((g as u32 * a32) / 255) as u8;
    dst[2] = ((r as u32 * a32) / 255) as u8;
    dst[3] = a;
}

/// Porter-Duff `SRC_OVER` blending straight `(sr, sg, sb, sa)` over premultiplied BGRA `dst`.
fn blend_over_bgra(dst: &mut [u8], sr: u8, sg: u8, sb: u8, sa: u8) {
    if sa == 0 {
        return;
    }
    let sa32 = sa as u32;
    let inv = 255 - sa32;
    let src_b = (sb as u32 * sa32) / 255;
    let src_g = (sg as u32 * sa32) / 255;
    let src_r = (sr as u32 * sa32) / 255;

    dst[0] = (src_b + (dst[0] as u32 * inv) / 255).min(255) as u8;
    dst[1] = (src_g + (dst[1] as u32 * inv) / 255).min(255) as u8;
    dst[2] = (src_r + (dst[2] as u32 * inv) / 255).min(255) as u8;
    dst[3] = (sa32 + (dst[3] as u32 * inv) / 255).min(255) as u8;
}

unsafe fn create_argb_dib(
    screen_dc: HDC,
    w: i32,
    h: i32,
) -> Option<(HDC, HBITMAP, *mut core::ffi::c_void, *mut u8)> {
    unsafe {
        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.is_null() {
            return None;
        }
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w;
        bi.bmiHeader.biHeight = -h; // top-down
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB;

        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let bmp = CreateDIBSection(
            screen_dc,
            &bi,
            DIB_RGB_COLORS,
            &mut bits,
            std::ptr::null_mut(),
            0,
        );
        if bmp.is_null() || bits.is_null() {
            DeleteDC(mem_dc);
            return None;
        }
        let old = SelectObject(mem_dc, bmp as _);
        Some((mem_dc, bmp, old, bits as *mut u8))
    }
}

unsafe fn create_gdi_font(family: &str, px_size: i32, bold: bool) -> *mut core::ffi::c_void {
    unsafe {
        let wide = to_wide(family);
        CreateFontW(
            -px_size.clamp(10, 64),
            0,
            0,
            0,
            if bold { FW_BOLD as i32 } else { FW_NORMAL as i32 },
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            ANTIALIASED_QUALITY as u32,
            (DEFAULT_PITCH | FF_DONTCARE) as u32,
            wide.as_ptr(),
        )
    }
}

/// Renders anti-aliased text in white-on-black mask DIB and composites cleanly with true alpha
/// onto the premultiplied BGRA surface (eliminating the classic GDI 0-alpha text bug!).
#[allow(clippy::too_many_arguments)]
unsafe fn draw_text_onto_argb(
    screen_dc: HDC,
    dst_pixels: &mut [u8],
    w: i32,
    h: i32,
    text: &str,
    font_family: &str,
    font_size: i32,
    bold: bool,
    mut rect: RECT,
    flags: u32,
    color: (u8, u8, u8),
    opacity: u8,
) {
    if text.is_empty() || rect.right <= rect.left || rect.bottom <= rect.top {
        return;
    }
    unsafe {
        let Some((mask_dc, mask_bmp, mask_old, mask_ptr)) = create_argb_dib(screen_dc, w, h)
        else {
            return;
        };
        let total = (w as usize) * (h as usize) * 4;
        std::ptr::write_bytes(mask_ptr, 0, total);

        let hfont = create_gdi_font(font_family, font_size, bold);
        let old_font = SelectObject(mask_dc, hfont);
        SetBkMode(mask_dc, TRANSPARENT as i32);
        SetTextColor(mask_dc, rgb_colorref(255, 255, 255));

        let wide: Vec<u16> = OsStr::new(text).encode_wide().collect();
        DrawTextW(mask_dc, wide.as_ptr(), wide.len() as i32, &mut rect, flags);

        let mask_pixels = std::slice::from_raw_parts(mask_ptr, total);
        let x0 = rect.left.clamp(0, w) as usize;
        let x1 = rect.right.clamp(0, w) as usize;
        let y0 = rect.top.clamp(0, h) as usize;
        let y1 = rect.bottom.clamp(0, h) as usize;
        let stride = w as usize;

        for y in y0..y1 {
            let row_base = y * stride;
            for x in x0..x1 {
                let idx = (row_base + x) * 4;
                // White-on-black antialiased grayscale coverage is stored in B/G/R
                let cov = mask_pixels[idx];
                if cov > 0 {
                    let eff_a = ((cov as u32 * opacity as u32) / 255) as u8;
                    blend_over_bgra(
                        &mut dst_pixels[idx..idx + 4],
                        color.0,
                        color.1,
                        color.2,
                        eff_a,
                    );
                }
            }
        }

        SelectObject(mask_dc, old_font);
        DeleteObject(hfont);
        SelectObject(mask_dc, mask_old);
        DeleteObject(mask_bmp as _);
        DeleteDC(mask_dc);
    }
}

/// Renders multiline reading text with customizable extra `line_spacing`.
#[allow(clippy::too_many_arguments)]
unsafe fn draw_multiline_text_onto_argb(
    screen_dc: HDC,
    dst_pixels: &mut [u8],
    w: i32,
    h: i32,
    text: &str,
    font_family: &str,
    font_size: i32,
    bold: bool,
    line_spacing: i32,
    rect: RECT,
    color: (u8, u8, u8),
    opacity: u8,
) {
    if text.is_empty() || rect.right <= rect.left || rect.bottom <= rect.top {
        return;
    }
    if line_spacing <= 2 {
        unsafe {
            draw_text_onto_argb(
                screen_dc,
                dst_pixels,
                w,
                h,
                text,
                font_family,
                font_size,
                bold,
                rect,
                DT_LEFT | DT_TOP | DT_WORDBREAK | DT_NOPREFIX,
                color,
                opacity,
            );
        }
        return;
    }

    // Wrap lines cleanly by width approximation so custom line_spacing works smoothly
    let avail_w = (rect.right - rect.left).max(20) as f32;
    let avg_cjk = (font_size.clamp(10, 64) as f32) * 0.98;
    let avg_ascii = avg_cjk * 0.54;
    let line_step = font_size.clamp(10, 64) + line_spacing.clamp(0, 24) + 2;

    let mut lines: Vec<String> = Vec::new();
    for para in text.split('\n') {
        if para.is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut cur = String::new();
        let mut cur_w = 0.0f32;
        let chars_vec: Vec<char> = para.chars().collect();
        let mut i = 0;
        while i < chars_vec.len() {
            let ch = chars_vec[i];
            if ch.is_ascii_alphanumeric() {
                // Keep ASCII word intact when wrapping if it fits on one line
                let start = i;
                while i < chars_vec.len() && chars_vec[i].is_ascii_alphanumeric() {
                    i += 1;
                }
                let word: String = chars_vec[start..i].iter().collect();
                let word_w = (i - start) as f32 * avg_ascii;
                if !cur.is_empty() && cur_w + word_w > avail_w && word_w <= avail_w {
                    lines.push(cur.trim_end().to_string());
                    cur = word;
                    cur_w = word_w;
                } else {
                    cur.push_str(&word);
                    cur_w += word_w;
                }
            } else {
                let cw = if ch.is_ascii() { avg_ascii } else { avg_cjk };
                if !cur.is_empty() && cur_w + cw > avail_w {
                    lines.push(cur.trim_end().to_string());
                    cur = String::new();
                    cur_w = 0.0;
                    if ch == ' ' {
                        i += 1;
                        continue;
                    }
                }
                cur.push(ch);
                cur_w += cw;
                i += 1;
            }
        }
        if !cur.is_empty() {
            lines.push(cur);
        }
    }

    unsafe {
        let Some((mask_dc, mask_bmp, mask_old, mask_ptr)) = create_argb_dib(screen_dc, w, h)
        else {
            return;
        };
        let total = (w as usize) * (h as usize) * 4;
        std::ptr::write_bytes(mask_ptr, 0, total);

        let hfont = create_gdi_font(font_family, font_size, bold);
        let old_font = SelectObject(mask_dc, hfont);
        SetBkMode(mask_dc, TRANSPARENT as i32);
        SetTextColor(mask_dc, rgb_colorref(255, 255, 255));

        let mut y = rect.top;
        for line in &lines {
            if y >= rect.bottom {
                break;
            }
            if !line.is_empty() {
                let mut lrect = RECT {
                    left: rect.left,
                    top: y,
                    right: rect.right,
                    bottom: (y + line_step).min(rect.bottom),
                };
                let wide: Vec<u16> = OsStr::new(line).encode_wide().collect();
                DrawTextW(
                    mask_dc,
                    wide.as_ptr(),
                    wide.len() as i32,
                    &mut lrect,
                    DT_LEFT | DT_TOP | DT_SINGLELINE | DT_NOPREFIX,
                );
            }
            y += line_step;
        }

        let mask_pixels = std::slice::from_raw_parts(mask_ptr, total);
        let x0 = rect.left.clamp(0, w) as usize;
        let x1 = rect.right.clamp(0, w) as usize;
        let y0 = rect.top.clamp(0, h) as usize;
        let y1 = rect.bottom.clamp(0, h) as usize;
        let stride = w as usize;

        for py in y0..y1 {
            let row_base = py * stride;
            for px in x0..x1 {
                let idx = (row_base + px) * 4;
                let cov = mask_pixels[idx];
                if cov > 0 {
                    let eff_a = ((cov as u32 * opacity as u32) / 255) as u8;
                    blend_over_bgra(
                        &mut dst_pixels[idx..idx + 4],
                        color.0,
                        color.1,
                        color.2,
                        eff_a,
                    );
                }
            }
        }

        SelectObject(mask_dc, old_font);
        DeleteObject(hfont);
        SelectObject(mask_dc, mask_old);
        DeleteObject(mask_bmp as _);
        DeleteDC(mask_dc);
    }
}
