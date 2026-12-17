//! Sandboxed WebAssembly (`wasm32-unknown-unknown`) plugin runtime helpers.
//!
//! Plugins compiled with `--target wasm32-unknown-unknown` and `features = ["wasm"]`
//! have ZERO OS/Windows/network/filesystem dependencies unless explicitly opted in via
//! capability features (`wasm-db`, `wasm-exec`, `wasm-fs`, `wasm-process`) matching
//! the `permissions` array in `plugin.json`.

use crate::panel::{HostToPanelMsg, PanelEffect, PanelToHostMsg, PanelView};
#[allow(unused_imports)]
use serde::{Deserialize, Serialize};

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

#[cfg(target_arch = "wasm32")]
#[allow(dead_code)]
fn take_packed_json<T: serde::de::DeserializeOwned>(packed: u64) -> Option<T> {
    if packed == 0 {
        return None;
    }
    let ptr = (packed >> 32) as usize;
    let len = (packed & 0xFFFF_FFFF) as usize;
    let slice = unsafe { std::slice::from_raw_parts(ptr as *const u8, len) };
    let val = serde_json::from_slice::<T>(slice).ok();
    dealloc_bytes(ptr as u32, len as u32);
    val
}

// ---------------------------------------------------------------------------
// Capability: `db` (feature = "wasm-db")
// ---------------------------------------------------------------------------

#[cfg(all(target_arch = "wasm32", feature = "wasm-db"))]
#[link(wasm_import_module = "rtools")]
unsafe extern "C" {
    fn db_get(key_ptr: u32, key_len: u32) -> u64;
    fn db_set(key_ptr: u32, key_len: u32, val_ptr: u32, val_len: u32) -> i32;
    fn db_remove(key_ptr: u32, key_len: u32) -> i32;
}

/// Reads a JSON document from the plugin's isolated `PluginDb` namespace.
#[cfg(feature = "wasm-db")]
pub fn host_db_get(key: &str) -> Option<serde_json::Value> {
    #[cfg(target_arch = "wasm32")]
    {
        let kb = key.as_bytes();
        let packed = unsafe { db_get(kb.as_ptr() as u32, kb.len() as u32) };
        take_packed_json(packed)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = key;
        None
    }
}

/// Writes a JSON document into the plugin's isolated `PluginDb` namespace.
#[cfg(feature = "wasm-db")]
pub fn host_db_set(key: &str, value: &serde_json::Value) -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        let Ok(val_json) = serde_json::to_string(value) else {
            return false;
        };
        let kb = key.as_bytes();
        let vb = val_json.as_bytes();
        unsafe {
            db_set(
                kb.as_ptr() as u32,
                kb.len() as u32,
                vb.as_ptr() as u32,
                vb.len() as u32,
            ) == 0
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (key, value);
        false
    }
}

/// Removes a key from the plugin's isolated `PluginDb` namespace.
#[cfg(feature = "wasm-db")]
pub fn host_db_remove(key: &str) -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        let kb = key.as_bytes();
        unsafe { db_remove(kb.as_ptr() as u32, kb.len() as u32) == 0 }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = key;
        false
    }
}

/// Typed convenience helper matching `PluginDb::get_item` / `load_or_migrate`.
#[cfg(feature = "wasm-db")]
pub fn host_db_load_or_default<T: serde::de::DeserializeOwned + Default>(key: &str) -> T {
    host_db_get(key)
        .and_then(|v| serde_json::from_value::<T>(v).ok())
        .unwrap_or_default()
}

/// Typed convenience helper matching `PluginDb::set_item`.
#[cfg(feature = "wasm-db")]
pub fn host_db_save<T: Serialize>(key: &str, value: &T) -> Result<(), String> {
    let val = serde_json::to_value(value).map_err(|e| e.to_string())?;
    if host_db_set(key, &val) {
        Ok(())
    } else {
        Err("写入插件数据库失败".to_string())
    }
}

// ---------------------------------------------------------------------------
// Capability: `exec` (feature = "wasm-exec")
// ---------------------------------------------------------------------------

#[cfg(all(target_arch = "wasm32", feature = "wasm-exec"))]
#[link(wasm_import_module = "rtools")]
unsafe extern "C" {
    fn exec(req_ptr: u32, req_len: u32) -> u64;
}

#[derive(Debug, Clone, Deserialize)]
pub struct ExecResult {
    pub ok: bool,
    pub code: i32,
    #[serde(default)]
    pub stdout: String,
    #[serde(default)]
    pub stderr: String,
}

#[cfg(all(target_arch = "wasm32", feature = "wasm-exec"))]
#[derive(Serialize)]
struct ExecReq<'a> {
    program: &'a str,
    args: &'a [&'a str],
    detached: bool,
}

/// Executes a program via the RTools host (`CREATE_NO_WINDOW`).
/// Requires `"permissions": ["exec"]` in `plugin.json` and `features = ["wasm-exec"]`.
#[cfg(feature = "wasm-exec")]
pub fn host_exec(program: &str, args: &[&str], detached: bool) -> Result<ExecResult, String> {
    #[cfg(target_arch = "wasm32")]
    {
        let req = serde_json::to_string(&ExecReq {
            program,
            args,
            detached,
        })
        .map_err(|e| e.to_string())?;
        let rb = req.as_bytes();
        let packed = unsafe { exec(rb.as_ptr() as u32, rb.len() as u32) };
        take_packed_json::<ExecResult>(packed)
            .ok_or_else(|| format!("宿主执行 {program} 返回空结果"))
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (program, args, detached);
        Err("host_exec 仅在 wasm32 目标下可用".into())
    }
}

// ---------------------------------------------------------------------------
// Capability: `fs` (feature = "wasm-fs")
// ---------------------------------------------------------------------------

#[cfg(all(target_arch = "wasm32", feature = "wasm-fs"))]
#[link(wasm_import_module = "rtools")]
unsafe extern "C" {
    fn fs_read_text(path_ptr: u32, path_len: u32) -> u64;
    fn fs_read_base64(path_ptr: u32, path_len: u32) -> u64;
    fn fs_write_elevated(req_ptr: u32, req_len: u32) -> u64;
}

#[cfg(all(target_arch = "wasm32", feature = "wasm-fs"))]
#[derive(Deserialize)]
struct FsReadResp {
    ok: bool,
    #[serde(default)]
    content: String,
    #[serde(default)]
    error: String,
}

#[cfg(all(target_arch = "wasm32", feature = "wasm-fs"))]
#[derive(Serialize)]
struct ElevatedWriteReq<'a> {
    path: &'a str,
    content: &'a str,
    flush_dns: bool,
}

#[cfg(all(target_arch = "wasm32", feature = "wasm-fs"))]
#[derive(Deserialize)]
struct SimpleResp {
    ok: bool,
    #[serde(default)]
    error: String,
}

/// Reads a UTF-8 text file via the RTools host.
/// Requires `"permissions": ["fs"]` in `plugin.json` and `features = ["wasm-fs"]`.
#[cfg(feature = "wasm-fs")]
pub fn host_fs_read_text(path: &str) -> Result<String, String> {
    #[cfg(target_arch = "wasm32")]
    {
        let pb = path.as_bytes();
        let packed = unsafe { fs_read_text(pb.as_ptr() as u32, pb.len() as u32) };
        match take_packed_json::<FsReadResp>(packed) {
            Some(r) if r.ok => Ok(r.content),
            Some(r) => Err(r.error),
            None => Err("宿主读取文件失败".into()),
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::fs::read_to_string(path).map_err(|e| e.to_string())
    }
}

/// Reads an arbitrary file and returns its Base64-encoded bytes via the RTools host.
/// Requires `"permissions": ["fs"]` in `plugin.json` and `features = ["wasm-fs"]`.
/// Host-side size limits apply.
#[cfg(feature = "wasm-fs")]
pub fn host_fs_read_base64(path: &str) -> Result<String, String> {
    #[cfg(target_arch = "wasm32")]
    {
        let pb = path.as_bytes();
        let packed = unsafe { fs_read_base64(pb.as_ptr() as u32, pb.len() as u32) };
        match take_packed_json::<FsReadResp>(packed) {
            Some(r) if r.ok => Ok(r.content),
            Some(r) => Err(r.error),
            None => Err("宿主读取文件失败".into()),
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = path;
        Err("host_fs_read_base64 仅在 wasm32 目标下可用".into())
    }
}

/// Writes a text file with automatic Windows UAC elevation if needed, optionally flushing DNS.
/// Requires `"permissions": ["fs"]` in `plugin.json` and `features = ["wasm-fs"]`.
#[cfg(feature = "wasm-fs")]
pub fn host_fs_write_elevated(path: &str, content: &str, flush_dns: bool) -> Result<(), String> {
    #[cfg(target_arch = "wasm32")]
    {
        let req = serde_json::to_string(&ElevatedWriteReq {
            path,
            content,
            flush_dns,
        })
        .map_err(|e| e.to_string())?;
        let rb = req.as_bytes();
        let packed = unsafe { fs_write_elevated(rb.as_ptr() as u32, rb.len() as u32) };
        match take_packed_json::<SimpleResp>(packed) {
            Some(r) if r.ok => Ok(()),
            Some(r) => Err(r.error),
            None => Err("宿主提权写入失败".into()),
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (path, content, flush_dns);
        Err("host_fs_write_elevated 仅在 wasm32 目标下可用".into())
    }
}

// ---------------------------------------------------------------------------
// Capability: `process` (feature = "wasm-process")
// ---------------------------------------------------------------------------

#[cfg(all(target_arch = "wasm32", feature = "wasm-process"))]
#[link(wasm_import_module = "rtools")]
unsafe extern "C" {
    fn list_processes() -> u64;
}

#[derive(Debug, Clone, Deserialize)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
    pub memory_mb: f64,
    pub cpu_percent: f32,
    #[serde(default)]
    pub exe_path: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ProcessSnapshot {
    pub total_mem_gb: f64,
    #[serde(default)]
    pub rows: Vec<ProcessInfo>,
}

/// Queries the host's `sysinfo` process snapshot without bundling `sysinfo` in the plugin.
/// Requires `"permissions": ["process"]` in `plugin.json` and `features = ["wasm-process"]`.
#[cfg(feature = "wasm-process")]
pub fn host_list_processes() -> Option<ProcessSnapshot> {
    #[cfg(target_arch = "wasm32")]
    {
        let packed = unsafe { list_processes() };
        take_packed_json::<ProcessSnapshot>(packed)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        None
    }
}

// ---------------------------------------------------------------------------
// Panel Host & App Trait
// ---------------------------------------------------------------------------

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

    pub fn toggle_theme(&mut self) {
        self.effect(PanelEffect {
            toggle_theme: true,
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

    pub fn reveal_path(&mut self, path: impl Into<String>) {
        self.effect(PanelEffect {
            reveal_path: Some(path.into()),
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
    /// Periodic callback driven by `PanelView::refresh_ms`. Returns `true` if UI changed.
    fn on_tick(&mut self, _host: &mut WasmPanelHost) -> bool {
        false
    }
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

/// Reclaims a buffer previously allocated by [`alloc_bytes`] or [`pack_response_json`].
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
        HostToPanelMsg::Tick => {
            need_render = app.on_tick(&mut host);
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

/// Exports the RTools v1 WASM ABI for a stateless `list`-mode JSON-RPC plugin.
/// `$handler` has signature `fn(&str) -> String`.
#[macro_export]
macro_rules! export_wasm_list_plugin {
    ($handler:path) => {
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
            let resp_json: String = $handler(req_str);
            $crate::wasm::pack_response_json(resp_json)
        }
    };
}
