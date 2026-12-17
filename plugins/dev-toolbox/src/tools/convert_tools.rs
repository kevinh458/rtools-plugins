use crate::tools::Tool;
use crate::ui::*;
use crate::util::{complement_forms, radix_convert, subnet_calc};
use rtools_plugin_sdk::panel::{NodeStyle, PanelNode, col};
use rtools_plugin_sdk::wasm::{WasmPanelHost, host_now_millis};
use chrono::{DateTime, Datelike, Days};
use std::collections::BTreeSet;

#[derive(Default)]
pub struct RadixState {
    rev: u64,
    input: String,
    from: String,
    to: String,
}

impl Tool for RadixState {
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
                    host.toast("已复制转换结果");
                }
                Ok(_) => host.toast("结果为空"),
                Err(e) => host.toast(e),
            }
        }
    }

    fn on_input_change(&mut self, id: &str, value: &str, _host: &mut WasmPanelHost) -> bool {
        match id {
            "radix_input" => {
                self.input = value.to_string();
                true
            }
            "radix_from" => {
                self.from = value.to_string();
                true
            }
            "radix_to" => {
                self.to = value.to_string();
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
                muted(format!("{} 进制 → {} 进制（支持 2-64 进制）", self.from.trim(), self.to.trim())),
            ),
            Err(e) => (String::new(), error_line(format!("错误: {e}"))),
        };
        let mut children = vec![
            row_wrap(vec![
                input("radix_input", &self.input, self.rev, "输入数值，如 ff 或 1010"),
                muted("源进制"),
                input_w("radix_from", &self.from, self.rev, "10", 52.0),
                muted("目标进制"),
                input_w("radix_to", &self.to, self.rev, "16", 52.0),
                spacer(),
                copy_output_btn(),
            ]),
            status,
            output_area("radix_output", out, "转换结果…"),
        ];
        let from = self.from.trim().parse::<u32>().unwrap_or(10);
        let input = self.input.trim();
        if !input.is_empty() {
            let mut rows = Vec::new();
            for base in [2u32, 8, 10, 16] {
                if base == from {
                    continue;
                }
                if let Ok(v) = radix_convert(input, from, base) {
                    rows.push(kv_row(&format!("{base} 进制"), &v, true));
                }
            }
            if !rows.is_empty() {
                children.push(col(NodeStyle::default().w_fill().gap(4.0), rows));
            }
        }
        col_fill(8.0, children)
    }
}

impl RadixState {
    fn compute(&self) -> Result<String, String> {
        let from: u32 = self
            .from
            .trim()
            .parse()
            .map_err(|_| "源进制必须是整数".to_string())?;
        let to: u32 = self
            .to
            .trim()
            .parse()
            .map_err(|_| "目标进制必须是整数".to_string())?;
        radix_convert(&self.input, from, to)
    }
}

impl RadixState {
    pub fn new() -> Self {
        Self {
            rev: 0,
            input: String::new(),
            from: "10".into(),
            to: "16".into(),
        }
    }
}

pub struct ComplementState {
    rev: u64,
    input: String,
    bits_idx: usize,
}

const BIT_OPTIONS: &[(&str, u32)] = &[("8 位", 8), ("16 位", 16), ("32 位", 32)];

impl Tool for ComplementState {
    fn set_main_input(&mut self, text: &str) -> bool {
        self.input = text.to_string();
        self.rev += 1;
        true
    }

    fn on_input_change(&mut self, id: &str, value: &str, _host: &mut WasmPanelHost) -> bool {
        match id {
            "comp_input" => {
                self.input = value.to_string();
                true
            }
            "comp_bits" => {
                self.bits_idx = value.parse().unwrap_or(0).min(BIT_OPTIONS.len() - 1);
                true
            }
            _ => false,
        }
    }

    fn view(&self) -> PanelNode {
        let bits = BIT_OPTIONS[self.bits_idx].1;
        let bit_names: Vec<String> = BIT_OPTIONS.iter().map(|(n, _)| n.to_string()).collect();
        let mut rows = Vec::new();
        if self.input.trim().is_empty() {
            rows.push(muted("输入十进制整数后自动计算原码 / 反码 / 补码"));
        } else {
            match self
                .input
                .trim()
                .parse::<i64>()
                .map_err(|_| "请输入有效的十进制整数".to_string())
                .and_then(|v| complement_forms(v, bits))
            {
                Ok((orig, inv, comp, hex)) => {
                    rows.push(kv_row("原码", &orig, true));
                    rows.push(kv_row("反码", &inv, true));
                    rows.push(kv_row("补码", &comp, true));
                    rows.push(kv_row("十六进制(补码)", &hex, true));
                }
                Err(e) => rows.push(error_line(e)),
            }
        }
        scroll_fill(col(
            NodeStyle::default().w_fill().gap(8.0),
            vec![
                row_wrap(vec![
                    select("comp_bits", self.bits_idx, &bit_names, Some(90.0)),
                    input("comp_input", &self.input, self.rev, "输入十进制整数，如 5 或 -5"),
                ]),
                col(NodeStyle::default().w_fill().gap(4.0), rows),
            ],
        ))
    }
}

impl Default for ComplementState {
    fn default() -> Self {
        Self {
            rev: 0,
            input: String::new(),
            bits_idx: 0,
        }
    }
}

#[derive(Default)]
pub struct SubnetState {
    rev: u64,
    input: String,
}

impl Tool for SubnetState {
    fn set_main_input(&mut self, text: &str) -> bool {
        self.input = text.to_string();
        self.rev += 1;
        true
    }

    fn on_input_change(&mut self, id: &str, value: &str, _host: &mut WasmPanelHost) -> bool {
        if id == "subnet_input" {
            self.input = value.to_string();
            return true;
        }
        false
    }

    fn view(&self) -> PanelNode {
        let mut rows = Vec::new();
        if self.input.trim().is_empty() {
            rows.push(muted("输入 IP 或 CIDR，如 192.168.1.10/24 或 10.0.0.5/255.255.255.0"));
        } else {
            match subnet_calc(&self.input) {
                Ok(info) => {
                    rows.push(kv_row("IP 地址", &info.ip, true));
                    rows.push(kv_row("前缀长度", &format!("/{}", info.prefix), true));
                    rows.push(kv_row("子网掩码", &info.netmask, true));
                    rows.push(kv_row("反掩码", &info.wildcard, true));
                    rows.push(kv_row("网络地址", &info.network, true));
                    rows.push(kv_row("广播地址", &info.broadcast, true));
                    rows.push(kv_row("可用主机范围", &format!("{} ~ {}", info.first_host, info.last_host), true));
                    rows.push(kv_row("可用主机数", &info.host_count.to_string(), true));
                    rows.push(kv_row("总地址数", &info.total_addrs.to_string(), true));
                    rows.push(kv_row("IP 十六进制", &info.ip_hex, true));
                    rows.push(kv_row("IP 二进制", &info.ip_bin, true));
                    rows.push(kv_row("掩码十六进制", &info.mask_hex, true));
                    rows.push(kv_row("掩码二进制", &info.mask_bin, true));
                    rows.push(kv_row("地址类别", &info.ip_class, false));
                }
                Err(e) => rows.push(error_line(e)),
            }
        }
        scroll_fill(col(
            NodeStyle::default().w_fill().gap(8.0),
            vec![
                input("subnet_input", &self.input, self.rev, "192.168.1.10/24"),
                col(NodeStyle::default().w_fill().gap(4.0), rows),
            ],
        ))
    }
}

impl SubnetState {
    pub fn new() -> Self {
        Self {
            rev: 0,
            input: "192.168.1.10/24".into(),
        }
    }
}

struct UnitCategory {
    name: &'static str,
    units: &'static [(&'static str, f64)],
    is_temp: bool,
}

const CATEGORIES: &[UnitCategory] = &[
    UnitCategory {
        name: "长度",
        is_temp: false,
        units: &[
            ("毫米", 0.001),
            ("厘米", 0.01),
            ("米", 1.0),
            ("千米", 1000.0),
            ("英寸", 0.0254),
            ("英尺", 0.3048),
            ("码", 0.9144),
            ("英里", 1609.344),
            ("海里", 1852.0),
        ],
    },
    UnitCategory {
        name: "面积",
        is_temp: false,
        units: &[
            ("平方毫米", 1e-6),
            ("平方厘米", 1e-4),
            ("平方米", 1.0),
            ("公顷", 1e4),
            ("平方千米", 1e6),
            ("亩", 666.6666666667),
            ("平方英尺", 0.09290304),
            ("英亩", 4046.8564224),
        ],
    },
    UnitCategory {
        name: "体积",
        is_temp: false,
        units: &[
            ("毫升", 0.001),
            ("升", 1.0),
            ("立方米", 1000.0),
            ("加仑(美)", 3.785411784),
            ("加仑(英)", 4.54609),
            ("立方英尺", 28.316846592),
        ],
    },
    UnitCategory {
        name: "质量",
        is_temp: false,
        units: &[
            ("毫克", 1e-6),
            ("克", 0.001),
            ("千克", 1.0),
            ("吨", 1000.0),
            ("斤", 0.5),
            ("磅", 0.45359237),
            ("盎司", 0.028349523125),
        ],
    },
    UnitCategory {
        name: "温度",
        is_temp: true,
        units: &[("摄氏度 °C", 1.0), ("华氏度 °F", 1.0), ("开尔文 K", 1.0)],
    },
    UnitCategory {
        name: "压力",
        is_temp: false,
        units: &[
            ("帕斯卡 Pa", 1.0),
            ("千帕 kPa", 1000.0),
            ("兆帕 MPa", 1e6),
            ("巴 bar", 1e5),
            ("标准大气压 atm", 101325.0),
            ("毫米汞柱 mmHg", 133.322387415),
            ("psi", 6894.757293168),
        ],
    },
    UnitCategory {
        name: "功率",
        is_temp: false,
        units: &[
            ("瓦 W", 1.0),
            ("千瓦 kW", 1000.0),
            ("兆瓦 MW", 1e6),
            ("马力(公制)", 735.49875),
            ("马力(英制)", 745.699871582),
        ],
    },
    UnitCategory {
        name: "能量",
        is_temp: false,
        units: &[
            ("焦耳 J", 1.0),
            ("千焦 kJ", 1000.0),
            ("卡 cal", 4.184),
            ("千卡 kcal", 4184.0),
            ("瓦时 Wh", 3600.0),
            ("千瓦时 kWh", 3.6e6),
        ],
    },
    UnitCategory {
        name: "密度",
        is_temp: false,
        units: &[
            ("千克/立方米", 1.0),
            ("克/立方厘米", 1000.0),
            ("克/升", 1.0),
            ("磅/立方英尺", 16.01846337),
        ],
    },
    UnitCategory {
        name: "力",
        is_temp: false,
        units: &[
            ("牛顿 N", 1.0),
            ("千牛 kN", 1000.0),
            ("达因 dyn", 1e-5),
            ("千克力 kgf", 9.80665),
            ("磅力 lbf", 4.4482216152605),
        ],
    },
    UnitCategory {
        name: "时间",
        is_temp: false,
        units: &[
            ("毫秒", 0.001),
            ("秒", 1.0),
            ("分钟", 60.0),
            ("小时", 3600.0),
            ("天", 86400.0),
            ("周", 604800.0),
        ],
    },
    UnitCategory {
        name: "速度",
        is_temp: false,
        units: &[
            ("米/秒", 1.0),
            ("千米/时", 1.0 / 3.6),
            ("英里/时", 0.44704),
            ("节", 0.514444444444),
            ("英尺/秒", 0.3048),
        ],
    },
    UnitCategory {
        name: "数据存储",
        is_temp: false,
        units: &[
            ("比特 bit", 0.125),
            ("字节 B", 1.0),
            ("KB", 1024.0),
            ("MB", 1048576.0),
            ("GB", 1073741824.0),
            ("TB", 1099511627776.0),
        ],
    },
    UnitCategory {
        name: "角度",
        is_temp: false,
        units: &[
            ("度 °", 1.0),
            ("弧度 rad", 57.29577951308232),
            ("角分 ′", 1.0 / 60.0),
            ("角秒 ″", 1.0 / 3600.0),
            ("百分度 gon", 0.9),
        ],
    },
];

fn temp_to_c(v: f64, idx: usize) -> f64 {
    match idx {
        1 => (v - 32.0) * 5.0 / 9.0,
        2 => v - 273.15,
        _ => v,
    }
}

fn temp_from_c(c: f64, idx: usize) -> f64 {
    match idx {
        1 => c * 9.0 / 5.0 + 32.0,
        2 => c + 273.15,
        _ => c,
    }
}

fn unit_convert(cat: &UnitCategory, value: f64, from: usize, to: usize) -> f64 {
    if cat.is_temp {
        let c = temp_to_c(value, from);
        temp_from_c(c, to)
    } else {
        let base = value * cat.units[from].1;
        base / cat.units[to].1
    }
}

fn fmt_num(v: f64) -> String {
    if !v.is_finite() {
        return "—".into();
    }
    if v == 0.0 {
        return "0".into();
    }
    let abs = v.abs();
    if abs >= 1e12 || abs < 1e-6 {
        format!("{v:.6e}")
    } else {
        let s = format!("{v:.8}");
        let s = s.trim_end_matches('0').trim_end_matches('.');
        s.to_string()
    }
}

pub struct UnitState {
    rev: u64,
    value: String,
    cat: usize,
    from: usize,
    to: usize,
}

impl Default for UnitState {
    fn default() -> Self {
        Self {
            rev: 0,
            value: "1".into(),
            cat: 0,
            from: 0,
            to: 2,
        }
    }
}

impl Tool for UnitState {
    fn set_main_input(&mut self, text: &str) -> bool {
        self.value = text.to_string();
        self.rev += 1;
        true
    }

    fn on_action(&mut self, id: &str, _value: Option<&str>, host: &mut WasmPanelHost) {
        if id == "copy_output" {
            match self.compute() {
                Ok(v) => {
                    host.copy_text(v);
                    host.toast("已复制换算结果");
                }
                Err(e) => host.toast(e),
            }
        }
    }

    fn on_input_change(&mut self, id: &str, value: &str, _host: &mut WasmPanelHost) -> bool {
        match id {
            "unit_value" => {
                self.value = value.to_string();
                true
            }
            "unit_cat" => {
                self.cat = value.parse().unwrap_or(0).min(CATEGORIES.len() - 1);
                self.from = 0;
                let n = CATEGORIES[self.cat].units.len();
                self.to = 1.min(n.saturating_sub(1));
                true
            }
            "unit_from" => {
                let n = CATEGORIES[self.cat].units.len();
                self.from = value.parse().unwrap_or(0).min(n - 1);
                true
            }
            "unit_to" => {
                let n = CATEGORIES[self.cat].units.len();
                self.to = value.parse().unwrap_or(0).min(n - 1);
                true
            }
            _ => false,
        }
    }

    fn view(&self) -> PanelNode {
        let cat = &CATEGORIES[self.cat.min(CATEGORIES.len() - 1)];
        let cat_names: Vec<String> = CATEGORIES.iter().map(|c| c.name.to_string()).collect();
        let unit_names: Vec<String> = cat.units.iter().map(|(n, _)| n.to_string()).collect();
        let parsed: Result<f64, String> = self
            .value
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or_else(|| "请输入有效数字".to_string());

        let mut result_rows = Vec::new();
        match &parsed {
            Ok(v) => {
                let target = unit_convert(cat, *v, self.from, self.to);
                result_rows.push(card(vec![
                    muted(format!(
                        "{} {} = ",
                        fmt_num(*v),
                        cat.units[self.from].0
                    )),
                    row_wrap(vec![
                        mono(format!("{} {}", fmt_num(target), cat.units[self.to].0)),
                        spacer(),
                        copy_btn(fmt_num(target)),
                    ]),
                ]));
                let mut rows = Vec::new();
                for (i, (name, _)) in cat.units.iter().enumerate() {
                    let val = unit_convert(cat, *v, self.from, i);
                    rows.push(kv_row(name, &fmt_num(val), true));
                }
                result_rows.push(col(NodeStyle::default().w_fill().gap(4.0), rows));
            }
            Err(e) => result_rows.push(error_line(e.clone())),
        }

        let mut children = vec![
            row_wrap(vec![
                select("unit_cat", self.cat, &cat_names, Some(100.0)),
                input("unit_value", &self.value, self.rev, "输入数值"),
            ]),
            row_wrap(vec![
                muted("从"),
                select("unit_from", self.from, &unit_names, Some(120.0)),
                muted("到"),
                select("unit_to", self.to, &unit_names, Some(120.0)),
                spacer(),
                copy_output_btn(),
            ]),
        ];
        children.extend(result_rows);

        scroll_fill(col(
            NodeStyle::default().w_fill().gap(8.0),
            children,
        ))
    }
}

impl UnitState {
    fn compute(&self) -> Result<String, String> {
        let cat = &CATEGORIES[self.cat.min(CATEGORIES.len() - 1)];
        let v: f64 = self
            .value
            .trim()
            .parse()
            .map_err(|_| "请输入有效数字".to_string())?;
        let target = unit_convert(cat, v, self.from, self.to);
        Ok(format!("{} {}", fmt_num(target), cat.units[self.to].0))
    }
}

#[derive(Default)]
pub struct CronState {
    rev: u64,
    expr: String,
}

const DOW_NAMES: &[&str] = &["周日", "周一", "周二", "周三", "周四", "周五", "周六"];

fn parse_field(field: &str, min: u32, max: u32, names: Option<&[&str]>, offset: u32) -> Result<BTreeSet<u32>, String> {
    let mut set = BTreeSet::new();
    let parse_atom = |raw: &str| -> Result<u32, String> {
        let t = raw.trim();
        if let Some(ns) = names
            && let Some(pos) = ns.iter().position(|n| n.eq_ignore_ascii_case(t))
        {
            return Ok(pos as u32 + offset);
        }
        t.parse::<u32>().map_err(|_| format!("无法识别的值: {t}"))
    };
    let parse_range = |raw: &str| -> Result<(u32, u32), String> {
        if let Some((a, b)) = raw.split_once('-') {
            Ok((parse_atom(a)?, parse_atom(b)?))
        } else {
            let v = parse_atom(raw)?;
            Ok((v, v))
        }
    };

    let mut add = |v: u32| -> Result<(), String> {
        let mut v = v;
        if min == 0 && max == 6 && v == 7 {
            v = 0;
        }
        if v < min || v > max {
            return Err(format!("取值 {v} 超出范围 {min}-{max}"));
        }
        set.insert(v);
        Ok(())
    };

    for part in field.split(',') {
        let part = part.trim();
        if part.is_empty() {
            return Err("列表中存在空项".into());
        }
        let (base, step) = match part.split_once('/') {
            Some((b, s)) => {
                let step: u32 = s.trim().parse().map_err(|_| format!("步长无效: {s}"))?;
                if step == 0 {
                    return Err("步长必须大于 0".into());
                }
                (b.trim(), Some(step))
            }
            None => (part, None),
        };
        if base == "*" || base == "?" {
            let step = step.unwrap_or(1);
            let mut v = min;
            while v <= max {
                add(v)?;
                v += step;
            }
        } else if let Some(step) = step {
            if let Some((a, b)) = base.split_once('-') {
                let (start, end) = (parse_atom(a)?, parse_atom(b)?);
                if end < start {
                    return Err(format!("范围无效: {base}"));
                }
                let mut v = start;
                while v <= end {
                    add(v)?;
                    v += step;
                }
            } else {
                let start = parse_atom(base)?;
                let mut v = start;
                while v <= max {
                    add(v)?;
                    v += step;
                }
            }
        } else {
            let (a, b) = parse_range(base)?;
            if b < a {
                return Err(format!("范围无效: {base}"));
            }
            for v in a..=b {
                add(v)?;
            }
        }
    }
    Ok(set)
}

const MONTH_NAMES: &[&str] = &["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];
const DOW_ALIASES: &[&str] = &["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"];

struct CronParsed {
    minutes: BTreeSet<u32>,
    hours: BTreeSet<u32>,
    dom: BTreeSet<u32>,
    months: BTreeSet<u32>,
    dow: BTreeSet<u32>,
    dom_any: bool,
    dow_any: bool,
}

fn parse_cron(expr: &str) -> Result<CronParsed, String> {
    let fields: Vec<&str> = expr.split_whitespace().collect();
    if fields.len() != 5 {
        return Err(format!("需要 5 个字段（分 时 日 月 周），当前 {} 个", fields.len()));
    }
    let minutes = parse_field(fields[0], 0, 59, None, 0).map_err(|e| format!("分钟字段错误: {e}"))?;
    let hours = parse_field(fields[1], 0, 23, None, 0).map_err(|e| format!("小时字段错误: {e}"))?;
    let dom = parse_field(fields[2], 1, 31, None, 0).map_err(|e| format!("日字段错误: {e}"))?;
    let months = parse_field(fields[3], 1, 12, Some(MONTH_NAMES), 1).map_err(|e| format!("月字段错误: {e}"))?;
    let dow = parse_field(fields[4], 0, 6, Some(DOW_ALIASES), 0).map_err(|e| format!("周字段错误: {e}"))?;
    Ok(CronParsed {
        minutes,
        hours,
        dom,
        months,
        dow,
        dom_any: fields[2] == "*" || fields[2] == "?",
        dow_any: fields[4] == "*" || fields[4] == "?",
    })
}

fn day_matches(c: &CronParsed, date: &chrono::NaiveDate) -> bool {
    let dom_ok = c.dom.contains(&date.day());
    let dow_val = date.weekday().num_days_from_sunday();
    let dow_ok = c.dow.contains(&dow_val);
    if c.dom_any && c.dow_any {
        true
    } else if c.dom_any {
        dow_ok
    } else if c.dow_any {
        dom_ok
    } else {
        dom_ok || dow_ok
    }
}

fn next_runs(c: &CronParsed, now_ms: i64, limit: usize) -> Vec<String> {
    let tz_shift = 8 * 3_600_000i64;
    let Some(now_dt) = DateTime::from_timestamp_millis(now_ms + tz_shift) else {
        return Vec::new();
    };
    let base_date = now_dt.date_naive();
    let mut out = Vec::new();
    let mut day_offset = 0u64;
    while out.len() < limit && day_offset <= 1100 {
        let Some(date) = base_date.checked_add_days(Days::new(day_offset)) else {
            break;
        };
        day_offset += 1;
        if !c.months.contains(&date.month()) || !day_matches(c, &date) {
            continue;
        }
        let wd = DOW_NAMES[date.weekday().num_days_from_sunday() as usize];
        for &h in &c.hours {
            for &m in &c.minutes {
                let Some(naive) = date.and_hms_opt(h, m, 0) else {
                    continue;
                };
                let real_ms = naive.and_utc().timestamp_millis() - tz_shift;
                if real_ms >= now_ms {
                    out.push(format!("{} {:02}:{:02} {wd}", date.format("%Y-%m-%d"), h, m));
                    if out.len() >= limit {
                        return out;
                    }
                }
            }
        }
    }
    out
}

fn describe_field(label: &str, set: &BTreeSet<u32>, min: u32, max: u32) -> String {
    if set.len() as u32 == max - min + 1 {
        format!("{label}: 全部（任取值）")
    } else {
        let vals: Vec<String> = set.iter().map(|v| v.to_string()).collect();
        let shown = if vals.len() > 24 {
            format!("{} … 共 {} 个", vals[..24].join(", "), vals.len())
        } else {
            vals.join(", ")
        };
        format!("{label}: {shown}")
    }
}

impl Tool for CronState {
    fn set_main_input(&mut self, text: &str) -> bool {
        self.expr = text.to_string();
        self.rev += 1;
        true
    }

    fn on_input_change(&mut self, id: &str, value: &str, _host: &mut WasmPanelHost) -> bool {
        if id == "cron_input" {
            self.expr = value.to_string();
            return true;
        }
        false
    }

    fn view(&self) -> PanelNode {
        let mut children = vec![input(
            "cron_input",
            &self.expr,
            self.rev,
            "Cron 表达式，如 */5 * * * *  或 0 9 * * 1-5  或 0 0 1 JAN *",
        )];
        match parse_cron(&self.expr) {
            Ok(c) => {
                children.push(card(vec![
                    section_title("字段解析"),
                    mono(describe_field("分钟", &c.minutes, 0, 59)),
                    mono(describe_field("小时", &c.hours, 0, 23)),
                    mono(describe_field("日  ", &c.dom, 1, 31)),
                    mono(format!("月  : {}", c.months.iter().map(|m| MONTH_NAMES[(*m - 1) as usize]).collect::<Vec<_>>().join(", "))),
                    mono(format!(
                        "周  : {}",
                        c.dow
                            .iter()
                            .map(|d| format!("{d}({})", DOW_NAMES[*d as usize]))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )),
                ]));
                let now_ms = host_now_millis() as i64;
                let runs = next_runs(&c, now_ms, 5);
                let mut run_rows = vec![section_title("接下来 5 次执行时间（UTC+8 北京时间）")];
                if runs.is_empty() {
                    run_rows.push(muted("未来约 3 年内没有匹配的执行时间"));
                } else {
                    for r in runs {
                        run_rows.push(mono(r));
                    }
                }
                children.push(card(run_rows));
            }
            Err(e) => {
                children.push(error_line(format!("表达式错误: {e}")));
            }
        }
        scroll_fill(col(
            NodeStyle::default().w_fill().gap(8.0),
            children,
        ))
    }
}

impl CronState {
    pub fn new() -> Self {
        Self {
            rev: 0,
            expr: "*/5 * * * *".into(),
        }
    }
}

#[derive(Default)]
pub struct SqlState {
    rev: u64,
    input: String,
}

fn split_params(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth = 0i32;
    for ch in s.chars() {
        match ch {
            '(' => {
                depth += 1;
                cur.push(ch);
            }
            ')' => {
                depth -= 1;
                cur.push(ch);
            }
            ',' if depth == 0 => {
                out.push(cur.trim().to_string());
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    let last = cur.trim().to_string();
    if !last.is_empty() {
        out.push(last);
    }
    out.iter().filter(|p| !p.is_empty()).cloned().collect()
}

fn sql_literal(param: &str) -> String {
    let t = param.trim();
    if t.eq_ignore_ascii_case("null") {
        return "NULL".into();
    }
    let Some(open) = t.rfind('(') else {
        return t.to_string();
    };
    if !t.ends_with(')') {
        return t.to_string();
    }
    let value = &t[..open];
    let ty = &t[open + 1..t.len() - 1];
    let tl = ty.to_ascii_lowercase();
    if value.eq_ignore_ascii_case("null") {
        return "NULL".into();
    }
    let numeric = [
        "byte", "short", "integer", "int", "long", "biginteger", "bigdecimal", "double", "float", "number",
        "numeric", "decimal", "real",
    ];
    let is_bool = tl == "boolean" || tl == "bool";
    if is_bool {
        return if value.eq_ignore_ascii_case("true") || value == "1" {
            "TRUE".into()
        } else {
            "FALSE".into()
        };
    }
    if numeric.iter().any(|n| tl == *n || tl.ends_with(&format!(".{n}")) || tl.starts_with(n)) {
        return value.to_string();
    }
    format!("'{}'", value.replace('\'', "''"))
}

fn fill_sql(input: &str) -> Result<(String, usize, usize, usize), String> {
    let lines: Vec<&str> = input.lines().collect();
    let prep_idx = lines
        .iter()
        .position(|l| l.contains("Preparing:"))
        .ok_or_else(|| "未找到 Preparing: 行，请粘贴 MyBatis 日志（含 Preparing 与 Parameters）".to_string())?;
    let prep_line = lines[prep_idx];
    let sql = prep_line
        .split_once("Preparing:")
        .map(|(_, s)| s.trim())
        .unwrap_or("")
        .trim_end_matches(';');
    let param_idx = lines
        .iter()
        .skip(prep_idx + 1)
        .position(|l| l.contains("Parameters:"))
        .map(|i| i + prep_idx + 1)
        .or_else(|| {
            lines[..prep_idx]
                .iter()
                .rposition(|l| l.contains("Parameters:"))
        })
        .ok_or_else(|| "未找到 Parameters: 行，无法获取参数值".to_string())?;
    let first = lines[param_idx]
        .split_once("Parameters:")
        .map(|(_, s)| s.trim())
        .unwrap_or("");
    let mut raw_params = String::from(first);
    if param_idx + 1 < lines.len() {
        // 参数较多时 MyBatis 会换行，后续行不以日志前缀开头即视为续行
        let mut k = param_idx + 1;
        while k < lines.len() {
            let l = lines[k].trim();
            if l.is_empty() || l.starts_with("==>") || l.starts_with("<==") || l.starts_with("<===") || l.starts_with("Preparing:") {
                break;
            }
            raw_params.push_str(l);
            k += 1;
        }
    }
    let params = split_params(&raw_params);
    let lits: Vec<String> = params.iter().map(|p| sql_literal(p)).collect();
    let total = lits.len();
    let placeholders = sql.chars().filter(|c| *c == '?').count();
    let mut out = String::with_capacity(sql.len() + total * 8);
    let mut used = 0usize;
    for ch in sql.chars() {
        if ch == '?' && used < lits.len() {
            out.push_str(&lits[used]);
            used += 1;
        } else {
            out.push(ch);
        }
    }
    Ok((out, used, total, placeholders))
}

impl Tool for SqlState {
    fn set_main_input(&mut self, text: &str) -> bool {
        self.input = text.to_string();
        self.rev += 1;
        true
    }

    fn on_action(&mut self, id: &str, _value: Option<&str>, host: &mut WasmPanelHost) {
        if id == "copy_output" {
            match fill_sql(&self.input) {
                Ok((sql, _, _, _)) if !sql.is_empty() => {
                    host.copy_text(sql);
                    host.toast("已复制填充后的 SQL");
                }
                Ok(_) => host.toast("结果为空"),
                Err(e) => host.toast(e),
            }
        }
    }

    fn on_input_change(&mut self, id: &str, value: &str, _host: &mut WasmPanelHost) -> bool {
        if id == "sql_input" {
            self.input = value.to_string();
            return true;
        }
        false
    }

    fn view(&self) -> PanelNode {
        let result = fill_sql(&self.input);
        let (out, status) = match &result {
            Ok((sql, used, total, placeholders)) => (
                sql.clone(),
                if *used == *total && *used == *placeholders {
                    ok_line(format!("已填充 {used} 个参数"))
                } else {
                    error_line(format!(
                        "占位符 {} 个 / 参数 {total} 个，已填充 {used} 个，请检查日志是否完整",
                        placeholders
                    ))
                },
            ),
            Err(e) => (String::new(), error_line(format!("错误: {e}"))),
        };
        col_fill(
            8.0,
            vec![
                row_wrap(vec![
                    section_title("SQL 参数填充"),
                    muted("粘贴 MyBatis 日志中的 Preparing 与 Parameters 行"),
                    spacer(),
                    copy_output_btn(),
                ]),
                area("sql_input", &self.input, self.rev, "==>  Preparing: SELECT * FROM user WHERE id = ? AND name = ?\n==> Parameters: 1(Long), 张三(String)"),
                status,
                output_area("sql_output", out, "填充后的 SQL…"),
            ],
        )
    }
}
