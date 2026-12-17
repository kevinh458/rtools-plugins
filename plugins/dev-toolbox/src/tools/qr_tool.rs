use std::borrow::Cow;
use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use image::{DynamicImage, ImageReader, Limits};
use qrcode::{Color, EcLevel, QrCode};
use rtools_plugin_sdk::panel::PanelNode;
use rtools_plugin_sdk::wasm::{WasmPanelHost, host_fs_read_base64};
use rqrr::PreparedImage;

use crate::tools::Tool;
use crate::ui::*;

const EC_NAMES: &[&str] = &["纠错 L (7%)", "纠错 M (15%)", "纠错 Q (25%)", "纠错 H (30%)"];
const EC_VALUES: &[EcLevel] = &[EcLevel::L, EcLevel::M, EcLevel::Q, EcLevel::H];
const STYLE_NAMES: &[&str] = &["半高方块 ▀▄█", "全方块 ██", "ASCII ##"];
const QUIET: usize = 4;
const MAX_IMAGE_BYTES: usize = 1024 * 1024;
const MAX_DECODE_INPUT_CHARS: usize = 1_600_000;

#[derive(Default)]
pub struct QrState {
    input: String,
    rev: u64,
    ec: usize,
    style: usize,
    mode: usize,
    decode_input: String,
    decode_rev: u64,
    decode_output: String,
    decode_info: String,
    decode_error: String,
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

fn decode_base64_payload(input: &str) -> Result<Vec<u8>, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("请粘贴图片 Base64 / Data URL，或拖入图片文件".into());
    }
    let payload = if let Some(rest) = trimmed.strip_prefix("data:") {
        match rest.find(',') {
            Some(idx) => &rest[idx + 1..],
            None => return Err("Data URL 格式无效，缺少逗号分隔的 Base64 数据".into()),
        }
    } else {
        trimmed
    };
    if payload.len() > MAX_DECODE_INPUT_CHARS {
        return Err(format!(
            "图片数据过长（上限约 {} KB 原图）",
            MAX_IMAGE_BYTES / 1024
        ));
    }
    let cleaned: Cow<'_, str> = if payload.chars().any(char::is_whitespace) {
        Cow::Owned(
            payload
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect::<String>(),
        )
    } else {
        Cow::Borrowed(payload)
    };
    let bytes = STANDARD
        .decode(cleaned.as_bytes())
        .or_else(|_| {
            let trimmed_pad = cleaned.trim_end_matches('=');
            STANDARD_NO_PAD.decode(trimmed_pad.as_bytes())
        })
        .map_err(|e| format!("Base64 解码失败: {e}"))?;
    if bytes.is_empty() {
        return Err("Base64 解码结果为空".into());
    }
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err(format!(
            "图片数据过大（{} KB，上限 {} KB）",
            bytes.len() / 1024,
            MAX_IMAGE_BYTES / 1024
        ));
    }
    Ok(bytes)
}

fn decode_image(image: DynamicImage) -> Result<(Vec<String>, String), String> {
    let rgb = image.into_rgb8();
    let (w, h) = rgb.dimensions();
    if w == 0 || h == 0 {
        return Err("图片尺寸为空".into());
    }
    // rqrr's detector cost grows quickly with pixel count and the host caps WASM fuel per call,
    // so large images are sampled down to a fixed maximum side before detection.
    const MAX_DETECT_DIM: u32 = 200;
    let max_side = w.max(h);
    let (dw, dh) = if max_side > MAX_DETECT_DIM {
        let scale = MAX_DETECT_DIM as f64 / max_side as f64;
        (
            ((w as f64 * scale).round() as u32).max(1),
            ((h as f64 * scale).round() as u32).max(1),
        )
    } else {
        (w, h)
    };
    let raw = rgb.as_raw();
    let stride = w as usize * 3;
    let mut prepared = PreparedImage::prepare_from_greyscale(dw as usize, dh as usize, |x, y| {
        let sx = (((2 * x as u64 + 1) * w as u64) / (2 * dw as u64)).min(w as u64 - 1) as usize;
        let sy = (((2 * y as u64 + 1) * h as u64) / (2 * dh as u64)).min(h as u64 - 1) as usize;
        let i = sy * stride + sx * 3;
        ((raw[i] as u32 * 299 + raw[i + 1] as u32 * 587 + raw[i + 2] as u32 * 114) / 1000) as u8
    });
    let grids = prepared.detect_grids();
    if grids.is_empty() {
        return Err("未在图片中识别到二维码（若二维码在图中较小，请裁剪后重试）".into());
    }
    let mut contents = Vec::new();
    let mut version = None;
    let mut last_err = String::new();
    for grid in grids {
        let mut out = Vec::new();
        match grid.decode_to(&mut out) {
            Ok(meta) => {
                contents.push(String::from_utf8_lossy(&out).into_owned());
                if version.is_none() {
                    version = Some(meta.version.0);
                }
            }
            Err(e) => {
                last_err = e.to_string();
            }
        }
    }
    if contents.is_empty() {
        return Err(format!("检测到二维码但解码失败: {last_err}"));
    }
    let total_chars: usize = contents.iter().map(|s| s.chars().count()).sum();
    let info = match version {
        Some(v) => format!(
            "成功解码 {} 个二维码 · 版本 {} · 内容 {} 字符",
            contents.len(),
            v,
            total_chars
        ),
        None => format!("成功解码 {} 个二维码 · 内容 {} 字符", contents.len(), total_chars),
    };
    Ok((contents, info))
}

fn decode_image_bytes(bytes: Vec<u8>) -> Result<(Vec<String>, String), String> {
    let mut reader = ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| format!("无法识别图片格式: {e}"))?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(1200);
    limits.max_image_height = Some(1200);
    limits.max_alloc = Some(6 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().map_err(|e| {
        format!("无法解析图片（支持 PNG/JPEG/GIF/BMP/WebP，单边不超过 1200px）: {e}")
    })?;
    decode_image(image)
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

    fn set_decoded(&mut self, result: Result<(Vec<String>, String), String>, source: Option<&str>) {
        self.decode_output.clear();
        self.decode_info.clear();
        self.decode_error.clear();
        match result {
            Ok((contents, info)) => {
                self.decode_output = contents.join("\n");
                self.decode_info = match source {
                    Some(name) => format!("{name} · {info}"),
                    None => info,
                };
            }
            Err(e) => self.decode_error = e,
        }
    }

    fn decode_from_input(&mut self) {
        let result = decode_base64_payload(&self.decode_input).and_then(decode_image_bytes);
        self.set_decoded(result, None);
    }

    pub fn open_decode(&mut self, text: &str) {
        self.mode = 1;
        let trimmed = text.trim();
        if trimmed.is_empty() {
            self.decode_output.clear();
            self.decode_info.clear();
            self.decode_error.clear();
        } else {
            self.decode_input = trimmed.to_string();
            self.decode_rev += 1;
            self.decode_from_input();
        }
    }

    fn decode_file(&mut self, path: &str) {
        self.mode = 1;
        self.decode_output.clear();
        self.decode_info.clear();
        self.decode_error.clear();
        let name = Path::new(path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(path)
            .to_string();
        let result = host_fs_read_base64(path)
            .map_err(|e| format!("读取文件失败: {e}"))
            .and_then(|b64| {
                let bytes = decode_base64_payload(&b64)?;
                drop(b64);
                decode_image_bytes(bytes)
            });
        self.set_decoded(result, Some(&name));
    }
}

impl Tool for QrState {
    fn set_main_input(&mut self, text: &str) -> bool {
        self.mode = 0;
        self.input = text.to_string();
        self.rev += 1;
        true
    }

    fn on_drop_files(&mut self, paths: &[String], host: &mut WasmPanelHost) {
        if let Some(path) = paths.first() {
            self.decode_file(path);
            if self.decode_error.is_empty() {
                host.toast("二维码解码成功");
            } else {
                host.toast(self.decode_error.clone());
            }
        }
    }

    fn on_action(&mut self, id: &str, _value: Option<&str>, host: &mut WasmPanelHost) {
        match id {
            "qr_mode_gen" => self.mode = 0,
            "qr_mode_dec" => self.mode = 1,
            "qr_decode_btn" => {
                self.decode_from_input();
                if self.decode_error.is_empty() && !self.decode_output.is_empty() {
                    host.toast("二维码解码成功");
                }
            }
            "copy_output" => {
                if self.mode == 1 {
                    if self.decode_output.is_empty() {
                        host.toast("结果为空");
                    } else {
                        host.copy_text(self.decode_output.clone());
                        host.toast("已复制解码结果");
                    }
                } else {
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
            _ => {}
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
            "qr_decode_input" => {
                self.decode_input = value.to_string();
                true
            }
            _ => false,
        }
    }

    fn view(&self) -> PanelNode {
        let mut children = vec![row_wrap(vec![
            tab_btn("qr_mode_gen", "生成二维码", self.mode == 0),
            tab_btn("qr_mode_dec", "解码二维码", self.mode == 1),
            spacer(),
            copy_output_btn(),
        ])];
        if self.mode == 1 {
            let status = if !self.decode_error.is_empty() {
                error_line(self.decode_error.clone())
            } else if !self.decode_info.is_empty() {
                muted(self.decode_info.clone())
            } else {
                muted("支持 PNG / JPEG / GIF / BMP / WebP · 拖入图片文件，或粘贴图片 Base64 / Data URL")
            };
            children.push(row_wrap(vec![
                muted("图片"),
                spacer(),
                primary_btn("qr_decode_btn", "解码图片"),
            ]));
            children.push(status);
            children.push(area(
                "qr_decode_input",
                &self.decode_input,
                self.decode_rev,
                "粘贴图片 Base64 或 data:image/png;base64,...（也可直接把图片文件拖入面板）",
            ));
            children.push(output_area(
                "qr_decode_output",
                &self.decode_output,
                "解码结果…",
            ));
        } else {
            let result = self.compute();
            let (art, status) = match result {
                Ok((art, info)) => (art, muted(info)),
                Err(e) => (String::new(), error_line(format!("错误: {e}"))),
            };
            let ec_names: Vec<String> = EC_NAMES.iter().map(|s| s.to_string()).collect();
            let style_names: Vec<String> = STYLE_NAMES.iter().map(|s| s.to_string()).collect();
            children.push(row_wrap(vec![
                select("qr_ec", self.ec, &ec_names, Some(128.0)),
                select("qr_style", self.style, &style_names, Some(140.0)),
                status,
            ]));
            children.push(area(
                "qr_input",
                &self.input,
                self.rev,
                "输入网址或任意文本，如 https://github.com/kevinh458/rtools-plugins",
            ));
            children.push(output_area(
                "qr_output",
                art,
                "二维码字符画（等宽字体显示，可用手机扫码；识别困难时切换为 ASCII ## 样式）…",
            ));
        }
        col_fill(8.0, children)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use qrcode::Color;

    fn qr_png(text: &str) -> Vec<u8> {
        let code = QrCode::new(text.as_bytes()).unwrap();
        let w = code.width();
        let colors = code.to_colors();
        let quiet = 4usize;
        let size = (w + quiet * 2) as u32;
        let img = image::GrayImage::from_fn(size, size, |x, y| {
            let xi = x as usize;
            let yi = y as usize;
            let dark = if xi < quiet || yi < quiet || xi >= quiet + w || yi >= quiet + w {
                false
            } else {
                matches!(colors[(yi - quiet) * w + (xi - quiet)], Color::Dark)
            };
            image::Luma([if dark { 0u8 } else { 255u8 }])
        });
        let mut buf = Vec::new();
        DynamicImage::ImageLuma8(img)
            .write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
            .unwrap();
        buf
    }

    #[test]
    fn decode_generated_png_from_data_url() {
        let png = qr_png("https://example.com/你好");
        let url = format!("data:image/png;base64,{}", STANDARD.encode(&png));
        let bytes = decode_base64_payload(&url).unwrap();
        let (contents, info) = decode_image_bytes(bytes).unwrap();
        assert_eq!(contents, vec!["https://example.com/你好".to_string()]);
        assert!(info.contains("1 个二维码"));
    }

    #[test]
    fn decode_rejects_invalid_input() {
        assert_eq!(decode_base64_payload("aGVsbG8").unwrap(), b"hello");
        assert!(decode_base64_payload("").is_err());
        assert!(decode_base64_payload("data:image/png;base64").is_err());
        assert!(decode_image_bytes(b"not an image".to_vec()).is_err());
    }
}

