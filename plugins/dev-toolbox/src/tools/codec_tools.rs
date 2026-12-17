use crate::tools::Tool;
use crate::ui::*;
use crate::util::*;
use rtools_plugin_sdk::panel::PanelNode;
use rtools_plugin_sdk::wasm::WasmPanelHost;

// ---------------------------------------------------------------------------
// Base64
// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct Base64State {
    input: String,
    rev: u64,
    decode: bool,
    url_safe: bool,
}

impl Base64State {
    fn compute(&self) -> Result<String, String> {
        if self.decode {
            let bytes = b64_decode(&self.input)?;
            Ok(String::from_utf8_lossy(&bytes).into_owned())
        } else {
            Ok(b64_encode(self.input.as_bytes(), self.url_safe))
        }
    }
}

impl Tool for Base64State {
    fn set_main_input(&mut self, text: &str) -> bool {
        self.input = text.to_string();
        self.rev += 1;
        true
    }

    fn on_action(&mut self, id: &str, value: Option<&str>, host: &mut WasmPanelHost) {
        match id {
            "b64_enc" => self.decode = false,
            "b64_dec" => self.decode = true,
            "b64_url" => self.url_safe = value == Some("1"),
            "b64_swap" => {
                if let Ok(out) = self.compute() {
                    self.input = out;
                    self.decode = !self.decode;
                    self.rev += 1;
                }
            }
            "copy_output" => match self.compute() {
                Ok(out) if !out.is_empty() => {
                    host.copy_text(out);
                    host.toast("已复制转换结果");
                }
                Ok(_) => host.toast("结果为空"),
                Err(e) => host.toast(e),
            },
            _ => {}
        }
    }

    fn on_input_change(&mut self, id: &str, value: &str, _host: &mut WasmPanelHost) -> bool {
        if id == "b64_input" {
            self.input = value.to_string();
            return true;
        }
        false
    }

    fn view(&self) -> PanelNode {
        let result = self.compute();
        let (out, err) = match &result {
            Ok(s) => (s.clone(), None),
            Err(e) => (String::new(), Some(e.clone())),
        };
        let status = if let Some(e) = &err {
            error_line(format!("错误: {e}"))
        } else {
            muted(format!(
                "输入 {} 字节 → 输出 {} 字节{}",
                self.input.len(),
                out.len(),
                if self.url_safe { " · URL 安全" } else { "" }
            ))
        };
        col_fill(
            8.0,
            vec![
                flow(vec![
                    tab_btn("b64_enc", "编码 Encode", !self.decode),
                    tab_btn("b64_dec", "解码 Decode", self.decode),
                    checkbox("b64_url", self.url_safe, "URL 安全"),
                    spacer(),
                    btn("b64_swap", "⇅ 互换"),
                    copy_output_btn(),
                ]),
                area(
                    "b64_input",
                    &self.input,
                    self.rev,
                    "在此输入要编码或解码的文本…",
                ),
                status,
                output_area("b64_output", out, "转换结果…"),
            ],
        )
    }
}

// ---------------------------------------------------------------------------
// URL 编解码
// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct UrlState {
    input: String,
    rev: u64,
    decode: bool,
}

impl UrlState {
    fn compute(&self) -> Result<String, String> {
        if self.decode {
            url_decode(&self.input)
        } else {
            Ok(url_encode(&self.input))
        }
    }
}

impl Tool for UrlState {
    fn set_main_input(&mut self, text: &str) -> bool {
        self.input = text.to_string();
        self.rev += 1;
        true
    }

    fn on_action(&mut self, id: &str, value: Option<&str>, host: &mut WasmPanelHost) {
        match id {
            "url_enc" => self.decode = false,
            "url_dec" => self.decode = true,
            "url_swap" => {
                let _ = value;
                if let Ok(out) = self.compute() {
                    self.input = out;
                    self.decode = !self.decode;
                    self.rev += 1;
                }
            }
            "copy_output" => match self.compute() {
                Ok(out) if !out.is_empty() => {
                    host.copy_text(out);
                    host.toast("已复制转换结果");
                }
                Ok(_) => host.toast("结果为空"),
                Err(e) => host.toast(e),
            },
            _ => {}
        }
    }

    fn on_input_change(&mut self, id: &str, value: &str, _host: &mut WasmPanelHost) -> bool {
        if id == "url_input" {
            self.input = value.to_string();
            return true;
        }
        false
    }

    fn view(&self) -> PanelNode {
        let result = self.compute();
        let (out, status) = match &result {
            Ok(s) => (
                s.clone(),
                muted(format!("输入 {} 字符 → 输出 {} 字符", self.input.chars().count(), s.chars().count())),
            ),
            Err(e) => (String::new(), error_line(format!("错误: {e}"))),
        };
        col_fill(
            8.0,
            vec![
                flow(vec![
                    tab_btn("url_enc", "编码 Encode", !self.decode),
                    tab_btn("url_dec", "解码 Decode", self.decode),
                    spacer(),
                    btn("url_swap", "⇅ 互换"),
                    copy_output_btn(),
                ]),
                area("url_input", &self.input, self.rev, "输入 URL 或参数文本…"),
                status,
                output_area("url_output", out, "转换结果…"),
            ],
        )
    }
}

// ---------------------------------------------------------------------------
// Hex 转换
// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct HexState {
    input: String,
    rev: u64,
    mode: usize,
}

impl HexState {
    fn compute(&self) -> Result<String, String> {
        match self.mode {
            0 => {
                let bytes = hex_decode(&self.input)?;
                Ok(String::from_utf8_lossy(&bytes).into_owned())
            }
            1 => Ok(hex_encode(self.input.as_bytes(), false)),
            2 => {
                let bytes = hex_decode(&self.input)?;
                Ok(b64_encode(&bytes, false))
            }
            3 => {
                let bytes = b64_decode(&self.input)?;
                Ok(hex_encode(&bytes, false))
            }
            _ => Ok(String::new()),
        }
    }
}

impl Tool for HexState {
    fn set_main_input(&mut self, text: &str) -> bool {
        self.input = text.to_string();
        self.rev += 1;
        true
    }

    fn on_action(&mut self, id: &str, value: Option<&str>, host: &mut WasmPanelHost) {
        match id {
            "hex_m1" => self.mode = 0,
            "hex_m2" => self.mode = 1,
            "hex_m3" => self.mode = 2,
            "hex_m4" => self.mode = 3,
            "hex_swap" => {
                let _ = value;
                if let Ok(out) = self.compute() {
                    self.input = out;
                    self.mode = match self.mode {
                        0 => 1,
                        1 => 0,
                        2 => 3,
                        _ => 2,
                    };
                    self.rev += 1;
                }
            }
            "copy_output" => match self.compute() {
                Ok(out) if !out.is_empty() => {
                    host.copy_text(out);
                    host.toast("已复制转换结果");
                }
                Ok(_) => host.toast("结果为空"),
                Err(e) => host.toast(e),
            },
            _ => {}
        }
    }

    fn on_input_change(&mut self, id: &str, value: &str, _host: &mut WasmPanelHost) -> bool {
        if id == "hex_input" {
            self.input = value.to_string();
            return true;
        }
        false
    }

    fn view(&self) -> PanelNode {
        let result = self.compute();
        let (out, status) = match &result {
            Ok(s) => (
                s.clone(),
                muted(format!("{} 字符 → {} 字符", self.input.chars().count(), s.chars().count())),
            ),
            Err(e) => (String::new(), error_line(format!("错误: {e}"))),
        };
        col_fill(
            8.0,
            vec![
                flow(vec![
                    tab_btn("hex_m1", "Hex → 字符串", self.mode == 0),
                    tab_btn("hex_m2", "字符串 → Hex", self.mode == 1),
                    tab_btn("hex_m3", "Hex → Base64", self.mode == 2),
                    tab_btn("hex_m4", "Base64 → Hex", self.mode == 3),
                    spacer(),
                    btn("hex_swap", "⇅ 互换"),
                    copy_output_btn(),
                ]),
                area(
                    "hex_input",
                    &self.input,
                    self.rev,
                    match self.mode {
                        0 => "输入十六进制，如 48 65 6c 6c 6f 或 48656c6c6f",
                        1 => "输入普通文本…",
                        2 => "输入十六进制…",
                        _ => "输入 Base64…",
                    },
                ),
                status,
                output_area("hex_output", out, "转换结果…"),
            ],
        )
    }
}

// ---------------------------------------------------------------------------
// ASCII 编码
// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct AsciiState {
    input: String,
    rev: u64,
    decode: bool,
    fmt: usize,
}

impl AsciiState {
    fn compute(&self) -> Result<String, String> {
        if !self.decode {
            let parts: Vec<String> = self
                .input
                .chars()
                .map(|c| {
                    let cp = c as u32;
                    match self.fmt {
                        0 => cp.to_string(),
                        1 => format!("{cp:x}"),
                        2 => format!("{cp:o}"),
                        _ => format!("{cp:b}"),
                    }
                })
                .collect();
            Ok(parts.join(" "))
        } else {
            let radix = match self.fmt {
                0 => 10,
                1 => 16,
                2 => 8,
                _ => 2,
            };
            let mut out = String::new();
            for tok in self.input.split_whitespace() {
                let t = tok
                    .strip_prefix("0x")
                    .or_else(|| tok.strip_prefix("0X"))
                    .or_else(|| tok.strip_prefix("0b"))
                    .or_else(|| tok.strip_prefix("0o"))
                    .unwrap_or(tok)
                    .trim_end_matches(',');
                let cp = u32::from_str_radix(t, radix)
                    .map_err(|_| format!("无法解析: {tok}（当前为{}）", match self.fmt { 0 => "十进制", 1 => "十六进制", 2 => "八进制", _ => "二进制" }))?;
                let ch = char::from_u32(cp).ok_or_else(|| format!("非法 Unicode 码点: {cp}"))?;
                out.push(ch);
            }
            Ok(out)
        }
    }
}

impl Tool for AsciiState {
    fn set_main_input(&mut self, text: &str) -> bool {
        self.input = text.to_string();
        self.rev += 1;
        true
    }

    fn on_action(&mut self, _id: &str, _value: Option<&str>, host: &mut WasmPanelHost) {
        if _id == "copy_output" {
            match self.compute() {
                Ok(out) if !out.is_empty() => {
                    host.copy_text(out);
                    host.toast("已复制转换结果");
                }
                Ok(_) => host.toast("结果为空"),
                Err(e) => host.toast(e),
            }
        }
    }

    fn on_input_change(&mut self, id: &str, value: &str, _host: &mut WasmPanelHost) -> bool {
        match id {
            "asc_input" => {
                self.input = value.to_string();
                true
            }
            "asc_mode" => {
                self.decode = value == "1";
                true
            }
            "asc_fmt" => {
                self.fmt = value.parse().unwrap_or(0);
                true
            }
            _ => false,
        }
    }

    fn view(&self) -> PanelNode {
        let result = self.compute();
        let (out, status) = match &result {
            Ok(s) => (s.clone(), muted(format!("模式: {} · 进制: {}", if self.decode { "解码" } else { "编码" }, ["十进制", "十六进制", "八进制", "二进制"][self.fmt.min(3)]))),
            Err(e) => (String::new(), error_line(format!("错误: {e}"))),
        };
        col_fill(
            8.0,
            vec![
                flow(vec![
                    select(
                        "asc_mode",
                        if self.decode { 1 } else { 0 },
                        &["字符串 → 编码".to_string(), "编码 → 字符串".to_string()],
                        Some(150.0),
                    ),
                    select(
                        "asc_fmt",
                        self.fmt,
                        &["十进制".to_string(), "十六进制".to_string(), "八进制".to_string(), "二进制".to_string()],
                        Some(100.0),
                    ),
                    spacer(),
                    copy_output_btn(),
                ]),
                area("asc_input", &self.input, self.rev, "输入文本或编码（空格分隔）…"),
                status,
                output_area("asc_output", out, "转换结果…"),
            ],
        )
    }
}

// ---------------------------------------------------------------------------
// Unicode / HTML 实体
// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct UnicodeState {
    input: String,
    rev: u64,
    mode: usize,
}

impl UnicodeState {
    fn compute(&self) -> String {
        match self.mode {
            0 => unicode_escape(&self.input),
            1 => unicode_unescape(&self.input),
            2 => html_encode(&self.input),
            3 => html_decode(&self.input),
            _ => String::new(),
        }
    }
}

impl Tool for UnicodeState {
    fn set_main_input(&mut self, text: &str) -> bool {
        self.input = text.to_string();
        self.rev += 1;
        true
    }

    fn on_action(&mut self, id: &str, _value: Option<&str>, host: &mut WasmPanelHost) {
        match id {
            "uni_m1" => self.mode = 0,
            "uni_m2" => self.mode = 1,
            "uni_m3" => self.mode = 2,
            "uni_m4" => self.mode = 3,
            "uni_swap" => {
                let out = self.compute();
                self.input = out;
                self.mode = match self.mode {
                    0 => 1,
                    1 => 0,
                    2 => 3,
                    _ => 2,
                };
                self.rev += 1;
            }
            "copy_output" => {
                let out = self.compute();
                if out.is_empty() {
                    host.toast("结果为空");
                } else {
                    host.copy_text(out);
                    host.toast("已复制转换结果");
                }
            }
            _ => {}
        }
    }

    fn on_input_change(&mut self, id: &str, value: &str, _host: &mut WasmPanelHost) -> bool {
        if id == "uni_input" {
            self.input = value.to_string();
            return true;
        }
        false
    }

    fn view(&self) -> PanelNode {
        let out = self.compute();
        let placeholder = match self.mode {
            0 => "输入文本，中文等非 ASCII 字符将转为 \\uXXXX…",
            1 => "输入含 \\uXXXX 转义的文本…",
            2 => "输入文本，将转为 HTML 实体…",
            _ => "输入含 &lt; &amp; &#20013; 等实体的文本…",
        };
        col_fill(
            8.0,
            vec![
                flow(vec![
                    tab_btn("uni_m1", "Unicode 转义", self.mode == 0),
                    tab_btn("uni_m2", "Unicode 还原", self.mode == 1),
                    tab_btn("uni_m3", "HTML 编码", self.mode == 2),
                    tab_btn("uni_m4", "HTML 解码", self.mode == 3),
                    spacer(),
                    btn("uni_swap", "⇅ 互换"),
                    copy_output_btn(),
                ]),
                area("uni_input", &self.input, self.rev, placeholder),
                muted(format!("{} 字符 → {} 字符", self.input.chars().count(), out.chars().count())),
                output_area("uni_output", out, "转换结果…"),
            ],
        )
    }
}
