use std::fmt::Write as _;

// ---------------------------------------------------------------------------
// Base64
// ---------------------------------------------------------------------------

pub fn b64_encode(data: &[u8], url_safe: bool) -> String {
    use base64::Engine;
    if url_safe {
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(data)
    } else {
        base64::engine::general_purpose::STANDARD.encode(data)
    }
}

pub fn b64_decode(s: &str) -> Result<Vec<u8>, String> {
    use base64::Engine;
    let cleaned: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if cleaned.is_empty() {
        return Ok(Vec::new());
    }
    let mut std_b64 = cleaned.replace('-', "+").replace('_', "/");
    std_b64.retain(|c| c != '=');
    while std_b64.len() % 4 != 0 {
        std_b64.push('=');
    }
    base64::engine::general_purpose::STANDARD
        .decode(std_b64.as_bytes())
        .map_err(|e| format!("Base64 解码失败: {e}"))
}

// ---------------------------------------------------------------------------
// URL 编解码
// ---------------------------------------------------------------------------

pub fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for b in input.bytes() {
        if b.is_ascii_alphanumeric()
            || matches!(
                b,
                b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
            )
        {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

pub fn url_decode(input: &str) -> Result<String, String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                if i + 2 >= bytes.len() {
                    return Err("不完整的 %XX 转义序列".into());
                }
                let hi = hex_val(bytes[i + 1]).ok_or_else(|| "非法的 %XX 十六进制转义".to_string())?;
                let lo = hex_val(bytes[i + 2]).ok_or_else(|| "非法的 %XX 十六进制转义".to_string())?;
                out.push((hi << 4) | lo);
                i += 3;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).map_err(|_| "URL 解码结果不是有效的 UTF-8".into())
}

fn hex_val(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Hex
// ---------------------------------------------------------------------------

pub fn hex_encode(bytes: &[u8], upper: bool) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        if upper {
            let _ = write!(out, "{b:02X}");
        } else {
            let _ = write!(out, "{b:02x}");
        }
    }
    out
}

pub fn hex_decode(input: &str) -> Result<Vec<u8>, String> {
    let mut s = input.trim().to_string();
    if let Some(rest) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        s = rest.to_string();
    }
    let cleaned: Vec<u8> = s
        .bytes()
        .filter(|b| !b.is_ascii_whitespace() && *b != b',' && *b != b':' && *b != b'-')
        .collect();
    if cleaned.len() % 2 != 0 {
        return Err("十六进制字符数量必须为偶数".into());
    }
    let mut out = Vec::with_capacity(cleaned.len() / 2);
    for chunk in cleaned.chunks_exact(2) {
        let hi = hex_val(chunk[0]).ok_or_else(|| format!("非法十六进制字符: {}", chunk[0] as char))?;
        let lo = hex_val(chunk[1]).ok_or_else(|| format!("非法十六进制字符: {}", chunk[1] as char))?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Unicode 转义
// ---------------------------------------------------------------------------

pub fn unicode_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for c in input.chars() {
        let code = c as u32;
        if code < 0x80 {
            out.push(c);
        } else if code <= 0xFFFF {
            let _ = write!(out, "\\u{code:04X}");
        } else {
            let v = code - 0x10000;
            let hi = 0xD800 + (v >> 10);
            let lo = 0xDC00 + (v & 0x3FF);
            let _ = write!(out, "\\u{hi:04X}\\u{lo:04X}");
        }
    }
    out
}

pub fn unicode_unescape(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\\' && i + 1 < chars.len() && chars[i + 1] == 'u' {
            if i + 2 < chars.len() && chars[i + 2] == '{' {
                if let Some(end) = (i + 3..chars.len().min(i + 10)).find(|&j| chars[j] == '}') {
                    let hex: String = chars[i + 3..end].iter().collect();
                    if let Ok(code) = u32::from_str_radix(&hex, 16)
                        && let Some(ch) = char::from_u32(code)
                    {
                        out.push(ch);
                        i = end + 1;
                        continue;
                    }
                }
            } else if i + 5 < chars.len() {
                let hex: String = chars[i + 2..i + 6].iter().collect();
                if let Ok(hi) = u16::from_str_radix(&hex, 16) {
                    if (0xD800..=0xDBFF).contains(&hi)
                        && i + 11 < chars.len()
                        && chars[i + 6] == '\\'
                        && chars[i + 7] == 'u'
                    {
                        let hex2: String = chars[i + 8..i + 12].iter().collect();
                        if let Ok(lo) = u16::from_str_radix(&hex2, 16)
                            && (0xDC00..=0xDFFF).contains(&lo)
                        {
                            let code = 0x10000 + (((hi as u32 - 0xD800) << 10) | (lo as u32 - 0xDC00));
                            if let Some(ch) = char::from_u32(code) {
                                out.push(ch);
                                i += 12;
                                continue;
                            }
                        }
                    }
                    if !(0xD800..=0xDFFF).contains(&hi)
                        && let Some(ch) = char::from_u32(hi as u32)
                    {
                        out.push(ch);
                        i += 6;
                        continue;
                    }
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

// ---------------------------------------------------------------------------
// HTML 实体
// ---------------------------------------------------------------------------

const NAMED_ENTITIES: &[(&str, char)] = &[
    ("amp", '&'),
    ("lt", '<'),
    ("gt", '>'),
    ("quot", '"'),
    ("apos", '\''),
    ("nbsp", '\u{00A0}'),
    ("copy", '©'),
    ("reg", '®'),
    ("trade", '™'),
    ("hellip", '…'),
    ("mdash", '—'),
    ("ndash", '–'),
    ("laquo", '«'),
    ("raquo", '»'),
    ("ldquo", '“'),
    ("rdquo", '”'),
    ("lsquo", '‘'),
    ("rsquo", '’'),
    ("middot", '·'),
    ("times", '×'),
    ("divide", '÷'),
    ("deg", '°'),
    ("plusmn", '±'),
    ("yen", '¥'),
    ("euro", '€'),
    ("pound", '£'),
    ("cent", '¢'),
    ("sect", '§'),
    ("para", '¶'),
];

pub fn html_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for c in input.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c if (c as u32) >= 0x80 => {
                let _ = write!(out, "&#{};", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

pub fn html_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'&'
            && let Some(semi_rel) = input[i..].find(';')
            && semi_rel <= 12
        {
            let entity = &input[i + 1..i + semi_rel];
            let decoded: Option<char> = if let Some(rest) = entity.strip_prefix("#x").or_else(|| entity.strip_prefix("#X")) {
                u32::from_str_radix(rest, 16).ok().and_then(char::from_u32)
            } else if let Some(rest) = entity.strip_prefix('#') {
                rest.parse::<u32>().ok().and_then(char::from_u32)
            } else {
                NAMED_ENTITIES
                    .iter()
                    .find(|(name, _)| *name == entity)
                    .map(|(_, ch)| *ch)
            };
            if let Some(ch) = decoded {
                out.push(ch);
                i += semi_rel + 1;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

// ---------------------------------------------------------------------------
// 任意精度进制转换（2-64）
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
struct BigNum {
    // 小端 base 1e9
    limbs: Vec<u32>,
}

impl BigNum {
    fn zero() -> Self {
        Self { limbs: Vec::new() }
    }

    fn is_zero(&self) -> bool {
        self.limbs.is_empty()
    }

    fn mul_add_small(&mut self, mul: u32, add: u32) {
        let mut carry = add as u64;
        for limb in &mut self.limbs {
            let v = (*limb as u64) * (mul as u64) + carry;
            *limb = (v % 1_000_000_000) as u32;
            carry = v / 1_000_000_000;
        }
        while carry > 0 {
            self.limbs.push((carry % 1_000_000_000) as u32);
            carry /= 1_000_000_000;
        }
    }

    fn div_rem_small(&mut self, div: u32) -> u32 {
        let mut rem: u64 = 0;
        for limb in self.limbs.iter_mut().rev() {
            let cur = rem * 1_000_000_000 + *limb as u64;
            *limb = (cur / div as u64) as u32;
            rem = cur % div as u64;
        }
        while self.limbs.last() == Some(&0) {
            self.limbs.pop();
        }
        rem as u32
    }
}

fn radix_digits(radix: u32) -> Result<&'static [u8], String> {
    if !(2..=64).contains(&radix) {
        return Err(format!("进制必须在 2-64 之间（当前 {radix}）"));
    }
    if radix <= 36 {
        Ok(b"0123456789abcdefghijklmnopqrstuvwxyz")
    } else if radix == 62 {
        Ok(b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ")
    } else if radix == 64 {
        Ok(b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ+/")
    } else {
        // 37-61 使用 0-9 + 小写 + 大写前缀
        Ok(b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ")
    }
}

pub fn radix_convert(input: &str, from_radix: u32, to_radix: u32) -> Result<String, String> {
    let digits = radix_digits(from_radix)?;
    if to_radix > 62 && to_radix != 64 {
        return Err("目标进制仅支持 2-62 或 64".into());
    }
    if to_radix < 2 {
        return Err("目标进制必须在 2-64 之间".into());
    }
    let out_digits = radix_digits(to_radix)?;
    let mut s: String = input.trim().chars().filter(|c| !c.is_whitespace()).collect();
    if from_radix <= 36 {
        s = s.to_lowercase();
    }
    if let Some(rest) = s.strip_prefix('-') {
        let inner = radix_convert(rest, from_radix, to_radix)?;
        return Ok(format!("-{inner}"));
    }
    let s = s.strip_prefix('+').unwrap_or(&s);
    if s.is_empty() {
        return Ok(String::new());
    }
    let use_digits: &[u8] = if from_radix <= 36 {
        &digits[..from_radix as usize]
    } else if from_radix == 64 {
        digits
    } else {
        &digits[..from_radix as usize]
    };
    let mut num = BigNum::zero();
    for ch in s.chars() {
        let b = ch as u32;
        if b > 127 {
            return Err(format!("非法字符: {ch}"));
        }
        let lower = (b as u8).to_ascii_lowercase();
        let idx = use_digits
            .iter()
            .position(|&d| d == b as u8 || (from_radix <= 36 && d == lower))
            .ok_or_else(|| format!("字符 '{ch}' 不是合法的 {from_radix} 进制数字"))?;
        num.mul_add_small(from_radix, idx as u32);
    }
    if num.is_zero() {
        return Ok("0".to_string());
    }
    let mut out = Vec::new();
    while !num.is_zero() {
        let rem = num.div_rem_small(to_radix) as usize;
        out.push(out_digits[rem] as char);
    }
    out.reverse();
    Ok(out.into_iter().collect())
}

// ---------------------------------------------------------------------------
// 文本差异对比
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DiffKind {
    Same,
    Add,
    Del,
}

#[derive(Clone, Debug)]
pub struct DiffLine {
    pub kind: DiffKind,
    pub text: String,
}

fn lcs_diff<T: PartialEq + Clone>(a: &[T], b: &[T]) -> Vec<(DiffKind, T)> {
    let n = a.len();
    let m = b.len();
    // dp[i][j] = LCS length of a[i..], b[j..]
    let mut dp = vec![0u32; (n + 1) * (m + 1)];
    let stride = m + 1;
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i * stride + j] = if a[i] == b[j] {
                dp[(i + 1) * stride + j + 1] + 1
            } else {
                dp[(i + 1) * stride + j].max(dp[i * stride + j + 1])
            };
        }
    }
    let mut out = Vec::with_capacity(n + m);
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if a[i] == b[j] {
            out.push((DiffKind::Same, a[i].clone()));
            i += 1;
            j += 1;
        } else if dp[(i + 1) * stride + j] >= dp[i * stride + j + 1] {
            out.push((DiffKind::Del, a[i].clone()));
            i += 1;
        } else {
            out.push((DiffKind::Add, b[j].clone()));
            j += 1;
        }
    }
    while i < n {
        out.push((DiffKind::Del, a[i].clone()));
        i += 1;
    }
    while j < m {
        out.push((DiffKind::Add, b[j].clone()));
        j += 1;
    }
    out
}

pub fn diff_lines(left: &str, right: &str) -> Result<Vec<DiffLine>, String> {
    let a: Vec<String> = left.lines().map(|s| s.trim_end_matches('\r').to_string()).collect();
    let b: Vec<String> = right.lines().map(|s| s.trim_end_matches('\r').to_string()).collect();
    if a.len() > 500 || b.len() > 500 {
        return Err("行数超过 500，为避免卡顿请拆分后对比".into());
    }
    let raw = lcs_diff(&a, &b);
    Ok(raw
        .into_iter()
        .map(|(kind, text)| DiffLine { kind, text })
        .collect())
}

pub fn word_diff_text(left: &str, right: &str) -> Result<String, String> {
    let tokenize = |s: &str| -> Vec<String> {
        let mut tokens = Vec::new();
        let mut cur = String::new();
        let mut cur_kind = 0u8;
        for ch in s.chars() {
            let kind = if ch.is_alphanumeric() {
                1
            } else if ch.is_whitespace() {
                2
            } else {
                3
            };
            if kind != cur_kind && !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
            }
            cur_kind = kind;
            cur.push(ch);
        }
        if !cur.is_empty() {
            tokens.push(cur);
        }
        tokens
    };
    let a = tokenize(left);
    let b = tokenize(right);
    if a.len() > 800 || b.len() > 800 {
        return Err("内容过长，请使用「行对比」模式".into());
    }
    let raw = lcs_diff(&a, &b);
    let mut out = String::new();
    for (kind, tok) in raw {
        match kind {
            DiffKind::Same => out.push_str(&tok),
            DiffKind::Del => {
                let _ = write!(out, "[-{}-]", tok.trim_end_matches('\n'));
                if tok.ends_with('\n') {
                    out.push('\n');
                }
            }
            DiffKind::Add => {
                let _ = write!(out, "{{+{}+}}", tok.trim_end_matches('\n'));
                if tok.ends_with('\n') {
                    out.push('\n');
                }
            }
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// 变量名格式转换
// ---------------------------------------------------------------------------

pub fn split_words(input: &str) -> Vec<String> {
    let chars: Vec<char> = input.chars().collect();
    let mut words = Vec::new();
    let mut cur = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if c.is_alphanumeric() {
            if !cur.is_empty() {
                let prev = cur.chars().last().unwrap();
                let next_is_lower = chars.get(i + 1).is_some_and(|n| n.is_lowercase());
                let boundary = (prev.is_lowercase() && c.is_uppercase())
                    || (prev.is_uppercase() && c.is_uppercase() && next_is_lower);
                if boundary {
                    words.push(std::mem::take(&mut cur));
                }
            }
            cur.push(c);
        } else if !cur.is_empty() {
            words.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        words.push(cur);
    }
    words
}

fn cap(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase(),
        None => String::new(),
    }
}

pub fn case_forms(input: &str) -> Vec<(&'static str, String)> {
    let words = split_words(input);
    let lower: Vec<String> = words.iter().map(|w| w.to_lowercase()).collect();
    let camel = {
        let mut s = String::new();
        for (i, w) in lower.iter().enumerate() {
            if i == 0 {
                s.push_str(w);
            } else {
                s.push_str(&cap(w));
            }
        }
        s
    };
    let pascal: String = words.iter().map(|w| cap(w)).collect();
    let snake = lower.join("_");
    let constant = words.iter().map(|w| w.to_uppercase()).collect::<Vec<_>>().join("_");
    let kebab = lower.join("-");
    let dot = lower.join(".");
    let space = lower.join(" ");
    let title = words.iter().map(|w| cap(w)).collect::<Vec<_>>().join(" ");
    let sentence = {
        let mut it = lower.iter();
        let mut s = it.next().map(|w| cap(w)).unwrap_or_default();
        for w in it {
            s.push(' ');
            s.push_str(w);
        }
        s
    };
    vec![
        ("camelCase", camel),
        ("PascalCase", pascal),
        ("snake_case", snake),
        ("CONSTANT_CASE", constant),
        ("kebab-case", kebab),
        ("dot.case", dot),
        ("Title Case", title),
        ("Sentence case", sentence),
        ("lower case", lower.join(" ")),
        ("UPPER CASE", words.iter().map(|w| w.to_uppercase()).collect::<Vec<_>>().join(" ")),
        ("space case", space),
    ]
}

// ---------------------------------------------------------------------------
// 原码 / 反码 / 补码
// ---------------------------------------------------------------------------

pub fn complement_forms(value: i64, bits: u32) -> Result<(String, String, String, String), String> {
    if !(2..=63).contains(&bits) {
        return Err("位宽仅支持 2-63 位".into());
    }
    if bits < 64 {
        let min = -(1i64 << (bits - 1));
        let max = (1i64 << (bits - 1)) - 1;
        if value < min || value > max {
            return Err(format!("数值 {value} 超出 {bits} 位有符号整数范围 [{min}, {max}]"));
        }
    }
    let mask: u64 = if bits >= 64 { u64::MAX } else { (1u64 << bits) - 1 };
    let raw = (value as u64) & mask;
    let group = |s: &str| -> String {
        let mut out = String::new();
        for (i, ch) in s.chars().enumerate() {
            if i > 0 && (s.len() - i) % 4 == 0 {
                out.push(' ');
            }
            out.push(ch);
        }
        out
    };
    let bin = |v: u64| -> String {
        let full = format!("{v:0width$b}", width = bits as usize);
        group(&full)
    };
    let hex_width = (bits as usize).div_ceil(4);
    let hex = format!("{raw:0hex_width$X}");
    if value >= 0 {
        let b = bin(raw);
        Ok((b.clone(), b.clone(), b, hex))
    } else {
        let sign = 1u64 << (bits - 1);
        let mag = if bits >= 64 { 0 } else { ((-value) as u64) & ((1u64 << (bits - 1)) - 1) };
        let orig = sign | mag;
        let ones = sign | ((!mag) & (sign - 1));
        let twos = raw;
        Ok((bin(orig), bin(ones), bin(twos), hex))
    }
}

// ---------------------------------------------------------------------------
// 文本处理
// ---------------------------------------------------------------------------

pub fn stats_text(s: &str) -> String {
    let lines = if s.is_empty() { 0 } else { s.lines().count() };
    format!(
        "字符 {} · 字节 {} · 行 {} · 词 {}",
        s.chars().count(),
        s.len(),
        lines,
        s.split_whitespace().count()
    )
}

pub fn transform_text(input: &str, mode: usize, find: &str, replace: &str) -> String {
    match mode {
        0 => input.to_uppercase(),
        1 => input.to_lowercase(),
        2 => {
            // 首字母大写（句首）
            let mut chars = input.chars();
            match chars.next() {
                Some(c) => c.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase(),
                None => String::new(),
            }
        }
        3 => split_words(input)
            .iter()
            .map(|w| cap(w))
            .collect::<Vec<_>>()
            .join(" "),
        4 => {
            // 行去重（保留首次出现顺序）
            let mut seen = std::collections::HashSet::new();
            input
                .lines()
                .filter(|l| seen.insert(l.to_string()))
                .collect::<Vec<_>>()
                .join("\n")
        }
        5 => {
            // 去重并排序
            let mut set: Vec<&str> = input.lines().collect();
            set.sort_unstable();
            set.dedup();
            set.join("\n")
        }
        6 => input
            .lines()
            .enumerate()
            .map(|(i, l)| format!("{} {}", i + 1, l))
            .collect::<Vec<_>>()
            .join("\n"),
        7 => {
            let mut lines: Vec<&str> = input.lines().collect();
            lines.sort_unstable();
            lines.join("\n")
        }
        8 => {
            let mut lines: Vec<&str> = input.lines().collect();
            lines.sort_unstable_by(|a, b| b.cmp(a));
            lines.join("\n")
        }
        9 => input
            .lines()
            .filter(|l| !l.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
        10 => input
            .lines()
            .map(|l| l.trim())
            .collect::<Vec<_>>()
            .join("\n"),
        11 => input.chars().rev().collect(),
        12 => {
            if find.is_empty() {
                input.to_string()
            } else {
                input.replace(find, replace)
            }
        }
        13 => input
            .chars()
            .map(|c| match c {
                '，' => ',', '。' => '.', '；' => ';', '：' => ':', '？' => '?', '！' => '!',
                '（' => '(', '）' => ')', '【' => '[', '】' => ']', '“' => '"', '”' => '"',
                '‘' => '\'', '’' => '\'', '、' => ',', '《' => '<', '》' => '>', '—' => '-',
                '…' => '.', '～' => '~', '　' => ' ',
                other => other,
            })
            .collect(),
        14 => input
            .chars()
            .map(|c| match c {
                ',' => '，', '.' => '。', ';' => '；', ':' => '：', '?' => '？', '!' => '！',
                '(' => '（', ')' => '）', '[' => '【', ']' => '】', '"' => '“', '\'' => '‘',
                '<' => '《', '>' => '》', '-' => '—', '~' => '～',
                other => other,
            })
            .collect(),
        _ => input.to_string(),
    }
}

// ---------------------------------------------------------------------------
// IPv4 子网计算
// ---------------------------------------------------------------------------

pub struct SubnetInfo {
    pub ip: String,
    pub prefix: u32,
    pub netmask: String,
    pub wildcard: String,
    pub network: String,
    pub broadcast: String,
    pub first_host: String,
    pub last_host: String,
    pub host_count: u64,
    pub total_addrs: u64,
    pub ip_hex: String,
    pub ip_bin: String,
    pub mask_hex: String,
    pub mask_bin: String,
    pub ip_class: String,
}

fn parse_ipv4(s: &str) -> Option<u32> {
    let parts: Vec<&str> = s.trim().split('.').collect();
    if parts.len() != 4 {
        return None;
    }
    let mut v: u32 = 0;
    for p in parts {
        if p.is_empty() || p.len() > 3 || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let n: u32 = p.parse().ok()?;
        if n > 255 {
            return None;
        }
        v = (v << 8) | n;
    }
    Some(v)
}

fn fmt_ipv4(v: u32) -> String {
    format!("{}.{}.{}.{}", (v >> 24) & 255, (v >> 16) & 255, (v >> 8) & 255, v & 255)
}

fn fmt_ip_bin(v: u32) -> String {
    (0..4)
        .map(|i| format!("{:08b}", (v >> (24 - i * 8)) & 255))
        .collect::<Vec<_>>()
        .join(".")
}

pub fn subnet_calc(input: &str) -> Result<SubnetInfo, String> {
    let s = input.trim();
    if s.is_empty() {
        return Err("请输入 CIDR，例如 192.168.1.10/24".into());
    }
    let (ip_part, mask_part) = if let Some((ip, mask)) = s.split_once('/') {
        (ip.trim().to_string(), Some(mask.trim().to_string()))
    } else if let Some((ip, mask)) = s.split_once(char::is_whitespace) {
        (ip.trim().to_string(), Some(mask.trim().to_string()))
    } else {
        (s.to_string(), None)
    };
    let ip = parse_ipv4(&ip_part).ok_or_else(|| format!("非法 IPv4 地址: {ip_part}"))?;
    let prefix: u32 = match mask_part {
        None => 32,
        Some(m) => {
            if m.contains('.') {
                let m_ip = parse_ipv4(&m).ok_or_else(|| format!("非法子网掩码: {m}"))?;
                let inv = !m_ip;
                if (inv & inv.wrapping_add(1)) != 0 {
                    return Err("子网掩码不连续".into());
                }
                m_ip.count_ones()
            } else {
                m.parse::<u32>().map_err(|_| format!("非法前缀长度: {m}"))?
            }
        }
    };
    if prefix > 32 {
        return Err("前缀长度必须在 0-32 之间".into());
    }
    let mask = if prefix == 0 { 0 } else { u32::MAX << (32 - prefix) };
    let wildcard = !mask;
    let network = ip & mask;
    let broadcast = network | wildcard;
    let total = 1u64 << (32 - prefix);
    let (host_count, first_host, last_host) = if prefix >= 31 {
        (0, network, broadcast)
    } else {
        (total - 2, network + 1, broadcast - 1)
    };
    let ip_class = match (ip >> 24) as u8 {
        0..=127 => "A 类",
        128..=191 => "B 类",
        192..=223 => "C 类",
        224..=239 => "D 类（组播）",
        240..=255 => "E 类（保留）",
    };
    Ok(SubnetInfo {
        ip: fmt_ipv4(ip),
        prefix,
        netmask: fmt_ipv4(mask),
        wildcard: fmt_ipv4(wildcard),
        network: fmt_ipv4(network),
        broadcast: fmt_ipv4(broadcast),
        first_host: fmt_ipv4(first_host),
        last_host: fmt_ipv4(last_host),
        host_count,
        total_addrs: total,
        ip_hex: format!("0x{ip:08X}"),
        ip_bin: fmt_ip_bin(ip),
        mask_hex: format!("0x{mask:08X}"),
        mask_bin: fmt_ip_bin(mask),
        ip_class: ip_class.to_string(),
    })
}

// ---------------------------------------------------------------------------
// Flatten JSON -> GET query
// ---------------------------------------------------------------------------

pub fn json_to_query(value: &serde_json::Value) -> String {
    let mut pairs: Vec<String> = Vec::new();
    fn encode_key(key: &str) -> String {
        url_encode(key).replace("%5B", "[").replace("%5D", "]")
    }
    fn walk(prefix: &str, v: &serde_json::Value, out: &mut Vec<String>) {
        match v {
            serde_json::Value::Object(map) => {
                for (k, val) in map {
                    let key = if prefix.is_empty() {
                        k.clone()
                    } else {
                        format!("{prefix}.{k}")
                    };
                    walk(&key, val, out);
                }
            }
            serde_json::Value::Array(arr) => {
                for (i, val) in arr.iter().enumerate() {
                    let key = if prefix.is_empty() {
                        format!("[{i}]")
                    } else {
                        format!("{prefix}[{i}]")
                    };
                    walk(&key, val, out);
                }
            }
            serde_json::Value::Null => {
                out.push(format!("{}=", encode_key(prefix)));
            }
            serde_json::Value::Bool(b) => {
                out.push(format!("{}={}", encode_key(prefix), b));
            }
            serde_json::Value::Number(n) => {
                out.push(format!("{}={}", encode_key(prefix), n));
            }
            serde_json::Value::String(s) => {
                out.push(format!("{}={}", encode_key(prefix), url_encode(s)));
            }
        }
    }
    walk("", value, &mut pairs);
    pairs.join("&")
}

pub fn query_to_json(query: &str) -> Result<serde_json::Value, String> {
    let trimmed = query.trim().trim_start_matches('?');
    if trimmed.is_empty() {
        return Ok(serde_json::Value::Object(Default::default()));
    }
    let mut map = serde_json::Map::new();
    for pair in trimmed.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (raw_k, raw_v) = pair.split_once('=').unwrap_or((pair, ""));
        let k = url_decode(&raw_k.replace('+', " "))?;
        let v = url_decode(&raw_v.replace('+', " "))?;
        map.insert(k, serde_json::Value::String(v));
    }
    Ok(serde_json::Value::Object(map))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_base64_roundtrip() {
        let enc = b64_encode("你好, DevBox!".as_bytes(), false);
        let dec = b64_decode(&enc).unwrap();
        assert_eq!(String::from_utf8(dec).unwrap(), "你好, DevBox!");
        let url = b64_encode(&[0xfb, 0xff, 0xfe], true);
        assert!(!url.contains('+') && !url.contains('/') && !url.contains('='));
        assert_eq!(b64_decode(&url).unwrap(), vec![0xfb, 0xff, 0xfe]);
    }

    #[test]
    fn test_url_codec() {
        let enc = url_encode("a b/中文?x=1&y=2");
        assert_eq!(enc, "a%20b%2F%E4%B8%AD%E6%96%87%3Fx%3D1%26y%3D2");
        assert_eq!(url_decode(&enc).unwrap(), "a b/中文?x=1&y=2");
        assert!(url_decode("%2").is_err());
    }

    #[test]
    fn test_hex_codec() {
        assert_eq!(hex_encode("Hi中".as_bytes(), false), "4869e4b8ad");
        assert_eq!(String::from_utf8(hex_decode("48 69 e4 b8 ad").unwrap()).unwrap(), "Hi中");
        assert!(hex_decode("abc").is_err());
    }

    #[test]
    fn test_unicode_codec() {
        let esc = unicode_escape("Hello 世界 😀");
        assert_eq!(esc, "Hello \\u4E16\\u754C \\uD83D\\uDE00");
        assert_eq!(unicode_unescape(&esc), "Hello 世界 😀");
        assert_eq!(unicode_unescape("x\\u{4E16}y"), "x世y");
    }

    #[test]
    fn test_html_codec() {
        let enc = html_encode("<a href=\"x\">中&</a>");
        assert_eq!(enc, "&lt;a href=&quot;x&quot;&gt;&#20013;&amp;&lt;/a&gt;");
        assert_eq!(html_decode(&enc), "<a href=\"x\">中&</a>");
        assert_eq!(html_decode("&lt;&#x4E16;&nbsp;&copy;"), "<世\u{00A0}©");
    }

    #[test]
    fn test_radix() {
        assert_eq!(radix_convert("255", 10, 16).unwrap(), "ff");
        assert_eq!(radix_convert("ff", 16, 2).unwrap(), "11111111");
        assert_eq!(radix_convert("-ff", 16, 10).unwrap(), "-255");
        let big = "123456789012345678901234567890";
        let hex = radix_convert(big, 10, 16).unwrap();
        assert_eq!(radix_convert(&hex, 16, 10).unwrap(), big);
        assert!(radix_convert("2", 2, 10).is_err());
        assert!(radix_convert("10", 10, 99).is_err());
    }

    #[test]
    fn test_diff() {
        let d = diff_lines("a\nb\nc", "a\nx\nc").unwrap();
        let kinds: Vec<DiffKind> = d.iter().map(|l| l.kind).collect();
        assert!(kinds.contains(&DiffKind::Del) && kinds.contains(&DiffKind::Add));
        let w = word_diff_text("hello world", "hello rust").unwrap();
        assert!(w.contains("[-world-]") && w.contains("{+rust+}"));
    }

    #[test]
    fn test_case_forms() {
        let forms = case_forms("helloWorld_test-name");
        let get = |k: &str| forms.iter().find(|(n, _)| *n == k).unwrap().1.clone();
        assert_eq!(get("camelCase"), "helloWorldTestName");
        assert_eq!(get("PascalCase"), "HelloWorldTestName");
        assert_eq!(get("snake_case"), "hello_world_test_name");
        assert_eq!(get("CONSTANT_CASE"), "HELLO_WORLD_TEST_NAME");
        assert_eq!(get("kebab-case"), "hello-world-test-name");
        let forms2 = case_forms("HTTPServerResponse");
        let get2 = |k: &str| forms2.iter().find(|(n, _)| *n == k).unwrap().1.clone();
        assert_eq!(get2("snake_case"), "http_server_response");
    }

    #[test]
    fn test_complement() {
        let (o, ones, twos, hex) = complement_forms(-5, 8).unwrap();
        assert_eq!(o, "1000 0101");
        assert_eq!(ones, "1111 1010");
        assert_eq!(twos, "1111 1011");
        assert_eq!(hex, "FB");
        let (o, _, _, _) = complement_forms(5, 8).unwrap();
        assert_eq!(o, "0000 0101");
        assert!(complement_forms(200, 8).is_err());
    }

    #[test]
    fn test_subnet() {
        let info = subnet_calc("192.168.1.10/24").unwrap();
        assert_eq!(info.network, "192.168.1.0");
        assert_eq!(info.broadcast, "192.168.1.255");
        assert_eq!(info.netmask, "255.255.255.0");
        assert_eq!(info.host_count, 254);
        let info2 = subnet_calc("10.0.0.5 255.255.0.0").unwrap();
        assert_eq!(info2.prefix, 16);
        assert!(subnet_calc("999.1.1.1/24").is_err());
        assert!(subnet_calc("1.2.3.4/33").is_err());
    }

    #[test]
    fn test_query_json() {
        let q = query_to_json("?a=1&b=%E4%B8%AD%E6%96%87").unwrap();
        assert_eq!(q["b"], "中文");
        let v: serde_json::Value = serde_json::from_str(r#"{"a":1,"b":"hi there","c":[1,2]}"#).unwrap();
        let query = json_to_query(&v);
        assert!(query.contains("a=1") && query.contains("b=hi%20there") && query.contains("c[0]=1"));
    }

    #[test]
    fn test_transform() {
        assert_eq!(transform_text("a\nb\na", 4, "", ""), "a\nb");
        assert_eq!(transform_text("b\na", 7, "", ""), "a\nb");
        assert_eq!(transform_text("hello", 0, "", ""), "HELLO");
        assert_eq!(transform_text("a-b", 12, "-", "+"), "a+b");
        assert_eq!(transform_text("你好，世界！", 13, "", ""), "你好,世界!");
    }
}
