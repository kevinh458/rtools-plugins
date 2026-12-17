#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod codegen;
mod editor_engine;
mod js_filter;

use cpui::{Color, CursorIcon, Font, IconName, Key, Mods, Rect, Shortcut, Sizing, Ui};
use rtools_plugin_sdk::db::PluginDb;
use rtools_plugin_sdk::host::{PluginCtx, WindowPlugin, WindowPluginMeta, run_window_plugin};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashSet;

use editor_engine::{LineFoldKind, TextEditOp};

const PLUGIN_ID: &str = "json-editor";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditorView {
    Code,
    Tree,
    Diff,
    Convert,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct JsonTab {
    id: u64,
    title: String,
    content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct JsonWorkspaceStore {
    tabs: Vec<JsonTab>,
    active_tab: usize,
    indent_spaces: usize,
}

impl Default for JsonWorkspaceStore {
    fn default() -> Self {
        Self {
            tabs: vec![JsonTab {
                id: 1,
                title: "Json".to_string(),
                content: "{\n  \n}".to_string(),
            }],
            active_tab: 0,
            indent_spaces: 2,
        }
    }
}

#[derive(Debug, Clone)]
struct TreeRow {
    path: String,
    depth: usize,
    key_label: String,
    value_preview: String,
    value_color: Color,
    is_container: bool,
    collapsed: bool,
    raw_value: String,
}

struct JsonEditorPlugin {
    store: JsonWorkspaceStore,
    next_tab_id: u64,
    view: EditorView,

    // Smart Code Editor state (Monaco/CodeMirror-inspired)
    editor_focused: bool,
    last_caret: usize,
    last_anchor: usize,
    editor_scroll_y: f32,
    pending_edit_op: Option<TextEditOp>,
    pending_caret: Option<usize>,
    last_error_line: Option<usize>,
    cached_folds: Vec<LineFoldKind>,

    // Inline Ctrl+F Find bar
    find_open: bool,
    find_query: String,
    find_matches: Vec<std::ops::Range<usize>>,
    find_index: usize,
    want_focus_find: bool,

    // Validation & parsed cache
    parsed: Option<Value>,
    status_ok: Option<bool>,
    status_msg: String,
    error_context: Option<String>,
    last_validated_hash: u64,

    // uTools-style bottom `this | JS 过滤` bar
    js_expr: String,
    js_last_expr: String,
    js_result: Option<Result<String, String>>,
    js_preview_open: bool,

    // Tree view collapse set & flattened rows cache
    collapsed_paths: HashSet<String>,
    tree_rows: Vec<TreeRow>,
    tree_dirty: bool,
    tree_search: String,

    // Diff view right-hand JSON
    diff_right: String,
    diff_items: Vec<codegen::DiffItem>,
    diff_error: Option<String>,
    diff_dirty: bool,

    // Convert view (TS / Rust / Go / YAML)
    convert_lang: usize,
    convert_output: String,
}

impl JsonEditorPlugin {
    fn new() -> Self {
        let db = PluginDb::new(PLUGIN_ID);
        let mut store: JsonWorkspaceStore = db.get_item("workspace").unwrap_or_default();
        if store.tabs.is_empty() {
            store = JsonWorkspaceStore::default();
        }
        if store.active_tab >= store.tabs.len() {
            store.active_tab = 0;
        }
        let next_tab_id = store.tabs.iter().map(|t| t.id).max().unwrap_or(1) + 1;

        let mut this = Self {
            store,
            next_tab_id,
            view: EditorView::Code,
            editor_focused: false,
            last_caret: 0,
            last_anchor: 0,
            editor_scroll_y: 0.0,
            pending_edit_op: None,
            pending_caret: None,
            last_error_line: None,
            cached_folds: Vec::new(),
            find_open: false,
            find_query: String::new(),
            find_matches: Vec::new(),
            find_index: 0,
            want_focus_find: false,
            parsed: None,
            status_ok: None,
            status_msg: "输入或粘贴 JSON 即可自动补全、校验与格式化".to_string(),
            error_context: None,
            last_validated_hash: 0,
            js_expr: String::new(),
            js_last_expr: String::new(),
            js_result: None,
            js_preview_open: false,
            collapsed_paths: HashSet::new(),
            tree_rows: Vec::new(),
            tree_dirty: true,
            tree_search: String::new(),
            diff_right: String::new(),
            diff_items: Vec::new(),
            diff_error: None,
            diff_dirty: true,
            convert_lang: 0,
            convert_output: String::new(),
        };
        this.revalidate_force();
        this
    }

    fn save_workspace(&self) {
        let db = PluginDb::new(PLUGIN_ID);
        let _ = db.set_item("workspace", &self.store);
    }

    fn current_content(&self) -> &str {
        self.store
            .tabs
            .get(self.store.active_tab)
            .map(|t| t.content.as_str())
            .unwrap_or("")
    }

    fn current_content_mut(&mut self) -> &mut String {
        let idx = self.store.active_tab.min(self.store.tabs.len() - 1);
        &mut self.store.tabs[idx].content
    }

    fn add_tab(&mut self, initial: Option<String>) {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let title = format!("Json {}", self.store.tabs.len() + 1);
        self.store.tabs.push(JsonTab {
            id,
            title,
            content: initial.unwrap_or_else(|| "{\n  \n}".to_string()),
        });
        self.store.active_tab = self.store.tabs.len() - 1;
        self.collapsed_paths.clear();
        self.revalidate_force();
        self.save_workspace();
    }

    fn close_tab(&mut self, idx: usize) {
        if self.store.tabs.len() <= 1 {
            self.store.tabs[0].content.clear();
            self.revalidate_force();
            self.save_workspace();
            return;
        }
        self.store.tabs.remove(idx);
        if self.store.active_tab >= self.store.tabs.len() {
            self.store.active_tab = self.store.tabs.len() - 1;
        }
        self.collapsed_paths.clear();
        self.revalidate_force();
        self.save_workspace();
    }

    fn content_hash(s: &str) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        s.hash(&mut h);
        h.finish()
    }

    fn revalidate_if_needed(&mut self) {
        let h = Self::content_hash(self.current_content());
        if h != self.last_validated_hash {
            self.revalidate_force();
        }
    }

    fn revalidate_force(&mut self) {
        let text = self.current_content().to_string();
        self.last_validated_hash = Self::content_hash(&text);
        self.cached_folds = editor_engine::compute_line_folds(&text);
        self.recompute_find_matches();
        let trimmed = text.trim();
        self.tree_dirty = true;
        self.diff_dirty = true;

        if trimmed.is_empty() {
            self.parsed = None;
            self.status_ok = None;
            self.last_error_line = None;
            self.error_context = None;
            self.status_msg = "空白内容 · 输入 { 自动补全，在 {} 中间按回车自动展开缩进".to_string();
            self.js_result = None;
            return;
        }

        match serde_json::from_str::<Value>(trimmed) {
            Ok(v) => {
                let kind = match &v {
                    Value::Object(m) => format!("Object · {} 个键", m.len()),
                    Value::Array(a) => format!("Array · {} 项", a.len()),
                    Value::String(_) => "String".to_string(),
                    Value::Number(_) => "Number".to_string(),
                    Value::Bool(_) => "Bool".to_string(),
                    Value::Null => "Null".to_string(),
                };
                let lines = text.lines().count().max(1);
                self.status_ok = Some(true);
                self.last_error_line = None;
                self.error_context = None;
                self.status_msg = format!("✓ JSON 有效 · {kind} · {lines} 行 · {} B", text.len());
                self.parsed = Some(v);
                self.recompute_js_filter();
                if self.view == EditorView::Convert {
                    self.recompute_convert();
                }
            }
            Err(e) => {
                self.parsed = None;
                self.status_ok = Some(false);
                let line = e.line();
                let col = e.column();
                self.last_error_line = Some(line);
                self.status_msg = format!("✗ 第 {line} 行 第 {col} 列: {e}");
                self.error_context = text
                    .lines()
                    .nth(line.saturating_sub(1))
                    .map(|l| format!("L{line}: {}", l.trim()));
                self.js_result = None;
            }
        }
    }

    fn recompute_find_matches(&mut self) {
        self.find_matches.clear();
        let needle = self.find_query.trim();
        if needle.is_empty() {
            self.find_index = 0;
            return;
        }
        let hay = self.current_content().to_string();
        let needle = needle.to_string();
        let hay_low = hay.to_lowercase();
        let needle_low = needle.to_lowercase();
        if hay_low.len() == hay.len() {
            let mut off = 0usize;
            while let Some(pos) = hay_low[off..].find(&needle_low) {
                let start = off + pos;
                let end = start + needle_low.len();
                self.find_matches.push(start..end);
                off = end.max(start + 1);
                if self.find_matches.len() >= 200 {
                    break;
                }
            }
        } else {
            let mut off = 0usize;
            while let Some(pos) = hay[off..].find(&needle) {
                let start = off + pos;
                let end = start + needle.len();
                self.find_matches.push(start..end);
                off = end.max(start + 1);
                if self.find_matches.len() >= 200 {
                    break;
                }
            }
        }
        if self.find_index >= self.find_matches.len() {
            self.find_index = 0;
        }
    }

    fn recompute_js_filter(&mut self) {
        self.js_last_expr = self.js_expr.clone();
        let expr = self.js_expr.trim();
        if expr.is_empty() {
            self.js_result = None;
            self.js_preview_open = false;
            return;
        }
        let Some(ref root) = self.parsed else {
            self.js_result = Some(Err("请先输入有效的 JSON 内容".to_string()));
            self.js_preview_open = true;
            return;
        };
        match js_filter::eval_js_filter(root, expr) {
            Ok(v) => {
                let formatted = serde_json::to_string_pretty(&v).unwrap_or_else(|_| v.to_string());
                self.js_result = Some(Ok(formatted));
                self.js_preview_open = true;
            }
            Err(e) => {
                self.js_result = Some(Err(e));
                self.js_preview_open = true;
            }
        }
    }

    fn format_pretty(&mut self, ctx: &mut PluginCtx) {
        let indent = self.store.indent_spaces;
        match editor_engine::repair_and_parse_json(self.current_content()) {
            Ok((v, repaired)) => {
                if let Some(s) = editor_engine::format_value_with_indent(&v, indent) {
                    *self.current_content_mut() = s;
                    self.revalidate_force();
                    self.save_workspace();
                    if repaired {
                        ctx.toast(format!("已智能修复宽松语法并格式化 ({indent} 空格)"));
                    } else {
                        ctx.toast(format!("已格式化 ({indent} 空格缩进)"));
                    }
                }
            }
            Err(e) => {
                self.revalidate_force();
                ctx.toast(format!("格式化失败 · {e}"));
            }
        }
    }

    fn fold_all(&mut self, ctx: &mut PluginCtx) {
        if self.view == EditorView::Tree {
            self.collapse_all_tree();
            ctx.toast("已折叠全部树节点");
            return;
        }
        match editor_engine::repair_and_parse_json(self.current_content()) {
            Ok((v, _)) => {
                *self.current_content_mut() =
                    editor_engine::fold_depth_one(&v, self.store.indent_spaces);
                self.revalidate_force();
                self.save_workspace();
                ctx.toast("已折叠所有子级块（点击行号旁 › 可逐项展开）");
            }
            Err(e) => ctx.toast(format!("折叠失败 · {e}")),
        }
    }

    fn unfold_all(&mut self, ctx: &mut PluginCtx) {
        if self.view == EditorView::Tree {
            self.collapsed_paths.clear();
            self.tree_dirty = true;
            ctx.toast("已展开全部树节点");
            return;
        }
        self.format_pretty(ctx);
    }

    fn minify(&mut self, ctx: &mut PluginCtx) {
        match editor_engine::repair_and_parse_json(self.current_content()) {
            Ok((v, _)) => {
                if let Ok(s) = serde_json::to_string(&v) {
                    *self.current_content_mut() = s;
                    self.revalidate_force();
                    self.save_workspace();
                    ctx.toast("已压缩为单行 JSON");
                }
            }
            Err(e) => ctx.toast(format!("压缩失败 · {e}")),
        }
    }

    fn sort_keys(&mut self, descending: bool, ctx: &mut PluginCtx) {
        match editor_engine::repair_and_parse_json(self.current_content()) {
            Ok((v, _)) => {
                let sorted = sort_value_keys(v, descending);
                if let Some(s) =
                    editor_engine::format_value_with_indent(&sorted, self.store.indent_spaces)
                {
                    *self.current_content_mut() = s;
                    self.revalidate_force();
                    self.save_workspace();
                    ctx.toast(if descending {
                        "已按 Key 降序 (Z→A) 递归排序"
                    } else {
                        "已按 Key 升序 (A→Z) 递归排序"
                    });
                }
            }
            Err(e) => ctx.toast(format!("排序失败 · {e}")),
        }
    }

    fn toggle_escape(&mut self, ctx: &mut PluginCtx) {
        let text = self.current_content().trim().to_string();
        if text.is_empty() {
            return;
        }
        if (text.starts_with('"') && text.ends_with('"') && text.contains("\\\""))
            || text.contains("\\\"")
        {
            let candidate = if text.starts_with('"') && text.ends_with('"') {
                text
            } else {
                format!("\"{text}\"")
            };
            if let Ok(unescaped) = serde_json::from_str::<String>(&candidate) {
                *self.current_content_mut() = unescaped;
                self.revalidate_force();
                self.save_workspace();
                ctx.toast("已智能去除转义符");
                return;
            }
        }
        if let Ok(escaped) = serde_json::to_string(self.current_content()) {
            *self.current_content_mut() = escaped;
            self.revalidate_force();
            self.save_workspace();
            ctx.toast("已转义为 JSON 字符串");
        }
    }

    fn toggle_unicode(&mut self, ctx: &mut PluginCtx) {
        let cur = self.current_content().to_string();
        if cur.contains("\\u") || cur.contains("\\U") {
            let decoded = codegen::decode_unicode(&cur);
            *self.current_content_mut() = decoded;
            self.revalidate_force();
            self.save_workspace();
            ctx.toast("已将 \\uXXXX Unicode 解码为中文");
        } else {
            let encoded = codegen::encode_unicode(&cur);
            *self.current_content_mut() = encoded;
            self.revalidate_force();
            self.save_workspace();
            ctx.toast("已将非 ASCII 字符编码为 \\uXXXX");
        }
    }

    fn rebuild_tree_rows(&mut self) {
        self.tree_rows.clear();
        self.tree_dirty = false;
        let Some(ref root) = self.parsed else {
            return;
        };
        let search_q = self.tree_search.trim().to_lowercase();
        flatten_tree(
            root,
            "$",
            "root",
            0,
            &self.collapsed_paths,
            &search_q,
            &mut self.tree_rows,
        );
    }

    fn recompute_diff(&mut self) {
        self.diff_dirty = false;
        self.diff_items.clear();
        self.diff_error = None;
        let Some(ref left) = self.parsed else {
            self.diff_error = Some("左侧当前标签 JSON 无效，无法对比".to_string());
            return;
        };
        let rtrim = self.diff_right.trim();
        if rtrim.is_empty() {
            return;
        }
        match editor_engine::repair_and_parse_json(rtrim) {
            Ok((right, _)) => {
                self.diff_items = codegen::compute_json_diff(left, &right);
            }
            Err(e) => {
                self.diff_error = Some(format!("右侧对比 JSON 语法错误: {e}"));
            }
        }
    }

    fn recompute_convert(&mut self) {
        let Some(ref val) = self.parsed else {
            self.convert_output = "// 当前标签内容不是有效的 JSON，请先修正语法错误".to_string();
            return;
        };
        self.convert_output = match self.convert_lang {
            0 => codegen::to_typescript(val, "Root"),
            1 => codegen::to_rust_structs(val, "Root"),
            2 => codegen::to_go_structs(val, "Root"),
            _ => codegen::to_yaml(val),
        };
    }

    fn collapse_all_tree(&mut self) {
        self.collapsed_paths.clear();
        if let Some(ref root) = self.parsed {
            collect_container_paths(root, "$", 0, &mut self.collapsed_paths);
        }
        self.tree_dirty = true;
    }
}

fn sort_value_keys(v: Value, desc: bool) -> Value {
    match v {
        Value::Object(map) => {
            let mut entries: Vec<(String, Value)> = map.into_iter().collect();
            if desc {
                entries.sort_by(|a, b| b.0.cmp(&a.0));
            } else {
                entries.sort_by(|a, b| a.0.cmp(&b.0));
            }
            let mut sorted = Map::new();
            for (k, val) in entries {
                sorted.insert(k, sort_value_keys(val, desc));
            }
            Value::Object(sorted)
        }
        Value::Array(arr) => {
            Value::Array(arr.into_iter().map(|x| sort_value_keys(x, desc)).collect())
        }
        other => other,
    }
}

fn collect_container_paths(v: &Value, path: &str, depth: usize, set: &mut HashSet<String>) {
    if depth >= 1 {
        match v {
            Value::Object(m) if !m.is_empty() => {
                set.insert(path.to_string());
            }
            Value::Array(a) if !a.is_empty() => {
                set.insert(path.to_string());
            }
            _ => {}
        }
    }
    match v {
        Value::Object(m) => {
            for (k, child) in m {
                collect_container_paths(child, &format!("{path}.{k}"), depth + 1, set);
            }
        }
        Value::Array(a) => {
            for (i, child) in a.iter().enumerate() {
                collect_container_paths(child, &format!("{path}[{i}]"), depth + 1, set);
            }
        }
        _ => {}
    }
}

fn flatten_tree(
    val: &Value,
    path: &str,
    key_label: &str,
    depth: usize,
    collapsed: &HashSet<String>,
    search: &str,
    out: &mut Vec<TreeRow>,
) {
    let is_collapsed = collapsed.contains(path);
    let (is_container, preview, color) = match val {
        Value::Object(m) => (true, format!("{{ {} keys }}", m.len()), Color::hex(0x94a3b8)),
        Value::Array(a) => (true, format!("[ {} items ]", a.len()), Color::hex(0x94a3b8)),
        Value::String(s) => (
            false,
            format!("\"{}\"", truncate_str(s, 72)),
            Color::hex(0x4ade80),
        ),
        Value::Number(n) => (false, n.to_string(), Color::hex(0x38bdf8)),
        Value::Bool(b) => (false, b.to_string(), Color::hex(0xc084fc)),
        Value::Null => (false, "null".to_string(), Color::hex(0x9ca3af)),
    };

    let matches_search = search.is_empty()
        || key_label.to_lowercase().contains(search)
        || preview.to_lowercase().contains(search)
        || path.to_lowercase().contains(search);

    if matches_search || is_container {
        out.push(TreeRow {
            path: path.to_string(),
            depth,
            key_label: key_label.to_string(),
            value_preview: preview,
            value_color: color,
            is_container,
            collapsed: is_collapsed,
            raw_value: serde_json::to_string_pretty(val).unwrap_or_default(),
        });
    }

    if is_container && !is_collapsed {
        match val {
            Value::Object(m) => {
                for (k, child) in m {
                    flatten_tree(
                        child,
                        &format!("{path}.{k}"),
                        k,
                        depth + 1,
                        collapsed,
                        search,
                        out,
                    );
                }
            }
            Value::Array(a) => {
                for (i, child) in a.iter().enumerate() {
                    flatten_tree(
                        child,
                        &format!("{path}[{i}]"),
                        &format!("[{i}]"),
                        depth + 1,
                        collapsed,
                        search,
                        out,
                    );
                }
            }
            _ => {}
        }
    }
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i >= max_chars {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

impl WindowPlugin for JsonEditorPlugin {
    fn meta(&self) -> WindowPluginMeta {
        WindowPluginMeta {
            id: PLUGIN_ID,
            name: "JSON 编辑器",
            uses_sub_input: false,
            sub_input_placeholder: "",
            default_size: (900, 620),
            min_size: (680, 440),
        }
    }

    fn on_enter(&mut self, initial_query: &str, ctx: &mut PluginCtx) {
        let trimmed = initial_query.trim();
        if trimmed.is_empty() {
            return;
        }
        let formatted = match editor_engine::repair_and_parse_json(trimmed) {
            Ok((v, _)) => editor_engine::format_value_with_indent(&v, self.store.indent_spaces)
                .unwrap_or_else(|| trimmed.to_string()),
            Err(_) => trimmed.to_string(),
        };

        // If current tab already has meaningful user content different from the default stub,
        // open a fresh tab so previous JSON isn't silently overwritten.
        let cur = self.current_content().trim();
        let is_default_or_empty = cur.is_empty() || cur == "{}" || cur == "{\n  \n}" || cur == "{\n}";
        if is_default_or_empty || cur == formatted.trim() {
            *self.current_content_mut() = formatted;
            self.revalidate_force();
            self.save_workspace();
        } else {
            self.add_tab(Some(formatted));
        }
        ctx.toast("已自动识别并格式化载入 JSON 内容");
    }

    fn on_exit(&mut self) {
        self.save_workspace();
    }

    fn pre_input_keys(&mut self, ui: &mut Ui<'_>, ctx: &mut PluginCtx) {
        // Ctrl+F -> Toggle inline Find bar
        if ui.shortcut_pressed(Shortcut::command('f')) {
            self.find_open = true;
            self.want_focus_find = true;
            self.recompute_find_matches();
        }
        // Ctrl+T -> New JSON tab
        if ui.shortcut_pressed(Shortcut::command('t')) {
            self.add_tab(None);
        }
        // Ctrl+Shift+F -> Format JSON
        if ui.shortcut_pressed(Shortcut::command('f').shift()) {
            self.format_pretty(ctx);
        }

        // Escape inside Find bar closes Find bar instead of closing the window
        if self.find_open && ui.take_key(Key::Escape) {
            self.find_open = false;
            return;
        }

        // Monaco/CodeMirror smart editing keys when Code textarea is focused!
        if self.view == EditorView::Code && self.editor_focused {
            let content = self.current_content().to_string();
            let indent = self.store.indent_spaces;

            let shift_tab = Shortcut {
                mods: Mods {
                    shift: true,
                    ..Mods::default()
                },
                key: Key::Tab.into(),
            };
            if ui.take_key(Key::Enter) {
                let op = editor_engine::compute_smart_enter(
                    &content,
                    self.last_anchor,
                    self.last_caret,
                    indent,
                );
                self.pending_edit_op = Some(op);
            } else if ui.shortcut_pressed(shift_tab) {
                let _ = ui.take_key(Key::Tab);
                if let Some(op) = editor_engine::compute_smart_tab(
                    &content,
                    self.last_anchor,
                    self.last_caret,
                    indent,
                    true,
                ) {
                    self.pending_edit_op = Some(op);
                }
            } else if ui.take_key(Key::Tab) {
                if let Some(op) = editor_engine::compute_smart_tab(
                    &content,
                    self.last_anchor,
                    self.last_caret,
                    indent,
                    false,
                ) {
                    self.pending_edit_op = Some(op);
                }
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui<'_>, ctx: &mut PluginCtx) {
        let t = ui.theme();

        // 1. Top uTools-style Multi-Tab + View Switcher Bar
        let mut switch_tab: Option<usize> = None;
        let mut close_tab_idx: Option<usize> = None;
        let mut add_new_tab = false;

        ui.row()
            .w_fill()
            .px(10)
            .py(6)
            .gap(6)
            .items_center()
            .bg(t.surface)
            .children(|ui| {
                for (i, tab) in self.store.tabs.iter().enumerate() {
                    let is_active = i == self.store.active_tab;
                    let mut pill = ui.row().px(8).py(4).gap(6).rounded_md().items_center();
                    if is_active {
                        pill = pill.bg(t.background).border(1.0, t.accent.alpha(0.55));
                    } else {
                        pill = pill.hover(|s| s.bg(t.muted));
                    }
                    let (_, resp) = pill.children_with_response(|ui| {
                        ui.text(&tab.title)
                            .text_sm()
                            .font_medium()
                            .text_color(if is_active {
                                t.foreground
                            } else {
                                t.muted_foreground
                            });
                        if self.store.tabs.len() > 1 {
                            let x_btn = ui.button("×").ghost().small().response();
                            if x_btn.clicked() {
                                close_tab_idx = Some(i);
                            }
                        }
                    });
                    if resp.hovered() {
                        ui.set_cursor(CursorIcon::Pointer);
                    }
                    if resp.clicked() && close_tab_idx.is_none() {
                        switch_tab = Some(i);
                    }
                }

                let plus_resp = ui
                    .button("+")
                    .ghost()
                    .small()
                    .tooltip("新建 JSON 标签页 (Ctrl+T)")
                    .response();
                if plus_resp.hovered() {
                    ui.set_cursor(CursorIcon::Pointer);
                }
                if plus_resp.clicked() {
                    add_new_tab = true;
                }

                ui.spacer();

                if ui
                    .button("查找")
                    .icon(IconName::Search)
                    .ghost()
                    .small()
                    .tooltip("在 JSON 中查找 (Ctrl+F)")
                    .clicked()
                {
                    self.find_open = !self.find_open;
                    if self.find_open {
                        self.want_focus_find = true;
                        self.recompute_find_matches();
                    }
                }

                let views = [
                    (EditorView::Code, "代码"),
                    (EditorView::Tree, "树形"),
                    (EditorView::Diff, "对比"),
                    (EditorView::Convert, "转换"),
                ];
                for (v, label) in views {
                    let btn = ui.button(label).small();
                    let clicked = if self.view == v {
                        btn.primary().clicked()
                    } else {
                        btn.outline().clicked()
                    };
                    if clicked {
                        self.view = v;
                        if v == EditorView::Tree {
                            self.tree_dirty = true;
                        } else if v == EditorView::Diff {
                            self.diff_dirty = true;
                        } else if v == EditorView::Convert {
                            self.recompute_convert();
                        }
                    }
                }
            });

        if let Some(ci) = close_tab_idx {
            self.close_tab(ci);
        } else if let Some(si) = switch_tab
            && si != self.store.active_tab
        {
            self.store.active_tab = si;
            self.collapsed_paths.clear();
            self.revalidate_force();
            self.save_workspace();
        }
        if add_new_tab {
            self.add_tab(None);
        }

        ui.separator();

        // 2. Main Body according to active view
        match self.view {
            EditorView::Code => self.render_code_view(ui, ctx),
            EditorView::Tree => self.render_tree_view(ui, ctx),
            EditorView::Diff => self.render_diff_view(ui, ctx),
            EditorView::Convert => self.render_convert_view(ui, ctx),
        }

        // 3. Optional live JS filter preview drawer
        if self.js_preview_open
            && let Some(ref res) = self.js_result.clone()
        {
            ui.separator();
            ui.column()
                .w_fill()
                .h(145)
                .px(12)
                .py(6)
                .gap(4)
                .bg(t.surface)
                .children(|ui| {
                    ui.row().w_fill().items_center().gap(8).children(|ui| {
                        ui.text("JS 过滤实时结果").text_sm().font_semibold();
                        ui.spacer();
                        if let Ok(ok_str) = res {
                            if ui.button("复制结果").outline().small().clicked() {
                                ui.copy_text(ok_str);
                                ctx.toast("已复制 JS 过滤结果");
                            }
                            if ui.button("应用到编辑器").primary().small().clicked() {
                                *self.current_content_mut() = ok_str.clone();
                                self.js_expr.clear();
                                self.js_last_expr.clear();
                                self.js_result = None;
                                self.js_preview_open = false;
                                self.revalidate_force();
                                self.save_workspace();
                                ctx.toast("已将过滤结果应用到当前标签");
                            }
                        }
                        if ui.button("收起").ghost().small().clicked() {
                            self.js_preview_open = false;
                        }
                    });
                    match res {
                        Ok(ok_str) => {
                            let mut preview = ok_str.clone();
                            ui.textarea(&mut preview)
                                .mono()
                                .read_only()
                                .w_fill()
                                .h_fill();
                        }
                        Err(err) => {
                            ui.text(format_args!("✗ {err}"))
                                .text_sm()
                                .text_color(Color::hex(0xf87171));
                        }
                    }
                });
        }

        ui.separator();

        // 4. Bottom uTools-style `this | JS 过滤` + Compact Icon Toolbar (matching Screenshot 2!)
        ui.row()
            .w_fill()
            .h(40)
            .px(8)
            .gap(4)
            .items_center()
            .bg(t.surface)
            .children(|ui| {
                ui.row()
                    .px(8)
                    .py(4)
                    .rounded_sm()
                    .bg(t.background)
                    .items_center()
                    .children(|ui| {
                        ui.text("this")
                            .text_sm()
                            .font_semibold()
                            .text_color(t.muted_foreground);
                    });

                let prev_expr = self.js_expr.clone();
                ui.text_input(&mut self.js_expr)
                    .placeholder(r#"JS 过滤; 示例 ".key.subkey"、"[0][1]"、".map(x=>x.val)""#)
                    .small()
                    .w_fill();
                if self.js_expr != prev_expr {
                    self.recompute_js_filter();
                }

                if ui
                    .button("{}")
                    .ghost()
                    .small()
                    .tooltip(format!(
                        "格式化 / 容错修复 JSON（当前 {} 空格缩进，Ctrl+Shift+F）",
                        self.store.indent_spaces
                    ))
                    .clicked()
                {
                    self.format_pretty(ctx);
                }
                if ui
                    .button("⤓")
                    .ghost()
                    .small()
                    .tooltip("全部折叠（收起子级块）")
                    .clicked()
                {
                    self.fold_all(ctx);
                }
                if ui
                    .button("⤒")
                    .ghost()
                    .small()
                    .tooltip("全部展开")
                    .clicked()
                {
                    self.unfold_all(ctx);
                }
                if ui
                    .button("><")
                    .ghost()
                    .small()
                    .tooltip("压缩为单行")
                    .clicked()
                {
                    self.minify(ctx);
                }
                if ui
                    .button("⇅")
                    .ghost()
                    .small()
                    .tooltip("按 Key 字典序递归排序")
                    .clicked()
                {
                    self.sort_keys(false, ctx);
                }
                if ui
                    .button("\\\"")
                    .ghost()
                    .small()
                    .tooltip("智能转义 / 去除转义")
                    .clicked()
                {
                    self.toggle_escape(ctx);
                }
                if ui
                    .button("\\u")
                    .ghost()
                    .small()
                    .tooltip("Unicode (\\uXXXX) 与中文互转")
                    .clicked()
                {
                    self.toggle_unicode(ctx);
                }
                if ui
                    .button(if self.store.indent_spaces == 2 {
                        "2sp"
                    } else {
                        "4sp"
                    })
                    .ghost()
                    .small()
                    .tooltip("切换 2 空格 / 4 空格缩进")
                    .clicked()
                {
                    self.store.indent_spaces = if self.store.indent_spaces == 2 { 4 } else { 2 };
                    self.format_pretty(ctx);
                }
                if ui
                    .button("粘贴")
                    .ghost()
                    .small()
                    .tooltip("从剪贴板导入并自动格式化")
                    .clicked()
                {
                    if let Some(clip) = ui.clipboard_text() {
                        *self.current_content_mut() = clip;
                        self.format_pretty(ctx);
                    } else {
                        ctx.toast("剪贴板中没有文本");
                    }
                }
                if ui
                    .button("")
                    .icon(IconName::Copy)
                    .icon_only()
                    .ghost()
                    .small()
                    .tooltip("复制当前 JSON 内容")
                    .clicked()
                {
                    ui.copy_text(self.current_content());
                    ctx.toast("已复制 JSON 到剪贴板");
                }
            });
    }
}

impl JsonEditorPlugin {
    fn render_code_view(&mut self, ui: &mut Ui<'_>, ctx: &mut PluginCtx) {
        let t = ui.theme();
        let dark = t.is_dark();
        let editor_bg = if dark {
            Color::hex(0x1e1e1e)
        } else {
            Color::hex(0xffffff)
        };
        let gutter_bg = if dark {
            Color::hex(0x1e1e1e)
        } else {
            Color::hex(0xf6f7f9)
        };
        let status_color = match self.status_ok {
            Some(true) => Color::hex(0x22c55e),
            Some(false) => Color::hex(0xef4444),
            None => t.muted_foreground,
        };

        // Optional inline Ctrl+F find bar
        if self.find_open {
            let mut jump_to_match = false;
            ui.row()
                .w_fill()
                .px(12)
                .py(5)
                .gap(6)
                .items_center()
                .bg(t.surface)
                .children(|ui| {
                    let prev = self.find_query.clone();
                    let resp = ui
                        .text_input(&mut self.find_query)
                        .placeholder("查找键名或文本…")
                        .small()
                        .w(240)
                        .response();
                    if self.want_focus_find {
                        ui.focus(&resp);
                        self.want_focus_find = false;
                    }
                    if self.find_query != prev {
                        self.recompute_find_matches();
                        jump_to_match = true;
                    }
                    if resp.submitted() && !self.find_matches.is_empty() {
                        self.find_index = (self.find_index + 1) % self.find_matches.len();
                        jump_to_match = true;
                    }
                    let count_lbl = if self.find_query.trim().is_empty() {
                        "0 / 0".to_string()
                    } else if self.find_matches.is_empty() {
                        "无匹配".to_string()
                    } else {
                        format!("{} / {}", self.find_index + 1, self.find_matches.len())
                    };
                    ui.text(&count_lbl).text_sm().muted().w(58);
                    if ui.button("上一个").ghost().small().clicked()
                        && !self.find_matches.is_empty()
                    {
                        self.find_index = if self.find_index == 0 {
                            self.find_matches.len() - 1
                        } else {
                            self.find_index - 1
                        };
                        jump_to_match = true;
                    }
                    if ui.button("下一个").ghost().small().clicked()
                        && !self.find_matches.is_empty()
                    {
                        self.find_index = (self.find_index + 1) % self.find_matches.len();
                        jump_to_match = true;
                    }
                    ui.spacer();
                    if ui.button("×").ghost().small().clicked() {
                        self.find_open = false;
                    }
                });
            if jump_to_match && let Some(r) = self.find_matches.get(self.find_index) {
                self.pending_caret = Some(r.end);
            }
            ui.separator();
        }

        let idx = self.store.active_tab.min(self.store.tabs.len() - 1);
        let prev_text = self.store.tabs[idx].content.clone();

        // Compute highlights BEFORE rendering textarea:
        // 1. Matching `{}` / `[]` pair (greenish outline-like highlight just like Screenshot 2!)
        // 2. Syntax error line highlight (soft red)
        // 3. Find search matches (amber/yellow)
        let bracket_pair = editor_engine::find_matching_bracket(&prev_text, self.last_caret);
        let error_range = self
            .last_error_line
            .and_then(|ln| editor_engine::line_byte_range(&prev_text, ln));
        let active_line_0 = editor_engine::byte_to_line(&prev_text, self.last_caret);
        let line_count = prev_text.bytes().filter(|&b| b == b'\n').count() + 1;
        let scroll_y = self.editor_scroll_y;
        let error_line_opt = self.last_error_line;
        let folds_snapshot = self.cached_folds.clone();

        let mut clicked_fold_line: Option<usize> = None;
        let mut editor_resp_opt: Option<cpui::Response> = None;

        ui.column().fill().children(|ui| {
            // Editor body: Left Line-Number + Fold Gutter | Right Smart Monospace Textarea
            ui.row().fill().bg(editor_bg).children(|ui| {
                // Pixel-synced Line Number & Fold Gutter
                let gutter_resp = ui.canvas(54, Sizing::FILL).paint(|p| {
                    let (gw, gh) = p.size();
                    p.rect(Rect::new(0.0, 0.0, gw, gh), gutter_bg);
                    p.line(
                        (gw - 0.5, 0.0),
                        (gw - 0.5, gh),
                        1.0,
                        if dark {
                            Color::hex(0x2b2b2f)
                        } else {
                            Color::hex(0xe2e6ee)
                        },
                    );

                    // Match cpui::textarea's exact mono font & line advance (`14px` font -> ~19.6px line)
                    let font = Font::mono(t.font_size);
                    let line_h = (t.font_size * 1.42).round();
                    let top_pad = 6.0f32;

                    let first_vis = ((scroll_y / line_h).floor().max(0.0) as usize).min(line_count);
                    let visible_lines = (gh / line_h).ceil() as usize + 2;
                    let end_vis = (first_vis + visible_lines).min(line_count);

                    for ln in first_vis..end_vis {
                        let y = top_pad + (ln as f32) * line_h - scroll_y;
                        if y + line_h < 0.0 || y > gh {
                            continue;
                        }
                        let is_active = ln == active_line_0;
                        let is_err = error_line_opt == Some(ln + 1);

                        if is_active {
                            p.rect(
                                Rect::new(0.0, y, gw - 1.0, line_h),
                                if dark {
                                    Color::hex(0x2a2d32)
                                } else {
                                    Color::hex(0xe8eef8)
                                },
                            );
                        }
                        if is_err {
                            p.circle((6.0, y + line_h * 0.5), 3.0, 3.0, Color::hex(0xef4444));
                        }

                        let num_str = format!("{}", ln + 1);
                        let num_w = p.measure(font, &num_str);
                        let num_color = if is_err {
                            Color::hex(0xf87171)
                        } else if is_active {
                            if dark {
                                Color::hex(0xe2e8f0)
                            } else {
                                Color::hex(0x0f172a)
                            }
                        } else if dark {
                            Color::hex(0x6e7681)
                        } else {
                            Color::hex(0x94a3b8)
                        };
                        p.text(font, ((32.0 - num_w).max(10.0), y + 1.0), &num_str, num_color);

                        if let Some(&fk) = folds_snapshot.get(ln) {
                            match fk {
                                LineFoldKind::Expanded { .. } => {
                                    p.text(
                                        font,
                                        (37.0, y + 1.0),
                                        "⌄",
                                        if is_active {
                                            Color::hex(0xcbd5e1)
                                        } else {
                                            Color::hex(0x6e7681)
                                        },
                                    );
                                }
                                LineFoldKind::Collapsed { .. } => {
                                    p.text(font, (37.0, y + 1.0), "›", Color::hex(0x60a5fa));
                                }
                                LineFoldKind::None => {}
                            }
                        }
                    }
                });

                if gutter_resp.hovered() {
                    ui.set_cursor(CursorIcon::Pointer);
                }
                if gutter_resp.clicked()
                    && let Some((_, py)) = ui.pointer()
                {
                    let line_h = (t.font_size * 1.42).round();
                    let rel_y = py - gutter_resp.rect().y - 6.0 + scroll_y;
                    if rel_y >= 0.0 {
                        let clicked_ln = (rel_y / line_h).floor() as usize;
                        if clicked_ln < line_count
                            && !matches!(folds_snapshot.get(clicked_ln), Some(LineFoldKind::None) | None)
                        {
                            clicked_fold_line = Some(clicked_ln);
                        }
                    }
                }

                // Right Smart Monospace Textarea
                ui.column().fill().pt(4).pl(6).pr(4).children(|ui| {
                    let mut ta = ui
                        .textarea(&mut self.store.tabs[idx].content)
                        .mono()
                        .no_wrap()
                        .unframed()
                        .w_fill()
                        .h_fill()
                        .placeholder("在此输入或粘贴 JSON（输入 { 自动补全，在 {} 中间按回车自动展开缩进）…");

                    if let Some((open, close)) = bracket_pair {
                        let br_col = if dark {
                            Color::hex(0x22c55e).alpha(0.32)
                        } else {
                            Color::hex(0x16a34a).alpha(0.24)
                        };
                        ta = ta.highlight(open..open + 1, br_col);
                        ta = ta.highlight(close..close + 1, br_col);
                    }
                    if let Some(ref er) = error_range
                        && !er.is_empty()
                    {
                        ta = ta.highlight(er.clone(), Color::hex(0xef4444).alpha(0.20));
                    }
                    for (mi, mr) in self.find_matches.iter().enumerate() {
                        let col = if mi == self.find_index {
                            Color::hex(0xf59e0b).alpha(0.55)
                        } else {
                            Color::hex(0xf59e0b).alpha(0.22)
                        };
                        ta = ta.highlight(mr.clone(), col);
                    }

                    let resp = ta.response();
                    editor_resp_opt = Some(resp);
                });
            });

            ui.separator();

            // Compact bottom status strip (line/col + validation + quick clear)
            ui.row()
                .w_fill()
                .px(12)
                .py(4)
                .gap(10)
                .items_center()
                .bg(t.surface)
                .children(|ui| {
                    ui.text(&self.status_msg).text_sm().text_color(status_color);
                    if let Some(ref err_line) = self.error_context {
                        ui.text(err_line)
                            .text_sm()
                            .text_color(Color::hex(0xf87171))
                            .truncate();
                    }
                    ui.spacer();
                    let col_1 = {
                        let c = self.last_caret.min(self.store.tabs[idx].content.len());
                        let ls = self.store.tabs[idx].content[..c]
                            .rfind('\n')
                            .map_or(0, |i| i + 1);
                        self.store.tabs[idx].content[ls..c].chars().count() + 1
                    };
                    ui.text(format_args!("Ln {}, Col {}", active_line_0 + 1, col_1))
                        .text_sm()
                        .muted();
                    if ui.button("示例").ghost().small().clicked() {
                        self.store.tabs[idx].content = r#"{"app":"RTools","version":"0.2.0","editor":"Smart JSON","users":[{"id":1,"name":"Alice","age":28,"active":true},{"id":2,"name":"Bob","age":16,"active":false},{"id":3,"name":"Charlie","age":32,"active":true}]}"#.to_string();
                        self.format_pretty(ctx);
                    }
                    if ui.button("清空").ghost().small().clicked() {
                        self.store.tabs[idx].content.clear();
                        self.revalidate_force();
                    }
                });
        });

        // Apply gutter fold toggle if user clicked a `⌄` / `›` chevron
        if let Some(ln) = clicked_fold_line
            && let Some(updated) =
                editor_engine::toggle_fold_on_line(&self.store.tabs[idx].content, ln, self.store.indent_spaces)
        {
            self.store.tabs[idx].content = updated;
            self.revalidate_force();
            self.save_workspace();
        }

        // Sync scroll offset, caret, smart Enter/Tab ops, and auto-close pairs with `ui.textarea`!
        if let Some(resp) = editor_resp_opt {
            self.editor_focused = resp.focused();
            if let Some(sm) = ui.scroll_metrics(&resp) {
                self.editor_scroll_y = sm.offset;
            }

            if let Some(op) = self.pending_edit_op.take() {
                ui.replace_text(&resp, op.range, &op.replacement);
                ui.select_text(&resp, op.new_caret..op.new_caret);
                self.last_caret = op.new_caret;
                self.last_anchor = op.new_caret;
            } else if let Some(caret_pos) = self.pending_caret.take() {
                let c = caret_pos.min(self.store.tabs[idx].content.len());
                ui.select_text(&resp, c..c);
                self.last_caret = c;
                self.last_anchor = c;
            } else if let Some(sel) = ui.text_selection(&resp) {
                self.last_caret = sel.caret;
                self.last_anchor = sel.anchor;

                let cur_text = &self.store.tabs[idx].content;
                if *cur_text != prev_text {
                    if let Some(pair_op) =
                        editor_engine::compute_post_edit_pair_op(&prev_text, cur_text, sel.caret)
                    {
                        ui.replace_text(&resp, pair_op.range, &pair_op.replacement);
                        ui.select_text(&resp, pair_op.new_caret..pair_op.new_caret);
                        self.last_caret = pair_op.new_caret;
                        self.last_anchor = pair_op.new_caret;
                    } else if cur_text.len() >= prev_text.len() + 6
                        && !cur_text.contains('\n')
                        && (prev_text.trim().is_empty()
                            || prev_text.trim() == "{}"
                            || prev_text.trim() == "{\n  \n}")
                        && let Ok((v, _)) = editor_engine::repair_and_parse_json(cur_text)
                        && let Some(pretty) =
                            editor_engine::format_value_with_indent(&v, self.store.indent_spaces)
                    {
                        // Auto-format pasted minified/escaped JSON into a clean editor
                        let len_all = cur_text.len();
                        ui.replace_text(&resp, 0..len_all, &pretty);
                        ctx.toast("已自动格式化粘贴的 JSON");
                    }
                }
            }
        }

        self.revalidate_if_needed();
    }

    fn render_tree_view(&mut self, ui: &mut Ui<'_>, ctx: &mut PluginCtx) {
        let t = ui.theme();
        if self.tree_dirty {
            self.rebuild_tree_rows();
        }

        ui.row()
            .w_fill()
            .px(12)
            .py(6)
            .gap(8)
            .items_center()
            .bg(t.background)
            .children(|ui| {
                let prev = self.tree_search.clone();
                ui.text_input(&mut self.tree_search)
                    .placeholder("搜索 Key / Value / JSONPath…")
                    .small()
                    .w(240);
                if self.tree_search != prev {
                    self.tree_dirty = true;
                }
                if ui.button("全部展开").outline().small().clicked() {
                    self.collapsed_paths.clear();
                    self.tree_dirty = true;
                }
                if ui.button("全部折叠").outline().small().clicked() {
                    self.collapse_all_tree();
                }
                ui.spacer();
                ui.text(format_args!("共 {} 个可见节点", self.tree_rows.len()))
                    .text_sm()
                    .muted();
            });

        ui.separator();

        if self.parsed.is_none() {
            ui.column().fill().p(28).items_center().children(|ui| {
                ui.text("当前 JSON 存在语法错误或为空，无法生成树形视图")
                    .muted();
            });
            return;
        }

        let rows = self.tree_rows.clone();
        let mut toggle_path: Option<String> = None;
        let mut copy_path_str: Option<String> = None;
        let mut copy_val_str: Option<String> = None;

        ui.list(rows.len()).row_height(30).fill().show(|ui, i| {
            let row = &rows[i];
            let indent_px = (row.depth as f32 * 18.0).min(240.0);
            let row_bg = if i % 2 == 1 {
                t.background.mix(t.foreground, 0.02)
            } else {
                t.background
            };
            ui.row()
                .fill()
                .pl(12.0 + indent_px)
                .pr(10)
                .gap(6)
                .items_center()
                .bg(row_bg)
                .children(|ui| {
                    if row.is_container {
                        let arrow = if row.collapsed { "▸" } else { "▾" };
                        let btn = ui.button(arrow).ghost().small().w(24).response();
                        if btn.hovered() {
                            ui.set_cursor(CursorIcon::Pointer);
                        }
                        if btn.clicked() {
                            toggle_path = Some(row.path.clone());
                        }
                    } else {
                        ui.row().w(24).children(|_| {});
                    }

                    ui.text(&row.key_label)
                        .text_sm()
                        .font_semibold()
                        .text_color(if t.is_dark() {
                            Color::hex(0x93c5fd)
                        } else {
                            Color::hex(0x1d4ed8)
                        });
                    ui.text(":").text_sm().muted();
                    ui.text(&row.value_preview)
                        .text_sm()
                        .text_color(row.value_color)
                        .w_fill()
                        .truncate();

                    if ui.button("路径").ghost().small().tooltip(&row.path).clicked() {
                        copy_path_str = Some(row.path.clone());
                    }
                    if ui.button("复制值").ghost().small().clicked() {
                        copy_val_str = Some(row.raw_value.clone());
                    }
                });
        });

        if let Some(p) = toggle_path {
            if !self.collapsed_paths.remove(&p) {
                self.collapsed_paths.insert(p);
            }
            self.tree_dirty = true;
        }
        if let Some(p) = copy_path_str {
            let js_path = p.strip_prefix('$').unwrap_or(&p);
            ui.copy_text(js_path);
            ctx.toast(format!("已复制路径: {js_path}"));
        }
        if let Some(v) = copy_val_str {
            ui.copy_text(&v);
            ctx.toast("已复制节点 JSON 值");
        }
    }

    fn render_diff_view(&mut self, ui: &mut Ui<'_>, ctx: &mut PluginCtx) {
        let t = ui.theme();
        if self.diff_dirty {
            self.recompute_diff();
        }

        ui.row().fill().p(10).gap(10).children(|ui| {
            ui.column().w(340).h_fill().gap(6).children(|ui| {
                ui.row().w_fill().items_center().gap(6).children(|ui| {
                    ui.text("对比目标 JSON (右侧)").text_sm().font_semibold();
                    ui.spacer();
                    if ui.button("粘贴").outline().small().clicked() {
                        if let Some(c) = ui.clipboard_text() {
                            self.diff_right = c;
                            self.diff_dirty = true;
                            ctx.toast("已粘贴对比 JSON");
                        }
                    }
                    if ui.button("同步左侧").ghost().small().clicked() {
                        self.diff_right = self.current_content().to_string();
                        self.diff_dirty = true;
                    }
                });
                let prev = self.diff_right.clone();
                ui.textarea(&mut self.diff_right)
                    .mono()
                    .placeholder("在此粘贴待对比的第二份 JSON…")
                    .w_fill()
                    .h_fill();
                if self.diff_right != prev {
                    self.diff_dirty = true;
                }
            });

            ui.vertical_separator();

            ui.column().fill().gap(6).children(|ui| {
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    ui.text("结构化差异结果").text_sm().font_semibold();
                    if self.diff_error.is_none() && !self.diff_right.trim().is_empty() {
                        if self.diff_items.is_empty() {
                            ui.badge("✓ 两份 JSON 完全一致").success();
                        } else {
                            ui.badge(format_args!("共 {} 处差异", self.diff_items.len()))
                                .primary();
                        }
                    }
                });

                if let Some(ref err) = self.diff_error {
                    ui.text(err).text_sm().text_color(Color::hex(0xef4444));
                } else if self.diff_right.trim().is_empty() {
                    ui.text("请在左侧输入框粘贴另一份 JSON，即可实时逐字段比对差异")
                        .text_sm()
                        .muted();
                } else if self.diff_items.is_empty() {
                    ui.text("✓ 结构与所有字段值均完全相同（忽略空格与键顺序）")
                        .text_sm()
                        .text_color(Color::hex(0x22c55e));
                } else {
                    let diffs = self.diff_items.clone();
                    ui.list(diffs.len()).row_height(48).fill().show(|ui, i| {
                        let d = &diffs[i];
                        let (tag, col) = match d.kind {
                            codegen::DiffKind::Added => ("+ 新增", Color::hex(0x22c55e)),
                            codegen::DiffKind::Removed => ("- 删除", Color::hex(0xef4444)),
                            codegen::DiffKind::Changed => ("~ 修改", Color::hex(0xf59e0b)),
                        };
                        ui.column()
                            .fill()
                            .px(8)
                            .py(4)
                            .gap(2)
                            .bg(if i % 2 == 1 {
                                t.surface
                            } else {
                                t.background
                            })
                            .children(|ui| {
                                ui.row().w_fill().gap(8).items_center().children(|ui| {
                                    ui.text(tag).text_sm().font_semibold().text_color(col);
                                    ui.text(&d.path).text_sm().font_medium().truncate();
                                });
                                ui.text(format_args!("{}  →  {}", d.left, d.right))
                                    .text_sm()
                                    .muted()
                                    .truncate();
                            });
                    });
                }
            });
        });
    }

    fn render_convert_view(&mut self, ui: &mut Ui<'_>, ctx: &mut PluginCtx) {
        let t = ui.theme();
        ui.row()
            .w_fill()
            .px(12)
            .py(8)
            .gap(8)
            .items_center()
            .bg(t.background)
            .children(|ui| {
                ui.text("目标格式:").text_sm().muted();
                let langs = [
                    (0usize, "TypeScript Interface"),
                    (1usize, "Rust Struct (serde)"),
                    (2usize, "Go Struct"),
                    (3usize, "YAML"),
                ];
                for (id, label) in langs {
                    let btn = ui.button(label).small();
                    let clicked = if self.convert_lang == id {
                        btn.primary().clicked()
                    } else {
                        btn.outline().clicked()
                    };
                    if clicked {
                        self.convert_lang = id;
                        self.recompute_convert();
                    }
                }
                ui.spacer();
                if ui.button("复制生成代码").primary().small().clicked() {
                    ui.copy_text(&self.convert_output);
                    ctx.toast("已复制转换结果");
                }
            });
        ui.separator();
        ui.column().fill().p(10).children(|ui| {
            let mut out = self.convert_output.clone();
            ui.textarea(&mut out).mono().read_only().w_fill().h_fill();
        });
    }
}

fn main() -> Result<(), cpui::Error> {
    run_window_plugin(JsonEditorPlugin::new())
}
