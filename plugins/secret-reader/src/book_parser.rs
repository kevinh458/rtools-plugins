use encoding_rs::GB18030;
use regex::Regex;
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BookFormat {
    Txt,
    Epub,
    Mobi,
}

impl BookFormat {
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())?;
        match ext.as_str() {
            "txt" => Some(Self::Txt),
            "epub" => Some(Self::Epub),
            "mobi" | "azw" | "prc" => Some(Self::Mobi),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Txt => "txt",
            Self::Epub => "epub",
            Self::Mobi => "mobi",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ChapterItem {
    pub title: String,
    pub char_offset: usize,
}

#[derive(Debug, Clone)]
pub struct SearchHit {
    pub char_offset: usize,
    pub chapter_title: String,
    pub snippet: String,
    pub progress_pct: f64,
}

#[derive(Debug, Clone)]
pub struct LoadedBook {
    pub title: String,
    pub author: String,
    pub format: BookFormat,
    /// Full normalized book content indexed by Unicode scalar value for O(1) slicing.
    pub chars: Vec<char>,
    pub chapters: Vec<ChapterItem>,
}

const DEFAULT_CHAPTER_PATTERN: &str = r"(?m)^[\s\u{3000}]*(?:第[零〇一二三四五六七八九十百千万两0-9]{1,9}[章节回卷部篇集][\s\u{3000}：:._\-—]*[^\n]{0,42}|(?:Chapter|CHAPTER|Part|PART|Section)\s+\d+[^\n]{0,42}|(?:序章|序言|楔子|引子|前言|尾声|终章|后记|番外)[\s\u{3000}：:._\-—]*[^\n]{0,30})$";

impl LoadedBook {
    pub fn total_chars(&self) -> usize {
        self.chars.len()
    }

    pub fn progress_pct(&self, offset: usize) -> f64 {
        let total = self.chars.len();
        if total == 0 {
            0.0
        } else {
            ((offset.min(total) as f64 / total as f64) * 100.0).clamp(0.0, 100.0)
        }
    }

    /// Returns the index and title of the chapter containing `char_offset`.
    pub fn chapter_at(&self, char_offset: usize) -> Option<(usize, &ChapterItem)> {
        if self.chapters.is_empty() {
            return None;
        }
        let idx = match self
            .chapters
            .binary_search_by_key(&char_offset, |c| c.char_offset)
        {
            Ok(i) => i,
            Err(0) => 0,
            Err(i) => i - 1,
        };
        self.chapters.get(idx).map(|c| (idx, c))
    }

    pub fn prev_chapter_offset(&self, current_offset: usize) -> usize {
        let Some((idx, ch)) = self.chapter_at(current_offset) else {
            return 0;
        };
        if current_offset > ch.char_offset + 120 {
            ch.char_offset
        } else if idx > 0 {
            self.chapters[idx - 1].char_offset
        } else {
            0
        }
    }

    pub fn next_chapter_offset(&self, current_offset: usize) -> usize {
        let Some((idx, _)) = self.chapter_at(current_offset) else {
            return current_offset;
        };
        if idx + 1 < self.chapters.len() {
            self.chapters[idx + 1].char_offset
        } else {
            current_offset
        }
    }

    /// Extracts one page starting at `offset` with up to `max_chars` characters.
    /// Returns `(page_text, next_offset)`.
    pub fn page_slice(
        &self,
        offset: usize,
        max_chars: usize,
        single_line: bool,
    ) -> (String, usize) {
        let total = self.chars.len();
        if total == 0 {
            return ("（书籍内容为空）".to_string(), 0);
        }
        let mut start = offset.min(total.saturating_sub(1));
        while start < total && self.chars[start].is_whitespace() && self.chars[start] != '\n' {
            start += 1;
        }
        if start >= total {
            start = total.saturating_sub(max_chars.max(1));
        }

        let target = max_chars.clamp(10, 4000);
        let hard_end = (start + target).min(total);

        // Try not to split right inside an ASCII word when possible
        let mut end = hard_end;
        if end < total && self.chars[end].is_ascii_alphanumeric() {
            let backtrack_limit = start + (target * 3 / 4);
            let mut probe = end;
            while probe > backtrack_limit && self.chars[probe - 1].is_ascii_alphanumeric() {
                probe -= 1;
            }
            if probe > backtrack_limit {
                end = probe;
            }
        }
        if end <= start {
            end = (start + 1).min(total);
        }

        let mut text = String::with_capacity((end - start) * 3);
        if single_line {
            let mut prev_space = false;
            for &ch in &self.chars[start..end] {
                if ch == '\n' || ch == '\r' || ch == '\t' || ch == ' ' || ch == '\u{3000}' {
                    if !prev_space && !text.is_empty() {
                        text.push(' ');
                        prev_space = true;
                    }
                } else {
                    text.push(ch);
                    prev_space = false;
                }
            }
        } else {
            for &ch in &self.chars[start..end] {
                text.push(ch);
            }
        }

        // Advance next_offset past leading blank newlines so next page starts cleanly
        let mut next = end;
        while next < total && (self.chars[next] == '\n' || self.chars[next] == '\r') {
            next += 1;
        }
        (text.trim_matches('\n').to_string(), next)
    }

    pub fn prev_page_offset(&self, current_offset: usize, max_chars: usize) -> usize {
        let step = max_chars.clamp(10, 4000);
        let mut back = current_offset.saturating_sub(step);
        while back > 0 && back < self.chars.len() && self.chars[back] == '\n' {
            back = back.saturating_sub(1);
        }
        back
    }

    /// Full-text keyword search returning snippets and exact jump offsets.
    pub fn search(&self, query: &str, max_results: usize) -> Vec<SearchHit> {
        let q = query.trim();
        if q.is_empty() || self.chars.is_empty() {
            return Vec::new();
        }
        let needle: Vec<char> = q.to_lowercase().chars().collect();
        if needle.is_empty() || needle.len() > self.chars.len() {
            return Vec::new();
        }

        let nlen = needle.len();
        let total = self.chars.len();
        let mut hits = Vec::new();
        let mut i = 0usize;
        while i + nlen <= total && hits.len() < max_results {
            let mut matched = true;
            for j in 0..nlen {
                let hc = self.chars[i + j];
                if hc != needle[j] && hc.to_lowercase().next().unwrap_or(hc) != needle[j] {
                    matched = false;
                    break;
                }
            }
            if matched {
                let ctx_start = i.saturating_sub(18);
                let ctx_end = (i + nlen + 36).min(total);
                let snippet: String = self.chars[ctx_start..ctx_end]
                    .iter()
                    .map(|&c| if c == '\n' || c == '\r' { ' ' } else { c })
                    .collect();
                let chapter_title = self
                    .chapter_at(i)
                    .map(|(_, c)| c.title.clone())
                    .unwrap_or_else(|| "正文".to_string());
                hits.push(SearchHit {
                    char_offset: i,
                    chapter_title,
                    snippet: snippet.trim().to_string(),
                    progress_pct: self.progress_pct(i),
                });
                i += nlen;
            } else {
                i += 1;
            }
        }
        hits
    }
}

pub fn load_book(path: &Path, custom_chapter_regex: &str) -> Result<LoadedBook, String> {
    if !path.is_file() {
        return Err(format!("文件不存在：{}", path.display()));
    }
    let fmt = BookFormat::from_path(path)
        .ok_or_else(|| "不支持的书籍格式（仅支持 TXT / EPUB / MOBI）".to_string())?;
    let fallback_title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("未命名书籍")
        .trim()
        .to_string();

    match fmt {
        BookFormat::Txt => parse_txt(path, &fallback_title, custom_chapter_regex),
        BookFormat::Epub => parse_epub(path, &fallback_title, custom_chapter_regex),
        BookFormat::Mobi => parse_mobi(path, &fallback_title, custom_chapter_regex),
    }
}

// ---------------------------------------------------------------------------
// TXT Parser (UTF-8 / UTF-16LE / UTF-16BE / GB18030 / GBK auto-detect)
// ---------------------------------------------------------------------------

fn decode_text_bytes(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(&bytes[3..]).into_owned();
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let u16s: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&u16s);
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let u16s: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&u16s);
    }
    if let Ok(utf8) = std::str::from_utf8(bytes) {
        return utf8.to_string();
    }
    let (decoded, _, _) = GB18030.decode(bytes);
    decoded.into_owned()
}

fn normalize_plain_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut empty_run = 0u32;
    for line in raw.replace("\r\n", "\n").replace('\r', "\n").split('\n') {
        let trimmed_end = line.trim_end();
        if trimmed_end.trim().is_empty() {
            empty_run += 1;
            if empty_run <= 1 && !out.is_empty() {
                out.push('\n');
            }
        } else {
            empty_run = 0;
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(trimmed_end);
            out.push('\n');
        }
    }
    out
}

fn detect_chapters_from_text(text: &str, custom_regex: &str) -> Vec<ChapterItem> {
    let pattern = if custom_regex.trim().is_empty() {
        DEFAULT_CHAPTER_PATTERN
    } else {
        custom_regex.trim()
    };
    let re = Regex::new(pattern)
        .or_else(|_| Regex::new(DEFAULT_CHAPTER_PATTERN))
        .expect("default chapter regex valid");

    // Pre-build byte-to-char mapping only for matched line starts in O(N)
    let mut match_bytes: Vec<(usize, String)> = Vec::new();
    for m in re.find_iter(text) {
        let title = m.as_str().trim().to_string();
        if !title.is_empty() && title.chars().count() <= 60 {
            match_bytes.push((m.start(), title));
        }
    }

    let mut chapters = Vec::new();
    if !match_bytes.is_empty() {
        let mut byte_cursor = 0usize;
        let mut char_cursor = 0usize;
        let mut iter = text.char_indices();
        for (target_byte, title) in match_bytes {
            while byte_cursor < target_byte {
                if let Some((b, _)) = iter.next() {
                    byte_cursor = b;
                    if byte_cursor < target_byte {
                        char_cursor += 1;
                    }
                } else {
                    break;
                }
            }
            if chapters
                .last()
                .is_none_or(|prev: &ChapterItem| char_cursor > prev.char_offset)
            {
                chapters.push(ChapterItem {
                    title,
                    char_offset: char_cursor,
                });
            }
        }
    }

    let total_chars = text.chars().count();
    if chapters.is_empty() && total_chars > 0 {
        let chunk = 20_000usize;
        let mut pos = 0usize;
        let mut idx = 1usize;
        while pos < total_chars {
            let pct = (pos as f64 / total_chars as f64) * 100.0;
            chapters.push(ChapterItem {
                title: format!("第 {idx} 节 ({pct:.0}%)"),
                char_offset: pos,
            });
            pos += chunk;
            idx += 1;
        }
    } else if let Some(first) = chapters.first()
        && first.char_offset > 300
    {
        chapters.insert(
            0,
            ChapterItem {
                title: "开头 / 引言".to_string(),
                char_offset: 0,
            },
        );
    }

    chapters
}

fn parse_txt(
    path: &Path,
    fallback_title: &str,
    custom_chapter_regex: &str,
) -> Result<LoadedBook, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("读取 TXT 失败: {e}"))?;
    let raw = decode_text_bytes(&bytes);
    let normalized = normalize_plain_text(&raw);
    let chapters = detect_chapters_from_text(&normalized, custom_chapter_regex);
    let chars: Vec<char> = normalized.chars().collect();
    Ok(LoadedBook {
        title: fallback_title.to_string(),
        author: String::new(),
        format: BookFormat::Txt,
        chars,
        chapters,
    })
}

// ---------------------------------------------------------------------------
// EPUB Parser (Pure Rust ZIP + OPF + NCX + XHTML text extractor)
// ---------------------------------------------------------------------------

fn parse_epub(
    path: &Path,
    fallback_title: &str,
    custom_chapter_regex: &str,
) -> Result<LoadedBook, String> {
    let file = File::open(path).map_err(|e| format!("打开 EPUB 失败: {e}"))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| format!("解析 EPUB ZIP 归档失败: {e}"))?;

    let container_xml = read_zip_text(&mut archive, "META-INF/container.xml")
        .ok_or_else(|| "EPUB 缺少 META-INF/container.xml".to_string())?;
    let opf_path = extract_xml_attr(&container_xml, "full-path")
        .ok_or_else(|| "EPUB container.xml 中未找到 OPF 路径".to_string())?;

    let opf_xml = read_zip_text(&mut archive, &opf_path)
        .ok_or_else(|| format!("无法读取 EPUB OPF 文件: {opf_path}"))?;

    let opf_dir = match opf_path.rfind('/') {
        Some(pos) => &opf_path[..=pos],
        None => "",
    };

    let title = extract_xml_tag_text(&opf_xml, "dc:title")
        .or_else(|| extract_xml_tag_text(&opf_xml, "title"))
        .map(|s| decode_html_entities(s.trim()))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| fallback_title.to_string());

    let author = extract_xml_tag_text(&opf_xml, "dc:creator")
        .or_else(|| extract_xml_tag_text(&opf_xml, "creator"))
        .map(|s| decode_html_entities(s.trim()))
        .unwrap_or_default();

    // Parse manifest items: id -> (href, media-type)
    let mut manifest: HashMap<String, String> = HashMap::new();
    let mut ncx_href: Option<String> = None;
    let item_re = Regex::new(r"(?is)<item\b([^>]+)/?>").unwrap();
    for cap in item_re.captures_iter(&opf_xml) {
        let attrs = &cap[1];
        if let (Some(id), Some(href)) = (
            extract_xml_attr(attrs, "id"),
            extract_xml_attr(attrs, "href"),
        ) {
            let media = extract_xml_attr(attrs, "media-type").unwrap_or_default();
            if media.contains("dtbncx") || href.to_ascii_lowercase().ends_with(".ncx") {
                ncx_href = Some(resolve_epub_path(opf_dir, &href));
            }
            manifest.insert(id, resolve_epub_path(opf_dir, &href));
        }
    }

    // Parse optional NCX TOC labels keyed by file path (without fragment)
    let mut toc_titles: HashMap<String, String> = HashMap::new();
    if let Some(ncx_path) = ncx_href
        && let Some(ncx_xml) = read_zip_text(&mut archive, &ncx_path)
    {
        let ncx_dir = match ncx_path.rfind('/') {
            Some(pos) => &ncx_path[..=pos],
            None => "",
        };
        let nav_re = Regex::new(
            r"(?is)<navPoint\b[^>]*>.*?<text[^>]*>(.*?)</text>.*?<content\b[^>]*src\s*=\s*[\x22']([^'\x22]+)[\x22']",
        )
        .unwrap();
        for cap in nav_re.captures_iter(&ncx_xml) {
            let label = decode_html_entities(&strip_html_tags(&cap[1]))
                .trim()
                .to_string();
            let raw_src = cap[2].split('#').next().unwrap_or(&cap[2]);
            let full = resolve_epub_path(ncx_dir, raw_src);
            if !label.is_empty() {
                toc_titles.entry(full).or_insert(label);
            }
        }
    }

    // Parse spine itemrefs in reading order
    let mut spine_files: Vec<String> = Vec::new();
    let itemref_re = Regex::new(r"(?is)<itemref\b([^>]+)/?>").unwrap();
    for cap in itemref_re.captures_iter(&opf_xml) {
        if let Some(idref) = extract_xml_attr(&cap[1], "idref")
            && let Some(href) = manifest.get(&idref)
        {
            spine_files.push(href.clone());
        }
    }

    if spine_files.is_empty() {
        // Fallback: collect all xhtml/html entries in sorted order
        let mut names: Vec<String> = (0..archive.len())
            .filter_map(|i| archive.by_index(i).ok().map(|f| f.name().to_string()))
            .filter(|n| {
                let l = n.to_ascii_lowercase();
                l.ends_with(".xhtml") || l.ends_with(".html") || l.ends_with(".htm")
            })
            .collect();
        names.sort();
        spine_files = names;
    }

    let mut all_text = String::new();
    let mut chapters: Vec<ChapterItem> = Vec::new();
    let mut char_count = 0usize;

    for spine_path in spine_files {
        let Some(html) = read_zip_text(&mut archive, &spine_path) else {
            continue;
        };
        let plain = html_to_plain_text(&html);
        let trimmed = plain.trim();
        if trimmed.is_empty() {
            continue;
        }
        let ch_title = toc_titles
            .get(&spine_path)
            .cloned()
            .or_else(|| extract_heading_title(&html))
            .or_else(|| {
                trimmed
                    .lines()
                    .next()
                    .map(|l| l.trim().chars().take(36).collect::<String>())
            })
            .unwrap_or_else(|| format!("第 {} 章", chapters.len() + 1));

        chapters.push(ChapterItem {
            title: ch_title,
            char_offset: char_count,
        });
        if !all_text.is_empty() {
            all_text.push('\n');
            char_count += 1;
        }
        all_text.push_str(trimmed);
        all_text.push('\n');
        char_count += trimmed.chars().count() + 1;
    }

    if all_text.is_empty() {
        return Err("EPUB 文件中未提取到可阅读文本内容（可能为纯图片或加密书籍）".to_string());
    }

    if chapters.len() <= 2 {
        let detected = detect_chapters_from_text(&all_text, custom_chapter_regex);
        if detected.len() > chapters.len() {
            chapters = detected;
        }
    }

    Ok(LoadedBook {
        title,
        author,
        format: BookFormat::Epub,
        chars: all_text.chars().collect(),
        chapters,
    })
}

fn read_zip_text(archive: &mut zip::ZipArchive<File>, path: &str) -> Option<String> {
    let normalized = path.trim_start_matches('/');
    let mut buf = Vec::new();
    if let Ok(mut entry) = archive.by_name(normalized) {
        entry.read_to_end(&mut buf).ok()?;
        return Some(decode_text_bytes(&buf));
    }
    let decoded = url_decode_simple(normalized);
    let mut entry = archive.by_name(&decoded).ok()?;
    entry.read_to_end(&mut buf).ok()?;
    Some(decode_text_bytes(&buf))
}

fn resolve_epub_path(base_dir: &str, href: &str) -> String {
    let clean_href = url_decode_simple(href.split('#').next().unwrap_or(href));
    let combined = if clean_href.starts_with('/') {
        clean_href.trim_start_matches('/').to_string()
    } else {
        format!("{base_dir}{clean_href}")
    };
    let mut stack: Vec<&str> = Vec::new();
    for seg in combined.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                stack.pop();
            }
            s => stack.push(s),
        }
    }
    stack.join("/")
}

fn url_decode_simple(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Ok(h1), Ok(h2)) = (
                std::str::from_utf8(&bytes[i + 1..i + 2]),
                std::str::from_utf8(&bytes[i + 2..i + 3]),
            )
            && let Ok(val) = u8::from_str_radix(&format!("{h1}{h2}"), 16)
        {
            out.push(val);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ---------------------------------------------------------------------------
// MOBI / PalmDOC / PRC Parser (Pure Rust)
// ---------------------------------------------------------------------------

fn parse_mobi(
    path: &Path,
    fallback_title: &str,
    custom_chapter_regex: &str,
) -> Result<LoadedBook, String> {
    let data = std::fs::read(path).map_err(|e| format!("读取 MOBI 失败: {e}"))?;
    if data.len() < 86 {
        return Err("MOBI 文件头损坏或过短".to_string());
    }

    let num_records = read_be_u16(&data, 76) as usize;
    if num_records < 2 || data.len() < 78 + num_records * 8 {
        return Err("MOBI PDB 记录表无效".to_string());
    }

    let mut offsets: Vec<usize> = Vec::with_capacity(num_records + 1);
    for i in 0..num_records {
        let base = 78 + i * 8;
        offsets.push(read_be_u32(&data, base) as usize);
    }
    offsets.push(data.len());

    let rec0_start = offsets[0];
    let rec0_end = offsets[1].min(data.len());
    if rec0_end <= rec0_start + 16 {
        return Err("MOBI Record 0 头部无效".to_string());
    }
    let rec0 = &data[rec0_start..rec0_end];

    let compression = read_be_u16(rec0, 0);
    let text_length = read_be_u32(rec0, 4) as usize;
    let text_record_count = read_be_u16(rec0, 8) as usize;
    let encryption = read_be_u16(rec0, 12);

    if encryption != 0 {
        return Err("暂不支持带有 DRM 加密保护的 MOBI 电子书".to_string());
    }
    if compression == 17480 {
        return Err("暂不支持 HuffCDIC 压缩的 MOBI 文件，建议转为 EPUB 或 TXT 后导入".to_string());
    }

    let mut title = fallback_title.to_string();
    let mut author = String::new();
    let mut encoding_id = 65001u32;
    let mut extra_data_flags = 0u32;

    if rec0.len() >= 132 && &rec0[16..20] == b"MOBI" {
        let mobi_hdr_len = read_be_u32(rec0, 20) as usize;
        encoding_id = read_be_u32(rec0, 28);
        let full_name_off = read_be_u32(rec0, 84) as usize;
        let full_name_len = read_be_u32(rec0, 88) as usize;
        if full_name_off > 0
            && full_name_len > 0
            && full_name_off + full_name_len <= rec0.len()
        {
            let name = decode_mobi_bytes(&rec0[full_name_off..full_name_off + full_name_len], encoding_id);
            let name = name.trim();
            if !name.is_empty() {
                title = name.to_string();
            }
        }
        if mobi_hdr_len >= 228 && rec0.len() >= 244 {
            extra_data_flags = read_be_u32(rec0, 240);
        }
        // Optional EXTH header for author (type 100) / updated title (type 503)
        let exth_flags = read_be_u32(rec0, 128);
        if (exth_flags & 0x40) != 0 {
            let exth_start = 16 + mobi_hdr_len;
            if exth_start + 12 <= rec0.len() && &rec0[exth_start..exth_start + 4] == b"EXTH" {
                let count = read_be_u32(rec0, exth_start + 8) as usize;
                let mut cur = exth_start + 12;
                for _ in 0..count {
                    if cur + 8 > rec0.len() {
                        break;
                    }
                    let rtype = read_be_u32(rec0, cur);
                    let rlen = read_be_u32(rec0, cur + 4) as usize;
                    if rlen < 8 || cur + rlen > rec0.len() {
                        break;
                    }
                    let val = decode_mobi_bytes(&rec0[cur + 8..cur + rlen], encoding_id);
                    let val = val.trim();
                    if rtype == 100 && !val.is_empty() && author.is_empty() {
                        author = val.to_string();
                    } else if rtype == 503 && !val.is_empty() {
                        title = val.to_string();
                    }
                    cur += rlen;
                }
            }
        }
    }

    let max_rec = text_record_count.min(num_records.saturating_sub(1));
    let mut raw_text = Vec::with_capacity(text_length.min(32 * 1024 * 1024));
    for idx in 1..=max_rec {
        let start = offsets[idx];
        let end = offsets[idx + 1].min(data.len());
        if end <= start {
            continue;
        }
        let mut slice = &data[start..end];
        if extra_data_flags != 0 {
            let trim_len = compute_mobi_trailing_bytes(slice, extra_data_flags);
            if trim_len < slice.len() {
                slice = &slice[..slice.len() - trim_len];
            }
        }
        match compression {
            1 => raw_text.extend_from_slice(slice),
            2 => palmdoc_lz77_decompress(slice, &mut raw_text),
            _ => raw_text.extend_from_slice(slice),
        }
    }

    let decoded = decode_mobi_bytes(&raw_text, encoding_id);
    let plain = if decoded.contains('<') && decoded.contains('>') {
        html_to_plain_text(&decoded)
    } else {
        normalize_plain_text(&decoded)
    };
    if plain.trim().is_empty() {
        return Err("未能从 MOBI 文件提取到可阅读文本".to_string());
    }

    let chapters = detect_chapters_from_text(&plain, custom_chapter_regex);
    Ok(LoadedBook {
        title,
        author,
        format: BookFormat::Mobi,
        chars: plain.chars().collect(),
        chapters,
    })
}

fn read_be_u16(buf: &[u8], off: usize) -> u16 {
    if off + 2 > buf.len() {
        0
    } else {
        u16::from_be_bytes([buf[off], buf[off + 1]])
    }
}

fn read_be_u32(buf: &[u8], off: usize) -> u32 {
    if off + 4 > buf.len() {
        0
    } else {
        u32::from_be_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
    }
}

fn compute_mobi_trailing_bytes(mut slice: &[u8], flags: u32) -> usize {
    let mut trimmed = 0usize;
    let mut f = flags >> 1;
    while f != 0 && !slice.is_empty() {
        if (f & 1) != 0 {
            // Backward variable-width integer encoding trailing entry size
            let mut size = 0usize;
            let mut shift = 0u32;
            let mut pos = slice.len();
            while pos > 0 {
                pos -= 1;
                let b = slice[pos];
                size |= ((b & 0x7F) as usize) << shift;
                shift += 7;
                if (b & 0x80) != 0 || shift >= 28 {
                    break;
                }
            }
            if size == 0 || size > slice.len() {
                break;
            }
            trimmed += size;
            slice = &slice[..slice.len() - size];
        }
        f >>= 1;
    }
    if (flags & 1) != 0 && !slice.is_empty() {
        let overlap = ((slice[slice.len() - 1] & 0x03) as usize) + 1;
        if overlap <= slice.len() {
            trimmed += overlap;
        }
    }
    trimmed
}

fn palmdoc_lz77_decompress(input: &[u8], out: &mut Vec<u8>) {
    let mut i = 0usize;
    while i < input.len() {
        let b = input[i];
        i += 1;
        match b {
            0x00 => out.push(0),
            0x01..=0x08 => {
                let count = b as usize;
                let end = (i + count).min(input.len());
                out.extend_from_slice(&input[i..end]);
                i = end;
            }
            0x09..=0x7F => out.push(b),
            0x80..=0xBF => {
                if i >= input.len() {
                    break;
                }
                let next = input[i];
                i += 1;
                let pair = (((b as u16) << 8) | (next as u16)) & 0x3FFF;
                let dist = (pair >> 3) as usize;
                let len = ((pair & 0x07) + 3) as usize;
                if dist == 0 || dist > out.len() {
                    continue;
                }
                for _ in 0..len {
                    let src = out.len() - dist;
                    let byte = out[src];
                    out.push(byte);
                }
            }
            0xC0..=0xFF => {
                out.push(b' ');
                out.push(b ^ 0x80);
            }
        }
    }
}

fn decode_mobi_bytes(bytes: &[u8], encoding_id: u32) -> String {
    if encoding_id == 65001 {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    if encoding_id == 1252 {
        let (dec, _, _) = encoding_rs::WINDOWS_1252.decode(bytes);
        return dec.into_owned();
    }
    let (dec, _, _) = GB18030.decode(bytes);
    dec.into_owned()
}

// ---------------------------------------------------------------------------
// HTML / XML stripping & entity decoding helpers
// ---------------------------------------------------------------------------

fn extract_xml_attr(xml: &str, attr_name: &str) -> Option<String> {
    let pat = format!(r#"(?i)\b{}\s*=\s*["']([^"']+)["']"#, regex::escape(attr_name));
    let re = Regex::new(&pat).ok()?;
    re.captures(xml).map(|c| c[1].to_string())
}

fn extract_xml_tag_text(xml: &str, tag: &str) -> Option<String> {
    let pat = format!(
        r"(?is)<{}\b[^>]*>(.*?)</{}>",
        regex::escape(tag),
        regex::escape(tag)
    );
    let re = Regex::new(&pat).ok()?;
    re.captures(xml).map(|c| strip_html_tags(&c[1]))
}

fn extract_heading_title(html: &str) -> Option<String> {
    let re = Regex::new(r"(?is)<h[1-3]\b[^>]*>(.*?)</h[1-3]>").ok()?;
    let raw = re.captures(html).map(|c| strip_html_tags(&c[1]))?;
    let clean = decode_html_entities(raw.trim()).trim().to_string();
    if clean.is_empty() || clean.chars().count() > 60 {
        None
    } else {
        Some(clean)
    }
}

fn strip_html_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

fn html_to_plain_text(html: &str) -> String {
    // Strip <head>, <script>, <style> blocks without backreferences (Rust regex crate)
    let head_re = Regex::new(
        r"(?is)<head\b[^>]*>.*?</head>|<script\b[^>]*>.*?</script>|<style\b[^>]*>.*?</style>",
    )
    .unwrap();
    let body = head_re.replace_all(html, "");
    // Turn block tags and <br> into newlines
    let br_re = Regex::new(r"(?is)<\s*br\s*/?\s*>").unwrap();
    let s = br_re.replace_all(&body, "\n");
    let block_re = Regex::new(r"(?is)</\s*(p|div|h[1-6]|li|tr|blockquote|section|article)\s*>").unwrap();
    let s = block_re.replace_all(&s, "\n");
    let stripped = strip_html_tags(&s);
    let decoded = decode_html_entities(&stripped);
    normalize_plain_text(&decoded)
}

fn decode_html_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '&' {
            out.push(ch);
            continue;
        }
        let mut entity = String::new();
        let mut closed = false;
        while let Some(&next) = chars.peek() {
            if next == ';' {
                chars.next();
                closed = true;
                break;
            }
            if next.is_whitespace() || next == '&' || entity.len() > 10 {
                break;
            }
            entity.push(next);
            chars.next();
        }
        if !closed {
            out.push('&');
            out.push_str(&entity);
            continue;
        }
        match entity.as_str() {
            "nbsp" => out.push(' '),
            "amp" => out.push('&'),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            "mdash" => out.push('—'),
            "ndash" => out.push('–'),
            "hellip" => out.push('…'),
            "ldquo" => out.push('“'),
            "rdquo" => out.push('”'),
            "lsquo" => out.push('‘'),
            "rsquo" => out.push('’'),
            other => {
                if let Some(hex) = other.strip_prefix("#x").or_else(|| other.strip_prefix("#X"))
                    && let Ok(code) = u32::from_str_radix(hex, 16)
                    && let Some(c) = char::from_u32(code)
                {
                    out.push(c);
                } else if let Some(dec) = other.strip_prefix('#')
                    && let Ok(code) = dec.parse::<u32>()
                    && let Some(c) = char::from_u32(code)
                {
                    out.push(c);
                } else {
                    out.push('&');
                    out.push_str(other);
                    out.push(';');
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn txt_chapters_pagination_and_search_work() {
        let sample = "楔子 初入江湖\n风雨飘摇的夜晚，少年握紧了手中的木剑。\n第一章 启程\n清晨的薄雾笼罩着山谷，远处的钟声缓缓响起。\n第二章 奇遇\n他在古树下发现了一本神秘的秘籍。";
        let normalized = normalize_plain_text(sample);
        let chapters = detect_chapters_from_text(&normalized, "");
        assert!(chapters.len() >= 3);
        assert!(chapters[0].title.contains("楔子"));
        assert!(chapters[1].title.contains("第一章"));
        assert!(chapters[2].title.contains("第二章"));

        let book = LoadedBook {
            title: "测试小说".into(),
            author: String::new(),
            format: BookFormat::Txt,
            chars: normalized.chars().collect(),
            chapters,
        };
        let (p1, next1) = book.page_slice(0, 25, false);
        assert!(!p1.is_empty());
        assert!(next1 > 0);

        let hits = book.search("秘籍", 10);
        assert_eq!(hits.len(), 1);
        assert!(hits[0].chapter_title.contains("第二章"));
    }

    #[test]
    fn html_entities_and_palmdoc_lz77_work() {
        let html = "<html><head><title>X</title></head><body><h1>第1章 开始</h1><p>Hello&nbsp;&ldquo;World&rdquo;&amp;&#65;</p></body></html>";
        let plain = html_to_plain_text(html);
        assert!(plain.contains("第1章 开始"));
        assert!(plain.contains("Hello “World”&A"));

        // PalmDOC LZ77: literal "abc" + space-compressed 'd' (0xC0 | 'd' = 0xE4)
        let mut out = Vec::new();
        palmdoc_lz77_decompress(&[b'a', b'b', b'c', b'd' ^ 0x80], &mut out);
        assert_eq!(out, b"abc d");
    }

    #[test]
    fn gbk_txt_and_epub_roundtrip_work() {
        let tmp = std::env::temp_dir().join(format!("sr_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp);

        // 1. GBK-encoded TXT file
        let txt_path = tmp.join("gbk_book.txt");
        let (gbk_bytes, _, _) = GB18030.encode("第一章 初遇\r\n山风拂面。\r\n第二章 离别\r\n青山不改。");
        std::fs::write(&txt_path, gbk_bytes).unwrap();
        let txt_book = load_book(&txt_path, "").unwrap();
        assert_eq!(txt_book.format, BookFormat::Txt);
        assert_eq!(txt_book.chapters.len(), 2);
        assert!(txt_book.search("青山不改", 5).len() == 1);

        // 2. Minimal valid EPUB archive
        let epub_path = tmp.join("mini.epub");
        {
            use std::io::Write;
            let f = File::create(&epub_path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("META-INF/container.xml", opts).unwrap();
            zw.write_all(br#"<?xml version="1.0"?><container><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#).unwrap();
            zw.start_file("OEBPS/content.opf", opts).unwrap();
            zw.write_all(r#"<package><metadata><dc:title>测试EPUB</dc:title><dc:creator>作者甲</dc:creator></metadata><manifest><item id="c1" href="ch1.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="c1"/></spine></package>"#.as_bytes()).unwrap();
            zw.start_file("OEBPS/ch1.xhtml", opts).unwrap();
            zw.write_all("<html><body><h1>第一章 启航</h1><p>这是一段测试正文。</p></body></html>".as_bytes()).unwrap();
            zw.finish().unwrap();
        }
        let epub_book = load_book(&epub_path, "").unwrap();
        assert_eq!(epub_book.title, "测试EPUB");
        assert_eq!(epub_book.author, "作者甲");
        assert_eq!(epub_book.chapters.len(), 1);
        assert_eq!(epub_book.search("测试正文", 5).len(), 1);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
