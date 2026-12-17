#[cfg(not(target_arch = "wasm32"))]
pub mod db;
#[cfg(all(feature = "window", not(target_arch = "wasm32")))]
pub mod host;
#[cfg(all(feature = "window", not(target_arch = "wasm32")))]
pub mod icon_util;
pub mod panel;
#[cfg(all(feature = "window", not(target_arch = "wasm32")))]
pub mod theme;
#[cfg(feature = "wasm")]
pub mod wasm;
#[cfg(windows)]
pub mod win_util;

#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;

/// Returns the shared RTools data directory (`%LOCALAPPDATA%\RTools`) so external plugins
/// share the exact same uTools-style document DB & cloud sync namespaces as RTools itself.
#[cfg(not(target_arch = "wasm32"))]
pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("RTools");
    let _ = std::fs::create_dir_all(&dir);
    dir
}
