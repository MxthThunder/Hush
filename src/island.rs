//! The island: a small pill at the top of the screen with what's playing.
//!
//! It's built to stay out of the way:
//! - the small pill lets clicks through to whatever is under it, so tabs and
//!   title bars still work. It only opens (and takes clicks) once the mouse
//!   rests on it for a moment.
//! - it hides in full-screen games, videos and presentations, and tucks
//!   away a few seconds after the music is paused.
//! - × (or a right-click) hides it until the next song.
//!
//! What it shows is a `Content`, so other live things (a call, next) can use
//! the same island.

use std::time::{Duration, Instant};

use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::listener::{Icon, Notif};
use crate::media::{self, Cmd, NowPlaying};
use std::sync::Arc;
use crate::render::{color, mix, rect, rgba, with_alpha, Align, Gfx};
use crate::with_app;

/// shadow room around the pill (logical px)
const M: f32 = 14.0;
const COMPACT_H: f32 = 36.0;
const EXP_W: f32 = 372.0;
const EXP_H: f32 = 112.0;
/// how long the mouse has to rest on the small pill before it opens
const REST: Duration = Duration::from_millis(350);
/// distance from the top of the screen (logical px)
const TOP_GAP: f32 = 6.0;

pub const ISLAND_TIMER_ID: usize = 4;

type Colour = windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

/// What the island is showing.
#[derive(Clone)]
pub enum Content {
    Media(NowPlaying),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum CallState {
    Ringing,
    /// Answer / Decline pressed, waiting to hear it went through
    Pressing(bool),
    Answered,
    Declined,
    /// the ring stopped without Hush pressing anything
    Ended,
    /// Hush couldn't find the buttons
    Failed,
}

/// An incoming call (from its notification).
#[derive(Clone)]
pub struct Call {
    pub id: u32,
    pub app: String,
    pub name: String,
    pub detail: String,
    /// the notification's own text, to find it again in Windows
    title: String,
    body: String,
    pic: Option<Arc<Icon>>,
    pub state: CallState,
    since: Instant,
    state_since: Instant,
    /// rings in the app's own window (WhatsApp) rather than a notification
    window: Option<isize>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hot {
    Shuffle,
    Repeat,
    /// the length / time-left label (click to switch)
    Time,
    Answer,
    Decline,
    None,
    Prev,
    Play,
    Next,
    Close,
    Seek,
    Open,
}

pub struct Island {
    hwnd: HWND,
    mem_dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    /// the bitmap's pixels (for --shots)
    bits: *mut core::ffi::c_void,
    /// window size, physical px
    w: i32,
    h: i32,
    content: Option<Content>,
    /// key of the song × was pressed on (hidden until the song changes)
    dismissed: Option<String>,
    /// when the music was paused (to tuck away after a while)
    paused_since: Option<Instant>,
    fullscreen: bool,
    fullscreen_checked: Instant,
    /// eased 0..1: how visible, how open
    shown: f32,
    open: f32,
    /// eased width of the small pill (logical px)
    compact_w: f32,
    rest_since: Option<Instant>,
    /// the mouse is over the open island (it takes clicks while this is so)
    over: bool,
    clickable: bool,
    hot: Hot,
    born: Instant,
    last_tick: Instant,
    timer_ms: u32,
    /// shown by "Show a sample" in Customise for a few seconds
    sample_until: Option<Instant>,
    /// the player went away: fade out, then forget the song
    gone: bool,
    /// a ringing call takes over the island until it's dealt with
    call: Option<Call>,
    /// the cover's colour, worked out once per song
    tint: Option<Colour>,
    tint_key: String,
    /// eased: glow while playing, 1 -> 0 as a new song's title slides in
    glow: f32,
    swap: f32,
    /// the small cover's turn, in degrees
    spin: f32,
    /// show time left instead of the length
    show_left: bool,
    /// mouse wheel turns not yet used for seeking
    wheel: i32,
    /// opened by the keyboard shortcut: stays open until this (longer while
    /// the mouse is on it), even if it had tucked away
    peek_until: Option<Instant>,
}

impl Island {
    pub fn new(gfx: &Gfx) -> Option<Self> {
        let s = gfx.scale;
        let (w, h) = (((EXP_W + M * 2.0) * s).ceil() as i32, ((EXP_H + M * 2.0) * s).ceil() as i32);
        unsafe {
            let inst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
                w!("hush.island"),
                w!("Hush now playing"),
                WS_POPUP,
                0,
                0,
                w,
                h,
                None,
                None,
                Some(inst),
                None,
            )
            .ok()?;
            let screen = GetDC(None);
            let mem_dc = CreateCompatibleDC(Some(screen));
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bmp = CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0).unwrap_or_default();
            let old = SelectObject(mem_dc, bmp.into());
            ReleaseDC(None, screen);
            Some(Self {
                hwnd,
                mem_dc,
                bmp,
                old,
                bits,
                w,
                h,
                content: None,
                dismissed: None,
                paused_since: None,
                fullscreen: false,
                fullscreen_checked: Instant::now() - Duration::from_secs(5),
                shown: 0.0,
                open: 0.0,
                compact_w: 220.0,
                rest_since: None,
                over: false,
                clickable: false,
                hot: Hot::None,
                born: Instant::now(),
                last_tick: Instant::now(),
                timer_ms: 0,
                sample_until: None,
                gone: false,
                call: None,
                tint: None,
                tint_key: String::new(),
                glow: 0.0,
                swap: 0.0,
                spin: 0.0,
                show_left: false,
                wheel: 0,
                peek_until: None,
            })
        }
    }

    pub fn destroy(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), ISLAND_TIMER_ID);
            SelectObject(self.mem_dc, self.old);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.mem_dc);
            let _ = DestroyWindow(self.hwnd);
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    fn key(&self) -> Option<String> {
        self.content.as_ref().map(|Content::Media(np)| np.key())
    }

    /// New reading from media.rs (or none).
    pub fn set_media(&mut self, np: Option<NowPlaying>) {
        if self.sample_until.is_some_and(|t| Instant::now() < t) {
            return;
        }
        self.sample_until = None;
        let was_playing = matches!(&self.content, Some(Content::Media(n)) if n.playing);
        let old_key = self.key();
        match np {
            Some(n) => {
                if old_key.as_deref() != Some(&n.key()) && self.dismissed.as_deref() != Some(&n.key()) {
                    // a new song brings a dismissed island back
                    self.dismissed = None;
                }
                if old_key.is_some() && old_key.as_deref() != Some(&n.key()) {
                    self.swap = 1.0;
                }
                if self.tint_key != n.key() || (self.tint.is_none() && n.art.is_some()) {
                    self.tint_key = n.key();
                    self.tint = n.art.as_deref().and_then(cover_colour);
                }
                if n.playing {
                    self.paused_since = None;
                } else if was_playing || self.paused_since.is_none() {
                    self.paused_since = Some(Instant::now());
                }
                self.content = Some(Content::Media(n));
                self.gone = false;
            }
            None => {
                if self.shown < 0.01 {
                    self.content = None;
                } else {
                    self.gone = true;
                }
            }
        }
        self.wake(33);
    }

    /// An incoming call: it takes over the island, opened, until answered,
    /// declined or it stops ringing.
    pub fn set_call(&mut self, n: &Notif) {
        let (name, detail) = call_text(&n.title, &n.body);
        self.call = Some(Call {
            id: n.id,
            app: n.app.clone(),
            name,
            detail,
            title: n.title.clone(),
            body: n.body.clone(),
            pic: n.photo.clone().or_else(|| n.icon.clone()),
            state: CallState::Ringing,
            since: Instant::now(),
            state_since: Instant::now(),
            window: None,
        });
        crate::log(&format!("call: ringing ({})", n.app));
        self.wake(33);
    }

    /// For --shots: draws the island fully shown (and open, if `open`) and
    /// returns its size and pixels (premultiplied BGRA).
    pub fn shot(&mut self, gfx: &Gfx, cfg: &crate::config::Config, open: f32) -> (i32, i32, Vec<u8>) {
        self.shown = 1.0;
        self.open = open;
        self.glow = 1.0;
        self.swap = 0.0;
        self.compact_w = self.compact_width(gfx, cfg);
        self.draw(gfx, cfg, (0, 0));
        let n = (self.w * self.h * 4) as usize;
        let px = if self.bits.is_null() { vec![0; n] } else { unsafe { std::slice::from_raw_parts(self.bits as *const u8, n).to_vec() } };
        (self.w, self.h, px)
    }

    /// A call ringing in an app's own window (see callwin.rs).
    pub fn set_window_call(&mut self, r: &crate::callwin::Ring) {
        // already ringing for this call (from its notification or this window)
        if self.call.as_ref().is_some_and(|c| c.state == CallState::Ringing && (c.window == Some(r.hwnd) || c.app.eq_ignore_ascii_case(&r.app))) {
            return;
        }
        self.call = Some(Call {
            id: u32::MAX,
            app: r.app.clone(),
            name: r.title.clone(),
            detail: r.body.clone(),
            title: r.title.clone(),
            body: r.body.clone(),
            pic: None,
            state: CallState::Ringing,
            since: Instant::now(),
            state_since: Instant::now(),
            window: Some(r.hwnd),
        });
        self.dismissed = None;
        self.wake(33);
    }

    /// A made-up call, to see how one looks.
    pub fn show_sample_call(&mut self) {
        let n = Notif { id: 0, app: "WhatsApp".into(), aumid: String::new(), title: "Lianna".into(), body: "Incoming voice call".into(), icon: None, photo: None };
        self.set_call(&n);
    }

    /// The sender's photo arrived after the call started ringing.
    pub fn call_photo(&mut self, id: u32, p: Arc<Icon>) {
        if let Some(c) = self.call.as_mut().filter(|c| c.id == id) {
            c.pic = Some(p);
        }
    }

    /// reply.rs pressed (or couldn't press) Answer / Decline.
    pub fn call_done(&mut self, ok: bool, answer: bool) {
        if let Some(c) = self.call.as_mut() {
            c.state = match (ok, answer) {
                (true, true) => CallState::Answered,
                (true, false) => CallState::Declined,
                _ => CallState::Failed,
            };
            c.state_since = Instant::now();
            if !ok {
                // let the person use Windows' own call banner instead
                crate::banner::restore();
            }
        }
        self.wake(33);
    }

    fn press(&mut self, answer: bool) {
        let Some(c) = self.call.as_mut() else { return };
        if c.state != CallState::Ringing {
            return;
        }
        c.state = CallState::Pressing(answer);
        c.state_since = Instant::now();
        if c.id == 0 {
            // the sample call: nothing to press, just show how it goes
            c.state = if answer { CallState::Answered } else { CallState::Declined };
            self.wake(33);
            return;
        }
        let main = crate::MAIN_HWND.load(std::sync::atomic::Ordering::Relaxed);
        match c.window {
            Some(w) => crate::callwin::press(w, answer, main),
            None => crate::reply::call_button(c.title.clone(), c.body.clone(), answer, main),
        }
        self.wake(33);
    }

    /// Ringing stopped, a result has been shown long enough, or it timed out.
    fn call_step(&mut self) {
        let Some(c) = self.call.as_mut() else { return };
        let age = c.state_since.elapsed();
        match c.state {
            CallState::Ringing => {
                // its notification (or ringing window) went away: answered
                // elsewhere, missed, or hung up
                let gone = match c.window {
                    Some(w) => crate::callwin::ringing().map(|r| r.hwnd) != Some(w),
                    None => c.id != 0 && c.since.elapsed() > Duration::from_millis(1500) && !crate::listener::is_live(c.id),
                };
                if gone || c.since.elapsed() > Duration::from_secs(if c.id == 0 { 20 } else { 90 }) {
                    c.state = CallState::Ended;
                    c.state_since = Instant::now();
                }
            }
            CallState::Pressing(_) if age > Duration::from_secs(8) => {
                c.state = CallState::Failed;
                c.state_since = Instant::now();
            }
            CallState::Answered | CallState::Declined | CallState::Ended if age > Duration::from_millis(2200) => self.call = None,
            CallState::Failed if age > Duration::from_millis(4000) => self.call = None,
            _ => {}
        }
    }

    /// A made-up song, so the island can be tried without music playing.
    pub fn show_sample(&mut self) {
        let np = NowPlaying {
            app_id: "hush.sample".into(),
            source: media::Source::Spotify,
            app: "Spotify".into(),
            title: "Golden hour on the terrace".into(),
            artist: "Lianna".into(),
            playing: true,
            position: 41.0,
            duration: 214.0,
            at: Instant::now(),
            art: Some(Arc::new(sample_cover())),
            shuffle: Some(false),
            repeat: Some(2),
        };
        self.tint_key = np.key();
        self.tint = np.art.as_deref().and_then(cover_colour);
        self.dismissed = None;
        self.paused_since = None;
        self.gone = false;
        self.content = Some(Content::Media(np));
        self.sample_until = Some(Instant::now() + Duration::from_secs(8));
        self.wake(33);
    }

    /// Should it be on screen?
    fn wanted(&self, cfg: &crate::config::Config) -> bool {
        if self.call.is_some() {
            return cfg.island.enabled;
        }
        let Some(key) = self.key() else { return false };
        if !cfg.island.enabled || self.gone || self.dismissed.as_deref() == Some(&key) {
            return false;
        }
        if self.sample_until.is_some_and(|t| Instant::now() < t) || self.peeking() {
            return true;
        }
        if cfg.island.hide_fullscreen && self.fullscreen {
            return false;
        }
        let hide = cfg.island.hide_paused_secs;
        let paused_long = self.paused_since.is_some_and(|t| hide > 0.0 && t.elapsed().as_secs_f32() > hide);
        !paused_long || self.over
    }

    /// Is it showing (for the cards to make room)? Returns its column
    /// (0 left, 1 centre, 2 right) and the room it takes (logical px).
    pub fn reserved(&self, cfg: &crate::config::Config) -> Option<(u8, f32)> {
        if !self.wanted(cfg) {
            return None;
        }
        let col = match cfg.island.position.as_str() {
            "top-left" => 0,
            "top-right" => 2,
            _ => 1,
        };
        let tall = if self.call.is_some() { EXP_H } else { COMPACT_H };
        Some((col, TOP_GAP + tall + 8.0))
    }

    /// Starts (or speeds up) the island's own timer.
    fn wake(&mut self, ms: u32) {
        if self.timer_ms != ms {
            unsafe {
                SetTimer(Some(self.hwnd), ISLAND_TIMER_ID, ms, None);
            }
            self.timer_ms = ms;
            self.last_tick = Instant::now();
        }
    }

    fn sleep(&mut self) {
        if self.timer_ms != 0 {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), ISLAND_TIMER_ID);
            }
            self.timer_ms = 0;
        }
    }

    /// The pill's rectangle inside the window (logical px), for this much open.
    fn pill(&self, cfg: &crate::config::Config, open: f32) -> D2D_RECT_F {
        let ww = EXP_W + M * 2.0;
        let pw = self.compact_w + (EXP_W - self.compact_w) * open;
        let ph = COMPACT_H + (EXP_H - COMPACT_H) * open;
        let left = match cfg.island.position.as_str() {
            "top-left" => M,
            "top-right" => ww - M - pw,
            _ => (ww - pw) / 2.0,
        };
        rect(left, M, left + pw, M + ph)
    }

    /// Window position on screen (physical px).
    fn place(&self, cfg: &crate::config::Config, work: &RECT, scale: f32) -> (i32, i32) {
        let ww = self.w;
        let x = match cfg.island.position.as_str() {
            "top-left" => work.left + ((10.0 - M) * scale) as i32,
            "top-right" => work.right - ww - ((10.0 - M) * scale) as i32,
            _ => (work.left + work.right) / 2 - ww / 2,
        };
        // the pill's top sits TOP_GAP below the top of the screen
        let y = work.top + ((TOP_GAP - M) * scale) as i32;
        (x, y)
    }

    /// One animation step: called by the island timer.
    pub fn tick(&mut self, gfx: &Gfx, cfg: &crate::config::Config, work: &RECT) -> bool {
        let now = Instant::now();
        let dt = (now - self.last_tick).as_secs_f32().min(0.1);
        self.last_tick = now;
        if now.duration_since(self.fullscreen_checked) > Duration::from_millis(800) {
            self.fullscreen_checked = now;
            let q = unsafe { SHQueryUserNotificationState() }.ok();
            self.fullscreen = matches!(q, Some(s) if s == QUNS_RUNNING_D3D_FULL_SCREEN || s == QUNS_PRESENTATION_MODE || s == QUNS_BUSY);
        }
        if self.sample_until.is_some_and(|t| now >= t) {
            self.sample_until = None;
            self.set_media(media::current());
        }
        self.call_step();
        let calling = self.call.is_some();

        // is the mouse resting on the pill? (polled: the small pill lets clicks through)
        let mut p = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut p);
        }
        let (wx, wy) = self.place(cfg, work, gfx.scale);
        let mx = (p.x - wx) as f32 / gfx.scale;
        let my = (p.y - wy) as f32 / gfx.scale;
        let r = self.pill(cfg, self.open);
        let inside = mx >= r.left && mx <= r.right && my >= r.top && my <= r.bottom;
        let want = self.wanted(cfg);
        if inside && want {
            self.rest_since.get_or_insert(now);
        } else {
            self.rest_since = None;
        }
        let rested = self.rest_since.is_some_and(|t| now.duration_since(t) >= REST);
        // a peek lasts while the mouse is on it, and a moment after
        if inside && self.peeking() {
            self.peek_until = Some(now + Duration::from_secs(2));
        }
        let peek = self.peeking();
        self.over = inside && (rested || self.open > 0.5);
        let open_target = if (self.over || calling || peek) && want { 1.0 } else { 0.0 };
        if !self.over {
            self.hot = Hot::None;
        }
        // take clicks only while open
        let clickable = self.open > 0.6 && (self.over || calling || peek);
        if clickable != self.clickable {
            self.clickable = clickable;
            unsafe {
                let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
                let t = WS_EX_TRANSPARENT.0 as isize;
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, if clickable { ex & !t } else { ex | t });
            }
        }

        // ease
        let k = (dt * 13.0).min(1.0);
        let shown_target = if want { 1.0 } else { 0.0 };
        self.shown += (shown_target - self.shown) * k;
        self.open += (open_target - self.open) * k;
        let playing_now = matches!(&self.content, Some(Content::Media(n)) if n.playing);
        self.glow += ((if playing_now { 1.0 } else { 0.0 }) - self.glow) * (dt * 4.0).min(1.0);
        self.swap = (self.swap - dt * 3.2).max(0.0);
        if playing_now {
            self.spin = (self.spin + dt * 36.0) % 360.0;
        }
        let cw = self.compact_width(gfx, cfg);
        self.compact_w += (cw - self.compact_w) * k;
        if (self.shown - shown_target).abs() < 0.003 {
            self.shown = shown_target;
        }
        if (self.open - open_target).abs() < 0.003 {
            self.open = open_target;
        }

        if self.shown <= 0.0 && !want {
            if self.gone {
                self.content = None;
                self.gone = false;
            }
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            if self.key().is_none() || !cfg.island.enabled {
                self.sleep();
            } else {
                // keep an eye out for the pause timer / full screen ending
                self.wake(400);
            }
            return false;
        }
        self.draw(gfx, cfg, (wx, wy));
        unsafe {
            if !IsWindowVisible(self.hwnd).as_bool() {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
        }
        let playing = calling || matches!(&self.content, Some(Content::Media(n)) if n.playing);
        let moving = self.shown != shown_target || self.open != open_target || (self.compact_w - cw).abs() > 0.3 || self.swap > 0.0 || (self.glow > 0.01 && self.glow < 0.99);
        // fast while something moves (the bars dance while playing), slow otherwise
        self.wake(if moving || playing || self.rest_since.is_some() { 33 } else { 150 });
        true
    }

    fn compact_width(&self, gfx: &Gfx, cfg: &crate::config::Config) -> f32 {
        let title = match &self.content {
            Some(Content::Media(n)) => n.title.as_str(),
            None => "",
        };
        let f = gfx.fmt(crate::ui::UI_FONT, gfx.px(12.5), 600, false, Align::Left, true);
        let tw = f.map(|f| gfx.measure(title, &f, 10_000.0).1 / gfx.scale).unwrap_or(120.0);
        let art = if cfg.island.show_art { 38.0 } else { 16.0 };
        (art + tw + 46.0).clamp(170.0, 290.0)
    }

    /// background, text, muted, accent. With album art, the dark notch
    /// takes on the cover's colour.
    fn colours(&self, cfg: &crate::config::Config) -> [Colour; 4] {
        if cfg.island.dark {
            let base = color("#141217f5");
            match self.tint {
                Some(t) if self.call.is_none() => [mix(base, with_alpha(t, base.a), 0.16), rgba(0.97, 0.95, 0.98, 1.0), color("#b8adc4"), mix(t, rgba(1.0, 1.0, 1.0, 1.0), 0.25)],
                _ => [base, rgba(0.97, 0.95, 0.98, 1.0), color("#b8adc4"), color("#f7b9d3")],
            }
        } else {
            let a = &cfg.appearance;
            let bg = color(&a.background);
            let accent = self.tint.filter(|_| self.call.is_none()).unwrap_or_else(|| color(&crate::render::accent_for(cfg, "Spotify")));
            [with_alpha(bg, bg.a.max(0.92)), color(&a.text), color(&a.muted), accent]
        }
    }

    fn draw(&self, gfx: &Gfx, cfg: &crate::config::Config, at: (i32, i32)) {
        if let Some(call) = &self.call {
            self.draw_call(gfx, cfg, call, at);
            return;
        }
        let Some(Content::Media(np)) = &self.content else { return };
        let Ok(b) = gfx.begin(self.mem_dc, self.w, self.h) else { return };
        let s = gfx.scale;
        let px = |v: f32| v * s;
        let r0 = self.pill(cfg, self.open);
        // slides down a touch as it appears
        let dy = (1.0 - self.shown) * -8.0;
        let r = rect(px(r0.left), px(r0.top + dy), px(r0.right), px(r0.bottom + dy));
        let radius = px(18.0 + 4.0 * self.open);
        let [bg, text, muted, accent] = self.colours(cfg);
        // a soft glow in the song's colour while it plays
        let glow = self.glow;
        if glow > 0.01 {
            for i in 1..=6 {
                let e = px(i as f32 * 1.6);
                gfx.fill_round(&b, rect(r.left - e, r.top - e + px(1.5), r.right + e, r.bottom + e + px(1.5)), radius + e, with_alpha(accent, 0.045 * glow * (1.0 - i as f32 / 7.0)));
            }
        }
        gfx.shadow(&b, r, radius, 0.9);
        gfx.fill_round(&b, r, radius, bg);
        if self.open > 0.01 {
            // the open island: the cover's colour washing in from the left
            gfx.gradient_round(r, radius, &[with_alpha(mix(bg, accent, 0.28), self.open * bg.a), with_alpha(bg, 0.0), with_alpha(bg, 0.0)]);
        }
        if !cfg.island.dark {
            gfx.stroke_round(&b, r, radius, color(&cfg.appearance.border), px(1.0));
        }
        let t = self.born.elapsed().as_secs_f32();
        let c = 1.0 - self.open; // small-pill contents fade out as it opens
        let o = self.open;
        // a new song slides its title in
        let sw = self.swap;
        let slide = px(12.0 * sw);
        let fresh = 1.0 - sw;

        // --- small pill
        if c > 0.01 {
            let mut x = r.left + px(7.0);
            let cy = (r.top + r.bottom) / 2.0;
            if cfg.island.show_art {
                let d = px(24.0);
                let ar = rect(x, cy - d / 2.0, x + d, cy + d / 2.0);
                // the cover turns slowly while playing, like a record
                if np.art.is_some() {
                    gfx.set_transform(&windows_numerics::Matrix3x2::rotation_around(self.spin, windows_numerics::Vector2 { x: x + d / 2.0, y: cy }));
                }
                art(gfx, &b, np, ar, d / 2.0, c, accent, muted);
                gfx.set_transform(&windows_numerics::Matrix3x2::identity());
                gfx.circle(&b, x + d / 2.0, cy, px(2.2), with_alpha(bg, 0.9 * c * if np.art.is_some() { 1.0 } else { 0.0 }));
                x += d + px(9.0);
            } else {
                x += px(6.0);
            }
            let f = gfx.fmt(crate::ui::UI_FONT, px(12.5), 600, false, Align::Left, true);
            gfx.text(&b, &np.title, &f, rect(x + slide, r.top, r.right - px(40.0), r.bottom), with_alpha(text, c * fresh));
            bars(gfx, &b, r.right - px(30.0), cy, px(1.0), t, np.playing, with_alpha(accent, c));
            // a hairline of progress along the bottom
            if np.duration > 0.0 {
                let frac = (np.position_now() / np.duration).clamp(0.0, 1.0);
                let (l, rr) = (r.left + radius * 0.8, r.right - radius * 0.8);
                gfx.fill_round(&b, rect(l, r.bottom - px(3.0), rr, r.bottom - px(1.6)), px(0.7), with_alpha(muted, 0.25 * c));
                gfx.fill_round(&b, rect(l, r.bottom - px(3.0), l + (rr - l) * frac, r.bottom - px(1.6)), px(0.7), with_alpha(accent, 0.9 * c));
            }
        }

        // --- open island
        if o > 0.01 {
            let (l, top, rr) = (r.left, r.top, r.right);
            let ad = px(56.0);
            if cfg.island.show_art {
                art(gfx, &b, np, rect(l + px(14.0), top + px(14.0), l + px(14.0) + ad, top + px(14.0) + ad), px(12.0), o, accent, muted);
            }
            let tx = if cfg.island.show_art { l + px(82.0) } else { l + px(18.0) };
            let tr = rr - px(40.0);
            let f = gfx.fmt(crate::ui::UI_FONT, px(14.0), 650, false, Align::Left, true);
            gfx.text(&b, &np.title, &f, rect(tx + slide, top + px(12.0), tr, top + px(34.0)), with_alpha(text, o * fresh));
            let who = if np.artist.is_empty() { np.app.clone() } else { format!("{} · {}", np.artist, np.app) };
            let f = gfx.fmt(crate::ui::UI_FONT, px(11.5), 500, false, Align::Left, true);
            gfx.text(&b, &who, &f, rect(tx + slide, top + px(33.0), tr, top + px(51.0)), with_alpha(muted, o * fresh));
            // close
            let cr = rect(rr - px(32.0), top + px(10.0), rr - px(10.0), top + px(32.0));
            if self.hot == Hot::Close {
                gfx.fill_round(&b, cr, px(11.0), with_alpha(muted, 0.25 * o));
            }
            let f = gfx.fmt(crate::ui::UI_FONT, px(11.0), 700, false, Align::Center, true);
            gfx.text(&b, "\u{2715}", &f, cr, with_alpha(muted, o));

            // progress (click to jump, scroll to nudge)
            let (bl, br) = (tx, rr - px(16.0));
            let by = top + px(60.0);
            let thick = if self.hot == Hot::Seek { px(6.0) } else { px(4.0) };
            gfx.fill_round(&b, rect(bl, by - thick / 2.0, br, by + thick / 2.0), thick / 2.0, with_alpha(muted, 0.28 * o));
            if np.duration > 0.0 {
                let pos = np.position_now();
                let frac = (pos / np.duration).clamp(0.0, 1.0);
                let fx = bl + (br - bl) * frac;
                gfx.fill_round(&b, rect(bl, by - thick / 2.0, fx, by + thick / 2.0), thick / 2.0, with_alpha(accent, o));
                if self.hot == Hot::Seek {
                    gfx.circle(&b, fx, by, px(5.5), with_alpha(text, o));
                }
                let f = gfx.fmt(crate::ui::UI_FONT, px(10.0), 600, false, Align::Left, true);
                gfx.text(&b, &mmss(pos), &f, rect(bl, by + px(4.0), bl + px(60.0), by + px(18.0)), with_alpha(muted, o));
                let f = gfx.fmt(crate::ui::UI_FONT, px(10.0), 600, false, Align::Right, true);
                let right = if self.show_left { format!("-{}", mmss(np.duration - pos)) } else { mmss(np.duration) };
                gfx.text(&b, &right, &f, rect(br - px(60.0), by + px(4.0), br, by + px(18.0)), with_alpha(if self.hot == Hot::Time { text } else { muted }, o));
            } else {
                let f = gfx.fmt(crate::ui::UI_FONT, px(10.0), 600, false, Align::Left, true);
                gfx.text(&b, if np.playing { "Live" } else { "Paused" }, &f, rect(bl, by + px(4.0), bl + px(80.0), by + px(18.0)), with_alpha(muted, o));
            }

            // buttons: shuffle, previous, play/pause, next, repeat
            let mid = (bl + br) / 2.0;
            let cy = top + px(92.0);
            for (h, dx, rad) in [(Hot::Prev, -46.0, 14.0), (Hot::Play, 0.0, 17.0), (Hot::Next, 46.0, 14.0)] {
                let cx = mid + px(dx);
                let hot = self.hot == h;
                if h == Hot::Play {
                    gfx.circle(&b, cx, cy, px(rad) * if hot { 1.06 } else { 1.0 }, with_alpha(mix(accent, text, if hot { 0.15 } else { 0.0 }), o));
                } else if hot {
                    gfx.circle(&b, cx, cy, px(rad), with_alpha(muted, 0.22 * o));
                }
                let ink = if h == Hot::Play { if cfg.island.dark { color("#141217") } else { bg } } else { text };
                glyph(gfx, &b, h, np.playing, cx, cy, px(1.0), with_alpha(ink, o));
            }
            for (h, dx, on) in [(Hot::Shuffle, -92.0, np.shuffle), (Hot::Repeat, 92.0, np.repeat.map(|m| m > 0))] {
                let Some(on) = on else { continue };
                let cx = mid + px(dx);
                if self.hot == h {
                    gfx.circle(&b, cx, cy, px(13.0), with_alpha(muted, 0.22 * o));
                }
                let ink = if on { accent } else { with_alpha(muted, 0.9) };
                small_glyph(gfx, &b, h, np.repeat == Some(1), cx, cy, px(1.0), with_alpha(ink, o));
                if on {
                    gfx.circle(&b, cx, cy + px(11.0), px(1.6), with_alpha(accent, o));
                }
            }
        }

        let _ = gfx.end();
        self.present(at);
    }

    fn present(&self, at: (i32, i32)) {
        unsafe {
            let dst = POINT { x: at.0, y: at.1 };
            let size = SIZE { cx: self.w, cy: self.h };
            let src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: (self.shown.clamp(0.0, 1.0) * 255.0) as u8, AlphaFormat: AC_SRC_ALPHA as u8 };
            let _ = UpdateLayeredWindow(self.hwnd, None, Some(&dst), Some(&size), Some(self.mem_dc), Some(&src), COLORREF(0), Some(&blend), ULW_ALPHA);
        }
    }

    /// The ringing call: photo with pulsing rings, who and which app, and
    /// Decline / Answer (or how it went).
    fn draw_call(&self, gfx: &Gfx, cfg: &crate::config::Config, c: &Call, at: (i32, i32)) {
        let Ok(b) = gfx.begin(self.mem_dc, self.w, self.h) else { return };
        let s = gfx.scale;
        let px = |v: f32| v * s;
        let r0 = self.pill(cfg, self.open);
        let dy = (1.0 - self.shown) * -8.0;
        let r = rect(px(r0.left), px(r0.top + dy), px(r0.right), px(r0.bottom + dy));
        let radius = px(18.0 + 4.0 * self.open);
        let [bg, text, muted, accent] = self.colours(cfg);
        gfx.shadow(&b, r, radius, 1.0);
        gfx.fill_round(&b, r, radius, bg);
        if !cfg.island.dark {
            gfx.stroke_round(&b, r, radius, color(&cfg.appearance.border), px(1.0));
        }
        let o = self.open.max(0.0);
        let t = c.since.elapsed().as_secs_f32();
        let green = color("#7ed3a2");
        let red = color("#f28b9b");
        let ringing = c.state == CallState::Ringing;

        // photo, with rings pulsing out of it while it rings
        let d = px(52.0);
        let (cx, cy) = (r.left + px(14.0) + d / 2.0, r.top + px(14.0) + d / 2.0);
        if ringing {
            for k in 0..2 {
                let ph = ((t * 0.9) + k as f32 * 0.5).fract();
                gfx.circle(&b, cx, cy, d / 2.0 + px(2.0) + ph * px(10.0), with_alpha(green, 0.35 * (1.0 - ph) * o));
            }
        }
        let pr = rect(cx - d / 2.0, cy - d / 2.0, cx + d / 2.0, cy + d / 2.0);
        match &c.pic {
            Some(p) => gfx.picture(p, pr, d / 2.0, o),
            None => {
                gfx.circle(&b, cx, cy, d / 2.0, with_alpha(mix(accent, muted, 0.3), o));
                let f = gfx.fmt(crate::ui::UI_FONT, d * 0.42, 700, false, Align::Center, true);
                let initial: String = c.name.chars().next().map(|ch| ch.to_uppercase().collect()).unwrap_or_default();
                gfx.text(&b, &initial, &f, pr, rgba(1.0, 1.0, 1.0, o));
            }
        }
        let tx = r.left + px(80.0);
        let tr = r.right - px(40.0);
        let f = gfx.fmt(crate::ui::UI_FONT, px(15.0), 700, false, Align::Left, true);
        gfx.text(&b, &c.name, &f, rect(tx, r.top + px(12.0), tr, r.top + px(34.0)), with_alpha(text, o));
        let f = gfx.fmt(crate::ui::UI_FONT, px(11.5), 500, false, Align::Left, true);
        gfx.text(&b, &format!("{} · {}", c.app, c.detail), &f, rect(tx, r.top + px(33.0), tr, r.top + px(51.0)), with_alpha(muted, o));
        // close: hides the island, Windows' own banner comes back
        let xr = rect(r.right - px(32.0), r.top + px(10.0), r.right - px(10.0), r.top + px(32.0));
        if self.hot == Hot::Close {
            gfx.fill_round(&b, xr, px(11.0), with_alpha(muted, 0.25 * o));
        }
        let f = gfx.fmt(crate::ui::UI_FONT, px(11.0), 700, false, Align::Center, true);
        gfx.text(&b, "\u{2715}", &f, xr, with_alpha(muted, o));

        // buttons, or how it went
        let (dl, ar) = (tx, r.right - px(16.0));
        let mid = (dl + ar) / 2.0;
        let (bt, bb) = (r.top + px(64.0), r.top + px(98.0));
        let status = match c.state {
            CallState::Ringing => None,
            CallState::Pressing(true) => Some(("Answering\u{2026}", green)),
            CallState::Pressing(false) => Some(("Declining\u{2026}", red)),
            CallState::Answered => Some(("Answered \u{2713}  talk in the app", green)),
            CallState::Declined => Some(("Declined", red)),
            CallState::Ended => Some(("Call ended", muted)),
            CallState::Failed => Some(("Couldn't reach the call. Use Windows' banner", muted)),
        };
        match status {
            None => {
                let dec = rect(dl, bt, mid - px(5.0), bb);
                let ans = rect(mid + px(5.0), bt, ar, bb);
                let wob = if ringing { (t * 10.0).sin() * 0.6 } else { 0.0 };
                for (rr, col, label, hot, shake) in [(dec, red, "Decline", Hot::Decline, 0.0), (ans, green, "Answer", Hot::Answer, wob)] {
                    let h = self.hot == hot;
                    let rr = rect(rr.left + px(shake), rr.top, rr.right + px(shake), rr.bottom);
                    gfx.fill_round(&b, rr, (rr.bottom - rr.top) / 2.0, with_alpha(mix(col, rgba(1.0, 1.0, 1.0, 1.0), if h { 0.18 } else { 0.0 }), o));
                    let f = gfx.fmt(crate::ui::UI_FONT, px(12.5), 700, false, Align::Center, true);
                    gfx.text(&b, label, &f, rr, with_alpha(color("#1b1720"), o));
                }
            }
            Some((msg, col)) => {
                let sr = rect(dl, bt, ar, bb);
                gfx.fill_round(&b, sr, (sr.bottom - sr.top) / 2.0, with_alpha(col, 0.25 * o));
                let f = gfx.fmt(crate::ui::UI_FONT, px(12.0), 650, false, Align::Center, true);
                gfx.text(&b, msg, &f, sr, with_alpha(text, o));
            }
        }
        let _ = gfx.end();
        self.present(at);
    }

    /// What's under the mouse (window coords, logical px), when open.
    fn hit(&self, cfg: &crate::config::Config, x: f32, y: f32) -> Hot {
        if self.open < 0.6 {
            return Hot::None;
        }
        let r = self.pill(cfg, 1.0);
        if let Some(c) = &self.call {
            let inr = |l: f32, t: f32, rr: f32, b: f32| x >= l && x <= rr && y >= t && y <= b;
            if inr(r.right - 34.0, r.top + 8.0, r.right - 8.0, r.top + 34.0) {
                return Hot::Close;
            }
            if c.state == CallState::Ringing {
                let (dl, ar) = (r.left + 80.0, r.right - 16.0);
                let mid = (dl + ar) / 2.0;
                if inr(dl, r.top + 62.0, mid - 5.0, r.top + 100.0) {
                    return Hot::Decline;
                }
                if inr(mid + 5.0, r.top + 62.0, ar, r.top + 100.0) {
                    return Hot::Answer;
                }
            }
            return Hot::None;
        }
        let tx = if cfg.island.show_art { r.left + 82.0 } else { r.left + 18.0 };
        let (bl, br) = (tx, r.right - 16.0);
        let inr = |l: f32, t: f32, rr: f32, b: f32| x >= l && x <= rr && y >= t && y <= b;
        if inr(r.right - 34.0, r.top + 8.0, r.right - 8.0, r.top + 34.0) {
            return Hot::Close;
        }
        if inr(br - 60.0, r.top + 63.0, br, r.top + 78.0) {
            return Hot::Time;
        }
        if inr(bl, r.top + 52.0, br, r.top + 68.0) {
            return Hot::Seek;
        }
        let mid = (bl + br) / 2.0;
        let cy = r.top + 92.0;
        if let Some(Content::Media(np)) = &self.content {
            for (h, dx, avail) in [(Hot::Shuffle, -92.0, np.shuffle.is_some()), (Hot::Repeat, 92.0, np.repeat.is_some())] {
                if avail && (x - (mid + dx)).powi(2) + (y - cy).powi(2) <= 15.0 * 15.0 {
                    return h;
                }
            }
        }
        for (h, dx, rad) in [(Hot::Prev, -46.0, 16.0), (Hot::Play, 0.0, 19.0), (Hot::Next, 46.0, 16.0)] {
            if (x - (mid + dx)).powi(2) + (y - cy).powi(2) <= rad * rad {
                return h;
            }
        }
        if inr(r.left, r.top, r.right, r.top + 52.0) {
            return Hot::Open;
        }
        Hot::None
    }

    fn mouse_move(&mut self, cfg: &crate::config::Config, x: f32, y: f32) {
        let h = self.hit(cfg, x, y);
        if h != self.hot {
            self.hot = h;
            self.wake(33);
        }
    }

    /// A click on the open island.
    fn click(&mut self, cfg: &crate::config::Config, x: f32, y: f32) {
        if self.call.is_some() {
            match self.hit(cfg, x, y) {
                Hot::Answer => self.press(true),
                Hot::Decline => self.press(false),
                Hot::Close => self.dismiss(),
                _ => {}
            }
            self.wake(33);
            return;
        }
        let Some(Content::Media(np)) = self.content.clone() else { return };
        let sample = np.app_id == "hush.sample";
        match self.hit(cfg, x, y) {
            Hot::Close => self.dismiss(),
            Hot::Play if !sample => {
                media::command(Cmd::PlayPause);
                if let Some(Content::Media(n)) = self.content.as_mut() {
                    n.position = n.position_now();
                    n.at = Instant::now();
                    n.playing = !n.playing;
                }
            }
            Hot::Next if !sample => media::command(Cmd::Next),
            Hot::Prev if !sample => media::command(Cmd::Previous),
            Hot::Seek if !sample && np.duration > 0.0 => {
                let r = self.pill(cfg, 1.0);
                let tx = if cfg.island.show_art { r.left + 82.0 } else { r.left + 18.0 };
                let frac = ((x - tx) / (r.right - 16.0 - tx)).clamp(0.0, 1.0);
                media::command(Cmd::Seek(frac * np.duration));
                if let Some(Content::Media(n)) = self.content.as_mut() {
                    n.position = frac * n.duration;
                    n.at = Instant::now();
                }
            }
            Hot::Open if !sample => open_app(&np.app_id),
            Hot::Time => self.show_left = !self.show_left,
            Hot::Shuffle => {
                let on = !np.shuffle.unwrap_or(false);
                if !sample {
                    media::command(Cmd::Shuffle(on));
                }
                if let Some(Content::Media(n)) = self.content.as_mut() {
                    n.shuffle = Some(on);
                }
            }
            Hot::Repeat => {
                // off -> the whole list -> this song -> off
                let next = match np.repeat.unwrap_or(0) {
                    0 => 2,
                    2 => 1,
                    _ => 0,
                };
                if !sample {
                    media::command(Cmd::Repeat(next));
                }
                if let Some(Content::Media(n)) = self.content.as_mut() {
                    n.repeat = Some(next);
                }
            }
            _ => {}
        }
        self.wake(33);
    }

    /// Mouse wheel over the open island: nudges the song 10 s per notch.
    fn wheel(&mut self, delta: i32) {
        if self.open < 0.6 || self.call.is_some() {
            return;
        }
        let Some(Content::Media(np)) = self.content.as_mut() else { return };
        if np.duration <= 0.0 || np.app_id == "hush.sample" {
            return;
        }
        self.wheel += delta;
        let notches = self.wheel / 120;
        if notches == 0 {
            return;
        }
        self.wheel -= notches * 120;
        let to = (np.position_now() + notches as f32 * 10.0).clamp(0.0, np.duration - 1.0);
        np.position = to;
        np.at = Instant::now();
        media::command(Cmd::Seek(to));
        self.wake(33);
    }

    fn peeking(&self) -> bool {
        self.peek_until.is_some_and(|t| Instant::now() < t)
    }

    /// The shortcut: open the island (even if it had tucked away or been
    /// closed), or close it again if it's open. False when nothing is playing.
    pub fn toggle_peek(&mut self) -> bool {
        if self.content.is_none() && self.call.is_none() {
            return false;
        }
        if self.peeking() {
            self.peek_until = None;
        } else {
            self.dismissed = None;
            self.peek_until = Some(Instant::now() + Duration::from_secs(6));
        }
        self.wake(33);
        true
    }

    /// × or right-click: hidden until the next song.
    fn dismiss(&mut self) {
        if let Some(c) = self.call.take() {
            // hidden here: Windows' own call banner comes back so it can still be answered
            if c.state == CallState::Ringing {
                crate::banner::restore();
            }
            self.wake(33);
            return;
        }
        self.dismissed = self.key();
        self.sample_until = None;
        self.wake(33);
    }
}

/// Who's calling and how, from the notification's text: apps put the name
/// first and "Incoming voice call" after it, or the other way round.
fn call_text(title: &str, body: &str) -> (String, String) {
    let is_kind = |s: &str| crate::listener::is_call(s, "") || s.to_lowercase().contains("call");
    let first_line = |s: &str| s.lines().next().unwrap_or("").trim().to_string();
    let (t, b) = (first_line(title), first_line(body));
    let (name, detail) = if is_kind(&t) && !b.is_empty() && !is_kind(&b) { (b, t) } else { (t, b) };
    let detail = if detail.is_empty() { "Incoming call".to_string() } else { detail };
    // "Lianna is calling you" -> "Lianna"
    let lower = name.to_lowercase();
    let name = ["is calling you", "is calling", "wants to call"].iter().find_map(|k| lower.find(k).filter(|&i| i > 0).map(|i| name[..i].trim().to_string())).unwrap_or(name);
    (if name.is_empty() { "Someone".into() } else { name }, detail)
}

/// A soft pink-to-periwinkle cover for the sample song.
fn sample_cover() -> Icon {
    let n = 64u32;
    let mut px = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let t = (x + y) as f32 / (2 * n) as f32;
            let (r, g, b) = (247.0 + (209.0 - 247.0) * t, 185.0 + (195.0 - 185.0) * t, 211.0 + (235.0 - 211.0) * t);
            // a little moon
            let (dx, dy) = (x as f32 - 40.0, y as f32 - 24.0);
            let moon = dx * dx + dy * dy < 90.0;
            let (r, g, b) = if moon { (255.0, 246.0, 250.0) } else { (r, g, b) };
            px.extend_from_slice(&[b as u8, g as u8, r as u8, 255]);
        }
    }
    Icon::new(n, n, px)
}

/// The cover's main colour: the average of its colourful pixels, brought to a
/// soft, light tone so it sits well with the pastel look. None for grey
/// or black-and-white covers.
fn cover_colour(icon: &Icon) -> Option<Colour> {
    let (mut r, mut g, mut b, mut wt) = (0f32, 0f32, 0f32, 0f32);
    for p in icon.px.chunks_exact(4).step_by(5) {
        let a = p[3] as f32 / 255.0;
        if a < 0.5 {
            continue;
        }
        let (bb, gg, rr) = (p[0] as f32 / 255.0 / a, p[1] as f32 / 255.0 / a, p[2] as f32 / 255.0 / a);
        let sat = rr.max(gg).max(bb) - rr.min(gg).min(bb);
        let w = sat * sat;
        r += rr * w;
        g += gg * w;
        b += bb * w;
        wt += w;
    }
    if wt < 0.5 {
        return None;
    }
    let (r, g, b) = (r / wt, g / wt, b / wt);
    // lift it toward a light pastel of the same hue
    let m = r.max(g).max(b).max(0.01);
    let (r, g, b) = (r / m, g / m, b / m);
    let k = 0.55;
    Some(rgba(r * k + (1.0 - k), g * k + (1.0 - k), b * k + (1.0 - k), 1.0))
}

#[allow(clippy::too_many_arguments)]
/// Shuffle and repeat, drawn small.
fn small_glyph(gfx: &Gfx, b: &windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush, h: Hot, one: bool, cx: f32, cy: f32, u: f32, c: Colour) {
    let line = |x0: f32, y0: f32, x1: f32, y1: f32| {
        // a short thick line from (x0,y0) to (x1,y1), as a turned rounded bar
        let (dx, dy) = (x1 - x0, y1 - y0);
        let len = (dx * dx + dy * dy).sqrt();
        let ang = dy.atan2(dx).to_degrees();
        let (mx, my) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        gfx.set_transform(&windows_numerics::Matrix3x2::rotation_around(ang, windows_numerics::Vector2 { x: mx, y: my }));
        gfx.fill_round(b, rect(mx - len / 2.0, my - 0.8 * u, mx + len / 2.0, my + 0.8 * u), 0.8 * u, c);
        gfx.set_transform(&windows_numerics::Matrix3x2::identity());
    };
    match h {
        Hot::Shuffle => {
            line(cx - 7.0 * u, cy - 4.0 * u, cx + 5.0 * u, cy + 4.0 * u);
            line(cx - 7.0 * u, cy + 4.0 * u, cx + 5.0 * u, cy - 4.0 * u);
            gfx.triangle(b, [(cx + 4.0 * u, cy - 6.5 * u), (cx + 8.0 * u, cy - 4.0 * u), (cx + 4.0 * u, cy - 1.5 * u)], c, None);
            gfx.triangle(b, [(cx + 4.0 * u, cy + 1.5 * u), (cx + 8.0 * u, cy + 4.0 * u), (cx + 4.0 * u, cy + 6.5 * u)], c, None);
        }
        Hot::Repeat => {
            gfx.stroke_round(b, rect(cx - 7.0 * u, cy - 4.5 * u, cx + 7.0 * u, cy + 4.5 * u), 3.0 * u, c, 1.6 * u);
            gfx.triangle(b, [(cx + 1.0 * u, cy - 7.5 * u), (cx + 4.5 * u, cy - 4.5 * u), (cx + 1.0 * u, cy - 1.5 * u)], c, None);
            if one {
                let f = gfx.fmt(crate::ui::UI_FONT, 7.5 * u, 800, false, Align::Center, true);
                gfx.text(b, "1", &f, rect(cx - 4.0 * u, cy - 4.0 * u, cx + 4.0 * u, cy + 4.0 * u), c);
            }
        }
        _ => {}
    }
}

/// Album art, or a soft tile with a note when there's none.
#[allow(clippy::too_many_arguments)]
fn art(gfx: &Gfx, b: &windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush, np: &NowPlaying, r: D2D_RECT_F, radius: f32, alpha: f32, accent: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F, muted: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F) {
    match &np.art {
        Some(icon) => gfx.picture(icon, r, radius, alpha),
        None => {
            gfx.fill_round(b, r, radius, with_alpha(mix(accent, muted, 0.35), 0.9 * alpha));
            let f = gfx.fmt(crate::ui::UI_FONT, (r.bottom - r.top) * 0.5, 600, false, Align::Center, true);
            gfx.text(b, "\u{266A}", &f, r, rgba(1.0, 1.0, 1.0, 0.95 * alpha));
        }
    }
}

#[allow(clippy::too_many_arguments)]
/// Three little bars that dance while music plays and rest when paused.
fn bars(gfx: &Gfx, b: &windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush, x: f32, cy: f32, u: f32, t: f32, playing: bool, c: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F) {
    for i in 0..4 {
        let ph = i as f32 * 1.7;
        let k = if playing { 0.35 + 0.65 * (0.5 + 0.5 * (t * (5.0 + i as f32 * 1.3) + ph).sin()).powf(1.4) } else { 0.22 };
        let h = 14.0 * u * k;
        let bx = x + i as f32 * 4.5 * u;
        gfx.fill_round(b, rect(bx, cy - h / 2.0, bx + 2.6 * u, cy + h / 2.0), 1.3 * u, c);
    }
}

#[allow(clippy::too_many_arguments)]
/// Play / pause / skip shapes, drawn rather than taken from a font.
fn glyph(gfx: &Gfx, b: &windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush, h: Hot, playing: bool, cx: f32, cy: f32, u: f32, c: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F) {
    match h {
        Hot::Play if playing => {
            gfx.fill_round(b, rect(cx - 5.0 * u, cy - 6.0 * u, cx - 1.6 * u, cy + 6.0 * u), 1.0 * u, c);
            gfx.fill_round(b, rect(cx + 1.6 * u, cy - 6.0 * u, cx + 5.0 * u, cy + 6.0 * u), 1.0 * u, c);
        }
        Hot::Play => gfx.triangle(b, [(cx - 4.0 * u, cy - 7.0 * u), (cx + 7.0 * u, cy), (cx - 4.0 * u, cy + 7.0 * u)], c, None),
        Hot::Next => {
            gfx.triangle(b, [(cx - 6.0 * u, cy - 6.0 * u), (cx + 3.0 * u, cy), (cx - 6.0 * u, cy + 6.0 * u)], c, None);
            gfx.fill_round(b, rect(cx + 3.5 * u, cy - 6.0 * u, cx + 6.0 * u, cy + 6.0 * u), 1.0 * u, c);
        }
        Hot::Prev => {
            gfx.triangle(b, [(cx + 6.0 * u, cy - 6.0 * u), (cx - 3.0 * u, cy), (cx + 6.0 * u, cy + 6.0 * u)], c, None);
            gfx.fill_round(b, rect(cx - 6.0 * u, cy - 6.0 * u, cx - 3.5 * u, cy + 6.0 * u), 1.0 * u, c);
        }
        _ => {}
    }
}

fn mmss(secs: f32) -> String {
    let s = secs.max(0.0) as u32;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Brings the music app forward (packaged apps by their app id).
fn open_app(app_id: &str) {
    if app_id.contains('!') && !app_id.chars().any(|c| c == '"' || c.is_control()) {
        crate::shell_open("explorer.exe", Some(&format!("shell:AppsFolder\\{app_id}")));
    } else if app_id.to_lowercase().contains("spotify") {
        crate::shell_open("spotify:", None);
    }
}

pub unsafe extern "system" fn island_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_TIMER if wp.0 == ISLAND_TIMER_ID => {
            with_app(|app| app.island_tick());
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) & 0xffff) as u16 as i16 as i32;
            with_app(|app| {
                if let Some(is) = app.island.as_mut() {
                    is.wheel(delta);
                }
            });
            return LRESULT(0);
        }
        WM_MOUSEMOVE | WM_LBUTTONUP | WM_RBUTTONUP => {
            with_app(|app| {
                let scale = app.gfx.scale;
                let x = (lp.0 & 0xffff) as i16 as f32 / scale;
                let y = ((lp.0 >> 16) & 0xffff) as i16 as f32 / scale;
                let cfg = app.cfg.clone();
                if let Some(is) = app.island.as_mut() {
                    match msg {
                        WM_MOUSEMOVE => is.mouse_move(&cfg, x, y),
                        WM_LBUTTONUP => is.click(&cfg, x, y),
                        _ => is.dismiss(),
                    }
                }
                if msg != WM_MOUSEMOVE {
                    app.layout();
                }
            });
            return LRESULT(0);
        }
        WM_SETCURSOR => {
            if let Ok(c) = LoadCursorW(None, IDC_HAND) {
                SetCursor(Some(c));
            }
            return LRESULT(1);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

#[cfg(test)]
mod tests {
    use super::{call_text, mmss};

    #[test]
    fn who_is_calling() {
        assert_eq!(call_text("Matthew", "Incoming voice call"), ("Matthew".into(), "Incoming voice call".into()));
        assert_eq!(call_text("Incoming video call", "Priya"), ("Priya".into(), "Incoming video call".into()));
        assert_eq!(call_text("Lianna is calling you", ""), ("Lianna".into(), "Incoming call".into()));
    }

    #[test]
    fn times() {
        assert_eq!(mmss(0.0), "0:00");
        assert_eq!(mmss(214.6), "3:34");
        assert_eq!(mmss(3725.0), "1:02:05");
    }
}
