use crate::tools::Tool;
use crate::ui::*;
use rtools_plugin_sdk::panel::PanelNode;
use rtools_plugin_sdk::wasm::{WasmPanelHost, host_random_u64};

pub struct RandomState {
    rev: u64,
    len: String,
    count: String,
    lower: bool,
    upper: bool,
    digit: bool,
    special: bool,
    output: String,
    error: String,
}

impl Default for RandomState {
    fn default() -> Self {
        Self {
            rev: 0,
            len: "16".into(),
            count: "1".into(),
            lower: true,
            upper: true,
            digit: true,
            special: false,
            output: String::new(),
            error: String::new(),
        }
    }
}

impl RandomState {
    fn generate(&mut self) {
        self.error.clear();
        self.output.clear();
        let len: usize = match self.len.trim().parse() {
            Ok(v) if (1..=256).contains(&v) => v,
            _ => {
                self.error = "长度需为 1-256 的整数".into();
                return;
            }
        };
        let count: usize = match self.count.trim().parse() {
            Ok(v) if (1..=50).contains(&v) => v,
            _ => {
                self.error = "生成数量需为 1-50 的整数".into();
                return;
            }
        };
        let mut charset: Vec<char> = Vec::new();
        if self.lower {
            charset.extend('a'..='z');
        }
        if self.upper {
            charset.extend('A'..='Z');
        }
        if self.digit {
            charset.extend('0'..='9');
        }
        if self.special {
            charset.extend("!@#$%^&*()-_=+[]{};:,.?/".chars());
        }
        if charset.is_empty() {
            self.error = "请至少选择一种字符类型".into();
            return;
        }
        let mut lines = Vec::with_capacity(count);
        for _ in 0..count {
            let mut s = String::with_capacity(len);
            for _ in 0..len {
                let idx = (host_random_u64() % charset.len() as u64) as usize;
                s.push(charset[idx]);
            }
            lines.push(s);
        }
        self.output = lines.join("\n");
    }
}

impl Tool for RandomState {
    fn on_enter(&mut self, _host: &mut WasmPanelHost) {
        self.generate();
    }

    fn on_action(&mut self, id: &str, value: Option<&str>, host: &mut WasmPanelHost) {
        match id {
            "rand_regen" => {
                self.generate();
            }
            "rand_lower" => {
                self.lower = value == Some("1");
                self.generate();
            }
            "rand_upper" => {
                self.upper = value == Some("1");
                self.generate();
            }
            "rand_digit" => {
                self.digit = value == Some("1");
                self.generate();
            }
            "rand_special" => {
                self.special = value == Some("1");
                self.generate();
            }
            "copy_output" => {
                if self.output.is_empty() {
                    host.toast("结果为空");
                } else {
                    host.copy_text(self.output.clone());
                    host.toast("已复制生成结果");
                }
            }
            _ => {}
        }
    }

    fn on_input_change(&mut self, id: &str, value: &str, _host: &mut WasmPanelHost) -> bool {
        match id {
            "rand_len" => {
                self.len = value.to_string();
                self.generate();
                true
            }
            "rand_count" => {
                self.count = value.to_string();
                self.generate();
                true
            }
            _ => false,
        }
    }

    fn view(&self) -> PanelNode {
        let status = if self.error.is_empty() {
            muted(format!("字符集大小 {} · 已生成 {} 条", self.charset_size(), self.count.trim()))
        } else {
            error_line(self.error.clone())
        };
        col_fill(
            8.0,
            vec![
                row_wrap(vec![
                    muted("长度"),
                    input_w("rand_len", &self.len, self.rev, "16", 64.0),
                    muted("数量"),
                    input_w("rand_count", &self.count, self.rev, "1", 64.0),
                    spacer(),
                    primary_btn("rand_regen", "重新生成"),
                    copy_output_btn(),
                ]),
                row_wrap(vec![
                    checkbox("rand_lower", self.lower, "小写 a-z"),
                    checkbox("rand_upper", self.upper, "大写 A-Z"),
                    checkbox("rand_digit", self.digit, "数字 0-9"),
                    checkbox("rand_special", self.special, "特殊符号"),
                ]),
                status,
                output_area("rand_output", &self.output, "生成结果…"),
            ],
        )
    }
}

impl RandomState {
    fn charset_size(&self) -> usize {
        let mut n = 0;
        if self.lower {
            n += 26;
        }
        if self.upper {
            n += 26;
        }
        if self.digit {
            n += 10;
        }
        if self.special {
            n += "!@#$%^&*()-_=+[]{};:,.?/".chars().count();
        }
        n
    }
}

pub struct UuidState {
    rev: u64,
    count: String,
    upper: bool,
    no_dash: bool,
    output: String,
    error: String,
}

impl Default for UuidState {
    fn default() -> Self {
        Self {
            rev: 0,
            count: "5".into(),
            upper: false,
            no_dash: false,
            output: String::new(),
            error: String::new(),
        }
    }
}

fn uuid_v4() -> String {
    let a = host_random_u64();
    let b = host_random_u64();
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&a.to_be_bytes());
    bytes[8..].copy_from_slice(&b.to_be_bytes());
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let h: Vec<String> = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        h[0..4].join(""),
        h[4..6].join(""),
        h[6..8].join(""),
        h[8..10].join(""),
        h[10..16].join("")
    )
}

impl UuidState {
    fn generate(&mut self) {
        self.error.clear();
        self.output.clear();
        let count: usize = match self.count.trim().parse() {
            Ok(v) if (1..=100).contains(&v) => v,
            _ => {
                self.error = "数量需为 1-100 的整数".into();
                return;
            }
        };
        let mut lines = Vec::with_capacity(count);
        for _ in 0..count {
            let mut u = uuid_v4();
            if self.no_dash {
                u = u.replace('-', "");
            }
            if self.upper {
                u = u.to_uppercase();
            }
            lines.push(u);
        }
        self.output = lines.join("\n");
    }
}

impl Tool for UuidState {
    fn on_enter(&mut self, _host: &mut WasmPanelHost) {
        self.generate();
    }

    fn on_action(&mut self, id: &str, value: Option<&str>, host: &mut WasmPanelHost) {
        match id {
            "uuid_regen" => self.generate(),
            "uuid_upper" => {
                self.upper = value == Some("1");
                self.generate();
            }
            "uuid_nodash" => {
                self.no_dash = value == Some("1");
                self.generate();
            }
            "copy_output" => {
                if self.output.is_empty() {
                    host.toast("结果为空");
                } else {
                    host.copy_text(self.output.clone());
                    host.toast("已复制 UUID");
                }
            }
            _ => {}
        }
    }

    fn on_input_change(&mut self, id: &str, value: &str, _host: &mut WasmPanelHost) -> bool {
        if id == "uuid_count" {
            self.count = value.to_string();
            self.generate();
            return true;
        }
        false
    }

    fn view(&self) -> PanelNode {
        let status = if self.error.is_empty() {
            muted("标准 UUID v4（随机 122 位）")
        } else {
            error_line(self.error.clone())
        };
        col_fill(
            8.0,
            vec![
                row_wrap(vec![
                    muted("数量"),
                    input_w("uuid_count", &self.count, self.rev, "5", 64.0),
                    checkbox("uuid_upper", self.upper, "大写"),
                    checkbox("uuid_nodash", self.no_dash, "去掉连字符"),
                    spacer(),
                    primary_btn("uuid_regen", "重新生成"),
                    copy_output_btn(),
                ]),
                status,
                output_area("uuid_output", &self.output, "UUID 列表…"),
            ],
        )
    }
}
