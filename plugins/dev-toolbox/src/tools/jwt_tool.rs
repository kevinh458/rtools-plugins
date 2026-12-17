use crate::tools::Tool;
use crate::ui::*;
use crate::util::b64_decode;
use chrono::DateTime;
use rtools_plugin_sdk::panel::PanelNode;
use rtools_plugin_sdk::wasm::{WasmPanelHost, host_now_millis};
use serde_json::Value;

#[derive(Default)]
pub struct JwtState {
    input: String,
    rev: u64,
}

fn decode_part(part: &str) -> Result<String, String> {
    let bytes = b64_decode(part)?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    match serde_json::from_str::<Value>(&text) {
        Ok(v) => serde_json::to_string_pretty(&v).map_err(|e| e.to_string()),
        Err(_) => Ok(text),
    }
}

fn fmt_unix(secs: i64) -> String {
    match DateTime::from_timestamp(secs, 0) {
        Some(d) => d.format("%Y-%m-%d %H:%M:%S UTC").to_string(),
        None => "时间超出范围".into(),
    }
}

fn compute_jwt(input: &str) -> Result<String, String> {
    let t = input.trim();
    if t.is_empty() {
        return Ok(String::new());
    }
    let parts: Vec<&str> = t.split('.').collect();
    if parts.len() < 2 {
        return Err("JWT 格式错误：应形如 header.payload.signature 三段".into());
    }
    let header = decode_part(parts[0]).map_err(|e| format!("Header 解码失败: {e}"))?;
    let payload = decode_part(parts[1]).map_err(|e| format!("Payload 解码失败: {e}"))?;
    let sig = parts.get(2).copied().unwrap_or("");
    let mut out = String::new();
    out.push_str("【Header】\n");
    out.push_str(&header);
    out.push_str("\n\n【Payload】\n");
    out.push_str(&payload);
    out.push_str("\n\n【Signature】\n");
    if sig.is_empty() {
        out.push_str("(空)");
    } else {
        out.push_str(sig);
        out.push_str(&format!("（长度 {}）", sig.len()));
    }
    if let Ok(v) = serde_json::from_str::<Value>(&payload)
        && let Some(obj) = v.as_object()
    {
        let now_sec = (host_now_millis() / 1000) as i64;
        let mut lines = Vec::new();
        for key in ["iat", "nbf", "exp"] {
            if let Some(n) = obj.get(key).and_then(|x| x.as_i64()) {
                let mut line = format!("{key}: {n} -> {}", fmt_unix(n));
                if key == "exp" {
                    if n * 1000 < host_now_millis() as i64 {
                        line.push_str("（已过期）");
                    } else {
                        let left = n - now_sec;
                        line.push_str(&format!("（剩余 {left} 秒）"));
                    }
                }
                lines.push(line);
            }
        }
        if !lines.is_empty() {
            out.push_str("\n\n【时间声明】\n");
            out.push_str(&lines.join("\n"));
        }
    }
    Ok(out)
}

impl Tool for JwtState {
    fn set_main_input(&mut self, text: &str) -> bool {
        self.input = text.to_string();
        self.rev += 1;
        true
    }

    fn on_input_change(&mut self, id: &str, value: &str, _host: &mut WasmPanelHost) -> bool {
        if id == "jwt_input" {
            self.input = value.to_string();
            return true;
        }
        false
    }

    fn on_action(&mut self, id: &str, _value: Option<&str>, host: &mut WasmPanelHost) {
        if id == "copy_output" {
            match compute_jwt(&self.input) {
                Ok(out) if !out.is_empty() => {
                    host.copy_text(out);
                    host.toast("已复制解码结果");
                }
                Ok(_) => host.toast("结果为空"),
                Err(e) => host.toast(e),
            }
        }
    }

    fn view(&self) -> PanelNode {
        let result = compute_jwt(&self.input);
        let (out, status) = match result {
            Ok(s) => (
                s,
                muted("自动解析 Header / Payload / 签名与时间声明"),
            ),
            Err(e) => (String::new(), error_line(format!("错误: {e}"))),
        };
        col_fill(
            8.0,
            vec![
                row_wrap(vec![
                    section_title("JWT 解码"),
                    spacer(),
                    copy_output_btn(),
                ]),
                area(
                    "jwt_input",
                    &self.input,
                    self.rev,
                    "粘贴 JWT，如 eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxIn0.xxxx",
                ),
                status,
                output_area("jwt_output", out, "解码结果（Header / Payload / 时间声明）…"),
            ],
        )
    }
}
