use crate::tools::Tool;
use crate::ui::*;
use qrcode::{Color, EcLevel, QrCode};
use rtools_plugin_sdk::panel::PanelNode;
use rtools_plugin_sdk::wasm::WasmPanelHost;

const EC_NAMES: &[&str] = &["纠错 L (7%)", "纠错 M (15%)", "纠错 Q (25%)", "纠错 H (30%)"];
const EC_VALUES: &[EcLevel] = &[EcLevel::L, EcLevel::M, EcLevel::Q, EcLevel::H];
const STYLE_NAMES: &[&str] = &["半高方块 ▀▄█", "全方块 ██", "ASCII ##"];
const QUIET: usize = 4;

#[derive(Default)]
pub struct QrState {
    input: String,
    rev: u64,
    ec: usize,
    style: usize,
}

fn render_qr(code: &QrCode, style: usize) -> String {
    let w = code.width();
    let colors = code.to_colors();
    let size = w + QUIET * 2;
    let dark = |x: usize, y: usize| -> bool {
        if x < QUIET || y < QUIET || x >= QUIET + w || y >= QUIET + w {
            false
        } else {
            matches!(colors[(y - QUIET) * w + (x - QUIET)], Color::Dark)
        }
    };
    let mut lines = Vec::new();
    match style {
        1 => {
            for y in 0..size {
                let mut line = String::with_capacity(size * 2);
                for x in 0..size {
                    line.push_str(if dark(x, y) { "██" } else { "  " });
                }
                lines.push(line);
            }
        }
        2 => {
            for y in 0..size {
                let mut line = String::with_capacity(size * 2);
                for x in 0..size {
                    line.push_str(if dark(x, y) { "##" } else { "  " });
                }
                lines.push(line);
            }
        }
        _ => {
            let mut y = 0;
            while y < size {
                let mut line = String::with_capacity(size);
                for x in 0..size {
                    let top = dark(x, y);
                    let bottom = if y + 1 < size { dark(x, y + 1) } else { false };
                    line.push(match (top, bottom) {
                        (true, true) => '█',
                        (true, false) => '▀',
                        (false, true) => '▄',
                        (false, false) => ' ',
                    });
                }
                lines.push(line);
                y += 2;
            }
        }
    }
    lines.join("\n")
}

impl QrState {
    fn compute(&self) -> Result<(String, String), String> {
        let text = self.input.trim();
        if text.is_empty() {
            return Ok((String::new(), "输入内容后自动生成二维码字符画".to_string()));
        }
        let ec = EC_VALUES[self.ec.min(EC_VALUES.len() - 1)];
        let code = QrCode::with_error_correction_level(text.as_bytes(), ec)
            .map_err(|e| format!("生成失败（内容可能过长）: {e}"))?;
        let w = code.width();
        let art = render_qr(&code, self.style);
        Ok((
            art,
            format!(
                "{w} × {w} 模块 · {} · 静区 {QUIET} 模块",
                EC_NAMES[self.ec.min(EC_NAMES.len() - 1)]
            ),
        ))
    }
}

impl Tool for QrState {
    fn set_main_input(&mut self, text: &str) -> bool {
        self.input = text.to_string();
        self.rev += 1;
        true
    }

    fn on_action(&mut self, id: &str, _value: Option<&str>, host: &mut WasmPanelHost) {
        if id == "copy_output" {
            match self.compute() {
                Ok((art, _)) if !art.is_empty() => {
                    host.copy_text(art);
                    host.toast("已复制二维码字符画");
                }
                Ok(_) => host.toast("结果为空"),
                Err(e) => host.toast(e),
            }
        }
    }

    fn on_input_change(&mut self, id: &str, value: &str, _host: &mut WasmPanelHost) -> bool {
        match id {
            "qr_input" => {
                self.input = value.to_string();
                true
            }
            "qr_ec" => {
                self.ec = value.parse().unwrap_or(0).min(EC_NAMES.len() - 1);
                true
            }
            "qr_style" => {
                self.style = value.parse().unwrap_or(0).min(STYLE_NAMES.len() - 1);
                true
            }
            _ => false,
        }
    }

    fn view(&self) -> PanelNode {
        let result = self.compute();
        let (art, status) = match result {
            Ok((art, info)) => (art, muted(info)),
            Err(e) => (String::new(), error_line(format!("错误: {e}"))),
        };
        let ec_names: Vec<String> = EC_NAMES.iter().map(|s| s.to_string()).collect();
        let style_names: Vec<String> = STYLE_NAMES.iter().map(|s| s.to_string()).collect();
        col_fill(
            8.0,
            vec![
                row_wrap(vec![
                    select("qr_ec", self.ec, &ec_names, Some(128.0)),
                    select("qr_style", self.style, &style_names, Some(140.0)),
                    status,
                    spacer(),
                    copy_output_btn(),
                ]),
                area(
                    "qr_input",
                    &self.input,
                    self.rev,
                    "输入网址或任意文本，如 https://github.com/kevinh458/rtools-plugins",
                ),
                output_area(
                    "qr_output",
                    art,
                    "二维码字符画（等宽字体显示，可用手机扫码；识别困难时切换为 ASCII ## 样式）…",
                ),
            ],
        )
    }
}
