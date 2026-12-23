//! Drawing with Direct2D + DirectWrite into 32-bit premultiplied bitmaps that
//! layered windows show with per-pixel alpha. Cards are drawn here; the
//! settings window and menu use the same helpers.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use windows::core::{Result, HSTRING};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::HDC;
use windows_numerics::{Matrix3x2, Vector2};

use crate::config::{parse_color, Config};
use crate::listener::{Icon, Notif};

/// Transparent margin around a card, used for the soft shadow and the bubble tail.
pub const SHADOW: f32 = 10.0;

pub struct Gfx {
    pub scale: f32,
    pub d2d: ID2D1Factory,
    dw: IDWriteFactory,
    pub rt: ID2D1DCRenderTarget,
    fmts: RefCell<HashMap<String, IDWriteTextFormat>>,
    /// overall opacity applied to everything drawn (used by the preview)
    pub fade: Cell<f32>,
}

pub struct DrawState<'a> {
    pub notif: &'a Notif,
    pub time: &'a str,
    pub hover: bool,
    pub close_hover: bool,
    pub progress: f32, // 1 = full time left, 0 = none
    pub zoom: f32,     // 1 = normal size (used by the "pop" animation)
    pub button_hover: i8, // action button under the mouse: 0 Reply, 1 Open, -1 none
    pub draft: Option<&'a str>, // reply being typed in the card
    pub caret: bool,
    pub status: Option<&'a str>,
    /// one-time code: the first button becomes "Copy 482913"
    pub otp: Option<&'a str>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

pub fn color(s: &str) -> D2D1_COLOR_F {
    let (r, g, b, a) = parse_color(s);
    D2D1_COLOR_F { r, g, b, a }
}

pub fn rgba(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

pub fn with_alpha(mut c: D2D1_COLOR_F, a: f32) -> D2D1_COLOR_F {
    c.a *= a;
    c
}

pub fn mix(a: D2D1_COLOR_F, b: D2D1_COLOR_F, t: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: a.r + (b.r - a.r) * t, g: a.g + (b.g - a.g) * t, b: a.b + (b.b - a.b) * t, a: a.a + (b.a - a.a) * t }
}

/// Perceived brightness 0..1, used to pick readable text on a colour.
pub fn luma(c: D2D1_COLOR_F) -> f32 {
    0.299 * c.r + 0.587 * c.g + 0.114 * c.b
}

pub fn rect(l: f32, t: f32, r: f32, b: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: l, top: t, right: r, bottom: b }
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

pub fn accent_for(cfg: &Config, app: &str) -> String {
    if let Some(a) = cfg.rule(app).and_then(|r| r.accent.clone()) {
        return a;
    }
    let list = &cfg.appearance.accents;
    if list.is_empty() {
        return "#d1c3eb".into();
    }
    let hash = app.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
    list[(hash as usize) % list.len()].clone()
}

impl Gfx {
    pub fn new(scale: f32) -> Result<Self> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            // Software rendering: cards and panels are small, and a software
            // target can't be lost when the graphics driver resets or updates
            // (a hardware one would need rebuilding, or every card goes blank).
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
                usage: D2D1_RENDER_TARGET_USAGE_GDI_COMPATIBLE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let rt = d2d.CreateDCRenderTarget(&props)?;
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            Ok(Self { scale, d2d, dw, rt, fmts: RefCell::new(HashMap::new()), fade: Cell::new(1.0) })
        }
    }

    fn f(&self, c: D2D1_COLOR_F) -> D2D1_COLOR_F {
        with_alpha(c, self.fade.get())
    }

    pub fn px(&self, v: f32) -> f32 {
        v * self.scale
    }

    /// A cached text format. `size` is in final pixels.
    pub fn fmt(&self, font: &str, size: f32, weight: i32, wrap: bool, align: Align, vcenter: bool) -> Option<IDWriteTextFormat> {
        let key = format!("{font}|{:.2}|{weight}|{wrap}|{}|{vcenter}", size, align as u8);
        if let Some(f) = self.fmts.borrow().get(&key) {
            return Some(f.clone());
        }
        let f = unsafe {
            let f = self
                .dw
                .CreateTextFormat(
                    &HSTRING::from(font),
                    None,
                    DWRITE_FONT_WEIGHT(weight),
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size.max(1.0),
                    &HSTRING::from("en-us"),
                )
                .ok()?;
            let _ = f.SetWordWrapping(if wrap { DWRITE_WORD_WRAPPING_WRAP } else { DWRITE_WORD_WRAPPING_NO_WRAP });
            let _ = f.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
            if vcenter {
                let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            }
            if let Ok(sign) = self.dw.CreateEllipsisTrimmingSign(&f) {
                let trim = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
                let _ = f.SetTrimming(&trim, &sign);
            }
            f
        };
        self.fmts.borrow_mut().insert(key, f.clone());
        Some(f)
    }

    /// Number of lines `text` needs at width `w`, and the width of its widest line.
    pub fn measure(&self, text: &str, f: &IDWriteTextFormat, w: f32) -> (u32, f32) {
        let t = wide(text);
        unsafe {
            self.dw
                .CreateTextLayout(&t, f, w.max(1.0), 10_000.0)
                .and_then(|l| {
                    let mut m = DWRITE_TEXT_METRICS::default();
                    l.GetMetrics(&mut m).map(|_| (m.lineCount, m.widthIncludingTrailingWhitespace))
                })
                .unwrap_or((1, w))
        }
    }

    pub fn clear_fmts(&self) {
        self.fmts.borrow_mut().clear();
    }

    // ------------------------------------------------------------ frame

    pub fn begin(&self, hdc: HDC, w: i32, h: i32) -> Result<ID2D1SolidColorBrush> {
        unsafe {
            let bounds = RECT { left: 0, top: 0, right: w, bottom: h };
            self.rt.BindDC(hdc, &bounds)?;
            // Everything that can fail comes before BeginDraw: callers only
            // call end() when this succeeds, and a frame left open would
            // make every later frame fail.
            let brush = self.rt.CreateSolidColorBrush(&rgba(0.0, 0.0, 0.0, 1.0), None)?;
            self.rt.BeginDraw();
            self.rt.SetTransform(&Matrix3x2::identity());
            self.rt.Clear(Some(&rgba(0.0, 0.0, 0.0, 0.0)));
            Ok(brush)
        }
    }

    pub fn end(&self) -> Result<()> {
        unsafe { self.rt.EndDraw(None, None) }
    }

    // ------------------------------------------------------------ primitives

    pub fn fill_round(&self, b: &ID2D1SolidColorBrush, r: D2D_RECT_F, radius: f32, c: D2D1_COLOR_F) {
        unsafe {
            b.SetColor(&self.f(c));
            self.rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }, b);
        }
    }

    pub fn stroke_round(&self, b: &ID2D1SolidColorBrush, r: D2D_RECT_F, radius: f32, c: D2D1_COLOR_F, width: f32) {
        unsafe {
            b.SetColor(&self.f(c));
            let h = width / 2.0;
            let r = rect(r.left + h, r.top + h, r.right - h, r.bottom - h);
            self.rt.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }, b, width, None);
        }
    }

    pub fn circle(&self, b: &ID2D1SolidColorBrush, cx: f32, cy: f32, r: f32, c: D2D1_COLOR_F) {
        unsafe {
            b.SetColor(&self.f(c));
            self.rt.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { x: cx, y: cy }, radiusX: r, radiusY: r }, b);
        }
    }

    pub fn ring(&self, b: &ID2D1SolidColorBrush, cx: f32, cy: f32, r: f32, c: D2D1_COLOR_F, width: f32) {
        unsafe {
            b.SetColor(&self.f(c));
            self.rt.DrawEllipse(&D2D1_ELLIPSE { point: Vector2 { x: cx, y: cy }, radiusX: r, radiusY: r }, b, width, None);
        }
    }

    pub fn line(&self, b: &ID2D1SolidColorBrush, x1: f32, y1: f32, x2: f32, y2: f32, c: D2D1_COLOR_F, width: f32) {
        unsafe {
            b.SetColor(&self.f(c));
            self.rt.DrawLine(Vector2 { x: x1, y: y1 }, Vector2 { x: x2, y: y2 }, b, width, None);
        }
    }

    pub fn text(&self, b: &ID2D1SolidColorBrush, s: &str, f: &Option<IDWriteTextFormat>, r: D2D_RECT_F, c: D2D1_COLOR_F) {
        let Some(f) = f else { return };
        unsafe {
            b.SetColor(&self.f(c));
            self.rt.DrawText(&wide(s), f, &r, b, D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, DWRITE_MEASURING_MODE_NATURAL);
        }
    }

    /// Soft drop shadow under a rounded rect.
    pub fn shadow(&self, b: &ID2D1SolidColorBrush, r: D2D_RECT_F, radius: f32, strength: f32) {
        for i in 1..=6 {
            let e = i as f32 * self.px(1.5);
            let rr = rect(r.left - e, r.top - e + self.px(2.0), r.right + e, r.bottom + e + self.px(2.0));
            self.fill_round(b, rr, radius + e, rgba(0.0, 0.0, 0.0, 0.028 * strength));
        }
    }

    /// Fills a rounded rect with a left-to-right gradient.
    pub fn gradient_round(&self, r: D2D_RECT_F, radius: f32, stops: &[D2D1_COLOR_F]) {
        unsafe {
            let n = stops.len().max(2) as f32 - 1.0;
            let gs: Vec<D2D1_GRADIENT_STOP> = stops.iter().enumerate().map(|(i, c)| D2D1_GRADIENT_STOP { position: i as f32 / n, color: self.f(*c) }).collect();
            let Ok(coll) = self.rt.CreateGradientStopCollection(&gs, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) else { return };
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: Vector2 { x: r.left, y: r.top },
                endPoint: Vector2 { x: r.right, y: r.bottom },
            };
            if let Ok(g) = self.rt.CreateLinearGradientBrush(&props, None, &coll) {
                self.rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }, &g);
            }
        }
    }

    pub fn bitmap(&self, icon: &Icon, r: D2D_RECT_F, opacity: f32) {
        unsafe {
            let props = D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
            };
            let size = D2D_SIZE_U { width: icon.w, height: icon.h };
            if let Ok(bmp) = self.rt.CreateBitmap(size, Some(icon.px.as_ptr() as *const _), icon.w * 4, &props) {
                self.rt.DrawBitmap(&bmp, Some(&r), opacity * self.fade.get(), D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
            }
        }
    }

    /// Small triangle, e.g. for the bubble tail.
    pub fn triangle(&self, b: &ID2D1SolidColorBrush, p: [(f32, f32); 3], c: D2D1_COLOR_F, outline: Option<(D2D1_COLOR_F, f32)>) {
        unsafe {
            let Ok(geo) = self.d2d.CreatePathGeometry() else { return };
            let Ok(sink) = geo.Open() else { return };
            sink.BeginFigure(Vector2 { x: p[0].0, y: p[0].1 }, D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLine(Vector2 { x: p[1].0, y: p[1].1 });
            sink.AddLine(Vector2 { x: p[2].0, y: p[2].1 });
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            let _ = sink.Close();
            b.SetColor(&self.f(c));
            self.rt.FillGeometry(&geo, b, None);
            if let Some((oc, w)) = outline {
                b.SetColor(&self.f(oc));
                self.rt.DrawGeometry(&geo, b, w, None);
            }
        }
    }

    pub fn set_transform(&self, m: &Matrix3x2) {
        unsafe { self.rt.SetTransform(m) }
    }

    pub fn push_clip(&self, r: D2D_RECT_F) {
        unsafe { self.rt.PushAxisAlignedClip(&r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) }
    }

    pub fn pop_clip(&self) {
        unsafe { self.rt.PopAxisAlignedClip() }
    }

    // ------------------------------------------------------------ cards

    fn layout<'c>(&self, cfg: &'c Config) -> &'c str {
        match cfg.appearance.layout.as_str() {
            "pill" | "minimal" | "bubble" => cfg.appearance.layout.as_str(),
            _ => "card",
        }
    }

    fn pad(&self) -> f32 {
        self.px(12.0)
    }

    fn avatar(&self, cfg: &Config) -> f32 {
        if !cfg.appearance.show_avatar {
            return 0.0;
        }
        match self.layout(cfg) {
            "pill" => self.px(30.0).round(),
            "minimal" => 0.0,
            _ => self.px(36.0).round(),
        }
    }

    fn text_left(&self, cfg: &Config) -> f32 {
        let s = self.px(SHADOW);
        let av = self.avatar(cfg);
        let strip = if self.layout(cfg) == "minimal" { self.px(8.0) } else { 0.0 };
        s + self.pad() + strip + if av > 0.0 { av + self.px(10.0) } else { 0.0 }
    }

    pub fn card_width(&self, cfg: &Config) -> f32 {
        self.px(cfg.appearance.width.clamp(220.0, 600.0))
    }

    fn title_f(&self, cfg: &Config) -> Option<IDWriteTextFormat> {
        self.fmt(&cfg.appearance.font, self.px(cfg.appearance.title_size), 600, false, Align::Left, false)
    }

    fn body_f(&self, cfg: &Config, wrap: bool) -> Option<IDWriteTextFormat> {
        self.fmt(&cfg.appearance.font, self.px(cfg.appearance.body_size), 400, wrap, Align::Left, false)
    }

    fn body_line_h(&self, cfg: &Config) -> f32 {
        self.px(cfg.appearance.body_size * 1.38)
    }

    fn text_width(&self, cfg: &Config) -> f32 {
        let s = self.px(SHADOW);
        (s + self.card_width(cfg) - self.pad()) - self.text_left(cfg)
    }

    fn body_lines(&self, cfg: &Config, notif: &Notif) -> u32 {
        if notif.body.trim().is_empty() || cfg.appearance.body_lines == 0 {
            return 0;
        }
        let Some(f) = self.body_f(cfg, true) else { return 1 };
        let (lines, _) = self.measure(&notif.body, &f, self.text_width(cfg));
        lines.clamp(1, cfg.appearance.body_lines)
    }

    /// Height of the visible card (without the shadow margin).
    pub fn card_height(&self, cfg: &Config, notif: &Notif) -> f32 {
        let p = self.pad();
        if self.layout(cfg) == "pill" {
            let line = self.px(cfg.appearance.title_size.max(cfg.appearance.body_size) * 1.5);
            return (p * 1.4 + line).max(self.avatar(cfg) + p);
        }
        let text_h = self.px(17.0) + self.px(cfg.appearance.title_size * 1.45) + self.body_lines(cfg, notif) as f32 * self.body_line_h(cfg);
        let prog = if cfg.appearance.show_progress { self.px(6.0) } else { 0.0 };
        let actions = if cfg.appearance.actions { self.px(38.0) } else { 0.0 };
        (p * 2.0 + text_h + prog).max(p * 2.0 + self.avatar(cfg) + prog) + actions
    }

    /// Reply and Open buttons along the bottom of an expanded card.
    pub fn action_rects(&self, cfg: &Config, ch: f32) -> Vec<(f32, f32, f32, f32)> {
        if !cfg.appearance.actions || self.layout(cfg) == "pill" {
            return vec![];
        }
        let s = self.px(SHADOW);
        let p = self.pad();
        let prog = if cfg.appearance.show_progress { self.px(6.0) } else { 0.0 };
        let b = s + ch - p - prog;
        let t = b - self.px(28.0);
        let l = self.text_left(cfg);
        let r = s + self.card_width(cfg) - p;
        let mid = (l + r) / 2.0;
        let g = self.px(4.0);
        vec![(l, t, mid - g, b), (mid + g, t, r, b)]
    }

    fn radius(&self, cfg: &Config, ch: f32) -> f32 {
        if self.layout(cfg) == "pill" {
            ch / 2.0
        } else {
            self.px(cfg.appearance.corner_radius).min(ch / 2.0)
        }
    }

    /// The little "x" button, relative to the card's window.
    pub fn close_rect(&self, cfg: &Config, ch: f32) -> (f32, f32, f32, f32) {
        let s = self.px(SHADOW);
        let size = self.px(20.0);
        if self.layout(cfg) == "pill" {
            let r = s + self.card_width(cfg) - ch / 2.0 + size / 2.0 - self.px(2.0);
            let t = s + (ch - size) / 2.0;
            return (r - size, t, r, t + size);
        }
        let r = s + self.card_width(cfg) - self.pad() + self.px(3.0);
        let t = s + self.pad() - self.px(4.0);
        (r - size, t, r, t + size)
    }

    /// Fills `r` (rounded by `radius`; half the size = a circle) with a
    /// picture scaled to exactly fit, pixel for pixel.
    pub fn picture(&self, icon: &Icon, r: D2D_RECT_F, radius: f32, opacity: f32) {
        let d = (r.right - r.left).max(1.0);
        let n = d.round().max(1.0) as u32;
        let px = icon.sized(n);
        unsafe {
            let props = D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
            };
            let Ok(bmp) = self.rt.CreateBitmap(D2D_SIZE_U { width: n, height: n }, Some(px.as_ptr() as *const _), n * 4, &props) else { return };
            let bprops = D2D1_BITMAP_BRUSH_PROPERTIES { extendModeX: D2D1_EXTEND_MODE_CLAMP, extendModeY: D2D1_EXTEND_MODE_CLAMP, interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR };
            let k = d / n as f32;
            let brush = D2D1_BRUSH_PROPERTIES { opacity: opacity * self.fade.get(), transform: Matrix3x2::scale(k, k) * Matrix3x2::translation(r.left, r.top) };
            if let Ok(br) = self.rt.CreateBitmapBrush(&bmp, Some(&bprops), Some(&brush)) {
                self.rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }, &br);
            }
        }
    }

    /// An app logo filling a d x d square: full-bleed tiles get rounded
    /// corners; logos on a transparent background are drawn as they are, on a
    /// soft tile only when they'd be hard to see on the card's colour.
    fn app_logo(&self, b: &ID2D1SolidColorBrush, cfg: &Config, icon: &Icon, x: f32, y: f32, d: f32) {
        if icon.opaque {
            self.picture(icon, rect(x, y, x + d, y + d), d * 0.26, 1.0);
            return;
        }
        let bg = color(&cfg.appearance.background);
        let bl = luma(bg);
        // only plain black/white/grey logos need help; colourful ones show on anything
        if icon.chroma < 0.18 && (icon.luma - bl).abs() < 0.35 {
            let tile = if icon.luma < 0.5 { rgba(1.0, 1.0, 1.0, 0.92) } else { rgba(0.13, 0.11, 0.16, 0.92) };
            self.fill_round(b, rect(x, y, x + d, y + d), d * 0.26, tile);
            let i = d * 0.17;
            self.picture(icon, rect(x + i, y + i, x + d - i, y + d - i), 0.0, 1.0);
        } else {
            let i = d * 0.03;
            self.picture(icon, rect(x + i, y + i, x + d - i, y + d - i), 0.0, 1.0);
        }
    }

    fn avatar_at(&self, b: &ID2D1SolidColorBrush, cfg: &Config, st: &DrawState, x: f32, y: f32, d: f32, accent: D2D1_COLOR_F, text: D2D1_COLOR_F) {
        let icon = if cfg.appearance.app_icons { st.notif.icon.as_deref() } else { None };
        // the sender's own picture, round, with the app's logo as a small badge
        if let Some(photo) = st.notif.photo.as_deref() {
            self.picture(photo, rect(x, y, x + d, y + d), d / 2.0, 1.0);
            self.ring(b, x + d / 2.0, y + d / 2.0, d / 2.0 - self.px(0.5), with_alpha(text, 0.10), self.px(1.0));
            if let Some(icon) = icon {
                let bd = (d * 0.46).round();
                let (bx, by) = (x + d - bd * 0.78, y + d - bd * 0.78);
                let mut ring = color(&cfg.appearance.background);
                ring.a = 1.0;
                self.circle(b, bx + bd / 2.0, by + bd / 2.0, bd / 2.0 + self.px(1.6), ring);
                if icon.opaque {
                    self.picture(icon, rect(bx, by, bx + bd, by + bd), bd / 2.0, 1.0);
                } else {
                    self.app_logo(b, cfg, icon, bx, by, bd);
                }
            }
            return;
        }
        if let Some(icon) = icon {
            self.app_logo(b, cfg, icon, x, y, d);
        } else {
            self.circle(b, x + d / 2.0, y + d / 2.0, d / 2.0, accent);
            let letter: String = st.notif.app.chars().find(|c| c.is_alphanumeric()).unwrap_or('•').to_uppercase().collect();
            let f = self.fmt(&cfg.appearance.font, d * 0.44, 700, false, Align::Center, true);
            let ink = if luma(accent) > 0.55 { text } else { rgba(1.0, 1.0, 1.0, 1.0) };
            let ink = if luma(text) > 0.6 && luma(accent) > 0.55 { rgba(0.12, 0.1, 0.15, 1.0) } else { ink };
            self.text(b, &letter, &f, rect(x, y, x + d, y + d), ink);
        }
    }

    /// Draws a whole card (window size `w` x `h`, shadow margin included) at
    /// (ox, oy) on top of transform `base`, into a frame that is already begun.
    /// While a card is being swiped: a soft tint over it and what letting go
    /// will do ("Close" swiping right, "Reply"/"Copy"/"Open" swiping left).
    /// `amount` runs from -1 (far enough left) to 1 (far enough right).
    pub fn draw_swipe_hint(&self, b: &ID2D1SolidColorBrush, cfg: &Config, notif: &Notif, amount: f32, label: &str) {
        let k = amount.abs().min(1.0);
        if k < 0.02 {
            return;
        }
        let a = &cfg.appearance;
        let s = self.px(SHADOW);
        let cw = self.card_width(cfg);
        let ch = self.card_height(cfg, notif);
        let card = rect(s, s, s + cw, s + ch);
        self.set_transform(&Matrix3x2::identity());
        let tint = if amount > 0.0 { color(&a.muted) } else { color(&accent_for(cfg, &notif.app)) };
        self.fill_round(b, card, self.radius(cfg, ch), with_alpha(tint, 0.12 + 0.45 * k));
        let ready = k >= 1.0;
        let f = self.fmt(&a.font, self.px(if ready { 14.0 } else { 13.0 }), if ready { 750 } else { 600 }, false, if amount > 0.0 { Align::Left } else { Align::Right }, true);
        let inset = self.px(16.0);
        let r = if amount > 0.0 { rect(card.left + inset, card.top, card.right, card.bottom) } else { rect(card.left, card.top, card.right - inset, card.bottom) };
        let text = if amount > 0.0 { format!("\u{2715}  {label}") } else { format!("{label}  \u{2190}") };
        self.text(b, &text, &f, r, with_alpha(color(&a.text), 0.35 + 0.65 * k));
    }

    pub fn draw_card(&self, b: &ID2D1SolidColorBrush, cfg: &Config, st: &DrawState, ox: f32, oy: f32, base: &Matrix3x2) {
        let a = &cfg.appearance;
        let layout = self.layout(cfg);
        let s = self.px(SHADOW);
        let cw = self.card_width(cfg);
        let ch = self.card_height(cfg, st.notif);
        let p = self.pad();
        let radius = self.radius(cfg, ch);
        let card = rect(s, s, s + cw, s + ch);

        let zoom = Matrix3x2::scale_around(st.zoom, st.zoom, Vector2 { x: s + cw / 2.0, y: s + ch / 2.0 });
        self.set_transform(&(zoom * Matrix3x2::translation(ox, oy) * *base));

        let bg = color(&a.background);
        let border = color(&a.border);
        let text = color(&a.text);
        let muted = color(&a.muted);
        let accent = color(&accent_for(cfg, &st.notif.app));

        if a.shadow {
            self.shadow(b, card, radius, if bg.a < 0.8 { 0.6 } else { 1.0 });
        }

        // bubble tail, drawn before the body so the body covers its base
        let (col, row) = cfg.behavior.grid();
        let bottom = row != 0;
        let right = col != 0;
        let tail = if layout == "bubble" {
            let tx = match col {
                0 => card.left + radius + self.px(14.0),
                2 => card.right - radius - self.px(14.0),
                _ => (card.left + card.right) / 2.0,
            };
            let tw = self.px(9.0);
            let th = self.px(8.0);
            let (by, ty) = if bottom { (card.bottom - 1.0, card.bottom + th) } else { (card.top + 1.0, card.top - th) };
            let tip = match col {
                0 => tx - tw * 0.8,
                2 => tx + tw * 0.8,
                _ => tx,
            };
            let _ = right;
            Some([(tx - tw, by), (tx + tw, by), (tip, ty)])
        } else {
            None
        };
        if let Some(t) = tail {
            self.triangle(b, t, bg, Some((border, self.px(1.0))));
        }

        // body
        self.fill_round(b, card, radius, bg);
        if st.hover {
            self.fill_round(b, card, radius, with_alpha(accent, 0.18));
        }
        self.stroke_round(b, card, radius, border, self.px(1.0));
        if let Some(t) = tail {
            // hide the outline where the tail joins the card
            let (y0, y1) = if bottom { (card.bottom - self.px(1.5), card.bottom + 0.5) } else { (card.top - 0.5, card.top + self.px(1.5)) };
            self.line(b, t[0].0 + self.px(1.2), (y0 + y1) / 2.0, t[1].0 - self.px(1.2), (y0 + y1) / 2.0, bg, self.px(1.6));
        }

        let (cl, ct, cr, cb) = self.close_rect(cfg, ch);
        let x = self.text_left(cfg);
        let right_edge = s + cw - p;

        if layout == "pill" {
            let av = self.avatar(cfg);
            let cy = s + ch / 2.0;
            if av > 0.0 {
                self.avatar_at(b, cfg, st, s + p * 0.6, cy - av / 2.0, av, accent, text);
            }
            let x = if av > 0.0 { s + p * 0.6 + av + self.px(9.0) } else { s + radius.min(self.px(18.0)) };
            let time_w = if st.hover || a.show_time { self.px(44.0) } else { 0.0 };
            let end = s + cw - ch / 2.0 - time_w + self.px(10.0);
            let line_h = ch;
            let tf = self.fmt(&a.font, self.px(a.title_size), 600, false, Align::Left, true);
            let title_w = tf.as_ref().map(|f| self.measure(&st.notif.title, f, 10_000.0).1).unwrap_or(0.0).min((end - x) * 0.62);
            self.text(b, &st.notif.title, &tf, rect(x, s, x + title_w + 1.0, s + line_h), text);
            if !st.notif.body.trim().is_empty() {
                let bf = self.fmt(&a.font, self.px(a.body_size), 400, false, Align::Left, true);
                let body = st.notif.body.replace('\n', "  ");
                self.text(b, &body, &bf, rect(x + title_w + self.px(8.0), s, end, s + line_h), muted);
            }
            if st.hover {
                if st.close_hover {
                    let r = (cr - cl) / 2.0;
                    self.circle(b, cl + r, ct + r, r, with_alpha(accent, 0.9));
                }
                let f = self.fmt("Segoe UI", self.px(11.0), 600, false, Align::Center, true);
                self.text(b, "✕", &f, rect(cl, ct, cr, cb), text);
            } else if a.show_time {
                let f = self.fmt(&a.font, self.px(11.0), 400, false, Align::Right, true);
                self.text(b, st.time, &f, rect(cl - self.px(30.0), s, cr - self.px(4.0), s + ch), muted);
            }
            if a.show_progress {
                let l = s + ch / 2.0;
                let r = s + cw - ch / 2.0;
                let y = s + ch - self.px(3.0);
                let fill = l + (r - l) * st.progress.clamp(0.0, 1.0);
                if fill > l + 1.0 {
                    self.fill_round(b, rect(l, y - self.px(2.0), fill, y), self.px(1.0), with_alpha(accent, 0.9));
                }
            }
            return;
        }

        // minimal: accent strip on the left
        if layout == "minimal" {
            let l = s + p * 0.75;
            self.fill_round(b, rect(l, s + p, l + self.px(3.5), s + ch - p), self.px(1.75), accent);
        }

        // avatar
        let av = self.avatar(cfg);
        if av > 0.0 {
            self.avatar_at(b, cfg, st, s + p, s + p, av, accent, text);
        }

        let mut y = s + p - self.px(1.0);

        // app name (with a tiny icon in the minimal layout) + time / close
        let header_right = if st.hover { cl - self.px(4.0) } else { right_edge - self.px(44.0) };
        let mut name_x = x;
        if layout == "minimal" && a.app_icons {
            if let Some(icon) = st.notif.icon.as_deref() {
                let d = self.px(14.0).round();
                self.app_logo(b, cfg, icon, x, y + self.px(1.5), d);
                name_x += d + self.px(5.0);
            }
        }
        let af = self.fmt(&a.font, self.px(11.5), 600, false, Align::Left, false);
        self.text(b, &st.notif.app, &af, rect(name_x, y, header_right, y + self.px(17.0)), muted);
        if st.hover {
            if st.close_hover {
                let r = (cr - cl) / 2.0;
                self.circle(b, cl + r, ct + r, r, with_alpha(accent, 0.9));
            }
            let f = self.fmt("Segoe UI", self.px(11.0), 600, false, Align::Center, true);
            self.text(b, "✕", &f, rect(cl, ct, cr, cb), text);
        } else if a.show_time {
            let f = self.fmt(&a.font, self.px(11.0), 400, false, Align::Right, false);
            self.text(b, st.time, &f, rect(right_edge - self.px(44.0), y, right_edge, y + self.px(17.0)), muted);
        }
        y += self.px(17.0);

        // title
        let th = self.px(a.title_size * 1.45);
        self.text(b, &st.notif.title, &self.title_f(cfg), rect(x, y, right_edge, y + th), text);
        y += th;

        // body
        let lines = self.body_lines(cfg, st.notif);
        if lines > 0 {
            let bh = lines as f32 * self.body_line_h(cfg);
            self.text(b, &st.notif.body, &self.body_f(cfg, true), rect(x, y, right_edge, y + bh), with_alpha(text, 0.85));
        }

        // Reply / Open buttons (expanded cards), or the reply box while typing
        let btns = self.action_rects(cfg, ch);
        if btns.len() == 2 && (st.draft.is_some() || st.status.is_some()) {
            let (l, t, _, bt) = btns[0];
            let (_, _, r, _) = btns[1];
            if let Some(msg) = st.status {
                let f = self.fmt(&a.font, self.px(11.5), 600, false, Align::Center, true);
                let rr = rect(l, t, r, bt);
                self.fill_round(b, rr, self.px(8.0), with_alpha(accent, 0.25));
                self.text(b, msg, &f, rr, text);
            } else {
                let draft = st.draft.unwrap_or("");
                let send_w = self.px(52.0);
                let field = rect(l, t, r - send_w - self.px(6.0), bt);
                self.fill_round(b, field, self.px(8.0), with_alpha(bg, 0.9));
                self.stroke_round(b, field, self.px(8.0), with_alpha(accent, 0.9), self.px(1.2));
                let f = self.fmt(&a.font, self.px(11.5), 500, false, Align::Left, true);
                let inner = rect(field.left + self.px(8.0), field.top, field.right - self.px(6.0), field.bottom);
                if draft.is_empty() {
                    self.text(b, "Type a reply, Enter to send", &f, inner, with_alpha(muted, 0.9));
                    if st.caret {
                        self.text(b, "|", &f, inner, text);
                    }
                } else {
                    // Show the end of long replies.
                    let fit = (((inner.right - inner.left) / (self.px(11.5) * 0.52)) as usize).max(4);
                    let chars: Vec<char> = draft.chars().collect();
                    let shown: String = if chars.len() > fit { std::iter::once('…').chain(chars[chars.len() - fit + 1..].iter().copied()).collect() } else { draft.to_string() };
                    let shown = if st.caret { format!("{shown}|") } else { shown };
                    self.text(b, &shown, &f, inner, text);
                }
                let send = rect(r - send_w, t, r, bt);
                let hot = st.button_hover == 1;
                self.fill_round(b, send, self.px(8.0), with_alpha(accent, if hot { 1.0 } else { 0.8 }));
                let ink = if luma(accent) > 0.55 { rgba(0.12, 0.1, 0.15, 1.0) } else { rgba(1.0, 1.0, 1.0, 1.0) };
                let fb = self.fmt(&a.font, self.px(11.5), 700, false, Align::Center, true);
                self.text(b, "Send", &fb, send, ink);
            }
        } else if btns.len() == 2 {
            let copy = st.otp.map(|c| format!("Copy {c}"));
            let first = copy.as_deref().unwrap_or(if crate::config::can_reply(&st.notif.app) { "Reply" } else { "Actions" });
            let labels = [first, "Open app"];
            let f = self.fmt(&a.font, self.px(11.5), 600, false, Align::Center, true);
            for (i, (l, t, r, bt)) in btns.iter().enumerate() {
                let hot = st.button_hover == i as i8;
                let rr = rect(*l, *t, *r, *bt);
                let fill = if i == 0 { with_alpha(accent, if hot { 1.0 } else { 0.75 }) } else { with_alpha(muted, if hot { 0.22 } else { 0.12 }) };
                self.fill_round(b, rr, self.px(8.0), fill);
                self.stroke_round(b, rr, self.px(8.0), with_alpha(border, 0.9), self.px(1.0));
                let ink = if i == 0 && luma(accent) > 0.55 { rgba(0.12, 0.1, 0.15, 1.0) } else if i == 0 { rgba(1.0, 1.0, 1.0, 1.0) } else { text };
                self.text(b, labels[i], &f, rr, ink);
            }
        }

        // time-left bar
        if a.show_progress {
            let bh = self.px(3.0);
            let l = s + radius.max(p);
            let r = s + cw - radius.max(p);
            let bot = s + ch - self.px(5.0);
            self.fill_round(b, rect(l, bot - bh, r, bot), bh / 2.0, with_alpha(muted, 0.15));
            let fill_r = l + (r - l) * st.progress.clamp(0.0, 1.0);
            if fill_r > l + bh {
                self.fill_round(b, rect(l, bot - bh, fill_r, bot), bh / 2.0, accent);
            }
        }
    }
}
