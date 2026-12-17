#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use chrono::{DateTime, Local, TimeZone};
use rtools_plugin_sdk::db::PluginDb;
use rtools_plugin_sdk::panel::{
    AlignMode, BadgeVariant, ButtonVariant, NodeStyle, PanelApp, PanelHost, PanelNode, PanelView,
    PanelWaker as Waker, clickable_row, col, row, run_panel_plugin, sep, spacer,
};
use rtools_plugin_sdk::win_util::{self, CREATE_NO_WINDOW};
use serde::{Deserialize, Serialize};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_ATTRIBUTE_NORMAL, OPEN_EXISTING, ReadFile, WriteFile};
use windows_sys::Win32::System::Pipes::PeekNamedPipe;

const PIPE_PATH: &str = r"\\.\pipe\PulseIndex";
const SERVICE_NAME: &str = "PulseIndex";
const INDEX_MAGIC: u32 = 0x5844_4950; // 'PIDX'
const MAX_PAYLOAD_BYTES: usize = 48 * 1024 * 1024;
const UNIX_FILETIME_EPOCH: u64 = 116_444_736_000_000_000;
const PAGE_SIZE: u32 = 60;

const REQ_IDX_STATUS: u32 = 1;
const REQ_IDX_SEARCH: u32 = 2;
const REQ_IDX_CANCEL_SESSION: u32 = 8;
const RSP_IDX_STATUS: u32 = 101;
const RSP_IDX_SEARCH: u32 = 102;

#[derive(Debug, Clone)]
pub struct SearchHit {
    pub path: String,
    pub name: String,
    pub dir: String,
    pub is_dir: bool,
    pub size: u64,
    pub mtime_ms: i64,
}

#[derive(Debug, Clone)]
struct SearchQuery {
    needle: String,
    path_prefix: String,
    folders_only: bool,
    sort: u32,
    sort_desc: bool,
    limit: u32,
    offset: u32,
    rank: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ServiceState {
    Idle,
    Waking,
    Connecting,
    Indexing,
    Ready,
    Error,
}

#[derive(Debug, Clone)]
struct ServiceStatus {
    state: ServiceState,
    #[allow(dead_code)]
    ready: bool,
    count: u32,
    text: String,
}

impl Default for ServiceStatus {
    fn default() -> Self {
        Self {
            state: ServiceState::Idle,
            ready: false,
            count: 0,
            text: "休眠省电中".to_string(),
        }
    }
}

enum WorkerCmd {
    Probe { waker: Option<Waker> },
    Search { query: SearchQuery, waker: Option<Waker> },
    Cancel,
    Disconnect(String),
}

enum WorkerEvent {
    Status(ServiceStatus),
    Result {
        append: bool,
        total: u32,
        hits: Vec<SearchHit>,
        partial: bool,
        elapsed_ms: u64,
    },
    Error(String),
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct PulseHistory {
    items: Vec<String>,
}

pub struct PulseSearchPlugin {
    cmd_tx: Sender<WorkerCmd>,
    evt_rx: Receiver<WorkerEvent>,
    needle: String,
    path_prefix: String,
    folders_only: bool,
    sort_mode: usize, // 0: 相关度, 1: 修改时间↓, 2: 文件大小↓, 3: 名称A-Z
    hits: Vec<SearchHit>,
    total: u32,
    partial: bool,
    elapsed_ms: u64,
    selected: usize,
    loading: bool,
    loading_more: bool,
    error_msg: Option<String>,
    status: ServiceStatus,
    history: PulseHistory,
    has_pulse_exe: bool,
    pending_debounce: Option<Instant>,
}

impl PulseSearchPlugin {
    pub fn new() -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (evt_tx, evt_rx) = mpsc::channel();
        std::thread::spawn(move || worker_loop(cmd_rx, evt_tx));

        let db = PluginDb::new("pulse-search");
        let history: PulseHistory = db.load_or_migrate("history", "pulse_history.json");
        let has_pulse_exe = find_pulse_executable().is_some();

        Self {
            cmd_tx,
            evt_rx,
            needle: String::new(),
            path_prefix: String::new(),
            folders_only: false,
            sort_mode: 0,
            hits: Vec::new(),
            total: 0,
            partial: false,
            elapsed_ms: 0,
            selected: 0,
            loading: false,
            loading_more: false,
            error_msg: None,
            status: ServiceStatus::default(),
            history,
            has_pulse_exe,
            pending_debounce: None,
        }
    }

    fn has_active_query(&self) -> bool {
        !self.needle.trim().is_empty() || !self.path_prefix.trim().is_empty()
    }

    fn sort_params(&self) -> (u32, bool) {
        match self.sort_mode {
            1 => (3, true),  // Mtime desc
            2 => (2, true),  // Size desc
            3 => (1, false), // Name asc
            _ => (0, false), // Relevance
        }
    }

    fn trigger_search(&mut self, offset: u32, waker: Option<Waker>) {
        self.pending_debounce = None;
        if !self.has_active_query() {
            let _ = self.cmd_tx.send(WorkerCmd::Cancel);
            self.hits.clear();
            self.total = 0;
            self.loading = false;
            self.loading_more = false;
            self.error_msg = None;
            return;
        }
        let is_more = offset > 0;
        self.loading = !is_more;
        self.loading_more = is_more;
        self.error_msg = None;

        let (sort, sort_desc) = self.sort_params();
        let query = SearchQuery {
            needle: self.needle.trim().to_string(),
            path_prefix: self.path_prefix.trim().to_string(),
            folders_only: self.folders_only,
            sort,
            sort_desc,
            limit: PAGE_SIZE,
            offset,
            rank: sort == 0,
        };
        let _ = self.cmd_tx.send(WorkerCmd::Search { query, waker });
    }

    fn save_history(&mut self, q: &str) {
        let q = q.trim();
        if q.chars().count() < 2 {
            return;
        }
        self.history.items.retain(|x| x != q);
        self.history.items.insert(0, q.to_string());
        self.history.items.truncate(10);
        let db = PluginDb::new("pulse-search");
        let _ = db.set_item("history", &self.history);
    }

    fn run_hit_action(&mut self, index: usize, action: &str, host: &PanelHost) {
        let Some(hit) = self.hits.get(index).cloned() else {
            return;
        };
        if !self.needle.trim().is_empty() {
            let q = self.needle.trim().to_string();
            self.save_history(&q);
        }
        match action {
            "open" => {
                if let Err(e) = win_util::shell_open(&hit.path) {
                    host.toast(e);
                } else {
                    host.hide_window();
                }
            }
            "reveal" => {
                if let Err(e) = win_util::reveal_in_explorer(&hit.path) {
                    host.toast(e);
                } else {
                    host.hide_window();
                }
            }
            "pulse" => {
                let folder = if hit.is_dir { &hit.path } else { &hit.dir };
                if let Some(exe) = find_pulse_executable() {
                    let _ = win_util::spawn_detached(&exe, &[folder]);
                    host.hide_window();
                } else {
                    let _ = win_util::reveal_in_explorer(&hit.path);
                    host.hide_window();
                }
            }
            "copy_path" => {
                host.copy_text(&hit.path);
                host.toast("已复制完整路径");
            }
            "copy_file" => match win_util::copy_file_to_clipboard(&hit.path) {
                Ok(()) => host.toast("已复制文件本体，可直接 Ctrl+V 粘贴"),
                Err(e) => host.toast(format!("复制文件失败: {e}")),
            },
            "terminal" => {
                if let Err(e) = win_util::open_terminal_at(&hit.path, hit.is_dir) {
                    host.toast(e);
                } else {
                    host.hide_window();
                }
            }
            "scope" => {
                self.path_prefix = if hit.is_dir { hit.path } else { hit.dir };
                self.trigger_search(0, Some(host.waker()));
            }
            _ => {}
        }
    }
}

impl Default for PulseSearchPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl PanelApp for PulseSearchPlugin {
    fn on_enter(&mut self, query: &str, _dark_mode: bool, host: &PanelHost) {
        self.needle = query.trim().to_string();
        self.hits.clear();
        self.total = 0;
        self.selected = 0;
        self.error_msg = None;
        if self.has_active_query() {
            self.trigger_search(0, Some(host.waker()));
        } else {
            let _ = self.cmd_tx.send(WorkerCmd::Probe {
                waker: Some(host.waker()),
            });
        }
    }

    fn on_exit(&mut self) {
        self.pending_debounce = None;
        let _ = self.cmd_tx.send(WorkerCmd::Disconnect(
            "已断开连接（15秒后 PulseIndex 自动休眠）".to_string(),
        ));
        // Brief pause so the worker thread cleanly closes the named pipe handle before exit.
        std::thread::sleep(Duration::from_millis(30));
    }

    fn on_query_change(&mut self, query: &str, host: &PanelHost) {
        if self.needle == query {
            return;
        }
        self.needle = query.to_string();
        if !self.has_active_query() {
            self.trigger_search(0, Some(host.waker()));
        } else {
            self.pending_debounce = Some(Instant::now() + Duration::from_millis(90));
        }
    }

    fn tick_interval(&self) -> Option<Duration> {
        self.pending_debounce.map(|_| Duration::from_millis(35))
    }

    fn poll(&mut self, host: &PanelHost) -> bool {
        let mut changed = false;
        if let Some(due) = self.pending_debounce
            && Instant::now() >= due
        {
            self.trigger_search(0, Some(host.waker()));
            changed = true;
        }

        while let Ok(evt) = self.evt_rx.try_recv() {
            changed = true;
            match evt {
                WorkerEvent::Status(st) => {
                    self.status = st;
                }
                WorkerEvent::Result {
                    append,
                    total,
                    hits,
                    partial,
                    elapsed_ms,
                } => {
                    self.loading = false;
                    self.loading_more = false;
                    self.error_msg = None;
                    self.total = total;
                    self.partial = partial;
                    self.elapsed_ms = elapsed_ms;
                    if append {
                        self.hits.extend(hits);
                    } else {
                        self.hits = hits;
                        self.selected = 0;
                    }
                }
                WorkerEvent::Error(msg) => {
                    self.loading = false;
                    self.loading_more = false;
                    self.error_msg = Some(msg);
                }
            }
        }
        changed
    }

    fn on_key(&mut self, key: &str, ctrl: bool, _shift: bool, _alt: bool, host: &PanelHost) {
        match key {
            "Tab" => {
                self.folders_only = !self.folders_only;
                if self.has_active_query() {
                    self.trigger_search(0, Some(host.waker()));
                }
            }
            "Down" if !self.hits.is_empty() => {
                self.selected = (self.selected + 1).min(self.hits.len() - 1);
            }
            "Up" if !self.hits.is_empty() => {
                self.selected = self.selected.saturating_sub(1);
            }
            "PageDown" if !self.hits.is_empty() => {
                self.selected = (self.selected + 8).min(self.hits.len() - 1);
            }
            "PageUp" if !self.hits.is_empty() => {
                self.selected = self.selected.saturating_sub(8);
            }
            "Enter" if !self.hits.is_empty() => {
                if ctrl {
                    self.run_hit_action(self.selected, "reveal", host);
                } else {
                    self.run_hit_action(self.selected, "open", host);
                }
            }
            _ => {}
        }
    }

    fn on_drop_files(&mut self, paths: &[String], host: &PanelHost) {
        if let Some(first) = paths.first() {
            let p = Path::new(first);
            if p.is_dir() {
                self.path_prefix = first.clone();
                self.trigger_search(0, Some(host.waker()));
            } else if let Some(parent) = p.parent() {
                self.path_prefix = parent.to_string_lossy().into_owned();
                self.trigger_search(0, Some(host.waker()));
            }
        }
    }

    fn on_input_change(&mut self, id: &str, value: &str, host: &PanelHost) -> bool {
        if id == "sort_mode"
            && let Ok(m) = value.parse::<usize>()
        {
            if self.sort_mode != m {
                self.sort_mode = m;
                if self.has_active_query() {
                    self.trigger_search(0, Some(host.waker()));
                }
                return true;
            }
        }
        false
    }

    fn on_action(&mut self, id: &str, value: Option<&str>, host: &PanelHost) {
        match id {
            "filter_all" => {
                if self.folders_only {
                    self.folders_only = false;
                    if self.has_active_query() {
                        self.trigger_search(0, Some(host.waker()));
                    }
                }
            }
            "filter_dirs" => {
                if !self.folders_only {
                    self.folders_only = true;
                    if self.has_active_query() {
                        self.trigger_search(0, Some(host.waker()));
                    }
                }
            }
            "clear_scope" => {
                self.path_prefix.clear();
                self.trigger_search(0, Some(host.waker()));
            }
            "clear_history" => {
                self.history.items.clear();
                let db = PluginDb::new("pulse-search");
                let _ = db.set_item("history", &self.history);
            }
            "pick_query" => {
                if let Some(q) = value {
                    self.needle = q.to_string();
                    host.set_sub_query(q);
                    self.trigger_search(0, Some(host.waker()));
                }
            }
            "retry_wake" => {
                self.trigger_search(0, Some(host.waker()));
            }
            "load_more" => {
                if (self.hits.len() as u32) < self.total && !self.loading_more {
                    self.trigger_search(self.hits.len() as u32, Some(host.waker()));
                }
            }
            "hit_open" | "hit_reveal" | "hit_copy_path" | "hit_copy_file" | "hit_pulse" => {
                if let Some(idx) = value.and_then(|v| v.parse::<usize>().ok()) {
                    self.selected = idx;
                    let act = match id {
                        "hit_open" => "open",
                        "hit_reveal" => "reveal",
                        "hit_copy_path" => "copy_path",
                        "hit_copy_file" => "copy_file",
                        "hit_pulse" => "pulse",
                        _ => "open",
                    };
                    self.run_hit_action(idx, act, host);
                }
            }
            _ => {}
        }
    }

    fn view(&self) -> PanelView {
        // Top filter + status bar
        let mut top_children = vec![
            PanelNode::Button {
                id: "filter_all".into(),
                label: "全部".into(),
                value: None,
                variant: if !self.folders_only {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Outline
                },
                small: true,
                w: None,
                h: None,
                w_fill: false,
                bg: None,
                hover_bg: None,
                text_color: None,
                disabled: false,
            },
            PanelNode::Button {
                id: "filter_dirs".into(),
                label: "仅文件夹".into(),
                value: None,
                variant: if self.folders_only {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Outline
                },
                small: true,
                w: None,
                h: None,
                w_fill: false,
                bg: None,
                hover_bg: None,
                text_color: None,
                disabled: false,
            },
            PanelNode::Select {
                id: "sort_mode".into(),
                selected: self.sort_mode,
                options: vec![
                    "相关度".into(),
                    "修改时间 ↓".into(),
                    "文件大小 ↓".into(),
                    "名称 A-Z".into(),
                ],
                small: true,
                w: Some(116.0),
            },
        ];

        if !self.path_prefix.is_empty() {
            let short = Path::new(&self.path_prefix)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&self.path_prefix);
            top_children.push(PanelNode::Badge {
                text: format!("目录: {short}"),
                variant: BadgeVariant::Primary,
                close_action: Some("clear_scope".into()),
            });
        }

        top_children.push(spacer());

        let status_label = match self.status.state {
            ServiceState::Ready => format!("● 已索引 {}", format_count(self.status.count)),
            ServiceState::Waking => "◌ 唤醒 PulseIndex…".to_string(),
            ServiceState::Connecting => "◌ 连接中…".to_string(),
            ServiceState::Indexing => format!("◌ {}", self.status.text),
            ServiceState::Error => "● 服务未就绪".to_string(),
            ServiceState::Idle => "○ 休眠省电中".to_string(),
        };
        let status_color = match self.status.state {
            ServiceState::Ready => "success",
            ServiceState::Error => "danger",
            ServiceState::Waking | ServiceState::Connecting | ServiceState::Indexing => "warning",
            ServiceState::Idle => "muted_fg",
        };
        top_children.push(PanelNode::Text {
            text: status_label,
            sm: true,
            semibold: false,
            medium: false,
            muted: false,
            mono: false,
            truncate: false,
            color: Some(status_color.into()),
            align: None,
            w: None,
            w_fill: false,
        });

        if self.has_active_query() && (!self.hits.is_empty() || !self.loading) {
            let plus = if self.partial { "+" } else { "" };
            top_children.push(PanelNode::Badge {
                text: format!("{}{} 条 · {}ms", self.total, plus, self.elapsed_ms),
                variant: BadgeVariant::Default,
                close_action: None,
            });
        }

        let topbar = row(
            NodeStyle::default()
                .w_fill()
                .px(14.0)
                .py(8.0)
                .gap(8.0)
                .items_center()
                .bg("surface"),
            top_children,
        );

        let mut root_children = vec![topbar, sep()];

        // Main area
        if !self.has_active_query() {
            let mut empty_blocks = vec![col(
                NodeStyle::default().w_fill().gap(4.0),
                vec![
                    PanelNode::Text {
                        text: "在顶部输入框键入关键词开始全盘搜索".into(),
                        sm: false,
                        semibold: true,
                        medium: false,
                        muted: false,
                        mono: false,
                        truncate: false,
                        color: None,
                        align: None,
                        w: None,
                        w_fill: false,
                    },
                    PanelNode::Text {
                        text: "直连 PulseIndex 命名管道 · 退出自动断开，15 秒后服务休眠归 0 MB（可拖入文件夹限定范围）".into(),
                        sm: true,
                        semibold: false,
                        medium: false,
                        muted: true,
                        mono: false,
                        truncate: false,
                        color: None,
                        align: None,
                        w: None,
                        w_fill: false,
                    },
                ],
            )];

            if !self.history.items.is_empty() {
                let hist_btns = self
                    .history
                    .items
                    .iter()
                    .map(|item| PanelNode::Button {
                        id: "pick_query".into(),
                        label: item.clone(),
                        value: Some(item.clone()),
                        variant: ButtonVariant::Outline,
                        small: true,
                        w: None,
                        h: None,
                        w_fill: false,
                        bg: None,
                        hover_bg: None,
                        text_color: None,
                        disabled: false,
                    })
                    .collect();

                empty_blocks.push(col(
                    NodeStyle::default().w_fill().gap(8.0),
                    vec![
                        row(
                            NodeStyle::default().w_fill().items_center(),
                            vec![
                                PanelNode::Text {
                                    text: "最近搜索".into(),
                                    sm: true,
                                    semibold: false,
                                    medium: true,
                                    muted: true,
                                    mono: false,
                                    truncate: false,
                                    color: None,
                                    align: None,
                                    w: None,
                                    w_fill: false,
                                },
                                spacer(),
                                PanelNode::Button {
                                    id: "clear_history".into(),
                                    label: "清空".into(),
                                    value: None,
                                    variant: ButtonVariant::Ghost,
                                    small: true,
                                    w: None,
                                    h: None,
                                    w_fill: false,
                                    bg: None,
                                    hover_bg: None,
                                    text_color: None,
                                    disabled: false,
                                },
                            ],
                        ),
                        PanelNode::Flow {
                            gap: Some(6.0),
                            w_fill: true,
                            children: hist_btns,
                        },
                    ],
                ));
            }

            let syntaxes = [
                ("ext:pdf ", "按扩展名筛选"),
                ("size:>50mb ", "大于 50MB 的文件"),
                ("dm:today ", "今天修改的文件"),
                ("*.json", "通配符匹配"),
                ("report !old", "空格且 / !排除"),
                ("fapiao", "拼音全拼/首字母"),
            ];
            let syntax_btns = syntaxes
                .iter()
                .map(|(q, desc)| PanelNode::Button {
                    id: "pick_query".into(),
                    label: format!("{q}  ({desc})"),
                    value: Some((*q).to_string()),
                    variant: ButtonVariant::Outline,
                    small: true,
                    w: None,
                    h: None,
                    w_fill: false,
                    bg: None,
                    hover_bg: None,
                    text_color: None,
                    disabled: false,
                })
                .collect();

            empty_blocks.push(col(
                NodeStyle::default().w_fill().gap(8.0),
                vec![
                    PanelNode::Text {
                        text: "常用搜索语法（点击试用）".into(),
                        sm: true,
                        semibold: false,
                        medium: true,
                        muted: true,
                        mono: false,
                        truncate: false,
                        color: None,
                        align: None,
                        w: None,
                        w_fill: false,
                    },
                    PanelNode::Flow {
                        gap: Some(8.0),
                        w_fill: true,
                        children: syntax_btns,
                    },
                ],
            ));

            root_children.push(col(
                NodeStyle::default().fill().p(18.0).gap(14.0),
                empty_blocks,
            ));
        } else if let Some(ref err) = self.error_msg {
            root_children.push(col(
                NodeStyle::default().fill().p(24.0).gap(10.0).items_center(),
                vec![
                    PanelNode::Text {
                        text: "无法连接 PulseIndex 服务".into(),
                        sm: false,
                        semibold: true,
                        medium: false,
                        muted: false,
                        mono: false,
                        truncate: false,
                        color: None,
                        align: None,
                        w: None,
                        w_fill: false,
                    },
                    PanelNode::Text {
                        text: err.clone(),
                        sm: true,
                        semibold: false,
                        medium: false,
                        muted: true,
                        mono: false,
                        truncate: false,
                        color: None,
                        align: None,
                        w: None,
                        w_fill: false,
                    },
                    PanelNode::Button {
                        id: "retry_wake".into(),
                        label: "重新唤醒 PulseIndex".into(),
                        value: None,
                        variant: ButtonVariant::Primary,
                        small: false,
                        w: None,
                        h: None,
                        w_fill: false,
                        bg: None,
                        hover_bg: None,
                        text_color: None,
                        disabled: false,
                    },
                ],
            ));
        } else if self.loading && self.hits.is_empty() {
            root_children.push(col(
                NodeStyle::default().fill().p(28.0).gap(10.0).items_center(),
                vec![
                    PanelNode::Spinner,
                    PanelNode::Text {
                        text: self.status.text.clone(),
                        sm: false,
                        semibold: false,
                        medium: true,
                        muted: false,
                        mono: false,
                        truncate: false,
                        color: None,
                        align: None,
                        w: None,
                        w_fill: false,
                    },
                    PanelNode::Text {
                        text: "首次冷启动唤醒约需 1~2 秒，后续搜索毫秒级响应".into(),
                        sm: true,
                        semibold: false,
                        medium: false,
                        muted: true,
                        mono: false,
                        truncate: false,
                        color: None,
                        align: None,
                        w: None,
                        w_fill: false,
                    },
                ],
            ));
        } else if self.hits.is_empty() {
            root_children.push(col(
                NodeStyle::default().fill().p(28.0).gap(6.0).items_center(),
                vec![
                    PanelNode::Text {
                        text: "未找到匹配的文件".into(),
                        sm: false,
                        semibold: true,
                        medium: false,
                        muted: false,
                        mono: false,
                        truncate: false,
                        color: None,
                        align: None,
                        w: None,
                        w_fill: false,
                    },
                    PanelNode::Text {
                        text: if self.folders_only {
                            "当前已开启「仅文件夹」，按 Tab 可切回全部".into()
                        } else {
                            "可尝试更短的关键词、拼音或清除目录限定".into()
                        },
                        sm: true,
                        semibold: false,
                        medium: false,
                        muted: true,
                        mono: false,
                        truncate: false,
                        color: None,
                        align: None,
                        w: None,
                        w_fill: false,
                    },
                ],
            ));
        } else {
            let selected = self.selected;
            let has_pulse = self.has_pulse_exe;
            let items = self
                .hits
                .iter()
                .enumerate()
                .map(|(i, hit)| {
                    let is_sel = i == selected;
                    let row_bg = if is_sel { "selected" } else { "background" };
                    let hover_bg = if is_sel { "selected" } else { "hover_row" };
                    let idx_str = i.to_string();
                    let idx_text = if i < 9 {
                        format!("{}", i + 1)
                    } else {
                        String::new()
                    };

                    let mut act_btns = vec![
                        PanelNode::Button {
                            id: "hit_reveal".into(),
                            label: "定位".into(),
                            value: Some(idx_str.clone()),
                            variant: ButtonVariant::Outline,
                            small: true,
                            w: None,
                            h: None,
                            w_fill: false,
                            bg: None,
                            hover_bg: None,
                            text_color: None,
                            disabled: false,
                        },
                        PanelNode::Button {
                            id: "hit_copy_path".into(),
                            label: "路径".into(),
                            value: Some(idx_str.clone()),
                            variant: ButtonVariant::Outline,
                            small: true,
                            w: None,
                            h: None,
                            w_fill: false,
                            bg: None,
                            hover_bg: None,
                            text_color: None,
                            disabled: false,
                        },
                        PanelNode::Button {
                            id: "hit_copy_file".into(),
                            label: "复制".into(),
                            value: Some(idx_str.clone()),
                            variant: ButtonVariant::Outline,
                            small: true,
                            w: None,
                            h: None,
                            w_fill: false,
                            bg: None,
                            hover_bg: None,
                            text_color: None,
                            disabled: false,
                        },
                    ];
                    if is_sel && has_pulse {
                        act_btns.push(PanelNode::Button {
                            id: "hit_pulse".into(),
                            label: "Pulse".into(),
                            value: Some(idx_str.clone()),
                            variant: ButtonVariant::Ghost,
                            small: true,
                            w: None,
                            h: None,
                            w_fill: false,
                            bg: None,
                            hover_bg: None,
                            text_color: None,
                            disabled: false,
                        });
                    }

                    clickable_row(
                        NodeStyle::default()
                            .fill()
                            .px(12.0)
                            .gap(10.0)
                            .items_center()
                            .bg(row_bg)
                            .hover_bg(hover_bg),
                        "hit_open",
                        Some(idx_str),
                        vec![
                            PanelNode::Text {
                                text: idx_text,
                                sm: true,
                                semibold: false,
                                medium: false,
                                muted: false,
                                mono: false,
                                truncate: false,
                                color: Some(if is_sel { "accent" } else { "muted_fg" }.into()),
                                align: Some(AlignMode::Center),
                                w: Some(16.0),
                                w_fill: false,
                            },
                            PanelNode::FileIcon {
                                path: hit.path.clone(),
                                is_dir: hit.is_dir,
                                size: 20.0,
                            },
                            col(
                                NodeStyle::default().w_fill().gap(1.0),
                                vec![
                                    PanelNode::Text {
                                        text: hit.name.clone(),
                                        sm: false,
                                        semibold: false,
                                        medium: true,
                                        muted: false,
                                        mono: false,
                                        truncate: true,
                                        color: if is_sel {
                                            Some("selected_text".into())
                                        } else {
                                            None
                                        },
                                        align: None,
                                        w: None,
                                        w_fill: false,
                                    },
                                    PanelNode::Text {
                                        text: hit.dir.clone(),
                                        sm: true,
                                        semibold: false,
                                        medium: false,
                                        muted: true,
                                        mono: false,
                                        truncate: true,
                                        color: None,
                                        align: None,
                                        w: None,
                                        w_fill: false,
                                    },
                                ],
                            ),
                            col(
                                NodeStyle::default().w(78.0).items_end().gap(1.0),
                                vec![
                                    PanelNode::Text {
                                        text: format_size(hit.size, hit.is_dir),
                                        sm: true,
                                        semibold: false,
                                        medium: false,
                                        muted: true,
                                        mono: false,
                                        truncate: false,
                                        color: None,
                                        align: None,
                                        w: None,
                                        w_fill: false,
                                    },
                                    PanelNode::Text {
                                        text: format_time(hit.mtime_ms),
                                        sm: true,
                                        semibold: false,
                                        medium: false,
                                        muted: true,
                                        mono: false,
                                        truncate: false,
                                        color: None,
                                        align: None,
                                        w: None,
                                        w_fill: false,
                                    },
                                ],
                            ),
                            row(NodeStyle::default().gap(4.0).items_center(), act_btns),
                        ],
                    )
                })
                .collect();

            root_children.push(PanelNode::List {
                row_height: 50.0,
                fill: true,
                items,
            });

            if (self.hits.len() as u32) < self.total && !self.loading_more {
                let plus = if self.partial { "+" } else { "" };
                root_children.push(row(
                    NodeStyle::default().w_fill().py(6.0).items_center(),
                    vec![
                        spacer(),
                        PanelNode::Button {
                            id: "load_more".into(),
                            label: format!(
                                "加载更多（已显示 {} / {}{}）",
                                self.hits.len(),
                                self.total,
                                plus
                            ),
                            value: None,
                            variant: ButtonVariant::Outline,
                            small: true,
                            w: None,
                            h: None,
                            w_fill: false,
                            bg: None,
                            hover_bg: None,
                            text_color: None,
                            disabled: false,
                        },
                        spacer(),
                    ],
                ));
            }
        }

        // Keyboard hints footer
        root_children.push(sep());
        root_children.push(row(
            NodeStyle::default()
                .w_fill()
                .px(14.0)
                .py(6.0)
                .gap(12.0)
                .items_center()
                .bg("surface"),
            vec![
                PanelNode::Kbd {
                    text: "Enter".into(),
                },
                PanelNode::Text {
                    text: "打开".into(),
                    sm: true,
                    semibold: false,
                    medium: false,
                    muted: true,
                    mono: false,
                    truncate: false,
                    color: None,
                    align: None,
                    w: None,
                    w_fill: false,
                },
                PanelNode::Kbd {
                    text: "Ctrl+Enter".into(),
                },
                PanelNode::Text {
                    text: "定位目录".into(),
                    sm: true,
                    semibold: false,
                    medium: false,
                    muted: true,
                    mono: false,
                    truncate: false,
                    color: None,
                    align: None,
                    w: None,
                    w_fill: false,
                },
                PanelNode::Kbd { text: "Tab".into() },
                PanelNode::Text {
                    text: "切换仅文件夹".into(),
                    sm: true,
                    semibold: false,
                    medium: false,
                    muted: true,
                    mono: false,
                    truncate: false,
                    color: None,
                    align: None,
                    w: None,
                    w_fill: false,
                },
                PanelNode::Kbd { text: "↑/↓".into() },
                PanelNode::Text {
                    text: "选择结果".into(),
                    sm: true,
                    semibold: false,
                    medium: false,
                    muted: true,
                    mono: false,
                    truncate: false,
                    color: None,
                    align: None,
                    w: None,
                    w_fill: false,
                },
            ],
        ));

        PanelView {
            uses_sub_input: true,
            sub_input_placeholder: "输入文件名 / 拼音 / ext:pdf / size:>50mb / dm:today ...".into(),
            preferred_height: Some(580.0),
            capture_keys: vec![
                "Tab".into(),
                "Down".into(),
                "Up".into(),
                "PageDown".into(),
                "PageUp".into(),
                "Ctrl+Enter".into(),
                "Enter".into(),
            ],
            refresh_ms: None,
            root: col(NodeStyle::default().fill(), root_children),
        }
    }
}

// ---------------------------------------------------------------------------
// Background Named Pipe Client Worker (Windows \\.\pipe\PulseIndex)
// ---------------------------------------------------------------------------

struct PipeConn {
    handle: HANDLE,
}

impl PipeConn {
    fn open() -> Result<Self, u32> {
        let wide: Vec<u16> = std::ffi::OsStr::new(PIPE_PATH)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            Err(unsafe { windows_sys::Win32::Foundation::GetLastError() })
        } else {
            Ok(Self { handle })
        }
    }

    fn write_all(&self, data: &[u8]) -> bool {
        let mut written_total = 0usize;
        while written_total < data.len() {
            let mut written: u32 = 0;
            let ok = unsafe {
                WriteFile(
                    self.handle,
                    data[written_total..].as_ptr(),
                    (data.len() - written_total) as u32,
                    &mut written,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 || written == 0 {
                return false;
            }
            written_total += written as usize;
        }
        true
    }

    fn available_bytes(&self) -> Result<u32, ()> {
        let mut avail: u32 = 0;
        let ok = unsafe {
            PeekNamedPipe(
                self.handle,
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                &mut avail,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 { Err(()) } else { Ok(avail) }
    }

    fn read_chunk(&self, buf: &mut [u8]) -> Result<usize, ()> {
        let mut read_n: u32 = 0;
        let ok = unsafe {
            ReadFile(
                self.handle,
                buf.as_mut_ptr(),
                buf.len() as u32,
                &mut read_n,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 { Err(()) } else { Ok(read_n as usize) }
    }
}

impl Drop for PipeConn {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.handle);
        }
    }
}

fn worker_loop(cmd_rx: Receiver<WorkerCmd>, evt_tx: Sender<WorkerEvent>) {
    let mut conn: Option<PipeConn> = None;
    let mut rx_buf: Vec<u8> = Vec::new();
    let mut waker: Option<Waker> = None;
    let session_id: u64 = (std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(1))
        .wrapping_mul(1000)
        .wrapping_add(std::process::id() as u64);

    let mut next_req_id: u32 = 1;
    let mut active_req_id: u32 = 0;
    let mut active_req_start = Instant::now();
    let mut active_query: Option<SearchQuery> = None;
    let mut waiting_ready_replay = false;
    let mut is_ready = false;
    let mut last_activity = Instant::now();

    let emit_status = |st: ServiceStatus, tx: &Sender<WorkerEvent>, w: &Option<Waker>| {
        let _ = tx.send(WorkerEvent::Status(st));
        if let Some(wk) = w {
            wk.wake();
        }
    };

    loop {
        let timeout = if conn.is_some() {
            Duration::from_millis(16)
        } else {
            Duration::from_millis(120)
        };

        match cmd_rx.recv_timeout(timeout) {
            Ok(cmd) => match cmd {
                WorkerCmd::Probe { waker: w } => {
                    if w.is_some() {
                        waker = w;
                    }
                    if conn.is_none() {
                        match PipeConn::open() {
                            Ok(c) => {
                                c.write_all(&build_frame(REQ_IDX_STATUS, 0, &[]));
                                conn = Some(c);
                                rx_buf.clear();
                                last_activity = Instant::now();
                            }
                            Err(_) => {
                                emit_status(
                                    ServiceStatus {
                                        state: ServiceState::Idle,
                                        ready: false,
                                        count: 0,
                                        text: "休眠省电中（输入关键词自动唤醒）".to_string(),
                                    },
                                    &evt_tx,
                                    &waker,
                                );
                            }
                        }
                    }
                }
                WorkerCmd::Search { query, waker: w } => {
                    if w.is_some() {
                        waker = w;
                    }
                    active_query = Some(query.clone());
                    last_activity = Instant::now();

                    if conn.is_none() {
                        emit_status(
                            ServiceStatus {
                                state: ServiceState::Connecting,
                                ready: false,
                                count: 0,
                                text: "正在连接 PulseIndex…".to_string(),
                            },
                            &evt_tx,
                            &waker,
                        );
                        match connect_or_wake(&evt_tx, &waker) {
                            Ok(c) => {
                                c.write_all(&build_frame(REQ_IDX_STATUS, 0, &[]));
                                conn = Some(c);
                                rx_buf.clear();
                                is_ready = false;
                            }
                            Err(msg) => {
                                emit_status(
                                    ServiceStatus {
                                        state: ServiceState::Error,
                                        ready: false,
                                        count: 0,
                                        text: msg.clone(),
                                    },
                                    &evt_tx,
                                    &waker,
                                );
                                let _ = evt_tx.send(WorkerEvent::Error(msg));
                                if let Some(ref wk) = waker {
                                    wk.wake();
                                }
                                continue;
                            }
                        }
                    }

                    if let Some(ref c) = conn {
                        if !is_ready {
                            waiting_ready_replay = true;
                            c.write_all(&build_frame(REQ_IDX_STATUS, 0, &[]));
                        } else {
                            waiting_ready_replay = false;
                            let req_id = next_req_id;
                            next_req_id = next_req_id.wrapping_add(1).max(1);
                            active_req_id = req_id;
                            active_req_start = Instant::now();
                            let payload = build_search_payload(&query, session_id);
                            if !c.write_all(&build_frame(REQ_IDX_SEARCH, req_id, &payload)) {
                                conn = None;
                                is_ready = false;
                            }
                        }
                    }
                }
                WorkerCmd::Cancel => {
                    active_req_id = next_req_id;
                    next_req_id = next_req_id.wrapping_add(1).max(1);
                    active_query = None;
                    waiting_ready_replay = false;
                    if let Some(ref c) = conn {
                        c.write_all(&build_frame(
                            REQ_IDX_CANCEL_SESSION,
                            0,
                            &session_id.to_le_bytes(),
                        ));
                    }
                }
                WorkerCmd::Disconnect(reason) => {
                    waiting_ready_replay = false;
                    is_ready = false;
                    if let Some(c) = conn.take() {
                        c.write_all(&build_frame(
                            REQ_IDX_CANCEL_SESSION,
                            0,
                            &session_id.to_le_bytes(),
                        ));
                        drop(c);
                    }
                    rx_buf.clear();
                    emit_status(
                        ServiceStatus {
                            state: ServiceState::Idle,
                            ready: false,
                            count: 0,
                            text: reason,
                        },
                        &evt_tx,
                        &waker,
                    );
                }
            },
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }

        // Idle disconnect after 120s so PulseIndex frees memory
        if conn.is_some() && last_activity.elapsed() > Duration::from_secs(120) {
            if let Some(c) = conn.take() {
                c.write_all(&build_frame(
                    REQ_IDX_CANCEL_SESSION,
                    0,
                    &session_id.to_le_bytes(),
                ));
                drop(c);
            }
            rx_buf.clear();
            is_ready = false;
            emit_status(
                ServiceStatus {
                    state: ServiceState::Idle,
                    ready: false,
                    count: 0,
                    text: "空闲超时，已断开释放内存".to_string(),
                },
                &evt_tx,
                &waker,
            );
        }

        // Pump incoming pipe bytes without blocking
        if let Some(ref c) = conn {
            let mut pipe_broken = false;
            match c.available_bytes() {
                Ok(avail) if avail > 0 => {
                    let mut tmp = vec![0u8; (avail as usize).min(256 * 1024)];
                    match c.read_chunk(&mut tmp) {
                        Ok(n) if n > 0 => {
                            rx_buf.extend_from_slice(&tmp[..n]);
                            last_activity = Instant::now();
                        }
                        _ => pipe_broken = true,
                    }
                }
                Ok(_) => {}
                Err(()) => pipe_broken = true,
            }

            if pipe_broken {
                conn = None;
                rx_buf.clear();
                is_ready = false;
                emit_status(
                    ServiceStatus {
                        state: ServiceState::Idle,
                        ready: false,
                        count: 0,
                        text: "管道已断开".to_string(),
                    },
                    &evt_tx,
                    &waker,
                );
                continue;
            }

            // Parse complete PIDX frames
            while rx_buf.len() >= 16 {
                let magic = u32::from_le_bytes(rx_buf[0..4].try_into().unwrap());
                let msg_type = u32::from_le_bytes(rx_buf[4..8].try_into().unwrap());
                let req_id = u32::from_le_bytes(rx_buf[8..12].try_into().unwrap());
                let payload_len = u32::from_le_bytes(rx_buf[12..16].try_into().unwrap()) as usize;

                if magic != INDEX_MAGIC || payload_len > MAX_PAYLOAD_BYTES {
                    conn = None;
                    rx_buf.clear();
                    is_ready = false;
                    break;
                }
                if rx_buf.len() < 16 + payload_len {
                    break;
                }
                let payload = rx_buf[16..16 + payload_len].to_vec();
                rx_buf.drain(..16 + payload_len);

                if msg_type == RSP_IDX_STATUS {
                    if let Some((ready, count, text)) = parse_status_payload(&payload) {
                        is_ready = ready;
                        let st = ServiceStatus {
                            state: if ready {
                                ServiceState::Ready
                            } else {
                                ServiceState::Indexing
                            },
                            ready,
                            count,
                            text: if text.is_empty() {
                                if ready {
                                    format!("已索引 {count} 项")
                                } else {
                                    "正在加载索引…".to_string()
                                }
                            } else {
                                text
                            },
                        };
                        emit_status(st, &evt_tx, &waker);

                        if ready && waiting_ready_replay
                            && let Some(ref q) = active_query
                            && let Some(ref c_ref) = conn
                        {
                            waiting_ready_replay = false;
                            let id = next_req_id;
                            next_req_id = next_req_id.wrapping_add(1).max(1);
                            active_req_id = id;
                            active_req_start = Instant::now();
                            let pl = build_search_payload(q, session_id);
                            c_ref.write_all(&build_frame(REQ_IDX_SEARCH, id, &pl));
                        }
                    }
                } else if msg_type == RSP_IDX_SEARCH {
                    if req_id != active_req_id {
                        continue;
                    }
                    if let Some((total, hits, partial)) = parse_search_payload(&payload) {
                        let append = active_query.as_ref().is_some_and(|q| q.offset > 0);
                        let elapsed_ms = active_req_start.elapsed().as_millis() as u64;
                        let _ = evt_tx.send(WorkerEvent::Result {
                            append,
                            total,
                            hits,
                            partial,
                            elapsed_ms,
                        });
                        if let Some(ref wk) = waker {
                            wk.wake();
                        }
                    }
                }
            }
        }
    }
}

fn connect_or_wake(evt_tx: &Sender<WorkerEvent>, waker: &Option<Waker>) -> Result<PipeConn, String> {
    if let Ok(c) = PipeConn::open() {
        return Ok(c);
    }

    let _ = evt_tx.send(WorkerEvent::Status(ServiceStatus {
        state: ServiceState::Waking,
        ready: false,
        count: 0,
        text: "正在按需唤醒 PulseIndex 服务…".to_string(),
    }));
    if let Some(wk) = waker {
        wk.wake();
    }

    start_pulse_service()?;

    let deadline = Instant::now() + Duration::from_secs(12);
    while Instant::now() < deadline {
        if let Ok(c) = PipeConn::open() {
            return Ok(c);
        }
        std::thread::sleep(Duration::from_millis(160));
    }
    Err("唤醒 PulseIndex 服务超时，请检查 Pulse 索引服务是否正常".to_string())
}

fn start_pulse_service() -> Result<(), String> {
    let out = Command::new("sc.exe")
        .args(["start", SERVICE_NAME, "--enable-search"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("无法执行 sc.exe: {e}"))?;

    if out.status.success() {
        return Ok(());
    }
    let code = out.status.code().unwrap_or(-1);
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    if code == 1056 || combined.contains("1056") {
        return Ok(());
    }
    if code == 1060 || combined.contains("1060") {
        return Err("未检测到 PulseIndex 服务，请先在 Pulse 设置中开启全盘索引服务".to_string());
    }
    if code == 1058 || combined.contains("1058") {
        return Err("PulseIndex 服务已被禁用，请在服务管理或 Pulse 设置中重新启用".to_string());
    }
    if code == 5 || combined.contains("拒绝访问") || combined.to_lowercase().contains("access is denied") {
        return Err("无权限启动 PulseIndex 服务，请检查 Pulse 服务安装状态".to_string());
    }
    Err(format!("唤醒 PulseIndex 服务失败（退出码 {code}）"))
}

fn encode_wstring(s: &str, out: &mut Vec<u8>) {
    let utf16: Vec<u16> = s.encode_utf16().collect();
    out.extend_from_slice(&(utf16.len() as u32).to_le_bytes());
    for unit in utf16 {
        out.extend_from_slice(&unit.to_le_bytes());
    }
}

fn read_wstring(buf: &[u8], off: &mut usize) -> Option<String> {
    if *off + 4 > buf.len() {
        return None;
    }
    let count = u32::from_le_bytes(buf[*off..*off + 4].try_into().ok()?) as usize;
    *off += 4;
    let byte_len = count.checked_mul(2)?;
    if *off + byte_len > buf.len() {
        return None;
    }
    let mut units = Vec::with_capacity(count);
    for chunk in buf[*off..*off + byte_len].chunks_exact(2) {
        units.push(u16::from_le_bytes([chunk[0], chunk[1]]));
    }
    *off += byte_len;
    Some(String::from_utf16_lossy(&units))
}

fn build_frame(msg_type: u32, req_id: u32, payload: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(16 + payload.len());
    frame.extend_from_slice(&INDEX_MAGIC.to_le_bytes());
    frame.extend_from_slice(&msg_type.to_le_bytes());
    frame.extend_from_slice(&req_id.to_le_bytes());
    frame.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    frame.extend_from_slice(payload);
    frame
}

fn build_search_payload(q: &SearchQuery, session_id: u64) -> Vec<u8> {
    let mut flags: u32 = 0;
    if q.rank {
        flags |= 1;
    }
    if q.folders_only {
        flags |= 2;
    }
    if q.sort_desc {
        flags |= 4;
    }

    let mut out = Vec::with_capacity(64 + q.needle.len() * 2 + q.path_prefix.len() * 2);
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&q.sort.to_le_bytes());
    out.extend_from_slice(&q.limit.clamp(1, 1000).to_le_bytes());
    out.extend_from_slice(&q.offset.to_le_bytes());
    encode_wstring(&q.needle, &mut out);
    encode_wstring(&q.path_prefix, &mut out);
    out.extend_from_slice(&session_id.to_le_bytes());
    out
}

fn parse_status_payload(buf: &[u8]) -> Option<(bool, u32, String)> {
    if buf.len() < 8 {
        return None;
    }
    let ready = u32::from_le_bytes(buf[0..4].try_into().ok()?) != 0;
    let count = u32::from_le_bytes(buf[4..8].try_into().ok()?);
    let mut off = 8;
    let text = read_wstring(buf, &mut off)?;
    Some((ready, count, text))
}

fn parse_search_payload(buf: &[u8]) -> Option<(u32, Vec<SearchHit>, bool)> {
    if buf.len() < 8 {
        return None;
    }
    let total = u32::from_le_bytes(buf[0..4].try_into().ok()?);
    let hit_count = u32::from_le_bytes(buf[4..8].try_into().ok()?) as usize;
    let mut off = 8;
    let mut hits = Vec::with_capacity(hit_count.min(1000));

    for _ in 0..hit_count {
        let full_path = read_wstring(buf, &mut off)?;
        let name = read_wstring(buf, &mut off)?;
        if off + 20 > buf.len() {
            return None;
        }
        let flags = u32::from_le_bytes(buf[off..off + 4].try_into().ok()?);
        off += 4;
        let size_lo = u32::from_le_bytes(buf[off..off + 4].try_into().ok()?) as u64;
        off += 4;
        let size_hi = u32::from_le_bytes(buf[off..off + 4].try_into().ok()?) as u64;
        off += 4;
        let mt_lo = u32::from_le_bytes(buf[off..off + 4].try_into().ok()?) as u64;
        off += 4;
        let mt_hi = u32::from_le_bytes(buf[off..off + 4].try_into().ok()?) as u64;
        off += 4;

        let size = (size_hi << 32) | size_lo;
        let ft = (mt_hi << 32) | mt_lo;
        let mtime_ms = if ft >= UNIX_FILETIME_EPOCH {
            ((ft - UNIX_FILETIME_EPOCH) / 10_000) as i64
        } else {
            0
        };
        let dir = Path::new(&full_path)
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();

        hits.push(SearchHit {
            path: full_path,
            name,
            dir,
            is_dir: (flags & 1) != 0,
            size,
            mtime_ms,
        });
    }

    if off + 8 <= buf.len() {
        off += 8; // revision
    }
    let partial = if off + 4 <= buf.len() {
        u32::from_le_bytes(buf[off..off + 4].try_into().ok()?) != 0
    } else {
        false
    };

    Some((total, hits, partial))
}

fn find_pulse_executable() -> Option<String> {
    let mut candidates = vec![
        r"D:\Software\Pulse\pulse.exe".to_string(),
        r"C:\Program Files\Pulse\pulse.exe".to_string(),
    ];
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        candidates.push(format!(r"{local}\Pulse\pulse.exe"));
    }
    candidates.into_iter().find(|p| Path::new(p).exists())
}

fn format_count(n: u32) -> String {
    if n >= 10_000 {
        format!("{:.1}万", n as f64 / 10_000.0)
    } else {
        n.to_string()
    }
}

fn format_size(bytes: u64, is_dir: bool) -> String {
    if is_dir {
        return "文件夹".to_string();
    }
    if bytes == 0 {
        return "0 B".to_string();
    }
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1024.0 && u < units.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if v >= 10.0 || u == 0 {
        format!("{} {}", v.round() as u64, units[u])
    } else {
        format!("{v:.1} {}", units[u])
    }
}

fn format_time(ms: i64) -> String {
    if ms <= 0 {
        return String::new();
    }
    let Some(dt) = Local.timestamp_millis_opt(ms).single() else {
        return String::new();
    };
    let now: DateTime<Local> = Local::now();
    if dt.date_naive() == now.date_naive() {
        dt.format("今天 %H:%M").to_string()
    } else if dt.format("%Y").to_string() == now.format("%Y").to_string() {
        dt.format("%m-%d %H:%M").to_string()
    } else {
        dt.format("%Y-%m-%d").to_string()
    }
}

fn main() {
    run_panel_plugin(PulseSearchPlugin::new());
}
