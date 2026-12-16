//! Draws a card with Direct2D + DirectWrite into a 32-bit premultiplied
//! bitmap, which the card window shows with per-pixel alpha.

use windows::core::{Result, HSTRING};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::HDC;

use crate::config::{parse_color, Config};
use crate::listener::Notif;

/// Transparent margin around the card, used for the soft shadow.
pub const SHADOW: f32 = 10.0;

pub struct Gfx {
    pub scale: f32,
    _d2d: ID2D1Factory, // keeps the factory alive
    dw: IDWriteFactory,
    rt: ID2D1DCRenderTarget,
    f_app: IDWriteTextFormat,
    f_time: IDWriteTextFormat,
    f_title: IDWriteTextFormat,
    f_body: IDWriteTextFormat,
    f_avatar: IDWriteTextFormat,
    f_close: IDWriteTextFormat,
}

pub struct DrawState<'a> {
    pub notif: &'a Notif,
    pub time: &'a str,
    pub hover: bool,
    pub close_hover: bool,
    pub progress: f32, // 1 = full time left, 0 = none
}

fn color(s: &str) -> D2D1_COLOR_F {
    let (r, g, b, a) = parse_color(s);
    D2D1_COLOR_F { r, g, b, a }
}

fn with_alpha(mut c: D2D1_COLOR_F, a: f32) -> D2D1_COLOR_F {
    c.a *= a;
    c
}

fn rect(l: f32, t: f32, r: f32, b: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: l, top: t, right: r, bottom: b }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

impl Gfx {
    pub fn new(cfg: &Config, scale: f32) -> Result<Self> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                usage: D2D1_RENDER_TARGET_USAGE_GDI_COMPATIBLE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let rt = d2d.CreateDCRenderTarget(&props)?;
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);

            let a = &cfg.appearance;
            let mk = |size: f32, weight: DWRITE_FONT_WEIGHT, wrap: bool| -> Result<IDWriteTextFormat> {
                let f = dw.CreateTextFormat(
                    &HSTRING::from(a.font.as_str()),
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size * scale,
                    &HSTRING::from("en-us"),
                )?;
                f.SetWordWrapping(if wrap { DWRITE_WORD_WRAPPING_WRAP } else { DWRITE_WORD_WRAPPING_NO_WRAP })?;
                let sign = dw.CreateEllipsisTrimmingSign(&f)?;
                let trim = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                };
                f.SetTrimming(&trim, &sign)?;
                Ok(f)
            };
            let f_app = mk(11.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, false)?;
            let f_time = mk(11.0, DWRITE_FONT_WEIGHT_NORMAL, false)?;
            f_time.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
            let f_title = mk(a.title_size, DWRITE_FONT_WEIGHT_SEMI_BOLD, false)?;
            let f_body = mk(a.body_size, DWRITE_FONT_WEIGHT_NORMAL, true)?;
            let f_avatar = mk(15.0, DWRITE_FONT_WEIGHT_BOLD, false)?;
            f_avatar.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            f_avatar.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            let f_close = mk(11.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, false)?;
            f_close.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            f_close.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;

            Ok(Self { scale, _d2d: d2d, dw, rt, f_app, f_time, f_title, f_body, f_avatar, f_close })
        }
    }

    fn px(&self, v: f32) -> f32 {
        v * self.scale
    }

    fn pad(&self) -> f32 {
        self.px(12.0)
    }

    fn avatar(&self, cfg: &Config) -> f32 {
        if cfg.appearance.show_avatar { self.px(34.0) } else { 0.0 }
    }

    fn text_left(&self, cfg: &Config) -> f32 {
        let s = self.px(SHADOW);
        let av = self.avatar(cfg);
        s + self.pad() + if av > 0.0 { av + self.px(10.0) } else { 0.0 }
    }

    pub fn card_width(&self, cfg: &Config) -> f32 {
        self.px(cfg.appearance.width.max(220.0))
    }

    fn body_line_h(&self, cfg: &Config) -> f32 {
        self.px(cfg.appearance.body_size * 1.38)
    }

    fn body_lines(&self, cfg: &Config, notif: &Notif) -> u32 {
        if notif.body.trim().is_empty() || cfg.appearance.body_lines == 0 {
            return 0;
        }
        let w = self.text_width(cfg);
        let text = wide(&notif.body);
        let lines = unsafe {
            self.dw
                .CreateTextLayout(&text, &self.f_body, w, 10_000.0)
                .and_then(|l| {
                    let mut m = DWRITE_TEXT_METRICS::default();
                    l.GetMetrics(&mut m).map(|_| m.lineCount)
                })
                .unwrap_or(1)
        };
        lines.clamp(1, cfg.appearance.body_lines)
    }

    fn text_width(&self, cfg: &Config) -> f32 {
        let s = self.px(SHADOW);
        (s + self.card_width(cfg) - self.pad()) - self.text_left(cfg)
    }

    /// Height of the visible card (without the shadow margin).
    pub fn card_height(&self, cfg: &Config, notif: &Notif) -> f32 {
        let p = self.pad();
        let text_h = self.px(17.0) + self.px(cfg.appearance.title_size * 1.45)
            + self.body_lines(cfg, notif) as f32 * self.body_line_h(cfg);
        let prog = if cfg.appearance.show_progress { self.px(6.0) } else { 0.0 };
        (p * 2.0 + text_h + prog).max(p * 2.0 + self.avatar(cfg) + prog)
    }

    /// The little "x" button, in window coordinates.
    pub fn close_rect(&self, cfg: &Config) -> (f32, f32, f32, f32) {
        let s = self.px(SHADOW);
        let r = s + self.card_width(cfg) - self.pad() + self.px(3.0);
        let t = s + self.pad() - self.px(4.0);
        (r - self.px(20.0), t, r, t + self.px(20.0))
    }

    pub fn draw(&self, hdc: HDC, w: i32, h: i32, cfg: &Config, st: &DrawState) -> Result<()> {
        let a = &cfg.appearance;
        let s = self.px(SHADOW);
        let cw = self.card_width(cfg);
        let ch = h as f32 - s * 2.0;
        let p = self.pad();
        let radius = self.px(a.corner_radius).min(ch / 2.0);
        let card = rect(s, s, s + cw, s + ch);

        let bg = color(&a.background);
        let border = color(&a.border);
        let text = color(&a.text);
        let muted = color(&a.muted);
        let accent = {
            let list = if a.accents.is_empty() { vec!["#d1c3eb".to_string()] } else { a.accents.clone() };
            let hash = st.notif.app.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
            color(&list[(hash as usize) % list.len()])
        };

        unsafe {
            let rt = &self.rt;
            let bounds = RECT { left: 0, top: 0, right: w, bottom: h };
            rt.BindDC(hdc, &bounds)?;
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
            let brush = rt.CreateSolidColorBrush(&text, None)?;

            // soft shadow
            for i in 1..=6 {
                let e = i as f32 * self.px(1.5);
                brush.SetColor(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.028 });
                let rr = D2D1_ROUNDED_RECT {
                    rect: rect(card.left - e, card.top - e + self.px(2.0), card.right + e, card.bottom + e + self.px(2.0)),
                    radiusX: radius + e,
                    radiusY: radius + e,
                };
                rt.FillRoundedRectangle(&rr, &brush);
            }

            // card
            let rr = D2D1_ROUNDED_RECT { rect: card, radiusX: radius, radiusY: radius };
            brush.SetColor(&bg);
            rt.FillRoundedRectangle(&rr, &brush);
            if st.hover {
                brush.SetColor(&with_alpha(accent, 0.18));
                rt.FillRoundedRectangle(&rr, &brush);
            }
            let inset = D2D1_ROUNDED_RECT {
                rect: rect(card.left + 0.5, card.top + 0.5, card.right - 0.5, card.bottom - 0.5),
                radiusX: radius,
                radiusY: radius,
            };
            brush.SetColor(&border);
            rt.DrawRoundedRectangle(&inset, &brush, self.px(1.0), None);

            // avatar
            let av = self.avatar(cfg);
            if av > 0.0 {
                let cx = s + p + av / 2.0;
                let cy = s + p + av / 2.0;
                brush.SetColor(&accent);
                rt.FillEllipse(&D2D1_ELLIPSE { point: windows_numerics::Vector2 { x: cx, y: cy }, radiusX: av / 2.0, radiusY: av / 2.0 }, &brush);
                let letter: String = st.notif.app.chars().find(|c| c.is_alphanumeric()).unwrap_or('•').to_uppercase().collect();
                brush.SetColor(&text);
                rt.DrawText(&wide(&letter), &self.f_avatar, &rect(s + p, s + p, s + p + av, s + p + av), &brush, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
            }

            let x = self.text_left(cfg);
            let right = s + cw - p;
            let mut y = s + p - self.px(1.0);

            // app name + time / close button
            let (cl, ct, cr, cb) = self.close_rect(cfg);
            let header_right = if st.hover { cl - self.px(4.0) } else { right - self.px(44.0) };
            brush.SetColor(&muted);
            rt.DrawText(&wide(&st.notif.app), &self.f_app, &rect(x, y, header_right, y + self.px(17.0)), &brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
            if st.hover {
                if st.close_hover {
                    brush.SetColor(&with_alpha(accent, 0.9));
                    let r = (cr - cl) / 2.0;
                    rt.FillEllipse(&D2D1_ELLIPSE { point: windows_numerics::Vector2 { x: cl + r, y: ct + r }, radiusX: r, radiusY: r }, &brush);
                }
                brush.SetColor(&text);
                rt.DrawText(&wide("✕"), &self.f_close, &rect(cl, ct, cr, cb), &brush, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
            } else if a.show_time {
                rt.DrawText(&wide(st.time), &self.f_time, &rect(right - self.px(44.0), y, right, y + self.px(17.0)), &brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
            }
            y += self.px(17.0);

            // title
            let th = self.px(a.title_size * 1.45);
            brush.SetColor(&text);
            rt.DrawText(&wide(&st.notif.title), &self.f_title, &rect(x, y, right, y + th), &brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
            y += th;

            // body
            let lines = self.body_lines(cfg, st.notif);
            if lines > 0 {
                let bh = lines as f32 * self.body_line_h(cfg);
                brush.SetColor(&with_alpha(text, 0.85));
                rt.DrawText(&wide(&st.notif.body), &self.f_body, &rect(x, y, right, y + bh), &brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
            }

            // time-left bar
            if a.show_progress {
                let bh = self.px(3.0);
                let l = s + radius.max(p);
                let r = s + cw - radius.max(p);
                let b = s + ch - self.px(5.0);
                let track = D2D1_ROUNDED_RECT { rect: rect(l, b - bh, r, b), radiusX: bh / 2.0, radiusY: bh / 2.0 };
                brush.SetColor(&with_alpha(muted, 0.15));
                rt.FillRoundedRectangle(&track, &brush);
                let fill_r = l + (r - l) * st.progress.clamp(0.0, 1.0);
                if fill_r > l + bh {
                    let fill = D2D1_ROUNDED_RECT { rect: rect(l, b - bh, fill_r, b), radiusX: bh / 2.0, radiusY: bh / 2.0 };
                    brush.SetColor(&accent);
                    rt.FillRoundedRectangle(&fill, &brush);
                }
            }

            rt.EndDraw(None, None)?;
        }
        Ok(())
    }
}
