use crate::tools::Tool;
use crate::ui::*;
use crate::util::hex_encode;
use digest::Digest;
use md5::Md5;
use rtools_plugin_sdk::panel::{BadgeVariant, NodeStyle, PanelNode, col, row};
use rtools_plugin_sdk::wasm::WasmPanelHost;
use sha1::Sha1;
use sha2::{Sha256, Sha512};
use sm3::Sm3;

#[derive(Default)]
pub struct HashState {
    input: String,
    rev: u64,
}

fn digest_hex<D: Digest>(data: &[u8]) -> String {
    let mut hasher = D::new();
    hasher.update(data);
    let out = hasher.finalize();
    hex_encode(out.as_slice(), false)
}

fn hash_row(label: &str, value: &str) -> PanelNode {
    let mut children = vec![
        PanelNode::Badge {
            text: label.to_string(),
            variant: BadgeVariant::Primary,
            close_action: None,
        },
        if value.is_empty() {
            muted("—")
        } else {
            mono(value)
        },
    ];
    if !value.is_empty() {
        children.push(copy_btn(value.to_string()));
    }
    row(
        NodeStyle::default()
            .w_fill()
            .gap(8.0)
            .items_center()
            .px(10.0)
            .py(6.0)
            .bg("surface")
            .rounded("md"),
        children,
    )
}

impl Tool for HashState {
    fn set_main_input(&mut self, text: &str) -> bool {
        self.input = text.to_string();
        self.rev += 1;
        true
    }

    fn on_input_change(&mut self, id: &str, value: &str, _host: &mut WasmPanelHost) -> bool {
        if id == "hash_input" {
            self.input = value.to_string();
            return true;
        }
        false
    }

    fn view(&self) -> PanelNode {
        let data = self.input.as_bytes();
        let rows = if self.input.is_empty() {
            vec![muted("输入文本后将实时计算 5 种哈希值")]
        } else {
            vec![
                hash_row("MD5", &digest_hex::<Md5>(data)),
                hash_row("SHA1", &digest_hex::<Sha1>(data)),
                hash_row("SHA256", &digest_hex::<Sha256>(data)),
                hash_row("SHA512", &digest_hex::<Sha512>(data)),
                hash_row("SM3", &digest_hex::<Sm3>(data)),
            ]
        };
        col_fill(
            8.0,
            vec![
                row_wrap(vec![
                    section_title("文本哈希"),
                    muted("MD5 / SHA1 / SHA256 / SHA512 / SM3 · 实时计算"),
                    spacer(),
                    if self.input.is_empty() {
                        muted("0 字节")
                    } else {
                        muted(format!(
                            "{} 字符 · {} 字节",
                            self.input.chars().count(),
                            self.input.len()
                        ))
                    },
                ]),
                area("hash_input", &self.input, self.rev, "输入要计算哈希的文本…"),
                col(NodeStyle::default().w_fill().gap(4.0), rows),
            ],
        )
    }
}
