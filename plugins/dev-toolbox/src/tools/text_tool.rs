use crate::tools::Tool;
use crate::ui::*;
use crate::util::{case_forms, stats_text, transform_text};
use pinyin::ToPinyin;
use rtools_plugin_sdk::panel::{NodeStyle, PanelNode, col};
use rtools_plugin_sdk::wasm::WasmPanelHost;

const MODE_NAMES: &[&str] = &[
    "大写 UPPER",
    "小写 lower",
    "首字母大写 Sentence",
    "每词首字母大写 Title",
    "查找替换",
    "行去重",
    "去重并排序",
    "添加行号",
    "升序排序",
    "降序排序",
    "去除空行",
    "去除行首尾空白",
    "反转文本",
    "中文标点转英文",
    "英文标点转中文",
];

const MODE_MAP: &[usize] = &[0, 1, 2, 3, 12, 4, 5, 6, 7, 8, 9, 10, 11, 13, 14];

pub struct TextState {
    rev: u64,
    input: String,
    find: String,
    replace: String,
    mode: usize,
}

impl Default for TextState {
    fn default() -> Self {
        Self {
            rev: 0,
            input: String::new(),
            find: String::new(),
            replace: String::new(),
            mode: 0,
        }
    }
}

impl TextState {
    fn compute(&self) -> String {
        let mapped = MODE_MAP.get(self.mode).copied().unwrap_or(0);
        transform_text(&self.input, mapped, &self.find, &self.replace)
    }
}

impl Tool for TextState {
    fn set_main_input(&mut self, text: &str) -> bool {
        self.input = text.to_string();
        self.rev += 1;
        true
    }

    fn on_action(&mut self, id: &str, _value: Option<&str>, host: &mut WasmPanelHost) {
        if id == "copy_output" {
            let out = self.compute();
            if out.is_empty() {
                host.toast("结果为空");
            } else {
                host.copy_text(out);
                host.toast("已复制处理结果");
            }
        }
    }

    fn on_input_change(&mut self, id: &str, value: &str, _host: &mut WasmPanelHost) -> bool {
        match id {
            "text_input" => {
                self.input = value.to_string();
                true
            }
            "text_find" => {
                self.find = value.to_string();
                true
            }
            "text_replace" => {
                self.replace = value.to_string();
                true
            }
            "text_mode" => {
                self.mode = value.parse().unwrap_or(0).min(MODE_NAMES.len() - 1);
                true
            }
            _ => false,
        }
    }

    fn view(&self) -> PanelNode {
        let out = self.compute();
        let mode_names: Vec<String> = MODE_NAMES.iter().map(|s| s.to_string()).collect();
        let mut children = vec![
            row_wrap(vec![
                select("text_mode", self.mode, &mode_names, Some(170.0)),
                muted(stats_text(&self.input)),
                spacer(),
                copy_output_btn(),
            ]),
        ];
        if self.mode == 4 {
            children.push(row_wrap(vec![
                muted("查找"),
                input("text_find", &self.find, self.rev, "要查找的文本"),
                muted("替换为"),
                input("text_replace", &self.replace, self.rev, "替换后的文本"),
            ]));
        }
        children.push(area("text_input", &self.input, self.rev, "在此输入或粘贴文本…"));
        children.push(output_area("text_output", out, "处理结果…"));
        col_fill(8.0, children)
    }
}

#[derive(Default)]
pub struct VarNameState {
    rev: u64,
    input: String,
}

impl Tool for VarNameState {
    fn set_main_input(&mut self, text: &str) -> bool {
        self.input = text.to_string();
        self.rev += 1;
        true
    }

    fn on_input_change(&mut self, id: &str, value: &str, _host: &mut WasmPanelHost) -> bool {
        if id == "var_input" {
            self.input = value.to_string();
            return true;
        }
        false
    }

    fn view(&self) -> PanelNode {
        let forms = case_forms(&self.input);
        let mut rows = Vec::new();
        for (label, value) in forms {
            rows.push(kv_row(label, &value, true));
        }
        if rows.is_empty() {
            rows.push(muted("输入变量名后自动生成各种命名风格"));
        }
        scroll_fill(col(
            NodeStyle::default().w_fill().gap(8.0),
            vec![
                input(
                    "var_input",
                    &self.input,
                    self.rev,
                    "输入词语，如 user_name、HTTP server response",
                ),
                col(NodeStyle::default().w_fill().gap(4.0), rows),
            ],
        ))
    }
}

pub struct PinyinState {
    rev: u64,
    input: String,
    style: usize,
    sep_idx: usize,
    keep_other: bool,
}

impl Default for PinyinState {
    fn default() -> Self {
        Self {
            rev: 0,
            input: String::new(),
            style: 0,
            sep_idx: 0,
            keep_other: true,
        }
    }
}

const STYLE_NAMES: &[&str] = &["声调符号 (zhōng)", "无音调 (zhong)", "数字声调 (zhong1)", "首字母 (z)"];
const SEP_NAMES: &[&str] = &["空格分隔", "无分隔", "连字符 -", "下划线 _"];
const SEPS: &[&str] = &[" ", "", "-", "_"];

fn to_pinyin(input: &str, style: usize, sep: &str, keep_other: bool) -> String {
    let mut out = String::new();
    let mut first = true;
    for ch in input.chars() {
        if let Some(py) = ch.to_pinyin() {
            if !first && !sep.is_empty() {
                out.push_str(sep);
            }
            let s = match style {
                0 => py.with_tone(),
                1 => py.plain(),
                2 => py.with_tone_num_end(),
                _ => py.first_letter(),
            };
            out.push_str(s);
            first = false;
        } else if keep_other {
            if !first && !sep.is_empty() && !ch.is_whitespace() {
                out.push_str(sep);
            }
            out.push(ch);
            first = false;
        }
    }
    out
}

impl Tool for PinyinState {
    fn set_main_input(&mut self, text: &str) -> bool {
        self.input = text.to_string();
        self.rev += 1;
        true
    }

    fn on_action(&mut self, id: &str, _value: Option<&str>, host: &mut WasmPanelHost) {
        if id == "copy_output" {
            let out = self.compute();
            if out.is_empty() {
                host.toast("结果为空");
            } else {
                host.copy_text(out);
                host.toast("已复制拼音");
            }
        }
    }

    fn on_input_change(&mut self, id: &str, value: &str, _host: &mut WasmPanelHost) -> bool {
        match id {
            "py_input" => {
                self.input = value.to_string();
                true
            }
            "py_style" => {
                self.style = value.parse().unwrap_or(0).min(STYLE_NAMES.len() - 1);
                true
            }
            "py_sep" => {
                self.sep_idx = value.parse().unwrap_or(0).min(SEPS.len() - 1);
                true
            }
            "py_keep" => {
                self.keep_other = value == "1" || value == "custom:1";
                true
            }
            _ => false,
        }
    }

    fn view(&self) -> PanelNode {
        let out = self.compute();
        let style_names: Vec<String> = STYLE_NAMES.iter().map(|s| s.to_string()).collect();
        let sep_names: Vec<String> = SEP_NAMES.iter().map(|s| s.to_string()).collect();
        col_fill(
            8.0,
            vec![
                row_wrap(vec![
                    select("py_style", self.style, &style_names, Some(160.0)),
                    select("py_sep", self.sep_idx, &sep_names, Some(110.0)),
                    checkbox("py_keep", self.keep_other, "保留非汉字"),
                    spacer(),
                    copy_output_btn(),
                ]),
                area("py_input", &self.input, self.rev, "输入中文，例如：开发工具箱 DevBox 2026"),
                output_area("py_output", out, "拼音结果…"),
            ],
        )
    }
}

impl PinyinState {
    fn compute(&self) -> String {
        let sep = SEPS.get(self.sep_idx).copied().unwrap_or(" ");
        to_pinyin(&self.input, self.style, sep, self.keep_other)
    }
}
