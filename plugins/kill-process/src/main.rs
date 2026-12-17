#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use rtools_plugin_sdk::panel::{
    AlignMode, ButtonVariant, NodeStyle, PanelApp, PanelHost, PanelNode, PanelView, PanelWaker,
    col, row, run_panel_plugin, sep, spacer,
};
use rtools_plugin_sdk::win_util::{self, CREATE_NO_WINDOW};
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};

#[derive(Debug, Clone)]
struct ProcRow {
    pid: u32,
    name: String,
    memory_mb: f64,
    cpu_percent: f32,
    exe_path: String,
}

enum WorkerCmd {
    Refresh(PanelWaker),
}

struct Snapshot {
    rows: Vec<ProcRow>,
    total_mem_gb: f64,
}

struct KillProcessPlugin {
    cmd_tx: Sender<WorkerCmd>,
    snap_rx: Receiver<Snapshot>,
    rows: Vec<ProcRow>,
    query: String,
    sort_by: usize,
    last_refresh: Instant,
    refreshing: bool,
    total_mem_gb: f64,
}

impl KillProcessPlugin {
    fn new() -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel::<WorkerCmd>();
        let (snap_tx, snap_rx) = mpsc::channel::<Snapshot>();

        std::thread::spawn(move || {
            let mut sys = System::new();
            while let Ok(WorkerCmd::Refresh(mut latest_waker)) = cmd_rx.recv() {
                while let Ok(WorkerCmd::Refresh(w)) = cmd_rx.try_recv() {
                    latest_waker = w;
                }
                sys.refresh_processes_specifics(
                    ProcessesToUpdate::All,
                    true,
                    ProcessRefreshKind::everything(),
                );
                let mut list = Vec::with_capacity(sys.processes().len());
                let mut mem_sum = 0u64;
                for (pid, proc_) in sys.processes() {
                    let mem = proc_.memory();
                    mem_sum += mem;
                    list.push(ProcRow {
                        pid: pid.as_u32(),
                        name: proc_.name().to_string_lossy().into_owned(),
                        memory_mb: mem as f64 / (1024.0 * 1024.0),
                        cpu_percent: proc_.cpu_usage(),
                        exe_path: proc_
                            .exe()
                            .map(|p| p.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                    });
                }
                let _ = snap_tx.send(Snapshot {
                    rows: list,
                    total_mem_gb: mem_sum as f64 / (1024.0 * 1024.0 * 1024.0),
                });
                latest_waker.wake();
            }
        });

        Self {
            cmd_tx,
            snap_rx,
            rows: Vec::new(),
            query: String::new(),
            sort_by: 0,
            last_refresh: Instant::now() - Duration::from_secs(10),
            refreshing: false,
            total_mem_gb: 0.0,
        }
    }

    fn request_refresh(&mut self, host: &PanelHost) {
        self.last_refresh = Instant::now();
        self.refreshing = true;
        let _ = self.cmd_tx.send(WorkerCmd::Refresh(host.waker()));
    }

    fn kill_pid(&mut self, pid: u32, tree: bool, name: &str, host: &PanelHost) {
        let mut args = vec!["/F"];
        if tree {
            args.push("/T");
        }
        let pid_str = pid.to_string();
        args.extend(["/PID", &pid_str]);

        let ok = Command::new("taskkill.exe")
            .args(&args)
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .is_ok_and(|s| s.success());

        if ok {
            host.toast(format!(
                "已{}结束进程 {name} (PID {pid})",
                if tree { "强制(含子进程)" } else { "" }
            ));
            self.request_refresh(host);
        } else {
            host.toast(format!(
                "结束进程 {name} (PID {pid}) 失败（可能需要管理员权限）"
            ));
        }
    }
}

impl PanelApp for KillProcessPlugin {
    fn on_enter(&mut self, query: &str, _dark_mode: bool, host: &PanelHost) {
        self.query = query.trim().to_string();
        self.request_refresh(host);
    }

    fn on_query_change(&mut self, query: &str, _host: &PanelHost) {
        self.query = query.to_string();
    }

    fn on_input_change(&mut self, id: &str, value: &str, _host: &PanelHost) -> bool {
        if id == "sort_by"
            && let Ok(v) = value.parse::<usize>()
        {
            self.sort_by = v;
            return true;
        }
        false
    }

    fn on_action(&mut self, id: &str, value: Option<&str>, host: &PanelHost) {
        match id {
            "refresh" => self.request_refresh(host),
            "reveal" => {
                if let Some(path) = value
                    && win_util::reveal_in_explorer(path).is_ok()
                {
                    host.hide_window();
                }
            }
            "kill" | "kill_tree" => {
                if let Some(raw) = value
                    && let Some((pid_s, name)) = raw.split_once('|')
                    && let Ok(pid) = pid_s.parse::<u32>()
                {
                    self.kill_pid(pid, id == "kill_tree", name, host);
                }
            }
            _ => {}
        }
    }

    fn tick_interval(&self) -> Option<Duration> {
        Some(Duration::from_secs(3))
    }

    fn poll(&mut self, host: &PanelHost) -> bool {
        let mut changed = false;
        while let Ok(snap) = self.snap_rx.try_recv() {
            self.rows = snap.rows;
            self.total_mem_gb = snap.total_mem_gb;
            self.refreshing = false;
            changed = true;
        }
        if !self.refreshing && self.last_refresh.elapsed() >= Duration::from_secs(3) {
            self.request_refresh(host);
        }
        changed
    }

    fn view(&self) -> PanelView {
        let toolbar = row(
            NodeStyle::default()
                .w_fill()
                .px(14.0)
                .py(8.0)
                .gap(8.0)
                .items_center()
                .bg("surface"),
            vec![
                PanelNode::Text {
                    text: "排序:".into(),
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
                PanelNode::Select {
                    id: "sort_by".into(),
                    selected: self.sort_by,
                    options: vec![
                        "内存 ↓".into(),
                        "CPU ↓".into(),
                        "名称 A-Z".into(),
                        "PID ↑".into(),
                    ],
                    small: true,
                    w: Some(104.0),
                },
                PanelNode::Button {
                    id: "refresh".into(),
                    label: if self.refreshing {
                        "刷新中…".into()
                    } else {
                        "立即刷新".into()
                    },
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
                PanelNode::Text {
                    text: format!(
                        "共 {} 个进程 · 内存总计 {:.1} GB",
                        self.rows.len(),
                        self.total_mem_gb
                    ),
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
        );

        let q = self.query.trim().to_lowercase();
        let mut filtered: Vec<&ProcRow> = self
            .rows
            .iter()
            .filter(|r| {
                if q.is_empty() {
                    return true;
                }
                r.name.to_lowercase().contains(&q)
                    || r.pid.to_string().contains(&q)
                    || r.exe_path.to_lowercase().contains(&q)
            })
            .collect();

        match self.sort_by {
            1 => filtered.sort_by(|a, b| b.cpu_percent.total_cmp(&a.cpu_percent)),
            2 => filtered.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
            3 => filtered.sort_by_key(|a| a.pid),
            _ => filtered.sort_by(|a, b| b.memory_mb.total_cmp(&a.memory_mb)),
        }

        let body = if filtered.is_empty() {
            col(
                NodeStyle::default().fill().p(32.0).items_center(),
                vec![PanelNode::Text {
                    text: if self.refreshing {
                        "正在后台读取系统进程列表…".into()
                    } else {
                        "未找到匹配的运行中进程".into()
                    },
                    sm: false,
                    semibold: false,
                    medium: false,
                    muted: true,
                    mono: false,
                    truncate: false,
                    color: None,
                    align: None,
                    w: None,
                    w_fill: false,
                }],
            )
        } else {
            let items = filtered
                .into_iter()
                .enumerate()
                .map(|(i, r)| {
                    let bg = if i % 2 == 1 { "zebra" } else { "background" };
                    let mem_color = if r.memory_mb >= 300.0 {
                        Some("danger".into())
                    } else if r.memory_mb >= 100.0 {
                        Some("warning".into())
                    } else {
                        None
                    };
                    let mut name_col = vec![PanelNode::Text {
                        text: r.name.clone(),
                        sm: false,
                        semibold: false,
                        medium: true,
                        muted: false,
                        mono: false,
                        truncate: true,
                        color: None,
                        align: None,
                        w: None,
                        w_fill: false,
                    }];
                    if !r.exe_path.is_empty() {
                        name_col.push(PanelNode::Text {
                            text: r.exe_path.clone(),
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
                        });
                    }
                    let payload = format!("{}|{}", r.pid, r.name);
                    let mut row_children = vec![
                        PanelNode::Text {
                            text: r.pid.to_string(),
                            sm: true,
                            semibold: false,
                            medium: false,
                            muted: true,
                            mono: false,
                            truncate: false,
                            color: None,
                            align: None,
                            w: Some(58.0),
                            w_fill: false,
                        },
                        col(NodeStyle::default().w_fill().gap(1.0), name_col),
                        PanelNode::Text {
                            text: format!("{:.1} MB", r.memory_mb),
                            sm: true,
                            semibold: false,
                            medium: true,
                            muted: false,
                            mono: false,
                            truncate: false,
                            color: mem_color,
                            align: Some(AlignMode::End),
                            w: Some(80.0),
                            w_fill: false,
                        },
                        PanelNode::Text {
                            text: format!("{:.1}%", r.cpu_percent),
                            sm: true,
                            semibold: false,
                            medium: false,
                            muted: true,
                            mono: false,
                            truncate: false,
                            color: None,
                            align: Some(AlignMode::End),
                            w: Some(50.0),
                            w_fill: false,
                        },
                    ];
                    if !r.exe_path.is_empty() {
                        row_children.push(PanelNode::Button {
                            id: "reveal".into(),
                            label: "定位".into(),
                            value: Some(r.exe_path.clone()),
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
                    row_children.push(PanelNode::Button {
                        id: "kill".into(),
                        label: "结束".into(),
                        value: Some(payload.clone()),
                        variant: ButtonVariant::Danger,
                        small: true,
                        w: None,
                        h: None,
                        w_fill: false,
                        bg: None,
                        hover_bg: None,
                        text_color: None,
                        disabled: false,
                    });
                    row_children.push(PanelNode::Button {
                        id: "kill_tree".into(),
                        label: "结束树".into(),
                        value: Some(payload),
                        variant: ButtonVariant::Outline,
                        small: true,
                        w: None,
                        h: None,
                        w_fill: false,
                        bg: None,
                        hover_bg: None,
                        text_color: None,
                        disabled: false,
                    });
                    row(
                        NodeStyle::default()
                            .fill()
                            .px(14.0)
                            .gap(8.0)
                            .items_center()
                            .bg(bg),
                        row_children,
                    )
                })
                .collect();

            PanelNode::List {
                row_height: 44.0,
                fill: true,
                items,
            }
        };

        PanelView {
            uses_sub_input: true,
            sub_input_placeholder: "输入进程名、PID 或路径过滤（例如: node / chrome / 1234）..."
                .into(),
            preferred_height: Some(580.0),
            capture_keys: Vec::new(),
            root: col(NodeStyle::default().fill(), vec![toolbar, sep(), body]),
        }
    }
}

fn main() {
    run_panel_plugin(KillProcessPlugin::new());
}
