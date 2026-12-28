//! The settings window ("Customise"): tabs on the left, controls in the
//! middle and a live preview on the right.

use std::time::Instant;

use windows::core::w;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_numerics::Matrix3x2;

use crate::config::{parse_color, rgb_of, Config};
use crate::menu::{cap, logo};
use crate::render::{accent_for, color, luma, mix, rect, rgba, with_alpha, Align, DrawState, SHADOW};
use crate::ui::{Act, Flag, Num, Panel, Ui};
use crate::{anim, anim_secs, flag_get, num_frac, num_label, sample_notif, skins, App, PanelState, SettingsState};

pub const M: f32 = 18.0;
pub const W: f32 = 840.0;
pub const H: f32 = 570.0;

const TABS: [(&str, &str); 9] = [
    ("Skins", "Pick a ready-made look or save your own"),
    ("Look", "Shape, size and type of the cards"),
    ("Colours", "Every colour, plus the accent palette"),
    ("Motion", "How cards arrive, how long they stay, sound"),
    ("Apps", "Colours, timing and mute for each app"),
    ("Behaviour", "Where cards appear and what clicks do"),
    ("Island", "Calls and music at the top of the screen"),
    ("History", "Recent notifications, newest first"),
    ("About", "Version, files and links"),
];

fn tab_colour(i: usize) -> &'static str {
    ["#f7b9d3", "#d1c3eb", "#bfe3f8", "#dab9d6", "#fdd0df", "#c9e7f5", "#f3dff2", "#bfe3f8", "#e5d4f2"][i % 9]
}

struct Frame {
    hover_app: Option<String>,
    content_h: f32,
    view_h: f32,
}

fn build(app: &App, st: &SettingsState, ui: &mut Ui) -> Frame {
    let t = crate::ui::theme();
    let (ox, oy) = (M, M);
    ui.shadowed_panel(rect(ox, oy, ox + W, oy + H), 22.0);

    // header (drag to move)
    ui.hit(rect(ox, oy, ox + W, oy + 58.0), Act::DragWindow);
    logo(ui, ox + 18.0, oy + 14.0, 32.0);
    ui.text("Hush", ox + 60.0, oy + 12.0, 60.0, 36.0, 18.0, 700, t.ink, Align::Left);
    ui.text("Customise", ox + 112.0, oy + 15.0, 120.0, 32.0, 12.5, 500, t.muted, Align::Left);
    let chip = rect(ox + 196.0, oy + 21.0, ox + 196.0 + 110.0, oy + 41.0);
    ui.boxr(chip, 10.0, with_alpha(t.lav, 0.8), Some(t.line));
    ui.text(&format!("Skin: {}", app.cfg.skin), chip.left, chip.top, chip.right - chip.left, 20.0, 10.5, 600, t.muted, Align::Center);
    ui.button("—", Act::Minimize, ox + W - 92.0, oy + 13.0, 34.0, 32.0, 0);
    ui.button("✕", Act::Close, ox + W - 50.0, oy + 13.0, 34.0, 32.0, 2);

    // sidebar
    let mut y = oy + 66.0;
    for (i, (name, _)) in TABS.iter().enumerate() {
        let r = rect(ox + 14.0, y, ox + 190.0, y + 42.0);
        let sel = st.tab as usize == i;
        let hot = ui.hot(&r);
        let k = ui.ease(&format!("tab:{i}"), if sel { 1.0 } else if hot { 0.45 } else { 0.0 });
        if k > 0.01 {
            ui.g.gradient_round(r, 12.0, &[with_alpha(t.blush, k), with_alpha(t.lav, k)]);
            ui.g.stroke_round(&ui.b, r, 12.0, with_alpha(t.mauve, k), 1.0);
        }
        let ic = rect(r.left + 12.0, r.top + 13.0, r.left + 28.0, r.top + 29.0);
        ui.boxr(ic, 5.0, color(tab_colour(i)), Some(with_alpha(t.ink, 0.15)));
        ui.text(name, r.left + 40.0, r.top, 140.0, 42.0, 13.0, if sel { 650 } else { 500 }, if sel { t.ink } else { mix(t.muted, t.ink, k) }, Align::Left);
        ui.hit(r, Act::Tab(i as u8));
        y += 47.0;
    }
    ui.button("Send a test popup", Act::Test, ox + 14.0, oy + H - 60.0, 176.0, 42.0, 1);

    // content
    let cx = ox + 208.0;
    let cw = 340.0;
    let (title, desc) = TABS[st.tab as usize % 9];
    ui.text(title, cx, oy + 62.0, cw, 28.0, 20.0, 700, t.ink, Align::Left);
    ui.text(desc, cx, oy + 90.0, cw, 18.0, 11.5, 400, t.muted, Align::Left);
    let view = rect(cx - 8.0, oy + 116.0, cx + cw + 8.0, oy + H - 14.0);
    let view_h = view.bottom - view.top;
    let scroll = st.scroll[st.tab as usize % 9].min((st.content_h - view_h).max(0.0));
    let scroll = ui.ease("scroll", scroll);
    ui.begin_clip(view);
    let top = view.top + 6.0 - scroll;
    let mut hover_app = None;
    let end = match st.tab {
        0 => tab_skins(app, ui, cx, top, cw),
        1 => tab_look(app, ui, cx, top, cw),
        2 => tab_colours(app, ui, cx, top, cw),
        3 => tab_motion(app, ui, cx, top, cw),
        4 => tab_apps(app, ui, cx, top, cw, &mut hover_app),
        5 => tab_behaviour(app, ui, cx, top, cw),
        6 => tab_island(app, ui, cx, top, cw),
        7 => tab_history(app, ui, cx, top, cw),
        _ => tab_about(app, ui, cx, top, cw),
    };
    ui.end_clip();
    let content_h = end - top + 10.0;
    // soft fade at the bottom edge + scrollbar when the content is taller than the view
    if content_h > view_h + 1.0 {
        let frac = view_h / content_h;
        let bar_h = (view_h * frac).max(30.0);
        let pos = scroll / (content_h - view_h);
        let by = view.top + (view_h - bar_h) * pos;
        ui.boxr(rect(view.right + 2.0, by, view.right + 6.0, by + bar_h), 2.0, with_alpha(t.mauve, 0.7), None);
    }

    // preview
    preview(app, st, ui, ox + 572.0, oy + 66.0, W - 572.0 - 16.0, H - 66.0 - 16.0, hover_app.as_deref().or(st.preview_app.as_deref()));
    Frame { hover_app, content_h, view_h }
}

// ---------------------------------------------------------------- preview

fn preview(app: &App, st: &SettingsState, ui: &mut Ui, x: f32, y: f32, w: f32, h: f32, preview_app: Option<&str>) {
    let t = crate::ui::theme();
    let r = rect(x, y, x + w, y + h);
    ui.g.gradient_round(r, 18.0, &[mix(t.lav, t.surface, 0.2), mix(t.sky, t.surface, 0.35), mix(t.blush, t.surface, 0.3)]);
    ui.g.stroke_round(&ui.b, r, 18.0, t.line, 1.0);
    ui.section("Live preview", x + 16.0, y + 12.0, w - 32.0);
    ui.text("click to replay", x + 16.0, y + 12.0, w - 32.0, 16.0, 10.0, 500, with_alpha(t.muted, 0.8), Align::Right);
    // pretend desktop: a few faint windows + taskbar
    ui.boxr(rect(x + 18.0, y + 70.0, x + w * 0.62, y + 190.0), 10.0, with_alpha(t.surface, 0.45), None);
    ui.boxr(rect(x + w * 0.42, y + 150.0, x + w - 18.0, y + 290.0), 10.0, with_alpha(t.surface, 0.35), None);
    ui.boxr(rect(x + 10.0, y + h - 34.0, x + w - 10.0, y + h - 10.0), 9.0, with_alpha(t.surface, 0.8), Some(t.line));
    for i in 0..5 {
        let bx = x + w / 2.0 - 52.0 + i as f32 * 22.0;
        ui.boxr(rect(bx, y + h - 28.0, bx + 14.0, y + h - 16.0), 3.5, color(tab_colour(i)), None);
    }
    ui.hit(r, Act::Replay);

    // the card, scaled to fit
    let cfg = &app.cfg;
    let notif = sample_notif(preview_app);
    let s = ui.g.scale;
    let cw_px = ui.g.card_width(cfg) + ui.g.px(SHADOW) * 2.0;
    let ch_px = ui.g.card_height(cfg, &notif) + ui.g.px(SHADOW) * 2.0;
    let f = ((w - 16.0) / (cw_px / s)).min(1.0);
    let (cw_l, ch_l) = (cw_px / s * f, ch_px / s * f);
    let (col, row) = cfg.behavior.grid();
    let m = (cfg.behavior.margin * f).min(20.0);
    let px0 = match col {
        0 => x + 8.0 + m * 0.5,
        2 => x + w - 8.0 - m * 0.5 - cw_l,
        _ => x + (w - cw_l) / 2.0,
    };
    let py0 = match row {
        0 => y + 34.0 + m * 0.5,
        2 => y + h - 40.0 - m * 0.5 - ch_l,
        _ => y + (h - ch_l) / 2.0,
    };

    // animation timeline: in, hold, out, pause, in again and stay
    let kind = cfg.effects.animation.as_str();
    let tin = anim_secs(kind, cfg.effects.speed, false);
    let tout = anim_secs(kind, cfg.effects.speed, true);
    let el = st.preview_start.elapsed().as_secs_f32();
    let (alpha, dx, dy, zoom, prog) = if el < tin {
        let (a, dx, dy, z) = anim(kind, el / tin, false);
        (a, dx, dy, z, 1.0)
    } else if el < tin + 1.4 {
        (1.0, 0.0, 0.0, 1.0, 1.0 - (el - tin) / 1.4)
    } else if el < tin + 1.4 + tout {
        let (a, dx, dy, z) = anim(kind, (el - tin - 1.4) / tout, true);
        (a, dx, dy, z, 0.0)
    } else if el < tin * 2.0 + 1.4 + tout + 0.35 {
        let t2 = el - (tin + 1.4 + tout + 0.35);
        if t2 < 0.0 {
            (0.0, 0.0, 0.0, 1.0, 1.0)
        } else {
            let (a, dx, dy, z) = anim(kind, t2 / tin, false);
            (a, dx, dy, z, 1.0)
        }
    } else {
        (1.0, 0.0, 0.0, 1.0, 0.72)
    };
    if el < tin * 2.0 + 1.4 + tout + 0.35 {
        ui.animating = true;
    }
    let card_area = rect(px0, py0, px0 + cw_l, py0 + ch_l);
    let hover = ui.hot(&card_area);
    ui.g.push_clip(rect(x + 1.0, y + 1.0, x + w - 1.0, y + h - 1.0));
    ui.g.fade.set(alpha);
    let base = Matrix3x2::scale(f / s, f / s) * Matrix3x2::translation(px0, py0) * ui.base;
    let ds = DrawState { notif: &notif, time: "now", hover, close_hover: false, progress: prog, zoom, button_hover: -1, draft: None, caret: false, status: None, otp: None };
    let (ax, ay) = crate::config::anim_offset(&cfg.behavior, &cfg.effects.from, dx, dy);
    ui.g.draw_card(&ui.b, cfg, &ds, ax * s, ay * s, &base);
    ui.g.fade.set(1.0);
    ui.g.set_transform(&ui.base);
    ui.g.pop_clip();
    let _ = st;
}

// ---------------------------------------------------------------- tabs

fn tab_skins(app: &App, ui: &mut Ui, x: f32, mut y: f32, w: f32) -> f32 {
    let bw = (w - 10.0) / 2.0;
    ui.button("Save current look", Act::SaveSkin, x, y, bw, 36.0, 1);
    ui.button("Open skins folder", Act::OpenSkins, x + bw + 10.0, y, bw, 36.0, 0);
    y += 46.0;
    let nfav = app.cfg.favorite_skins.iter().filter(|f| app.skins.iter().any(|s| &s.name == *f)).count();
    let hint = format!("\u{2605} Star up to {} favourites for the tray menu · {nfav} of {} starred", crate::config::MAX_FAVORITES, crate::config::MAX_FAVORITES);
    ui.text(&hint, x, y, w, 18.0, 11.0, 600, ui.t.muted, Align::Left);
    y += 26.0;
    let tw = (w - 12.0) / 2.0;
    let th = 104.0;
    let s = ui.g.scale;
    for (i, sk) in app.skins.iter().enumerate() {
        let col = i % 2;
        let tx = x + col as f32 * (tw + 12.0);
        let ty = y + (i / 2) as f32 * (th + 12.0);
        let r = rect(tx, ty, tx + tw, ty + th);
        let sel = sk.name == app.cfg.skin;
        let hot = ui.hot(&r);
        let k = ui.ease(&format!("skin:{i}"), if hot { 1.0 } else { 0.0 });
        let dark = luma(color(&sk.look.background)) < 0.4;
        let stage = if dark { mix(color("#3a3346"), color("#2c2636"), k) } else { mix(color("#f6eff9"), t_lav(), k) };
        ui.boxr(r, 14.0, stage, Some(if sel { ui.t.ink } else { ui.t.line }));
        if sel {
            ui.g.stroke_round(&ui.b, r, 14.0, ui.t.ink, 2.0);
        }
        // mini card
        let mut cfg: Config = app.cfg.clone();
        cfg.appearance = sk.look.clone();
        let notif = sample_notif(Some(&sk.name));
        let cw_px = ui.g.card_width(&cfg) + ui.g.px(SHADOW) * 2.0;
        let ch_px = ui.g.card_height(&cfg, &notif) + ui.g.px(SHADOW) * 2.0;
        let f = ((tw - 8.0) / (cw_px / s)).min(0.48);
        let (cw_l, ch_l) = (cw_px / s * f, ch_px / s * f);
        let cx0 = tx + (tw - cw_l) / 2.0;
        let cy0 = ty + 8.0 + (66.0 - ch_l).max(0.0) / 2.0;
        let base = Matrix3x2::scale(f / s, f / s) * Matrix3x2::translation(cx0, cy0) * ui.base;
        let ds = DrawState { notif: &notif, time: "now", hover: false, close_hover: false, progress: 0.6, zoom: 1.0 + 0.03 * k, button_hover: -1, draft: None, caret: false, status: None, otp: None };
        ui.g.draw_card(&ui.b, &cfg, &ds, 0.0, 0.0, &base);
        ui.g.set_transform(&ui.base);
        let ink = if dark { rgba(0.95, 0.93, 0.97, 1.0) } else { ui.t.ink };
        ui.text(&sk.name, tx + 12.0, ty + th - 28.0, tw - 24.0, 22.0, 12.0, 650, ink, Align::Left);
        let tag = if sk.builtin { cap(&sk.look.layout) } else { "yours".into() };
        ui.text(&tag, tx + 12.0, ty + th - 28.0, tw - 24.0, 22.0, 10.5, 500, with_alpha(ink, 0.6), Align::Right);
        ui.hit(r, Act::Skin(i));
        // star: always shown on favourites, on hover for the rest
        let fav = app.cfg.favorite_skins.iter().any(|f| f == &sk.name);
        let star = rect(tx + 6.0, ty + 6.0, tx + 32.0, ty + 30.0);
        let sh = ui.hot(&star);
        let sk_ease = ui.ease(&format!("star:{i}"), if fav || hot { 1.0 } else { 0.0 });
        if sk_ease > 0.01 {
            let fill = if fav { mix(color("#f7b9d3"), color("#dab9d6"), if sh { 0.5 } else { 0.0 }) } else { mix(ui.t.surface, color("#f3dff2"), if sh { 1.0 } else { 0.3 }) };
            ui.boxr(star, 12.0, with_alpha(fill, sk_ease), Some(with_alpha(ui.t.mauve, 0.8 * sk_ease)));
            let glyph = if fav { "\u{2605}" } else { "\u{2606}" };
            ui.text(glyph, star.left, star.top, 26.0, 24.0, 13.0, 700, with_alpha(ui.t.ink, sk_ease), Align::Center);
            ui.hit(star, Act::FavSkin(i));
        }
        if !sk.builtin && hot {
            ui.button("✕", Act::DeleteSkin(i), tx + tw - 30.0, ty + 6.0, 24.0, 22.0, 2);
        }
    }
    let rows = app.skins.len().div_ceil(2) as f32;
    y += rows * (th + 12.0);
    ui.wrap_text(
        "Your own skins are .toml files in the skins folder. Save a look, then share the file. Anyone can drop it into their skins folder.",
        x,
        y,
        w,
        40.0,
        10.5,
        ui.t.muted,
    );
    y + 44.0
}

fn t_lav() -> windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
    color("#f3dff2")
}

fn tab_look(app: &App, ui: &mut Ui, x: f32, mut y: f32, w: f32) -> f32 {
    let a = &app.cfg.appearance;
    ui.section("Layout", x, y, w);
    let layouts = ["card", "pill", "minimal", "bubble"];
    let sel = layouts.iter().position(|l| *l == a.layout).unwrap_or(0);
    ui.segmented("layout", &["Card", "Pill", "Minimal", "Bubble"], sel, x, y + 20.0, w, |i| Act::Layout(i as u8));
    y += 66.0;

    ui.section("Font", x, y, w);
    let r = rect(x, y + 20.0, x + w, y + 56.0);
    ui.boxr(r, 10.0, ui.t.surface, Some(ui.t.line));
    let f = ui.g.fmt(&a.font, 13.0, 500, false, Align::Center, true);
    ui.g.text(&ui.b, &a.font, &f, rect(x + 40.0, r.top, x + w - 40.0, r.bottom), ui.t.ink);
    ui.button("‹", Act::Font(-1), x + 4.0, r.top + 4.0, 30.0, 28.0, 0);
    ui.button("›", Act::Font(1), x + w - 34.0, r.top + 4.0, 30.0, 28.0, 0);
    y += 70.0;

    for (n, label) in [
        (Num::Width, "Width"),
        (Num::Radius, if a.layout == "pill" { "Corners (pill is always round)" } else { "Corners" }),
        (Num::TitleSize, "Title size"),
        (Num::BodySize, "Text size"),
        (Num::BodyLines, "Message lines"),
    ] {
        ui.slider(n, label, &num_label(&app.cfg, n), num_frac(&app.cfg, n), x, y, w);
        y += 46.0;
    }
    y += 4.0;
    ui.section("Show", x, y, w);
    y += 20.0;
    let cw = (w - 8.0) / 2.0;
    let items = [
        ("App badge", Flag::Avatar),
        ("Real app icons", Flag::Icons),
        ("Time-left bar", Flag::Progress),
        ("Clock", Flag::Time),
        ("Shadow", Flag::Shadow),
        ("Sender photos", Flag::Photos),
    ];
    for (i, (label, fl)) in items.iter().enumerate() {
        let col = (i % 2) as f32;
        let row = (i / 2) as f32;
        ui.toggle_row(label, "", *fl, flag_get(app, *fl), x + col * (cw + 8.0), y + row * 46.0, cw, 40.0);
    }
    y += 3.0 * 46.0;
    // web photos: off unless turned on, and only matters with sender photos on
    ui.toggle_row(
        "Download sender photos",
        "For apps like WhatsApp that only link to the photo online",
        Flag::PhotosOnline,
        flag_get(app, Flag::PhotosOnline),
        x,
        y,
        w,
        48.0,
    );
    y + 54.0
}

fn tab_colours(app: &App, ui: &mut Ui, x: f32, mut y: f32, w: f32) -> f32 {
    let a = &app.cfg.appearance;
    let slots: [(&str, &String); 4] = [("Background", &a.background), ("Border", &a.border), ("Text", &a.text), ("Secondary text", &a.muted)];
    for (i, (name, cur)) in slots.iter().enumerate() {
        ui.section(name, x, y, w);
        let cur_rgb = rgb_of(cur);
        let list = skins::swatches(i as u8);
        let mut found = false;
        let step = 24.0;
        for (j, sw) in list.iter().enumerate() {
            let sel = rgb_of(sw) == cur_rgb;
            found |= sel;
            ui.swatch(color(sw), sel, Act::Color(i as u8, sw.to_string()), x + 11.0 + j as f32 * step, y + 32.0, 10.0);
        }
        if !found {
            // the current colour isn't in the list: show it at the end
            let mut c = color(cur);
            c.a = 1.0;
            ui.swatch(c, true, Act::None, x + 11.0 + list.len() as f32 * step, y + 32.0, 10.0);
        }
        y += 54.0;
        if i == 0 {
            ui.slider(Num::Opacity, "Background opacity", &num_label(&app.cfg, Num::Opacity), num_frac(&app.cfg, Num::Opacity), x, y, w);
            y += 50.0;
        }
    }
    ui.section("Accent palette", x, y, w);
    y += 22.0;
    let tw = (w - 8.0) / 2.0;
    for (i, (name, pal)) in skins::palettes().iter().enumerate() {
        let tx = x + (i % 2) as f32 * (tw + 8.0);
        let ty = y + (i / 2) as f32 * 46.0;
        let r = rect(tx, ty, tx + tw, ty + 40.0);
        let sel = *pal == a.accents;
        let hot = ui.hot(&r);
        ui.boxr(r, 10.0, if hot { mix(ui.t.surface, ui.t.lav, 0.6) } else { ui.t.surface }, Some(if sel { ui.t.ink } else { ui.t.line }));
        ui.text(name, tx + 12.0, ty, 70.0, 40.0, 12.0, 600, ui.t.ink, Align::Left);
        for (j, c) in pal.iter().enumerate() {
            ui.g.circle(&ui.b, tx + tw - 70.0 + j as f32 * 13.0, ty + 20.0, 6.0, color(c));
        }
        ui.hit(r, Act::Palette(i));
    }
    y + 3.0 * 46.0
}

fn tab_motion(app: &App, ui: &mut Ui, x: f32, mut y: f32, w: f32) -> f32 {
    let e = &app.cfg.effects;
    ui.section("Entrance", x, y, w);
    let anims = ["slide", "pop", "fade", "bounce", "drop"];
    let sel = anims.iter().position(|a| *a == e.animation).unwrap_or(0);
    ui.segmented("anim", &["Slide", "Pop", "Fade", "Bounce", "Drop"], sel, x, y + 20.0, w, |i| Act::Anim(i as u8));
    y += 66.0;
    ui.section("Come in from", x, y, w);
    let froms = ["auto", "top", "bottom", "left", "right"];
    let sel = froms.iter().position(|f| *f == e.from).unwrap_or(0);
    ui.segmented("from", &["Nearest edge", "Top", "Bottom", "Left", "Right"], sel, x, y + 20.0, w, |i| Act::From(i as u8));
    y += 66.0;
    for (n, label) in [(Num::Speed, "Animation speed"), (Num::Duration, "Stay on screen"), (Num::MaxVisible, "Cards at once")] {
        ui.slider(n, label, &num_label(&app.cfg, n), num_frac(&app.cfg, n), x, y, w);
        y += 48.0;
    }
    y += 4.0;
    ui.section("Sound", x, y, w);
    let sounds = crate::SOUNDS;
    let sel = sounds.iter().position(|s| *s == e.sound).unwrap_or(0);
    ui.segmented("sound", &["Off", "Soft", "Chime", "Mail", "Pop", "File…"], sel, x, y + 20.0, w, |i| Act::Sound(i as u8));
    y += 60.0;
    if e.sound == "custom" && !e.sound_file.is_empty() {
        let name = std::path::Path::new(&e.sound_file).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        ui.text(&format!("Playing: {name}"), x, y, w, 18.0, 11.0, 600, ui.t.ink, Align::Left);
        y += 22.0;
    }
    ui.wrap_text(
        "Windows plays its own notification sound too. If you pick a sound here, you may want to turn off sounds for apps in Windows notification settings.",
        x,
        y,
        w,
        48.0,
        10.5,
        ui.t.muted,
    );
    y += 54.0;
    ui.button("Windows notification settings", Act::OpenWinSettings, x, y, w, 36.0, 0);
    y + 40.0
}

fn tab_apps(app: &App, ui: &mut Ui, x: f32, mut y: f32, w: f32, hover_app: &mut Option<String>) -> f32 {
    let cfg = &app.cfg;
    let mut apps: Vec<String> = cfg.known_apps.clone();
    for r in &cfg.rules {
        if !apps.iter().any(|a| a.eq_ignore_ascii_case(&r.app)) {
            apps.push(r.app.clone());
        }
    }
    apps.sort_by_key(|a| a.to_lowercase());
    if apps.is_empty() {
        let r = rect(x, y, x + w, y + 120.0);
        ui.g.gradient_round(r, 14.0, &[ui.t.blush, ui.t.lav, ui.t.sky]);
        ui.text("No apps yet", x, y + 30.0, w, 24.0, 15.0, 700, ui.t.ink, Align::Center);
        ui.text("Apps show up here after they send a notification.", x, y + 58.0, w, 20.0, 11.5, 500, ui.t.muted, Align::Center);
        return y + 130.0;
    }
    ui.wrap_text("Dot: the app's colour. Chip: how long its cards stay. Switch: show or mute. To reply, hover a card and press Reply.", x, y, w, 34.0, 10.5, ui.t.muted);
    y += 40.0;
    for name in apps {
        let rule = cfg.rule(&name);
        let muted = rule.map(|r| r.mute).unwrap_or(false);
        let r = rect(x, y, x + w, y + 50.0);
        let hot = ui.hot(&r);
        if hot {
            *hover_app = Some(name.clone());
        }
        let k = ui.ease(&format!("app:{name}"), if hot { 1.0 } else { 0.0 });
        ui.boxr(r, 12.0, mix(ui.t.surface, ui.t.lav, k * 0.6), Some(ui.t.line));
        let acc = color(&accent_for(cfg, &name));
        ui.g.circle(&ui.b, x + 26.0, y + 25.0, 15.0, if muted { with_alpha(acc, 0.35) } else { acc });
        let letter: String = name.chars().find(|c| c.is_alphanumeric()).unwrap_or('•').to_uppercase().collect();
        ui.text(&letter, x + 11.0, y + 10.0, 30.0, 30.0, 13.0, 700, ui.t.ink, Align::Center);
        ui.text(&name, x + 50.0, y + 7.0, w - 200.0, 20.0, 12.5, 650, if muted { ui.t.muted } else { ui.t.ink }, Align::Left);
        let dur = rule.and_then(|r| r.duration_secs);
        let sub = if muted {
            "Muted".to_string()
        } else {
            match dur {
                None => "Default timing".into(),
                Some(d) if d <= 0.0 => "Stays until closed".into(),
                Some(d) => format!("Stays {d:.0} s"),
            }
        };
        ui.text(&sub, x + 50.0, y + 26.0, w - 200.0, 18.0, 10.5, 500, ui.t.muted, Align::Left);
        // accent dot
        let dx = x + w - 140.0;
        let has = rule.and_then(|r| r.accent.as_ref()).is_some();
        ui.swatch(acc, has, Act::RuleAccent(name.clone()), dx, y + 25.0, 9.0);
        // duration chip
        let chip = rect(x + w - 118.0, y + 13.0, x + w - 62.0, y + 37.0);
        let label = match dur {
            None => "Auto".to_string(),
            Some(d) if d <= 0.0 => "Sticky".into(),
            Some(d) => format!("{d:.0} s"),
        };
        let chot = ui.hot(&chip);
        ui.boxr(chip, 8.0, if chot { ui.t.blush } else { mix(ui.t.lav, ui.t.surface, 0.3) }, Some(ui.t.line));
        ui.text(&label, chip.left, chip.top, chip.right - chip.left, 24.0, 10.5, 650, ui.t.ink, Align::Center);
        ui.hit(chip, Act::RuleDuration(name.clone()));
        // show/mute switch
        ui.switch(&format!("mute:{name}"), x + w - 52.0, y + 14.0, !muted);
        ui.hit(rect(x + w - 56.0, y + 8.0, x + w - 6.0, y + 42.0), Act::RuleMute(name.clone()));
        y += 56.0;
    }
    y
}

fn tab_behaviour(app: &App, ui: &mut Ui, x: f32, mut y: f32, w: f32) -> f32 {
    ui.section("Where cards appear", x, y, w);
    ui.position_picker("set", &app.cfg.behavior, app.pos_drag, x, y + 22.0, 140.0, 92.0);
    ui.text(&crate::config::pos_label(&app.cfg.behavior.position), x, y + 116.0, 140.0, 16.0, 11.0, 600, ui.t.muted, Align::Center);
    let sx = x + 156.0;
    let sw = w - 156.0;
    ui.slider(Num::Margin, "Edge gap", &num_label(&app.cfg, Num::Margin), num_frac(&app.cfg, Num::Margin), sx, y + 20.0, sw);
    ui.slider(Num::Gap, "Between cards", &num_label(&app.cfg, Num::Gap), num_frac(&app.cfg, Num::Gap), sx, y + 68.0, sw);
    y += 146.0;
    ui.section("Clicking a card", x, y, w);
    y += 22.0;
    for (label, hint, f) in [
        ("Click opens the app", "Right-click always just closes the card", Flag::OpenOnClick),
        ("Clear from Notification Center", "When you close a card, remove it there too", Flag::RemoveOnDismiss),
    ] {
        ui.toggle_row(label, hint, f, flag_get(app, f), x, y, w, 48.0);
        y += 54.0;
    }
    y += 6.0;
    ui.section("Windows", x, y, w);
    y += 22.0;
    for (label, hint, f) in [
        ("Hide Windows' own banners", "Recommended, so only Hush's card shows", Flag::HideBanners),
        ("Start with Windows", "Run Hush when you sign in", Flag::Startup),
        ("Follow Do not disturb", "Stay quiet while Windows' Do not disturb or Focus is on", Flag::FollowDnd),
        ("Show popups", "Turn off to pause Hush for a while", Flag::Enabled),
    ] {
        ui.toggle_row(label, hint, f, flag_get(app, f), x, y, w, 48.0);
        y += 54.0;
    }
    y += 6.0;
    ui.section("Extras", x, y, w);
    y += 22.0;
    let sc = &app.cfg.shortcuts;
    let set: Vec<(&String, &str)> = [(&sc.dismiss_all, "close all"), (&sc.reply_latest, "reply"), (&sc.quiet, "pause"), (&sc.history, "history"), (&sc.island, "island")].into_iter().filter(|(k, _)| !k.trim().is_empty()).collect();
    // "Ctrl+Shift+Alt + X close all · R reply · Q pause" when they share the modifiers
    let split = |k: &str| k.rsplit_once('+').map(|(m, key)| (m.trim().to_string(), key.trim().to_string()));
    let parts: Vec<_> = set.iter().filter_map(|(k, _)| split(k)).collect();
    let keys = if parts.len() == set.len() && !parts.is_empty() && parts.iter().all(|p| p.0 == parts[0].0) {
        format!("{} + {}", parts[0].0, set.iter().zip(&parts).map(|((_, what), p)| format!("{} {what}", p.1)).collect::<Vec<_>>().join(" · "))
    } else {
        set.iter().map(|(k, what)| format!("{k} {what}")).collect::<Vec<_>>().join(" · ")
    };
    let mut rows = vec![
        ("Swipe cards", "Swipe right to close, left to reply (or Copy / Actions)".to_string(), Flag::Swipe),
        ("Place cards anywhere", "Drop the card anywhere in the position picker, not just the 9 spots".to_string(), Flag::FreePlace),
        ("Copy button for codes", "Cards with a one-time code (OTP) get a Copy button".to_string(), Flag::OtpCopy),
        ("Keyboard shortcuts", keys, Flag::Shortcuts),
    ];
    if !crate::packaged::is_packaged() {
        rows.push(("Check for updates", "Looks on GitHub once a day. Nothing is installed for you".to_string(), Flag::UpdateCheck));
    }
    for (label, hint, f) in rows {
        ui.toggle_row(label, &hint, f, flag_get(app, f), x, y, w, 48.0);
        y += 54.0;
    }
    y
}

fn tab_island(app: &App, ui: &mut Ui, x: f32, mut y: f32, w: f32) -> f32 {
    let c = &app.cfg.island;
    ui.toggle_row("Island", "Clicks pass through it until you rest the mouse on it", Flag::Island, c.enabled, x, y, w, 48.0);
    y += 56.0;
    ui.toggle_row("Calls", "WhatsApp, Teams, Phone Link\u{2026} ring here with Answer and Decline", Flag::IslandCalls, c.calls, x, y, w, 48.0);
    y += 58.0;
    let bw = (w - 10.0) / 2.0;
    ui.button("Sample song", Act::IslandSample, x, y, bw, 34.0, 1);
    ui.button("Sample call", Act::IslandSampleCall, x + bw + 10.0, y, bw, 34.0, 1);
    y += 44.0;
    let pos = ["top-left", "top-center", "top-right"].iter().position(|p| *p == c.position).unwrap_or(1);
    ui.segmented("island-pos", &["Top left", "Top centre", "Top right"], pos, x, y, w, |i| Act::IslandPos(i as u8));
    y += 48.0;
    ui.section("Music from", x, y, w);
    y += 22.0;
    for (label, hint, f, on) in [
        ("Spotify", "", Flag::IslandSpotify, c.spotify),
        ("Apple Music", "", Flag::IslandApple, c.apple_music),
        ("Media Player", "Windows' own music and video player", Flag::IslandPlayer, c.media_player),
        ("Browsers and other apps", "YouTube in a browser, VLC and anything else Windows can see", Flag::IslandOther, c.other_players),
    ] {
        ui.toggle_row(label, hint, f, on, x, y, w, 44.0);
        y += 50.0;
    }
    y += 4.0;
    ui.section("Look and manners", x, y, w);
    y += 22.0;
    for (label, hint, f, on) in [
        ("Album art", "", Flag::IslandArt, c.show_art),
        ("Black notch", "Off: the island uses your skin's colours", Flag::IslandDark, c.dark),
        ("Hide in full screen", "Games, videos and presentations", Flag::IslandFullscreen, c.hide_fullscreen),
    ] {
        ui.toggle_row(label, hint, f, on, x, y, w, 44.0);
        y += 50.0;
    }
    ui.slider(Num::IslandHide, "Tuck away after pausing", &num_label(&app.cfg, Num::IslandHide), num_frac(&app.cfg, Num::IslandHide), x, y + 4.0, w);
    y += 54.0;
    ui.wrap_text(
        "Music: rest the mouse on the island to open it, then play, pause, skip, or click the bar to jump. \u{2715} hides it until the next song. Calls: \u{2715} brings back Windows' own call banner. Hush only reads what Windows already shows; it never listens to audio or calls.",
        x,
        y,
        w,
        56.0,
        10.5,
        ui.t.muted,
    );
    y + 60.0
}

fn tab_history(app: &App, ui: &mut Ui, x: f32, mut y: f32, w: f32) -> f32 {
    let on = app.cfg.behavior.keep_history;
    ui.toggle_row("Keep history", "Only in memory: it's gone when Hush quits", Flag::KeepHistory, on, x, y, w, 48.0);
    y += 56.0;
    let n = app.history.len();
    let sc = &app.cfg.shortcuts;
    let line = if !on {
        "History is off.".to_string()
    } else if n == 0 {
        "Nothing yet. Notifications show up here as they arrive.".to_string()
    } else if sc.enabled && !sc.history.trim().is_empty() {
        format!("{n} notification{} · {} opens this", if n == 1 { "" } else { "s" }, sc.history)
    } else {
        format!("{n} notification{}", if n == 1 { "" } else { "s" })
    };
    ui.text(&line, x, y, w - 110.0, 30.0, 11.0, 600, ui.t.muted, Align::Left);
    if n > 0 {
        ui.button("Clear all", Act::HistoryClear, x + w - 100.0, y, 100.0, 30.0, 2);
    }
    y += 40.0;
    for (i, h) in app.history.iter().enumerate() {
        let rh = 72.0;
        let r = rect(x, y, x + w, y + rh);
        let hot = ui.hot(&r);
        let k = ui.ease(&format!("hist:{i}"), if hot { 1.0 } else { 0.0 });
        ui.boxr(r, 14.0, mix(ui.t.surface, ui.t.lav, 0.25 + 0.5 * k), Some(ui.t.line));
        // app picture
        let ic = rect(x + 12.0, y + 14.0, x + 44.0, y + 46.0);
        match &h.icon {
            Some(icon) => ui.g.picture(icon, ic, if icon.opaque { 9.0 } else { 0.0 }, 1.0),
            None => {
                ui.boxr(ic, 9.0, color("#f7b9d3"), None);
                let initial: String = h.app.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
                ui.text(&initial, ic.left, ic.top, 32.0, 32.0, 14.0, 700, ui.t.ink, Align::Center);
            }
        }
        let tx = x + 56.0;
        let tw = w - 56.0 - 12.0;
        let meta = if h.quiet { format!("{} · {} · while quiet", h.app, h.time) } else { format!("{} · {}", h.app, h.time) };
        ui.text(&meta, tx, y + 8.0, tw, 16.0, 10.0, 600, ui.t.muted, Align::Left);
        ui.text(&h.title, tx, y + 24.0, tw - if hot { 66.0 } else { 0.0 }, 18.0, 12.5, 650, ui.t.ink, Align::Left);
        if !h.body.is_empty() {
            let body: String = h.body.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("  ");
            ui.text(&body, tx, y + 44.0, tw, 18.0, 11.0, 500, ui.t.muted, Align::Left);
        }
        ui.hit(r, Act::HistoryOpen(i));
        if hot {
            ui.button("Copy", Act::HistoryCopy(i), x + w - 70.0, y + 22.0, 58.0, 26.0, 0);
        }
        y += rh + 8.0;
    }
    if n > 0 {
        ui.wrap_text("Click one to open its app. Copy puts its text on the clipboard.", x, y, w, 30.0, 10.5, ui.t.muted);
        y += 30.0;
    }
    y + 6.0
}

fn tab_about(app: &App, ui: &mut Ui, x: f32, mut y: f32, w: f32) -> f32 {
    let r = rect(x, y, x + w, y + 132.0);
    ui.g.gradient_round(r, 18.0, &[ui.t.pink, ui.t.peri, ui.t.sky]);
    logo(ui, x + 18.0, y + 20.0, 52.0);
    ui.text("Hush", x + 84.0, y + 18.0, 200.0, 32.0, 24.0, 800, ui.t.ink, Align::Left);
    ui.text(&format!("version {}", crate::VERSION), x + 84.0, y + 50.0, 200.0, 18.0, 11.5, 600, with_alpha(ui.t.ink, 0.7), Align::Left);
    ui.text("Tiny, pretty popups for Windows notifications.", x + 18.0, y + 80.0, w - 36.0, 20.0, 11.5, 500, ui.t.ink, Align::Left);
    ui.text("by Freddy Matthew R", x + 18.0, y + 104.0, w - 36.0, 18.0, 11.0, 650, with_alpha(ui.t.ink, 0.75), Align::Left);
    y += 148.0;
    let bw = (w - 10.0) / 2.0;
    ui.button("Edit hush.toml", Act::OpenToml, x, y, bw, 40.0, 0);
    ui.button("Reload settings", Act::Reload, x + bw + 10.0, y, bw, 40.0, 0);
    y += 50.0;
    ui.button("GitHub page", Act::OpenGithub, x, y, bw, 40.0, 0);
    ui.button("Windows settings", Act::OpenWinSettings, x + bw + 10.0, y, bw, 40.0, 0);
    y += 50.0;
    let copied = app.log_copied.is_some_and(|t| t.elapsed().as_secs() < 3);
    ui.button(if copied { "Log copied" } else { "Copy log" }, Act::CopyLog, x, y, bw, 40.0, 0);
    ui.button("Open log folder", Act::OpenLogFolder, x + bw + 10.0, y, bw, 40.0, 0);
    y += 44.0;
    ui.wrap_text(
        "For bug reports. The log lists what Hush did and any errors, never the text of your notifications.",
        x,
        y,
        w,
        32.0,
        10.5,
        ui.t.muted,
    );
    y += 40.0;
    ui.button("Reset everything to default", Act::Reset, x, y, w, 40.0, 2);
    y += 56.0;
    ui.wrap_text(
        "Tips: double-click the tray icon to open this window. Hover a card to pause it, right-click to close it. Settings are saved as you go.",
        x,
        y,
        w,
        48.0,
        10.5,
        ui.t.muted,
    );
    y + 50.0
}

// ---------------------------------------------------------------- window

impl App {
    pub fn open_settings(&mut self) {
        if let Some(s) = &self.settings {
            unsafe {
                let _ = ShowWindow(s.ps.panel.hwnd, SW_RESTORE);
            }
            crate::force_foreground(s.ps.panel.hwnd);
            return;
        }
        let sc = self.gfx.scale;
        let (w, h) = (((W + M * 2.0) * sc).ceil() as i32, ((H + M * 2.0) * sc).ceil() as i32);
        let wa = crate::work_area_at_cursor();
        let x = wa.left + ((wa.right - wa.left) - w).max(0) / 2;
        let y = wa.top + ((wa.bottom - wa.top) - h).max(0) / 2;
        let Some(panel) = Panel::new(WS_EX_APPWINDOW, w!("Hush settings"), x, y, w, h) else { return };
        let hwnd = panel.hwnd;
        self.skins = skins::all();
        self.settings = Some(SettingsState {
            ps: PanelState::new(panel),
            tab: 0,
            scroll: [0.0; 9],
            content_h: 0.0,
            preview_start: Instant::now(),
            preview_app: None,
        });
        self.draw_settings();
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        crate::force_foreground(hwnd);
        self.ensure_timer();
    }

    pub fn draw_settings(&mut self) {
        let Some(mut st) = self.settings.take() else { return };
        let mut anims = std::mem::take(&mut self.anims);
        let open = (st.ps.opened.elapsed().as_secs_f32() / 0.22).min(1.0);
        let e = 1.0 - (1.0 - open).powi(3);
        let mut busy = open < 1.0;
        let mut frame = None;
        if let Ok(b) = self.gfx.begin(st.ps.panel.dc(), st.ps.panel.w, st.ps.panel.h) {
            let mut ui = Ui::new(&self.gfx, b, st.ps.mouse, &mut anims);
            // open animation: a gentle zoom from the centre
            let z = 0.96 + 0.04 * e;
            let c = windows_numerics::Vector2 { x: M + W / 2.0, y: M + H / 2.0 };
            ui.base = Matrix3x2::scale_around(z, z, c) * Matrix3x2::scale(self.gfx.scale, self.gfx.scale);
            self.gfx.set_transform(&ui.base);
            frame = Some(build(self, &st, &mut ui));
            busy |= ui.animating;
            st.ps.hits = std::mem::take(&mut ui.hits);
            if let Err(e) = self.gfx.end() {
                crate::log_every_minute("draw-settings", &format!("settings draw failed: {e}"));
            }
        }
        if let Some(f) = frame {
            st.content_h = f.content_h;
            let max = (f.content_h - f.view_h).max(0.0);
            let t = st.tab as usize % 9;
            if st.scroll[t] > max {
                st.scroll[t] = max;
            }
            if f.hover_app.is_some() && f.hover_app != st.preview_app {
                st.preview_app = f.hover_app;
            }
        }
        let (x, y) = st.ps.panel.pos();
        st.ps.panel.present(x, y, e);
        st.ps.animating = busy;
        self.anims = anims;
        self.settings = Some(st);
    }
}

// ---------------------------------------------------------------- screenshots

fn write_bmp(path: &str, w: i32, h: i32, px: &[u8]) {
    let mut out = Vec::with_capacity(54 + px.len());
    let size = 54 + px.len() as u32;
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&w.to_le_bytes());
    out.extend_from_slice(&(-h).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&[0u8; 24]);
    out.extend_from_slice(px);
    let _ = std::fs::write(path, out);
}

/// `hush.exe --shots <dir>`: renders the menu, every settings tab and a card
/// per skin to .bmp files (premultiplied BGRA) for docs and checks.
pub fn screenshots(app: &mut App, dir: &str) {
    let _ = std::fs::create_dir_all(dir);
    app.cfg.known_apps = vec!["Discord".into(), "WhatsApp".into(), "Outlook".into(), "Spotify".into()];
    app.cfg.rule_mut("Discord").accent = Some("#d1c3eb".into());
    app.cfg.rule_mut("Outlook").duration_secs = Some(8.0);
    app.cfg.rule_mut("Spotify").mute = true;
    app.shown_today = 7;
    app.open_menu();
    // settle animations
    for _ in 0..40 {
        if let Some(m) = app.menu.as_mut() {
            m.opened = Instant::now() - std::time::Duration::from_secs(2);
        }
        app.draw_menu();
    }
    if let Some(m) = &app.menu {
        write_bmp(&format!("{dir}/menu.bmp"), m.panel.w, m.panel.h, m.panel.pixels());
    }
    // and pinned
    app.menu_pinned = true;
    for _ in 0..40 {
        app.draw_menu();
    }
    if let Some(m) = &app.menu {
        write_bmp(&format!("{dir}/menu-pinned.bmp"), m.panel.w, m.panel.h, m.panel.pixels());
    }
    app.menu_pinned = false;
    app.menu = None;
    // a few made-up notifications for the History tab
    for (a, t, b, tm, q) in [
        ("WhatsApp", "Lianna", "On my way, 10 mins! Saving you a seat", "14:52", false),
        ("Outlook", "Weekly review moved to Friday", "Same room, 11:00. Bring the slides", "14:31", true),
        ("Teams", "Matthew", "Can you check the build before the demo?", "13:58", false),
        ("Messages", "SBI", "704215 is your OTP for login. Do not share it with anyone", "13:40", false),
    ] {
        app.history.push_back(crate::Hist { app: a.into(), aumid: String::new(), title: t.into(), body: b.into(), time: tm.into(), icon: None, quiet: q });
    }
    app.open_settings();
    for tab in 0..9u8 {
        if let Some(s) = app.settings.as_mut() {
            s.tab = tab;
            s.ps.opened = Instant::now() - std::time::Duration::from_secs(2);
            s.preview_start = Instant::now() - std::time::Duration::from_secs(30);
        }
        for _ in 0..40 {
            app.draw_settings();
        }
        if let Some(s) = &app.settings {
            write_bmp(&format!("{dir}/settings-{tab}.bmp"), s.ps.panel.w, s.ps.panel.h, s.ps.panel.pixels());
        }
    }
    // the island: small, open, and a ringing call
    if let Some(mut is) = crate::island::Island::new(&app.gfx) {
        is.show_sample();
        let cfg = app.cfg.clone();
        for (name, open) in [("island-small", 0.0), ("island-open", 1.0)] {
            let (w, h, px) = is.shot(&app.gfx, &cfg, open);
            write_bmp(&format!("{dir}/{name}.bmp"), w, h, &px);
        }
        is.show_sample_call();
        let (w, h, px) = is.shot(&app.gfx, &cfg, 1.0);
        write_bmp(&format!("{dir}/island-call.bmp"), w, h, &px);
        is.destroy();
    }
    // a card in every skin
    let skins = app.skins.clone();
    for (i, sk) in skins.iter().enumerate() {
        app.cfg.appearance = sk.look.clone();
        let n = sample_notif(Some(&sk.name));
        let sc = app.gfx.scale;
        let w = (app.gfx.card_width(&app.cfg) + app.gfx.px(SHADOW) * 2.0).ceil() as i32;
        let h = (app.gfx.card_height(&app.cfg, &n) + app.gfx.px(SHADOW) * 2.0).ceil() as i32;
        let _ = sc;
        if let Some(p) = Panel::new(WS_EX_TOOLWINDOW, w!("shot"), 0, 0, w, h) {
            if let Ok(b) = app.gfx.begin(p.dc(), w, h) {
                let ds = DrawState { notif: &n, time: "12:41", hover: false, close_hover: false, progress: 0.6, zoom: 1.0, button_hover: -1, draft: None, caret: false, status: None, otp: None };
                app.gfx.draw_card(&b, &app.cfg, &ds, 0.0, 0.0, &Matrix3x2::identity());
                let _ = app.gfx.end();
            }
            write_bmp(&format!("{dir}/skin-{i}.bmp"), w, h, p.pixels());
        }
    }
    // sender photos and app logos (test pictures in the shots folder, if there)
    let load = |name: &str, logo: bool| {
        crate::photo::load_for_shots(&format!("{dir}/{name}"), logo)
    };
    let logo = load("test-logo.png", true);
    let dark = load("test-dark.png", true);
    let tile = load("test-tile.png", true);
    let face = load("test-photo.jpg", false);
    for (si, idx) in [0usize, 2, 4].iter().enumerate() {
        let Some(sk) = skins.get(*idx) else { continue };
        app.cfg.appearance = sk.look.clone();
        let variants = [(logo.clone(), None), (logo.clone(), face.clone()), (dark.clone(), None), (tile.clone(), None)];
        for (vi, (icon, photo)) in variants.into_iter().enumerate() {
            let mut n = sample_notif(Some("WhatsApp"));
            n.title = "Hari Shankaran KCG".into();
            n.body = "Hdjd 😂🔥💜 see you at 6".into();
            n.icon = icon;
            n.photo = photo;
            let w = (app.gfx.card_width(&app.cfg) + app.gfx.px(SHADOW) * 2.0).ceil() as i32;
            let h = (app.gfx.card_height(&app.cfg, &n) + app.gfx.px(SHADOW) * 2.0).ceil() as i32;
            if let Some(p) = Panel::new(WS_EX_TOOLWINDOW, w!("shot"), 0, 0, w, h) {
                if let Ok(b) = app.gfx.begin(p.dc(), w, h) {
                    let ds = DrawState { notif: &n, time: "15:44", hover: false, close_hover: false, progress: 0.6, zoom: 1.0, button_hover: -1, draft: None, caret: false, status: None, otp: None };
                    app.gfx.draw_card(&b, &app.cfg, &ds, 0.0, 0.0, &Matrix3x2::identity());
                    let _ = app.gfx.end();
                }
                write_bmp(&format!("{dir}/avatar-{si}-{vi}.bmp"), w, h, p.pixels());
            }
        }
    }
    // frames for the README animation: arrive, hover, type a reply, sent
    if let Some(sk) = skins.first() {
        app.cfg.appearance = sk.look.clone();
    }
    let chat = load("gif-logo.png", true);
    let friend = load("gif-photo.jpg", false);
    let mut gn = sample_notif(Some("Messages"));
    gn.id = 7;
    gn.title = "Lianna".into();
    gn.body = "Are you coming tonight? 🎉 We're meeting at 7 near the main gate, then food after!".into();
    gn.icon = chat;
    gn.photo = friend;
    let reply = "On my way, 10 mins! 🏃";
    let typed: Vec<String> = {
        let cs: Vec<char> = reply.chars().collect();
        (0..=cs.len()).step_by(2).map(|k| cs[..k].iter().collect()).chain(std::iter::once(reply.to_string())).collect()
    };
    let mut frames: Vec<(String, bool, Option<String>, Option<&'static str>, i8)> = vec![("gif-card".into(), false, None, None, -1), ("gif-hover".into(), true, None, None, -1), ("gif-hover-reply".into(), true, None, None, 0)];
    for (k, s) in typed.iter().enumerate() {
        frames.push((format!("gif-type-{k:02}"), true, Some(s.clone()), None, -1));
    }
    frames.push(("gif-sending".into(), true, None, Some("Sending…"), -1));
    frames.push(("gif-sent".into(), true, None, Some("Sent ✓"), -1));
    for (name, hover, draft, status, bh) in frames {
        let cfg = if hover { crate::card_cfg(&app.cfg, true, true).into_owned() } else { app.cfg.clone() };
        let w = (app.gfx.card_width(&cfg) + app.gfx.px(SHADOW) * 2.0).ceil() as i32;
        let h = (app.gfx.card_height(&cfg, &gn) + app.gfx.px(SHADOW) * 2.0).ceil() as i32;
        if let Some(p) = Panel::new(WS_EX_TOOLWINDOW, w!("shot"), 0, 0, w, h) {
            if let Ok(b) = app.gfx.begin(p.dc(), w, h) {
                let ds = DrawState { notif: &gn, time: "now", hover, close_hover: false, progress: 0.7, zoom: 1.0, button_hover: bh, draft: draft.as_deref(), caret: true, status, otp: None };
                app.gfx.draw_card(&b, &cfg, &ds, 0.0, 0.0, &Matrix3x2::identity());
                let _ = app.gfx.end();
            }
            write_bmp(&format!("{dir}/{name}.bmp"), w, h, p.pixels());
        }
    }
    // hovered (expanded) cards with Reply / Open buttons
    let mut long = sample_notif(Some("WhatsApp"));
    long.id = 1;
    long.title = "Lianna".into();
    long.body = "Hey, are you coming tomorrow? We're meeting at 6 near the main gate, then going for food after the session. Bring the charger too!".into();
    for (i, idx) in [0usize, 2, 0, 2].iter().enumerate() {
        if let Some(sk) = skins.get(*idx) {
            app.cfg.appearance = sk.look.clone();
        }
        let cfg = crate::card_cfg(&app.cfg, true, true).into_owned();
        let w = (app.gfx.card_width(&cfg) + app.gfx.px(SHADOW) * 2.0).ceil() as i32;
        let h = (app.gfx.card_height(&cfg, &long) + app.gfx.px(SHADOW) * 2.0).ceil() as i32;
        if let Some(p) = Panel::new(WS_EX_TOOLWINDOW, w!("shot"), 0, 0, w, h) {
            if let Ok(b) = app.gfx.begin(p.dc(), w, h) {
                // shots 2 and 3: typing a reply right in the card
                let draft = if i >= 2 { Some(if i == 2 { "On my way, 10 mins!" } else { "" }) } else { None };
                let ds = DrawState { notif: &long, time: "12:41", hover: true, close_hover: false, progress: 0.6, zoom: 1.0, button_hover: if i >= 2 { -1 } else { 0 }, draft, caret: true, status: None, otp: None };
                app.gfx.draw_card(&b, &cfg, &ds, 0.0, 0.0, &Matrix3x2::identity());
                let _ = app.gfx.end();
            }
            write_bmp(&format!("{dir}/expanded-{i}.bmp"), w, h, p.pixels());
        }
    }
    // a card with a one-time code: Copy button, then "Copied"
    if let Some(sk) = skins.first() {
        app.cfg.appearance = sk.look.clone();
    }
    let mut code = sample_notif(Some("Messages"));
    code.id = 9;
    code.title = "HDFC Bank".into();
    code.body = "704215 is your OTP for login. Valid for 5 minutes. Do not share it with anyone.".into();
    code.icon = load("gif-logo.png", true);
    let otp = crate::otp::find(&code.title, &code.body);
    for (name, bh, status) in [("otp-hover", 0i8, None), ("otp-copied", -1, Some("Copied ✓"))] {
        let cfg = crate::card_cfg(&app.cfg, true, true).into_owned();
        let w = (app.gfx.card_width(&cfg) + app.gfx.px(SHADOW) * 2.0).ceil() as i32;
        let h = (app.gfx.card_height(&cfg, &code) + app.gfx.px(SHADOW) * 2.0).ceil() as i32;
        if let Some(p) = Panel::new(WS_EX_TOOLWINDOW, w!("shot"), 0, 0, w, h) {
            if let Ok(b) = app.gfx.begin(p.dc(), w, h) {
                let ds = DrawState { notif: &code, time: "now", hover: true, close_hover: false, progress: 0.7, zoom: 1.0, button_hover: bh, draft: None, caret: false, status, otp: otp.as_deref() };
                app.gfx.draw_card(&b, &cfg, &ds, 0.0, 0.0, &Matrix3x2::identity());
                let _ = app.gfx.end();
            }
            write_bmp(&format!("{dir}/{name}.bmp"), w, h, p.pixels());
        }
    }
    // the Auto skin in light and dark mode, with two accent colours
    for (name, light, acc) in [
        ("auto-light-blue", true, (0x00u8, 0x78u8, 0xd4u8)),
        ("auto-dark-blue", false, (0x00, 0x78, 0xd4)),
        ("auto-light-rose", true, (0xc3, 0x00, 0x52)),
        ("auto-dark-rose", false, (0xc3, 0x00, 0x52)),
    ] {
        app.cfg.appearance = crate::skins::auto_look_for(light, acc);
        let n = sample_notif(Some("Auto"));
        let w = (app.gfx.card_width(&app.cfg) + app.gfx.px(SHADOW) * 2.0).ceil() as i32;
        let h = (app.gfx.card_height(&app.cfg, &n) + app.gfx.px(SHADOW) * 2.0).ceil() as i32;
        if let Some(p) = Panel::new(WS_EX_TOOLWINDOW, w!("shot"), 0, 0, w, h) {
            if let Ok(b) = app.gfx.begin(p.dc(), w, h) {
                let ds = DrawState { notif: &n, time: "12:41", hover: false, close_hover: false, progress: 0.6, zoom: 1.0, button_hover: -1, draft: None, caret: false, status: None, otp: None };
                app.gfx.draw_card(&b, &app.cfg, &ds, 0.0, 0.0, &Matrix3x2::identity());
                let _ = app.gfx.end();
            }
            write_bmp(&format!("{dir}/{name}.bmp"), w, h, p.pixels());
        }
    }
    // the menu with an update waiting
    app.update = Some("0.4.0".into());
    app.open_menu();
    for _ in 0..40 {
        if let Some(m) = app.menu.as_mut() {
            m.opened = Instant::now() - std::time::Duration::from_secs(2);
        }
        app.draw_menu();
    }
    if let Some(m) = &app.menu {
        write_bmp(&format!("{dir}/menu-update.bmp"), m.panel.w, m.panel.h, m.panel.pixels());
    }
    app.menu = None;
    app.update = None;
    let _ = parse_color;
}
