use rtools_plugin_sdk::export_wasm_panel_plugin;
use rtools_plugin_sdk::panel::{
    BadgeVariant, ButtonVariant, NodeStyle, PanelNode, PanelView, btn, clickable_row, col, row,
    sep, spacer,
};
use rtools_plugin_sdk::wasm::{WasmPanelApp, WasmPanelHost, host_random_u64};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Tab {
    #[default]
    Uuid,
    Base64,
    Url,
}

struct WasmDemoApp {
    tab: Tab,
    input_text: String,
    input_rev: u64,
    decode_mode: bool,
    uuids: Vec<(String, String, String)>,
}

impl Default for WasmDemoApp {
    fn default() -> Self {
        Self {
            tab: Tab::Uuid,
            input_text: String::new(),
            input_rev: 0,
            decode_mode: false,
            uuids: Vec::new(),
        }
    }
}

impl WasmDemoApp {
    fn regenerate_uuids(&mut self) {
        let u1 = gen_uuid_v4();
        let simple = u1.replace('-', "");
        let upper = u1.to_uppercase();
        let short = gen_short_id(16);
        self.uuids = vec![
            ("UUID v4".into(), "标准 RFC 4122 随机 UUID".into(), u1),
            ("Simple".into(), "32 位无横杠格式".into(), simple),
            ("UPPER".into(), "全大写标准格式".into(), upper),
            ("Short ID".into(), "16 位字母+数字短 ID".into(), short),
        ];
    }

    fn compute_codec_output(&self) -> Result<String, String> {
        match (self.tab, self.decode_mode) {
            (Tab::Base64, false) => Ok(base64_encode(self.input_text.as_bytes())),
            (Tab::Base64, true) => base64_decode(self.input_text.trim())
                .and_then(|bytes| String::from_utf8(bytes).map_err(|_| "解码结果不是有效 UTF-8".into())),
            (Tab::Url, false) => Ok(url_encode(&self.input_text)),
            (Tab::Url, true) => url_decode(&self.input_text),
            (Tab::Uuid, _) => Ok(String::new()),
        }
    }
}

impl WasmPanelApp for WasmDemoApp {
    fn on_enter(&mut self, query: &str, _dark_mode: bool, _host: &mut WasmPanelHost) {
        self.regenerate_uuids();
        let q = query.trim();
        if !q.is_empty() {
            self.input_text = q.to_string();
            self.input_rev += 1;
        }
    }

    fn on_query_change(&mut self, query: &str, _host: &mut WasmPanelHost) {
        if self.tab != Tab::Uuid {
            self.input_text = query.to_string();
            self.input_rev += 1;
        }
    }

    fn on_input_change(&mut self, id: &str, value: &str, _host: &mut WasmPanelHost) -> bool {
        if id == "codec_input" {
            self.input_text = value.to_string();
            return true;
        }
        false
    }

    fn on_action(&mut self, id: &str, value: Option<&str>, host: &mut WasmPanelHost) {
        match id {
            "tab_uuid" => self.tab = Tab::Uuid,
            "tab_base64" => self.tab = Tab::Base64,
            "tab_url" => self.tab = Tab::Url,
            "regen" => {
                self.regenerate_uuids();
                host.toast("已重新生成随机 UUID");
            }
            "mode_encode" => self.decode_mode = false,
            "mode_decode" => self.decode_mode = true,
            "clear" => {
                self.input_text.clear();
                self.input_rev += 1;
            }
            "swap" => {
                if let Ok(out) = self.compute_codec_output() {
                    self.input_text = out;
                    self.input_rev += 1;
                    self.decode_mode = !self.decode_mode;
                }
            }
            "copy" => {
                if let Some(val) = value {
                    host.copy_text(val);
                    host.toast("已复制到剪贴板");
                }
            }
            "copy_output" => match self.compute_codec_output() {
                Ok(out) if !out.is_empty() => {
                    host.copy_text(out);
                    host.toast("已复制转换结果");
                }
                Ok(_) => host.toast("输出为空"),
                Err(e) => host.toast(e),
            },
            _ => {}
        }
    }

    fn view(&self) -> PanelView {
        let mut header_children = vec![
            tab_btn("tab_uuid", "UUID 生成", self.tab == Tab::Uuid),
            tab_btn("tab_base64", "Base64", self.tab == Tab::Base64),
            tab_btn("tab_url", "URL 编解码", self.tab == Tab::Url),
            spacer(),
            PanelNode::Badge {
                text: "WASM 零权限沙箱".into(),
                variant: BadgeVariant::Success,
                close_action: None,
            },
        ];
        if self.tab == Tab::Uuid {
            let mut regen = btn("regen", "重新生成");
            if let PanelNode::Button { variant, .. } = &mut regen {
                *variant = ButtonVariant::Primary;
            }
            header_children.push(regen);
        }

        let body = match self.tab {
            Tab::Uuid => {
                let mut rows = Vec::new();
                for (badge, desc, val) in &self.uuids {
                    let mut copy_btn = btn("copy", "复制");
                    if let PanelNode::Button { value, .. } = &mut copy_btn {
                        *value = Some(val.clone());
                    }
                    rows.push(clickable_row(
                        NodeStyle::default()
                            .w_fill()
                            .px(14.0)
                            .py(11.0)
                            .gap(12.0)
                            .items_center()
                            .bg("surface")
                            .hover_bg("muted")
                            .rounded("lg"),
                        "copy",
                        Some(val.clone()),
                        vec![
                            PanelNode::Badge {
                                text: badge.clone(),
                                variant: BadgeVariant::Primary,
                                close_action: None,
                            },
                            col(
                                NodeStyle::default().w_fill().gap(2.0),
                                vec![
                                    PanelNode::Text {
                                        text: val.clone(),
                                        sm: false,
                                        semibold: true,
                                        medium: false,
                                        muted: false,
                                        mono: true,
                                        truncate: true,
                                        color: None,
                                        align: None,
                                        w: None,
                                        w_fill: true,
                                    },
                                    PanelNode::Text {
                                        text: desc.clone(),
                                        sm: true,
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
                                ],
                            ),
                            copy_btn,
                        ],
                    ));
                }
                col(NodeStyle::default().fill().p(12.0).gap(8.0), rows)
            }
            Tab::Base64 | Tab::Url => {
                let output = self.compute_codec_output();
                let (out_text, is_err) = match output {
                    Ok(s) => (s, false),
                    Err(e) => (format!("错误: {e}"), true),
                };
                let stats = format!(
                    "输入 {} 字符 / {} 字节 → 输出 {} 字节",
                    self.input_text.chars().count(),
                    self.input_text.len(),
                    out_text.len()
                );

                let mut copy_out_btn = btn("copy_output", "复制结果");
                if let PanelNode::Button { variant, .. } = &mut copy_out_btn {
                    *variant = ButtonVariant::Primary;
                }

                col(
                    NodeStyle::default().fill().p(12.0).gap(8.0),
                    vec![
                        row(
                            NodeStyle::default().w_fill().gap(6.0).items_center(),
                            vec![
                                tab_btn("mode_encode", "编码 Encode", !self.decode_mode),
                                tab_btn("mode_decode", "解码 Decode", self.decode_mode),
                                btn("swap", "⇅ 互换"),
                                btn("clear", "清空"),
                                spacer(),
                                copy_out_btn,
                            ],
                        ),
                        PanelNode::TextArea {
                            id: "codec_input".into(),
                            value: self.input_text.clone(),
                            rev: self.input_rev,
                            placeholder: "在此输入要编码或解码的文本…".into(),
                            mono: true,
                            read_only: false,
                            w_fill: true,
                            h_fill: true,
                        },
                        PanelNode::Text {
                            text: stats,
                            sm: true,
                            semibold: false,
                            medium: false,
                            muted: !is_err,
                            mono: false,
                            truncate: true,
                            color: if is_err { Some("#ef4444".into()) } else { None },
                            align: None,
                            w: None,
                            w_fill: true,
                        },
                        PanelNode::TextArea {
                            id: "codec_output".into(),
                            value: out_text,
                            rev: self.input_rev.wrapping_add(1),
                            placeholder: "转换结果将显示在这里…".into(),
                            mono: true,
                            read_only: true,
                            w_fill: true,
                            h_fill: true,
                        },
                    ],
                )
            }
        };

        PanelView {
            uses_sub_input: false,
            sub_input_placeholder: String::new(),
            preferred_height: Some(460.0),
            capture_keys: Vec::new(),
            refresh_ms: None,
            root: col(
                NodeStyle::default().fill(),
                vec![
                    row(
                        NodeStyle::default()
                            .w_fill()
                            .px(12.0)
                            .py(8.0)
                            .gap(6.0)
                            .items_center()
                            .bg("surface"),
                        header_children,
                    ),
                    sep(),
                    body,
                ],
            ),
        }
    }
}

fn tab_btn(id: &str, label: &str, active: bool) -> PanelNode {
    let mut b = btn(id, label);
    if let PanelNode::Button { variant, .. } = &mut b {
        *variant = if active {
            ButtonVariant::Primary
        } else {
            ButtonVariant::Ghost
        };
    }
    b
}

fn gen_uuid_v4() -> String {
    let mut b = [0u8; 16];
    b[0..8].copy_from_slice(&host_random_u64().to_le_bytes());
    b[8..16].copy_from_slice(&host_random_u64().to_le_bytes());
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9], b[10], b[11], b[12], b[13],
        b[14], b[15]
    )
}

fn gen_short_id(len: usize) -> String {
    const ALPHABET: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let mut out = String::with_capacity(len);
    for _ in 0..len {
        let idx = (host_random_u64() as usize) % ALPHABET.len();
        out.push(ALPHABET[idx] as char);
    }
    out
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    let cleaned: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if cleaned.is_empty() {
        return Ok(Vec::new());
    }
    if cleaned.len() % 4 != 0 {
        return Err("Base64 长度必须是 4 的倍数".into());
    }
    let val = |c: u8| -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some((c - b'A') as u32),
            b'a'..=b'z' => Some((c - b'a' + 26) as u32),
            b'0'..=b'9' => Some((c - b'0' + 52) as u32),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity(cleaned.len() / 4 * 3);
    for chunk in cleaned.chunks_exact(4) {
        let c0 = val(chunk[0]).ok_or_else(|| "包含非法 Base64 字符".to_string())?;
        let c1 = val(chunk[1]).ok_or_else(|| "包含非法 Base64 字符".to_string())?;
        let pad2 = chunk[2] == b'=';
        let pad3 = chunk[3] == b'=';
        let c2 = if pad2 {
            0
        } else {
            val(chunk[2]).ok_or_else(|| "包含非法 Base64 字符".to_string())?
        };
        let c3 = if pad3 {
            0
        } else {
            val(chunk[3]).ok_or_else(|| "包含非法 Base64 字符".to_string())?
        };
        let n = (c0 << 18) | (c1 << 12) | (c2 << 6) | c3;
        out.push(((n >> 16) & 0xff) as u8);
        if !pad2 {
            out.push(((n >> 8) & 0xff) as u8);
        }
        if !pad3 {
            out.push((n & 0xff) as u8);
        }
    }
    Ok(out)
}

fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn url_decode(input: &str) -> Result<String, String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' => {
                if i + 2 >= bytes.len() {
                    return Err("不完整的 URL 转义序列".into());
                }
                let hi = (bytes[i + 1] as char)
                    .to_digit(16)
                    .ok_or_else(|| "非法 URL 十六进制转义".to_string())?;
                let lo = (bytes[i + 2] as char)
                    .to_digit(16)
                    .ok_or_else(|| "非法 URL 十六进制转义".to_string())?;
                out.push(((hi << 4) | lo) as u8);
                i += 3;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).map_err(|_| "URL 解码结果不是有效 UTF-8".into())
}

export_wasm_panel_plugin!(WasmDemoApp);
