//! Hush - compact, rounded, customisable popups for Windows notifications.
//!
//! Reads notifications through Windows' UserNotificationListener and shows
//! them as small cards. Turn off Windows' own banners (Settings > System >
//! Notifications > "Show notification banners") so only these appear;
//! Notification Center keeps the history as usual.

#![windows_subsystem = "windows"]

mod banner;
mod config;
mod listener;
mod render;

use std::cell::RefCell;
use std::io::Write;
use std::sync::mpsc::{channel, Receiver};
use std::time::Instant;

use windows::core::{w, HSTRING, PCWSTR};
use windows::Foundation::AsyncStatus;
use windows::UI::Notifications::Management::{UserNotificationListener, UserNotificationListenerAccessStatus};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_SINGLETHREADED};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{GetDpiForSystem, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_future::AsyncOperationCompletedHandler;

use config::Config;
use listener::{Notif, WM_NEW_NOTIFICATION};
use render::{DrawState, Gfx, SHADOW};

const WM_TRAY: u32 = WM_APP + 1;
const WM_ACCESS: u32 = WM_APP + 3;
const TIMER_ID: usize = 1;

const MENU_TEST: usize = 1;
const MENU_PAUSE: usize = 2;
const MENU_STARTUP: usize = 3;
const MENU_SETTINGS: usize = 4;
const MENU_RELOAD: usize = 5;
const MENU_ACCESS: usize = 6;
const MENU_QUIT: usize = 7;

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

pub fn log(msg: &str) {
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(config::exe_dir().join("hush.log"))
    {
        let _ = writeln!(f, "{msg}");
    }
}

#[derive(PartialEq, Clone, Copy)]
enum Phase {
    In,
    Hold,
    Out,
    Dead,
}

struct Card {
    hwnd: HWND,
    mem_dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    w: i32,
    h: i32,
    notif: Notif,
    time: String,
    phase: Phase,
    t: f32,
    remaining: f32,
    duration: f32,
    alpha: f32,
    x_off: f32,
    x: f32,
    y: f32,
    target_y: f32,
    hover: bool,
    close_hover: bool,
    tracking: bool,
}

struct App {
    cfg: Config,
    gfx: Gfx,
    cards: Vec<Card>, // index 0 = newest
    main: HWND,
    rx: Receiver<Notif>,
    paused: bool,
    timer_on: bool,
    last_tick: Instant,
    work: RECT,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Runs `f` with the app state, unless it is already in use (re-entrant call).
fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|cell| match cell.try_borrow_mut() {
        Ok(mut guard) => guard.as_mut().map(f),
        Err(_) => None,
    })
}

fn now_hhmm() -> String {
    let t = unsafe { GetLocalTime() };
    format!("{:02}:{:02}", t.wHour, t.wMinute)
}

fn work_area() -> RECT {
    let mut r = RECT::default();
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut r as *mut RECT as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
    }
    r
}

fn shell_open(target: &str, args: Option<&str>) {
    unsafe {
        let t = HSTRING::from(target);
        let a = args.map(HSTRING::from);
        ShellExecuteW(
            None,
            w!("open"),
            &t,
            a.as_ref().map(|h| PCWSTR(h.as_ptr())).unwrap_or(PCWSTR::null()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

// ---------------------------------------------------------------- startup key

fn exe_path() -> String {
    std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default()
}

fn startup_enabled() -> bool {
    unsafe {
        RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, w!("hush"), RRF_RT_REG_SZ, None, None, None).is_ok()
    }
}

fn set_startup(on: bool) {
    unsafe {
        if on {
            let val: Vec<u16> = format!("\"{}\"", exe_path()).encode_utf16().chain(Some(0)).collect();
            let _ = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN_KEY,
                w!("hush"),
                REG_SZ.0,
                Some(val.as_ptr() as *const _),
                (val.len() * 2) as u32,
            );
        } else {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, w!("hush"));
        }
    }
}

// ---------------------------------------------------------------- cards

impl App {
    fn layout(&mut self) {
        let s = self.gfx.scale * SHADOW;
        let b = &self.cfg.behavior;
        let margin = b.margin * self.gfx.scale;
        let gap = b.gap * self.gfx.scale;
        let top = b.position.starts_with("top");
        let left = b.position.ends_with("left");
        let cw = self.gfx.card_width(&self.cfg);
        let x = if left { self.work.left as f32 + margin - s } else { self.work.right as f32 - margin - cw - s };
        let mut cursor = if top { self.work.top as f32 + margin } else { self.work.bottom as f32 - margin };
        for c in self.cards.iter_mut() {
            let ch = c.h as f32 - s * 2.0;
            c.x = x;
            if top {
                c.target_y = cursor - s;
                cursor += ch + gap;
            } else {
                c.target_y = cursor - ch - s;
                cursor -= ch + gap;
            }
        }
    }

    fn add(&mut self, notif: Notif, duration: f32) {
        if self.paused {
            return;
        }
        if self.cfg.behavior.ignore_apps.iter().any(|a| a.eq_ignore_ascii_case(&notif.app)) {
            return;
        }
        let s = self.gfx.scale * SHADOW;
        let w = (self.gfx.card_width(&self.cfg) + s * 2.0).ceil() as i32;
        let h = (self.gfx.card_height(&self.cfg, &notif) + s * 2.0).ceil() as i32;

        unsafe {
            let inst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
            let Ok(hwnd) = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                w!("hush.card"),
                w!("Hush"),
                WS_POPUP,
                0,
                0,
                w,
                h,
                None,
                None,
                Some(inst),
                None,
            ) else {
                return;
            };

            let screen = GetDC(None);
            let mem_dc = CreateCompatibleDC(Some(screen));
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
            let bmp = CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0).unwrap_or_default();
            let old = SelectObject(mem_dc, bmp.into());
            ReleaseDC(None, screen);

            let card = Card {
                hwnd,
                mem_dc,
                bmp,
                old,
                w,
                h,
                notif,
                time: now_hhmm(),
                phase: Phase::In,
                t: 0.0,
                remaining: duration,
                duration,
                alpha: 0.0,
                x_off: 0.0,
                x: 0.0,
                y: 0.0,
                target_y: 0.0,
                hover: false,
                close_hover: false,
                tracking: false,
            };
            self.cards.insert(0, card);

            // push out the oldest beyond the limit
            let max = self.cfg.behavior.max_visible.max(1);
            let mut live = 0;
            for c in self.cards.iter_mut() {
                if c.phase != Phase::Out && c.phase != Phase::Dead {
                    live += 1;
                    if live > max {
                        c.phase = Phase::Out;
                        c.t = 0.0;
                    }
                }
            }
            self.layout();
            let first = &mut self.cards[0];
            first.y = first.target_y;
            self.render(0);
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            self.ensure_timer();
        }
    }

    fn ensure_timer(&mut self) {
        if !self.timer_on {
            unsafe {
                SetTimer(Some(self.main), TIMER_ID, 15, None);
            }
            self.timer_on = true;
            self.last_tick = Instant::now();
        }
    }

    fn render(&self, i: usize) {
        let c = &self.cards[i];
        let dir = if self.cfg.behavior.position.ends_with("left") { -1.0 } else { 1.0 };
        let st = DrawState {
            notif: &c.notif,
            time: &c.time,
            hover: c.hover,
            close_hover: c.close_hover,
            progress: if c.duration > 0.0 { c.remaining / c.duration } else { 0.0 },
        };
        if let Err(e) = self.gfx.draw(c.mem_dc, c.w, c.h, &self.cfg, &st) {
            log(&format!("draw failed: {e}"));
        }
        unsafe {
            let dst = POINT { x: (c.x + c.x_off * dir).round() as i32, y: c.y.round() as i32 };
            let size = SIZE { cx: c.w, cy: c.h };
            let src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: (c.alpha.clamp(0.0, 1.0) * 255.0) as u8,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let _ = UpdateLayeredWindow(
                c.hwnd,
                None,
                Some(&dst),
                Some(&size),
                Some(c.mem_dc),
                Some(&src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
        }
    }

    fn tick(&mut self) {
        let now = Instant::now();
        let dt = (now - self.last_tick).as_secs_f32().min(0.1);
        self.last_tick = now;
        let scale = self.gfx.scale;
        for c in self.cards.iter_mut() {
            match c.phase {
                Phase::In => {
                    c.t = (c.t + dt / 0.22).min(1.0);
                    let e = 1.0 - (1.0 - c.t).powi(3);
                    c.alpha = e;
                    c.x_off = (1.0 - e) * 36.0 * scale;
                    if c.t >= 1.0 {
                        c.phase = Phase::Hold;
                    }
                }
                Phase::Hold => {
                    if !c.hover {
                        c.remaining -= dt;
                    }
                    if c.remaining <= 0.0 {
                        c.remaining = 0.0;
                        c.phase = Phase::Out;
                        c.t = 0.0;
                    }
                }
                Phase::Out => {
                    c.t = (c.t + dt / 0.18).min(1.0);
                    let e = c.t * c.t;
                    c.alpha = 1.0 - e;
                    c.x_off = e * 24.0 * scale;
                    if c.t >= 1.0 {
                        c.phase = Phase::Dead;
                    }
                }
                Phase::Dead => {}
            }
            c.y += (c.target_y - c.y) * (dt * 14.0).min(1.0);
        }

        // remove finished cards
        let mut removed = false;
        let mut i = 0;
        while i < self.cards.len() {
            if self.cards[i].phase == Phase::Dead {
                let c = self.cards.remove(i);
                unsafe {
                    SelectObject(c.mem_dc, c.old);
                    let _ = DeleteObject(c.bmp.into());
                    let _ = DeleteDC(c.mem_dc);
                    let _ = DestroyWindow(c.hwnd);
                }
                removed = true;
            } else {
                i += 1;
            }
        }
        if removed {
            self.layout();
        }
        for i in 0..self.cards.len() {
            self.render(i);
        }
        if self.cards.is_empty() && self.timer_on {
            unsafe {
                let _ = KillTimer(Some(self.main), TIMER_ID);
            }
            self.timer_on = false;
        }
    }

    fn dismiss(&mut self, i: usize) {
        let c = &mut self.cards[i];
        if c.phase != Phase::Out && c.phase != Phase::Dead {
            c.phase = Phase::Out;
            c.t = 0.0;
            if self.cfg.behavior.remove_from_windows_on_dismiss && c.notif.id != 0 {
                listener::remove(c.notif.id);
            }
        }
        self.ensure_timer();
    }

    fn index_of(&self, hwnd: HWND) -> Option<usize> {
        self.cards.iter().position(|c| c.hwnd == hwnd)
    }

    fn reload(&mut self) {
        let (cfg, err) = config::load();
        self.cfg = cfg;
        if let Ok(g) = Gfx::new(&self.cfg, self.gfx.scale) {
            self.gfx = g;
        }
        self.work = work_area();
        self.layout();
        banner::set(self.cfg.behavior.hide_windows_banners, &self.cfg.behavior.windows_banner_titles);
        if let Some(e) = err {
            self.info("Settings file has an error", &e, None);
        }
    }

    fn info(&mut self, title: &str, body: &str, link: Option<&str>) {
        let was_paused = self.paused;
        self.paused = false;
        let n = Notif {
            id: 0,
            app: "Hush".into(),
            aumid: link.unwrap_or("").into(),
            title: title.into(),
            body: body.into(),
        };
        self.add(n, 12.0);
        self.paused = was_paused;
    }
}

// ---------------------------------------------------------------- window procs

unsafe extern "system" fn card_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_SETCURSOR => {
            if let Ok(c) = LoadCursorW(None, IDC_HAND) {
                SetCursor(Some(c));
            }
            return LRESULT(1);
        }
        WM_MOUSEMOVE => {
            let x = (lp.0 & 0xffff) as i16 as f32;
            let y = ((lp.0 >> 16) & 0xffff) as i16 as f32;
            with_app(|app| {
                if let Some(i) = app.index_of(hwnd) {
                    let (l, t, r, b) = app.gfx.close_rect(&app.cfg);
                    let c = &mut app.cards[i];
                    c.hover = true;
                    c.close_hover = x >= l && x <= r && y >= t && y <= b;
                    if !c.tracking {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut tme);
                        c.tracking = true;
                    }
                    app.render(i);
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            with_app(|app| {
                if let Some(i) = app.index_of(hwnd) {
                    let c = &mut app.cards[i];
                    c.hover = false;
                    c.close_hover = false;
                    c.tracking = false;
                    app.render(i);
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let target = with_app(|app| {
                let i = app.index_of(hwnd)?;
                let open = !app.cards[i].close_hover && app.cfg.behavior.open_app_on_click;
                let aumid = app.cards[i].notif.aumid.clone();
                app.dismiss(i);
                if open && !aumid.is_empty() { Some(aumid) } else { None }
            })
            .flatten();
            if let Some(a) = target {
                if a.starts_with("ms-settings:") || a.starts_with("http") {
                    shell_open(&a, None);
                } else {
                    shell_open("explorer.exe", Some(&format!("shell:AppsFolder\\{a}")));
                }
            }
            return LRESULT(0);
        }
        WM_RBUTTONUP | WM_MBUTTONUP => {
            with_app(|app| {
                if let Some(i) = app.index_of(hwnd) {
                    app.dismiss(i);
                }
            });
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

fn show_menu(hwnd: HWND) {
    let (paused, startup) = (with_app(|a| a.paused).unwrap_or(false), startup_enabled());
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let flag = |on: bool| if on { MF_STRING | MF_CHECKED } else { MF_STRING };
        let _ = AppendMenuW(menu, MF_STRING, MENU_TEST, w!("Show a test popup"));
        let _ = AppendMenuW(menu, flag(paused), MENU_PAUSE, w!("Pause popups"));
        let _ = AppendMenuW(menu, flag(startup), MENU_STARTUP, w!("Start with Windows"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, MENU_SETTINGS, w!("Edit settings"));
        let _ = AppendMenuW(menu, MF_STRING, MENU_RELOAD, w!("Reload settings"));
        let _ = AppendMenuW(menu, MF_STRING, MENU_ACCESS, w!("Windows notification settings"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, MENU_QUIT, w!("Quit Hush"));

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, pt.x, pt.y, None, hwnd, None);
        let _ = DestroyMenu(menu);

        match cmd.0 as usize {
            MENU_TEST => {
                with_app(|a| {
                    let was = a.paused;
                    a.paused = false;
                    a.add(
                        Notif {
                            id: 0,
                            app: "Hush".into(),
                            aumid: String::new(),
                            title: "Looking good ✨".into(),
                            body: "This is a test popup. Hover to pause it, click to dismiss, edit hush.toml to restyle.".into(),
                        },
                        a.cfg.behavior.duration_secs,
                    );
                    a.paused = was;
                });
            }
            MENU_PAUSE => {
                with_app(|a| a.paused = !a.paused);
            }
            MENU_STARTUP => set_startup(!startup),
            MENU_SETTINGS => shell_open(&config::config_path().display().to_string(), None),
            MENU_RELOAD => {
                with_app(|a| a.reload());
            }
            MENU_ACCESS => shell_open("ms-settings:notifications", None),
            MENU_QUIT => {
                let _ = DestroyWindow(hwnd);
            }
            _ => {}
        }
    }
}

unsafe extern "system" fn main_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER if wp.0 == TIMER_ID => {
            with_app(|a| a.tick());
            LRESULT(0)
        }
        WM_NEW_NOTIFICATION => {
            with_app(|a| {
                let fresh: Vec<Notif> = a.rx.try_iter().collect();
                let d = a.cfg.behavior.duration_secs;
                for n in fresh {
                    a.add(n, d);
                }
            });
            LRESULT(0)
        }
        WM_ACCESS => {
            if wp.0 as i32 != UserNotificationListenerAccessStatus::Allowed.0 {
                with_app(|a| {
                    a.info(
                        "Hush needs notification access",
                        "Turn on \"Allow apps to access notifications\" in Settings, then restart Hush. Click here to open Settings.",
                        Some("ms-settings:privacy-notifications"),
                    )
                });
            }
            LRESULT(0)
        }
        WM_TRAY => {
            let ev = (lp.0 & 0xffff) as u32;
            if ev == WM_RBUTTONUP || ev == WM_LBUTTONUP {
                show_menu(hwnd);
            }
            LRESULT(0)
        }
        WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {
            with_app(|a| {
                a.work = work_area();
                a.layout();
            });
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_DESTROY => {
            let mut nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: 1,
                ..Default::default()
            };
            let _ = Shell_NotifyIconW(NIM_DELETE, &mut nid);
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ if msg == taskbar_created() => {
            add_tray(hwnd);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn taskbar_created() -> u32 {
    static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *ID.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) })
}

// ---------------------------------------------------------------- main

fn add_tray(hwnd: HWND) {
    unsafe {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_TRAY,
            hIcon: LoadIconW(None, IDI_APPLICATION).unwrap_or_default(),
            ..Default::default()
        };
        for (i, ch) in "Hush".encode_utf16().enumerate() {
            nid.szTip[i] = ch;
        }
        let _ = Shell_NotifyIconW(NIM_ADD, &mut nid);
    }
}

fn request_access(main: HWND) {
    let post = move |status: i32| unsafe {
        let _ = PostMessageW(Some(HWND(main.0)), WM_ACCESS, WPARAM(status as usize), LPARAM(0));
    };
    let main_raw = main.0 as isize;
    let Ok(listener) = UserNotificationListener::Current() else {
        post(2);
        return;
    };
    if let Ok(s) = listener.GetAccessStatus() {
        if s == UserNotificationListenerAccessStatus::Allowed {
            return;
        }
    }
    match listener.RequestAccessAsync() {
        Ok(op) => {
            let handler = AsyncOperationCompletedHandler::new(move |op: windows::core::Ref<windows_future::IAsyncOperation<UserNotificationListenerAccessStatus>>, status: AsyncStatus| {
                let result = if status == AsyncStatus::Completed {
                    op.as_ref().and_then(|o| o.GetResults().ok()).map(|s| s.0).unwrap_or(2)
                } else {
                    2
                };
                unsafe {
                    let _ = PostMessageW(Some(HWND(main_raw as _)), WM_ACCESS, WPARAM(result as usize), LPARAM(0));
                }
                Ok(())
            });
            if op.SetCompleted(&handler).is_err() {
                post(2);
            }
        }
        Err(_) => post(2),
    }
}

fn main() {
    unsafe {
        // one copy at a time
        let _mutex = CreateMutexW(None, true, w!("Local\\hush.single"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = RoInitialize(RO_INIT_SINGLETHREADED);

        let inst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let main_class = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(main_proc),
            hInstance: inst,
            lpszClassName: w!("hush.main"),
            ..Default::default()
        };
        RegisterClassExW(&main_class);
        let card_class = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(card_proc),
            hInstance: inst,
            hCursor: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
            lpszClassName: w!("hush.card"),
            ..Default::default()
        };
        RegisterClassExW(&card_class);

        let Ok(main) = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("hush.main"),
            w!("hush"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(inst),
            None,
        ) else {
            log("could not create main window");
            return;
        };

        let (cfg, cfg_err) = config::load();
        let scale = GetDpiForSystem() as f32 / 96.0;
        let gfx = match Gfx::new(&cfg, scale) {
            Ok(g) => g,
            Err(e) => {
                log(&format!("graphics init failed: {e}"));
                return;
            }
        };

        let (tx, rx) = channel();
        let poll = cfg.behavior.poll_ms;
        let main_raw = main.0 as isize;
        std::thread::spawn(move || listener::run(tx, main_raw, poll));

        APP.with(|cell| {
            *cell.borrow_mut() = Some(App {
                cfg,
                gfx,
                cards: Vec::new(),
                main,
                rx,
                paused: false,
                timer_on: false,
                last_tick: Instant::now(),
                work: work_area(),
            })
        });

        add_tray(main);
        with_app(|a| banner::set(a.cfg.behavior.hide_windows_banners, &a.cfg.behavior.windows_banner_titles));
        request_access(main);
        if let Some(e) = cfg_err {
            with_app(|a| a.info("Settings file has an error", &e, None));
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
