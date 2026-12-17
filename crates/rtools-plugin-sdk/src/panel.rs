//! Lightweight host-rendered declarative UI protocol (`mode: "panel"`).
//!
//! Plugins using this module compile WITHOUT `cpui`, `winit`, or font/graphics engines
//! (~150–350 KB instead of ~3.2 MB) and cannot run standalone—they stream declarative
//! UI trees over persistent NDJSON stdin/stdout directly to the RTools host window.

use serde::{Deserialize, Serialize};
#[cfg(not(target_arch = "wasm32"))]
use std::io::{self, BufRead, BufReader, BufWriter, Write};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Arc, Mutex};
#[cfg(not(target_arch = "wasm32"))]
use std::thread;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlignMode {
    Start,
    Center,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ButtonVariant {
    #[default]
    Outline,
    Primary,
    Ghost,
    Danger,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BadgeVariant {
    #[default]
    Default,
    Primary,
    Success,
    Danger,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NodeStyle {
    #[serde(default, skip_serializing_if = "is_false")]
    pub fill: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub w_fill: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub h_fill: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub w: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub px: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub py: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gap: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub items: Option<AlignMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub justify: Option<AlignMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bg: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hover_bg: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rounded: Option<String>,
}

fn is_false(v: &bool) -> bool {
    !*v
}

impl NodeStyle {
    pub fn fill(mut self) -> Self {
        self.fill = true;
        self
    }
    pub fn w_fill(mut self) -> Self {
        self.w_fill = true;
        self
    }
    pub fn h_fill(mut self) -> Self {
        self.h_fill = true;
        self
    }
    pub fn w(mut self, w: f32) -> Self {
        self.w = Some(w);
        self
    }
    pub fn h(mut self, h: f32) -> Self {
        self.h = Some(h);
        self
    }
    pub fn p(mut self, p: f32) -> Self {
        self.p = Some(p);
        self
    }
    pub fn px(mut self, px: f32) -> Self {
        self.px = Some(px);
        self
    }
    pub fn py(mut self, py: f32) -> Self {
        self.py = Some(py);
        self
    }
    pub fn gap(mut self, gap: f32) -> Self {
        self.gap = Some(gap);
        self
    }
    pub fn items_center(mut self) -> Self {
        self.items = Some(AlignMode::Center);
        self
    }
    pub fn items_end(mut self) -> Self {
        self.items = Some(AlignMode::End);
        self
    }
    pub fn justify_center(mut self) -> Self {
        self.justify = Some(AlignMode::Center);
        self
    }
    pub fn bg(mut self, c: impl Into<String>) -> Self {
        self.bg = Some(c.into());
        self
    }
    pub fn hover_bg(mut self, c: impl Into<String>) -> Self {
        self.hover_bg = Some(c.into());
        self
    }
    pub fn rounded(mut self, r: impl Into<String>) -> Self {
        self.rounded = Some(r.into());
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PanelNode {
    Row {
        #[serde(default)]
        style: NodeStyle,
        #[serde(default)]
        children: Vec<PanelNode>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        click_action: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        click_value: Option<String>,
    },
    Column {
        #[serde(default)]
        style: NodeStyle,
        #[serde(default)]
        children: Vec<PanelNode>,
    },
    Flow {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gap: Option<f32>,
        #[serde(default, skip_serializing_if = "is_false")]
        w_fill: bool,
        #[serde(default)]
        children: Vec<PanelNode>,
    },
    Scroll {
        #[serde(default = "default_true")]
        fill: bool,
        child: Box<PanelNode>,
    },
    List {
        row_height: f32,
        #[serde(default = "default_true")]
        fill: bool,
        #[serde(default)]
        items: Vec<PanelNode>,
    },
    Text {
        text: String,
        #[serde(default, skip_serializing_if = "is_false")]
        sm: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        semibold: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        medium: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        muted: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        mono: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        truncate: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        align: Option<AlignMode>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        w: Option<f32>,
        #[serde(default, skip_serializing_if = "is_false")]
        w_fill: bool,
    },
    Badge {
        text: String,
        #[serde(default)]
        variant: BadgeVariant,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        close_action: Option<String>,
    },
    Button {
        id: String,
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<String>,
        #[serde(default)]
        variant: ButtonVariant,
        #[serde(default, skip_serializing_if = "is_false")]
        small: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        w: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        h: Option<f32>,
        #[serde(default, skip_serializing_if = "is_false")]
        w_fill: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bg: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hover_bg: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text_color: Option<String>,
        #[serde(default, skip_serializing_if = "is_false")]
        disabled: bool,
    },
    Checkbox {
        id: String,
        checked: bool,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<String>,
    },
    Select {
        id: String,
        selected: usize,
        options: Vec<String>,
        #[serde(default = "default_true")]
        small: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        w: Option<f32>,
    },
    TextInput {
        id: String,
        value: String,
        #[serde(default)]
        rev: u64,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        placeholder: String,
        #[serde(default, skip_serializing_if = "is_false")]
        password: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        revealable: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        small: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        w: Option<f32>,
        #[serde(default, skip_serializing_if = "is_false")]
        w_fill: bool,
    },
    TextArea {
        id: String,
        value: String,
        #[serde(default)]
        rev: u64,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        placeholder: String,
        #[serde(default, skip_serializing_if = "is_false")]
        mono: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        read_only: bool,
        #[serde(default = "default_true")]
        w_fill: bool,
        #[serde(default = "default_true")]
        h_fill: bool,
    },
    FileIcon {
        path: String,
        #[serde(default, skip_serializing_if = "is_false")]
        is_dir: bool,
        #[serde(default = "default_icon_size")]
        size: f32,
    },
    Kbd {
        text: String,
    },
    Spinner,
    Separator {
        #[serde(default, skip_serializing_if = "is_false")]
        vertical: bool,
    },
    Spacer,
    #[serde(other)]
    Unknown,
}

fn default_true() -> bool {
    true
}

fn default_icon_size() -> f32 {
    20.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PanelView {
    #[serde(default)]
    pub uses_sub_input: bool,
    #[serde(default)]
    pub sub_input_placeholder: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preferred_height: Option<f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capture_keys: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_ms: Option<u64>,
    pub root: PanelNode,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PanelEffect {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toast: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy_text: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hide_window: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub close_plugin: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub toggle_theme: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set_sub_query: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reveal_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PanelToHostMsg {
    Render {
        view: PanelView,
    },
    Effect {
        #[serde(flatten)]
        effect: PanelEffect,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum HostToPanelMsg {
    Enter {
        query: String,
        #[serde(default)]
        dark_mode: bool,
    },
    QueryChange {
        query: String,
    },
    Action {
        id: String,
        #[serde(default)]
        value: Option<String>,
    },
    InputChange {
        id: String,
        value: String,
    },
    Key {
        key: String,
        #[serde(default)]
        ctrl: bool,
        #[serde(default)]
        shift: bool,
        #[serde(default)]
        alt: bool,
    },
    DropFiles {
        paths: Vec<String>,
    },
    ThemeChange {
        dark_mode: bool,
    },
    Tick,
    Exit,
    #[serde(other)]
    Unknown,
}

// ---------------------------------------------------------------------------
// Ergonomic Builders
// ---------------------------------------------------------------------------

pub fn row(style: NodeStyle, children: Vec<PanelNode>) -> PanelNode {
    PanelNode::Row {
        style,
        children,
        click_action: None,
        click_value: None,
    }
}

pub fn clickable_row(
    style: NodeStyle,
    action: impl Into<String>,
    value: Option<String>,
    children: Vec<PanelNode>,
) -> PanelNode {
    PanelNode::Row {
        style,
        children,
        click_action: Some(action.into()),
        click_value: value,
    }
}

pub fn col(style: NodeStyle, children: Vec<PanelNode>) -> PanelNode {
    PanelNode::Column { style, children }
}

pub fn sep() -> PanelNode {
    PanelNode::Separator { vertical: false }
}

pub fn vsep() -> PanelNode {
    PanelNode::Separator { vertical: true }
}

pub fn spacer() -> PanelNode {
    PanelNode::Spacer
}

pub fn text(s: impl Into<String>) -> PanelNode {
    PanelNode::Text {
        text: s.into(),
        sm: false,
        semibold: false,
        medium: false,
        muted: false,
        mono: false,
        truncate: false,
        color: None,
        align: None,
        w: None,
        w_fill: false,
    }
}

pub fn btn(id: impl Into<String>, label: impl Into<String>) -> PanelNode {
    PanelNode::Button {
        id: id.into(),
        label: label.into(),
        value: None,
        variant: ButtonVariant::Outline,
        small: true,
        w: None,
        h: None,
        w_fill: false,
        bg: None,
        hover_bg: None,
        text_color: None,
        disabled: false,
    }
}

// ---------------------------------------------------------------------------
// Host Channel & Event Loop Runner (Native child process mode)
// ---------------------------------------------------------------------------

#[cfg(not(target_arch = "wasm32"))]
mod native_runner {
    use super::*;

    #[derive(Clone)]
    pub struct PanelWaker {
        tx: Sender<LoopSignal>,
    }

    impl PanelWaker {
        pub fn wake(&self) {
            let _ = self.tx.send(LoopSignal::Wake);
        }
    }

    #[derive(Clone)]
    pub struct PanelHost {
        out: Arc<Mutex<BufWriter<io::Stdout>>>,
        waker: PanelWaker,
    }

    impl PanelHost {
        pub fn waker(&self) -> PanelWaker {
            self.waker.clone()
        }

        pub fn send_msg(&self, msg: &PanelToHostMsg) {
            if let Ok(mut guard) = self.out.lock()
                && let Ok(json) = serde_json::to_string(msg)
            {
                let _ = writeln!(guard, "{json}");
                let _ = guard.flush();
            }
        }

        pub fn render(&self, view: PanelView) {
            self.send_msg(&PanelToHostMsg::Render { view });
        }

        pub fn effect(&self, effect: PanelEffect) {
            self.send_msg(&PanelToHostMsg::Effect { effect });
        }

        pub fn toast(&self, msg: impl Into<String>) {
            self.effect(PanelEffect {
                toast: Some(msg.into()),
                ..Default::default()
            });
        }

        pub fn copy_text(&self, text: impl Into<String>) {
            self.effect(PanelEffect {
                copy_text: Some(text.into()),
                ..Default::default()
            });
        }

        pub fn hide_window(&self) {
            self.effect(PanelEffect {
                hide_window: true,
                ..Default::default()
            });
        }

        pub fn close_plugin(&self) {
            self.effect(PanelEffect {
                close_plugin: true,
                ..Default::default()
            });
        }

        pub fn toggle_theme(&self) {
            self.effect(PanelEffect {
                toggle_theme: true,
                ..Default::default()
            });
        }

        pub fn set_sub_query(&self, query: impl Into<String>) {
            self.effect(PanelEffect {
                set_sub_query: Some(query.into()),
                ..Default::default()
            });
        }
    }

    pub trait PanelApp {
        fn on_enter(&mut self, query: &str, dark_mode: bool, host: &PanelHost);
        fn on_query_change(&mut self, _query: &str, _host: &PanelHost) {}
        fn on_action(&mut self, _id: &str, _value: Option<&str>, _host: &PanelHost) {}
        /// Returns `true` if the plugin wants to immediately push a refreshed `PanelView`.
        /// Returning `false` avoids unnecessary view round-trips while the user types into
        /// host-buffered form/editor inputs.
        fn on_input_change(&mut self, _id: &str, _value: &str, _host: &PanelHost) -> bool {
            true
        }
        fn on_key(&mut self, _key: &str, _ctrl: bool, _shift: bool, _alt: bool, _host: &PanelHost) {}
        fn on_drop_files(&mut self, _paths: &[String], _host: &PanelHost) {}
        fn on_theme_change(&mut self, _dark_mode: bool, _host: &PanelHost) {}
        /// Called on background `waker.wake()` or periodic timeout. Returns `true` if UI changed.
        fn poll(&mut self, _host: &PanelHost) -> bool {
            false
        }
        /// Optional periodic wake interval (e.g. debounce timer or process list auto-refresh).
        fn tick_interval(&self) -> Option<Duration> {
            None
        }
        fn on_exit(&mut self) {}
        fn view(&self) -> PanelView;
    }

    enum LoopSignal {
        HostMsg(HostToPanelMsg),
        Wake,
        Eof,
    }

    /// Runs a lightweight `mode: "panel"` plugin connected to RTools over stdin/stdout NDJSON.
    /// Immediately exits if invoked outside the RTools host (`RTOOLS_PANEL_PROTOCOL` missing).
    pub fn run_panel_plugin<A: PanelApp>(mut app: A) {
        // Enforce host dependency: refuse standalone accidental double-click launches cleanly.
        if std::env::var_os("RTOOLS_PANEL_PROTOCOL").is_none() {
            return;
        }

        let (sig_tx, sig_rx) = mpsc::channel::<LoopSignal>();
        let waker = PanelWaker { tx: sig_tx.clone() };
        let host = PanelHost {
            out: Arc::new(Mutex::new(BufWriter::new(io::stdout()))),
            waker,
        };

        let reader_tx = sig_tx.clone();
        thread::spawn(move || {
            let stdin = io::stdin();
            let mut reader = BufReader::new(stdin.lock());
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) => {
                        let _ = reader_tx.send(LoopSignal::Eof);
                        break;
                    }
                    Ok(_) => {
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        if let Ok(msg) = serde_json::from_str::<HostToPanelMsg>(trimmed) {
                            if reader_tx.send(LoopSignal::HostMsg(msg)).is_err() {
                                break;
                            }
                        }
                    }
                    Err(_) => {
                        let _ = reader_tx.send(LoopSignal::Eof);
                        break;
                    }
                }
            }
        });

        loop {
            let sig = match app.tick_interval() {
                Some(dur) => match sig_rx.recv_timeout(dur) {
                    Ok(s) => s,
                    Err(RecvTimeoutError::Timeout) => LoopSignal::Wake,
                    Err(RecvTimeoutError::Disconnected) => LoopSignal::Eof,
                },
                None => match sig_rx.recv() {
                    Ok(s) => s,
                    Err(_) => LoopSignal::Eof,
                },
            };

            let mut need_render = false;
            let mut should_exit = false;

            let handle_one = |s: LoopSignal, app: &mut A, need_render: &mut bool, should_exit: &mut bool| {
                match s {
                    LoopSignal::HostMsg(msg) => match msg {
                        HostToPanelMsg::Enter { query, dark_mode } => {
                            app.on_enter(&query, dark_mode, &host);
                            *need_render = true;
                        }
                        HostToPanelMsg::QueryChange { query } => {
                            app.on_query_change(&query, &host);
                            *need_render = true;
                        }
                        HostToPanelMsg::Action { id, value } => {
                            app.on_action(&id, value.as_deref(), &host);
                            *need_render = true;
                        }
                        HostToPanelMsg::InputChange { id, value } => {
                            if app.on_input_change(&id, &value, &host) {
                                *need_render = true;
                            }
                        }
                        HostToPanelMsg::Key {
                            key,
                            ctrl,
                            shift,
                            alt,
                        } => {
                            app.on_key(&key, ctrl, shift, alt, &host);
                            *need_render = true;
                        }
                        HostToPanelMsg::DropFiles { paths } => {
                            app.on_drop_files(&paths, &host);
                            *need_render = true;
                        }
                        HostToPanelMsg::ThemeChange { dark_mode } => {
                            app.on_theme_change(dark_mode, &host);
                            *need_render = true;
                        }
                        HostToPanelMsg::Exit => {
                            *should_exit = true;
                        }
                        HostToPanelMsg::Tick | HostToPanelMsg::Unknown => {}
                    },
                    LoopSignal::Wake => {
                        if app.poll(&host) {
                            *need_render = true;
                        }
                    }
                    LoopSignal::Eof => {
                        *should_exit = true;
                    }
                }
            };

            handle_one(sig, &mut app, &mut need_render, &mut should_exit);
            // Coalesce burst events (e.g. rapid typing or multiple background wakes) before rendering once.
            while !should_exit {
                match sig_rx.try_recv() {
                    Ok(extra) => handle_one(extra, &mut app, &mut need_render, &mut should_exit),
                    Err(_) => break,
                }
            }

            if should_exit {
                app.on_exit();
                break;
            }
            if app.poll(&host) {
                need_render = true;
            }
            if need_render {
                host.render(app.view());
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use native_runner::{PanelApp, PanelHost, PanelWaker, run_panel_plugin};
