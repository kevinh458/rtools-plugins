use crate::tools::Tool;
use crate::ui::*;
use crate::util::{DiffKind, diff_lines, word_diff_text};
use rtools_plugin_sdk::panel::{NodeStyle, PanelNode, col, row};
use rtools_plugin_sdk::wasm::WasmPanelHost;

#[derive(Default)]
pub struct DiffState {
    left: String,
    right: String,
    rev: u64,
    word_mode: bool,
}

fn diff_item(kind: DiffKind, line: &str) -> PanelNode {
    let (prefix, color) = match kind {
        DiffKind::Same => (" ", None),
        DiffKind::Add => ("+", Some(OK_COLOR)),
        DiffKind::Del => ("-", Some(ERR_COLOR)),
    };
    row(
        NodeStyle::default()
            .w_fill()
            .gap(6.0)
            .items_center()
            .px(8.0)
            .bg(match kind {
                DiffKind::Add => "#16a34a1a",
                DiffKind::Del => "#dc26261a",
                DiffKind::Same => "background",
            }),
        vec![
            PanelNode::Text {
                text: prefix.to_string(),
                sm: true,
                semibold: true,
                medium: false,
                muted: kind == DiffKind::Same,
                mono: true,
                truncate: false,
                color: color.map(|c| c.to_string()),
                align: None,
                w: Some(12.0),
                w_fill: false,
            },
            PanelNode::Text {
                text: line.to_string(),
                sm: true,
                semibold: false,
                medium: false,
                muted: kind == DiffKind::Same,
                mono: true,
                truncate: true,
                color: color.map(|c| c.to_string()),
                align: None,
                w: None,
                w_fill: true,
            },
        ],
    )
}

fn diff_text(kind: DiffKind, line: &str) -> String {
    match kind {
        DiffKind::Same => format!("  {line}"),
        DiffKind::Add => format!("+ {line}"),
        DiffKind::Del => format!("- {line}"),
    }
}

impl Tool for DiffState {
    fn set_main_input(&mut self, text: &str) -> bool {
        self.left = text.to_string();
        self.rev += 1;
        true
    }

    fn on_action(&mut self, id: &str, value: Option<&str>, host: &mut WasmPanelHost) {
        match id {
            "diff_mode" => self.word_mode = value == Some("1"),
            "copy_output" => {
                let text = if self.word_mode {
                    word_diff_text(&self.left, &self.right).unwrap_or_default()
                } else {
                    match diff_lines(&self.left, &self.right) {
                        Ok(lines) => lines
                            .iter()
                            .map(|l| diff_text(l.kind, &l.text))
                            .collect::<Vec<_>>()
                            .join("\n"),
                        Err(e) => {
                            host.toast(e);
                            return;
                        }
                    }
                };
                if text.is_empty() {
                    host.toast("结果为空");
                } else {
                    host.copy_text(text);
                    host.toast("已复制对比结果");
                }
            }
            _ => {}
        }
    }

    fn on_input_change(&mut self, id: &str, value: &str, _host: &mut WasmPanelHost) -> bool {
        match id {
            "diff_left" => {
                self.left = value.to_string();
                true
            }
            "diff_right" => {
                self.right = value.to_string();
                true
            }
            "diff_mode" => {
                self.word_mode = value == "1";
                true
            }
            _ => false,
        }
    }

    fn view(&self) -> PanelNode {
        let text_input_row = row(
            NodeStyle::default().w_fill().h_fill().gap(8.0),
            vec![
                col(
                    NodeStyle::default().w_fill().h_fill().gap(4.0),
                    vec![
                        muted("原始文本 (Left)"),
                        area("diff_left", &self.left, self.rev, "粘贴变更前的文本…"),
                    ],
                ),
                col(
                    NodeStyle::default().w_fill().h_fill().gap(4.0),
                    vec![
                        muted("对比文本 (Right)"),
                        area("diff_right", &self.right, self.rev, "粘贴变更后的文本…"),
                    ],
                ),
            ],
        );

        let (stats, bottom) = if self.word_mode {
            match word_diff_text(&self.left, &self.right) {
                Ok(text) => (
                    muted("[-删除-] {+新增+} 单词级内联对比"),
                    output_area("diff_word_output", text, "单词对比结果…"),
                ),
                Err(e) => (error_line(e), muted("请缩短文本后重试")),
            }
        } else {
            match diff_lines(&self.left, &self.right) {
                Ok(lines) => {
                    let adds = lines.iter().filter(|l| l.kind == DiffKind::Add).count();
                    let dels = lines.iter().filter(|l| l.kind == DiffKind::Del).count();
                    let same = lines.len() - adds - dels;
                    let items: Vec<PanelNode> = lines.iter().map(|l| diff_item(l.kind, &l.text)).collect();
                    (
                        muted(format!("新增 {adds} 行 · 删除 {dels} 行 · 相同 {same} 行")),
                        PanelNode::List {
                            row_height: 22.0,
                            fill: true,
                            items,
                        },
                    )
                }
                Err(e) => (error_line(e), muted("请缩短文本后重试")),
            }
        };

        col_fill(
            8.0,
            vec![
                row_wrap(vec![
                    tab_btn("diff_mode", "行对比", !self.word_mode),
                    tab_btn("diff_mode", "单词对比", self.word_mode),
                    stats,
                    spacer(),
                    copy_output_btn(),
                ]),
                text_input_row,
                bottom,
            ],
        )
    }
}
