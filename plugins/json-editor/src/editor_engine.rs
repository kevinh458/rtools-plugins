use serde_json::Value;
use std::ops::Range;

/// Result of a programmatic editor action (Enter / Tab / Auto-close / Backspace pair).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEditOp {
    pub range: Range<usize>,
    pub replacement: String,
    pub new_caret: usize,
}

/// Computes smart Enter behavior matching Monaco / CodeMirror / uTools JSON Editor:
/// - `{|}` or `[|]` -> expands into 3 lines with caret on the middle indented line (`{\n  |\n}`)
/// - After `{` or `[` -> newline + `base_indent + indent_unit`
/// - Normal line -> newline + `base_indent`
pub fn compute_smart_enter(
    text: &str,
    sel_start: usize,
    sel_end: usize,
    indent_spaces: usize,
) -> TextEditOp {
    let start = clamp_char_boundary(text, sel_start.min(sel_end));
    let end = clamp_char_boundary(text, sel_start.max(sel_end));
    let indent_unit = " ".repeat(indent_spaces.max(2));

    let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
    let line_prefix = &text[line_start..start];
    let base_indent: String = line_prefix
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect();

    let before_non_ws = text[line_start..start].trim_end_matches([' ', '\t']);
    let after_non_ws = text[end..].trim_start_matches([' ', '\t']);

    let prev_opener = before_non_ws.chars().next_back();
    let next_closer = after_non_ws.chars().next();

    let between_pair = matches!(
        (prev_opener, next_closer),
        (Some('{'), Some('}')) | (Some('['), Some(']'))
    );

    if between_pair {
        // Also swallow any stray horizontal spaces between `{` and `}` so formatting stays crisp
        let trailing_spaces_len = text[end..].len() - after_non_ws.len();
        let replace_end = end + trailing_spaces_len;
        let inner_indent = format!("{base_indent}{indent_unit}");
        let replacement = format!("\n{inner_indent}\n{base_indent}");
        let new_caret = start + 1 + inner_indent.len();
        return TextEditOp {
            range: start..replace_end,
            replacement,
            new_caret,
        };
    }

    let opens_block = matches!(prev_opener, Some('{') | Some('['));
    let next_indent = if opens_block {
        format!("{base_indent}{indent_unit}")
    } else {
        base_indent
    };
    let replacement = format!("\n{next_indent}");
    let new_caret = start + replacement.len();
    TextEditOp {
        range: start..end,
        replacement,
        new_caret,
    }
}

/// Computes Tab or Shift+Tab indentation for the current caret or multi-line selection.
pub fn compute_smart_tab(
    text: &str,
    sel_start: usize,
    sel_end: usize,
    indent_spaces: usize,
    outdent: bool,
) -> Option<TextEditOp> {
    let start = clamp_char_boundary(text, sel_start.min(sel_end));
    let end = clamp_char_boundary(text, sel_start.max(sel_end));
    let indent_unit = " ".repeat(indent_spaces.max(2));

    if !outdent && start == end {
        return Some(TextEditOp {
            range: start..end,
            replacement: indent_unit.clone(),
            new_caret: start + indent_unit.len(),
        });
    }

    let block_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
    let block_end = text[end..]
        .find('\n')
        .map_or(text.len(), |off| end + off);
    let block = &text[block_start..block_end];

    let mut out = String::with_capacity(block.len() + 16);
    let mut changed = false;
    for (idx, line) in block.split('\n').enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        if outdent {
            if let Some(stripped) = line.strip_prefix(&indent_unit) {
                out.push_str(stripped);
                changed = true;
            } else if let Some(stripped) = line.strip_prefix('\t') {
                out.push_str(stripped);
                changed = true;
            } else {
                let lead_spaces = line.bytes().take_while(|&b| b == b' ').count();
                let remove = lead_spaces.min(indent_spaces);
                if remove > 0 {
                    out.push_str(&line[remove..]);
                    changed = true;
                } else {
                    out.push_str(line);
                }
            }
        } else {
            out.push_str(&indent_unit);
            out.push_str(line);
            changed = true;
        }
    }

    if !changed {
        return None;
    }

    let new_caret = block_start + out.len();
    Some(TextEditOp {
        range: block_start..block_end,
        replacement: out,
        new_caret,
    })
}

/// Post-processes a single-character typing or Backspace edit to provide VS Code / Monaco UX:
/// - Auto-closes `{` -> `{}`, `[` -> `[]`, `"` -> `""`
/// - Skips over existing closing `}`, `]`, `"` instead of duplicating
/// - Deletes matching closing partner on Backspace inside `{}`, `[]`, `""`
pub fn compute_post_edit_pair_op(
    prev: &str,
    cur: &str,
    cur_caret: usize,
) -> Option<TextEditOp> {
    let caret = clamp_char_boundary(cur, cur_caret);

    // Case 1: Single ASCII character inserted right before `caret`
    if cur.len() == prev.len() + 1 && caret >= 1 {
        let ins_pos = caret - 1;
        if cur.is_char_boundary(ins_pos)
            && prev.is_char_boundary(ins_pos)
            && prev[..ins_pos] == cur[..ins_pos]
            && prev[ins_pos..] == cur[caret..]
        {
            let inserted = cur.as_bytes()[ins_pos];
            let next_byte = cur.as_bytes().get(caret).copied();
            let in_str_before = is_inside_json_string(prev, ins_pos);

            match inserted {
                b'{' if !in_str_before && can_auto_close_after(next_byte) => {
                    return Some(TextEditOp {
                        range: caret..caret,
                        replacement: "}".to_string(),
                        new_caret: caret,
                    });
                }
                b'[' if !in_str_before && can_auto_close_after(next_byte) => {
                    return Some(TextEditOp {
                        range: caret..caret,
                        replacement: "]".to_string(),
                        new_caret: caret,
                    });
                }
                b'"' => {
                    let escaped = is_escaped_at(prev, ins_pos);
                    if !escaped {
                        // Skip-over when typing `"` directly before an existing `"`
                        if next_byte == Some(b'"') && in_str_before {
                            return Some(TextEditOp {
                                range: caret..caret + 1,
                                replacement: String::new(),
                                new_caret: caret,
                            });
                        }
                        if !in_str_before && can_auto_close_quote_after(next_byte) {
                            return Some(TextEditOp {
                                range: caret..caret,
                                replacement: "\"".to_string(),
                                new_caret: caret,
                            });
                        }
                    }
                }
                b'}' | b']' if !in_str_before && next_byte == Some(inserted) => {
                    // Skip-over existing closing bracket
                    return Some(TextEditOp {
                        range: caret..caret + 1,
                        replacement: String::new(),
                        new_caret: caret,
                    });
                }
                _ => {}
            }
        }
    }

    // Case 2: Single ASCII character deleted at `caret` via Backspace
    if prev.len() == cur.len() + 1
        && cur.is_char_boundary(caret)
        && prev.is_char_boundary(caret)
        && prev.is_char_boundary(caret + 1)
        && prev[..caret] == cur[..caret]
        && prev[caret + 1..] == cur[caret..]
    {
        let deleted = prev.as_bytes()[caret];
        let next_byte = cur.as_bytes().get(caret).copied();
        let paired = matches!(
            (deleted, next_byte),
            (b'{', Some(b'}')) | (b'[', Some(b']')) | (b'"', Some(b'"'))
        );
        if paired {
            return Some(TextEditOp {
                range: caret..caret + 1,
                replacement: String::new(),
                new_caret: caret,
            });
        }
    }

    None
}

fn can_auto_close_after(next: Option<u8>) -> bool {
    matches!(
        next,
        None | Some(b' ' | b'\t' | b'\n' | b'\r' | b',' | b'}' | b']')
    )
}

fn can_auto_close_quote_after(next: Option<u8>) -> bool {
    matches!(
        next,
        None | Some(b' ' | b'\t' | b'\n' | b'\r' | b',' | b':' | b'}' | b']')
    )
}

fn is_escaped_at(text: &str, pos: usize) -> bool {
    let bytes = text.as_bytes();
    let mut backslashes = 0usize;
    let mut i = pos;
    while i > 0 && bytes[i - 1] == b'\\' {
        backslashes += 1;
        i -= 1;
    }
    backslashes % 2 == 1
}

fn is_inside_json_string(text: &str, pos: usize) -> bool {
    let bytes = text.as_bytes();
    let limit = pos.min(bytes.len());
    let mut in_str = false;
    let mut escaped = false;
    for &b in &bytes[..limit] {
        if in_str {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_str = false;
            }
        } else if b == b'"' {
            in_str = true;
        }
    }
    in_str
}

/// Finds the matching `{`/`}` or `[`/`]` bracket pair at or immediately before `caret`.
/// Completely ignores brackets inside JSON string literals.
pub fn find_matching_bracket(text: &str, caret: usize) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return None;
    }

    // Build string-aware token table of structural brackets
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    let mut stack: Vec<(u8, usize)> = Vec::new();
    let mut in_str = false;
    let mut escaped = false;

    for (i, &b) in bytes.iter().enumerate() {
        if in_str {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'{' | b'[' => stack.push((b, i)),
            b'}' => {
                if let Some((b'{', open_idx)) = stack.pop() {
                    pairs.push((open_idx, i));
                }
            }
            b']' => {
                if let Some((b'[', open_idx)) = stack.pop() {
                    pairs.push((open_idx, i));
                }
            }
            _ => {}
        }
    }

    let check_positions = [caret.checked_sub(1), Some(caret)];
    for opt_pos in check_positions {
        let Some(pos) = opt_pos else { continue };
        for &(open, close) in &pairs {
            if pos == open || pos == close {
                return Some((open, close));
            }
        }
    }
    None
}

/// Describes a line's folding affordance shown in the line-number gutter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineFoldKind {
    None,
    /// Multi-line `{ ... }` or `[ ... ]` starting on this line (shows `⌄`).
    Expanded { open_byte: usize, close_byte: usize },
    /// Single-line compacted `{...}` or `[...]` on this line (shows `›`).
    Collapsed { open_byte: usize, close_byte: usize },
}

/// Scans every line of `text` to compute fold chevrons for the gutter.
pub fn compute_line_folds(text: &str) -> Vec<LineFoldKind> {
    let bytes = text.as_bytes();
    let mut line_starts = vec![0usize];
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'\n' {
            line_starts.push(i + 1);
        }
    }
    let line_count = line_starts.len();
    let mut folds = vec![LineFoldKind::None; line_count];

    // Collect all matched structural bracket pairs (string-aware)
    let mut stack: Vec<(u8, usize)> = Vec::new();
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    let mut in_str = false;
    let mut escaped = false;
    for (i, &b) in bytes.iter().enumerate() {
        if in_str {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'{' | b'[' => stack.push((b, i)),
            b'}' => {
                if let Some((b'{', open)) = stack.pop() {
                    pairs.push((open, i));
                }
            }
            b']' => {
                if let Some((b'[', open)) = stack.pop() {
                    pairs.push((open, i));
                }
            }
            _ => {}
        }
    }

    // Sort by open_byte ascending so outer container on a line wins
    pairs.sort_by_key(|&(open, _)| open);

    for (open, close) in pairs {
        let start_line = line_index_for_byte(&line_starts, open);
        let end_line = line_index_for_byte(&line_starts, close);
        if folds[start_line] != LineFoldKind::None {
            continue;
        }
        if end_line > start_line {
            folds[start_line] = LineFoldKind::Expanded {
                open_byte: open,
                close_byte: close,
            };
        } else if close > open + 1 && !text[open + 1..close].trim().is_empty() {
            folds[start_line] = LineFoldKind::Collapsed {
                open_byte: open,
                close_byte: close,
            };
        }
    }

    folds
}

/// Losslessly toggles folding for a single line's `{...}` or `[...]` JSON block:
/// - `Expanded` -> compacts that block into a clean single line
/// - `Collapsed` -> pretty-expands that block respecting the line's base indentation
pub fn toggle_fold_on_line(text: &str, line_idx: usize, indent_spaces: usize) -> Option<String> {
    let folds = compute_line_folds(text);
    let kind = *folds.get(line_idx)?;
    match kind {
        LineFoldKind::None => None,
        LineFoldKind::Expanded {
            open_byte,
            close_byte,
        } => {
            let slice = &text[open_byte..=close_byte];
            let val = serde_json::from_str::<Value>(slice).ok()?;
            let compact = serde_json::to_string(&val).ok()?;
            let mut out = String::with_capacity(text.len());
            out.push_str(&text[..open_byte]);
            out.push_str(&compact);
            out.push_str(&text[close_byte + 1..]);
            Some(out)
        }
        LineFoldKind::Collapsed {
            open_byte,
            close_byte,
        } => {
            let slice = &text[open_byte..=close_byte];
            let val = serde_json::from_str::<Value>(slice).ok()?;
            let pretty = format_value_with_indent(&val, indent_spaces)?;
            let line_start = text[..open_byte].rfind('\n').map_or(0, |i| i + 1);
            let base_indent: String = text[line_start..open_byte]
                .chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .collect();
            let indented = pretty
                .lines()
                .enumerate()
                .map(|(i, l)| {
                    if i == 0 {
                        l.to_string()
                    } else {
                        format!("{base_indent}{l}")
                    }
                })
                .collect::<Vec<_>>()
                .join("\n");
            let mut out = String::with_capacity(text.len() + indented.len());
            out.push_str(&text[..open_byte]);
            out.push_str(&indented);
            out.push_str(&text[close_byte + 1..]);
            Some(out)
        }
    }
}

/// Folds all depth-1 containers into single lines (uTools `⤓ 全部折叠` behavior).
pub fn fold_depth_one(val: &Value, indent_spaces: usize) -> String {
    let pad = " ".repeat(indent_spaces.max(2));
    match val {
        Value::Object(map) if !map.is_empty() => {
            let mut out = String::from("{\n");
            let len = map.len();
            for (i, (k, v)) in map.iter().enumerate() {
                let ks = serde_json::to_string(k).unwrap_or_default();
                let vs = serde_json::to_string(v).unwrap_or_default();
                let comma = if i + 1 < len { "," } else { "" };
                out.push_str(&format!("{pad}{ks}: {vs}{comma}\n"));
            }
            out.push('}');
            out
        }
        Value::Array(arr) if !arr.is_empty() => {
            let mut out = String::from("[\n");
            let len = arr.len();
            for (i, v) in arr.iter().enumerate() {
                let vs = serde_json::to_string(v).unwrap_or_default();
                let comma = if i + 1 < len { "," } else { "" };
                out.push_str(&format!("{pad}{vs}{comma}\n"));
            }
            out.push(']');
            out
        }
        _ => format_value_with_indent(val, indent_spaces).unwrap_or_else(|| val.to_string()),
    }
}

pub fn format_value_with_indent(val: &Value, indent_spaces: usize) -> Option<String> {
    if indent_spaces == 2 {
        serde_json::to_string_pretty(val).ok()
    } else {
        let indent = " ".repeat(indent_spaces.max(2));
        let mut buf = Vec::new();
        let formatter = serde_json::ser::PrettyFormatter::with_indent(indent.as_bytes());
        let mut ser = serde_json::Serializer::with_formatter(&mut buf, formatter);
        serde::Serialize::serialize(val, &mut ser)
            .ok()
            .and_then(|()| String::from_utf8(buf).ok())
    }
}

/// Loose JSON / JSON5 repair parser (inspired by GitHub uTools JSON editors & jsonrepair):
/// - Unwraps double-encoded / escaped JSON strings (`"{\"a\":1}"` or `{\"a\":1}`)
/// - Strips `//` line comments and `/* ... */` block comments (string-aware)
/// - Converts single-quoted strings `'abc'` to `"abc"`
/// - Quotes unquoted JS object keys `{ foo: 1, bar_2: 'x' }`
/// - Removes trailing commas before `}` or `]`
/// - Replaces bare `undefined` / `NaN` with `null`
pub fn repair_and_parse_json(raw: &str) -> Result<(Value, bool), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("输入内容为空".to_string());
    }

    // 1. Direct strict JSON parse (and unwrap JSON-encoded-inside-string)
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        if let Value::String(ref inner) = v {
            let it = inner.trim();
            if (it.starts_with('{') || it.starts_with('['))
                && let Ok(parsed_inner) = serde_json::from_str::<Value>(it)
            {
                return Ok((parsed_inner, true));
            }
        }
        return Ok((v, false));
    }

    // 2. Unquoted escaped JSON like `{\"code\":200}`
    if trimmed.contains("\\\"") {
        let wrapped = format!("\"{trimmed}\"");
        if let Ok(unescaped) = serde_json::from_str::<String>(&wrapped)
            && let Ok(v) = serde_json::from_str::<Value>(unescaped.trim())
        {
            return Ok((v, true));
        }
    }

    // 3. JSON5 / JS object literal repair pipeline
    let cleaned = repair_loose_json_text(trimmed);
    if let Ok(v) = serde_json::from_str::<Value>(&cleaned) {
        return Ok((v, true));
    }

    serde_json::from_str::<Value>(trimmed)
        .map(|v| (v, false))
        .map_err(|e| format!("第 {} 行 第 {} 列: {e}", e.line(), e.column()))
}

fn repair_loose_json_text(input: &str) -> String {
    // Pass 1: Strip comments + convert single-quoted strings to double-quoted strings
    let chars: Vec<char> = input.chars().collect();
    let len = chars.len();
    let mut pass1 = String::with_capacity(input.len() + 32);
    let mut i = 0usize;

    while i < len {
        let c = chars[i];
        if c == '"' {
            pass1.push('"');
            i += 1;
            while i < len {
                let sc = chars[i];
                pass1.push(sc);
                i += 1;
                if sc == '\\' && i < len {
                    pass1.push(chars[i]);
                    i += 1;
                } else if sc == '"' {
                    break;
                }
            }
            continue;
        }
        if c == '\'' {
            pass1.push('"');
            i += 1;
            while i < len {
                let sc = chars[i];
                if sc == '\\' && i + 1 < len {
                    let next = chars[i + 1];
                    if next == '\'' {
                        pass1.push('\'');
                    } else {
                        pass1.push('\\');
                        pass1.push(next);
                    }
                    i += 2;
                } else if sc == '"' {
                    pass1.push_str("\\\"");
                    i += 1;
                } else if sc == '\'' {
                    pass1.push('"');
                    i += 1;
                    break;
                } else {
                    pass1.push(sc);
                    i += 1;
                }
            }
            continue;
        }
        // Line comment `// ...`
        if c == '/' && i + 1 < len && chars[i + 1] == '/' {
            i += 2;
            while i < len && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        // Block comment `/* ... */`
        if c == '/' && i + 1 < len && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < len && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            if i + 1 < len {
                i += 2;
            }
            continue;
        }
        pass1.push(c);
        i += 1;
    }

    // Pass 2: Quote unquoted object keys + replace `undefined`/`NaN` with `null`
    let chars2: Vec<char> = pass1.chars().collect();
    let len2 = chars2.len();
    let mut pass2 = String::with_capacity(pass1.len() + 32);
    let mut j = 0usize;
    while j < len2 {
        let c = chars2[j];
        if c == '"' {
            pass2.push('"');
            j += 1;
            while j < len2 {
                let sc = chars2[j];
                pass2.push(sc);
                j += 1;
                if sc == '\\' && j < len2 {
                    pass2.push(chars2[j]);
                    j += 1;
                } else if sc == '"' {
                    break;
                }
            }
            continue;
        }
        if c.is_ascii_alphabetic() || c == '_' || c == '$' {
            let start = j;
            while j < len2
                && (chars2[j].is_ascii_alphanumeric() || chars2[j] == '_' || chars2[j] == '$')
            {
                j += 1;
            }
            let word: String = chars2[start..j].iter().collect();
            let mut k = j;
            while k < len2 && chars2[k].is_whitespace() {
                k += 1;
            }
            if k < len2 && chars2[k] == ':' {
                pass2.push('"');
                pass2.push_str(&word);
                pass2.push('"');
            } else if word == "undefined" || word == "NaN" {
                pass2.push_str("null");
            } else {
                pass2.push_str(&word);
            }
            continue;
        }
        pass2.push(c);
        j += 1;
    }

    // Pass 3: Remove trailing commas before `}` or `]` (string-aware)
    let chars3: Vec<char> = pass2.chars().collect();
    let len3 = chars3.len();
    let mut pass3 = String::with_capacity(pass2.len());
    let mut m = 0usize;
    while m < len3 {
        let c = chars3[m];
        if c == '"' {
            pass3.push('"');
            m += 1;
            while m < len3 {
                let sc = chars3[m];
                pass3.push(sc);
                m += 1;
                if sc == '\\' && m < len3 {
                    pass3.push(chars3[m]);
                    m += 1;
                } else if sc == '"' {
                    break;
                }
            }
            continue;
        }
        if c == ',' {
            let mut k = m + 1;
            while k < len3 && chars3[k].is_whitespace() {
                k += 1;
            }
            if k < len3 && (chars3[k] == '}' || chars3[k] == ']') {
                m += 1;
                continue;
            }
        }
        pass3.push(c);
        m += 1;
    }

    pass3
}

/// Returns the 0-based line index containing byte offset `byte_idx`.
pub fn byte_to_line(text: &str, byte_idx: usize) -> usize {
    let clamped = byte_idx.min(text.len());
    text.as_bytes()[..clamped]
        .iter()
        .filter(|&&b| b == b'\n')
        .count()
}

/// Returns the byte range of the 1-based `line_1` (used for syntax error highlight).
pub fn line_byte_range(text: &str, line_1: usize) -> Option<Range<usize>> {
    if line_1 == 0 {
        return None;
    }
    let mut cur_line = 1usize;
    let mut start = 0usize;
    for (i, b) in text.bytes().enumerate() {
        if cur_line == line_1 && b == b'\n' {
            return Some(start..i);
        }
        if b == b'\n' {
            cur_line += 1;
            start = i + 1;
        }
    }
    if cur_line == line_1 && start <= text.len() {
        Some(start..text.len())
    } else {
        None
    }
}

fn line_index_for_byte(line_starts: &[usize], byte: usize) -> usize {
    match line_starts.binary_search(&byte) {
        Ok(i) => i,
        Err(i) => i.saturating_sub(1),
    }
}

fn clamp_char_boundary(text: &str, mut pos: usize) -> usize {
    pos = pos.min(text.len());
    while pos > 0 && !text.is_char_boundary(pos) {
        pos -= 1;
    }
    pos
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enter_between_braces_expands_like_monaco() {
        let mut s = "{}".to_string();
        let op = compute_smart_enter(&s, 1, 1, 2);
        s.replace_range(op.range, &op.replacement);
        assert_eq!(s, "{\n  \n}");
        assert_eq!(op.new_caret, 4); // right after "{\n  "
    }

    #[test]
    fn enter_between_nested_brackets_preserves_base_indent() {
        let mut s = "{\n  \"arr\": []\n}".to_string();
        let pos = s.find("[]").unwrap() + 1;
        let op = compute_smart_enter(&s, pos, pos, 2);
        s.replace_range(op.range, &op.replacement);
        assert_eq!(s, "{\n  \"arr\": [\n    \n  ]\n}");
        assert_eq!(&s[..op.new_caret], "{\n  \"arr\": [\n    ");
    }

    #[test]
    fn auto_close_skip_over_and_backspace_pair() {
        // Typing `{` auto-closes to `{}`
        let op = compute_post_edit_pair_op("", "{", 1).unwrap();
        assert_eq!(op.replacement, "}");
        assert_eq!(op.new_caret, 1);

        // Typing `}` directly before `}` skips over instead of duplicating
        let op2 = compute_post_edit_pair_op("{}", "{}}", 2).unwrap();
        assert_eq!(op2.range, 2..3);
        assert_eq!(op2.replacement, "");

        // Backspace between `{}` deletes matching `}`
        let op3 = compute_post_edit_pair_op("{}", "}", 0).unwrap();
        assert_eq!(op3.range, 0..1);
        assert_eq!(op3.replacement, "");
    }

    #[test]
    fn matching_bracket_ignores_strings() {
        let s = r#"{"msg": "hello } world", "a": 1}"#;
        let pair = find_matching_bracket(s, 1).unwrap();
        assert_eq!(pair, (0, s.len() - 1));
    }

    #[test]
    fn loose_json5_repair_works() {
        let raw = r#"{
            // line comment
            foo: 'bar',
            /* block comment */
            nums: [1, 2, 3,],
            missing: undefined,
        }"#;
        let (val, repaired) = repair_and_parse_json(raw).unwrap();
        assert!(repaired);
        assert_eq!(val["foo"], "bar");
        assert_eq!(val["nums"][2], 3);
        assert!(val["missing"].is_null());
    }

    #[test]
    fn toggle_fold_roundtrip_is_lossless() {
        let orig = "{\n  \"a\": {\n    \"x\": 1,\n    \"y\": 2\n  }\n}";
        let folded = toggle_fold_on_line(orig, 1, 2).unwrap();
        assert_eq!(folded, "{\n  \"a\": {\"x\":1,\"y\":2}\n}");
        let unfolded = toggle_fold_on_line(&folded, 1, 2).unwrap();
        assert_eq!(unfolded, orig);
    }
}
