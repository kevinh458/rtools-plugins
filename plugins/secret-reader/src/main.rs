#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod book_parser;
mod config;
mod reader_window;

use chrono::Local;
use cpui::{Color, CursorIcon, FileDialog, IconName, Key, Ui, Waker};
use rtools_plugin_sdk::db::PluginDb;
use rtools_plugin_sdk::host::{PluginCtx, WindowPlugin, WindowPluginMeta, run_window_plugin};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use book_parser::{LoadedBook, SearchHit};
use config::{
    BookEntry, BookshelfState, CAMOUFLAGE_PRESETS, QuickHideMode, ReaderConfig, format_hex_rgb,
    parse_hex_rgb,
};
use reader_window::{ReaderCmd, ReaderController, ReaderEvent};

const PLUGIN_ID: &str = "secret-reader";
const DB_KEY_CONFIG: &str = "reader_config";
const DB_KEY_BOOKSHELF: &str = "bookshelf_state";
const DIALOG_IMPORT_BOOKS: &str = "import_local_books";

const MODAL_SETTINGS: &str = "settings_sheet";
const MODAL_CHAPTERS: &str = "chapters_dialog";
const MODAL_SEARCH: &str = "search_dialog";
const MODAL_HELP: &str = "help_dialog";

const COVER_PALETTES: &[(u32, u32)] = &[
    (0x0f766e, 0x14b8a6), // Teal
    (0x1d4ed8, 0x3b82f6), // Royal Blue
    (0x6d28d9, 0x8b5cf6), // Violet
    (0xb45309, 0xf59e0b), // Amber
    (0xbe123c, 0xf43f5e), // Rose
    (0x047857, 0x10b981), // Emerald
    (0x334155, 0x64748b), // Slate
    (0x0369a1, 0x0ea5e9), // Sky
];

struct SecretReaderApp {
    db: PluginDb,
    config: ReaderConfig,
    bookshelf: BookshelfState,
    system_fonts: Vec<String>,

    // Runtime state
    reader: Option<ReaderController>,
    active_book_id: Option<String>,
    loaded_cache: HashMap<String, Arc<LoadedBook>>,
    main_window_hidden: bool,
    book_filter: String,

    // Settings numeric/string drafts synced with config
    draft_win_w: String,
    draft_win_h: String,
    draft_chars_per_page: String,
    draft_auto_secs: String,
    settings_tab: usize,

    // Chapter jump modal state
    chapter_book_id: Option<String>,
    chapter_filter: String,
    chapter_page: usize,

    // Full-text search jump modal state
    search_book_id: Option<String>,
    search_query: String,
    search_hits: Vec<SearchHit>,
    search_executed: bool,

    // Pending modal open requests triggered from Win32 reader context menu
    pending_open_modal: Option<&'static str>,
}

impl SecretReaderApp {
    fn new() -> Self {
        let db = PluginDb::new(PLUGIN_ID);
        let config: ReaderConfig = db.get_item(DB_KEY_CONFIG).unwrap_or_default();
        let bookshelf: BookshelfState = db.get_item(DB_KEY_BOOKSHELF).unwrap_or_default();
        let system_fonts = reader_window::enumerate_system_fonts();

        let draft_win_w = config.win_w.to_string();
        let draft_win_h = config.win_h.to_string();
        let draft_chars_per_page = config.chars_per_page.to_string();
        let draft_auto_secs = format!("{:.1}", config.auto_page_interval_secs);

        Self {
            db,
            config,
            bookshelf,
            system_fonts,
            reader: None,
            active_book_id: None,
            loaded_cache: HashMap::new(),
            main_window_hidden: false,
            book_filter: String::new(),
            draft_win_w,
            draft_win_h,
            draft_chars_per_page,
            draft_auto_secs,
            settings_tab: 0,
            chapter_book_id: None,
            chapter_filter: String::new(),
            chapter_page: 0,
            search_book_id: None,
            search_query: String::new(),
            search_hits: Vec::new(),
            search_executed: false,
            pending_open_modal: None,
        }
    }

    fn ensure_reader(&mut self, waker: Option<Waker>) -> &ReaderController {
        if self.reader.is_none() {
            let ctrl = ReaderController::spawn(waker);
            ctrl.send(ReaderCmd::ApplyConfig(self.config.clone()));
            self.reader = Some(ctrl);
        }
        self.reader.as_ref().expect("reader initialized")
    }

    fn save_config(&self) {
        let _ = self.db.set_item(DB_KEY_CONFIG, &self.config);
    }

    fn save_bookshelf(&self) {
        let _ = self.db.set_item(DB_KEY_BOOKSHELF, &self.bookshelf);
    }

    fn sync_drafts_from_config(&mut self) {
        self.draft_win_w = self.config.win_w.to_string();
        self.draft_win_h = self.config.win_h.to_string();
        self.draft_chars_per_page = self.config.chars_per_page.to_string();
        self.draft_auto_secs = format!("{:.1}", self.config.auto_page_interval_secs);
    }

    fn apply_config_live(&mut self) {
        self.save_config();
        if let Some(ref reader) = self.reader {
            reader.send(ReaderCmd::ApplyConfig(self.config.clone()));
        }
    }

    fn load_book_cached(&mut self, book_id: &str, force_reload: bool) -> Result<Arc<LoadedBook>, String> {
        if !force_reload
            && let Some(cached) = self.loaded_cache.get(book_id)
        {
            return Ok(cached.clone());
        }
        let path_str = self
            .bookshelf
            .books
            .iter()
            .find(|b| b.id == book_id)
            .map(|b| b.file_path.clone())
            .ok_or_else(|| "未找到该书籍记录".to_string())?;
        let loaded = Arc::new(book_parser::load_book(
            Path::new(&path_str),
            &self.config.custom_chapter_regex,
        )?);
        if let Some(entry) = self.bookshelf.books.iter_mut().find(|b| b.id == book_id) {
            entry.total_chars = loaded.total_chars();
            entry.chapter_count = loaded.chapters.len();
            if let Some((_, ch)) = loaded.chapter_at(entry.char_offset) {
                entry.current_chapter = ch.title.clone();
            }
        }
        self.save_bookshelf();
        self.loaded_cache.insert(book_id.to_string(), loaded.clone());
        Ok(loaded)
    }

    fn import_book_path(&mut self, path: &Path) -> Result<String, String> {
        let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let path_str = canonical
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .to_string();

        if let Some(existing) = self
            .bookshelf
            .books
            .iter()
            .find(|b| b.file_path.eq_ignore_ascii_case(&path_str))
        {
            return Ok(existing.id.clone());
        }

        let loaded = Arc::new(book_parser::load_book(
            Path::new(&path_str),
            &self.config.custom_chapter_regex,
        )?);
        let id = format!(
            "bk_{}_{}",
            Local::now().timestamp_millis(),
            self.bookshelf.books.len() + 1
        );
        let first_ch = loaded
            .chapters
            .first()
            .map(|c| c.title.clone())
            .unwrap_or_default();
        let now_str = Local::now().format("%Y-%m-%d %H:%M").to_string();
        let entry = BookEntry {
            id: id.clone(),
            title: loaded.title.clone(),
            author: loaded.author.clone(),
            format: loaded.format.as_str().to_string(),
            file_path: path_str,
            cover_theme: self.bookshelf.books.len() % COVER_PALETTES.len(),
            total_chars: loaded.total_chars(),
            char_offset: 0,
            chapter_count: loaded.chapters.len(),
            current_chapter: first_ch,
            added_at: now_str.clone(),
            last_read_at: now_str,
        };
        self.bookshelf.books.insert(0, entry);
        self.save_bookshelf();
        self.loaded_cache.insert(id.clone(), loaded);
        Ok(id)
    }

    fn open_book_in_reader(
        &mut self,
        book_id: &str,
        override_offset: Option<usize>,
        ctx: &mut PluginCtx,
    ) {
        let loaded = match self.load_book_cached(book_id, false) {
            Ok(b) => b,
            Err(e) => {
                ctx.toast(e);
                return;
            }
        };

        let mut offset = 0usize;
        if let Some(entry) = self.bookshelf.books.iter_mut().find(|b| b.id == book_id) {
            if let Some(ov) = override_offset {
                entry.char_offset = ov.min(loaded.total_chars().saturating_sub(1));
            }
            offset = entry.char_offset;
            entry.last_read_at = Local::now().format("%Y-%m-%d %H:%M").to_string();
            if let Some((_, ch)) = loaded.chapter_at(offset) {
                entry.current_chapter = ch.title.clone();
            }
        }
        self.bookshelf.last_book_id = Some(book_id.to_string());
        self.active_book_id = Some(book_id.to_string());
        self.save_bookshelf();

        let cfg = self.config.clone();
        let reader = self.ensure_reader(ctx.waker.clone());
        reader.send(ReaderCmd::OpenBook {
            book_id: book_id.to_string(),
            book: loaded,
            char_offset: offset,
            config: cfg,
        });

        if self.config.hide_bookshelf_on_read {
            self.main_window_hidden = true;
            ctx.hide_main_window();
        }
    }

    fn handle_feature_command(&mut self, feature_code: &str, ctx: &mut PluginCtx) -> bool {
        let has_active = self.reader.as_ref().is_some_and(|r| r.is_active());
        match feature_code.trim() {
            "secret-reader-prev-page" => {
                if let Some(ref r) = self.reader
                    && has_active
                {
                    r.send(ReaderCmd::PrevPage);
                }
                true
            }
            "secret-reader-next-page" => {
                if let Some(ref r) = self.reader
                    && has_active
                {
                    r.send(ReaderCmd::NextPage);
                }
                true
            }
            "secret-reader-prev-chapter" => {
                if let Some(ref r) = self.reader
                    && has_active
                {
                    r.send(ReaderCmd::PrevChapter);
                }
                true
            }
            "secret-reader-next-chapter" => {
                if let Some(ref r) = self.reader
                    && has_active
                {
                    r.send(ReaderCmd::NextChapter);
                }
                true
            }
            "toggle-show-fish-book" => {
                if let Some(ref r) = self.reader
                    && has_active
                {
                    r.send(ReaderCmd::ToggleBossHide);
                } else if let Some(last_id) = self.bookshelf.last_book_id.clone() {
                    self.open_book_in_reader(&last_id, None, ctx);
                }
                true
            }
            "toggle-auto-page" => {
                if let Some(ref r) = self.reader
                    && has_active
                {
                    r.send(ReaderCmd::ToggleAutoPage);
                }
                true
            }
            "toggle-window-move" => {
                if let Some(ref r) = self.reader
                    && has_active
                {
                    r.send(ReaderCmd::ToggleWindowMove);
                }
                true
            }
            "close-fish-book" => {
                if let Some(ref r) = self.reader
                    && has_active
                {
                    r.send(ReaderCmd::CloseReader);
                }
                true
            }
            _ => false,
        }
    }

    fn try_import_payload_path(&mut self, payload: &str, ctx: &mut PluginCtx) -> bool {
        let first = payload
            .lines()
            .next()
            .unwrap_or(payload)
            .trim()
            .trim_matches('"')
            .trim_matches('\'');
        if first.is_empty() {
            return false;
        }
        let p = PathBuf::from(first);
        if !p.is_file() || book_parser::BookFormat::from_path(&p).is_none() {
            return false;
        }
        match self.import_book_path(&p) {
            Ok(id) => {
                ctx.toast("已导入书籍并开启阅读");
                self.open_book_in_reader(&id, None, ctx);
                true
            }
            Err(e) => {
                ctx.toast(e);
                false
            }
        }
    }

    fn drain_reader_events(&mut self, ctx: &mut PluginCtx) {
        let events = self
            .reader
            .as_ref()
            .map(|r| r.drain_events())
            .unwrap_or_default();
        for ev in events {
            match ev {
                ReaderEvent::ProgressChanged {
                    book_id,
                    char_offset,
                    current_chapter,
                } => {
                    if let Some(entry) = self.bookshelf.books.iter_mut().find(|b| b.id == book_id) {
                        entry.char_offset = char_offset;
                        entry.current_chapter = current_chapter;
                        entry.last_read_at = Local::now().format("%Y-%m-%d %H:%M").to_string();
                        self.save_bookshelf();
                    }
                }
                ReaderEvent::GeometryChanged { x, y, w, h } => {
                    self.config.win_x = x;
                    self.config.win_y = y;
                    self.config.win_w = w;
                    self.config.win_h = h;
                    self.sync_drafts_from_config();
                    self.save_config();
                }
                ReaderEvent::AutoPageChanged(on) => {
                    self.config.auto_page_enabled = on;
                    self.save_config();
                }
                ReaderEvent::WindowMoveChanged(on) => {
                    self.config.window_move_enabled = on;
                    self.save_config();
                }
                ReaderEvent::BossHiddenChanged => {}
                ReaderEvent::BossToggleMainWindow => {
                    if self.main_window_hidden {
                        self.main_window_hidden = false;
                        ctx.show_main_window();
                    } else {
                        self.main_window_hidden = true;
                        ctx.hide_main_window();
                    }
                }
                ReaderEvent::OpenBookshelf => {
                    self.main_window_hidden = false;
                    ctx.show_main_window();
                }
                ReaderEvent::OpenSettings => {
                    self.main_window_hidden = false;
                    self.pending_open_modal = Some(MODAL_SETTINGS);
                    ctx.show_main_window();
                }
                ReaderEvent::OpenChapters => {
                    self.main_window_hidden = false;
                    self.chapter_book_id = self.active_book_id.clone();
                    self.chapter_filter.clear();
                    self.chapter_page = 0;
                    self.pending_open_modal = Some(MODAL_CHAPTERS);
                    ctx.show_main_window();
                }
                ReaderEvent::OpenSearch => {
                    self.main_window_hidden = false;
                    self.search_book_id = self.active_book_id.clone();
                    self.search_query.clear();
                    self.search_hits.clear();
                    self.search_executed = false;
                    self.pending_open_modal = Some(MODAL_SEARCH);
                    ctx.show_main_window();
                }
                ReaderEvent::ReaderClosed => {
                    self.active_book_id = None;
                    if self.main_window_hidden {
                        // Bookshelf was already closed/hidden -> exit cleanly (0 MB idle memory!)
                        ctx.quit_app();
                    }
                }
            }
        }
    }

    fn render_top_bar(&mut self, ui: &mut Ui<'_>, ctx: &mut PluginCtx) {
        let t = ui.theme();
        let reader_active = self.reader.as_ref().is_some_and(|r| r.is_active());
        let boss_hidden = self.reader.as_ref().is_some_and(|r| r.is_boss_hidden());
        let active_title = self
            .active_book_id
            .as_ref()
            .and_then(|id| self.bookshelf.books.iter().find(|b| &b.id == id))
            .map(|b| b.title.clone());

        ui.row()
            .w_fill()
            .px(16)
            .py(10)
            .gap(10)
            .items_center()
            .bg(t.surface)
            .children(|ui| {
                let import_resp = ui
                    .button("导入书籍")
                    .icon(IconName::Plus)
                    .primary()
                    .small()
                    .tooltip("导入本地 TXT / EPUB / MOBI 电子书到书架")
                    .response();
                if import_resp.hovered() {
                    ui.set_cursor(CursorIcon::Pointer);
                }
                if import_resp.clicked() {
                    ui.show_file_dialog(
                        DIALOG_IMPORT_BOOKS,
                        FileDialog::open_files()
                            .title("选择本地电子书（支持 TXT / EPUB / MOBI）")
                            .filter("电子书文件", &["txt", "epub", "mobi", "azw", "prc"])
                            .filter("所有文件", &["*"]),
                    );
                }

                ui.text_input(&mut self.book_filter)
                    .placeholder("搜索书架书名 / 作者…")
                    .small()
                    .w(210);

                if reader_active {
                    let badge_txt = if boss_hidden {
                        format!(
                            "已隐身 · {}",
                            truncate_chars(active_title.as_deref().unwrap_or("阅读中"), 10)
                        )
                    } else {
                        format!(
                            "阅读中 · {}",
                            truncate_chars(active_title.as_deref().unwrap_or("阅读中"), 10)
                        )
                    };
                    if boss_hidden {
                        ui.badge(&badge_txt);
                    } else {
                        ui.badge(&badge_txt).primary();
                    }

                    let toggle_lbl = if boss_hidden { "显示" } else { "隐身" };
                    if ui
                        .button(toggle_lbl)
                        .outline()
                        .small()
                        .tooltip(format!("老板键：{}", self.config.hk_boss_toggle))
                        .clicked()
                    {
                        if let Some(ref r) = self.reader {
                            r.send(ReaderCmd::ToggleBossHide);
                        }
                    }
                    if ui
                        .button("关闭阅读器")
                        .ghost()
                        .small()
                        .clicked()
                    {
                        if let Some(ref r) = self.reader {
                            r.send(ReaderCmd::CloseReader);
                        }
                        ctx.toast("已关闭悬浮阅读器");
                    }
                } else if let Some(last_id) = self.bookshelf.last_book_id.clone()
                    && let Some(last_book) =
                        self.bookshelf.books.iter().find(|b| b.id == last_id).cloned()
                {
                    let cont_resp = ui
                        .button(format!("继续阅读「{}」", truncate_chars(&last_book.title, 8)))
                        .outline()
                        .small()
                        .response();
                    if cont_resp.hovered() {
                        ui.set_cursor(CursorIcon::Pointer);
                    }
                    if cont_resp.clicked() {
                        self.open_book_in_reader(&last_id, None, ctx);
                    }
                }

                ui.spacer();

                // Top-right Gear icon -> Reader Settings (matching original Secret Reader layout)
                let gear_resp = ui
                    .button("设置")
                    .icon(IconName::Settings)
                    .ghost()
                    .small()
                    .tooltip("阅读器设置（外观、透明伪装、翻页、快速隐藏与全局老板键）")
                    .response();
                if gear_resp.hovered() {
                    ui.set_cursor(CursorIcon::Pointer);
                }
                if gear_resp.clicked() {
                    self.sync_drafts_from_config();
                    ui.open_dialog(MODAL_SETTINGS);
                }
            });
    }

    fn render_bookshelf(&mut self, ui: &mut Ui<'_>, ctx: &mut PluginCtx) {
        let t = ui.theme();
        let filter_lower = self.book_filter.trim().to_ascii_lowercase();
        let visible_books: Vec<BookEntry> = self
            .bookshelf
            .books
            .iter()
            .filter(|b| {
                if filter_lower.is_empty() {
                    return true;
                }
                b.title.to_ascii_lowercase().contains(&filter_lower)
                    || b.author.to_ascii_lowercase().contains(&filter_lower)
                    || b.format.to_ascii_lowercase().contains(&filter_lower)
            })
            .cloned()
            .collect();

        let mut open_id: Option<String> = None;
        let mut chapters_id: Option<String> = None;
        let mut search_id: Option<String> = None;
        let mut reparse_id: Option<String> = None;
        let mut reset_id: Option<String> = None;
        let mut remove_id: Option<String> = None;

        ui.scroll().fill().children(|ui| {
            if visible_books.is_empty() {
                ui.column()
                    .w_fill()
                    .py(64)
                    .px(32)
                    .gap(14)
                    .items_center()
                    .children(|ui| {
                        ui.text(if self.bookshelf.books.is_empty() {
                            "书架还是空的"
                        } else {
                            "没有找到匹配的书籍"
                        })
                        .font_semibold();
                        ui.text(if self.bookshelf.books.is_empty() {
                            "点击左上角「导入书籍」添加本地 TXT / EPUB / MOBI 电子书；也可在资源管理器复制电子书路径后直接呼出 RTools 一键导入阅读。"
                        } else {
                            "请尝试更换搜索关键词，或清空上方筛选框查看全部书籍。"
                        })
                        .text_sm()
                        .muted();
                        if self.bookshelf.books.is_empty() {
                            if ui.button("立即导入本地电子书").primary().clicked() {
                                ui.show_file_dialog(
                                    DIALOG_IMPORT_BOOKS,
                                    FileDialog::open_files()
                                        .title("选择本地电子书（支持 TXT / EPUB / MOBI）")
                                        .filter(
                                            "电子书文件",
                                            &["txt", "epub", "mobi", "azw", "prc"],
                                        )
                                        .filter("所有文件", &["*"]),
                                );
                            }
                        }
                    });
                return;
            }

            let cols = 4usize;
            ui.column()
                .w_fill()
                .p(16)
                .gap(14)
                .children(|ui| {
                    for row_books in visible_books.chunks(cols) {
                        ui.row().w_fill().gap(14).children(|ui| {
                            for book in row_books {
                                let is_active = self.active_book_id.as_deref() == Some(&book.id);
                                let (c_dark, c_light) =
                                    COVER_PALETTES[book.cover_theme % COVER_PALETTES.len()];
                                let pct = book.progress_pct();
                                let fmt_upper = book.format.to_ascii_uppercase();

                                let mut card = ui
                                    .column()
                                    .w(192)
                                    .h(196)
                                    .rounded_lg()
                                    .bg(t.surface)
                                    .hover(|s| s.border(1.5, t.accent));
                                card = if is_active {
                                    card.border(2.0, t.accent)
                                } else {
                                    card.border(1.0, t.border)
                                };

                                let (_, card_resp) = card.children_with_response(|ui| {
                                    // Styled mini book cover header
                                    ui.column()
                                        .w_fill()
                                        .h(124)
                                        .p(12)
                                        .gap(6)
                                        .rounded_md()
                                        .bg(Color::hex(c_dark))
                                        .children(|ui| {
                                            ui.row().w_fill().items_center().children(|ui| {
                                                ui.text(&fmt_upper)
                                                    .text_sm()
                                                    .font_semibold()
                                                    .text_color(Color::hex(0xffffff).alpha(0.9));
                                                ui.spacer();
                                                ui.text(format_args!("{pct:.1}%"))
                                                    .text_sm()
                                                    .text_color(Color::hex(0xffffff).alpha(0.85));
                                            });
                                            ui.spacer();
                                            ui.text(truncate_chars(&book.title, 22))
                                                .font_semibold()
                                                .text_color(Color::hex(0xffffff));
                                            if !book.author.is_empty() {
                                                ui.text(truncate_chars(&book.author, 16))
                                                    .text_sm()
                                                    .text_color(Color::hex(0xffffff).alpha(0.75));
                                            }
                                        });

                                    // Slim color spine accent bar
                                    ui.row()
                                        .w_fill()
                                        .h(3)
                                        .bg(Color::hex(c_light))
                                        .children(|_| {});

                                    // Footer metadata & progress bar
                                    ui.column().w_fill().p(10).gap(6).children(|ui| {
                                        let ch_label = if book.current_chapter.is_empty() {
                                            format!("共 {} 章", book.chapter_count.max(1))
                                        } else {
                                            truncate_chars(&book.current_chapter, 15)
                                        };
                                        ui.text(ch_label).text_sm().muted().truncate();
                                        ui.progress((pct / 100.0).clamp(0.0, 1.0));
                                    });
                                });

                                if card_resp.hovered() {
                                    ui.set_cursor(CursorIcon::Pointer);
                                }
                                if card_resp.clicked() {
                                    open_id = Some(book.id.clone());
                                }

                                // Native right-click context menu on every book cover!
                                ui.context_menu(&card_resp).children(|ui| {
                                    if ui.menu_item("开始 / 继续阅读").clicked() {
                                        open_id = Some(book.id.clone());
                                    }
                                    if ui.menu_item("章节跳转…").clicked() {
                                        chapters_id = Some(book.id.clone());
                                    }
                                    if ui.menu_item("搜索跳转…").clicked() {
                                        search_id = Some(book.id.clone());
                                    }
                                    ui.menu_separator();
                                    if ui.menu_item("重新解析章节").clicked() {
                                        reparse_id = Some(book.id.clone());
                                    }
                                    if ui.menu_item("重置阅读进度").clicked() {
                                        reset_id = Some(book.id.clone());
                                    }
                                    ui.menu_separator();
                                    if ui.menu_item("移出书架").danger().clicked() {
                                        remove_id = Some(book.id.clone());
                                    }
                                });
                            }
                        });
                    }
                });
        });

        if let Some(id) = open_id {
            self.open_book_in_reader(&id, None, ctx);
        }
        if let Some(id) = chapters_id {
            match self.load_book_cached(&id, false) {
                Ok(_) => {
                    self.chapter_book_id = Some(id);
                    self.chapter_filter.clear();
                    self.chapter_page = 0;
                    ui.open_dialog(MODAL_CHAPTERS);
                }
                Err(e) => ctx.toast(e),
            }
        }
        if let Some(id) = search_id {
            match self.load_book_cached(&id, false) {
                Ok(_) => {
                    self.search_book_id = Some(id);
                    self.search_query.clear();
                    self.search_hits.clear();
                    self.search_executed = false;
                    ui.open_dialog(MODAL_SEARCH);
                }
                Err(e) => ctx.toast(e),
            }
        }
        if let Some(id) = reparse_id {
            match self.load_book_cached(&id, true) {
                Ok(b) => ctx.toast(format!("已重新解析：共识别 {} 个章节", b.chapters.len())),
                Err(e) => ctx.toast(e),
            }
        }
        if let Some(id) = reset_id {
            if let Some(entry) = self.bookshelf.books.iter_mut().find(|b| b.id == id) {
                entry.char_offset = 0;
                entry.current_chapter.clear();
                self.save_bookshelf();
                if self.active_book_id.as_deref() == Some(&id)
                    && let Some(ref r) = self.reader
                {
                    r.send(ReaderCmd::JumpTo(0));
                }
                ctx.toast("已将阅读进度重置为 0%");
            }
        }
        if let Some(id) = remove_id {
            if self.active_book_id.as_deref() == Some(&id)
                && let Some(ref r) = self.reader
            {
                r.send(ReaderCmd::CloseReader);
            }
            self.bookshelf.books.retain(|b| b.id != id);
            self.loaded_cache.remove(&id);
            if self.bookshelf.last_book_id.as_deref() == Some(&id) {
                self.bookshelf.last_book_id = self.bookshelf.books.first().map(|b| b.id.clone());
            }
            self.save_bookshelf();
            ctx.toast("已从书架移除（未删除本地原文件）");
        }
    }

    fn render_bottom_bar(&mut self, ui: &mut Ui<'_>) {
        let t = ui.theme();
        ui.separator();
        ui.row()
            .w_fill()
            .px(16)
            .py(7)
            .gap(10)
            .items_center()
            .bg(t.surface)
            .children(|ui| {
                ui.text(format_args!(
                    "书架 {} 本  ·  老板键 {}  ·  右键封面可章节/搜索跳转  ·  弹窗按 ESC 或点击遮罩关闭",
                    self.bookshelf.books.len(),
                    if self.config.global_hotkeys_enabled && !self.config.hk_boss_toggle.is_empty()
                    {
                        self.config.hk_boss_toggle.as_str()
                    } else {
                        "未启用"
                    }
                ))
                .text_sm()
                .muted();

                ui.spacer();

                // Bottom-right Question mark icon -> Help Guide (matching original Secret Reader)
                let help_resp = ui
                    .button("")
                    .icon(IconName::Help)
                    .icon_only()
                    .ghost()
                    .small()
                    .tooltip("使用说明与快捷键指南")
                    .response();
                if help_resp.hovered() {
                    ui.set_cursor(CursorIcon::Pointer);
                }
                if help_resp.clicked() {
                    ui.open_dialog(MODAL_HELP);
                }
            });
    }

    fn render_settings_sheet(&mut self, ui: &mut Ui<'_>, ctx: &mut PluginCtx) {
        let mut changed = false;
        let mut close_now = false;

        ui.sheet(MODAL_SETTINGS)
            .title("阅读器设置")
            .description("实时生效并自动保存 · 按 ESC 或点击左侧遮罩关闭")
            .size(540.0)
            .children(|ui| {
                // Settings Category Tabs
                ui.row().w_fill().gap(6).children(|ui| {
                    let tabs = ["外观伪装", "窗口与隐藏", "翻页方式", "全局热键"];
                    for (idx, label) in tabs.iter().enumerate() {
                        let btn = ui.button(*label).small();
                        let resp = if self.settings_tab == idx {
                            btn.primary().response()
                        } else {
                            btn.outline().response()
                        };
                        if resp.clicked() {
                            self.settings_tab = idx;
                        }
                    }
                });

                ui.separator();

                ui.scroll().fill().children(|ui| {
                    ui.column().w_fill().gap(14).pr(8).children(|ui| match self.settings_tab {
                        0 => self.render_settings_tab_appearance(ui, &mut changed),
                        1 => self.render_settings_tab_window_hide(ui, &mut changed),
                        2 => self.render_settings_tab_paging(ui, &mut changed),
                        _ => self.render_settings_tab_hotkeys(ui, &mut changed),
                    });
                });

                ui.separator();
                ui.row().w_fill().gap(8).items_center().children(|ui| {
                    if ui.button("恢复默认设置").outline().small().clicked() {
                        self.config = ReaderConfig::default();
                        self.sync_drafts_from_config();
                        changed = true;
                        ctx.toast("已恢复默认阅读器设置");
                    }
                    ui.spacer();
                    if ui.button("保存并关闭").primary().small().clicked() {
                        changed = true;
                        close_now = true;
                    }
                });
            });

        if close_now {
            ui.close_dialog(MODAL_SETTINGS);
        }
        if changed {
            self.apply_config_live();
        }
    }

    fn render_settings_tab_appearance(&mut self, ui: &mut Ui<'_>, changed: &mut bool) {
        setting_label_with_tip(
            ui,
            "一键伪装配色方案",
            "快速套用与 IDEA / VSCode / Word / 终端一致的配色，或者选「纯字透明悬浮」只保留悬浮文字。",
        );
        for chunk in CAMOUFLAGE_PRESETS.chunks(4) {
            ui.row().w_fill().gap(6).children(|ui| {
                for preset in chunk {
                    if ui.button(preset.name).outline().small().clicked() {
                        self.config.bg_hex = preset.bg_hex.to_string();
                        self.config.text_hex = preset.text_hex.to_string();
                        self.config.bg_opacity = preset.bg_opacity;
                        *changed = true;
                    }
                }
            });
        }

        ui.row().w_fill().gap(16).items_center().children(|ui| {
            ui.column().gap(4).children(|ui| {
                ui.text("背景颜色").text_sm().font_semibold();
                let (r, g, b) = parse_hex_rgb(&self.config.bg_hex, (43, 43, 43));
                let mut bg_c = Color::hex(((r as u32) << 16) | ((g as u32) << 8) | (b as u32));
                if ui.color_picker(&mut bg_c).changed() {
                    self.config.bg_hex = format_hex_rgb(
                        (bg_c.r * 255.0).round() as u8,
                        (bg_c.g * 255.0).round() as u8,
                        (bg_c.b * 255.0).round() as u8,
                    );
                    *changed = true;
                }
            });
            ui.column().gap(4).children(|ui| {
                ui.text("字体颜色").text_sm().font_semibold();
                let (r, g, b) = parse_hex_rgb(&self.config.text_hex, (169, 183, 198));
                let mut tx_c = Color::hex(((r as u32) << 16) | ((g as u32) << 8) | (b as u32));
                if ui.color_picker(&mut tx_c).changed() {
                    self.config.text_hex = format_hex_rgb(
                        (tx_c.r * 255.0).round() as u8,
                        (tx_c.g * 255.0).round() as u8,
                        (tx_c.b * 255.0).round() as u8,
                    );
                    *changed = true;
                }
            });
        });

        // Background opacity slider (0% = pure transparent floating text!)
        ui.column().w_fill().gap(4).children(|ui| {
            ui.row().w_fill().items_center().children(|ui| {
                setting_label_with_tip(
                    ui,
                    "背景不透明度",
                    "设为 0% 时完全隐藏背景框，仅显示清晰抗锯齿悬浮文字，同时仍支持鼠标滚轮/点击翻页与快速隐藏！",
                );
                ui.spacer();
                ui.text(format_args!("{}%", self.config.bg_opacity))
                    .text_sm()
                    .muted();
            });
            let mut op = self.config.bg_opacity as f32;
            if ui.slider(&mut op, 0.0..=100.0).changed() {
                self.config.bg_opacity = op.round().clamp(0.0, 100.0) as u8;
                *changed = true;
            }
        });

        ui.column().w_fill().gap(4).children(|ui| {
            ui.row().w_fill().items_center().children(|ui| {
                ui.text("文字不透明度").text_sm().font_semibold();
                ui.spacer();
                ui.text(format_args!("{}%", self.config.text_opacity))
                    .text_sm()
                    .muted();
            });
            let mut tx_op = self.config.text_opacity as f32;
            if ui.slider(&mut tx_op, 20.0..=100.0).changed() {
                self.config.text_opacity = tx_op.round().clamp(20.0, 100.0) as u8;
                *changed = true;
            }
        });

        // Installed Windows System Fonts
        ui.column().w_fill().gap(4).children(|ui| {
            ui.text("系统字体（本机已安装）").text_sm().font_semibold();
            let mut font_idx = self
                .system_fonts
                .iter()
                .position(|f| f.eq_ignore_ascii_case(&self.config.font_family))
                .unwrap_or(0);
            let font_opts: Vec<(usize, &str)> = self
                .system_fonts
                .iter()
                .enumerate()
                .map(|(i, s)| (i, s.as_str()))
                .collect();
            if ui.select(&mut font_idx, &font_opts).small().w_fill().changed() {
                if let Some(f) = self.system_fonts.get(font_idx) {
                    self.config.font_family = f.clone();
                    *changed = true;
                }
            }
        });

        // Font size / Line spacing / Padding
        ui.row().w_fill().gap(12).children(|ui| {
            ui.column().w_fill().gap(4).children(|ui| {
                ui.text(format_args!("字号 ({}px)", self.config.font_size))
                    .text_sm();
                let mut fs = self.config.font_size as f32;
                if ui.slider(&mut fs, 11.0..=36.0).changed() {
                    self.config.font_size = fs.round() as i32;
                    *changed = true;
                }
            });
            ui.column().w_fill().gap(4).children(|ui| {
                ui.text(format_args!("行距 ({}px)", self.config.line_spacing))
                    .text_sm();
                let mut ls = self.config.line_spacing as f32;
                if ui.slider(&mut ls, 0.0..=18.0).changed() {
                    self.config.line_spacing = ls.round() as i32;
                    *changed = true;
                }
            });
            ui.column().w_fill().gap(4).children(|ui| {
                ui.text(format_args!("边距 ({}px)", self.config.padding))
                    .text_sm();
                let mut pd = self.config.padding as f32;
                if ui.slider(&mut pd, 2.0..=28.0).changed() {
                    self.config.padding = pd.round() as i32;
                    *changed = true;
                }
            });
        });

        ui.column().w_fill().gap(8).children(|ui| {
            if ui.switch(&mut self.config.single_line_mode, "极简单行条模式（适合伪装成状态栏/代码注释）").changed() {
                if self.config.single_line_mode && self.config.win_h > 48 {
                    self.config.win_h = 36;
                    self.sync_drafts_from_config();
                } else if !self.config.single_line_mode && self.config.win_h < 64 {
                    self.config.win_h = 126;
                    self.sync_drafts_from_config();
                }
                *changed = true;
            }
            if ui.switch(&mut self.config.font_bold, "字体加粗").changed() {
                *changed = true;
            }
            if ui.switch(&mut self.config.show_progress, "显示右下角阅读进度百分比").changed() {
                *changed = true;
            }
            if ui.switch(&mut self.config.show_chapter, "显示左下角当前章节名").changed() {
                *changed = true;
            }
            if ui.switch(&mut self.config.show_border, "显示极细窗口边框（便于定位调整）").changed() {
                *changed = true;
            }
        });
    }

    fn render_settings_tab_window_hide(&mut self, ui: &mut Ui<'_>, changed: &mut bool) {
        setting_label_with_tip(
            ui,
            "快速隐藏模式（防老板/同事路过）",
            "鼠标移出阅读器区域时自动触发隐身；使用原生透明热区，即使完全隐藏也可移回或双击原区域瞬间恢复。",
        );
        let mut qh_idx = self.config.quick_hide_mode.index();
        let qh_opts: Vec<(usize, &str)> = QuickHideMode::ALL
            .iter()
            .enumerate()
            .map(|(i, m)| (i, m.label()))
            .collect();
        if ui.select(&mut qh_idx, &qh_opts).small().w_fill().changed() {
            self.config.quick_hide_mode = QuickHideMode::from_index(qh_idx);
            *changed = true;
        }

        ui.separator();

        setting_label_with_tip(
            ui,
            "窗口尺寸设置（支持数值精确设定或直接拖拽边缘调整）",
            "既可以在此输入宽高，也可以直接拖动悬浮阅读器四边/四角调整大小并自动保存！",
        );
        ui.row().w_fill().gap(8).items_center().children(|ui| {
            ui.text("宽:").text_sm();
            let w_resp = ui.text_input(&mut self.draft_win_w).small().w(84).response();
            if w_resp.changed()
                && let Ok(v) = self.draft_win_w.trim().parse::<i32>()
            {
                self.config.win_w = v.clamp(120, 2200);
                *changed = true;
            }
            ui.text("高:").text_sm();
            let h_resp = ui.text_input(&mut self.draft_win_h).small().w(84).response();
            if h_resp.changed()
                && let Ok(v) = self.draft_win_h.trim().parse::<i32>()
            {
                self.config.win_h = v.clamp(28, 1400);
                *changed = true;
            }
            ui.spacer();
            if ui.button("单行条").outline().small().clicked() {
                self.config.win_w = 480;
                self.config.win_h = 34;
                self.config.single_line_mode = true;
                self.sync_drafts_from_config();
                *changed = true;
            }
            if ui.button("标准小窗").outline().small().clicked() {
                self.config.win_w = 520;
                self.config.win_h = 126;
                self.config.single_line_mode = false;
                self.sync_drafts_from_config();
                *changed = true;
            }
            if ui.button("宽屏多行").outline().small().clicked() {
                self.config.win_w = 680;
                self.config.win_h = 220;
                self.config.single_line_mode = false;
                self.sync_drafts_from_config();
                *changed = true;
            }
        });

        ui.separator();

        ui.column().w_fill().gap(9).children(|ui| {
            if ui.switch(&mut self.config.always_on_top, "阅读器窗口始终置顶").changed() {
                *changed = true;
            }
            if ui.switch(&mut self.config.hide_from_taskbar, "任务栏与 Alt+Tab 隐身（强烈推荐）").changed() {
                *changed = true;
            }
            if ui.switch(&mut self.config.window_move_enabled, "允许拖拽移动阅读器窗口").changed() {
                *changed = true;
            }
            if ui.switch(&mut self.config.custom_drag_enabled, "自定义拖拽（与快速隐藏、点击翻页、边缘缩放完全兼容）").changed() {
                *changed = true;
            }
            if ui.switch(&mut self.config.hide_bookshelf_on_read, "点击书籍封面开始阅读后自动隐藏书架主窗口").changed() {
                *changed = true;
            }
        });
    }

    fn render_settings_tab_paging(&mut self, ui: &mut Ui<'_>, changed: &mut bool) {
        ui.column().w_fill().gap(10).children(|ui| {
            if ui.switch(&mut self.config.auto_fit_page, "根据窗口尺寸与字号自动计算每页字数").changed() {
                *changed = true;
            }
            if !self.config.auto_fit_page {
                ui.row().w_fill().gap(8).items_center().children(|ui| {
                    setting_label_with_tip(
                        ui,
                        "固定每页字数",
                        "关闭自动适应后，每次翻页精确展示设定的字符数（范围 10~2000）。",
                    );
                    ui.spacer();
                    if ui.text_input(&mut self.draft_chars_per_page).small().w(90).changed()
                        && let Ok(n) = self.draft_chars_per_page.trim().parse::<usize>()
                    {
                        self.config.chars_per_page = n.clamp(10, 2000);
                        *changed = true;
                    }
                });
            }

            ui.separator();

            if ui.switch(&mut self.config.mouse_page_turn, "鼠标点击翻页（左键下一页，右键上一页；Shift+右键或中键唤出菜单）").changed() {
                *changed = true;
            }
            if self.config.mouse_page_turn
                && ui.switch(&mut self.config.reverse_mouse_page, "反转鼠标左右键翻页方向").changed()
            {
                *changed = true;
            }
            if ui.switch(&mut self.config.wheel_page_turn, "鼠标滚轮翻页（在阅读器区域上下滚动）").changed() {
                *changed = true;
            }

            ui.separator();

            if ui.switch(&mut self.config.auto_page_enabled, "开启自动翻页（隐身时自动暂停）").changed() {
                *changed = true;
            }
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                ui.text("自动翻页间隔（秒）").text_sm();
                ui.spacer();
                if ui.text_input(&mut self.draft_auto_secs).small().w(90).changed()
                    && let Ok(sec) = self.draft_auto_secs.trim().parse::<f32>()
                {
                    self.config.auto_page_interval_secs = sec.clamp(0.5, 120.0);
                    *changed = true;
                }
            });

            ui.separator();

            setting_label_with_tip(
                ui,
                "阅读器窗口内快捷键（需阅读器获得焦点）",
                "支持按键名：Left / Right / Up / Down / PageUp / PageDown / Space / A / D / W / S / , / .",
            );
            hotkey_row(ui, "上一页", &mut self.config.key_prev_page, changed);
            hotkey_row(ui, "下一页", &mut self.config.key_next_page, changed);
            hotkey_row(ui, "上一章", &mut self.config.key_prev_chapter, changed);
            hotkey_row(ui, "下一章", &mut self.config.key_next_chapter, changed);

            ui.separator();
            setting_label_with_tip(
                ui,
                "自定义章节识别正则（可选）",
                "留空则使用内置智能中英文章节正则；修改后可在书架右键书籍选择「重新解析章节」。",
            );
            if ui
                .text_input(&mut self.config.custom_chapter_regex)
                .placeholder("留空使用默认智能正则，例如：(?m)^第[0-9]+章.*$")
                .small()
                .w_fill()
                .changed()
            {
                *changed = true;
            }
        });
    }

    fn render_settings_tab_hotkeys(&mut self, ui: &mut Ui<'_>, changed: &mut bool) {
        ui.column().w_fill().gap(10).children(|ui| {
            if ui
                .switch(
                    &mut self.config.global_hotkeys_enabled,
                    "启用原生 Windows 全局热键（零闪屏、不抢焦点）",
                )
                .changed()
            {
                *changed = true;
            }
            ui.text("即使当前正在 Word / IDEA / 微信中打字，按下下方全局快捷键也可毫秒级翻页或一键隐藏阅读器，完全不闪出搜索框！格式如 Alt+H、Alt+Left、Ctrl+Shift+P、F9（留空即禁用该项）。")
                .text_sm()
                .muted();

            ui.separator();

            hotkey_row(ui, "老板键（隐藏 / 显示阅读器）", &mut self.config.hk_boss_toggle, changed);
            hotkey_row(ui, "全局翻页 - 上一页", &mut self.config.hk_prev_page, changed);
            hotkey_row(ui, "全局翻页 - 下一页", &mut self.config.hk_next_page, changed);
            hotkey_row(ui, "全局切章 - 上一章", &mut self.config.hk_prev_chapter, changed);
            hotkey_row(ui, "全局切章 - 下一章", &mut self.config.hk_next_chapter, changed);
            hotkey_row(ui, "全局开关自动翻页", &mut self.config.hk_toggle_auto, changed);
            hotkey_row(ui, "全局切换窗口移动", &mut self.config.hk_toggle_move, changed);
            hotkey_row(ui, "全局关闭阅读器", &mut self.config.hk_close_reader, changed);
        });
    }

    fn render_chapters_dialog(&mut self, ui: &mut Ui<'_>, ctx: &mut PluginCtx) {
        let mut jump_target: Option<(String, usize)> = None;
        let mut close_now = false;

        let book_id = self.chapter_book_id.clone();
        let loaded = book_id
            .as_ref()
            .and_then(|id| self.loaded_cache.get(id))
            .cloned();
        let current_offset = book_id
            .as_ref()
            .and_then(|id| self.bookshelf.books.iter().find(|b| &b.id == id))
            .map(|b| b.char_offset)
            .unwrap_or(0);

        ui.dialog(MODAL_CHAPTERS)
            .title("章节跳转")
            .children(|ui| {
                if let (Some(bid), Some(book)) = (book_id, loaded) {
                    let cur_ch_idx = book.chapter_at(current_offset).map(|(i, _)| i);
                    ui.row().w_fill().gap(8).items_center().children(|ui| {
                        let prev_f = self.chapter_filter.clone();
                        ui.text_input(&mut self.chapter_filter)
                            .placeholder(format!("筛选 {} 个章节…", book.chapters.len()))
                            .small()
                            .w_fill();
                        if self.chapter_filter != prev_f {
                            self.chapter_page = 0;
                        }
                    });

                    let q = self.chapter_filter.trim().to_ascii_lowercase();
                    let matched: Vec<(usize, String, usize)> = book
                        .chapters
                        .iter()
                        .enumerate()
                        .filter(|(_, c)| {
                            q.is_empty() || c.title.to_ascii_lowercase().contains(&q)
                        })
                        .map(|(i, c)| (i, c.title.clone(), c.char_offset))
                        .collect();

                    let page_size = 80usize;
                    let total_pages = matched.len().div_ceil(page_size).max(1);
                    self.chapter_page = self.chapter_page.min(total_pages - 1);
                    let start = self.chapter_page * page_size;
                    let end = (start + page_size).min(matched.len());

                    ui.scroll().w(440).h(320).children(|ui| {
                        ui.column().w_fill().gap(4).children(|ui| {
                            for (orig_idx, title, off) in &matched[start..end] {
                                let is_cur = cur_ch_idx == Some(*orig_idx);
                                let pct = book.progress_pct(*off);
                                let label = format!(
                                    "{}  ({:.1}%)",
                                    truncate_chars(title, 32),
                                    pct
                                );
                                let btn = ui.button(&label).small().w_fill();
                                let resp = if is_cur {
                                    btn.primary().response()
                                } else {
                                    btn.ghost().response()
                                };
                                if resp.clicked() {
                                    jump_target = Some((bid.clone(), *off));
                                    close_now = true;
                                }
                            }
                            if matched.is_empty() {
                                ui.text("没有匹配的章节").text_sm().muted();
                            }
                        });
                    });

                    if total_pages > 1 {
                        ui.row().w_fill().items_center().gap(8).children(|ui| {
                            if ui
                                .button("上一页目录")
                                .outline()
                                .small()
                                .disabled(self.chapter_page == 0)
                                .clicked()
                            {
                                self.chapter_page = self.chapter_page.saturating_sub(1);
                            }
                            ui.spacer();
                            ui.text(format_args!(
                                "第 {} / {} 页（共 {} 章）",
                                self.chapter_page + 1,
                                total_pages,
                                matched.len()
                            ))
                            .text_sm()
                            .muted();
                            ui.spacer();
                            if ui
                                .button("下一页目录")
                                .outline()
                                .small()
                                .disabled(self.chapter_page + 1 >= total_pages)
                                .clicked()
                            {
                                self.chapter_page += 1;
                            }
                        });
                    }
                } else {
                    ui.text("请先选择一本有效书籍").muted();
                }
            });

        if close_now {
            ui.close_dialog(MODAL_CHAPTERS);
        }
        if let Some((bid, off)) = jump_target {
            self.open_book_in_reader(&bid, Some(off), ctx);
        }
    }

    fn render_search_dialog(&mut self, ui: &mut Ui<'_>, ctx: &mut PluginCtx) {
        let mut jump_target: Option<(String, usize)> = None;
        let mut close_now = false;
        let mut do_search = false;

        let book_id = self.search_book_id.clone();

        ui.dialog(MODAL_SEARCH)
            .title("全文搜索跳转")
            .children(|ui| {
                ui.row().w_fill().gap(8).items_center().children(|ui| {
                    let resp = ui
                        .text_input(&mut self.search_query)
                        .placeholder("输入正文关键字，点击结果即可跳转阅读…")
                        .small()
                        .w(340)
                        .response();
                    if resp.submitted() {
                        do_search = true;
                    }
                    if ui.button("搜索").primary().small().clicked() {
                        do_search = true;
                    }
                });

                if do_search
                    && let Some(ref bid) = book_id
                    && let Some(book) = self.loaded_cache.get(bid)
                {
                    self.search_hits = book.search(&self.search_query, 120);
                    self.search_executed = true;
                }

                ui.scroll().w(450).h(300).children(|ui| {
                    ui.column().w_fill().gap(6).children(|ui| {
                        if !self.search_executed {
                            ui.text("支持在本地 TXT / EPUB / MOBI 正文中极速检索关键字并精准跳转。")
                                .text_sm()
                                .muted();
                        } else if self.search_hits.is_empty() {
                            ui.text("未找到包含该关键字的片段").text_sm().muted();
                        } else if let Some(ref bid) = book_id {
                            let t = ui.theme();
                            for hit in &self.search_hits {
                                let (_, resp) = ui
                                    .column()
                                    .w_fill()
                                    .p(8)
                                    .gap(3)
                                    .rounded_md()
                                    .bg(t.surface)
                                    .border(1.0, t.border)
                                    .children_with_response(|ui| {
                                        ui.row().w_fill().items_center().children(|ui| {
                                            ui.text(truncate_chars(&hit.chapter_title, 26))
                                                .text_sm()
                                                .font_semibold();
                                            ui.spacer();
                                            ui.text(format_args!("{:.2}%", hit.progress_pct))
                                                .text_sm()
                                                .muted();
                                        });
                                        ui.text(&hit.snippet).text_sm().muted();
                                    });
                                if resp.hovered() {
                                    ui.set_cursor(CursorIcon::Pointer);
                                }
                                if resp.clicked() {
                                    jump_target = Some((bid.clone(), hit.char_offset));
                                    close_now = true;
                                }
                            }
                        }
                    });
                });
            });

        if close_now {
            ui.close_dialog(MODAL_SEARCH);
        }
        if let Some((bid, off)) = jump_target {
            self.open_book_in_reader(&bid, Some(off), ctx);
        }
    }

    fn render_help_dialog(&mut self, ui: &mut Ui<'_>) {
        ui.dialog(MODAL_HELP)
            .title("摸鱼阅读 · 使用说明")
            .children(|ui| {
                ui.scroll().w(500).h(380).children(|ui| {
                    ui.column().w_fill().gap(10).pr(6).children(|ui| {
                        help_section(
                            ui,
                            "1. 导入本地书籍 & 开始阅读",
                            "• 支持本地 TXT（自动识别 UTF-8 / UTF-16 / GBK / GB18030）、EPUB、MOBI 格式。\n• 点击左上角「导入书籍」，或在资源管理器复制电子书路径后直接呼出 RTools 一键打开。\n• 左键点击书籍封面立即打开透明悬浮阅读器；右键封面可「章节跳转」或「全文搜索跳转」。",
                        );
                        help_section(
                            ui,
                            "2. 多种翻页方式",
                            "• 鼠标翻页：阅读器内左键下一页、右键上一页（Shift+右键或中键唤出阅读器菜单）。\n• 滚轮翻页：鼠标在阅读器区域上下滚动即可翻页。\n• 窗口内按键：点击阅读器后使用 Left/Right/Up/Down（可在设置自定义）。\n• 自动翻页：可在设置或全局热键随时开启/暂停。\n• 原生全局热键：无需切换窗口，默认 Alt+H 老板键、Alt+Left/Right 翻页、Alt+Up/Down 切章、Alt+P 自动翻页、Alt+M 切换移动，零闪屏！",
                        );
                        help_section(
                            ui,
                            "3. 快速隐藏与伪装技巧",
                            "• 在右上角「设置 → 窗口与隐藏」中可选 5 种鼠标移出快速隐藏方式（完全隐身 / 保留右下角百分比 / 缩小为小图标，支持移回或双击原区域恢复）。\n• 外观设置提供 IDEA / VSCode / Word / 护眼绿 / 纯字透明悬浮（背景透明度 0%）一键伪装方案。",
                        );
                        help_section(
                            ui,
                            "4. 窗口大小与位置调整",
                            "• 按住阅读器拖动即可自由移动位置，拖动四边或四角即可无级缩放，尺寸与位置会自动保存；也可在设置里直接输入宽高数值。",
                        );
                        help_section(
                            ui,
                            "5. RTools 遥控关键字指令（兼容原版）",
                            "• secret-reader-prev-page / secret-reader-next-page（上/下一页）\n• secret-reader-prev-chapter / secret-reader-next-chapter（上/下一章）\n• toggle-show-fish-book（隐藏/显示阅读器）\n• toggle-auto-page（开关自动翻页）\n• toggle-window-move（切换窗口移动）\n• close-fish-book（关闭阅读器）",
                        );
                    });
                });
            });
    }
}

impl WindowPlugin for SecretReaderApp {
    fn meta(&self) -> WindowPluginMeta {
        WindowPluginMeta {
            id: PLUGIN_ID,
            name: "摸鱼阅读",
            uses_sub_input: false,
            sub_input_placeholder: "",
            default_size: (860, 600),
            min_size: (680, 460),
        }
    }

    fn on_enter_feature(&mut self, payload: &str, feature_code: &str, ctx: &mut PluginCtx) {
        self.ensure_reader(ctx.waker.clone());
        if !feature_code.is_empty() && self.handle_feature_command(feature_code, ctx) {
            if feature_code == "close-fish-book" {
                ctx.quit_app();
            } else if self.reader.as_ref().is_some_and(|r| r.is_active()) {
                self.main_window_hidden = true;
                ctx.hide_main_window();
            }
            return;
        }
        let _ = self.try_import_payload_path(payload, ctx);
    }

    fn on_reactivate(&mut self, payload: &str, feature_code: &str, ctx: &mut PluginCtx) -> bool {
        self.ensure_reader(ctx.waker.clone());
        if !feature_code.is_empty() && self.handle_feature_command(feature_code, ctx) {
            // Silent dispatch! Do NOT pop up the bookshelf window!
            return false;
        }
        if !payload.is_empty() && self.try_import_payload_path(payload, ctx) {
            return !self.config.hide_bookshelf_on_read;
        }
        self.main_window_hidden = false;
        true
    }

    fn on_close_requested(&mut self, _ctx: &mut PluginCtx) -> bool {
        // Keep the process alive silently if the stealth floating reader is currently open!
        if self.reader.as_ref().is_some_and(|r| r.is_active()) {
            self.main_window_hidden = true;
            false
        } else {
            true
        }
    }

    fn on_exit(&mut self) {
        self.save_config();
        self.save_bookshelf();
        if let Some(ref r) = self.reader {
            r.send(ReaderCmd::Shutdown);
        }
    }

    fn poll(&mut self, ctx: &mut PluginCtx) {
        self.drain_reader_events(ctx);
    }

    fn pre_input_keys(&mut self, ui: &mut Ui<'_>, _ctx: &mut PluginCtx) {
        // ESC closes active modal first instead of closing/hiding the bookshelf window
        for modal in [MODAL_SETTINGS, MODAL_CHAPTERS, MODAL_SEARCH, MODAL_HELP] {
            if ui.is_dialog_open(modal) {
                if ui.take_key(Key::Escape) {
                    ui.close_dialog(modal);
                }
                return;
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui<'_>, ctx: &mut PluginCtx) {
        self.ensure_reader(ctx.waker.clone());
        self.drain_reader_events(ctx);

        if let Some(modal) = self.pending_open_modal.take() {
            if modal == MODAL_SETTINGS {
                self.sync_drafts_from_config();
            }
            ui.open_dialog(modal);
        }

        // Handle multi-file import dialog results
        if let Some(paths) = ui.file_dialog_result(DIALOG_IMPORT_BOOKS) {
            let mut imported_count = 0usize;
            let mut last_err: Option<String> = None;
            for p in paths {
                match self.import_book_path(&p) {
                    Ok(_) => imported_count += 1,
                    Err(e) => last_err = Some(e),
                }
            }
            if imported_count > 0 {
                ctx.toast(format!("已成功导入 {imported_count} 本电子书到书架"));
            } else if let Some(err) = last_err {
                ctx.toast(err);
            }
        }

        self.render_top_bar(ui, ctx);
        ui.separator();
        self.render_bookshelf(ui, ctx);
        self.render_bottom_bar(ui);

        // Modal popups (ESC or click scrim to dismiss)
        self.render_settings_sheet(ui, ctx);
        self.render_chapters_dialog(ui, ctx);
        self.render_search_dialog(ui, ctx);
        self.render_help_dialog(ui);
    }
}

fn setting_label_with_tip(ui: &mut Ui<'_>, title: &str, tip: &str) {
    let t = ui.theme();
    ui.row().gap(6).items_center().children(|ui| {
        ui.text(title).text_sm().font_semibold();
        let tip_resp = ui
            .icon(IconName::Info)
            .size(14)
            .text_color(t.muted_foreground)
            .tooltip(tip)
            .response();
        if tip_resp.hovered() {
            ui.set_cursor(CursorIcon::Help);
        }
    });
}

fn hotkey_row(ui: &mut Ui<'_>, label: &str, value: &mut String, changed: &mut bool) {
    ui.row().w_fill().gap(10).items_center().children(|ui| {
        ui.text(label).text_sm();
        ui.spacer();
        if ui
            .text_input(value)
            .placeholder("留空禁用")
            .small()
            .w(150)
            .changed()
        {
            *changed = true;
        }
    });
}

fn help_section(ui: &mut Ui<'_>, heading: &str, body: &str) {
    let t = ui.theme();
    ui.column()
        .w_fill()
        .p(10)
        .gap(5)
        .rounded_md()
        .bg(t.surface)
        .border(1.0, t.border)
        .children(|ui| {
            ui.text(heading).text_sm().font_semibold();
            ui.text(body).text_sm().muted();
        });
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

fn main() {
    let _ = run_window_plugin(SecretReaderApp::new());
}
