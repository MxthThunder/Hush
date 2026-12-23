//! Settings in `%APPDATA%\Hush\hush.toml`. The settings window writes this
//! file for you, so you rarely need to edit it by hand.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Deserialize, Serialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Appearance {
    /// card | pill | minimal | bubble
    pub layout: String,
    pub width: f32,
    pub corner_radius: f32,
    pub font: String,
    pub title_size: f32,
    pub body_size: f32,
    pub body_lines: u32,
    pub show_avatar: bool,
    pub app_icons: bool,
    pub show_progress: bool,
    pub show_time: bool,
    pub shadow: bool,
    pub background: String,
    pub border: String,
    pub text: String,
    pub muted: String,
    pub accents: Vec<String>,
    /// drawn with Reply / Open buttons (set while a card is hovered; not saved)
    #[serde(skip)]
    pub actions: bool,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            layout: "card".into(),
            width: 340.0,
            corner_radius: 14.0,
            font: "Segoe UI Variable Text".into(),
            title_size: 13.5,
            body_size: 12.5,
            body_lines: 2,
            show_avatar: true,
            app_icons: true,
            show_progress: true,
            show_time: true,
            shadow: true,
            background: "#f3dff2f7".into(),
            border: "#dab9d6".into(),
            text: "#2a2233".into(),
            muted: "#6b5a74".into(),
            accents: strs(&["#f7b9d3", "#d1c3eb", "#bfe3f8", "#dab9d6", "#fdd0df"]),
            actions: false,
        }
    }
}

#[derive(Deserialize, Serialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Effects {
    /// slide | pop | fade | bounce | drop
    pub animation: String,
    /// 0.5 = slow, 1 = normal, 2 = fast
    pub speed: f32,
    /// off | soft | chime | mail | custom
    pub sound: String,
    /// .wav file used when sound = "custom"
    pub sound_file: String,
    /// which way cards come in: auto (from the nearest edge) | top | bottom | left | right
    pub from: String,
}

impl Default for Effects {
    fn default() -> Self {
        Self { animation: "slide".into(), speed: 1.0, sound: "off".into(), sound_file: String::new(), from: "auto".into() }
    }
}

#[derive(Deserialize, Serialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Behavior {
    /// one of POSITIONS, or "free" for any spot (free_x / free_y)
    pub position: String,
    /// with position = "free": where the cards sit, as a fraction of the
    /// screen's width and height (0 = left / top, 1 = right / bottom)
    pub free_x: f32,
    pub free_y: f32,
    /// the position picker places the card anywhere instead of snapping
    pub free_placement: bool,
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
    /// Stay quiet while Windows' Do not disturb / Focus is on.
    pub follow_do_not_disturb: bool,
    /// show the sender's picture when the notification has one on this PC
    pub sender_photos: bool,
    /// also download sender pictures that apps only give as web links
    /// (WhatsApp does this). Off unless the user turns it on.
    pub sender_photos_online: bool,
    /// show a "Copy 482913" button on cards that carry a one-time code
    pub otp_copy: bool,
    /// swipe a card right to close it, left to reply (or its first action)
    pub swipe: bool,
    /// remember recent notifications (in memory only, gone when Hush quits)
    pub keep_history: bool,
    /// look on GitHub once a day for a newer Hush (not in the Store version,
    /// which the Store keeps up to date)
    pub check_updates: bool,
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
            follow_do_not_disturb: true,
            free_x: 0.5,
            free_y: 0.12,
            free_placement: false,
            sender_photos: true,
            sender_photos_online: false,
            otp_copy: true,
            swipe: true,
            keep_history: true,
            check_updates: true,
        }
    }
}

/// Global keyboard shortcuts, written like "Ctrl+Shift+Alt+X". Leave one empty to
/// turn just that one off.
#[derive(Deserialize, Serialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Shortcuts {
    pub enabled: bool,
    /// close every card (they stay in Notification Center)
    pub dismiss_all: String,
    /// start typing a reply to the newest card that can be replied to
    pub reply_latest: String,
    /// pause / resume popups
    pub quiet: String,
    /// open the history of recent notifications
    pub history: String,
    /// open (or close) the island
    pub island: String,
}

impl Default for Shortcuts {
    fn default() -> Self {
        // Not plain Ctrl+Alt: that's AltGr on many keyboards (AltGr+Q types
        // "@" on a German one), and a shortcut would swallow those characters.
        Self { enabled: true, dismiss_all: "Ctrl+Shift+Alt+X".into(), reply_latest: "Ctrl+Shift+Alt+R".into(), quiet: "Ctrl+Shift+Alt+Q".into(), history: "Ctrl+Shift+Alt+H".into(), island: "Ctrl+Shift+Alt+N".into() }
    }
}

/// Per-app overrides. Anything left out uses the normal setting.
#[derive(Deserialize, Serialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct Rule {
    pub app: String,
    /// don't show cards from this app at all
    pub mute: bool,
    /// fixed accent colour instead of the automatic one
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    /// seconds; 0 = stays until you dismiss it
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_secs: Option<f32>,
    /// no Hush sound for this app
    pub silent: bool,
}

#[derive(Deserialize, Serialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Config {
    /// name of the skin last picked (just a label)
    pub skin: String,
    /// up to 3 skins starred in Customise; the tray menu shows just these
    pub favorite_skins: Vec<String>,
    pub appearance: Appearance,
    pub effects: Effects,
    pub behavior: Behavior,
    pub shortcuts: Shortcuts,
    /// the "now playing" island at the top of the screen
    pub island: Island,
    pub rules: Vec<Rule>,
    /// apps that have sent notifications, shown in Settings > Apps
    pub known_apps: Vec<String>,
    /// the "Hush is running" welcome card has been shown
    pub welcome_done: bool,
    /// newest version we've already shown an "update available" card for
    pub update_seen: String,
}

fn b_free(b: &mut Behavior) {
    b.free_x = num(b.free_x, 0.0, 1.0, 0.5);
    b.free_y = num(b.free_y, 0.0, 1.0, 0.12);
    if b.position != "free" && !POSITIONS.contains(&b.position.as_str()) {
        b.position = "bottom-right".into();
    }
}

/// The island: a small pill at the top of the screen showing what's playing.
#[derive(Deserialize, Serialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Island {
    pub enabled: bool,
    /// incoming calls (WhatsApp, Teams, Phone Link...) ring on the island
    /// with Answer / Decline
    pub calls: bool,
    /// top-left | top-center | top-right
    pub position: String,
    pub spotify: bool,
    pub apple_music: bool,
    pub media_player: bool,
    /// browsers and any other app that tells Windows what it's playing
    pub other_players: bool,
    pub show_art: bool,
    /// a black notch; off = the colours of the current skin
    pub dark: bool,
    /// hide while a game, video or presentation is full screen
    pub hide_fullscreen: bool,
    /// tuck away this many seconds after pausing (0 = stay)
    pub hide_paused_secs: f32,
}

impl Default for Island {
    fn default() -> Self {
        Self {
            enabled: true,
            calls: true,
            position: "top-center".into(),
            spotify: true,
            apple_music: true,
            media_player: true,
            other_players: false,
            show_art: true,
            dark: true,
            hide_fullscreen: true,
            hide_paused_secs: 8.0,
        }
    }
}

/// How many skins can be starred for the tray menu.
pub const MAX_FAVORITES: usize = 3;

/// Star or unstar a skin. Starring a 4th drops the oldest star.
pub fn toggle_favorite(favs: &mut Vec<String>, name: &str) {
    if let Some(p) = favs.iter().position(|f| f == name) {
        favs.remove(p);
    } else {
        if favs.len() >= MAX_FAVORITES {
            favs.remove(0);
        }
        favs.push(name.to_string());
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            skin: "Pastel".into(),
            favorite_skins: vec!["Pastel".into(), "Midnight".into(), "Glass".into()],
            appearance: Appearance::default(),
            effects: Effects::default(),
            behavior: Behavior::default(),
            shortcuts: Shortcuts::default(),
            island: Island::default(),
            rules: vec![],
            known_apps: vec![],
            welcome_done: false,
            update_seen: String::new(),
        }
    }
}

/// A number from a settings or skin file, kept within `lo..=hi`; anything
/// that isn't a real number (nan, inf) becomes `default`.
fn num(v: f32, lo: f32, hi: f32, default: f32) -> f32 {
    if v.is_finite() {
        v.clamp(lo, hi)
    } else {
        default
    }
}

impl Appearance {
    /// Keeps every value in a usable range. Skins are shared between people,
    /// so a file can hold anything (huge sizes, nan, negative widths).
    pub fn sanitize(&mut self) {
        let d = Appearance::default();
        self.width = num(self.width, 220.0, 600.0, d.width);
        self.corner_radius = num(self.corner_radius, 0.0, 40.0, d.corner_radius);
        self.title_size = num(self.title_size, 8.0, 32.0, d.title_size);
        self.body_size = num(self.body_size, 8.0, 28.0, d.body_size);
        self.body_lines = self.body_lines.min(10);
        self.accents.truncate(32);
        if self.accents.is_empty() {
            self.accents = d.accents;
        }
        if self.font.trim().is_empty() || self.font.len() > 100 {
            self.font = d.font;
        }
    }
}

impl Config {
    /// Keeps every value in a usable range (see `Appearance::sanitize`).
    pub fn sanitize(&mut self) {
        self.appearance.sanitize();
        let d = Behavior::default();
        let b = &mut self.behavior;
        b.margin = num(b.margin, 0.0, 200.0, d.margin);
        b.gap = num(b.gap, 0.0, 100.0, d.gap);
        b.duration_secs = num(b.duration_secs, 0.0, 3600.0, d.duration_secs);
        b.max_visible = b.max_visible.clamp(1, 20);
        b.poll_ms = b.poll_ms.clamp(150, 10_000);
        self.effects.speed = num(self.effects.speed, 0.3, 3.0, 1.0);
        b_free(&mut self.behavior);
        let i = &mut self.island;
        i.hide_paused_secs = num(i.hide_paused_secs, 0.0, 120.0, 8.0);
        if !["top-left", "top-center", "top-right"].contains(&i.position.as_str()) {
            i.position = "top-center".into();
        }
        if !["auto", "top", "bottom", "left", "right"].contains(&self.effects.from.as_str()) {
            self.effects.from = "auto".into();
        }
        // at most 3 favourites, no repeats, no blank names
        let mut favs: Vec<String> = vec![];
        for f in self.favorite_skins.drain(..) {
            let f = f.trim().to_string();
            if !f.is_empty() && !favs.contains(&f) {
                favs.push(f);
            }
        }
        favs.truncate(MAX_FAVORITES);
        self.favorite_skins = favs;
        for r in &mut self.rules {
            r.duration_secs = r.duration_secs.map(|v| num(v, 0.0, 3600.0, 5.0));
        }
        // Earlier versions used plain Ctrl+Alt shortcuts, which clash with
        // AltGr on many keyboards. Move anyone still on those defaults over.
        let sc = &mut self.shortcuts;
        let new = Shortcuts::default();
        for (cur, old, newer) in [
            (&mut sc.dismiss_all, "Ctrl+Alt+X", new.dismiss_all),
            (&mut sc.reply_latest, "Ctrl+Alt+R", new.reply_latest),
            (&mut sc.quiet, "Ctrl+Alt+Q", new.quiet),
        ] {
            if cur.eq_ignore_ascii_case(old) {
                *cur = newer;
            }
        }
    }

    pub fn rule(&self, app: &str) -> Option<&Rule> {
        self.rules.iter().find(|r| r.app.eq_ignore_ascii_case(app))
    }

    pub fn rule_mut(&mut self, app: &str) -> &mut Rule {
        if let Some(i) = self.rules.iter().position(|r| r.app.eq_ignore_ascii_case(app)) {
            return &mut self.rules[i];
        }
        self.rules.push(Rule { app: app.to_string(), ..Default::default() });
        self.rules.last_mut().unwrap()
    }

    /// Drops rules that no longer change anything.
    pub fn tidy_rules(&mut self) {
        self.rules.retain(|r| r.mute || r.silent || r.accent.is_some() || r.duration_secs.is_some());
    }

    pub fn is_muted(&self, app: &str) -> bool {
        self.behavior.ignore_apps.iter().any(|a| a.eq_ignore_ascii_case(app)) || self.rule(app).map(|r| r.mute).unwrap_or(false)
    }
}

/// Where cards can appear, in screen-grid order (row by row).
pub const POSITIONS: [&str; 9] = [
    "top-left", "top-center", "top-right",
    "middle-left", "center", "middle-right",
    "bottom-left", "bottom-center", "bottom-right",
];

/// (column, row) of a position, each 0 = left/top, 1 = middle, 2 = right/bottom.
pub fn pos_grid(p: &str) -> (u8, u8) {
    let col = if p.ends_with("left") { 0 } else if p.ends_with("right") { 2 } else { 1 };
    let row = if p.starts_with("top") { 0 } else if p.starts_with("bottom") { 2 } else { 1 };
    (col, row)
}

impl Behavior {
    /// The 3x3 cell the cards are in (for a free spot: the nearest one).
    pub fn grid(&self) -> (u8, u8) {
        if self.position == "free" {
            let cell = |f: f32| if f < 1.0 / 3.0 { 0 } else if f > 2.0 / 3.0 { 2 } else { 1 };
            (cell(self.free_x), cell(self.free_y))
        } else {
            pos_grid(&self.position)
        }
    }
}

/// Which edge cards come in from: "left" | "right" | "top" | "bottom".
/// `from` = "auto" means the edge nearest to where they sit.
pub fn entrance_side<'a>(b: &Behavior, from: &'a str) -> &'a str {
    match from {
        "top" | "bottom" | "left" | "right" => from,
        _ => match b.grid() {
            (0, _) => "left",
            (2, _) => "right",
            (_, 0) => "top",
            _ => "bottom",
        },
    }
}

/// Turns an animation offset (`along` = toward the entrance edge, `y` =
/// extra vertical) into an x/y offset.
pub fn anim_offset(b: &Behavior, from: &str, along: f32, y: f32) -> (f32, f32) {
    match entrance_side(b, from) {
        "left" => (-along, y),
        "right" => (along, y),
        "top" => (0.0, y - along),
        _ => (0.0, y + along),
    }
}

pub fn pos_label(p: &str) -> String {
    match p {
        "free" => "Your spot".into(),
        "center" => "Centre".into(),
        _ => {
            let s = p.replace("middle", "mid").replace("center", "centre").replace('-', " ");
            let mut c = s.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        }
    }
}

/// Apps whose notifications usually have a Reply box.
pub fn can_reply(app: &str) -> bool {
    let a = app.to_lowercase();
    ["whatsapp", "telegram", "discord", "phone link", "messages", "teams", "slack", "signal", "messenger", "instagram", "skype", "outlook", "mail"]
        .iter()
        .any(|k| a.contains(k))
}

pub fn strs(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Where Hush keeps its data: %APPDATA%\Hush (falls back to the exe's folder).
pub fn data_dir() -> PathBuf {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        // Store installs keep data in the app's own folder, which Explorer
        // and Notepad can open directly.
        if crate::packaged::is_packaged() {
            if let Some(p) = windows::Storage::ApplicationData::Current()
                .and_then(|d| d.LocalFolder())
                .and_then(|f| f.Path())
                .ok()
            {
                return PathBuf::from(p.to_string_lossy());
            }
        }
        let dir = appdata_dir().unwrap_or_else(exe_dir);
        if std::fs::create_dir_all(&dir).is_err() {
            return exe_dir();
        }
        dir
    })
    .clone()
}

fn appdata_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("Hush"))
}

pub fn config_path() -> PathBuf {
    data_dir().join("hush.toml")
}

pub fn skins_dir() -> PathBuf {
    data_dir().join("skins")
}

/// Older versions kept hush.toml and skins\ next to hush.exe. Copy them into
/// AppData once, so upgrading keeps everyone's settings. The originals are
/// left alone.
fn migrate_from_exe_dir() {
    // The Store version also picks up settings from the plain hush.exe.
    let old = if crate::packaged::is_packaged() { appdata_dir().unwrap_or_else(exe_dir) } else { exe_dir() };
    let new = data_dir();
    if old == new {
        return;
    }
    let old_cfg = old.join("hush.toml");
    if !config_path().exists() && old_cfg.exists() {
        let _ = std::fs::copy(&old_cfg, config_path());
    }
    if let Ok(entries) = std::fs::read_dir(old.join("skins")) {
        let dest = skins_dir();
        let _ = std::fs::create_dir_all(&dest);
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("toml")) {
                if let Some(name) = p.file_name() {
                    let target = dest.join(name);
                    if !target.exists() {
                        let _ = std::fs::copy(&p, target);
                    }
                }
            }
        }
    }
}

const HEADER: &str = "# Hush settings. Click the tray icon > Customise to change these with\n\
# a live preview. You can also edit this file and pick \"Reload settings\".\n\
# Colours are \"#rrggbb\" or \"#rrggbbaa\" (aa = opacity).\n\n";

/// Set when hush.toml exists but couldn't be read (locked, permissions):
/// saving would replace it with defaults, so nothing is saved until it can
/// be read again.
static SAVE_BLOCKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn save(cfg: &Config) {
    if SAVE_BLOCKED.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    match toml::to_string_pretty(cfg) {
        Ok(text) => {
            // Write to a temp file and swap it in, so the settings file is
            // never left half-written.
            let path = config_path();
            let tmp = path.with_extension("toml.tmp");
            if std::fs::write(&tmp, format!("{HEADER}{text}")).is_ok() && std::fs::rename(&tmp, &path).is_err() {
                let _ = std::fs::remove_file(&tmp);
            }
        }
        Err(e) => crate::log(&format!("could not save settings: {e}")),
    }
}

/// First run: add the example skin to the skins folder so a lone hush.exe is
/// all anyone needs to download.
fn write_example_skin() {
    let dir = skins_dir();
    let file = dir.join("Lavender pill.toml");
    if !file.exists() {
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(file, include_str!("../skins/Lavender pill.toml"));
    }
}

/// Loads the config, writing the default file first if it doesn't exist.
/// Returns the config plus an error message if the file couldn't be parsed.
pub fn load() -> (Config, Option<String>) {
    migrate_from_exe_dir();
    let path = config_path();
    if !path.exists() {
        save(&Config::default());
        write_example_skin();
    }
    // Someone who already has a settings file has seen the welcome card.
    let existing = || Config { welcome_done: true, ..Config::default() };
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            SAVE_BLOCKED.store(false, std::sync::atomic::Ordering::Relaxed);
            match toml::from_str::<Config>(&text) {
                Ok(mut cfg) => {
                    cfg.sanitize();
                    cfg.tidy_rules();
                    (cfg, None)
                }
                Err(e) => {
                    // Keep the user's file: the next save would otherwise
                    // replace it with the defaults Hush falls back to now.
                    let backup = path.with_extension("toml.bak");
                    let kept = std::fs::write(&backup, &text).is_ok();
                    let mut msg = format!("hush.toml: {e}");
                    if kept {
                        msg.push_str("\nYour file was kept as hush.toml.bak.");
                    }
                    (existing(), Some(msg))
                }
            }
        }
        Err(e) => {
            SAVE_BLOCKED.store(true, std::sync::atomic::Ordering::Relaxed);
            crate::log(&format!("couldn't read hush.toml ({e}); not saving until it can be read"));
            (existing(), Some("Hush couldn't read hush.toml, so it's using the default look for now. Your file wasn't changed.".into()))
        }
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

/// Same colour with a new opacity (0..1).
pub fn with_opacity(s: &str, a: f32) -> String {
    let h = s.trim().trim_start_matches('#');
    let rgb = h.get(0..6).unwrap_or("ffffff");
    format!("#{rgb}{:02x}", (a.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// Same colour without opacity, for comparing swatches.
pub fn rgb_of(s: &str) -> String {
    s.trim().trim_start_matches('#').get(0..6).unwrap_or("").to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_spots_and_entrance_sides() {
        let mut b = Behavior { position: "free".into(), free_x: 0.9, free_y: 0.5, ..Behavior::default() };
        assert_eq!(b.grid(), (2, 1));
        assert_eq!(entrance_side(&b, "auto"), "right");
        assert_eq!(entrance_side(&b, "top"), "top");
        assert_eq!(anim_offset(&b, "top", 10.0, 0.0), (0.0, -10.0));
        b.free_x = 0.5;
        b.free_y = 0.05;
        assert_eq!(entrance_side(&b, "auto"), "top");
        let mut c = Config::default();
        c.behavior.free_x = f32::NAN;
        c.behavior.position = "nowhere".into();
        c.effects.from = "sideways".into();
        c.sanitize();
        assert_eq!((c.behavior.free_x, c.behavior.position.as_str(), c.effects.from.as_str()), (0.5, "bottom-right", "auto"));
    }

    #[test]
    fn favourites_keep_at_most_three() {
        let mut f = vec!["Pastel".to_string(), "Midnight".into(), "Glass".into()];
        toggle_favorite(&mut f, "Neon");
        assert_eq!(f, ["Midnight", "Glass", "Neon"]);
        toggle_favorite(&mut f, "Glass");
        assert_eq!(f, ["Midnight", "Neon"]);
        let mut c = Config { favorite_skins: vec!["A".into(), "A".into(), " ".into(), "B".into(), "C".into(), "D".into()], ..Config::default() };
        c.sanitize();
        assert_eq!(c.favorite_skins, ["A", "B", "C"]);
    }

    #[test]
    fn bad_numbers_are_fixed() {
        let text = "[appearance]\nwidth = nan\ntitle_size = 1e30\nbody_size = -inf\ncorner_radius = -4.0\nbody_lines = 99999\n[behavior]\nmax_visible = 0\npoll_ms = 1\nduration_secs = inf\n[effects]\nspeed = nan\n";
        let mut cfg: Config = toml::from_str(text).unwrap();
        cfg.sanitize();
        let d = Config::default();
        assert_eq!(cfg.appearance.width, d.appearance.width);
        assert_eq!(cfg.appearance.title_size, 32.0);
        assert_eq!(cfg.appearance.body_size, d.appearance.body_size);
        assert_eq!(cfg.appearance.corner_radius, 0.0);
        assert_eq!(cfg.appearance.body_lines, 10);
        assert_eq!(cfg.behavior.max_visible, 1);
        assert_eq!(cfg.behavior.poll_ms, 150);
        assert_eq!(cfg.behavior.duration_secs, d.behavior.duration_secs);
        assert_eq!(cfg.effects.speed, 1.0);
    }

    #[test]
    fn old_altgr_shortcuts_move_to_the_new_ones() {
        let mut cfg: Config = toml::from_str("[shortcuts]\nquiet = \"Ctrl+Alt+Q\"\ndismiss_all = \"Win+Shift+H\"\n").unwrap();
        cfg.sanitize();
        assert_eq!(cfg.shortcuts.quiet, "Ctrl+Shift+Alt+Q");
        assert_eq!(cfg.shortcuts.dismiss_all, "Win+Shift+H");
    }
}
