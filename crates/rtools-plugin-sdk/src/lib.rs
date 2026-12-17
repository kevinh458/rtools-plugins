pub mod db;
#[cfg(feature = "window")]
pub mod host;
#[cfg(feature = "window")]
pub mod icon_util;
pub mod panel;
#[cfg(feature = "window")]
pub mod theme;
pub mod win_util;

use std::path::PathBuf;

/// Returns the shared RTools data directory (`%LOCALAPPDATA%\RTools`) so external plugins
/// share the exact same uTools-style document DB & cloud sync namespaces as RTools itself.
pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("RTools");
    let _ = std::fs::create_dir_all(&dir);
    dir
}
