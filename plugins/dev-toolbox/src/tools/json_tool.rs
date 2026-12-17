use crate::tools::Tool;
use crate::ui::*;
use crate::util::{json_to_query, query_to_json, unicode_escape, unicode_unescape};
use rtools_plugin_sdk::panel::PanelNode;
use rtools_plugin_sdk::wasm::WasmPanelHost;
use serde_json::Value;

const MODE_NAMES: &[&str] = &[
    "格式化 Pretty",
    "压缩 Minify",
    "转义 Escape",
    "去转义 Unescape",
    "Unicode 转中文",
    "中文转 Unicode",
    "JSON 转 GET 参数",
    "GET 参数转 JSON",
];

#[derive(Default)]
pub struct JsonState {
    input: String,
    rev: u64,
    mode: usize,
}

fn unescape_json_str(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\\' && i + 1 < chars.len() {
            match chars[i + 1] {
                'n' => {
                    out.push('\n');
                    i += 2;
                }
                'r' => {
                    out.push('\r');
                    i += 2;
                }
                't' => {
                    out.push('\t');
                    i += 2;
                }
                'b' => {
                    out.push('\u{8}');
                    i += 2;
                }
                'f' => {
                    out.push('\u{c}');
                    i += 2;
                }
                '"' => {
                    out.push('"');
                    i += 2;
                }
                '\\' => {
                    out.push('\\');
                    i += 2;
                }
                '/' => {
                    out.push('/');
                    i += 2;
                }
                'u' => {
                    if i + 5 < chars.len() {
                        let hex: String = chars[i + 2..i + 6].iter().collect();
                        if let Ok(code) = u32::from_str_radix(&hex, 16)
                            && let Some(ch) = char::from_u32(code)
                        {
                            out.push(ch);
                            i += 6;
                            continue;
                        }
                    }
                    out.push('\\');
                    i += 1;
                }
                other => {
                    out.push('\\');
                    out.push(other);
                    i += 2;
                }
            }
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

impl JsonState {
    fn compute(&self) -> Result<String, String> {
        match self.mode {
            0 => {
                let v: Value = serde_json::from_str(&self.input)
                    .map_err(|e| format!("JSON 解析失败: {e}"))?;
                serde_json::to_string_pretty(&v).map_err(|e| e.to_string())
            }
            1 => {
                let v: Value = serde_json::from_str(&self.input)
                    .map_err(|e| format!("JSON 解析失败: {e}"))?;
                serde_json::to_string(&v).map_err(|e| e.to_string())
            }
            2 => {
                let escaped = serde_json::to_string(&self.input).map_err(|e| e.to_string())?;
                Ok(escaped[1..escaped.len() - 1].to_string())
            }
            3 => Ok(unescape_json_str(&self.input)),
            4 => Ok(unicode_unescape(&self.input)),
            5 => Ok(unicode_escape(&self.input)),
            6 => {
                let v: Value = serde_json::from_str(&self.input)
                    .map_err(|e| format!("JSON 解析失败: {e}"))?;
                Ok(json_to_query(&v))
            }
            _ => {
                let v = query_to_json(&self.input)?;
                serde_json::to_string_pretty(&v).map_err(|e| e.to_string())
            }
        }
    }
}

impl Tool for JsonState {
    fn set_main_input(&mut self, text: &str) -> bool {
        self.input = text.to_string();
        self.rev += 1;
        true
    }

    fn on_action(&mut self, id: &str, _value: Option<&str>, host: &mut WasmPanelHost) {
        if id == "copy_output" {
            match self.compute() {
                Ok(out) if !out.is_empty() => {
                    host.copy_text(out);
                    host.toast("已复制结果");
                }
                Ok(_) => host.toast("结果为空"),
                Err(e) => host.toast(e),
            }
        }
    }

    fn on_input_change(&mut self, id: &str, value: &str, _host: &mut WasmPanelHost) -> bool {
        match id {
            "json_input" => {
                self.input = value.to_string();
                true
            }
            "json_mode" => {
                self.mode = value.parse().unwrap_or(0);
                true
            }
            _ => false,
        }
    }

    fn view(&self) -> PanelNode {
        let result = self.compute();
        let (out, status) = match &result {
            Ok(s) => (
                s.clone(),
                muted(format!(
                    "{} · 输入 {} 字符 → 输出 {} 字符",
                    MODE_NAMES[self.mode.min(MODE_NAMES.len() - 1)],
                    self.input.chars().count(),
                    s.chars().count()
                )),
            ),
            Err(e) => (String::new(), error_line(format!("错误: {e}"))),
        };
        let placeholder = match self.mode {
            0 | 1 | 6 => "在此粘贴 JSON，例如 {\"name\":\"devbox\",\"tags\":[\"a\",\"b\"]}",
            2 => "输入包含引号、换行等需要转义的文本…",
            3 => "输入已转义的文本，如 {\"a\":1,\"b\":\"x\\ny\"}…",
            4 => "输入含 \\uXXXX 转义的文本…",
            5 => "输入中文或普通文本，非 ASCII 字符将转为 Unicode 转义…",
            _ => "输入 GET 参数，如 a=1&b=%E4%B8%AD%E6%96%87",
        };
        col_fill(
            8.0,
            vec![
                flow(vec![
                    select(
                        "json_mode",
                        self.mode,
                        &MODE_NAMES.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
                        Some(170.0),
                    ),
                    spacer(),
                    copy_output_btn(),
                ]),
                area("json_input", &self.input, self.rev, placeholder),
                status,
                output_area("json_output", out, "处理结果…"),
            ],
        )
    }
}
