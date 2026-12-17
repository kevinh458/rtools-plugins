use cpui::{Appearance, Color, Theme};
use serde::Deserialize;

use crate::db::PluginDb;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AccentPreset {
    #[default]
    Blue,
    Emerald,
    Violet,
    Amber,
    Rose,
    Cyan,
}

impl AccentPreset {
    pub fn from_name(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "emerald" => Self::Emerald,
            "violet" => Self::Violet,
            "amber" => Self::Amber,
            "rose" => Self::Rose,
            "cyan" => Self::Cyan,
            _ => Self::Blue,
        }
    }

    pub fn color_dark(&self) -> Color {
        match self {
            Self::Blue => Color::hex(0x3b82f6),
            Self::Emerald => Color::hex(0x10b981),
            Self::Violet => Color::hex(0x8b5cf6),
            Self::Amber => Color::hex(0xf59e0b),
            Self::Rose => Color::hex(0xf43f5e),
            Self::Cyan => Color::hex(0x06b6d4),
        }
    }

    pub fn color_light(&self) -> Color {
        match self {
            Self::Blue => Color::hex(0x2563eb),
            Self::Emerald => Color::hex(0x059669),
            Self::Violet => Color::hex(0x7c3aed),
            Self::Amber => Color::hex(0xd97706),
            Self::Rose => Color::hex(0xe11d48),
            Self::Cyan => Color::hex(0x0891b2),
        }
    }
}

pub fn rtools_dark_theme(accent: AccentPreset) -> Theme {
    let mut t = Theme::dark()
        .with_accent(accent.color_dark())
        .with_radius(9.0);
    t.background = Color::hex(0x1e1f24);
    t.surface = Color::hex(0x25272e);
    t.muted = Color::hex(0x2f323c);
    t.border = Color::hex(0x363945);
    t.border_strong = Color::hex(0x4b4f5e);
    t.foreground = Color::hex(0xf3f4f8);
    t.muted_foreground = Color::hex(0x9499ad);
    t
}

pub fn rtools_light_theme(accent: AccentPreset) -> Theme {
    let mut t = Theme::light()
        .with_accent(accent.color_light())
        .with_radius(9.0);
    t.background = Color::hex(0xfafbfe);
    t.surface = Color::hex(0xf2f4f8);
    t.muted = Color::hex(0xe7ebf2);
    t.border = Color::hex(0xdbe0ea);
    t.border_strong = Color::hex(0xc5cddb);
    t
}

#[derive(Deserialize, Default)]
struct CoreThemeSubset {
    #[serde(default)]
    appearance: String,
    #[serde(default)]
    accent: String,
}

pub fn load_appearance_and_accent() -> (Appearance, AccentPreset) {
    let mut app_str = std::env::var("RTOOLS_APPEARANCE").unwrap_or_default();
    let mut acc_str = std::env::var("RTOOLS_ACCENT").unwrap_or_default();

    if app_str.is_empty() || acc_str.is_empty() {
        let db = PluginDb::new("rtools-core");
        if let Some(sub) = db.get_item::<CoreThemeSubset>("app_settings") {
            if app_str.is_empty() {
                app_str = sub.appearance;
            }
            if acc_str.is_empty() {
                acc_str = sub.accent;
            }
        }
    }

    let appearance = match app_str.trim().to_ascii_lowercase().as_str() {
        "light" => Appearance::Light,
        "system" => Appearance::System,
        _ => Appearance::Dark,
    };
    let accent = AccentPreset::from_name(&acc_str);
    (appearance, accent)
}
