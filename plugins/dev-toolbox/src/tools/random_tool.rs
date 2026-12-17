use crate::tools::Tool;
use crate::ui::*;
use chrono::DateTime;
use rtools_plugin_sdk::panel::PanelNode;
use rtools_plugin_sdk::wasm::{WasmPanelHost, host_now_millis, host_random_u64};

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

const EPOCHS: &[(&str, i64)] = &[
    ("2020-01-01 (常用)", 1_577_836_800_000),
    ("2010-11-04 (Twitter)", 1_288_834_974_657),
];

pub struct SnowflakeState {
    rev: u64,
    epoch_idx: usize,
    dc: String,
    worker: String,
    count: String,
    last_ts: i64,
    last_seq: u32,
    output: String,
    info: String,
    error: String,
}

impl Default for SnowflakeState {
    fn default() -> Self {
        Self {
            rev: 0,
            epoch_idx: 0,
            dc: "0".into(),
            worker: "0".into(),
            count: "10".into(),
            last_ts: 0,
            last_seq: 0,
            output: String::new(),
            info: String::new(),
            error: String::new(),
        }
    }
}

impl SnowflakeState {
    fn generate(&mut self) {
        self.error.clear();
        self.output.clear();
        self.info.clear();
        let dc: i64 = match self.dc.trim().parse::<i64>() {
            Ok(v) if (0..=31).contains(&v) => v,
            _ => {
                self.error = "数据中心 ID 需为 0-31 的整数".into();
                return;
            }
        };
        let worker: i64 = match self.worker.trim().parse::<i64>() {
            Ok(v) if (0..=31).contains(&v) => v,
            _ => {
                self.error = "机器 ID 需为 0-31 的整数".into();
                return;
            }
        };
        let count: usize = match self.count.trim().parse::<usize>() {
            Ok(v) if (1..=100).contains(&v) => v,
            _ => {
                self.error = "生成数量需为 1-100 的整数".into();
                return;
            }
        };
        let (_, epoch) = EPOCHS[self.epoch_idx.min(EPOCHS.len() - 1)];
        let mut ids = Vec::with_capacity(count);
        let mut first_ts = 0i64;
        let mut first_seq = 0u32;
        for i in 0..count {
            let now = host_now_millis() as i64;
            let mut ts = now.max(self.last_ts);
            if ts == self.last_ts {
                self.last_seq += 1;
                if self.last_seq > 4095 {
                    self.last_seq = 0;
                    ts = self.last_ts + 1;
                }
            } else {
                self.last_seq = 0;
            }
            self.last_ts = ts;
            if ts < epoch {
                self.error = "当前时间早于所选纪元".into();
                self.output.clear();
                return;
            }
            let id = ((ts - epoch) << 22) | (dc << 17) | (worker << 12) | self.last_seq as i64;
            if i == 0 {
                first_ts = ts;
                first_seq = self.last_seq;
            }
            ids.push(id.to_string());
        }
        self.output = ids.join("\n");
        let dt_str = DateTime::from_timestamp_millis(first_ts + 8 * 3_600_000)
            .map(|d| d.format("%Y-%m-%d %H:%M:%S%.3f").to_string())
            .unwrap_or_else(|| first_ts.to_string());
        self.info = format!(
            "首条 ID：时间 {dt_str} (UTC+8) · 数据中心 {dc} · 机器 {worker} · 序列 {first_seq}\n位构成：1 位符号 | 41 位毫秒时间戳 | 5 位数据中心 | 5 位机器 | 12 位序列（同毫秒内自增）"
        );
    }
}

impl Tool for SnowflakeState {
    fn on_enter(&mut self, _host: &mut WasmPanelHost) {
        self.generate();
    }

    fn on_action(&mut self, id: &str, _value: Option<&str>, host: &mut WasmPanelHost) {
        match id {
            "sf_regen" => self.generate(),
            "copy_output" => {
                if self.output.is_empty() {
                    host.toast("结果为空");
                } else {
                    host.copy_text(self.output.clone());
                    host.toast("已复制雪花 ID");
                }
            }
            _ => {}
        }
    }

    fn on_input_change(&mut self, id: &str, value: &str, _host: &mut WasmPanelHost) -> bool {
        match id {
            "sf_epoch" => {
                self.epoch_idx = value.parse().unwrap_or(0).min(EPOCHS.len() - 1);
                self.generate();
                true
            }
            "sf_dc" => {
                self.dc = value.to_string();
                self.generate();
                true
            }
            "sf_worker" => {
                self.worker = value.to_string();
                self.generate();
                true
            }
            "sf_count" => {
                self.count = value.to_string();
                self.generate();
                true
            }
            _ => false,
        }
    }

    fn view(&self) -> PanelNode {
        let epoch_names: Vec<String> = EPOCHS.iter().map(|(n, _)| n.to_string()).collect();
        let mut children = vec![
            row_wrap(vec![
                muted("纪元"),
                select("sf_epoch", self.epoch_idx, &epoch_names, Some(142.0)),
                muted("数据中心"),
                input_w("sf_dc", &self.dc, self.rev, "0-31", 56.0),
                muted("机器"),
                input_w("sf_worker", &self.worker, self.rev, "0-31", 56.0),
            ]),
            row_wrap(vec![
                muted("数量"),
                input_w("sf_count", &self.count, self.rev, "10", 56.0),
                spacer(),
                primary_btn("sf_regen", "重新生成"),
                copy_output_btn(),
            ]),
        ];
        if self.error.is_empty() {
            if !self.info.is_empty() {
                let lines: Vec<PanelNode> = self
                    .info
                    .lines()
                    .map(|l| mono(l.to_string()))
                    .collect();
                children.push(card(lines));
            }
        } else {
            children.push(error_line(self.error.clone()));
        }
        children.push(output_area(
            "snowflake_output",
            &self.output,
            "生成的 64 位雪花 ID 列表…",
        ));
        col_fill(8.0, children)
    }
}
