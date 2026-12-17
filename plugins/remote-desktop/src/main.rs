#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use rtools_plugin_sdk::db::PluginDb;
use rtools_plugin_sdk::panel::{
    ButtonVariant, NodeStyle, PanelApp, PanelHost, PanelNode, PanelView, col, row,
    run_panel_plugin, sep, spacer,
};
use rtools_plugin_sdk::win_util::CREATE_NO_WINDOW;
use serde::{Deserialize, Serialize};
use std::os::windows::process::CommandExt;
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RemoteHost {
    id: String,
    code: String,
    address: String,
    username: String,
    password: String,
    note: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct RemoteStore {
    hosts: Vec<RemoteHost>,
}

#[derive(Debug, Default, Clone)]
struct EditForm {
    editing_index: Option<usize>,
    code: String,
    address: String,
    username: String,
    password: String,
    note: String,
}

struct RemoteDesktopPlugin {
    store: RemoteStore,
    search: String,
    search_rev: u64,
    form_rev: u64,
    show_password: bool,
    dark_mode: bool,
    form_open: bool,
    form: EditForm,
}

impl RemoteDesktopPlugin {
    fn new() -> Self {
        let db = PluginDb::new("remote-desktop");
        let store: RemoteStore = db.load_or_migrate("hosts", "remote_desktop.json");
        Self {
            store,
            search: String::new(),
            search_rev: 1,
            form_rev: 1,
            show_password: false,
            dark_mode: true,
            form_open: false,
            form: EditForm::default(),
        }
    }

    fn save(&self) -> Result<(), String> {
        let db = PluginDb::new("remote-desktop");
        db.set_item("hosts", &self.store)
    }

    fn open_add(&mut self) {
        self.form = EditForm::default();
        self.form_rev += 1;
        self.form_open = true;
    }

    fn open_edit(&mut self, index: usize) {
        if let Some(h) = self.store.hosts.get(index) {
            self.form = EditForm {
                editing_index: Some(index),
                code: h.code.clone(),
                address: h.address.clone(),
                username: h.username.clone(),
                password: h.password.clone(),
                note: h.note.clone(),
            };
            self.form_rev += 1;
            self.form_open = true;
        }
    }

    fn submit_form(&mut self, host: &PanelHost) {
        let code = self.form.code.trim().to_string();
        let address = self.form.address.trim().to_string();
        if code.is_empty() || address.is_empty() {
            host.toast("请填写「编号」和「地址/设备代码」");
            return;
        }

        let item = RemoteHost {
            id: format!(
                "rdp_{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0)
            ),
            code,
            address,
            username: self.form.username.trim().to_string(),
            password: self.form.password.clone(),
            note: self.form.note.trim().to_string(),
        };

        if let Some(idx) = self.form.editing_index
            && idx < self.store.hosts.len()
        {
            self.store.hosts[idx] = item;
        } else {
            self.store.hosts.push(item);
        }

        match self.save() {
            Ok(()) => {
                self.form_open = false;
                host.toast("已保存远程桌面配置");
            }
            Err(e) => host.toast(format!("保存失败: {e}")),
        }
    }

    fn connect_host(&self, entry: &RemoteHost, host: &PanelHost) {
        let addr = entry.address.trim();
        if addr.is_empty() {
            host.toast("地址为空，无法连接");
            return;
        }

        let host_only = addr.split(':').next().unwrap_or(addr);
        if !entry.username.trim().is_empty() {
            let mut cmd = Command::new("cmdkey.exe");
            cmd.arg(format!("/generic:TERMSRV/{host_only}"))
                .arg(format!("/user:{}", entry.username.trim()));
            if !entry.password.is_empty() {
                cmd.arg(format!("/pass:{}", entry.password));
            }
            let _ = cmd.creation_flags(CREATE_NO_WINDOW).output();
        }

        match Command::new("mstsc.exe")
            .arg(format!("/v:{addr}"))
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
        {
            Ok(_) => {
                host.toast(format!("正在连接 {} ({addr})", entry.code));
                host.hide_window();
            }
            Err(e) => host.toast(format!("启动远程桌面失败: {e}")),
        }
    }
}

impl PanelApp for RemoteDesktopPlugin {
    fn on_enter(&mut self, query: &str, dark_mode: bool, _host: &PanelHost) {
        self.dark_mode = dark_mode;
        if !query.trim().is_empty() {
            self.search = query.trim().to_string();
            self.search_rev += 1;
        }
    }

    fn on_theme_change(&mut self, dark_mode: bool, _host: &PanelHost) {
        self.dark_mode = dark_mode;
    }

    fn on_input_change(&mut self, id: &str, value: &str, _host: &PanelHost) -> bool {
        match id {
            "search" => {
                self.search = value.to_string();
                true
            }
            "form_code" => {
                self.form.code = value.to_string();
                false
            }
            "form_address" => {
                self.form.address = value.to_string();
                false
            }
            "form_username" => {
                self.form.username = value.to_string();
                false
            }
            "form_password" => {
                self.form.password = value.to_string();
                false
            }
            "form_note" => {
                self.form.note = value.to_string();
                false
            }
            _ => false,
        }
    }

    fn on_action(&mut self, id: &str, value: Option<&str>, host: &PanelHost) {
        match id {
            "toggle_pw" => self.show_password = !self.show_password,
            "toggle_theme" => {
                self.dark_mode = !self.dark_mode;
                host.toggle_theme();
            }
            "open_add" => self.open_add(),
            "form_cancel" => self.form_open = false,
            "form_save" => self.submit_form(host),
            "connect" => {
                if let Some(idx) = value.and_then(|v| v.parse::<usize>().ok())
                    && let Some(entry) = self.store.hosts.get(idx).cloned()
                {
                    self.connect_host(&entry, host);
                }
            }
            "edit" => {
                if let Some(idx) = value.and_then(|v| v.parse::<usize>().ok()) {
                    self.open_edit(idx);
                }
            }
            "delete" => {
                if let Some(idx) = value.and_then(|v| v.parse::<usize>().ok())
                    && idx < self.store.hosts.len()
                {
                    let removed = self.store.hosts.remove(idx);
                    let _ = self.save();
                    host.toast(format!("已删除 {}", removed.code));
                }
            }
            _ => {}
        }
    }

    fn view(&self) -> PanelView {
        let header = row(
            NodeStyle::default()
                .w_fill()
                .px(14.0)
                .py(10.0)
                .gap(8.0)
                .items_center()
                .bg("surface"),
            vec![
                PanelNode::Text {
                    text: "编号".into(),
                    sm: false,
                    semibold: true,
                    medium: false,
                    muted: false,
                    mono: false,
                    truncate: false,
                    color: None,
                    align: None,
                    w: Some(120.0),
                    w_fill: false,
                },
                PanelNode::Text {
                    text: "地址/设备代码".into(),
                    sm: false,
                    semibold: true,
                    medium: false,
                    muted: false,
                    mono: false,
                    truncate: false,
                    color: None,
                    align: None,
                    w: Some(150.0),
                    w_fill: false,
                },
                PanelNode::Text {
                    text: "用户名".into(),
                    sm: false,
                    semibold: true,
                    medium: false,
                    muted: false,
                    mono: false,
                    truncate: false,
                    color: None,
                    align: None,
                    w: Some(115.0),
                    w_fill: false,
                },
                PanelNode::Button {
                    id: "toggle_pw".into(),
                    label: if self.show_password {
                        "👁 密码".into()
                    } else {
                        "⊘ 密码".into()
                    },
                    value: None,
                    variant: ButtonVariant::Outline,
                    small: true,
                    w: Some(78.0),
                    h: None,
                    w_fill: false,
                    bg: None,
                    hover_bg: None,
                    text_color: None,
                    disabled: false,
                },
                PanelNode::Text {
                    text: "备注".into(),
                    sm: false,
                    semibold: true,
                    medium: false,
                    muted: false,
                    mono: false,
                    truncate: false,
                    color: None,
                    align: None,
                    w: Some(88.0),
                    w_fill: false,
                },
                PanelNode::Button {
                    id: "toggle_theme".into(),
                    label: if self.dark_mode {
                        "🌙 暗".into()
                    } else {
                        "☀ 亮".into()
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
                PanelNode::Button {
                    id: "open_add".into(),
                    label: "+".into(),
                    value: None,
                    variant: ButtonVariant::Primary,
                    small: true,
                    w: Some(34.0),
                    h: None,
                    w_fill: false,
                    bg: None,
                    hover_bg: None,
                    text_color: None,
                    disabled: false,
                },
                PanelNode::TextInput {
                    id: "search".into(),
                    value: self.search.clone(),
                    rev: self.search_rev,
                    placeholder: "搜索".into(),
                    password: false,
                    revealable: false,
                    small: true,
                    w: Some(150.0),
                    w_fill: false,
                },
            ],
        );

        let mut root_children = vec![header, sep()];

        if self.form_open {
            let title = if self.form.editing_index.is_some() {
                "编辑远程连接"
            } else {
                "新增远程连接"
            };
            root_children.push(col(
                NodeStyle::default()
                    .w_fill()
                    .p(14.0)
                    .gap(10.0)
                    .bg("muted"),
                vec![
                    row(
                        NodeStyle::default().w_fill().items_center(),
                        vec![
                            PanelNode::Text {
                                text: title.into(),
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
                            spacer(),
                            PanelNode::Button {
                                id: "form_cancel".into(),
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
                            PanelNode::Button {
                                id: "form_save".into(),
                                label: "保存".into(),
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
                    ),
                    row(
                        NodeStyle::default().w_fill().gap(8.0),
                        vec![
                            PanelNode::TextInput {
                                id: "form_code".into(),
                                value: self.form.code.clone(),
                                rev: self.form_rev,
                                placeholder: "编号 / 名称 (如: 生产服务器)".into(),
                                password: false,
                                revealable: false,
                                small: false,
                                w: None,
                                w_fill: true,
                            },
                            PanelNode::TextInput {
                                id: "form_address".into(),
                                value: self.form.address.clone(),
                                rev: self.form_rev,
                                placeholder: "地址/端口 (如: 192.168.1.10:3389)".into(),
                                password: false,
                                revealable: false,
                                small: false,
                                w: None,
                                w_fill: true,
                            },
                        ],
                    ),
                    row(
                        NodeStyle::default().w_fill().gap(8.0),
                        vec![
                            PanelNode::TextInput {
                                id: "form_username".into(),
                                value: self.form.username.clone(),
                                rev: self.form_rev,
                                placeholder: "用户名 (如: Administrator)".into(),
                                password: false,
                                revealable: false,
                                small: false,
                                w: None,
                                w_fill: true,
                            },
                            PanelNode::TextInput {
                                id: "form_password".into(),
                                value: self.form.password.clone(),
                                rev: self.form_rev,
                                placeholder: "密码".into(),
                                password: true,
                                revealable: true,
                                small: false,
                                w: None,
                                w_fill: true,
                            },
                            PanelNode::TextInput {
                                id: "form_note".into(),
                                value: self.form.note.clone(),
                                rev: self.form_rev,
                                placeholder: "备注".into(),
                                password: false,
                                revealable: false,
                                small: false,
                                w: None,
                                w_fill: true,
                            },
                        ],
                    ),
                ],
            ));
            root_children.push(sep());
        }

        let q = self.search.trim().to_lowercase();
        let filtered: Vec<(usize, &RemoteHost)> = self
            .store
            .hosts
            .iter()
            .enumerate()
            .filter(|(_, h)| {
                if q.is_empty() {
                    return true;
                }
                h.code.to_lowercase().contains(&q)
                    || h.address.to_lowercase().contains(&q)
                    || h.username.to_lowercase().contains(&q)
                    || h.note.to_lowercase().contains(&q)
            })
            .collect();

        if filtered.is_empty() {
            let mut empty_children = vec![
                PanelNode::Text {
                    text: if self.store.hosts.is_empty() {
                        "还没有远程桌面记录".into()
                    } else {
                        "未找到匹配的服务器".into()
                    },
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
                    text: "点击右上角「+」添加服务器地址、用户名和密码，支持一键免密连接 mstsc"
                        .into(),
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
            ];
            if self.store.hosts.is_empty() {
                empty_children.push(PanelNode::Button {
                    id: "open_add".into(),
                    label: "+ 添加第一台服务器".into(),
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
                });
            }
            root_children.push(col(
                NodeStyle::default().fill().p(32.0).gap(10.0).items_center(),
                empty_children,
            ));
        } else {
            let show_pw = self.show_password;
            let items = filtered
                .into_iter()
                .enumerate()
                .map(|(row_i, (orig_idx, h))| {
                    let bg = if row_i % 2 == 1 { "zebra" } else { "background" };
                    let pw_display = if h.password.is_empty() {
                        "-".to_string()
                    } else if show_pw {
                        h.password.clone()
                    } else {
                        "*".to_string()
                    };
                    let idx_str = orig_idx.to_string();
                    row(
                        NodeStyle::default()
                            .fill()
                            .px(14.0)
                            .gap(8.0)
                            .items_center()
                            .bg(bg),
                        vec![
                            PanelNode::Text {
                                text: h.code.clone(),
                                sm: false,
                                semibold: true,
                                medium: false,
                                muted: false,
                                mono: false,
                                truncate: true,
                                color: Some("#2563eb".into()),
                                align: None,
                                w: Some(120.0),
                                w_fill: false,
                            },
                            PanelNode::Text {
                                text: h.address.clone(),
                                sm: false,
                                semibold: false,
                                medium: false,
                                muted: false,
                                mono: false,
                                truncate: true,
                                color: None,
                                align: None,
                                w: Some(150.0),
                                w_fill: false,
                            },
                            PanelNode::Text {
                                text: h.username.clone(),
                                sm: false,
                                semibold: false,
                                medium: false,
                                muted: false,
                                mono: false,
                                truncate: true,
                                color: None,
                                align: None,
                                w: Some(115.0),
                                w_fill: false,
                            },
                            PanelNode::Text {
                                text: pw_display,
                                sm: false,
                                semibold: false,
                                medium: false,
                                muted: true,
                                mono: false,
                                truncate: true,
                                color: None,
                                align: None,
                                w: Some(78.0),
                                w_fill: false,
                            },
                            PanelNode::Text {
                                text: h.note.clone(),
                                sm: false,
                                semibold: false,
                                medium: false,
                                muted: true,
                                mono: false,
                                truncate: true,
                                color: None,
                                align: None,
                                w: None,
                                w_fill: true,
                            },
                            PanelNode::Button {
                                id: "connect".into(),
                                label: "连接".into(),
                                value: Some(idx_str.clone()),
                                variant: ButtonVariant::Custom,
                                small: true,
                                w: Some(52.0),
                                h: Some(26.0),
                                w_fill: false,
                                bg: Some("#52c41a".into()),
                                hover_bg: Some("#73d13d".into()),
                                text_color: Some("#ffffff".into()),
                                disabled: false,
                            },
                            PanelNode::Button {
                                id: "edit".into(),
                                label: "编辑".into(),
                                value: Some(idx_str.clone()),
                                variant: ButtonVariant::Custom,
                                small: true,
                                w: Some(52.0),
                                h: Some(26.0),
                                w_fill: false,
                                bg: Some("#faad14".into()),
                                hover_bg: Some("#ffc53d".into()),
                                text_color: Some("#ffffff".into()),
                                disabled: false,
                            },
                            PanelNode::Button {
                                id: "delete".into(),
                                label: "删除".into(),
                                value: Some(idx_str),
                                variant: ButtonVariant::Custom,
                                small: true,
                                w: Some(52.0),
                                h: Some(26.0),
                                w_fill: false,
                                bg: Some("#ff4d4f".into()),
                                hover_bg: Some("#ff7875".into()),
                                text_color: Some("#ffffff".into()),
                                disabled: false,
                            },
                        ],
                    )
                })
                .collect();

            root_children.push(PanelNode::List {
                row_height: 46.0,
                fill: true,
                items,
            });
        }

        PanelView {
            uses_sub_input: false,
            sub_input_placeholder: String::new(),
            preferred_height: Some(580.0),
            capture_keys: Vec::new(),
            root: col(NodeStyle::default().fill(), root_children),
        }
    }
}

fn main() {
    run_panel_plugin(RemoteDesktopPlugin::new());
}
