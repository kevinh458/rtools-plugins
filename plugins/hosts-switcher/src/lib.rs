use rtools_plugin_sdk::export_wasm_panel_plugin;
use rtools_plugin_sdk::panel::{
    BadgeVariant, ButtonVariant, NodeStyle, PanelNode, PanelView, col, row, sep, spacer, vsep,
};
use rtools_plugin_sdk::wasm::{
    WasmPanelApp, WasmPanelHost, host_db_load_or_default, host_db_save, host_exec,
    host_fs_read_text, host_fs_write_elevated,
};
use serde::{Deserialize, Serialize};

const SYSTEM_HOSTS_PATH: &str = r"C:\Windows\System32\drivers\etc\hosts";
const MARKER_START: &str = "# >>> cpui-tools managed hosts START >>>";
const MARKER_END: &str = "# <<< cpui-tools managed hosts END <<<";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct HostsProfile {
    name: String,
    enabled: bool,
    content: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct HostsStore {
    profiles: Vec<HostsProfile>,
}

impl Default for HostsStore {
    fn default() -> Self {
        Self {
            profiles: vec![
                HostsProfile {
                    name: "本地开发".to_string(),
                    enabled: false,
                    content: "# 本地开发环境映射\n127.0.0.1 local.dev\n".to_string(),
                },
                HostsProfile {
                    name: "测试环境".to_string(),
                    enabled: false,
                    content: "# 测试环境示例\n# 192.168.1.100 api.test.local\n".to_string(),
                },
            ],
        }
    }
}

struct HostsPlugin {
    store: HostsStore,
    selected: Option<usize>,
    system_hosts_cache: String,
    new_profile_name: String,
    new_name_rev: u64,
    content_rev: u64,
    sys_rev: u64,
    adding: bool,
    status_msg: String,
}

impl Default for HostsPlugin {
    fn default() -> Self {
        let store: HostsStore = host_db_load_or_default("profiles");
        let system_hosts_cache = read_system_hosts();
        Self {
            store,
            selected: None,
            system_hosts_cache,
            new_profile_name: String::new(),
            new_name_rev: 1,
            content_rev: 1,
            sys_rev: 1,
            adding: false,
            status_msg: format!("系统 Hosts: {SYSTEM_HOSTS_PATH}"),
        }
    }
}

impl HostsPlugin {
    fn save_profiles(&self) {
        let _ = host_db_save("profiles", &self.store);
    }

    fn reload_system_hosts(&mut self) {
        self.system_hosts_cache = read_system_hosts();
        self.sys_rev += 1;
    }

    fn apply_to_system(&mut self, host: &mut WasmPanelHost) {
        self.save_profiles();
        let current = read_system_hosts();
        let base = strip_managed_block(&current);

        let mut merged = String::new();
        merged.push_str(base.trim_end());
        merged.push_str("\r\n\r\n");
        merged.push_str(MARKER_START);
        merged.push_str("\r\n");

        let mut active_count = 0usize;
        for p in &self.store.profiles {
            if p.enabled {
                active_count += 1;
                merged.push_str(&format!("# --- Profile: {} ---\r\n", p.name));
                for line in p.content.lines() {
                    merged.push_str(line.trim_end_matches('\r'));
                    merged.push_str("\r\n");
                }
                merged.push_str("\r\n");
            }
        }
        merged.push_str(MARKER_END);
        merged.push_str("\r\n");

        // Runs on RTools' dedicated background WASM worker thread so UAC prompts never block UI.
        match host_fs_write_elevated(SYSTEM_HOSTS_PATH, &merged, true) {
            Ok(()) => {
                self.reload_system_hosts();
                self.status_msg =
                    format!("✓ 已应用 {active_count} 个启用的 Hosts 方案并刷新 DNS");
                host.toast(self.status_msg.clone());
            }
            Err(e) => {
                self.status_msg = format!("✗ 应用失败: {e}");
                host.toast(self.status_msg.clone());
            }
        }
    }
}

impl WasmPanelApp for HostsPlugin {
    fn on_enter(&mut self, _query: &str, _dark_mode: bool, _host: &mut WasmPanelHost) {
        self.reload_system_hosts();
    }

    fn on_input_change(&mut self, id: &str, value: &str, _host: &mut WasmPanelHost) -> bool {
        match id {
            "new_profile_name" => {
                self.new_profile_name = value.to_string();
                false
            }
            "profile_content" => {
                if let Some(idx) = self.selected
                    && idx < self.store.profiles.len()
                {
                    self.store.profiles[idx].content = value.to_string();
                }
                false
            }
            _ => false,
        }
    }

    fn on_action(&mut self, id: &str, value: Option<&str>, host: &mut WasmPanelHost) {
        match id {
            "flush_dns" => match host_exec("ipconfig.exe", &["/flushdns"], false) {
                Ok(r) if r.ok => host.toast("DNS 缓存已刷新"),
                Ok(r) => host.toast(format!("刷新 DNS 失败: {}", r.stderr)),
                Err(e) => host.toast(e),
            },
            "reload_sys" => {
                self.reload_system_hosts();
                host.toast("已刷新系统 Hosts");
            }
            "apply_sys" => {
                self.apply_to_system(host);
            }
            "select_sys" => {
                self.selected = None;
                self.reload_system_hosts();
            }
            "select_profile" => {
                if let Some(idx) = value.and_then(|v| v.parse::<usize>().ok())
                    && idx < self.store.profiles.len()
                {
                    self.selected = Some(idx);
                    self.content_rev += 1;
                }
            }
            "toggle_profile" => {
                if let Some(raw) = value
                    && let Some((idx_s, state_s)) = raw.split_once(':')
                    && let Ok(idx) = idx_s.parse::<usize>()
                    && idx < self.store.profiles.len()
                {
                    self.store.profiles[idx].enabled = state_s == "1";
                    self.apply_to_system(host);
                }
            }
            "delete_profile" => {
                if let Some(idx) = value.and_then(|v| v.parse::<usize>().ok())
                    && idx < self.store.profiles.len()
                {
                    let removed = self.store.profiles.remove(idx);
                    if self.selected == Some(idx) {
                        self.selected = None;
                    } else if let Some(s) = self.selected
                        && s > idx
                    {
                        self.selected = Some(s - 1);
                    }
                    self.content_rev += 1;
                    self.save_profiles();
                    host.toast(format!("已删除方案 {}", removed.name));
                }
            }
            "start_add" => {
                self.adding = true;
                self.new_profile_name.clear();
                self.new_name_rev += 1;
            }
            "cancel_add" => {
                self.adding = false;
            }
            "confirm_add" => {
                let name = self.new_profile_name.trim().to_string();
                if !name.is_empty() {
                    self.store.profiles.push(HostsProfile {
                        name,
                        enabled: false,
                        content: "# 127.0.0.1 example.local\n".to_string(),
                    });
                    self.selected = Some(self.store.profiles.len() - 1);
                    self.content_rev += 1;
                    self.new_profile_name.clear();
                    self.new_name_rev += 1;
                    self.adding = false;
                    self.save_profiles();
                }
            }
            "save_draft" => {
                self.save_profiles();
                host.toast("方案已保存（点击右上角「应用到系统 Hosts」生效）");
            }
            _ => {}
        }
    }

    fn view(&self) -> PanelView {
        let enabled_count = self.store.profiles.iter().filter(|p| p.enabled).count();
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
                    text: "Hosts 方案管理".into(),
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
                PanelNode::Badge {
                    text: format!("已启用 {enabled_count} 个"),
                    variant: if enabled_count > 0 {
                        BadgeVariant::Success
                    } else {
                        BadgeVariant::Default
                    },
                    close_action: None,
                },
                spacer(),
                PanelNode::Button {
                    id: "flush_dns".into(),
                    label: "刷新 DNS".into(),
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
                PanelNode::Button {
                    id: "reload_sys".into(),
                    label: "读取系统 Hosts".into(),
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
                PanelNode::Button {
                    id: "apply_sys".into(),
                    label: "应用到系统 Hosts".into(),
                    value: None,
                    variant: ButtonVariant::Primary,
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
        );

        let mut sidebar_children = vec![
            PanelNode::Button {
                id: "select_sys".into(),
                label: "系统 Hosts（只读）".into(),
                value: None,
                variant: if self.selected.is_none() {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Outline
                },
                small: true,
                w: None,
                h: None,
                w_fill: true,
                bg: None,
                hover_bg: None,
                text_color: None,
                disabled: false,
            },
            sep(),
        ];

        for (i, p) in self.store.profiles.iter().enumerate() {
            let is_sel = self.selected == Some(i);
            sidebar_children.push(row(
                NodeStyle::default().w_fill().gap(4.0).items_center(),
                vec![
                    PanelNode::Checkbox {
                        id: "toggle_profile".into(),
                        checked: p.enabled,
                        label: String::new(),
                        value: Some(i.to_string()),
                    },
                    PanelNode::Button {
                        id: "select_profile".into(),
                        label: p.name.clone(),
                        value: Some(i.to_string()),
                        variant: if is_sel {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Ghost
                        },
                        small: true,
                        w: None,
                        h: None,
                        w_fill: true,
                        bg: None,
                        hover_bg: None,
                        text_color: None,
                        disabled: false,
                    },
                    PanelNode::Button {
                        id: "delete_profile".into(),
                        label: "×".into(),
                        value: Some(i.to_string()),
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
            ));
        }

        sidebar_children.push(spacer());

        if self.adding {
            sidebar_children.push(PanelNode::TextInput {
                id: "new_profile_name".into(),
                value: self.new_profile_name.clone(),
                rev: self.new_name_rev,
                placeholder: "新方案名称".into(),
                password: false,
                revealable: false,
                small: true,
                w: None,
                w_fill: true,
            });
            sidebar_children.push(row(
                NodeStyle::default().w_fill().gap(4.0),
                vec![
                    PanelNode::Button {
                        id: "confirm_add".into(),
                        label: "添加".into(),
                        value: None,
                        variant: ButtonVariant::Primary,
                        small: true,
                        w: None,
                        h: None,
                        w_fill: true,
                        bg: None,
                        hover_bg: None,
                        text_color: None,
                        disabled: false,
                    },
                    PanelNode::Button {
                        id: "cancel_add".into(),
                        label: "取消".into(),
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
            ));
        } else {
            sidebar_children.push(PanelNode::Button {
                id: "start_add".into(),
                label: "+ 新建方案".into(),
                value: None,
                variant: ButtonVariant::Outline,
                small: true,
                w: None,
                h: None,
                w_fill: true,
                bg: None,
                hover_bg: None,
                text_color: None,
                disabled: false,
            });
        }

        let sidebar = col(
            NodeStyle::default()
                .w(210.0)
                .h_fill()
                .p(10.0)
                .gap(6.0)
                .bg("surface"),
            sidebar_children,
        );

        let editor_children = match self.selected {
            Some(idx) if idx < self.store.profiles.len() => {
                let p = &self.store.profiles[idx];
                vec![
                    row(
                        NodeStyle::default().w_fill().items_center().gap(8.0),
                        vec![
                            PanelNode::Text {
                                text: format!("编辑方案: {}", p.name),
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
                            PanelNode::Badge {
                                text: if p.enabled {
                                    "已启用".into()
                                } else {
                                    "未启用".into()
                                },
                                variant: if p.enabled {
                                    BadgeVariant::Success
                                } else {
                                    BadgeVariant::Default
                                },
                                close_action: None,
                            },
                            spacer(),
                            PanelNode::Button {
                                id: "save_draft".into(),
                                label: "保存草稿".into(),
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
                        ],
                    ),
                    PanelNode::TextArea {
                        id: "profile_content".into(),
                        value: p.content.clone(),
                        rev: self.content_rev,
                        placeholder: "每行一条，例如: 127.0.0.1 api.local".into(),
                        mono: true,
                        read_only: false,
                        w_fill: true,
                        h_fill: true,
                    },
                ]
            }
            _ => vec![
                PanelNode::Text {
                    text: format!("当前系统文件: {SYSTEM_HOSTS_PATH}"),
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
                PanelNode::TextArea {
                    id: "sys_hosts_ro".into(),
                    value: self.system_hosts_cache.clone(),
                    rev: self.sys_rev,
                    placeholder: String::new(),
                    mono: true,
                    read_only: true,
                    w_fill: true,
                    h_fill: true,
                },
            ],
        };

        let editor = col(NodeStyle::default().fill().p(14.0).gap(10.0), editor_children);

        let status_color = if self.status_msg.starts_with('✓') {
            Some("success".into())
        } else if self.status_msg.starts_with('✗') {
            Some("danger".into())
        } else {
            Some("muted_fg".into())
        };
        let footer = row(
            NodeStyle::default()
                .w_fill()
                .px(14.0)
                .py(6.0)
                .bg("surface"),
            vec![PanelNode::Text {
                text: self.status_msg.clone(),
                sm: true,
                semibold: false,
                medium: false,
                muted: false,
                mono: false,
                truncate: false,
                color: status_color,
                align: None,
                w: None,
                w_fill: false,
            }],
        );

        PanelView {
            uses_sub_input: false,
            sub_input_placeholder: String::new(),
            preferred_height: Some(580.0),
            capture_keys: Vec::new(),
            refresh_ms: None,
            root: col(
                NodeStyle::default().fill(),
                vec![
                    toolbar,
                    sep(),
                    row(NodeStyle::default().fill(), vec![sidebar, vsep(), editor]),
                    sep(),
                    footer,
                ],
            ),
        }
    }
}

fn read_system_hosts() -> String {
    host_fs_read_text(SYSTEM_HOSTS_PATH)
        .unwrap_or_else(|e| format!("# 无法读取系统 Hosts: {e}"))
}

fn strip_managed_block(content: &str) -> String {
    if let (Some(start), Some(end)) = (content.find(MARKER_START), content.find(MARKER_END))
        && start < end
    {
        let after = end + MARKER_END.len();
        let mut res = String::new();
        res.push_str(content[..start].trim_end());
        if after < content.len() {
            let tail = content[after..].trim_start();
            if !tail.is_empty() {
                res.push_str("\r\n");
                res.push_str(tail);
            }
        }
        return res;
    }
    content.to_string()
}

export_wasm_panel_plugin!(HostsPlugin);
