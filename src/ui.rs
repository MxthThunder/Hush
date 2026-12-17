//! A tiny custom-drawn UI toolkit for the tray menu and the settings window.
//! Everything is drawn each frame (immediate mode): widgets draw themselves
//! and record a hit area with the action they trigger.

use std::collections::HashMap;

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::PCWSTR;
use windows_numerics::Matrix3x2;

use crate::render::{color, mix, rect, rgba, with_alpha, Align, Gfx};

pub const UI_FONT: &str = "Segoe UI Variable Text";

// -------------------------------------------------------------------- theme

pub struct Theme {
    pub bg: D2D1_COLOR_F,
    pub surface: D2D1_COLOR_F,
    pub ink: D2D1_COLOR_F,
    pub muted: D2D1_COLOR_F,
    pub line: D2D1_COLOR_F,
    pub pink: D2D1_COLOR_F,
    pub peri: D2D1_COLOR_F,
    pub sky: D2D1_COLOR_F,
    pub mauve: D2D1_COLOR_F,
    pub lav: D2D1_COLOR_F,
    pub blush: D2D1_COLOR_F,
}

pub fn theme() -> Theme {
    Theme {
        bg: color("#fbf7fdfa"),
        surface: color("#ffffff"),
        ink: color("#2a2233"),
        muted: color("#7a6c84"),
        line: color("#ece4f0"),
        pink: color("#f7b9d3"),
        peri: color("#d1c3eb"),
        sky: color("#bfe3f8"),
        mauve: color("#dab9d6"),
        lav: color("#f3dff2"),
        blush: color("#fdd0df"),
    }
}

// -------------------------------------------------------------------- actions

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Flag {
    Enabled,
    HideBanners,
    Startup,
    Avatar,
    Icons,
    Progress,
    Time,
    Shadow,
    OpenOnClick,
    RemoveOnDismiss,
    FollowDnd,
    Photos,
    PhotosOnline,
    OtpCopy,
    Shortcuts,
    UpdateCheck,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Num {
    Width,
    Radius,
    TitleSize,
    BodySize,
    BodyLines,
    Duration,
    MaxVisible,
    Margin,
    Gap,
    Speed,
    Opacity,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Act {
    None,
    Close,
    Minimize,
    Pin,
    DragWindow,
    Tab(u8),
    Toggle(Flag),
    Slider(Num),
    Position(u8),
    Skin(usize),
    SaveSkin,
    DeleteSkin(usize),
    OpenSkins,
    Layout(u8),
    Font(i32),
    Color(u8, String),
    Palette(usize),
    Anim(u8),
    Sound(u8),
    CycleSound,
    RuleMute(String),
    RuleAccent(String),
    RuleDuration(String),
    Test,
    OpenSettings,
    OpenToml,
    Reload,
    OpenGithub,
    OpenUpdate,
    OpenWinSettings,
    Reset,
    Quit,
    Replay,
}

pub struct Hit {
    pub r: D2D_RECT_F,
    pub act: Act,
    /// for sliders: track left/right in logical px
    pub track: Option<(f32, f32)>,
}

// -------------------------------------------------------------------- panel window

/// A layered popup window with its own 32-bit bitmap.
pub struct Panel {
    pub hwnd: HWND,
    bits: *mut core::ffi::c_void,
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    pub w: i32,
    pub h: i32,
    pub x: i32,
    pub y: i32,
}

impl Panel {
    pub fn new(ex: WINDOW_EX_STYLE, title: PCWSTR, x: i32, y: i32, w: i32, h: i32) -> Option<Panel> {
        unsafe {
            let inst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | ex,
                windows::core::w!("hush.panel"),
                title,
                WS_POPUP,
                x,
                y,
                w,
                h,
                None,
                None,
                Some(inst),
                None,
            )
            .ok()?;
            let mut p = Panel { hwnd, bits: std::ptr::null_mut(), dc: HDC::default(), bmp: HBITMAP::default(), old: HGDIOBJ::default(), w: 0, h: 0, x, y };
            p.alloc(w, h);
            Some(p)
        }
    }

    fn alloc(&mut self, w: i32, h: i32) {
        unsafe {
            self.free();
            let screen = GetDC(None);
            self.dc = CreateCompatibleDC(Some(screen));
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            self.bmp = CreateDIBSection(Some(self.dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0).unwrap_or_default();
            self.bits = bits;
            self.old = SelectObject(self.dc, self.bmp.into());
            ReleaseDC(None, screen);
            self.w = w;
            self.h = h;
        }
    }

    fn free(&mut self) {
        unsafe {
            if !self.dc.is_invalid() {
                SelectObject(self.dc, self.old);
                let _ = DeleteObject(self.bmp.into());
                let _ = DeleteDC(self.dc);
                self.dc = HDC::default();
            }
        }
    }

    pub fn resize(&mut self, w: i32, h: i32) {
        if w != self.w || h != self.h {
            self.alloc(w, h);
        }
    }

    pub fn dc(&self) -> HDC {
        self.dc
    }

    /// The bitmap's pixels (premultiplied BGRA, top-down).
    pub fn pixels(&self) -> &[u8] {
        if self.bits.is_null() {
            return &[];
        }
        unsafe { std::slice::from_raw_parts(self.bits as *const u8, (self.w * self.h * 4) as usize) }
    }

    /// Copies the bitmap to the screen at (x, y) with an overall opacity.
    pub fn present(&self, x: i32, y: i32, alpha: f32) {
        unsafe {
            let dst = POINT { x, y };
            let size = SIZE { cx: self.w, cy: self.h };
            let src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: (alpha.clamp(0.0, 1.0) * 255.0) as u8,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let _ = UpdateLayeredWindow(self.hwnd, None, Some(&dst), Some(&size), Some(self.dc), Some(&src), COLORREF(0), Some(&blend), ULW_ALPHA);
        }
    }

    /// Current window position (it may have been dragged).
    pub fn pos(&self) -> (i32, i32) {
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(self.hwnd, &mut r);
        }
        (r.left, r.top)
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        self.free();
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

// -------------------------------------------------------------------- drawing context

pub struct Ui<'a> {
    pub g: &'a Gfx,
    pub b: ID2D1SolidColorBrush,
    pub t: Theme,
    pub mouse: (f32, f32),
    pub hits: Vec<Hit>,
    pub anims: &'a mut HashMap<String, f32>,
    pub animating: bool,
    pub clip: Option<D2D_RECT_F>,
    pub base: Matrix3x2,
}

fn inside(r: &D2D_RECT_F, p: (f32, f32)) -> bool {
    p.0 >= r.left && p.0 < r.right && p.1 >= r.top && p.1 < r.bottom
}

impl<'a> Ui<'a> {
    pub fn new(g: &'a Gfx, b: ID2D1SolidColorBrush, mouse: (f32, f32), anims: &'a mut HashMap<String, f32>) -> Self {
        let base = Matrix3x2::scale(g.scale, g.scale);
        g.set_transform(&base);
        Ui { g, b, t: theme(), mouse, hits: Vec::new(), anims, animating: false, clip: None, base }
    }

    pub fn hot(&self, r: &D2D_RECT_F) -> bool {
        inside(r, self.mouse) && self.clip.map(|c| inside(&c, self.mouse)).unwrap_or(true)
    }

    pub fn hit(&mut self, r: D2D_RECT_F, act: Act) {
        let r = match self.clip {
            Some(c) => rect(r.left.max(c.left), r.top.max(c.top), r.right.min(c.right), r.bottom.min(c.bottom)),
            None => r,
        };
        if r.right > r.left && r.bottom > r.top {
            self.hits.push(Hit { r, act, track: None });
        }
    }

    pub fn begin_clip(&mut self, r: D2D_RECT_F) {
        self.g.push_clip(r);
        self.clip = Some(r);
    }

    pub fn end_clip(&mut self) {
        self.g.pop_clip();
        self.clip = None;
    }

    /// Smoothly moves a stored value toward `target` (for knobs and highlights).
    pub fn ease(&mut self, key: &str, target: f32) -> f32 {
        let v = self.anims.entry(key.to_string()).or_insert(target);
        let nv = *v + (target - *v) * 0.35;
        *v = if (nv - target).abs() < 0.004 { target } else { nv };
        if *v != target {
            self.animating = true;
        }
        *v
    }

    pub fn text(&self, s: &str, x: f32, y: f32, w: f32, h: f32, size: f32, weight: i32, c: D2D1_COLOR_F, align: Align) {
        let f = self.g.fmt(UI_FONT, size, weight, false, align, true);
        self.g.text(&self.b, s, &f, rect(x, y, x + w, y + h), c);
    }

    pub fn wrap_text(&self, s: &str, x: f32, y: f32, w: f32, h: f32, size: f32, c: D2D1_COLOR_F) {
        let f = self.g.fmt(UI_FONT, size, 400, true, Align::Left, false);
        self.g.text(&self.b, s, &f, rect(x, y, x + w, y + h), c);
    }

    pub fn section(&self, s: &str, x: f32, y: f32, w: f32) {
        self.text(&s.to_uppercase(), x, y, w, 16.0, 10.5, 700, self.t.muted, Align::Left);
    }

    pub fn boxr(&self, r: D2D_RECT_F, radius: f32, fill: D2D1_COLOR_F, border: Option<D2D1_COLOR_F>) {
        self.g.fill_round(&self.b, r, radius, fill);
        if let Some(bc) = border {
            self.g.stroke_round(&self.b, r, radius, bc, 1.0);
        }
    }

    /// Pill-shaped switch, 40 x 22.
    pub fn switch(&mut self, key: &str, x: f32, y: f32, on: bool) {
        let k = self.ease(key, if on { 1.0 } else { 0.0 });
        let track = rect(x, y, x + 40.0, y + 22.0);
        let off = self.t.line;
        let onc = mix(self.t.pink, self.t.peri, 0.35);
        self.boxr(track, 11.0, mix(off, onc, k), Some(mix(color("#dcd0e3"), self.t.mauve, k)));
        let cx = x + 11.0 + k * 18.0;
        self.g.circle(&self.b, cx, y + 11.0 + 0.6, 8.0, rgba(0.0, 0.0, 0.0, 0.08));
        self.g.circle(&self.b, cx, y + 11.0, 8.0, self.t.surface);
    }

    /// A row with a label (and optional hint) and a switch on the right; the
    /// whole row is clickable.
    pub fn toggle_row(&mut self, label: &str, hint: &str, flag: Flag, on: bool, x: f32, y: f32, w: f32, h: f32) {
        let r = rect(x, y, x + w, y + h);
        let hot = self.hot(&r);
        let glow = self.ease(&format!("row:{flag:?}:{x}:{y}"), if hot { 1.0 } else { 0.0 });
        self.boxr(r, 10.0, mix(self.t.surface, self.t.lav, glow * 0.7), Some(self.t.line));
        if hint.is_empty() {
            self.text(label, x + 12.0, y, w - 64.0, h, 12.5, 500, self.t.ink, Align::Left);
        } else {
            self.text(label, x + 12.0, y + 5.0, w - 64.0, h / 2.0 - 2.0, 12.5, 500, self.t.ink, Align::Left);
            self.text(hint, x + 12.0, y + h / 2.0 - 2.0, w - 64.0, h / 2.0 - 3.0, 10.5, 400, self.t.muted, Align::Left);
        }
        self.switch(&format!("sw:{flag:?}"), x + w - 52.0, y + (h - 22.0) / 2.0, on);
        self.hit(r, Act::Toggle(flag));
    }

    /// Labelled slider. `value` is shown with `label_value`.
    pub fn slider(&mut self, num: Num, label: &str, label_value: &str, frac: f32, x: f32, y: f32, w: f32) {
        self.text(label, x, y, w * 0.6, 18.0, 12.0, 500, self.t.ink, Align::Left);
        let vw = 80.0;
        let chip = rect(x + w - vw, y, x + w, y + 18.0);
        self.text(label_value, chip.left, chip.top, vw, 18.0, 11.5, 600, self.t.muted, Align::Right);
        let ty = y + 28.0;
        let (l, r) = (x + 8.0, x + w - 8.0);
        let area = rect(x, y + 18.0, x + w, y + 40.0);
        let hot = self.hot(&area);
        let f = self.ease(&format!("sl:{num:?}"), frac.clamp(0.0, 1.0));
        self.boxr(rect(l, ty - 3.0, r, ty + 3.0), 3.0, self.t.line, None);
        let fx = l + (r - l) * f;
        self.g.gradient_round(rect(l, ty - 3.0, fx.max(l + 6.0), ty + 3.0), 3.0, &[self.t.pink, self.t.peri, self.t.sky]);
        let kr = if hot { 9.0 } else { 8.0 };
        self.g.circle(&self.b, fx, ty + 1.0, kr, rgba(0.0, 0.0, 0.0, 0.10));
        self.g.circle(&self.b, fx, ty, kr, self.t.surface);
        self.g.ring(&self.b, fx, ty, kr - 0.5, self.t.mauve, 1.5);
        let r2 = match self.clip {
            Some(c) => rect(area.left, area.top.max(c.top), area.right, area.bottom.min(c.bottom)),
            None => area,
        };
        if r2.bottom > r2.top {
            self.hits.push(Hit { r: r2, act: Act::Slider(num), track: Some((l, r)) });
        }
    }

    /// Boxy segmented control.
    pub fn segmented(&mut self, key: &str, items: &[&str], selected: usize, x: f32, y: f32, w: f32, act: impl Fn(usize) -> Act) {
        let h = 32.0;
        self.boxr(rect(x, y, x + w, y + h), 10.0, self.t.surface, Some(self.t.line));
        let n = items.len().max(1) as f32;
        let iw = (w - 6.0) / n;
        let pos = self.ease(&format!("seg:{key}"), selected as f32);
        let sx = x + 3.0 + pos * iw;
        self.g.gradient_round(rect(sx, y + 3.0, sx + iw, y + h - 3.0), 8.0, &[self.t.blush, self.t.lav]);
        self.g.stroke_round(&self.b, rect(sx, y + 3.0, sx + iw, y + h - 3.0), 8.0, self.t.mauve, 1.0);
        for (i, it) in items.iter().enumerate() {
            let ix = x + 3.0 + i as f32 * iw;
            let r = rect(ix, y, ix + iw, y + h);
            let hot = self.hot(&r) && i != selected;
            let c = if i == selected { self.t.ink } else if hot { self.t.ink } else { self.t.muted };
            self.text(it, ix, y, iw, h, 11.5, if i == selected { 650 } else { 500 }, c, Align::Center);
            self.hit(r, act(i));
        }
    }

    /// Boxy button. `style`: 0 = soft, 1 = primary (gradient), 2 = danger.
    pub fn button(&mut self, label: &str, act: Act, x: f32, y: f32, w: f32, h: f32, style: u8) {
        let r = rect(x, y, x + w, y + h);
        let hot = self.hot(&r);
        let k = self.ease(&format!("btn:{label}:{x}:{y}"), if hot { 1.0 } else { 0.0 });
        match style {
            1 => {
                self.g.gradient_round(r, 10.0, &[mix(self.t.pink, self.t.blush, 0.3 - k * 0.3), self.t.peri, mix(self.t.sky, self.t.peri, k * 0.3)]);
                self.g.stroke_round(&self.b, r, 10.0, with_alpha(self.t.mauve, 0.8), 1.0);
            }
            2 => self.boxr(r, 10.0, mix(color("#fff4f8"), self.t.blush, k), Some(self.t.pink)),
            _ => self.boxr(r, 10.0, mix(self.t.surface, self.t.lav, k), Some(self.t.line)),
        }
        self.text(label, x, y, w, h, 12.0, 600, self.t.ink, Align::Center);
        self.hit(r, act);
    }

    /// Round colour swatch.
    pub fn swatch(&mut self, c: D2D1_COLOR_F, selected: bool, act: Act, cx: f32, cy: f32, rad: f32) {
        let r = rect(cx - rad - 2.0, cy - rad - 2.0, cx + rad + 2.0, cy + rad + 2.0);
        let hot = self.hot(&r);
        let grow = if hot { 1.5 } else { 0.0 };
        if selected {
            self.g.ring(&self.b, cx, cy, rad + 3.5, self.t.ink, 1.6);
        }
        // checkerboard hint for see-through colours
        if c.a < 0.98 {
            self.g.circle(&self.b, cx, cy, rad + grow, color("#e6e0ea"));
        }
        self.g.circle(&self.b, cx, cy, rad + grow, c);
        self.g.ring(&self.b, cx, cy, rad + grow, rgba(0.0, 0.0, 0.0, 0.12), 1.0);
        self.hit(r, act);
    }

    /// A little "screen" with 9 spots to pick where cards appear.
    pub fn position_picker(&mut self, pos: &str, x: f32, y: f32, w: f32, h: f32) {
        let scr = rect(x, y, x + w, y + h);
        self.g.gradient_round(scr, 10.0, &[self.t.lav, self.t.sky]);
        self.g.stroke_round(&self.b, scr, 10.0, self.t.mauve, 1.0);
        // taskbar
        self.boxr(rect(x + 6.0, y + h - 8.0, x + w - 6.0, y + h - 4.0), 2.0, with_alpha(self.t.surface, 0.9), None);
        let inner_t = y + 6.0;
        let inner_b = y + h - 11.0;
        let cw = (w * 0.27).max(14.0);
        let chh = ((inner_b - inner_t) * 0.24).max(6.0);
        for (i, n) in crate::config::POSITIONS.iter().enumerate() {
            let col = (i % 3) as f32;
            let row = (i / 3) as f32;
            let cx = x + 6.0 + col * ((w - 12.0 - cw) / 2.0);
            let cy = inner_t + row * ((inner_b - inner_t - chh) / 2.0);
            let r = rect(cx, cy, cx + cw, cy + chh);
            let sel = *n == pos;
            let hr = rect(x + col * w / 3.0, y + row * h / 3.0, x + (col + 1.0) * w / 3.0, y + (row + 1.0) * h / 3.0);
            let hot = self.hot(&hr);
            let fill = if sel { self.t.surface } else if hot { with_alpha(self.t.surface, 0.75) } else { with_alpha(self.t.surface, 0.3) };
            self.boxr(r, (chh / 2.0).min(4.0), fill, if sel { Some(self.t.ink) } else if hot { Some(self.t.mauve) } else { None });
            if sel && cw > 20.0 {
                let d = (chh * 0.22).min(2.8);
                self.g.circle(&self.b, cx + 4.0 + d, cy + chh / 2.0, d, self.t.pink);
                self.boxr(rect(cx + 6.0 + d * 2.0, cy + chh / 2.0 - 1.2, cx + cw - 4.0, cy + chh / 2.0 + 1.2), 1.2, self.t.peri, None);
            }
            self.hit(hr, Act::Position(i as u8));
        }
    }

    pub fn shadowed_panel(&self, r: D2D_RECT_F, radius: f32) {
        // drawn in logical units; shadow() scales by gfx.scale so undo that
        for i in 1..=7 {
            let e = i as f32 * 1.6;
            self.g.fill_round(&self.b, rect(r.left - e, r.top - e + 2.5, r.right + e, r.bottom + e + 2.5), radius + e, rgba(0.15, 0.05, 0.2, 0.022));
        }
        self.boxr(r, radius, self.t.bg, Some(color("#e7dcee")));
    }
}

/// Finds the hit under a point (last drawn wins).
pub fn hit_at(hits: &[Hit], p: (f32, f32)) -> Option<&Hit> {
    hits.iter().rev().find(|h| inside(&h.r, p))
}
