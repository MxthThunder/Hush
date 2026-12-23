//! The tray menu: a small custom-drawn panel with quick controls.

use windows::core::w;
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::render::{color, mix, rect, with_alpha, Align};
use windows_numerics::{Matrix3x2, Vector2};
use crate::ui::{Act, Flag, Num, Panel, Ui, UI_FONT};
use crate::{flag_get, num_frac, num_label, App, PanelState};

/// shadow margin around the panel (logical px)
pub const M: f32 = 16.0;
pub const W: f32 = 304.0;
/// height of the position picker in the menu
const PICKER_H: f32 = 116.0;
/// how much taller the position section is than the old side-by-side one
const PICKER_EXTRA: f32 = PICKER_H + 100.0 - 98.0;
/// menu height without the skin grid
const BASE_H: f32 = 472.0 + 44.0 + PICKER_EXTRA;
/// one row: 3 favourite skins and an "All skins" tile
const COLS: usize = 4;
const TILE_H: f32 = 50.0;
const TILE_GAP: f32 = 8.0;

/// The menu always shows one row of skins now.
pub fn skin_rows(_n: usize) -> usize {
    1
}

/// Menu height for this many rows of skin tiles.
pub fn height(rows: usize) -> f32 {
    BASE_H + rows as f32 * (TILE_H + TILE_GAP)
}

/// The starred skins that still exist, in the order they were starred.
/// With none starred (or all deleted) the first few skins stand in.
pub fn favorite_indices(app: &App) -> Vec<usize> {
    let mut v: Vec<usize> = app.cfg.favorite_skins.iter().filter_map(|f| app.skins.iter().position(|s| &s.name == f)).collect();
    if v.is_empty() {
        v = (0..app.skins.len().min(crate::config::MAX_FAVORITES)).collect();
    }
    v.truncate(crate::config::MAX_FAVORITES);
    v
}

pub fn build(app: &App, ui: &mut Ui) {
    let (ox, oy) = (M, M);
    let t = crate::ui::theme();
    let rows = app.menu_rows.max(1);
    let h = height(rows);
    ui.shadowed_panel(rect(ox, oy, ox + W, oy + h), 20.0);

    // header
    let hdr = rect(ox + 8.0, oy + 8.0, ox + W - 8.0, oy + 74.0);
    // drag the header to move the menu (it then stays open, pinned)
    ui.hit(rect(ox, oy, ox + W, oy + 80.0), Act::DragWindow);
    ui.g.gradient_round(hdr, 15.0, &[t.blush, t.lav, t.sky]);
    ui.g.stroke_round(&ui.b, hdr, 15.0, with_alpha(t.mauve, 0.6), 1.0);
    logo(ui, ox + 22.0, oy + 22.0, 38.0);
    ui.text("Hush", ox + 70.0, oy + 18.0, 150.0, 24.0, 17.0, 700, t.ink, Align::Left);
    let sub = if app.paused {
        "Paused".to_string()
    } else if app.cfg.behavior.follow_do_not_disturb && crate::quiet::active() {
        "Do not disturb".to_string()
    } else if app.shown_today == 1 {
        "1 popup so far".to_string()
    } else {
        format!("{} popups so far", app.shown_today)
    };
    ui.text(&sub, ox + 70.0, oy + 42.0, 88.0, 18.0, 11.0, 500, t.muted, Align::Left);
    // pin: keeps the menu open as a little floating panel
    let pin = rect(ox + W - 108.0, oy + 26.0, ox + W - 78.0, oy + 56.0);
    pin_button(ui, pin, app.menu_pinned);
    ui.hit(pin, Act::Pin);
    // history: recent notifications
    let hist = rect(pin.left - 36.0, pin.top, pin.left - 6.0, pin.bottom);
    history_button(ui, hist, app.history.len());
    ui.hit(hist, Act::OpenHistory);
    let sw = rect(ox + W - 66.0, oy + 30.0, ox + W - 26.0, oy + 52.0);
    ui.switch("menu:on", sw.left, sw.top, !app.paused);
    ui.hit(rect(sw.left - 6.0, sw.top - 6.0, sw.right + 6.0, sw.bottom + 6.0), Act::Toggle(Flag::Enabled));

    // skins: your 3 starred favourites, big enough to tell apart, then a
    // tile that opens every skin in Customise
    let mut y = oy + 88.0;
    ui.section("Skin", ox + 18.0, y, 100.0);
    let favs = favorite_indices(app);
    let tw = (W - 36.0 - TILE_GAP * (COLS as f32 - 1.0)) / COLS as f32;
    let mut label = app.cfg.skin.clone();
    for (slot, &i) in favs.iter().enumerate() {
        let sk = &app.skins[i];
        let x = ox + 18.0 + slot as f32 * (tw + TILE_GAP);
        let r = rect(x, y + 24.0, x + tw, y + 24.0 + TILE_H);
        if ui.hot(&r) {
            label = sk.name.clone();
        }
        skin_tile(ui, sk, r, sk.name == app.cfg.skin);
        ui.hit(r, Act::Skin(i));
    }
    // "All skins" sits in the last column, whatever the number of favourites
    let x = ox + 18.0 + (COLS as f32 - 1.0) * (tw + TILE_GAP);
    let r = rect(x, y + 24.0, x + tw, y + 24.0 + TILE_H);
    let g = ui.ease("menu:more", if ui.hot(&r) { 1.0 } else { 0.0 });
    ui.boxr(r, 11.0, mix(t.surface, t.lav, 0.35 + g * 0.65), Some(with_alpha(t.mauve, 0.7)));
    // a tiny 2x2 grid icon above the words
    let (cx, cy) = ((r.left + r.right) / 2.0, r.top + 15.0);
    for (dx, dy) in [(-5.5, -5.5), (0.5, -5.5), (-5.5, 0.5), (0.5, 0.5)] {
        ui.g.fill_round(&ui.b, rect(cx + dx, cy + dy, cx + dx + 5.0, cy + dy + 5.0), 1.5, with_alpha(t.ink, 0.55 + g * 0.3));
    }
    ui.text("All skins", r.left, r.top + 24.0, tw, 20.0, 10.5, 650, t.ink, Align::Center);
    if g > 0.5 {
        label = format!("All {} skins · star up to 3", app.skins.len());
    } else if !favs.iter().any(|&i| app.skins[i].name == app.cfg.skin) {
        // the skin in use isn't a favourite: still say which it is
        label = format!("{} (in use)", app.cfg.skin);
    }
    ui.hit(r, Act::AllSkins);
    ui.text(&label, ox + W - 218.0, y, 200.0, 16.0, 11.0, 600, t.ink, Align::Right);

    y += 24.0 + TILE_H + 14.0 - 66.0;

    // corner + time
    y += 66.0;
    ui.section("Position & time", ox + 18.0, y, 200.0);
    // a little desktop: click a spot, or drag the card onto one
    let pw = W - 36.0;
    ui.position_picker("menu", &app.cfg.behavior, app.pos_drag, ox + 18.0, y + 22.0, pw, PICKER_H);
    let note = format!("{} · {}", crate::config::pos_label(&app.cfg.behavior.position), cap(&app.cfg.effects.animation));
    ui.text(&note, ox + 18.0, y + 28.0 + PICKER_H, pw * 0.55, 16.0, 11.0, 650, t.ink, Align::Left);
    // Snap / Anywhere chip: how dropping the card works
    let free = app.cfg.behavior.free_placement;
    let chip = rect(ox + 18.0 + pw - 96.0, y + 26.0 + PICKER_H, ox + 18.0 + pw, y + 46.0 + PICKER_H);
    let g = ui.ease("menu:freechip", if ui.hot(&chip) { 1.0 } else { 0.0 });
    ui.boxr(chip, 10.0, mix(if free { t.blush } else { t.surface }, t.lav, g * 0.6), Some(with_alpha(t.mauve, 0.8)));
    ui.text(if free { "Anywhere \u{2713}" } else { "Snap to spots" }, chip.left, chip.top, chip.right - chip.left, 20.0, 10.0, 650, t.ink, Align::Center);
    ui.hit(chip, Act::Toggle(Flag::FreePlace));
    ui.slider(Num::Duration, "Stay", &num_label(&app.cfg, Num::Duration), num_frac(&app.cfg, Num::Duration), ox + 18.0, y + 52.0 + PICKER_H, pw);

    // toggles
    y += 98.0 + PICKER_EXTRA;
    let rows = [
        ("Hide Windows banners", Flag::HideBanners),
        ("Real app icons", Flag::Icons),
        ("Start with Windows", Flag::Startup),
        ("Island: calls and music", Flag::Island),
    ];
    for (label, f) in rows {
        ui.toggle_row(label, "", f, flag_get(app, f), ox + 12.0, y, W - 24.0, 38.0);
        y += 44.0;
    }
    // sound row: click cycles through the sounds
    let r = rect(ox + 12.0, y, ox + W - 12.0, y + 38.0);
    let hot = ui.hot(&r);
    let g = ui.ease("menu:sound", if hot { 1.0 } else { 0.0 });
    ui.boxr(r, 10.0, mix(t.surface, t.lav, g * 0.7), Some(t.line));
    ui.text("Sound", r.left + 12.0, r.top, 120.0, 38.0, 12.5, 500, t.ink, Align::Left);
    let chip = rect(r.right - 92.0, r.top + 8.0, r.right - 10.0, r.bottom - 8.0);
    ui.g.gradient_round(chip, 8.0, &[t.blush, t.lav]);
    ui.text(&cap(&app.cfg.effects.sound), chip.left, chip.top, chip.right - chip.left, chip.bottom - chip.top, 11.0, 650, t.ink, Align::Center);
    ui.hit(r, Act::CycleSound);
    y += 50.0;

    // buttons
    let bw = (W - 24.0 - 16.0) / 3.0;
    ui.button("Test", Act::Test, ox + 12.0, y, bw, 40.0, 0);
    ui.button("Customise", Act::OpenSettings, ox + 20.0 + bw, y, bw, 40.0, 1);
    ui.button("Quit", Act::Quit, ox + 28.0 + bw * 2.0, y, bw, 40.0, 2);
    if let Some(v) = &app.update {
        // a newer Hush is out: the hint line becomes a link to it
        let r = rect(ox + 12.0, oy + h - 32.0, ox + W - 12.0, oy + h - 8.0);
        let g = ui.ease("menu:update", if ui.hot(&r) { 1.0 } else { 0.0 });
        ui.g.gradient_round(r, 12.0, &[mix(t.blush, t.pink, g), mix(t.lav, t.peri, g)]);
        ui.g.stroke_round(&ui.b, r, 12.0, with_alpha(t.mauve, 0.7), 1.0);
        ui.text(&format!("Hush {v} is out · click to get it"), r.left, r.top, r.right - r.left, r.bottom - r.top, 10.5, 650, t.ink, Align::Center);
        ui.hit(r, Act::OpenUpdate);
    } else {
        let hint = if app.menu_pinned { "Pinned · drag the top to move · Esc or tray icon to close" } else { "Drag the top to move · double-click the tray icon for Customise" };
        ui.text(hint, ox, oy + h - 26.0, W, 16.0, 10.0, 400, with_alpha(t.muted, 0.8), Align::Center);
    }
}

pub fn cap(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// The Hush logo: two stacked rounded cards on a gradient tile.
pub fn logo(ui: &Ui, x: f32, y: f32, d: f32) {
    let t = &ui.t;
    ui.g.gradient_round(rect(x, y, x + d, y + d), d * 0.3, &[t.pink, t.peri, t.sky]);
    ui.g.fill_round(&ui.b, rect(x + d * 0.22, y + d * 0.24, x + d * 0.84, y + d * 0.46), d * 0.08, with_alpha(t.surface, 0.55));
    ui.g.fill_round(&ui.b, rect(x + d * 0.16, y + d * 0.42, x + d * 0.80, y + d * 0.74), d * 0.1, t.surface);
    ui.g.circle(&ui.b, x + d * 0.29, y + d * 0.58, d * 0.07, t.pink);
    ui.g.fill_round(&ui.b, rect(x + d * 0.40, y + d * 0.55, x + d * 0.70, y + d * 0.61), d * 0.03, t.peri);
}

/// The pin button: a pushpin that leans over when unpinned and stands up
/// (on a coloured tile) when the menu is pinned.
/// A little clock tile; a dot when there's anything in History.
fn history_button(ui: &mut Ui, r: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F, count: usize) {
    let t = crate::ui::theme();
    let hk = ui.ease("menu:hist-hot", if ui.hot(&r) { 1.0 } else { 0.0 });
    ui.g.fill_round(&ui.b, r, 9.0, with_alpha(t.surface, 0.55 + 0.35 * hk));
    ui.g.stroke_round(&ui.b, r, 9.0, with_alpha(t.mauve, 0.55 + 0.45 * hk), 1.2);
    let (cx, cy) = ((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0);
    let ink = mix(with_alpha(t.ink, 0.72), t.ink, hk);
    ui.g.stroke_round(&ui.b, rect(cx - 7.0, cy - 7.0, cx + 7.0, cy + 7.0), 7.0, ink, 1.6);
    ui.g.fill_round(&ui.b, rect(cx - 0.8, cy - 4.6, cx + 0.8, cy + 0.6), 0.8, ink);
    ui.g.fill_round(&ui.b, rect(cx - 0.8, cy - 0.8, cx + 3.8, cy + 0.8), 0.8, ink);
    if count > 0 {
        ui.g.circle(&ui.b, r.right - 4.0, r.top + 4.0, 3.6, t.pink);
        ui.g.stroke_round(&ui.b, rect(r.right - 7.6, r.top + 0.4, r.right - 0.4, r.top + 7.6), 3.6, t.surface, 1.0);
    }
}

fn pin_button(ui: &mut Ui, r: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F, pinned: bool) {
    let t = crate::ui::theme();
    let hot = ui.hot(&r);
    let pk = ui.ease("menu:pin", if pinned { 1.0 } else { 0.0 });
    let hk = ui.ease("menu:pin-hot", if hot { 1.0 } else { 0.0 });
    let rad = 9.0;
    // tile: soft white normally, periwinkle-to-sky when pinned
    ui.g.fill_round(&ui.b, r, rad, with_alpha(t.surface, 0.55 + 0.35 * hk));
    if pk > 0.01 {
        let mut a = t.peri;
        let mut b = t.sky;
        a.a *= pk;
        b.a *= pk;
        ui.g.gradient_round(r, rad, &[a, b]);
    }
    ui.g.stroke_round(&ui.b, r, rad, with_alpha(t.mauve, 0.55 + 0.45 * pk.max(hk)), 1.2);

    // the pin, drawn upright around its centre, then turned 40° when unpinned
    let (cx, cy) = ((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0 + 0.5);
    let ink = mix(with_alpha(t.ink, 0.72), t.ink, pk.max(hk));
    let s = ui.g.scale;
    let base = Matrix3x2::scale(s, s);
    let angle = 40.0 * (1.0 - pk);
    ui.g.set_transform(&(Matrix3x2::rotation_around(angle, Vector2 { x: cx, y: cy }) * base));
    // head
    ui.g.fill_round(&ui.b, rect(cx - 4.6, cy - 8.0, cx + 4.6, cy - 5.6), 1.2, ink);
    // body
    ui.g.fill_round(&ui.b, rect(cx - 2.9, cy - 6.4, cx + 2.9, cy + 0.6), 1.4, ink);
    // collar
    ui.g.fill_round(&ui.b, rect(cx - 6.2, cy + 0.2, cx + 6.2, cy + 2.6), 1.2, ink);
    // needle
    ui.g.line(&ui.b, cx, cy + 2.4, cx, cy + 8.2, ink, 1.6);
    ui.g.set_transform(&base);
    // a small shine on the head when pinned
    if pk > 0.5 {
        ui.g.circle(&ui.b, cx - 1.6, cy - 3.6, 0.9, with_alpha(t.surface, (pk - 0.5) * 1.4));
    }
}

/// A skin shown as a tile with a tiny card drawn in that skin's own layout,
/// colours and accent.
pub fn skin_tile(ui: &mut Ui, sk: &crate::skins::Skin, r: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F, selected: bool) {
    let t = crate::ui::theme();
    let key = format!("menu:skin:{}", sk.name);
    let hk = ui.ease(&key, if ui.hot(&r) { 1.0 } else { 0.0 });
    let lift = hk * 1.5;
    let r = rect(r.left, r.top - lift, r.right, r.bottom - lift);
    let look = &sk.look;

    // tile
    ui.g.fill_round(&ui.b, r, 11.0, mix(t.surface, t.lav, 0.35 + 0.4 * hk));
    if selected {
        ui.g.stroke_round(&ui.b, rect(r.left - 2.5, r.top - 2.5, r.right + 2.5, r.bottom + 2.5), 13.0, t.ink, 1.6);
    }
    ui.g.stroke_round(&ui.b, r, 11.0, if selected { with_alpha(t.mauve, 1.0) } else { t.line }, 1.0);

    // the little card
    let layout = look.layout.as_str();
    let ch = 22.0;
    let c = rect(r.left + 6.0, (r.top + r.bottom - ch) / 2.0 - if layout == "bubble" { 1.5 } else { 0.0 }, r.right - 6.0, (r.top + r.bottom + ch) / 2.0 - if layout == "bubble" { 1.5 } else { 0.0 });
    let cr = match layout {
        "pill" => ch / 2.0,
        "minimal" => 3.0,
        _ => (look.corner_radius * 0.35).clamp(3.0, 7.0),
    };
    let mut bg = color(&look.background);
    bg.a = bg.a.max(0.92);
    let border = color(&look.border);
    let acc = look.accents.first().map(|a| color(a)).unwrap_or(t.peri);
    let acc2 = look.accents.get(1).map(|a| color(a)).unwrap_or(t.pink);
    if layout == "bubble" {
        let tx = c.left + 7.0;
        ui.g.triangle(&ui.b, [(tx, c.bottom - 1.0), (tx + 6.0, c.bottom - 1.0), (tx - 1.0, c.bottom + 4.5)], bg, Some((border, 1.0)));
    }
    ui.g.fill_round(&ui.b, c, cr, bg);
    ui.g.stroke_round(&ui.b, c, cr, border, 1.0);
    if layout == "bubble" {
        // hide the tail's seam
        let tx = c.left + 7.0;
        ui.g.line(&ui.b, tx + 0.6, c.bottom - 1.0, tx + 5.4, c.bottom - 1.0, bg, 1.6);
    }
    let text = color(&look.text);
    let muted = color(&look.muted);
    let mut x = c.left + if layout == "pill" { 6.0 } else { 5.0 };
    if layout == "minimal" {
        ui.g.fill_round(&ui.b, rect(c.left + 2.0, c.top + 3.0, c.left + 4.5, c.bottom - 3.0), 1.2, acc);
        x = c.left + 8.0;
    } else {
        ui.g.circle(&ui.b, x + 4.5, (c.top + c.bottom) / 2.0, 4.5, acc);
        x += 12.0;
    }
    let w = (c.right - 5.0 - x).max(6.0);
    let my = (c.top + c.bottom) / 2.0;
    ui.g.fill_round(&ui.b, rect(x, my - 4.5, x + w * 0.62, my - 1.5), 1.5, text);
    ui.g.fill_round(&ui.b, rect(x, my + 1.2, x + w * 0.92, my + 3.6), 1.2, with_alpha(muted, 0.85));
    // a hint of the second accent, like the time bar
    ui.g.fill_round(&ui.b, rect(c.left + cr.min(6.0) + 2.0, c.bottom - 2.6, c.left + (c.right - c.left) * 0.55, c.bottom - 1.4), 0.6, with_alpha(acc2, 0.9));
    let _ = UI_FONT;
}

impl App {
    pub fn open_menu(&mut self) {
        let s = self.gfx.scale;
        self.skins = crate::skins::all();
        self.menu_rows = skin_rows(self.skins.len());
        let (w, h) = (((W + M * 2.0) * s).ceil() as i32, ((height(self.menu_rows) + M * 2.0) * s).ceil() as i32);
        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
        }
        let wa = crate::work_area_at_cursor();
        let mut x = pt.x - w + (M * s) as i32 + (24.0 * s) as i32;
        let mut y = pt.y - h + (M * s) as i32 - (8.0 * s) as i32;
        x = x.clamp(wa.left, (wa.right - w).max(wa.left));
        y = y.clamp(wa.top, (wa.bottom - h).max(wa.top));
        let Some(panel) = Panel::new(WS_EX_TOOLWINDOW | WS_EX_TOPMOST, w!("Hush"), x, y, w, h) else { return };
        let hwnd = panel.hwnd;
        self.menu = Some(PanelState::new(panel));
        self.draw_menu();
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        crate::force_foreground(hwnd);
        self.menu_opened(hwnd);
        self.ensure_timer();
    }

    pub fn draw_menu(&mut self) {
        let Some(mut ps) = self.menu.take() else { return };
        let mut anims = std::mem::take(&mut self.anims);
        let open = (ps.opened.elapsed().as_secs_f32() / 0.2).min(1.0);
        let e = 1.0 - (1.0 - open).powi(3);
        let mut busy = open < 1.0;
        if let Ok(b) = self.gfx.begin(ps.panel.dc(), ps.panel.w, ps.panel.h) {
            let mut ui = Ui::new(&self.gfx, b, ps.mouse, &mut anims);
            build(self, &mut ui);
            busy |= ui.animating;
            ps.hits = std::mem::take(&mut ui.hits);
            if let Err(e) = self.gfx.end() {
                crate::log_every_minute("draw-menu", &format!("menu draw failed: {e}"));
            }
        }
        let dy = ((1.0 - e) * 12.0 * self.gfx.scale) as i32;
        ps.panel.present(ps.panel.x, ps.panel.y + dy, e);
        ps.animating = busy;
        self.anims = anims;
        self.menu = Some(ps);
    }
}
