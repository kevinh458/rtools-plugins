use crate::tools::Tool;
use crate::ui::*;
use regex::RegexBuilder;
use rtools_plugin_sdk::panel::PanelNode;
use rtools_plugin_sdk::wasm::WasmPanelHost;

#[derive(Default)]
pub struct RegexState {
    pattern: String,
    input: String,
    replace: String,
    rev: u64,
    ci: bool,
    multi: bool,
    dotall: bool,
    view_replace: bool,
}

impl RegexState {
    fn build(&self) -> Result<regex::Regex, String> {
        RegexBuilder::new(&self.pattern)
            .case_insensitive(self.ci)
            .multi_line(self.multi)
            .dot_matches_new_line(self.dotall)
            .build()
            .map_err(|e| format!("正则语法错误: {e}"))
    }

    fn compute(&self) -> Result<(String, usize), String> {
        if self.pattern.is_empty() {
            return Ok((String::new(), 0));
        }
        let re = self.build()?;
        if self.view_replace {
            let count = re.find_iter(&self.input).count();
            let replaced = re.replace_all(&self.input, self.replace.as_str()).into_owned();
            Ok((replaced, count))
        } else {
            let names: Vec<Option<String>> = re.capture_names().map(|n| n.map(|s| s.to_string())).collect();
            let mut out = String::new();
            let mut count = 0usize;
            for (idx, caps) in re.captures_iter(&self.input).enumerate() {
                count += 1;
                if idx >= 300 {
                    out.push_str("… 以及更多匹配（仅展示前 300 处）\n");
                    break;
                }
                if let Some(m) = caps.get(0) {
                    out.push_str(&format!(
                        "#{}  位置 {}..{}  「{}」\n",
                        idx + 1,
                        m.start(),
                        m.end(),
                        m.as_str()
                    ));
                }
                for g in 1..caps.len() {
                    if let Some(gm) = caps.get(g) {
                        let label = names
                            .get(g)
                            .and_then(|n| n.as_ref())
                            .map(|n| format!("${g} <{n}>"))
                            .unwrap_or_else(|| format!("${g}"));
                        out.push_str(&format!("    {label} = 「{}」\n", gm.as_str()));
                    }
                }
                out.push('\n');
            }
            if count == 0 {
                out.push_str("没有匹配项\n");
            }
            Ok((out.trim_end().to_string(), count))
        }
    }
}

impl Tool for RegexState {
    fn set_main_input(&mut self, text: &str) -> bool {
        self.pattern = text.to_string();
        self.rev += 1;
        true
    }

    fn on_action(&mut self, id: &str, value: Option<&str>, host: &mut WasmPanelHost) {
        match id {
            "regex_ci" => self.ci = value == Some("1"),
            "regex_multi" => self.multi = value == Some("1"),
            "regex_dotall" => self.dotall = value == Some("1"),
            "regex_v_match" => self.view_replace = false,
            "regex_v_repl" => self.view_replace = true,
            "copy_output" => match self.compute() {
                Ok((out, _)) if !out.is_empty() => {
                    host.copy_text(out);
                    host.toast("已复制结果");
                }
                Ok(_) => host.toast("结果为空"),
                Err(e) => host.toast(e),
            },
            _ => {}
        }
    }

    fn on_input_change(&mut self, id: &str, value: &str, _host: &mut WasmPanelHost) -> bool {
        match id {
            "regex_pattern" => {
                self.pattern = value.to_string();
                true
            }
            "regex_input" => {
                self.input = value.to_string();
                true
            }
            "regex_replace" => {
                self.replace = value.to_string();
                true
            }
            _ => false,
        }
    }

    fn view(&self) -> PanelNode {
        let result = self.compute();
        let (out, status) = match &result {
            Ok((text, count)) => {
                let status = if self.view_replace {
                    muted(format!("已替换 {count} 处 · 支持 $1 / ${{name}} 分组引用"))
                } else {
                    muted(format!("共 {count} 处匹配 · 展示匹配文本与捕获分组"))
                };
                (text.clone(), status)
            }
            Err(e) => (String::new(), error_line(format!("错误: {e}"))),
        };
        col_fill(
            8.0,
            vec![
                input(
                    "regex_pattern",
                    &self.pattern,
                    self.rev,
                    r"输入正则表达式，如 \d+、\w+@\w+\.\w+、(?<year>\d{4})",
                ),
                row_wrap(vec![
                    checkbox("regex_ci", self.ci, "忽略大小写"),
                    checkbox("regex_multi", self.multi, "多行 ^$"),
                    checkbox("regex_dotall", self.dotall, "点匹配换行"),
                    spacer(),
                    tab_btn("regex_v_match", "匹配结果", !self.view_replace),
                    tab_btn("regex_v_repl", "替换结果", self.view_replace),
                    copy_output_btn(),
                ]),
                area("regex_input", &self.input, self.rev, "输入待匹配的文本…"),
                row_wrap(vec![
                    muted("替换为"),
                    input(
                        "regex_replace",
                        &self.replace,
                        self.rev,
                        "替换内容，支持 $1 / ${name} 分组引用",
                    ),
                ]),
                status,
                output_area(
                    "regex_output",
                    out,
                    if self.view_replace {
                        "替换后的文本…"
                    } else {
                        "匹配结果…"
                    },
                ),
            ],
        )
    }
}
