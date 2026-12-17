use crate::tools::Tool;
use crate::ui::*;
use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime};
use rtools_plugin_sdk::panel::{NodeStyle, PanelNode, col, row};
use rtools_plugin_sdk::wasm::{WasmPanelHost, host_now_millis};

const OFFSETS: &[(i32, &str)] = &[
    (8, "UTC+8 北京"),
    (0, "UTC+0 伦敦"),
    (9, "UTC+9 东京"),
    (7, "UTC+7 曼谷"),
    (5, "UTC+5 卡拉奇"),
    (-3, "UTC-3 圣保罗"),
    (-5, "UTC-5 纽约"),
    (-8, "UTC-8 洛杉矶"),
];

const WEEKDAYS: &[&str] = &["周一", "周二", "周三", "周四", "周五", "周六", "周日"];

#[derive(Default)]
pub struct TimeState {
    ts_input: String,
    dt_input: String,
    calc_start: String,
    calc_end: String,
    rev: u64,
    offset_idx: usize,
}

fn fmt_local(ms: i64, offset_h: i32, with_weekday: bool) -> String {
    let shifted = ms + offset_h as i64 * 3_600_000;
    match DateTime::from_timestamp_millis(shifted) {
        Some(d) => {
            let base = d.format("%Y-%m-%d %H:%M:%S%.3f").to_string();
            if with_weekday {
                let wd = WEEKDAYS[d.weekday().num_days_from_monday() as usize];
                format!("{base} {wd}")
            } else {
                base
            }
        }
        None => "时间超出可表示范围".into(),
    }
}

fn fmt_local_seconds(ms: i64, offset_h: i32) -> String {
    let shifted = ms + offset_h as i64 * 3_600_000;
    match DateTime::from_timestamp_millis(shifted) {
        Some(d) => d.format("%Y-%m-%d %H:%M:%S").to_string(),
        None => "时间超出可表示范围".into(),
    }
}

fn fmt_utc_seconds(secs: i64) -> String {
    match DateTime::from_timestamp(secs, 0) {
        Some(d) => d.format("%Y-%m-%d %H:%M:%S UTC").to_string(),
        None => "时间超出可表示范围".into(),
    }
}

fn parse_timestamp_ms(s: &str) -> Result<i64, String> {
    let t = s.trim();
    if t.is_empty() {
        return Ok(-1);
    }
    let negative = t.starts_with('-');
    let digits = t.trim_start_matches(['-', '+']);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err("时间戳必须是纯数字（秒级 10 位或毫秒级 13 位）".into());
    }
    let v: i64 = digits.parse().map_err(|_| "时间戳数值过大".to_string())?;
    let v = if negative { -v } else { v };
    if digits.len() <= 10 {
        Ok(v * 1000)
    } else if digits.len() <= 13 {
        Ok(v)
    } else {
        Err("时间戳位数过多（支持 10 位秒级或 13 位毫秒级）".into())
    }
}

fn parse_local_dt(s: &str, offset_h: i32) -> Option<i64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    for fmt in [
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
        "%Y/%m/%d %H:%M:%S",
        "%Y/%m/%d %H:%M",
    ] {
        if let Ok(ndt) = NaiveDateTime::parse_from_str(s, fmt) {
            return Some(ndt.and_utc().timestamp_millis() - offset_h as i64 * 3_600_000);
        }
    }
    if let Ok(d) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        return Some(d.and_hms_opt(0, 0, 0)?.and_utc().timestamp_millis() - offset_h as i64 * 3_600_000);
    }
    None
}

fn relative_time(ms: i64, now_ms: i64) -> String {
    let diff = now_ms - ms;
    let abs = diff.unsigned_abs();
    let (num, unit) = if abs < 60_000 {
        (abs as f64 / 1000.0, "秒")
    } else if abs < 3_600_000 {
        (abs as f64 / 60_000.0, "分钟")
    } else if abs < 86_400_000 {
        (abs as f64 / 3_600_000.0, "小时")
    } else if abs < 86_400_000 * 30 {
        (abs as f64 / 86_400_000.0, "天")
    } else if abs < 86_400_000 * 365 {
        (abs as f64 / (86_400_000.0 * 30.0), "个月")
    } else {
        (abs as f64 / (86_400_000.0 * 365.0), "年")
    };
    let num_str = if (num - num.round()).abs() < 0.05 {
        format!("{:.0}", num.round())
    } else {
        format!("{num:.1}")
    };
    if diff >= 0 {
        format!("{num_str} {unit}前")
    } else {
        format!("{num_str} {unit}后")
    }
}

fn fmt_duration(total_ms: i64) -> String {
    let sign = if total_ms < 0 { "-" } else { "" };
    let abs = total_ms.unsigned_abs();
    let ms = abs % 1000;
    let total_s = abs / 1000;
    let s = total_s % 60;
    let total_m = total_s / 60;
    let m = total_m % 60;
    let total_h = total_m / 60;
    let h = total_h % 24;
    let d = total_h / 24;
    format!("{sign}{d} 天 {h} 小时 {m} 分 {s} 秒 {ms} 毫秒（共 {sign}{} 秒）", total_s)
}

impl Tool for TimeState {
    fn set_main_input(&mut self, text: &str) -> bool {
        self.ts_input = text.to_string();
        self.rev += 1;
        true
    }

    fn on_input_change(&mut self, id: &str, value: &str, _host: &mut WasmPanelHost) -> bool {
        match id {
            "time_ts" => {
                self.ts_input = value.to_string();
                true
            }
            "time_offset" => {
                self.offset_idx = value.parse().unwrap_or(0).min(OFFSETS.len() - 1);
                true
            }
            "time_dt" => {
                self.dt_input = value.to_string();
                true
            }
            "time_calc_start" => {
                self.calc_start = value.to_string();
                true
            }
            "time_calc_end" => {
                self.calc_end = value.to_string();
                true
            }
            _ => false,
        }
    }

    fn on_tick(&mut self, _host: &mut WasmPanelHost) -> bool {
        true
    }

    fn view(&self) -> PanelNode {
        let now_ms = host_now_millis() as i64;
        let offset_h = OFFSETS[self.offset_idx.min(OFFSETS.len() - 1)].0;
        let now_sec = now_ms / 1000;
        let offset_options: Vec<String> = OFFSETS.iter().map(|(_, n)| n.to_string()).collect();

        let now_card = card(vec![
            row_wrap(vec![
                section_title("当前时间"),
                spacer(),
                copy_btn_id("copy", "复制秒级", Some(now_sec.to_string())),
                copy_btn_id("copy", "复制毫秒", Some(now_ms.to_string())),
            ]),
            mono(format!("{}（{}）", fmt_local(now_ms, offset_h, true), OFFSETS[self.offset_idx].1)),
            muted(format!("Unix 秒: {now_sec}  ·  毫秒: {now_ms}")),
        ]);

        let ts_result = match parse_timestamp_ms(&self.ts_input) {
            Ok(-1) => muted("输入时间戳后自动转换（支持秒级 / 毫秒级）"),
            Ok(ms) => mono(format!(
                "{}  ·  {}",
                fmt_local(ms, offset_h, true),
                relative_time(ms, now_ms)
            )),
            Err(e) => error_line(e),
        };
        let ts_card = card(vec![
            section_title("时间戳 → 日期时间"),
            row_wrap(vec![
                input("time_ts", &self.ts_input, self.rev, "秒级 10 位或毫秒 13 位，如 1765860000"),
                select("time_offset", self.offset_idx, &offset_options, Some(118.0)),
            ]),
            ts_result,
        ]);

        let dt_result = match parse_local_dt(&self.dt_input, offset_h) {
            None => muted("输入日期时间后自动转换为时间戳（按所选时区）"),
            Some(ms) => col(
                NodeStyle::default().w_fill().gap(4.0),
                vec![
                    row_wrap(vec![
                        muted("秒级"),
                        mono((ms / 1000).to_string()),
                        copy_btn((ms / 1000).to_string()),
                        spacer(),
                        muted("毫秒级"),
                        mono(ms.to_string()),
                        copy_btn(ms.to_string()),
                    ]),
                    muted(format!("{}", fmt_local(ms, offset_h, true))),
                ],
            ),
        };
        let dt_card = card(vec![
            section_title("日期时间 → 时间戳"),
            input("time_dt", &self.dt_input, self.rev, "例如 2026-12-17 12:30:00 或 2026-12-17"),
            dt_result,
        ]);

        let calc_result = match (
            parse_local_dt(&self.calc_start, offset_h),
            parse_local_dt(&self.calc_end, offset_h),
        ) {
            (Some(a), Some(b)) => mono(fmt_duration(b - a)),
            (None, _) | (_, None) => muted("输入开始与结束时间后自动计算差值"),
        };
        let calc_card = card(vec![
            section_title("时间计算器（两日期差值）"),
            row_wrap(vec![
                input("time_calc_start", &self.calc_start, self.rev, "开始：2026-01-01 00:00:00"),
                input("time_calc_end", &self.calc_end, self.rev, "结束：2026-01-02 00:00:00"),
            ]),
            calc_result,
        ]);

        scroll_fill(col(
            NodeStyle::default().w_fill().gap(8.0),
            vec![now_card, ts_card, dt_card, calc_card],
        ))
    }
}

impl TimeState {
    #[allow(dead_code)]
    fn _unused(&self) -> String {
        let _ = row;
        fmt_local_seconds(0, 8);
        fmt_utc_seconds(0);
        String::new()
    }
}
