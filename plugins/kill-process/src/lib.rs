use rtools_plugin_sdk::export_wasm_panel_plugin;
use rtools_plugin_sdk::panel::{
    AlignMode, BadgeVariant, ButtonVariant, NodeStyle, PanelNode, PanelView, col, row, sep, spacer,
};
use rtools_plugin_sdk::wasm::{
    ProcessInfo, WasmPanelApp, WasmPanelHost, host_exec, host_list_processes,
};

#[derive(Default)]
struct KillProcessPlugin {
    rows: Vec<ProcessInfo>,
    query: String,
    sort_by: usize,
    total_mem_gb: f64,
}

impl KillProcessPlugin {
    fn refresh_now(&mut self) {
        if let Some(snap) = host_list_processes() {
            self.rows = snap.rows;
            self.total_mem_gb = snap.total_mem_gb;
        }
    }

    fn kill_pid(&mut self, pid: u32, tree: bool, name: &str, host: &mut WasmPanelHost) {
        let pid_str = pid.to_string();
        let mut args = vec!["/F"];
        if tree {
            args.push("/T");
        }
        args.extend(["/PID", &pid_str]);

        let ok = host_exec("taskkill.exe", &args, false).is_ok_and(|r| r.ok);
        if ok {
            host.toast(format!(
                "已{}结束进程 {name} (PID {pid})",
                if tree { "强制(含子进程)" } else { "" }
            ));
            self.refresh_now();
        } else {
            host.toast(format!(
                "结束进程 {name} (PID {pid}) 失败（可能需要管理员权限）"
            ));
        }
    }
}

impl WasmPanelApp for KillProcessPlugin {
    fn on_enter(&mut self, query: &str, _dark_mode: bool, _host: &mut WasmPanelHost) {
        self.query = query.trim().to_string();
        self.refresh_now();
    }

    fn on_query_change(&mut self, query: &str, _host: &mut WasmPanelHost) {
        self.query = query.to_string();
    }

    fn on_input_change(&mut self, id: &str, value: &str, _host: &mut WasmPanelHost) -> bool {
        if id == "sort_by"
            && let Ok(v) = value.parse::<usize>()
        {
            self.sort_by = v;
            return true;
        }
        false
    }

    fn on_action(&mut self, id: &str, value: Option<&str>, host: &mut WasmPanelHost) {
        match id {
            "refresh" => self.refresh_now(),
            "reveal" => {
                if let Some(path) = value {
                    host.reveal_path(path);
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

    fn on_tick(&mut self, _host: &mut WasmPanelHost) -> bool {
        self.refresh_now();
        true
    }

    fn view(&self) -> PanelView {
        let q = self.query.trim().to_lowercase();
        let mut filtered: Vec<&ProcessInfo> = self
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

        let toolbar = row(
            NodeStyle::default()
                .w_fill()
                .px(16.0)
                .py(10.0)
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
                    w: Some(108.0),
                },
                PanelNode::Button {
                    id: "refresh".into(),
                    label: "刷新".into(),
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
                PanelNode::Badge {
                    text: format!("{} / {} 进程", filtered.len(), self.rows.len()),
                    variant: BadgeVariant::Default,
                    close_action: None,
                },
                PanelNode::Badge {
                    text: format!("内存 {:.1} GB", self.total_mem_gb),
                    variant: BadgeVariant::Primary,
                    close_action: None,
                },
            ],
        );

        let table_header = row(
            NodeStyle::default()
                .w_fill()
                .px(16.0)
                .py(6.0)
                .gap(8.0)
                .items_center()
                .bg("background"),
            vec![
                PanelNode::Text {
                    text: "PID".into(),
                    sm: true,
                    semibold: true,
                    medium: false,
                    muted: true,
                    mono: false,
                    truncate: false,
                    color: None,
                    align: None,
                    w: Some(58.0),
                    w_fill: false,
                },
                PanelNode::Text {
                    text: "进程名称与路径".into(),
                    sm: true,
                    semibold: true,
                    medium: false,
                    muted: true,
                    mono: false,
                    truncate: false,
                    color: None,
                    align: None,
                    w: None,
                    w_fill: true,
                },
                PanelNode::Text {
                    text: "内存".into(),
                    sm: true,
                    semibold: true,
                    medium: false,
                    muted: true,
                    mono: false,
                    truncate: false,
                    color: None,
                    align: Some(AlignMode::End),
                    w: Some(80.0),
                    w_fill: false,
                },
                PanelNode::Text {
                    text: "CPU".into(),
                    sm: true,
                    semibold: true,
                    medium: false,
                    muted: true,
                    mono: false,
                    truncate: false,
                    color: None,
                    align: Some(AlignMode::End),
                    w: Some(50.0),
                    w_fill: false,
                },
                PanelNode::Text {
                    text: "操作".into(),
                    sm: true,
                    semibold: true,
                    medium: false,
                    muted: true,
                    mono: false,
                    truncate: false,
                    color: None,
                    align: Some(AlignMode::End),
                    w: Some(150.0),
                    w_fill: false,
                },
            ],
        );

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
                    text: "未找到匹配的运行中进程".into(),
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
                .take(200)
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
                            .px(16.0)
                            .gap(8.0)
                            .items_center()
                            .bg(bg)
                            .hover_bg("hover_row"),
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
            refresh_ms: Some(3000),
            root: col(
                NodeStyle::default().fill(),
                vec![toolbar, sep(), table_header, sep(), body],
            ),
        }
    }
}

export_wasm_panel_plugin!(KillProcessPlugin);
