//! Settings loaded from `hush.toml` next to the .exe.

use serde::Deserialize;
use std::path::PathBuf;

pub const DEFAULT_CONFIG: &str = r##"# Hush settings
# Edit this file, then right-click the tray icon > "Reload settings".
# Colours are "#rrggbb" or "#rrggbbaa".

[appearance]
width = 340              # card width in px (scaled for your display)
corner_radius = 14       # 0 = square, 14 = soft, 22 = pill-ish
font = "Segoe UI Variable Text"
title_size = 13.5
body_size = 12.5
body_lines = 2           # max body lines before "..."
show_avatar = true       # coloured circle with the app's first letter
show_progress = true     # thin bar showing time left
show_time = true

# Pastel theme
background = "#f3dff2f7" # lavender, slightly see-through
border     = "#dab9d6"
text       = "#2a2233"
muted      = "#6b5a74"
accents    = ["#f7b9d3", "#d1c3eb", "#bfe3f8", "#dab9d6", "#fdd0df"]

# Dark theme - uncomment these and comment out the pastel ones above
# background = "#1e1b24f2"
# border     = "#3a3344"
# text       = "#f3eef7"
# muted      = "#a99bb5"
# accents    = ["#f7b9d3", "#d1c3eb", "#bfe3f8", "#dab9d6", "#fdd0df"]

[behavior]
position = "bottom-right"   # bottom-right | top-right | bottom-left | top-left
margin = 14                 # gap from the screen edge
gap = 8                     # gap between stacked cards
duration_secs = 5.0         # how long a card stays (pauses while hovered)
max_visible = 4             # oldest card is pushed out beyond this
open_app_on_click = true    # left-click opens the app that sent it
remove_from_windows_on_dismiss = false  # also clear it from Notification Center
poll_ms = 400               # how often to check for new notifications
ignore_apps = []            # app names to skip, e.g. ["Windows Security"]
hide_windows_banners = true # push Windows' own banner off-screen so only Hush shows
windows_banner_titles = ["New notification"]  # banner window title (change if Windows isn't in English)
"##;

#[derive(Deserialize, Clone)]
#[serde(default)]
pub struct Appearance {
    pub width: f32,
    pub corner_radius: f32,
    pub font: String,
    pub title_size: f32,
    pub body_size: f32,
    pub body_lines: u32,
    pub show_avatar: bool,
    pub show_progress: bool,
    pub show_time: bool,
    pub background: String,
    pub border: String,
    pub text: String,
    pub muted: String,
    pub accents: Vec<String>,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            width: 340.0,
            corner_radius: 14.0,
            font: "Segoe UI Variable Text".into(),
            title_size: 13.5,
            body_size: 12.5,
            body_lines: 2,
            show_avatar: true,
            show_progress: true,
            show_time: true,
            background: "#f3dff2f7".into(),
            border: "#dab9d6".into(),
            text: "#2a2233".into(),
            muted: "#6b5a74".into(),
            accents: ["#f7b9d3", "#d1c3eb", "#bfe3f8", "#dab9d6", "#fdd0df"]
                .iter()
                .map(|s| s.to_string())
                .collect(),
        }
    }
}

#[derive(Deserialize, Clone)]
#[serde(default)]
pub struct Behavior {
    pub position: String,
    pub margin: f32,
    pub gap: f32,
    pub duration_secs: f32,
    pub max_visible: usize,
    pub open_app_on_click: bool,
    pub remove_from_windows_on_dismiss: bool,
    pub poll_ms: u64,
    pub ignore_apps: Vec<String>,
    pub hide_windows_banners: bool,
    pub windows_banner_titles: Vec<String>,
}

impl Default for Behavior {
    fn default() -> Self {
        Self {
            position: "bottom-right".into(),
            margin: 14.0,
            gap: 8.0,
            duration_secs: 5.0,
            max_visible: 4,
            open_app_on_click: true,
            remove_from_windows_on_dismiss: false,
            poll_ms: 400,
            ignore_apps: vec![],
            hide_windows_banners: true,
            windows_banner_titles: vec!["New notification".into()],
        }
    }
}

#[derive(Deserialize, Clone, Default)]
#[serde(default)]
pub struct Config {
    pub appearance: Appearance,
    pub behavior: Behavior,
}

pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn config_path() -> PathBuf {
    exe_dir().join("hush.toml")
}

/// Loads the config, writing the default file first if it doesn't exist.
/// Returns the config plus an error message if the file couldn't be parsed.
pub fn load() -> (Config, Option<String>) {
    let path = config_path();
    if !path.exists() {
        let _ = std::fs::write(&path, DEFAULT_CONFIG);
    }
    match std::fs::read_to_string(&path) {
        Ok(text) => match toml::from_str::<Config>(&text) {
            Ok(cfg) => (cfg, None),
            Err(e) => (Config::default(), Some(format!("hush.toml: {e}"))),
        },
        Err(_) => (Config::default(), None),
    }
}

/// "#rrggbb" or "#rrggbbaa" -> (r, g, b, a) in 0..1
pub fn parse_color(s: &str) -> (f32, f32, f32, f32) {
    let h = s.trim().trim_start_matches('#');
    let byte = |i: usize| u8::from_str_radix(h.get(i..i + 2).unwrap_or("ff"), 16).unwrap_or(255) as f32 / 255.0;
    match h.len() {
        6 => (byte(0), byte(2), byte(4), 1.0),
        8 => (byte(0), byte(2), byte(4), byte(6)),
        _ => (1.0, 0.0, 1.0, 1.0),
    }
}
