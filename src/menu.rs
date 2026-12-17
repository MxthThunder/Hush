//! The tray menu: a small custom-drawn panel with quick controls.

use windows::core::w;
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::render::{color, mix, rect, with_alpha, Align};
use crate::ui::{Act, Flag, Num, Panel, Ui, UI_FONT};
use crate::{flag_get, num_frac, num_label, App, PanelState};

/// shadow margin around the panel (logical px)
pub const M: f32 = 16.0;
pub const W: f32 = 304.0;
pub const H: f32 = 508.0;

pub fn build(app: &App, ui: &mut Ui) {
    let (ox, oy) = (M, M);
    let t = crate::ui::theme();
    ui.shadowed_panel(rect(ox, oy, ox + W, oy + H), 20.0);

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
        "Do not disturb is on".to_string()
    } else if app.shown_today == 1 {
        "1 popup so far".to_string()
    } else {
        format!("{} popups so far", app.shown_today)
    };
    ui.text(&sub, ox + 70.0, oy + 42.0, 110.0, 18.0, 11.0, 500, t.muted, Align::Left);
    // pin: keeps the menu open as a little floating panel
    let pin = rect(ox + W - 128.0, oy + 30.0, ox + W - 76.0, oy + 52.0);
    let phot = ui.hot(&pin);
    let pk = ui.ease("menu:pin", if app.menu_pinned { 1.0 } else { 0.0 });
    ui.boxr(pin, 8.0, mix(if phot { t.surface } else { with_alpha(t.surface, 0.6) }, t.peri, pk), Some(with_alpha(t.mauve, 0.5 + pk * 0.5)));
    ui.text(if app.menu_pinned { "Pinned" } else { "Pin" }, pin.left, pin.top, pin.right - pin.left, 22.0, 10.5, 650, t.ink, Align::Center);
    ui.hit(pin, Act::Pin);
    let sw = rect(ox + W - 66.0, oy + 30.0, ox + W - 26.0, oy + 52.0);
    ui.switch("menu:on", sw.left, sw.top, !app.paused);
    ui.hit(rect(sw.left - 6.0, sw.top - 6.0, sw.right + 6.0, sw.bottom + 6.0), Act::Toggle(Flag::Enabled));

    // skins
    let mut y = oy + 88.0;
    ui.section("Skin", ox + 18.0, y, 100.0);
    let mut label = app.cfg.skin.clone();
    let n = app.skins.len().min(8);
    let gap = (W - 36.0) / 8.0;
    let mut hovered = None;
    for (i, sk) in app.skins.iter().take(n).enumerate() {
        let cx = ox + 18.0 + gap / 2.0 + i as f32 * gap;
        let cy = y + 36.0;
        let r = rect(cx - 15.0, cy - 15.0, cx + 15.0, cy + 15.0);
        if ui.hot(&r) {
            hovered = Some(sk.name.clone());
        }
        skin_dot(ui, sk, cx, cy, 13.0, sk.name == app.cfg.skin);
        ui.hit(r, Act::Skin(i));
    }
    if let Some(h) = hovered {
        label = h;
    }
    ui.text(&label, ox + W - 160.0, y, 142.0, 16.0, 11.0, 600, t.ink, Align::Right);

    // corner + time
    y += 66.0;
    ui.section("Position & time", ox + 18.0, y, 200.0);
    ui.position_picker(&app.cfg.behavior.position, ox + 18.0, y + 22.0, 96.0, 62.0);
    ui.slider(Num::Duration, "Stay", &num_label(&app.cfg, Num::Duration), num_frac(&app.cfg, Num::Duration), ox + 128.0, y + 26.0, W - 146.0);
    let note = format!("{} · {}", crate::config::pos_label(&app.cfg.behavior.position), cap(&app.cfg.effects.animation));
    ui.text(&note, ox + 128.0, y + 68.0, W - 146.0, 16.0, 10.5, 500, t.muted, Align::Left);

    // toggles
    y += 98.0;
    let rows = [
        ("Hide Windows banners", Flag::HideBanners),
        ("Real app icons", Flag::Icons),
        ("Start with Windows", Flag::Startup),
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
    let hint = if app.menu_pinned { "Pinned · drag the top to move · Esc or tray icon to close" } else { "Drag the top to move · double-click the tray icon for Customise" };
    ui.text(hint, ox, oy + H - 26.0, W, 16.0, 10.0, 400, with_alpha(t.muted, 0.8), Align::Center);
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

/// A skin shown as a little round swatch.
pub fn skin_dot(ui: &Ui, sk: &crate::skins::Skin, cx: f32, cy: f32, r: f32, selected: bool) {
    let hot = ui.hot(&rect(cx - r - 2.0, cy - r - 2.0, cx + r + 2.0, cy + r + 2.0));
    let rr = if hot { r + 1.5 } else { r };
    if selected {
        ui.g.ring(&ui.b, cx, cy, rr + 3.5, ui.t.ink, 1.6);
    }
    let mut bg = color(&sk.look.background);
    bg.a = bg.a.max(0.9);
    ui.g.circle(&ui.b, cx, cy, rr, bg);
    ui.g.ring(&ui.b, cx, cy, rr, color(&sk.look.border), 1.5);
    let acc = sk.look.accents.first().map(|a| color(a)).unwrap_or(ui.t.peri);
    let acc2 = sk.look.accents.get(1).map(|a| color(a)).unwrap_or(ui.t.pink);
    ui.g.circle(&ui.b, cx - rr * 0.28, cy + rr * 0.05, rr * 0.34, acc);
    ui.g.fill_round(&ui.b, rect(cx + rr * 0.05, cy - rr * 0.12, cx + rr * 0.6, cy + rr * 0.06), rr * 0.08, color(&sk.look.text));
    ui.g.fill_round(&ui.b, rect(cx + rr * 0.05, cy + rr * 0.16, cx + rr * 0.45, cy + rr * 0.3), rr * 0.07, acc2);
    let _ = UI_FONT;
}

impl App {
    pub fn open_menu(&mut self) {
        let s = self.gfx.scale;
        let (w, h) = (((W + M * 2.0) * s).ceil() as i32, ((H + M * 2.0) * s).ceil() as i32);
        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
        }
        let wa = crate::work_area();
        let mut x = pt.x - w + (M * s) as i32 + (24.0 * s) as i32;
        let mut y = pt.y - h + (M * s) as i32 - (8.0 * s) as i32;
        x = x.clamp(wa.left, (wa.right - w).max(wa.left));
        y = y.clamp(wa.top, (wa.bottom - h).max(wa.top));
        let Some(panel) = Panel::new(WS_EX_TOOLWINDOW | WS_EX_TOPMOST, w!("Hush"), x, y, w, h) else { return };
        let hwnd = panel.hwnd;
        self.skins = crate::skins::all();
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
            let _ = self.gfx.end();
        }
        let dy = ((1.0 - e) * 12.0 * self.gfx.scale) as i32;
        ps.panel.present(ps.panel.x, ps.panel.y + dy, e);
        ps.animating = busy;
        self.anims = anims;
        self.menu = Some(ps);
    }
}
