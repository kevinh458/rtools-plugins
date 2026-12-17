use cpui::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use cpui::{
    App, AppControl, Appearance, CursorIcon, IconName, Key, Locale, Options, Ui, Waker, Window,
};
use cpui_desktop::{Acquired, SingleInstance};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::db::{PluginDb, plugin_local_data_dir};
use crate::icon_util;
use crate::theme;
use crate::win_util;

#[derive(Debug, Clone)]
pub struct WindowPluginMeta {
    pub id: &'static str,
    pub name: &'static str,
    pub uses_sub_input: bool,
    pub sub_input_placeholder: &'static str,
    pub default_size: (u32, u32),
    pub min_size: (u32, u32),
}

#[derive(Debug, Default)]
pub struct PluginHostActions {
    pub hide_window: bool,
    pub hide_main_window: bool,
    pub show_main_window: bool,
    pub close_plugin: bool,
    pub quit_app: bool,
    pub toast: Option<String>,
    pub toggle_theme: bool,
    pub set_sub_query: Option<String>,
}

pub struct PluginCtx {
    pub waker: Option<Waker>,
    pub dark_mode: bool,
    pub db: PluginDb,
    pub actions: PluginHostActions,
}

impl PluginCtx {
    pub fn for_plugin(plugin_id: &str, waker: Option<Waker>, dark_mode: bool) -> Self {
        Self {
            waker,
            dark_mode,
            db: PluginDb::new(plugin_id),
            actions: PluginHostActions::default(),
        }
    }

    pub fn toast(&mut self, msg: impl Into<String>) {
        self.actions.toast = Some(msg.into());
    }

    pub fn hide_window(&mut self) {
        self.actions.hide_window = true;
    }

    /// Hides the main plugin window without exiting the process (used when background stealth
    /// windows stay alive).
    pub fn hide_main_window(&mut self) {
        self.actions.hide_main_window = true;
    }

    /// Shows and focuses the main plugin window again after it was hidden.
    pub fn show_main_window(&mut self) {
        self.actions.show_main_window = true;
    }

    pub fn close_plugin(&mut self) {
        self.actions.close_plugin = true;
    }

    /// Forces the plugin process to exit cleanly regardless of `on_close_requested`.
    pub fn quit_app(&mut self) {
        self.actions.quit_app = true;
    }

    pub fn toggle_theme(&mut self) {
        self.actions.toggle_theme = true;
    }

    pub fn set_sub_query(&mut self, q: impl Into<String>) {
        self.actions.set_sub_query = Some(q.into());
    }
}

pub trait WindowPlugin {
    fn meta(&self) -> WindowPluginMeta;
    fn on_enter(&mut self, _initial_query: &str, _ctx: &mut PluginCtx) {}
    /// Called on initial launch with both `payload` and optional matched `feature_code`
    /// (`RTOOLS_FEATURE_CODE`). Defaults to calling `on_enter(payload, ctx)`.
    fn on_enter_feature(&mut self, payload: &str, _feature_code: &str, ctx: &mut PluginCtx) {
        self.on_enter(payload, ctx);
    }
    /// Called when a second launch activates the single-instance plugin.
    /// Return `true` to show & focus the main window, or `false` to handle the command silently
    /// in the background (e.g., boss key or remote page turn).
    fn on_reactivate(&mut self, payload: &str, feature_code: &str, ctx: &mut PluginCtx) -> bool {
        if !payload.is_empty() || !feature_code.is_empty() {
            self.on_enter_feature(payload, feature_code, ctx);
        }
        true
    }
    /// Called when the user presses Escape or clicks the main window close button.
    /// Return `true` to quit the process (default), or `false` to hide the main window while
    /// keeping background stealth windows running.
    fn on_close_requested(&mut self, _ctx: &mut PluginCtx) -> bool {
        true
    }
    fn on_exit(&mut self) {}
    fn on_query_change(&mut self, _query: &str, _ctx: &mut PluginCtx) {}
    fn poll(&mut self, _ctx: &mut PluginCtx) {}
    fn pre_input_keys(&mut self, _ui: &mut Ui<'_>, _ctx: &mut PluginCtx) {}
    fn ui(&mut self, ui: &mut Ui<'_>, ctx: &mut PluginCtx);
}

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct HandoffEnvelope {
    #[serde(default)]
    payload: String,
    #[serde(default)]
    feature_code: String,
}

struct HostApp<P: WindowPlugin> {
    plugin: P,
    meta: WindowPluginMeta,
    instance: Option<SingleInstance>,
    handoff_file: PathBuf,
    initial_payload: Option<String>,
    initial_feature_code: String,
    sub_query: String,
    pinned: bool,
    appearance: Appearance,
    applied_appearance: Appearance,
    hwnd: Option<isize>,
    want_focus: bool,
    want_close: bool,
    want_quit: bool,
    want_hide_main: bool,
    want_show_main: bool,
    input_press_origin: Option<(f32, f32)>,
    toast: Option<(String, Instant)>,
    desktop_wired: bool,
}

impl<P: WindowPlugin> HostApp<P> {
    fn is_dark(&self) -> bool {
        !matches!(self.appearance, Appearance::Light)
    }

    fn apply_actions(&mut self, ctx: PluginCtx) {
        if let Some(m) = ctx.actions.toast {
            self.toast = Some((m, Instant::now() + Duration::from_secs(3)));
        }
        if let Some(sq) = ctx.actions.set_sub_query {
            self.sub_query = sq;
        }
        if ctx.actions.toggle_theme {
            self.appearance = match self.appearance {
                Appearance::Light => Appearance::Dark,
                _ => Appearance::Light,
            };
        }
        if ctx.actions.hide_main_window {
            self.want_hide_main = true;
            self.want_show_main = false;
        }
        if ctx.actions.show_main_window {
            self.want_show_main = true;
            self.want_hide_main = false;
        }
        if ctx.actions.quit_app {
            self.want_quit = true;
        }
        if ctx.actions.close_plugin || ctx.actions.hide_window {
            self.want_close = true;
        }
    }
}

impl<P: WindowPlugin + 'static> App for HostApp<P> {
    fn update(&mut self, app: &mut AppControl<'_>) {
        if !self.desktop_wired {
            self.desktop_wired = true;
            if let Some(ref inst) = self.instance {
                inst.wake_with(app.waker());
            }
            if let Some(payload) = self.initial_payload.take() {
                let fc = std::mem::take(&mut self.initial_feature_code);
                self.sub_query = payload.clone();
                let mut ctx = PluginCtx::for_plugin(self.meta.id, Some(app.waker()), self.is_dark());
                self.plugin.on_enter_feature(&payload, &fc, &mut ctx);
                self.apply_actions(ctx);
            }
        }

        // Single-instance second launch handoff: deliver payload + feature_code!
        let mut reactivated = false;
        if let Some(ref inst) = self.instance {
            for _ in inst.activations() {
                reactivated = true;
            }
        }
        if reactivated {
            let env_data = std::fs::read_to_string(&self.handoff_file)
                .ok()
                .and_then(|raw| {
                    serde_json::from_str::<HandoffEnvelope>(&raw)
                        .ok()
                        .or_else(|| {
                            Some(HandoffEnvelope {
                                payload: raw,
                                feature_code: String::new(),
                            })
                        })
                })
                .unwrap_or_default();
            let _ = std::fs::remove_file(&self.handoff_file);
            if !env_data.payload.is_empty() {
                self.sub_query = env_data.payload.clone();
            }
            let mut ctx = PluginCtx::for_plugin(self.meta.id, Some(app.waker()), self.is_dark());
            let should_show =
                self.plugin
                    .on_reactivate(&env_data.payload, &env_data.feature_code, &mut ctx);
            self.apply_actions(ctx);
            if should_show && !self.want_hide_main && !self.want_quit {
                self.want_show_main = true;
            }
        }

        let mut ctx = PluginCtx::for_plugin(self.meta.id, Some(app.waker()), self.is_dark());
        self.plugin.poll(&mut ctx);
        self.apply_actions(ctx);

        if self.want_close && !self.want_quit {
            self.want_close = false;
            let mut ctx = PluginCtx::for_plugin(self.meta.id, Some(app.waker()), self.is_dark());
            let allow_quit = self.plugin.on_close_requested(&mut ctx);
            self.apply_actions(ctx);
            if allow_quit {
                self.want_quit = true;
            } else {
                self.want_hide_main = true;
            }
        }

        if self.want_hide_main {
            self.want_hide_main = false;
            app.hide_window(Window::MAIN);
        }
        if self.want_show_main {
            self.want_show_main = false;
            app.show_window(Window::MAIN);
            if let Some(hwnd) = self.hwnd {
                win_util::force_focus_hwnd(hwnd, self.pinned);
            }
            self.want_focus = true;
        }

        if self.want_quit {
            self.plugin.on_exit();
            app.quit();
        }
    }

    fn ui(&mut self, ui: &mut Ui<'_>) {
        if self.applied_appearance != self.appearance {
            self.applied_appearance = self.appearance;
            ui.set_appearance(self.appearance);
        }

        if self.hwnd.is_none()
            && let Some(hwnd) = extract_hwnd(ui)
        {
            self.hwnd = Some(hwnd);
            win_util::configure_plugin_window(hwnd);
            win_util::force_focus_hwnd(hwnd, self.pinned);
        }

        if let Some((_, until)) = &self.toast {
            if Instant::now() >= *until {
                self.toast = None;
            } else {
                ui.request_repaint_after(Duration::from_millis(300));
            }
        }

        let waker = Some(ui.waker());
        let dark = self.is_dark();

        // Let the plugin handle Escape / navigation / editor shortcuts first
        {
            let mut ctx = PluginCtx::for_plugin(self.meta.id, waker.clone(), dark);
            self.plugin.pre_input_keys(ui, &mut ctx);
            self.apply_actions(ctx);
        }

        if ui.take_key(Key::Escape) {
            self.want_close = true;
        }

        if self.want_close && !self.want_quit {
            self.want_close = false;
            let mut ctx = PluginCtx::for_plugin(self.meta.id, waker.clone(), dark);
            let allow_quit = self.plugin.on_close_requested(&mut ctx);
            self.apply_actions(ctx);
            if allow_quit {
                self.want_quit = true;
            } else {
                self.want_hide_main = true;
            }
        }

        if self.want_hide_main {
            self.want_hide_main = false;
            ui.hide_window();
            return;
        }

        if self.want_quit {
            self.plugin.on_exit();
            ui.close_window();
            return;
        }

        let plugin_bmp = icon_util::get_plugin_bitmap(self.meta.id);
        let t = ui.theme();

        ui.column()
            .fill()
            .bg(t.background)
            .bordered()
            .children(|ui| {
                // Frameless top title bar (matching RTools detached plugin window chrome)
                ui.row()
                    .w_fill()
                    .h(48)
                    .px(12)
                    .gap(10)
                    .items_center()
                    .bg(t.surface)
                    .drag_window()
                    .children(|ui| {
                        ui.image(&plugin_bmp).size(26, 26);

                        if self.meta.uses_sub_input {
                            let prev = self.sub_query.clone();
                            let input_w = estimate_input_width(&self.sub_query, 200.0, 460.0);
                            let resp = ui
                                .text_input(&mut self.sub_query)
                                .placeholder(self.meta.sub_input_placeholder)
                                .small()
                                .w(input_w)
                                .response();
                            if handle_input_drag(ui, &resp, &mut self.input_press_origin) {
                                self.want_focus = true;
                            }
                            if self.want_focus || !resp.focused() {
                                ui.focus(&resp);
                                self.want_focus = false;
                            }
                            if self.sub_query != prev {
                                let q = self.sub_query.clone();
                                let mut ctx = PluginCtx::for_plugin(self.meta.id, waker.clone(), dark);
                                self.plugin.on_query_change(&q, &mut ctx);
                                self.apply_actions(ctx);
                            }
                            let (_, blank_resp) = ui
                                .row()
                                .w_fill()
                                .h_fill()
                                .drag_window()
                                .children_with_response(|_| {});
                            if blank_resp.pressed() || blank_resp.clicked() {
                                self.want_focus = true;
                            }
                        } else {
                            ui.text(self.meta.name).font_semibold();
                            ui.spacer();
                        }

                        let pin_btn = ui
                            .button("")
                            .icon(IconName::Pin)
                            .icon_only()
                            .small()
                            .tooltip(if self.pinned { "取消置顶" } else { "窗口置顶" });
                        let pin_resp = if self.pinned {
                            pin_btn.primary().response()
                        } else {
                            pin_btn.ghost().response()
                        };
                        if pin_resp.hovered() {
                            ui.set_cursor(CursorIcon::Pointer);
                        }
                        if pin_resp.clicked() {
                            self.pinned = !self.pinned;
                            ui.set_always_on_top(self.pinned);
                        }

                        let min_resp = ui
                            .button("")
                            .icon(IconName::Minus)
                            .icon_only()
                            .ghost()
                            .small()
                            .tooltip("最小化")
                            .response();
                        if min_resp.hovered() {
                            ui.set_cursor(CursorIcon::Pointer);
                        }
                        if min_resp.clicked() {
                            ui.minimize_window();
                        }

                        let close_resp = ui
                            .button("")
                            .icon(IconName::Close)
                            .icon_only()
                            .ghost()
                            .small()
                            .tooltip("关闭窗口 (Esc)")
                            .response();
                        if close_resp.hovered() {
                            ui.set_cursor(CursorIcon::Pointer);
                        }
                        if close_resp.clicked() {
                            self.want_close = true;
                        }
                    });

                ui.separator();

                let mut ctx = PluginCtx::for_plugin(self.meta.id, waker, dark);
                self.plugin.ui(ui, &mut ctx);
                self.apply_actions(ctx);

                if let Some((ref msg, _)) = self.toast {
                    ui.separator();
                    ui.row().w_fill().px(12).py(5).bg_muted().children(|ui| {
                        ui.text(msg).text_sm();
                    });
                }
            });

        if self.want_close && !self.want_quit {
            self.want_close = false;
            let mut ctx = PluginCtx::for_plugin(self.meta.id, Some(ui.waker()), dark);
            let allow_quit = self.plugin.on_close_requested(&mut ctx);
            self.apply_actions(ctx);
            if allow_quit {
                self.want_quit = true;
            } else {
                self.want_hide_main = true;
            }
        }

        if self.want_hide_main {
            self.want_hide_main = false;
            ui.hide_window();
        } else if self.want_quit {
            self.plugin.on_exit();
            ui.close_window();
        }
    }
}

pub fn run_window_plugin<P: WindowPlugin + 'static>(plugin: P) -> Result<(), cpui::Error> {
    let meta = plugin.meta();

    // Read & cleanup one-shot launch payload & feature_code passed by RTools host
    let initial_payload = std::env::var("RTOOLS_PAYLOAD_FILE")
        .ok()
        .and_then(|p| {
            let text = std::fs::read_to_string(&p).ok();
            let _ = std::fs::remove_file(&p);
            text
        })
        .unwrap_or_default();
    let initial_feature_code = std::env::var("RTOOLS_FEATURE_CODE").unwrap_or_default();

    let handoff_file = plugin_local_data_dir(meta.id).join("ipc_handoff.json");
    if !initial_payload.is_empty() || !initial_feature_code.is_empty() {
        let env = HandoffEnvelope {
            payload: initial_payload.clone(),
            feature_code: initial_feature_code.clone(),
        };
        if let Ok(json) = serde_json::to_string(&env) {
            let _ = std::fs::write(&handoff_file, json);
        }
    }

    let instance_id = format!("io.rtools.plugin.{}", meta.id);
    let instance = match SingleInstance::acquire(&instance_id) {
        Ok(Acquired::Held(inst)) => {
            let _ = std::fs::remove_file(&handoff_file);
            Some(inst)
        }
        Ok(Acquired::Forwarded) => return Ok(()),
        Err(_) => None,
    };

    let (appearance, accent) = theme::load_appearance_and_accent();
    let icon = icon_util::get_plugin_bitmap(meta.id);
    let mut opts = Options::new(format!("{} - RTools", meta.name))
        .size(meta.default_size.0, meta.default_size.1)
        .min_size(meta.min_size.0, meta.min_size.1)
        .decorations(false)
        .icon(icon)
        .themes(
            theme::rtools_light_theme(accent),
            theme::rtools_dark_theme(accent),
        )
        .appearance(appearance)
        .locale(Locale::zh_cn());

    if let (Ok(xs), Ok(ys)) = (std::env::var("RTOOLS_POS_X"), std::env::var("RTOOLS_POS_Y"))
        && let (Ok(x), Ok(y)) = (xs.parse::<f32>(), ys.parse::<f32>())
    {
        opts = opts.position(x, y);
    } else {
        opts = opts.centered();
    }

    let host = HostApp {
        plugin,
        meta,
        instance,
        handoff_file,
        initial_payload: Some(initial_payload),
        initial_feature_code,
        sub_query: String::new(),
        pinned: false,
        appearance,
        applied_appearance: appearance,
        hwnd: None,
        want_focus: true,
        want_close: false,
        want_quit: false,
        want_hide_main: false,
        want_show_main: false,
        input_press_origin: None,
        toast: None,
        desktop_wired: false,
    };

    cpui::run(opts, host)
}

fn extract_hwnd(ui: &Ui<'_>) -> Option<isize> {
    match ui.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

fn handle_input_drag(
    ui: &mut Ui<'_>,
    resp: &cpui::Response,
    press_origin: &mut Option<(f32, f32)>,
) -> bool {
    if resp.pressed() {
        if let Some(pos) = ui.pointer() {
            match *press_origin {
                None => *press_origin = Some(pos),
                Some((ox, oy)) => {
                    let dx = (pos.0 - ox).abs();
                    let dy = (pos.1 - oy).abs();
                    if dx > 4.0 || dy > 4.0 {
                        *press_origin = None;
                        ui.drag_window();
                        return true;
                    }
                }
            }
        }
    } else {
        *press_origin = None;
    }
    false
}

fn estimate_input_width(text: &str, min_w: f32, max_w: f32) -> f32 {
    if text.is_empty() {
        return min_w;
    }
    let mut px = 44.0f32;
    for ch in text.chars() {
        if ch.is_ascii() {
            px += 11.5;
        } else {
            px += 21.0;
        }
    }
    px.clamp(min_w, max_w)
}
