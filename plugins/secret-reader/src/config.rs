use serde::{Deserialize, Serialize};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, VK_BACK, VK_DOWN, VK_END, VK_ESCAPE,
    VK_F1, VK_HOME, VK_LEFT, VK_NEXT, VK_OEM_COMMA, VK_OEM_MINUS, VK_OEM_PERIOD, VK_OEM_PLUS,
    VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SPACE, VK_TAB, VK_UP,
};

/// All 6 mouse quick-hide modes matching Secret Reader (摸鱼阅读).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum QuickHideMode {
    #[default]
    Off,
    /// 鼠标移出完全隐藏窗口，移回重新显示
    MouseLeaveFullHideHoverShow,
    /// 鼠标移出保留右下角百分比不隐藏，移回重新显示
    MouseLeaveKeepPercentHoverShow,
    /// 鼠标移出缩小为小图标，移回重新显示
    MouseLeaveMiniIconHoverShow,
    /// 鼠标移出缩小为小图标，双击小图标重新显示
    MouseLeaveMiniIconDblClickShow,
    /// 鼠标移出完全隐藏，鼠标双击窗口区域重新显示
    MouseLeaveFullHideDblClickShow,
}

impl QuickHideMode {
    pub const ALL: &'static [QuickHideMode] = &[
        QuickHideMode::Off,
        QuickHideMode::MouseLeaveFullHideHoverShow,
        QuickHideMode::MouseLeaveKeepPercentHoverShow,
        QuickHideMode::MouseLeaveMiniIconHoverShow,
        QuickHideMode::MouseLeaveMiniIconDblClickShow,
        QuickHideMode::MouseLeaveFullHideDblClickShow,
    ];

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|&m| m == self).unwrap_or(0)
    }

    pub fn from_index(idx: usize) -> Self {
        Self::ALL.get(idx).copied().unwrap_or(Self::Off)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "关闭快速隐藏",
            Self::MouseLeaveFullHideHoverShow => "鼠标移出完全隐藏窗口，移回重新显示",
            Self::MouseLeaveKeepPercentHoverShow => "鼠标移出保留右下角百分比不隐藏，移回重新显示",
            Self::MouseLeaveMiniIconHoverShow => "鼠标移出缩小为小图标，移回重新显示",
            Self::MouseLeaveMiniIconDblClickShow => "鼠标移出缩小为小图标，双击小图标重新显示",
            Self::MouseLeaveFullHideDblClickShow => "鼠标移出完全隐藏，鼠标双击窗口区域重新显示",
        }
    }

    pub fn is_enabled(self) -> bool {
        !matches!(self, Self::Off)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct CamouflagePreset {
    pub name: &'static str,
    pub bg_hex: &'static str,
    pub text_hex: &'static str,
    pub bg_opacity: u8,
}

pub const CAMOUFLAGE_PRESETS: &[CamouflagePreset] = &[
    CamouflagePreset {
        name: "IDEA 暗黑",
        bg_hex: "#2B2B2B",
        text_hex: "#A9B7C6",
        bg_opacity: 94,
    },
    CamouflagePreset {
        name: "VSCode 深色",
        bg_hex: "#1E1E1E",
        text_hex: "#9CDCFE",
        bg_opacity: 94,
    },
    CamouflagePreset {
        name: "Word 纯白",
        bg_hex: "#FFFFFF",
        text_hex: "#333333",
        bg_opacity: 96,
    },
    CamouflagePreset {
        name: "护眼豆沙绿",
        bg_hex: "#C7EDCC",
        text_hex: "#2C3E50",
        bg_opacity: 95,
    },
    CamouflagePreset {
        name: "羊皮纸暖色",
        bg_hex: "#F4ECD8",
        text_hex: "#4A3B2C",
        bg_opacity: 96,
    },
    CamouflagePreset {
        name: "纯字透明悬浮",
        bg_hex: "#1E1E1E",
        text_hex: "#C8D0D8",
        bg_opacity: 0,
    },
    CamouflagePreset {
        name: "终端极客绿",
        bg_hex: "#0C0C0C",
        text_hex: "#4EC9B0",
        bg_opacity: 90,
    },
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReaderConfig {
    #[serde(default = "default_bg_hex")]
    pub bg_hex: String,
    #[serde(default = "default_text_hex")]
    pub text_hex: String,
    /// Background opacity 0..=100 (0 = pure floating text with transparent background).
    #[serde(default = "default_bg_opacity")]
    pub bg_opacity: u8,
    /// Text opacity 20..=100.
    #[serde(default = "default_text_opacity")]
    pub text_opacity: u8,
    #[serde(default = "default_font_family")]
    pub font_family: String,
    #[serde(default = "default_font_size")]
    pub font_size: i32,
    #[serde(default)]
    pub font_bold: bool,
    #[serde(default = "default_line_spacing")]
    pub line_spacing: i32,
    #[serde(default = "default_padding")]
    pub padding: i32,
    #[serde(default = "default_true")]
    pub show_progress: bool,
    #[serde(default = "default_true")]
    pub show_chapter: bool,
    #[serde(default)]
    pub show_border: bool,
    #[serde(default)]
    pub single_line_mode: bool,

    // Window geometry & behavior
    #[serde(default = "default_win_x")]
    pub win_x: i32,
    #[serde(default = "default_win_y")]
    pub win_y: i32,
    #[serde(default = "default_win_w")]
    pub win_w: i32,
    #[serde(default = "default_win_h")]
    pub win_h: i32,
    #[serde(default = "default_true")]
    pub always_on_top: bool,
    #[serde(default = "default_true")]
    pub hide_from_taskbar: bool,
    #[serde(default = "default_true")]
    pub window_move_enabled: bool,
    /// Custom drag lets mouse-leave quick-hide, click page-turn, and window dragging coexist!
    #[serde(default = "default_true")]
    pub custom_drag_enabled: bool,
    /// Automatically hide bookshelf main window when opening a book.
    #[serde(default = "default_true")]
    pub hide_bookshelf_on_read: bool,

    // Pagination & page turning
    #[serde(default = "default_chars_per_page")]
    pub chars_per_page: usize,
    #[serde(default = "default_true")]
    pub auto_fit_page: bool,
    #[serde(default = "default_true")]
    pub mouse_page_turn: bool,
    #[serde(default)]
    pub reverse_mouse_page: bool,
    #[serde(default = "default_true")]
    pub wheel_page_turn: bool,
    #[serde(default)]
    pub auto_page_enabled: bool,
    #[serde(default = "default_auto_page_secs")]
    pub auto_page_interval_secs: f32,

    // In-window keyboard shortcuts (effective when reader window has focus)
    #[serde(default = "default_key_prev_page")]
    pub key_prev_page: String,
    #[serde(default = "default_key_next_page")]
    pub key_next_page: String,
    #[serde(default = "default_key_prev_chapter")]
    pub key_prev_chapter: String,
    #[serde(default = "default_key_next_chapter")]
    pub key_next_chapter: String,

    // Quick hide
    #[serde(default)]
    pub quick_hide_mode: QuickHideMode,

    // Native global hotkeys (zero-flash, work even when IDE/Word is focused)
    #[serde(default = "default_true")]
    pub global_hotkeys_enabled: bool,
    #[serde(default = "default_hk_boss")]
    pub hk_boss_toggle: String,
    #[serde(default = "default_hk_prev_page")]
    pub hk_prev_page: String,
    #[serde(default = "default_hk_next_page")]
    pub hk_next_page: String,
    #[serde(default = "default_hk_prev_chapter")]
    pub hk_prev_chapter: String,
    #[serde(default = "default_hk_next_chapter")]
    pub hk_next_chapter: String,
    #[serde(default = "default_hk_toggle_auto")]
    pub hk_toggle_auto: String,
    #[serde(default = "default_hk_toggle_move")]
    pub hk_toggle_move: String,
    #[serde(default)]
    pub hk_close_reader: String,

    // Custom optional chapter regex
    #[serde(default)]
    pub custom_chapter_regex: String,
}

fn default_true() -> bool {
    true
}
fn default_bg_hex() -> String {
    "#2B2B2B".to_string()
}
fn default_text_hex() -> String {
    "#A9B7C6".to_string()
}
fn default_bg_opacity() -> u8 {
    92
}
fn default_text_opacity() -> u8 {
    96
}
fn default_font_family() -> String {
    "Microsoft YaHei UI".to_string()
}
fn default_font_size() -> i32 {
    15
}
fn default_line_spacing() -> i32 {
    5
}
fn default_padding() -> i32 {
    10
}
fn default_win_x() -> i32 {
    260
}
fn default_win_y() -> i32 {
    680
}
fn default_win_w() -> i32 {
    520
}
fn default_win_h() -> i32 {
    126
}
fn default_chars_per_page() -> usize {
    120
}
fn default_auto_page_secs() -> f32 {
    5.0
}
fn default_key_prev_page() -> String {
    "Left".to_string()
}
fn default_key_next_page() -> String {
    "Right".to_string()
}
fn default_key_prev_chapter() -> String {
    "Up".to_string()
}
fn default_key_next_chapter() -> String {
    "Down".to_string()
}
fn default_hk_boss() -> String {
    "Alt+H".to_string()
}
fn default_hk_prev_page() -> String {
    "Alt+Left".to_string()
}
fn default_hk_next_page() -> String {
    "Alt+Right".to_string()
}
fn default_hk_prev_chapter() -> String {
    "Alt+Up".to_string()
}
fn default_hk_next_chapter() -> String {
    "Alt+Down".to_string()
}
fn default_hk_toggle_auto() -> String {
    "Alt+P".to_string()
}
fn default_hk_toggle_move() -> String {
    "Alt+M".to_string()
}

impl Default for ReaderConfig {
    fn default() -> Self {
        Self {
            bg_hex: default_bg_hex(),
            text_hex: default_text_hex(),
            bg_opacity: default_bg_opacity(),
            text_opacity: default_text_opacity(),
            font_family: default_font_family(),
            font_size: default_font_size(),
            font_bold: false,
            line_spacing: default_line_spacing(),
            padding: default_padding(),
            show_progress: true,
            show_chapter: true,
            show_border: false,
            single_line_mode: false,
            win_x: default_win_x(),
            win_y: default_win_y(),
            win_w: default_win_w(),
            win_h: default_win_h(),
            always_on_top: true,
            hide_from_taskbar: true,
            window_move_enabled: true,
            custom_drag_enabled: true,
            hide_bookshelf_on_read: true,
            chars_per_page: default_chars_per_page(),
            auto_fit_page: true,
            mouse_page_turn: true,
            reverse_mouse_page: false,
            wheel_page_turn: true,
            auto_page_enabled: false,
            auto_page_interval_secs: default_auto_page_secs(),
            key_prev_page: default_key_prev_page(),
            key_next_page: default_key_next_page(),
            key_prev_chapter: default_key_prev_chapter(),
            key_next_chapter: default_key_next_chapter(),
            quick_hide_mode: QuickHideMode::Off,
            global_hotkeys_enabled: true,
            hk_boss_toggle: default_hk_boss(),
            hk_prev_page: default_hk_prev_page(),
            hk_next_page: default_hk_next_page(),
            hk_prev_chapter: default_hk_prev_chapter(),
            hk_next_chapter: default_hk_next_chapter(),
            hk_toggle_auto: default_hk_toggle_auto(),
            hk_toggle_move: default_hk_toggle_move(),
            hk_close_reader: String::new(),
            custom_chapter_regex: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BookEntry {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub author: String,
    /// `"txt"` | `"epub"` | `"mobi"`
    pub format: String,
    pub file_path: String,
    #[serde(default)]
    pub cover_theme: usize,
    #[serde(default)]
    pub total_chars: usize,
    #[serde(default)]
    pub char_offset: usize,
    #[serde(default)]
    pub chapter_count: usize,
    #[serde(default)]
    pub current_chapter: String,
    #[serde(default)]
    pub added_at: String,
    #[serde(default)]
    pub last_read_at: String,
}

impl BookEntry {
    pub fn progress_pct(&self) -> f64 {
        if self.total_chars == 0 {
            0.0
        } else {
            ((self.char_offset.min(self.total_chars) as f64 / self.total_chars as f64) * 100.0)
                .clamp(0.0, 100.0)
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BookshelfState {
    #[serde(default)]
    pub books: Vec<BookEntry>,
    #[serde(default)]
    pub last_book_id: Option<String>,
}

/// Parses `#RRGGBB` or `RRGGBB` hex string into `(r, g, b)`.
pub fn parse_hex_rgb(raw: &str, fallback: (u8, u8, u8)) -> (u8, u8, u8) {
    let s = raw.trim().trim_start_matches('#');
    if s.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&s[0..2], 16),
            u8::from_str_radix(&s[2..4], 16),
            u8::from_str_radix(&s[4..6], 16),
        ) {
            return (r, g, b);
        }
    } else if s.len() == 3 {
        let chars: Vec<char> = s.chars().collect();
        let hex2 = |c: char| format!("{c}{c}");
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&hex2(chars[0]), 16),
            u8::from_str_radix(&hex2(chars[1]), 16),
            u8::from_str_radix(&hex2(chars[2]), 16),
        ) {
            return (r, g, b);
        }
    }
    fallback
}

pub fn format_hex_rgb(r: u8, g: u8, b: u8) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// Parses a single key token into a Windows virtual-key code (`VK_*`).
pub fn parse_vk_token(raw: &str) -> Option<u32> {
    let t = raw.trim().to_ascii_uppercase();
    if t.is_empty() {
        return None;
    }
    match t.as_str() {
        "LEFT" | "ARROWLEFT" => Some(VK_LEFT as u32),
        "RIGHT" | "ARROWRIGHT" => Some(VK_RIGHT as u32),
        "UP" | "ARROWUP" => Some(VK_UP as u32),
        "DOWN" | "ARROWDOWN" => Some(VK_DOWN as u32),
        "PAGEUP" | "PGUP" => Some(VK_PRIOR as u32),
        "PAGEDOWN" | "PGDN" => Some(VK_NEXT as u32),
        "HOME" => Some(VK_HOME as u32),
        "END" => Some(VK_END as u32),
        "SPACE" | "SPACEBAR" => Some(VK_SPACE as u32),
        "ENTER" | "RETURN" => Some(VK_RETURN as u32),
        "ESC" | "ESCAPE" => Some(VK_ESCAPE as u32),
        "TAB" => Some(VK_TAB as u32),
        "BACKSPACE" | "BACK" => Some(VK_BACK as u32),
        "," | "COMMA" => Some(VK_OEM_COMMA as u32),
        "." | "PERIOD" => Some(VK_OEM_PERIOD as u32),
        "-" | "MINUS" => Some(VK_OEM_MINUS as u32),
        "=" | "+" | "PLUS" | "EQUAL" => Some(VK_OEM_PLUS as u32),
        _ => {
            if let Some(num_str) = t.strip_prefix('F')
                && let Ok(n) = num_str.parse::<u32>()
                && (1..=12).contains(&n)
            {
                return Some(VK_F1 as u32 + (n - 1));
            }
            let bytes = t.as_bytes();
            if bytes.len() == 1 && (bytes[0].is_ascii_uppercase() || bytes[0].is_ascii_digit()) {
                return Some(bytes[0] as u32);
            }
            None
        }
    }
}

/// Parses a global hotkey string such as `"Alt+H"`, `"Ctrl+Shift+Right"`, `"F9"`
/// into `(win32_modifiers, vk_code)` suitable for `RegisterHotKey`.
pub fn parse_global_hotkey(spec: &str) -> Option<(u32, u32)> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut mods: u32 = MOD_NOREPEAT;
    let mut key_vk: Option<u32> = None;
    for part in trimmed.split('+') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        match p.to_ascii_uppercase().as_str() {
            "ALT" => mods |= MOD_ALT,
            "CTRL" | "CONTROL" => mods |= MOD_CONTROL,
            "SHIFT" => mods |= MOD_SHIFT,
            "WIN" | "SUPER" | "META" => mods |= MOD_WIN,
            other => {
                key_vk = parse_vk_token(other);
            }
        }
    }
    let vk = key_vk?;
    // Require at least one modifier or an F-key so normal typing isn't hijacked globally
    let has_mod = (mods & (MOD_ALT | MOD_CONTROL | MOD_SHIFT | MOD_WIN)) != 0;
    let is_fn_key = vk >= VK_F1 as u32 && vk <= (VK_F1 as u32 + 11);
    if !has_mod && !is_fn_key {
        return None;
    }
    Some((mods, vk))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_and_hotkey_parsing_works() {
        assert_eq!(parse_hex_rgb("#2B2B2B", (0, 0, 0)), (0x2B, 0x2B, 0x2B));
        assert_eq!(parse_hex_rgb("fff", (0, 0, 0)), (255, 255, 255));
        assert_eq!(parse_hex_rgb("xyz", (1, 2, 3)), (1, 2, 3));

        let (mods, vk) = parse_global_hotkey("Alt+H").unwrap();
        assert_eq!(vk, b'H' as u32);
        assert_ne!(mods & MOD_ALT, 0);

        let (mods2, vk2) = parse_global_hotkey("Ctrl+Shift+Right").unwrap();
        assert_eq!(vk2, VK_RIGHT as u32);
        assert_ne!(mods2 & MOD_CONTROL, 0);
        assert_ne!(mods2 & MOD_SHIFT, 0);

        // Plain single letter without modifier is rejected for global hotkeys
        assert!(parse_global_hotkey("A").is_none());
        // Function key without modifier is allowed
        assert!(parse_global_hotkey("F9").is_some());
    }
}
