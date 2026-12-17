//! Sandboxed WebAssembly (`wasm32-unknown-unknown`) plugin runtime helpers.
//!
//! Plugins compiled with `--target wasm32-unknown-unknown` and `features = ["wasm"]`
//! have ZERO OS/Windows/network/filesystem dependencies and execute strictly inside
//! RTools' `wasmi` sandbox with fuel & memory caps.

use crate::panel::{HostToPanelMsg, PanelEffect, PanelToHostMsg, PanelView};

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "rtools")]
unsafe extern "C" {
    fn now_millis() -> u64;
    fn random_u64() -> u64;
}

/// Returns the current UNIX timestamp in milliseconds provided by the RTools host.
pub fn host_now_millis() -> u64 {
    #[cfg(target_arch = "wasm32")]
    {
        unsafe { now_millis() }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }
}

/// Returns a host-provided 64-bit pseudo-random number (safe entropy source inside WASM).
pub fn host_random_u64() -> u64 {
    #[cfg(target_arch = "wasm32")]
    {
        unsafe { random_u64() }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::collections::hash_map::RandomState;
        use std::hash::{BuildHasher, Hasher};
        RandomState::new().build_hasher().finish()
    }
}

#[cfg(all(target_arch = "wasm32", feature = "wasm-db"))]
#[link(wasm_import_module = "rtools")]
unsafe extern "C" {
    fn db_get(key_ptr: u32, key_len: u32) -> u64;
    fn db_set(key_ptr: u32, key_len: u32, val_ptr: u32, val_len: u32) -> i32;
    fn db_remove(key_ptr: u32, key_len: u32) -> i32;
}

/// Reads a JSON document from the plugin's isolated `PluginDb` namespace.
/// Requires `"permissions": ["db"]` in `plugin.json` and the `wasm-db` SDK feature.
#[cfg(all(target_arch = "wasm32", feature = "wasm-db"))]
pub fn host_db_get(key: &str) -> Option<serde_json::Value> {
    let kb = key.as_bytes();
    let packed = unsafe { db_get(kb.as_ptr() as u32, kb.len() as u32) };
    if packed == 0 {
        return None;
    }
    let ptr = (packed >> 32) as usize;
    let len = (packed & 0xFFFF_FFFF) as usize;
    let slice = unsafe { std::slice::from_raw_parts(ptr as *const u8, len) };
    let val = serde_json::from_slice::<serde_json::Value>(slice).ok();
    dealloc_bytes(ptr as u32, len as u32);
    val
}

/// Writes a JSON document into the plugin's isolated `PluginDb` namespace.
#[cfg(all(target_arch = "wasm32", feature = "wasm-db"))]
pub fn host_db_set(key: &str, value: &serde_json::Value) -> bool {
    let Ok(val_json) = serde_json::to_string(value) else {
        return false;
    };
    let kb = key.as_bytes();
    let vb = val_json.as_bytes();
    unsafe { db_set(kb.as_ptr() as u32, kb.len() as u32, vb.as_ptr() as u32, vb.len() as u32) == 0 }
}

/// Removes a key from the plugin's isolated `PluginDb` namespace.
#[cfg(all(target_arch = "wasm32", feature = "wasm-db"))]
pub fn host_db_remove(key: &str) -> bool {
    let kb = key.as_bytes();
    unsafe { db_remove(kb.as_ptr() as u32, kb.len() as u32) == 0 }
}

/// Collects outgoing host effects during a single WASM panel event dispatch.
#[derive(Default)]
pub struct WasmPanelHost {
    effects: Vec<PanelEffect>,
}

impl WasmPanelHost {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn effect(&mut self, effect: PanelEffect) {
        self.effects.push(effect);
    }

    pub fn toast(&mut self, msg: impl Into<String>) {
        self.effect(PanelEffect {
            toast: Some(msg.into()),
            ..Default::default()
        });
    }

    pub fn copy_text(&mut self, text: impl Into<String>) {
        self.effect(PanelEffect {
            copy_text: Some(text.into()),
            ..Default::default()
        });
    }

    pub fn hide_window(&mut self) {
        self.effect(PanelEffect {
            hide_window: true,
            ..Default::default()
        });
    }

    pub fn close_plugin(&mut self) {
        self.effect(PanelEffect {
            close_plugin: true,
            ..Default::default()
        });
    }

    pub fn set_sub_query(&mut self, query: impl Into<String>) {
        self.effect(PanelEffect {
            set_sub_query: Some(query.into()),
            ..Default::default()
        });
    }

    pub fn open_url(&mut self, url: impl Into<String>) {
        self.effect(PanelEffect {
            open_url: Some(url.into()),
            ..Default::default()
        });
    }

    pub fn into_effects(self) -> Vec<PanelEffect> {
        self.effects
    }
}

/// Trait implemented by sandboxed `mode: "panel"` `.wasm` plugins.
pub trait WasmPanelApp: Default {
    fn on_enter(&mut self, query: &str, dark_mode: bool, host: &mut WasmPanelHost);
    fn on_query_change(&mut self, _query: &str, _host: &mut WasmPanelHost) {}
    fn on_action(&mut self, _id: &str, _value: Option<&str>, _host: &mut WasmPanelHost) {}
    /// Returns `true` if the UI view should be re-rendered immediately.
    fn on_input_change(&mut self, _id: &str, _value: &str, _host: &mut WasmPanelHost) -> bool {
        true
    }
    fn on_key(
        &mut self,
        _key: &str,
        _ctrl: bool,
        _shift: bool,
        _alt: bool,
        _host: &mut WasmPanelHost,
    ) {
    }
    fn on_drop_files(&mut self, _paths: &[String], _host: &mut WasmPanelHost) {}
    fn on_theme_change(&mut self, _dark_mode: bool, _host: &mut WasmPanelHost) {}
    fn on_exit(&mut self) {}
    fn view(&self) -> PanelView;
}

/// Allocates a linear-memory buffer of `len` bytes for host-guest exchange.
pub fn alloc_bytes(len: u32) -> u32 {
    if len == 0 {
        return 0;
    }
    let mut buf = Vec::<u8>::with_capacity(len as usize);
    let ptr = buf.as_mut_ptr();
    std::mem::forget(buf);
    ptr as u32
}

/// Reclaims a buffer previously allocated by [`alloc_bytes`] or [`pack_response_bytes`].
pub fn dealloc_bytes(ptr: u32, len: u32) {
    if ptr == 0 || len == 0 {
        return;
    }
    unsafe {
        let _ = Vec::from_raw_parts(ptr as *mut u8, 0, len as usize);
    }
}

/// Packs an owned UTF-8 JSON string into WASM memory and returns `(ptr << 32) | len`.
pub fn pack_response_json(json: String) -> u64 {
    let mut bytes = json.into_bytes();
    bytes.shrink_to_fit();
    let len = bytes.len() as u32;
    if len == 0 {
        return 0;
    }
    let ptr = bytes.as_mut_ptr() as u32;
    std::mem::forget(bytes);
    ((ptr as u64) << 32) | (len as u64)
}

/// Dispatches a single incoming `HostToPanelMsg` JSON payload against `app`.
pub fn dispatch_panel_event<A: WasmPanelApp>(app: &mut A, req_json: &str) -> String {
    let Ok(msg) = serde_json::from_str::<HostToPanelMsg>(req_json) else {
        return "[]".to_string();
    };
    let mut host = WasmPanelHost::new();
    let mut need_render = true;

    match msg {
        HostToPanelMsg::Enter { query, dark_mode } => {
            app.on_enter(&query, dark_mode, &mut host);
        }
        HostToPanelMsg::QueryChange { query } => {
            app.on_query_change(&query, &mut host);
        }
        HostToPanelMsg::Action { id, value } => {
            app.on_action(&id, value.as_deref(), &mut host);
        }
        HostToPanelMsg::InputChange { id, value } => {
            need_render = app.on_input_change(&id, &value, &mut host);
        }
        HostToPanelMsg::Key {
            key,
            ctrl,
            shift,
            alt,
        } => {
            app.on_key(&key, ctrl, shift, alt, &mut host);
        }
        HostToPanelMsg::DropFiles { paths } => {
            app.on_drop_files(&paths, &mut host);
        }
        HostToPanelMsg::ThemeChange { dark_mode } => {
            app.on_theme_change(dark_mode, &mut host);
        }
        HostToPanelMsg::Exit => {
            app.on_exit();
            need_render = false;
        }
        HostToPanelMsg::Unknown => {
            need_render = false;
        }
    }

    let mut out: Vec<PanelToHostMsg> = host
        .into_effects()
        .into_iter()
        .map(|effect| PanelToHostMsg::Effect { effect })
        .collect();
    if need_render {
        out.push(PanelToHostMsg::Render { view: app.view() });
    }
    serde_json::to_string(&out).unwrap_or_else(|_| "[]".to_string())
}

/// Exports the RTools v1 WASM ABI (`rtools_alloc`, `rtools_dealloc`, `rtools_call`)
/// for a stateful `WasmPanelApp` implementation.
#[macro_export]
macro_rules! export_wasm_panel_plugin {
    ($app_ty:ty) => {
        thread_local! {
            static __RTOOLS_WASM_APP: ::std::cell::RefCell<Option<$app_ty>> =
                const { ::std::cell::RefCell::new(None) };
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn rtools_alloc(len: u32) -> u32 {
            $crate::wasm::alloc_bytes(len)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn rtools_dealloc(ptr: u32, len: u32) {
            $crate::wasm::dealloc_bytes(ptr, len);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn rtools_call(req_ptr: u32, req_len: u32) -> u64 {
            let req_bytes = if req_ptr == 0 || req_len == 0 {
                &[][..]
            } else {
                unsafe { ::std::slice::from_raw_parts(req_ptr as *const u8, req_len as usize) }
            };
            let req_str = match ::std::str::from_utf8(req_bytes) {
                Ok(s) => s,
                Err(_) => return 0,
            };
            let resp_json = __RTOOLS_WASM_APP.with(|cell| {
                let mut slot = cell.borrow_mut();
                let app = slot.get_or_insert_with(<$app_ty as Default>::default);
                $crate::wasm::dispatch_panel_event(app, req_str)
            });
            $crate::wasm::pack_response_json(resp_json)
        }
    };
}
