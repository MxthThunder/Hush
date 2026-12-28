//! Hush - compact, rounded, customisable popups for Windows notifications.
//!
//! Reads notifications through Windows' UserNotificationListener and shows
//! them as small cards, pushing Windows' own banner off-screen. A custom
//! tray menu and a settings window with a live preview make it easy to
//! restyle everything; Notification Center keeps the history as usual.

#![windows_subsystem = "windows"]

mod banner;
mod callwin;
mod config;
mod diag;
mod hotkeys;
mod island;
mod listener;
mod media;
mod menu;
mod otp;
mod photo;
mod packaged;
mod quiet;
mod reply;
mod render;
mod settings;
mod skins;
mod theme;
mod ui;
mod update;

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Write;
use std::sync::mpsc::{channel, Receiver};
use std::time::Instant;

use windows::core::{w, HSTRING, PCWSTR};
use windows::Foundation::AsyncStatus;
use windows::UI::Notifications::Management::{UserNotificationListener, UserNotificationListenerAccessStatus};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_FILENAME, SND_NODEFAULT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_SINGLETHREADED};
use windows::Win32::UI::Controls::Dialogs::{GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OPENFILENAMEW};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{GetDpiForSystem, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_future::AsyncOperationCompletedHandler;
use windows_numerics::Matrix3x2;

use config::Config;
use listener::{Notif, WM_NEW_NOTIFICATION};
use render::{DrawState, Gfx, SHADOW};
use ui::{hit_at, Act, Flag, Hit, Num, Panel};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const GITHUB: &str = "https://github.com/MxthThunder/Hush";

const WM_TRAY: u32 = WM_APP + 1;
pub const WM_ACCESS: u32 = WM_APP + 3;
const WM_CLOSE_MENU: u32 = WM_APP + 4;
/// Open the "pick a sound file" dialog (outside of any app-state borrow).
const WM_PICK_SOUND: u32 = WM_APP + 46;

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
/// tray menu window while it is open (read by the mouse hook)
static MENU_HWND: AtomicIsize = AtomicIsize::new(0);
static MENU_PINNED: AtomicBool = AtomicBool::new(false);
pub static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
static MOUSE_HOOK: AtomicIsize = AtomicIsize::new(0);

/// Closes the (unpinned) tray menu when you click anywhere outside it.
unsafe extern "system" fn mouse_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 && matches!(wp.0 as u32, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN) {
        let menu = MENU_HWND.load(Ordering::Relaxed);
        if menu != 0 && !MENU_PINNED.load(Ordering::Relaxed) {
            let info = &*(lp.0 as *const MSLLHOOKSTRUCT);
            let mut r = RECT::default();
            let _ = GetWindowRect(HWND(menu as _), &mut r);
            let p = info.pt;
            if p.x < r.left || p.x >= r.right || p.y < r.top || p.y >= r.bottom {
                let _ = PostMessageW(Some(HWND(MAIN_HWND.load(Ordering::Relaxed) as _)), WM_CLOSE_MENU, WPARAM(0), LPARAM(0));
            }
        }
    }
    CallNextHookEx(None, code, wp, lp)
}

pub fn set_mouse_hook(on: bool) {
    unsafe {
        let cur = MOUSE_HOOK.load(Ordering::Relaxed);
        if on && cur == 0 {
            let inst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
            if let Ok(h) = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), Some(inst), 0) {
                MOUSE_HOOK.store(h.0 as isize, Ordering::Relaxed);
            }
        } else if !on && cur != 0 {
            let _ = UnhookWindowsHookEx(HHOOK(cur as _));
            MOUSE_HOOK.store(0, Ordering::Relaxed);
        }
    }
}

/// Brings a window to the front even when Windows would normally refuse
/// (e.g. right after a tray click), so the menu gets keyboard focus.
pub fn force_foreground(hwnd: HWND) {
    unsafe {
        let fg = GetForegroundWindow();
        let fg_thread = GetWindowThreadProcessId(fg, None);
        let me = windows::Win32::System::Threading::GetCurrentThreadId();
        // Joining a hung app's input queue would hang Hush too.
        let hung = !fg.0.is_null() && IsHungAppWindow(fg).as_bool();
        if fg_thread != 0 && fg_thread != me && !hung {
            let _ = windows::Win32::System::Threading::AttachThreadInput(me, fg_thread, true);
            let _ = SetForegroundWindow(hwnd);
            let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(hwnd));
            let _ = windows::Win32::System::Threading::AttachThreadInput(me, fg_thread, false);
        } else {
            let _ = SetForegroundWindow(hwnd);
        }
    }
}
const TIMER_ID: usize = 1;
/// Settings are saved shortly after the last change instead of on every
/// slider step.
const SAVE_TIMER_ID: usize = 2;
/// Clears a copied one-time code from the clipboard after a minute.
const CLIP_TIMER_ID: usize = 3;
const CLIP_CLEAR_MS: u32 = 60_000;
/// Clipboard sequence number right after Hush copied a code.
static CLIP_SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// COM for a worker thread (multithreaded). Uninitialises on drop, if it
/// was this guard that initialised it.
pub struct ComGuard(bool);

impl ComGuard {
    pub fn mta() -> Self {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
        ComGuard(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { windows::Win32::System::Com::CoUninitialize() };
        }
    }
}

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

/// Largest hush.log before it's moved to hush.log.old and started fresh.
const LOG_MAX: u64 = 1024 * 1024;

pub fn log(msg: &str) {
    let path = config::data_dir().join("hush.log");
    if std::fs::metadata(&path).map(|m| m.len() > LOG_MAX).unwrap_or(false) {
        let _ = std::fs::rename(&path, path.with_extension("log.old"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let t = unsafe { GetLocalTime() };
        let _ = writeln!(f, "{:04}-{:02}-{:02} {:02}:{:02}:{:02}  {msg}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond);
    }
}

/// Like `log`, but at most once a minute per `key`, for errors that could
/// otherwise repeat every frame or every poll.
pub fn log_every_minute(key: &str, msg: &str) {
    static LAST: std::sync::Mutex<Vec<(String, Instant)>> = std::sync::Mutex::new(Vec::new());
    let Ok(mut last) = LAST.lock() else { return };
    if let Some(e) = last.iter_mut().find(|e| e.0 == key) {
        if e.1.elapsed().as_secs() < 60 {
            return;
        }
        e.1 = Instant::now();
    } else {
        last.push((key.to_string(), Instant::now()));
    }
    drop(last);
    log(msg);
}

// ---------------------------------------------------------------- animation

/// Entrance/exit curves. Returns (opacity, x offset toward the screen edge,
/// y offset, zoom). Offsets are in logical px.
pub fn anim(kind: &str, t: f32, out: bool) -> (f32, f32, f32, f32) {
    let t = t.clamp(0.0, 1.0);
    let cubic = |t: f32| 1.0 - (1.0 - t).powi(3);
    let back = |t: f32, s: f32| {
        let u = t - 1.0;
        1.0 + (s + 1.0) * u * u * u + s * u * u
    };
    if out {
        let e = t * t;
        return match kind {
            "pop" => (1.0 - e, 0.0, 0.0, 1.0 - 0.12 * e),
            "fade" => (1.0 - t, 0.0, 0.0, 1.0),
            "drop" => (1.0 - e, 0.0, e * 18.0, 1.0),
            _ => (1.0 - e, e * 26.0, 0.0, 1.0),
        };
    }
    match kind {
        "pop" => ((t * 2.2).min(1.0), 0.0, 0.0, 0.82 + 0.18 * back(t, 2.2)),
        "fade" => (t * t * (3.0 - 2.0 * t), 0.0, 0.0, 1.0),
        "bounce" => ((t * 2.0).min(1.0), (1.0 - back(t, 2.6)) * 52.0, 0.0, 1.0),
        "drop" => ((t * 2.0).min(1.0), 0.0, -(1.0 - back(t, 1.8)) * 30.0, 1.0),
        _ => (cubic(t), (1.0 - cubic(t)) * 36.0, 0.0, 1.0),
    }
}

pub fn anim_secs(kind: &str, speed: f32, out: bool) -> f32 {
    let base = if out {
        0.18
    } else {
        match kind {
            "pop" | "bounce" | "drop" => 0.34,
            "fade" => 0.26,
            _ => 0.22,
        }
    };
    base / speed.clamp(0.3, 3.0)
}

// ---------------------------------------------------------------- state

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
    dx: f32,
    dy: f32,
    zoom: f32,
    x: f32,
    y: f32,
    target_y: f32,
    hover: bool,
    close_hover: bool,
    tracking: bool,
    /// hovered: grown to show the whole message
    expanded: bool,
    /// which action button is under the mouse (0 = Reply, 1 = Open), -1 none
    button_hover: i8,
    /// Some while typing a reply right in the card
    draft: Option<String>,
    /// the window that had focus before typing started (gets it back after)
    back_to: isize,
    draft_since: Instant,
    /// "Sending…" / "Sent" shown in place of the buttons
    status: Option<&'static str>,
    /// one-time code found in the message (offered as "Copy 482913")
    otp: Option<String>,
    /// first half of an emoji typed into the reply box (UTF-16 high surrogate)
    high: u16,
    /// when "Sending…" started (a stuck reply gives up after a while)
    sending_since: Instant,
    /// screen x where the left button went down (a swipe may follow)
    press_x: Option<i32>,
    /// the card is following the mouse sideways
    swiping: bool,
    /// how far it's been swiped, in DIPs (right is positive)
    swipe: f32,
    /// swiped away to the right: flying off the screen
    flung: bool,
}

/// Shared state for the tray menu and the settings window.
pub struct PanelState {
    pub panel: Panel,
    pub hits: Vec<Hit>,
    pub mouse: (f32, f32),
    pub hover: Option<Act>,
    pub pressed: Option<Act>,
    pub opened: Instant,
    pub animating: bool,
    pub tracking: bool,
}

impl PanelState {
    fn new(panel: Panel) -> Self {
        Self { panel, hits: vec![], mouse: (-1.0, -1.0), hover: None, pressed: None, opened: Instant::now(), animating: true, tracking: false }
    }
}

pub struct SettingsState {
    pub ps: PanelState,
    pub tab: u8,
    pub scroll: [f32; 9],
    pub content_h: f32,
    pub preview_start: Instant,
    pub preview_app: Option<String>,
}

pub struct App {
    pub cfg: Config,
    pub gfx: Gfx,
    cards: Vec<Card>, // index 0 = newest
    main: HWND,
    rx: Receiver<Notif>,
    pub paused: bool,
    timer_on: bool,
    last_tick: Instant,
    work: RECT,
    pub skins: Vec<skins::Skin>,
    pub menu: Option<PanelState>,
    pub menu_pinned: bool,
    /// rows of skin tiles in the tray menu (set when it opens)
    pub menu_rows: usize,
    menu_closed: Instant,
    pub settings: Option<SettingsState>,
    pub anims: HashMap<String, f32>,
    drag: Option<(Num, (f32, f32))>,
    /// the position picker's card is being dragged
    pub pos_drag: bool,
    /// notifications shown in the last few seconds (to skip repeats)
    recent: Vec<(String, Instant)>,
    /// recent notifications, newest first (memory only)
    pub history: std::collections::VecDeque<Hist>,
    /// when "Copy log" last worked, for its "Copied" label
    pub log_copied: Option<Instant>,
    /// the "now playing" island (None while turned off)
    pub island: Option<island::Island>,
    /// room the island takes at the top, as the cards last made it
    island_room: Option<(u8, f32)>,
    pub shown_today: u32,
    save_pending: bool,
    /// a newer Hush on GitHub (e.g. "0.3.7")
    pub update: Option<String>,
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

/// Work area of the monitor under the mouse (for the tray menu and settings).
pub fn work_area_at_cursor() -> RECT {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(mon, &mut mi).as_bool() {
            return mi.rcWork;
        }
    }
    work_area()
}

/// Scale of the main display (where cards appear), read fresh each time so
/// a change to Windows' display scaling is picked up without a restart.
pub fn primary_scale() -> f32 {
    use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTOPRIMARY};
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    unsafe {
        let mon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let (mut x, mut y) = (0u32, 0u32);
        let dpi = if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut x, &mut y).is_ok() && x > 0 { x } else { GetDpiForSystem() };
        (dpi as f32 / 96.0).clamp(0.5, 5.0)
    }
}

/// Work area of the main display (cards go where Windows' own banners go).
pub fn work_area() -> RECT {
    let mut r = RECT::default();
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut r as *mut RECT as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
    }
    r
}

pub fn shell_open(target: &str, args: Option<&str>) {
    unsafe {
        let t = HSTRING::from(target);
        let a = args.map(HSTRING::from);
        ShellExecuteW(None, w!("open"), &t, a.as_ref().map(|h| PCWSTR(h.as_ptr())).unwrap_or(PCWSTR::null()), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

pub fn sample_notif(app: Option<&str>) -> Notif {
    Notif {
        id: 0,
        app: app.unwrap_or("Hush").into(),
        aumid: String::new(),
        title: "Lianna sent you a message".into(),
        body: "This is a live preview. Every change you make shows up here straight away.".into(),
        icon: None,
        photo: None,
    }
}

// ---------------------------------------------------------------- startup key

fn exe_path() -> String {
    std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default()
}

pub fn startup_enabled() -> bool {
    if packaged::is_packaged() {
        return packaged::startup_enabled();
    }
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, w!("hush"), RRF_RT_REG_SZ, None, None, None).is_ok() }
}

fn set_startup(on: bool) {
    if packaged::is_packaged() {
        packaged::set_startup(on);
        return;
    }
    unsafe {
        if on {
            let val: Vec<u16> = format!("\"{}\"", exe_path()).encode_utf16().chain(Some(0)).collect();
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, RUN_KEY, w!("hush"), REG_SZ.0, Some(val.as_ptr() as *const _), (val.len() * 2) as u32);
        } else {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, w!("hush"));
        }
    }
}

/// Text on the clipboard, for Ctrl+V in the reply box.
fn clipboard_text() -> String {
    use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    const CF_UNICODETEXT: u32 = 13;
    unsafe {
        if OpenClipboard(None).is_err() {
            return String::new();
        }
        let mut out = String::new();
        if let Ok(h) = GetClipboardData(CF_UNICODETEXT) {
            let g = windows::Win32::Foundation::HGLOBAL(h.0);
            // Other apps put this text there and may leave off the final 0,
            // so never read past the memory block itself.
            let max = (windows::Win32::System::Memory::GlobalSize(g) / 2).min(4000);
            let p = GlobalLock(g) as *const u16;
            if !p.is_null() {
                let mut n = 0;
                while n < max && *p.add(n) != 0 {
                    n += 1;
                }
                out = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
                let _ = GlobalUnlock(g);
            }
        }
        let _ = CloseClipboard();
        out
    }
}

/// Puts text on the clipboard, kept out of clipboard history (Win+V) and
/// cloud clipboard, since it's usually a one-time code.
fn set_clipboard_text(text: &str) -> bool {
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData};
    use windows::Win32::Foundation::GlobalFree;
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    const CF_UNICODETEXT: u32 = 13;
    unsafe fn put(format: u32, bytes: &[u8]) -> bool {
        let Ok(g) = GlobalAlloc(GMEM_MOVEABLE, bytes.len()) else { return false };
        let p = GlobalLock(g) as *mut u8;
        if p.is_null() {
            let _ = GlobalFree(Some(g));
            return false;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
        let _ = GlobalUnlock(g);
        if SetClipboardData(format, Some(HANDLE(g.0))).is_ok() {
            true
        } else {
            // still ours if the clipboard didn't take it
            let _ = GlobalFree(Some(g));
            false
        }
    }
    unsafe {
        let main = HWND(MAIN_HWND.load(Ordering::Relaxed) as _);
        if OpenClipboard(Some(main)).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
        let ok = put(CF_UNICODETEXT, bytes);
        let zero = 0u32.to_le_bytes();
        let _ = put(RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing")), &zero);
        let _ = put(RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory")), &zero);
        let _ = put(RegisterClipboardFormatW(w!("CanUploadToCloudClipboard")), &zero);
        let _ = CloseClipboard();
        ok
    }
}

/// Hush used to be called notipop. If an old notipop is still running (for
/// example from its own "start with Windows" entry), it would show every
/// notification a second time, so close it and move its startup entry over.
fn close_old_versions() {
    unsafe {
        if let Ok(old) = FindWindowW(w!("notipop.main"), None) {
            let _ = PostMessageW(Some(old), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        if packaged::is_packaged() {
            // Store installs can't edit the real startup list (their registry
            // writes are kept private to the app), so only read the state.
            packaged::refresh_startup();
            return;
        }
        let had_old = RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, w!("notipop"), RRF_RT_REG_SZ, None, None, None).is_ok();
        if had_old {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, w!("notipop"));
            set_startup(true);
        } else if startup_enabled() {
            // Keep the startup entry pointing at this copy of hush.exe.
            set_startup(true);
        }
    }
}

fn pick_wav(owner: HWND) -> Option<String> {
    unsafe {
        let mut buf = [0u16; 520];
        let filter: Vec<u16> = "Sounds (*.wav, *.mp3, *.wma, *.m4a)\0*.wav;*.mp3;*.wma;*.m4a\0All files\0*.*\0\0".encode_utf16().collect();
        let mut ofn = OPENFILENAMEW {
            lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: owner,
            lpstrFilter: PCWSTR(filter.as_ptr()),
            lpstrFile: windows::core::PWSTR(buf.as_mut_ptr()),
            nMaxFile: buf.len() as u32,
            Flags: OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR,
            ..Default::default()
        };
        if GetOpenFileNameW(&mut ofn).as_bool() {
            let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
            Some(String::from_utf16_lossy(&buf[..n]))
        } else {
            None
        }
    }
}

/// Longest reply that can be typed or pasted into a card.
const MAX_REPLY: usize = 2000;
/// Shown on a card when a reply couldn't be sent; the text is kept.
const NOT_SENT: &str = "Not sent · Enter to try again";

pub const SOUNDS: [&str; 6] = ["off", "soft", "chime", "mail", "pop", "custom"];

fn play_sound(cfg: &Config) {
    // Windows' own notification sounds, from C:\Windows\Media. (The old
    // "Notification.IM"-style names have no sound set on most Windows 11 PCs,
    // which is why they played nothing.)
    let files: &[&str] = match cfg.effects.sound.as_str() {
        "soft" => &["Windows Notify Messaging.wav", "Windows Notify.wav"],
        "chime" => &["Windows Notify Calendar.wav", "chimes.wav"],
        "mail" => &["Windows Notify Email.wav", "notify.wav"],
        "pop" => &["Windows Notify System Generic.wav", "Windows Notify.wav"],
        "custom" => {
            play_file(&cfg.effects.sound_file);
            return;
        }
        _ => return,
    };
    let media = std::env::var("WINDIR").map(|w| std::path::PathBuf::from(w).join("Media")).unwrap_or_default();
    match files.iter().map(|f| media.join(f)).find(|p| p.exists()) {
        Some(p) => play_file(&p.to_string_lossy()),
        None => unsafe {
            let _ = PlaySoundW(w!("SystemNotification"), None, SND_ALIAS | SND_ASYNC | SND_NODEFAULT);
        },
    }
}

/// Plays a sound file without waiting. WAV goes through PlaySound; MP3, WMA
/// and M4A through Windows' media player (MCI).
fn play_file(path: &str) {
    use windows::Win32::Media::Multimedia::mciSendStringW;
    if path.is_empty() || !std::path::Path::new(path).exists() || path.contains('"') {
        return;
    }
    unsafe {
        let _ = mciSendStringW(w!("close hushsnd"), None, None);
        if path.to_ascii_lowercase().ends_with(".wav") {
            let _ = PlaySoundW(&HSTRING::from(path), None, SND_FILENAME | SND_ASYNC | SND_NODEFAULT);
        } else {
            let open = HSTRING::from(format!("open \"{path}\" type mpegvideo alias hushsnd"));
            if mciSendStringW(&open, None, None) == 0 {
                let _ = mciSendStringW(w!("play hushsnd from 0"), None, None);
            }
        }
    }
}

// ---------------------------------------------------------------- numbers

pub fn num_range(n: Num) -> (f32, f32, f32) {
    match n {
        Num::Width => (240.0, 460.0, 10.0),
        Num::Radius => (0.0, 24.0, 1.0),
        Num::TitleSize => (10.0, 18.0, 0.5),
        Num::BodySize => (9.0, 16.0, 0.5),
        Num::BodyLines => (0.0, 4.0, 1.0),
        Num::Duration => (0.0, 20.0, 1.0),
        Num::MaxVisible => (1.0, 6.0, 1.0),
        Num::Margin => (0.0, 40.0, 1.0),
        Num::Gap => (0.0, 20.0, 1.0),
        Num::Speed => (0.5, 2.0, 0.1),
        Num::Opacity => (0.3, 1.0, 0.01),
        Num::IslandHide => (0.0, 60.0, 1.0),
    }
}

pub fn num_get(cfg: &Config, n: Num) -> f32 {
    let a = &cfg.appearance;
    let b = &cfg.behavior;
    match n {
        Num::Width => a.width,
        Num::Radius => a.corner_radius,
        Num::TitleSize => a.title_size,
        Num::BodySize => a.body_size,
        Num::BodyLines => a.body_lines as f32,
        Num::Duration => b.duration_secs,
        Num::MaxVisible => b.max_visible as f32,
        Num::Margin => b.margin,
        Num::Gap => b.gap,
        Num::Speed => cfg.effects.speed,
        Num::Opacity => config::parse_color(&a.background).3,
        Num::IslandHide => cfg.island.hide_paused_secs,
    }
}

fn num_set(cfg: &mut Config, n: Num, v: f32) {
    let (lo, hi, step) = num_range(n);
    let v = ((v.clamp(lo, hi) - lo) / step).round() * step + lo;
    let a = &mut cfg.appearance;
    let b = &mut cfg.behavior;
    match n {
        Num::Width => a.width = v,
        Num::Radius => a.corner_radius = v,
        Num::TitleSize => a.title_size = v,
        Num::BodySize => a.body_size = v,
        Num::BodyLines => a.body_lines = v as u32,
        Num::Duration => b.duration_secs = v,
        Num::MaxVisible => b.max_visible = v as usize,
        Num::Margin => b.margin = v,
        Num::Gap => b.gap = v,
        Num::Speed => cfg.effects.speed = (v * 10.0).round() / 10.0,
        Num::Opacity => a.background = config::with_opacity(&a.background, v),
        Num::IslandHide => cfg.island.hide_paused_secs = v,
    }
}

pub fn num_label(cfg: &Config, n: Num) -> String {
    let v = num_get(cfg, n);
    match n {
        Num::Width | Num::Margin | Num::Gap => format!("{v:.0} px"),
        Num::Radius => format!("{v:.0}"),
        Num::TitleSize | Num::BodySize => format!("{v:.1} pt"),
        Num::BodyLines => match v as u32 {
            0 => "hidden".into(),
            1 => "1 line".into(),
            n => format!("{n} lines"),
        },
        Num::Duration => {
            if v <= 0.0 {
                "until closed".into()
            } else {
                format!("{v:.0} s")
            }
        }
        Num::MaxVisible => format!("{v:.0}"),
        Num::Speed => format!("{v:.1}x"),
        Num::Opacity => format!("{:.0}%", v * 100.0),
        Num::IslandHide => {
            if v <= 0.0 {
                "never".into()
            } else {
                format!("after {v:.0} s")
            }
        }
    }
}

pub fn num_frac(cfg: &Config, n: Num) -> f32 {
    let (lo, hi, _) = num_range(n);
    (num_get(cfg, n) - lo) / (hi - lo)
}

pub fn flag_get(app: &App, f: Flag) -> bool {
    let a = &app.cfg.appearance;
    let b = &app.cfg.behavior;
    match f {
        Flag::Enabled => !app.paused,
        Flag::HideBanners => b.hide_windows_banners,
        Flag::Startup => startup_enabled(),
        Flag::Avatar => a.show_avatar,
        Flag::Icons => a.app_icons,
        Flag::Progress => a.show_progress,
        Flag::Time => a.show_time,
        Flag::Shadow => a.shadow,
        Flag::OpenOnClick => b.open_app_on_click,
        Flag::RemoveOnDismiss => b.remove_from_windows_on_dismiss,
        Flag::FollowDnd => b.follow_do_not_disturb,
        Flag::Photos => b.sender_photos,
        Flag::PhotosOnline => b.sender_photos_online,
        Flag::OtpCopy => b.otp_copy,
        Flag::Swipe => b.swipe,
        Flag::FreePlace => b.free_placement,
        Flag::Island => app.cfg.island.enabled,
        Flag::IslandCalls => app.cfg.island.calls,
        Flag::KeepHistory => b.keep_history,
        Flag::IslandSpotify => app.cfg.island.spotify,
        Flag::IslandApple => app.cfg.island.apple_music,
        Flag::IslandPlayer => app.cfg.island.media_player,
        Flag::IslandOther => app.cfg.island.other_players,
        Flag::IslandArt => app.cfg.island.show_art,
        Flag::IslandDark => app.cfg.island.dark,
        Flag::IslandFullscreen => app.cfg.island.hide_fullscreen,
        Flag::Shortcuts => app.cfg.shortcuts.enabled,
        Flag::UpdateCheck => b.check_updates,
    }
}

// ---------------------------------------------------------------- cards

/// Settings used to draw a card. A hovered card is "expanded": it shows the
/// whole message, and a pill becomes a full card so there's room.
pub fn card_cfg(cfg: &Config, expanded: bool, actions: bool) -> std::borrow::Cow<'_, Config> {
    if !expanded {
        return std::borrow::Cow::Borrowed(cfg);
    }
    let mut c = cfg.clone();
    c.appearance.body_lines = 14;
    c.appearance.actions = actions;
    if c.appearance.layout == "pill" {
        c.appearance.layout = "card".into();
        c.appearance.corner_radius = c.appearance.corner_radius.min(18.0);
        c.appearance.show_avatar = true;
    }
    std::borrow::Cow::Owned(c)
}

impl App {
    fn card_size(&self, notif: &Notif, expanded: bool) -> (i32, i32) {
        let s = self.gfx.scale * SHADOW;
        let cfg = card_cfg(&self.cfg, expanded, notif.id != 0);
        let w = (self.gfx.card_width(&cfg) + s * 2.0).ceil() as i32;
        let h = (self.gfx.card_height(&cfg, notif) + s * 2.0).ceil() as i32;
        (w, h)
    }

    /// Re-sizes one card's bitmap to fit its content (after hover/leave).
    /// What swiping a card left does, as shown on it ("" = nothing).
    fn swipe_left_label(&self, i: usize) -> &'static str {
        let c = &self.cards[i];
        if c.notif.id == 0 || c.draft.is_some() || c.status.is_some() {
            ""
        } else if c.otp.is_some() {
            "Copy code"
        } else if config::can_reply(&c.notif.app) {
            "Reply"
        } else {
            "Actions"
        }
    }

    /// The card's first button: Copy the code, Reply right in the card, or
    /// open the notification's actions in Notification Center.
    fn first_action(&mut self, i: usize) {
        let hwnd = self.cards[i].hwnd;
        if self.cards[i].otp.is_some() {
            self.copy_code(i);
            return;
        }
        if config::can_reply(&self.cards[i].notif.app) {
            if !self.cards[i].expanded {
                self.cards[i].expanded = true;
                self.resize_card(i);
            }
            let c = &mut self.cards[i];
            c.draft = Some(String::new());
            c.back_to = unsafe { GetForegroundWindow() }.0 as isize;
            c.draft_since = Instant::now();
            c.button_hover = -1;
            unsafe {
                force_foreground(hwnd);
                let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(hwnd));
            }
            self.render(i);
            return;
        }
        let n = &self.cards[i].notif;
        reply::open(n.title.clone(), n.body.clone());
        self.dismiss_keep(i);
    }

    /// A swipe ended: past the line to the right closes the card, past the
    /// line to the left does its first action; otherwise it springs back.
    fn end_swipe(&mut self, i: usize) {
        let c = &mut self.cards[i];
        c.swiping = false;
        let width = c.w as f32 / self.gfx.scale;
        if c.swipe >= swipe_distance(width, true) {
            c.flung = true;
            if self.cfg.behavior.remove_from_windows_on_dismiss && c.notif.id != 0 {
                listener::remove(c.notif.id);
            }
        } else if c.swipe <= -swipe_distance(width, false) && !self.swipe_left_label(i).is_empty() {
            self.first_action(i);
        }
        self.ensure_timer();
    }

    fn resize_card(&mut self, i: usize) {
        let (w, h) = self.card_size(&self.cards[i].notif, self.cards[i].expanded);
        let c = &mut self.cards[i];
        if w == c.w && h == c.h {
            return;
        }
        unsafe {
            SelectObject(c.mem_dc, c.old);
            let _ = DeleteObject(c.bmp.into());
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
            c.bmp = CreateDIBSection(Some(c.mem_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0).unwrap_or_default();
            c.old = SelectObject(c.mem_dc, c.bmp.into());
            c.w = w;
            c.h = h;
        }
        self.layout();
        // keep the hovered card's edge steady; the others glide
        let c = &mut self.cards[i];
        c.y = c.target_y;
        self.ensure_timer();
    }

    fn layout(&mut self) {
        let s = self.gfx.scale * SHADOW;
        let b = &self.cfg.behavior;
        let margin = b.margin * self.gfx.scale;
        let gap = b.gap * self.gfx.scale;
        let (col, mut row) = b.grid();
        let cw = self.gfx.card_width(&self.cfg);
        let w = &self.work;
        let (wl, wt, wr, wb) = (w.left as f32, w.top as f32, w.right as f32, w.bottom as f32);
        let free = b.position == "free";
        let x = if free {
            // centred on the spot, but never off the screen
            (wl + b.free_x * (wr - wl) - cw / 2.0).clamp(wl + margin, (wr - margin - cw).max(wl + margin)) - s
        } else {
            match col {
                0 => wl + margin - s,
                2 => wr - margin - cw - s,
                _ => (wl + wr) / 2.0 - cw / 2.0 - s,
            }
        };
        // middle row: the whole stack is centred vertically, newest on top
        let total: f32 = self.cards.iter().map(|c| c.h as f32 - s * 2.0).sum::<f32>() + gap * self.cards.len().saturating_sub(1) as f32;
        let mut cursor = if free {
            // the newest card is centred on the spot; the rest stack away from
            // the nearer edge (down in the top half, up in the bottom half)
            let first = self.cards.first().map(|c| c.h as f32 - s * 2.0).unwrap_or(0.0);
            let spot = wt + b.free_y * (wb - wt);
            if b.free_y < 0.5 {
                row = 0;
                (spot - first / 2.0).clamp(wt + margin, (wb - margin - total).max(wt + margin))
            } else {
                row = 2;
                (spot + first / 2.0).clamp((wt + margin + total).min(wb - margin), wb - margin)
            }
        } else {
            match row {
                0 => wt + margin,
                2 => wb - margin,
                _ => (wt + wb) / 2.0 - total / 2.0,
            }
        };
        // the island sits at the top: cards in the same column start below it
        let island_col = match b.grid().0 {
            _ if free => {
                let fx = b.free_x;
                if fx < 1.0 / 3.0 { 0 } else if fx > 2.0 / 3.0 { 2 } else { 1 }
            }
            c => c,
        };
        if let Some((icol, room)) = self.island_room {
            let below = wt + room * self.gfx.scale;
            if row == 0 && (icol == island_col || (icol == 1 && cw > (wr - wl) / 3.0)) && cursor < below {
                cursor = below;
            }
        }
        for c in self.cards.iter_mut() {
            let ch = c.h as f32 - s * 2.0;
            c.x = x;
            if row == 2 {
                c.target_y = cursor - ch - s;
                cursor -= ch + gap;
            } else {
                c.target_y = cursor - s;
                cursor += ch + gap;
            }
        }
    }

    fn add(&mut self, notif: Notif, duration: f32, force: bool) {
        // History: everything that isn't muted, also while paused or in Do not disturb
        if notif.id != 0 && self.cfg.behavior.keep_history && !self.cfg.is_muted(&notif.app) {
            let key = repeat_key(&notif);
            let repeat = self.history.front().is_some_and(|h| repeat_key(&Notif { id: 1, app: h.app.clone(), aumid: String::new(), title: h.title.clone(), body: h.body.clone(), icon: None, photo: None }) == key);
            if !repeat {
                let quiet = self.paused || (self.cfg.behavior.follow_do_not_disturb && quiet::active());
                self.history.push_front(Hist { app: notif.app.clone(), aumid: notif.aumid.clone(), title: notif.title.clone(), body: notif.body.clone(), time: now_hhmm(), icon: notif.photo.clone().or_else(|| notif.icon.clone()), quiet });
                self.history.truncate(HISTORY_MAX);
                if let Some(s) = self.settings.as_mut() {
                    if s.tab == 7 {
                        s.ps.animating = true;
                    }
                }
            }
        }
        if !force && (self.paused || self.cfg.is_muted(&notif.app)) {
            return;
        }
        // An incoming call goes to the island (with Answer / Decline), even
        // in Do not disturb: Windows lets calls ring through too.
        if notif.id != 0 && self.cfg.island.enabled && self.cfg.island.calls && listener::is_call(&notif.title, &notif.body) {
            if let Some(is) = self.island.as_mut() {
                is.set_call(&notif);
                self.island_tick();
                return;
            }
        }
        // Windows' Do not disturb / Focus: the notification still goes to
        // Notification Center, Hush just doesn't pop it up.
        if !force && self.cfg.behavior.follow_do_not_disturb && quiet::active() {
            return;
        }
        // Some apps (WhatsApp) post the same message twice in a row. Show it
        // once: if it's still on screen, just give that card its time back.
        if notif.id != 0 {
            let key = repeat_key(&notif);
            let now = Instant::now();
            if let Some(c) = self.cards.iter_mut().find(|c| c.notif.id != 0 && !c.flung && matches!(c.phase, Phase::In | Phase::Hold) && repeat_key(&c.notif) == key) {
                c.remaining = c.remaining.max(c.duration);
                c.notif.id = notif.id; // the newer copy is the one Windows keeps
                return;
            }
            self.recent.retain(|(_, t)| now.duration_since(*t) < REPEAT_WINDOW);
            if self.recent.iter().any(|(k, _)| *k == key) {
                return;
            }
            self.recent.push((key, now));
            if self.recent.len() > 16 {
                self.recent.remove(0);
            }
        }
        let rule = self.cfg.rule(&notif.app).cloned();
        let duration = rule.as_ref().and_then(|r| r.duration_secs).unwrap_or(duration);
        if !rule.map(|r| r.silent).unwrap_or(false) {
            play_sound(&self.cfg);
        }
        let otp = if self.cfg.behavior.otp_copy && notif.id != 0 { otp::find(&notif.title, &notif.body) } else { None };
        let (w, h) = self.card_size(&notif, false);
        self.shown_today += 1;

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
                dx: 0.0,
                dy: 0.0,
                zoom: 1.0,
                x: 0.0,
                y: 0.0,
                target_y: 0.0,
                hover: false,
                close_hover: false,
                tracking: false,
                expanded: false,
                button_hover: -1,
                draft: None,
                back_to: 0,
                draft_since: Instant::now(),
                status: None,
                otp,
                high: 0,
                sending_since: Instant::now(),
                press_x: None,
                swiping: false,
                swipe: 0.0,
                flung: false,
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
            let (a, dx, dy, z) = anim(&self.cfg.effects.animation, 0.0, false);
            first.alpha = a;
            first.dx = dx;
            first.dy = dy;
            first.zoom = z;
            self.render(0);
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            self.ensure_timer();
        }
    }

    /// Typing in a card's reply box. `ch` is a WM_CHAR code (0x1b = Escape).
    /// Emoji arrive as two codes (a UTF-16 surrogate pair) and are joined.
    fn reply_key(&mut self, hwnd: HWND, ch: u32) {
        let Some(i) = self.index_of(hwnd) else { return };
        if self.cards[i].status == Some(NOT_SENT) {
            // Any key clears the note; Enter sends again, other keys edit.
            self.cards[i].status = None;
            if ch == 0x0d {
                self.send_reply(i);
                return;
            }
        }
        if self.cards[i].status.is_some() {
            return;
        }
        let Some(draft) = self.cards[i].draft.as_mut() else { return };
        match ch {
            0x1b => {
                self.cards[i].draft = None;
                if !self.cards[i].hover {
                    self.cards[i].expanded = false;
                    self.resize_card(i);
                }
            }
            0x0d => {
                self.send_reply(i);
                return;
            }
            0x08 => {
                draft.pop();
            }
            0x7f => {
                // Ctrl+Backspace: delete the last word
                let t = draft.trim_end().len();
                draft.truncate(t);
                let cut = draft.rfind(' ').map(|p| p + 1).unwrap_or(0);
                draft.truncate(cut);
            }
            0x16 => {
                let room = MAX_REPLY.saturating_sub(draft.chars().count());
                let paste: String = clipboard_text().replace(['\r', '\n'], " ").chars().filter(|c| !c.is_control()).take(room).collect();
                draft.push_str(&paste);
            }
            0x01 => {} // Ctrl+A
            0xD800..=0xDBFF => {
                // first half of an emoji; the second half comes next
                self.cards[i].high = ch as u16;
                return;
            }
            0xDC00..=0xDFFF => {
                let hi = std::mem::take(&mut self.cards[i].high);
                let draft = self.cards[i].draft.get_or_insert_with(String::new);
                if hi != 0 && draft.chars().count() < MAX_REPLY {
                    let cp = 0x10000 + (((hi as u32) - 0xD800) << 10) + (ch - 0xDC00);
                    if let Some(c) = char::from_u32(cp) {
                        draft.push(c);
                    }
                }
            }
            c if c >= 0x20 => {
                if let Some(c) = char::from_u32(c) {
                    if draft.chars().count() < MAX_REPLY {
                        draft.push(c);
                    }
                }
            }
            _ => {}
        }
        self.cards[i].draft_since = Instant::now();
        self.render(i);
    }

    /// Sends the typed reply through the notification itself, in the background.
    fn send_reply(&mut self, i: usize) {
        let c = &mut self.cards[i];
        if c.status == Some("Sending…") {
            return; // already on its way
        }
        let text = c.draft.clone().unwrap_or_default().trim().to_string();
        if text.is_empty() {
            return;
        }
        c.status = Some("Sending…");
        c.sending_since = Instant::now();
        reply::send(c.notif.title.clone(), c.notif.body.clone(), text, self.main.0 as isize, c.hwnd.0 as isize, c.back_to);
        self.render(i);
    }

    /// Saves hush.toml half a second after the last change.
    fn save_soon(&mut self) {
        self.save_pending = true;
        unsafe {
            SetTimer(Some(self.main), SAVE_TIMER_ID, 500, None);
        }
    }

    fn flush_save(&mut self) {
        if self.save_pending {
            self.save_pending = false;
            config::save(&self.cfg);
        }
        unsafe {
            let _ = KillTimer(Some(self.main), SAVE_TIMER_ID);
        }
    }

    /// Quits at once: hides everything first so nothing lingers on screen,
    /// saves, removes the tray icon and hooks, then ends the process without
    /// waiting on the background notification reader.
    fn quit(&mut self) -> ! {
        unsafe {
            if let Some(m) = &self.menu {
                let _ = ShowWindow(m.panel.hwnd, SW_HIDE);
            }
            if let Some(s) = &self.settings {
                let _ = ShowWindow(s.ps.panel.hwnd, SW_HIDE);
            }
            for c in &self.cards {
                let _ = ShowWindow(c.hwnd, SW_HIDE);
            }
            self.flush_save();
            set_mouse_hook(false);
            banner::set(false, &[]);
            let nid = NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: self.main, uID: 1, ..Default::default() };
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            let _ = windows::Win32::System::Threading::TerminateProcess(windows::Win32::System::Threading::GetCurrentProcess(), 0);
        }
        std::process::exit(0)
    }

    pub fn ensure_timer(&mut self) {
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
        let (ox, oy) = config::anim_offset(&self.cfg.behavior, &self.cfg.effects.from, c.dx, c.dy);
        let st = DrawState {
            notif: &c.notif,
            time: &c.time,
            hover: c.hover,
            close_hover: c.close_hover,
            progress: if c.duration > 0.0 { c.remaining / c.duration } else { 1.0 },
            zoom: c.zoom,
            button_hover: c.button_hover,
            draft: c.draft.as_deref(),
            caret: (c.draft_since.elapsed().as_millis() / 530) % 2 == 0,
            status: c.status,
            otp: c.otp.as_deref(),
        };
        if let Ok(b) = self.gfx.begin(c.mem_dc, c.w, c.h) {
            let cfg = card_cfg(&self.cfg, c.expanded, c.notif.id != 0);
            self.gfx.draw_card(&b, &cfg, &st, 0.0, 0.0, &Matrix3x2::identity());
            if c.swipe != 0.0 && !c.flung {
                let amount = c.swipe / swipe_distance(c.w as f32 / self.gfx.scale, c.swipe > 0.0);
                let label = if c.swipe > 0.0 { "Close" } else { self.swipe_left_label(i) };
                if !label.is_empty() {
                    self.gfx.draw_swipe_hint(&b, &cfg, &c.notif, amount, label);
                }
            }
            if let Err(e) = self.gfx.end() {
                log_every_minute("draw", &format!("draw failed: {e}"));
            }
        }
        unsafe {
            let sc = self.gfx.scale;
            let dst = POINT { x: (c.x + (ox + c.swipe) * sc).round() as i32, y: (c.y + oy * sc).round() as i32 };
            // fade a little as it's swiped away to the right
            let fade = if c.swipe > 0.0 { 1.0 - (c.swipe / (c.w as f32 / sc)).clamp(0.0, 1.0) * 0.8 } else { 1.0 };
            let size = SIZE { cx: c.w, cy: c.h };
            let src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: ((c.alpha * fade).clamp(0.0, 1.0) * 255.0) as u8,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let _ = UpdateLayeredWindow(c.hwnd, None, Some(&dst), Some(&size), Some(c.mem_dc), Some(&src), COLORREF(0), Some(&blend), ULW_ALPHA);
        }
    }

    fn tick(&mut self) {
        let now = Instant::now();
        let dt = (now - self.last_tick).as_secs_f32().min(0.1);
        self.last_tick = now;
        let kind = self.cfg.effects.animation.clone();
        let t_in = anim_secs(&kind, self.cfg.effects.speed, false);
        let t_out = anim_secs(&kind, self.cfg.effects.speed, true);
        for c in self.cards.iter_mut() {
            match c.phase {
                Phase::In => {
                    c.t = (c.t + dt / t_in).min(1.0);
                    (c.alpha, c.dx, c.dy, c.zoom) = anim(&kind, c.t, false);
                    if c.t >= 1.0 {
                        c.phase = Phase::Hold;
                    }
                }
                Phase::Hold => {
                    if c.status == Some("Sending…") && c.sending_since.elapsed().as_secs() > 45 {
                        // the reply never reported back: stop waiting on it
                        c.status = Some("Not sent");
                        c.remaining = 2.5;
                        c.hover = false;
                    }
                    let done = c.status.is_some_and(|s| s != "Sending…" && s != NOT_SENT);
                    if (!c.hover || done) && c.draft.is_none() && c.status != Some("Sending…") && c.duration > 0.0 {
                        c.remaining -= dt;
                    }
                    if (c.duration > 0.0 || done) && c.remaining <= 0.0 {
                        c.remaining = 0.0;
                        c.phase = Phase::Out;
                        c.t = 0.0;
                    }
                }
                Phase::Out => {
                    c.t = (c.t + dt / t_out).min(1.0);
                    (c.alpha, c.dx, c.dy, c.zoom) = anim(&kind, c.t, true);
                    if c.t >= 1.0 {
                        c.phase = Phase::Dead;
                    }
                }
                Phase::Dead => {}
            }
            c.y += (c.target_y - c.y) * (dt * 14.0).min(1.0);
            if c.flung {
                // keep going right until it's off the card's own width
                c.swipe += (900.0 + c.swipe * 6.0) * dt;
                if c.swipe > c.w as f32 / self.gfx.scale {
                    c.phase = Phase::Dead;
                }
            } else if !c.swiping && c.swipe != 0.0 {
                // let go before the line: spring back into place
                c.swipe -= c.swipe * (dt * 16.0).min(1.0);
                if c.swipe.abs() < 0.5 {
                    c.swipe = 0.0;
                }
            }
        }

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

        let ui_busy = self.menu.as_ref().map(|m| m.animating).unwrap_or(false) || self.settings.as_ref().map(|s| s.ps.animating).unwrap_or(false);
        if self.menu.as_ref().map(|m| m.animating).unwrap_or(false) {
            self.draw_menu();
        }
        if self.settings.as_ref().map(|s| s.ps.animating).unwrap_or(false) {
            self.draw_settings();
        }
        if self.cards.is_empty() && !ui_busy && self.timer_on {
            unsafe {
                let _ = KillTimer(Some(self.main), TIMER_ID);
            }
            self.timer_on = false;
        }
    }

    /// Closes a card but leaves the notification in Notification Center.
    fn dismiss_keep(&mut self, i: usize) {
        let c = &mut self.cards[i];
        if c.phase != Phase::Out && c.phase != Phase::Dead {
            c.phase = Phase::Out;
            c.t = 0.0;
        }
        self.ensure_timer();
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

    /// Registers the keyboard shortcuts, and says so once if some are taken.
    fn apply_shortcuts(&mut self) {
        let failed = hotkeys::apply(self.main, &self.cfg.shortcuts);
        if !failed.is_empty() {
            let list = failed.join(", ");
            self.info("Shortcut already in use", &format!("{list} is used by another app. Pick other keys under [shortcuts] in hush.toml."), None);
        }
    }

    /// A shortcut was pressed.
    fn hotkey(&mut self, id: i32) {
        match id {
            hotkeys::DISMISS_ALL => {
                for i in 0..self.cards.len() {
                    if self.cards[i].status == Some("Sending…") {
                        continue;
                    }
                    self.cards[i].draft = None;
                    self.dismiss_keep(i);
                }
            }
            hotkeys::REPLY_LATEST => self.reply_latest(),
            hotkeys::HISTORY => self.apply(Act::OpenHistory),
            hotkeys::ISLAND => {
                let shown = self.island.as_mut().map(|is| is.toggle_peek()).unwrap_or(false);
                if shown {
                    self.island_tick();
                } else {
                    let why = if self.island.is_none() { "The island is off. Turn it on in the tray menu or Customise > Island." } else { "Nothing is playing right now." };
                    let n = Notif { id: 0, app: "Hush".into(), aumid: String::new(), title: "Island".into(), body: why.into(), icon: None, photo: None };
                    self.add(n, 2.5, true);
                }
            }
            hotkeys::QUIET => {
                self.paused = !self.paused;
                let (t, b) = if self.paused { ("Hush paused", "Popups are off. Press the shortcut again to turn them back on.") } else { ("Hush is back", "Popups are on again.") };
                let n = Notif { id: 0, app: "Hush".into(), aumid: String::new(), title: t.into(), body: b.into(), icon: None, photo: None };
                self.add(n, 2.5, true);
                self.redraw_panels();
            }
            _ => {}
        }
    }

    /// Opens the reply box on the newest card that can be replied to.
    fn reply_latest(&mut self) {
        let Some(i) = self.cards.iter().position(|c| {
            c.notif.id != 0 && config::can_reply(&c.notif.app) && c.status.is_none() && matches!(c.phase, Phase::In | Phase::Hold)
        }) else {
            return;
        };
        if !self.cards[i].expanded {
            self.cards[i].expanded = true;
            self.resize_card(i);
        }
        let c = &mut self.cards[i];
        if c.draft.is_none() {
            c.draft = Some(String::new());
            c.back_to = unsafe { GetForegroundWindow() }.0 as isize;
        }
        c.draft_since = Instant::now();
        c.button_hover = -1;
        let hwnd = c.hwnd;
        force_foreground(hwnd);
        unsafe {
            let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(hwnd));
        }
        self.render(i);
        self.ensure_timer();
    }

    /// Copies a card's one-time code and shows "Copied" before it closes.
    fn copy_code(&mut self, i: usize) {
        let Some(code) = self.cards[i].otp.clone() else { return };
        let copied = set_clipboard_text(&code);
        if copied {
            unsafe {
                CLIP_SEQ.store(windows::Win32::System::DataExchange::GetClipboardSequenceNumber(), Ordering::Relaxed);
                SetTimer(Some(self.main), CLIP_TIMER_ID, CLIP_CLEAR_MS, None);
            }
        }
        let c = &mut self.cards[i];
        c.status = Some(if copied { "Copied ✓" } else { "Couldn't copy" });
        c.remaining = c.remaining.min(1.4);
        if c.duration <= 0.0 {
            c.duration = 1.4;
            c.remaining = 1.4;
        }
        c.button_hover = -1;
        self.render(i);
        self.ensure_timer();
    }

    /// The Auto skin follows Windows' light/dark mode and accent colour.
    fn follow_theme(&mut self) {
        if self.cfg.skin != skins::AUTO {
            return;
        }
        let look = skins::auto_look();
        if look != self.cfg.appearance {
            self.cfg.appearance = look;
            self.skins = skins::all();
            self.after_change(true);
        }
    }

    fn index_of(&self, hwnd: HWND) -> Option<usize> {
        self.cards.iter().position(|c| c.hwnd == hwnd)
    }

    /// Re-measures cards after a look change so live cards update too.
    fn refresh_cards(&mut self) {
        for i in 0..self.cards.len() {
            let (w, h) = self.card_size(&self.cards[i].notif, self.cards[i].expanded);
            let c = &mut self.cards[i];
            if w != c.w || h != c.h {
                unsafe {
                    SelectObject(c.mem_dc, c.old);
                    let _ = DeleteObject(c.bmp.into());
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
                    c.bmp = CreateDIBSection(Some(c.mem_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0).unwrap_or_default();
                    c.old = SelectObject(c.mem_dc, c.bmp.into());
                    c.w = w;
                    c.h = h;
                }
            }
        }
        self.layout();
        for i in 0..self.cards.len() {
            self.cards[i].y = self.cards[i].target_y;
            self.render(i);
        }
    }

    /// Windows' display scaling or screens changed: redraw at the new size.
    fn display_changed(&mut self) {
        self.work = work_area();
        let scale = primary_scale();
        if (scale - self.gfx.scale).abs() > 0.01 {
            self.gfx.scale = scale;
            self.gfx.clear_fmts();
            // panels were sized for the old scale
            self.close_menu();
            if self.settings.take().is_some() {
                self.open_settings();
            }
            self.refresh_cards();
            if let Some(mut is) = self.island.take() {
                is.destroy();
            }
            self.apply_island();
        } else {
            self.layout();
        }
        self.ensure_timer();
    }

    /// Turns the island on or off to match the settings.
    fn apply_island(&mut self) {
        let c = &self.cfg.island;
        media::set_allowed(c.spotify, c.apple_music, c.media_player, c.other_players);
        if c.enabled {
            if self.island.is_none() {
                self.island = island::Island::new(&self.gfx);
            }
            media::start(self.main.0 as isize);
            if c.calls {
                callwin::start(self.main.0 as isize);
            } else {
                callwin::stop();
            }
            self.island_media();
        } else {
            media::stop();
            callwin::stop();
            if let Some(mut is) = self.island.take() {
                is.destroy();
            }
            self.island_moved();
        }
    }

    /// media.rs has a new reading.
    fn island_media(&mut self) {
        if let Some(is) = self.island.as_mut() {
            is.set_media(media::current());
        }
        self.island_tick();
    }

    /// The island's timer fired (or something changed).
    pub fn island_tick(&mut self) {
        if let Some(is) = self.island.as_mut() {
            is.tick(&self.gfx, &self.cfg, &self.work);
        }
        self.island_moved();
    }

    /// Cards at the top move down while the island is there (and back up).
    fn island_moved(&mut self) {
        let room = self.island.as_ref().and_then(|is| is.reserved(&self.cfg));
        if room != self.island_room {
            self.island_room = room;
            self.layout();
            self.ensure_timer();
        }
    }

    fn reload(&mut self) {
        let (cfg, err) = config::load();
        self.cfg = cfg;
        self.skins = skins::all();
        self.work = work_area();
        self.after_change(true);
        if let Some(e) = err {
            self.info("Settings file has an error", &e, None);
        }
    }

    fn info(&mut self, title: &str, body: &str, link: Option<&str>) {
        let n = Notif { id: 0, app: "Hush".into(), aumid: link.unwrap_or("").into(), title: title.into(), body: body.into(), icon: None, photo: None };
        self.add(n, 12.0, true);
    }

    fn test_popup(&mut self) {
        let n = Notif {
            id: 0,
            app: "Hush".into(),
            aumid: String::new(),
            title: "Looking good ✨".into(),
            body: "This is a test popup. Hover to pause it, click to dismiss.".into(),
            icon: None,
            photo: None,
        };
        let d = self.cfg.behavior.duration_secs;
        self.add(n, d, true);
    }

    /// Saves settings and updates everything that depends on them.
    fn after_change(&mut self, save: bool) {
        if save {
            self.save_soon();
        }
        banner::set(self.cfg.behavior.hide_windows_banners, &self.cfg.behavior.windows_banner_titles);
        photo::LOCAL.store(self.cfg.behavior.sender_photos, Ordering::Relaxed);
        photo::ONLINE.store(self.cfg.behavior.sender_photos && self.cfg.behavior.sender_photos_online, Ordering::Relaxed);
        update::ENABLED.store(self.cfg.behavior.check_updates, Ordering::Relaxed);
        self.apply_shortcuts();
        self.apply_island();
        self.refresh_cards();
        self.redraw_panels();
    }

    pub fn redraw_panels(&mut self) {
        if self.menu.is_some() {
            self.draw_menu();
        }
        if self.settings.is_some() {
            self.draw_settings();
        }
    }

    fn replay_preview(&mut self) {
        if let Some(s) = self.settings.as_mut() {
            s.preview_start = Instant::now();
            s.ps.animating = true;
        }
        self.ensure_timer();
    }

    // ------------------------------------------------------------ actions

    pub fn apply(&mut self, act: Act) {
        let mut save = true;
        let mut replay = false;
        match act {
            Act::None | Act::DragWindow | Act::Slider(_) => return,
            Act::Close => {
                self.settings = None;
                return;
            }
            Act::Minimize => {
                if let Some(s) = &self.settings {
                    unsafe {
                        let _ = ShowWindow(s.ps.panel.hwnd, SW_MINIMIZE);
                    }
                }
                return;
            }
            Act::Pin => {
                let p = !self.menu_pinned;
                self.set_pinned(p);
                return;
            }
            Act::Tab(t) => {
                if let Some(s) = self.settings.as_mut() {
                    s.tab = t;
                    s.ps.animating = true;
                }
                self.ensure_timer();
                save = false;
                replay = true;
            }
            Act::Toggle(f) => {
                let a = &mut self.cfg.appearance;
                let b = &mut self.cfg.behavior;
                match f {
                    Flag::Enabled => {
                        self.paused = !self.paused;
                        save = false;
                    }
                    Flag::HideBanners => b.hide_windows_banners = !b.hide_windows_banners,
                    Flag::Startup => {
                        set_startup(!startup_enabled());
                        save = false;
                    }
                    Flag::Avatar => a.show_avatar = !a.show_avatar,
                    Flag::Icons => a.app_icons = !a.app_icons,
                    Flag::Progress => a.show_progress = !a.show_progress,
                    Flag::Time => a.show_time = !a.show_time,
                    Flag::Shadow => a.shadow = !a.shadow,
                    Flag::OpenOnClick => b.open_app_on_click = !b.open_app_on_click,
                    Flag::RemoveOnDismiss => b.remove_from_windows_on_dismiss = !b.remove_from_windows_on_dismiss,
                    Flag::FollowDnd => b.follow_do_not_disturb = !b.follow_do_not_disturb,
                    Flag::Photos => b.sender_photos = !b.sender_photos,
                    Flag::PhotosOnline => b.sender_photos_online = !b.sender_photos_online,
                    Flag::OtpCopy => b.otp_copy = !b.otp_copy,
                    Flag::Swipe => b.swipe = !b.swipe,
                    Flag::FreePlace => b.free_placement = !b.free_placement,
                    Flag::Island => self.cfg.island.enabled = !self.cfg.island.enabled,
                    Flag::IslandCalls => self.cfg.island.calls = !self.cfg.island.calls,
                    Flag::KeepHistory => {
                        b.keep_history = !b.keep_history;
                        if !b.keep_history {
                            self.history.clear();
                        }
                    }
                    Flag::IslandSpotify => self.cfg.island.spotify = !self.cfg.island.spotify,
                    Flag::IslandApple => self.cfg.island.apple_music = !self.cfg.island.apple_music,
                    Flag::IslandPlayer => self.cfg.island.media_player = !self.cfg.island.media_player,
                    Flag::IslandOther => self.cfg.island.other_players = !self.cfg.island.other_players,
                    Flag::IslandArt => self.cfg.island.show_art = !self.cfg.island.show_art,
                    Flag::IslandDark => self.cfg.island.dark = !self.cfg.island.dark,
                    Flag::IslandFullscreen => self.cfg.island.hide_fullscreen = !self.cfg.island.hide_fullscreen,
                    Flag::Shortcuts => self.cfg.shortcuts.enabled = !self.cfg.shortcuts.enabled,
                    Flag::UpdateCheck => b.check_updates = !b.check_updates,
                }
                self.ensure_timer();
                if let Some(m) = self.menu.as_mut() {
                    m.animating = true;
                }
                if let Some(s) = self.settings.as_mut() {
                    s.ps.animating = true;
                }
            }
            Act::Position(i) => {
                self.cfg.behavior.position = config::POSITIONS[i as usize % 9].into();
                self.work = work_area();
                self.layout();
                replay = true;
            }
            Act::FreePos(fx, fy) => {
                let b = &mut self.cfg.behavior;
                b.position = "free".into();
                b.free_x = fx.clamp(0.0, 1.0);
                b.free_y = fy.clamp(0.0, 1.0);
                self.work = work_area();
                self.layout();
                replay = true;
            }
            Act::PickerArea => return,
            Act::IslandPos(i) => {
                self.cfg.island.position = ["top-left", "top-center", "top-right"][i as usize % 3].into();
            }
            Act::OpenHistory => {
                self.close_menu();
                self.open_settings();
                if let Some(s) = self.settings.as_mut() {
                    s.tab = 7;
                    s.ps.animating = true;
                }
                self.ensure_timer();
                self.draw_settings();
                return;
            }
            Act::HistoryOpen(i) => {
                if let Some(h) = self.history.get(i) {
                    let a = h.aumid.clone();
                    if !a.is_empty() && !a.chars().any(|ch| ch == '"' || ch.is_control()) {
                        shell_open("explorer.exe", Some(&format!("shell:AppsFolder\\{a}")));
                    } else {
                        // no app to open: show it in Notification Center instead
                        reply::open(h.title.clone(), h.body.clone());
                    }
                }
                return;
            }
            Act::HistoryCopy(i) => {
                if let Some(h) = self.history.get(i) {
                    let text = if h.body.is_empty() { h.title.clone() } else { format!("{}\n{}", h.title, h.body) };
                    set_clipboard_text(&text);
                }
                return;
            }
            Act::HistoryClear => {
                self.history.clear();
                save = false;
            }
            Act::IslandSampleCall => {
                self.cfg.island.enabled = true;
                self.apply_island();
                if let Some(is) = self.island.as_mut() {
                    is.show_sample_call();
                }
                self.island_tick();
            }
            Act::IslandSample => {
                self.cfg.island.enabled = true;
                self.apply_island();
                if let Some(is) = self.island.as_mut() {
                    is.show_sample();
                }
                save = true;
            }
            Act::From(i) => {
                self.cfg.effects.from = ["auto", "top", "bottom", "left", "right"][i as usize % 5].into();
                replay = true;
            }
            Act::Skin(i) => {
                if let Some(sk) = self.skins.get(i) {
                    self.cfg.appearance = sk.look.clone();
                    self.cfg.skin = sk.name.clone();
                    replay = true;
                }
            }
            Act::SaveSkin => {
                if let Some(name) = skins::save_new(&self.cfg.appearance) {
                    self.cfg.skin = name.clone();
                    self.skins = skins::all();
                    self.info("Skin saved", &format!("\"{name}\" is in the skins folder. Share the .toml file with friends!"), None);
                }
            }
            Act::FavSkin(i) => {
                if let Some(sk) = self.skins.get(i) {
                    let name = sk.name.clone();
                    config::toggle_favorite(&mut self.cfg.favorite_skins, &name);
                }
            }
            Act::AllSkins => {
                self.close_menu();
                self.open_settings();
                if let Some(s) = self.settings.as_mut() {
                    s.tab = 0;
                    s.ps.animating = true;
                }
                self.draw_settings();
                return;
            }
            Act::DeleteSkin(i) => {
                if let Some(sk) = self.skins.get(i) {
                    if !sk.builtin {
                        skins::delete(&sk.name.clone());
                        self.skins = skins::all();
                    }
                }
                save = false;
            }
            Act::OpenSkins => {
                let _ = std::fs::create_dir_all(config::skins_dir());
                shell_open(&config::skins_dir().display().to_string(), None);
                self.skins = skins::all();
                save = false;
            }
            Act::Layout(i) => {
                self.cfg.appearance.layout = ["card", "pill", "minimal", "bubble"][i as usize % 4].into();
                self.cfg.skin = "Custom".into();
                replay = true;
            }
            Act::Font(d) => {
                let cur = skins::FONTS.iter().position(|f| *f == self.cfg.appearance.font).unwrap_or(0) as i32;
                let n = skins::FONTS.len() as i32;
                self.cfg.appearance.font = skins::FONTS[((cur + d) % n + n) as usize % n as usize].into();
                self.cfg.skin = "Custom".into();
            }
            Act::Color(slot, c) => {
                let a = &mut self.cfg.appearance;
                match slot {
                    0 => {
                        let op = config::parse_color(&a.background).3;
                        a.background = config::with_opacity(&c, op);
                    }
                    1 => a.border = c,
                    2 => a.text = c,
                    _ => a.muted = c,
                }
                self.cfg.skin = "Custom".into();
            }
            Act::Palette(i) => {
                if let Some((_, p)) = skins::palettes().get(i) {
                    self.cfg.appearance.accents = p.clone();
                    self.cfg.skin = "Custom".into();
                }
            }
            Act::Anim(i) => {
                self.cfg.effects.animation = ["slide", "pop", "fade", "bounce", "drop"][i as usize % 5].into();
                replay = true;
            }
            Act::Sound(i) => {
                let Some(&name) = SOUNDS.get(i as usize) else { return };
                if name == "custom" {
                    // The file dialog runs its own message loop; open it from
                    // the main window, outside this borrow of the app state,
                    // so cards, shortcuts and new notifications keep working.
                    unsafe {
                        let _ = PostMessageW(Some(self.main), WM_PICK_SOUND, WPARAM(0), LPARAM(0));
                    }
                    return;
                }
                self.cfg.effects.sound = name.into();
                play_sound(&self.cfg);
            }
            Act::CycleSound => {
                let cur = SOUNDS.iter().position(|s| *s == self.cfg.effects.sound).unwrap_or(0);
                let mut next = (cur + 1) % SOUNDS.len();
                if SOUNDS[next] == "custom" && self.cfg.effects.sound_file.is_empty() {
                    next = 0;
                }
                self.cfg.effects.sound = SOUNDS[next].into();
                play_sound(&self.cfg);
            }
            Act::RuleMute(app) => {
                let r = self.cfg.rule_mut(&app);
                r.mute = !r.mute;
                self.cfg.tidy_rules();
            }
            Act::RuleAccent(app) => {
                let accents = self.cfg.appearance.accents.clone();
                let r = self.cfg.rule_mut(&app);
                let idx = r.accent.as_ref().and_then(|a| accents.iter().position(|x| x == a));
                r.accent = match idx {
                    None => accents.first().cloned(),
                    Some(i) if i + 1 < accents.len() => Some(accents[i + 1].clone()),
                    Some(_) => None,
                };
                self.cfg.tidy_rules();
                if let Some(s) = self.settings.as_mut() {
                    s.preview_app = Some(app);
                }
            }
            Act::RuleDuration(app) => {
                let steps: [Option<f32>; 6] = [None, Some(3.0), Some(8.0), Some(15.0), Some(0.0), None];
                let r = self.cfg.rule_mut(&app);
                let i = steps.iter().position(|s| *s == r.duration_secs).unwrap_or(0);
                r.duration_secs = steps[(i + 1) % 5];
                self.cfg.tidy_rules();
            }
            Act::Test => {
                self.test_popup();
                save = false;
            }
            Act::OpenSettings => {
                self.close_menu();
                self.open_settings();
                return;
            }
            Act::CopyLog => {
                if set_clipboard_text(&diag::log_for_report()) {
                    self.log_copied = Some(Instant::now());
                }
                save = false;
            }
            Act::OpenLogFolder => {
                shell_open(&config::data_dir().display().to_string(), None);
                save = false;
            }
            Act::OpenToml => {
                shell_open(&config::config_path().display().to_string(), None);
                save = false;
            }
            Act::Reload => {
                self.reload();
                return;
            }
            Act::OpenGithub => {
                shell_open(GITHUB, None);
                save = false;
            }
            Act::OpenUpdate => {
                shell_open(update::LATEST, None);
                save = false;
            }
            Act::OpenWinSettings => {
                shell_open("ms-settings:notifications", None);
                save = false;
            }
            Act::Reset => {
                let known = std::mem::take(&mut self.cfg.known_apps);
                self.cfg = Config::default();
                self.cfg.known_apps = known;
                replay = true;
            }
            Act::Quit => self.quit(),
            Act::Replay => {
                replay = true;
                save = false;
            }
        }
        self.after_change(save);
        if replay {
            self.replay_preview();
        }
    }

    fn slider_to(&mut self, n: Num, track: (f32, f32), mx: f32) {
        let (lo, hi, _) = num_range(n);
        let f = ((mx - track.0) / (track.1 - track.0)).clamp(0.0, 1.0);
        let before = num_get(&self.cfg, n);
        num_set(&mut self.cfg, n, lo + f * (hi - lo));
        if num_get(&self.cfg, n) != before {
            if matches!(n, Num::Width | Num::Radius | Num::TitleSize | Num::BodySize | Num::BodyLines | Num::Opacity) {
                self.cfg.skin = "Custom".into();
            }
            self.after_change(false);
        }
    }

    // ------------------------------------------------------------ panels

    pub fn close_menu(&mut self) {
        MENU_HWND.store(0, Ordering::Relaxed);
        set_mouse_hook(false);
        if self.menu.take().is_some() {
            self.menu_closed = Instant::now();
        }
        self.menu_pinned = false;
        MENU_PINNED.store(false, Ordering::Relaxed);
    }

    pub fn menu_opened(&mut self, hwnd: HWND) {
        MENU_HWND.store(hwnd.0 as isize, Ordering::Relaxed);
        set_mouse_hook(true);
    }

    fn set_pinned(&mut self, on: bool) {
        self.menu_pinned = on;
        MENU_PINNED.store(on, Ordering::Relaxed);
        if let Some(m) = self.menu.as_mut() {
            m.animating = true;
        }
        self.ensure_timer();
    }

    fn panel_kind(&self, hwnd: HWND) -> u8 {
        if self.menu.as_ref().map(|m| m.panel.hwnd == hwnd).unwrap_or(false) {
            1
        } else if self.settings.as_ref().map(|s| s.ps.panel.hwnd == hwnd).unwrap_or(false) {
            2
        } else {
            0
        }
    }

    fn ps_mut(&mut self, kind: u8) -> Option<&mut PanelState> {
        match kind {
            1 => self.menu.as_mut(),
            2 => self.settings.as_mut().map(|s| &mut s.ps),
            _ => None,
        }
    }

    fn redraw(&mut self, kind: u8) {
        match kind {
            1 => self.draw_menu(),
            2 => self.draw_settings(),
            _ => {}
        }
    }
}

// ---------------------------------------------------------------- window procs

unsafe extern "system" fn card_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => {
            // Cards never take focus, except while you type a reply in one.
            let typing = with_app(|app| app.index_of(hwnd).map(|i| app.cards[i].draft.is_some())).flatten().unwrap_or(false);
            return LRESULT(if typing { MA_ACTIVATE } else { MA_NOACTIVATE } as isize);
        }
        WM_CHAR => {
            with_app(|app| app.reply_key(hwnd, wp.0 as u32));
            return LRESULT(0);
        }
        WM_KEYDOWN if wp.0 as u16 == VK_ESCAPE.0 => {
            with_app(|app| app.reply_key(hwnd, 0x1b));
            return LRESULT(0);
        }
        WM_ACTIVATE if (wp.0 & 0xffff) as u32 == WA_INACTIVE => {
            // Clicked away from an empty reply box: put the buttons back.
            with_app(|app| {
                if let Some(i) = app.index_of(hwnd) {
                    if app.cards[i].draft.as_deref() == Some("") {
                        app.cards[i].draft = None;
                        if !app.cards[i].hover {
                            app.cards[i].expanded = false;
                            app.resize_card(i);
                        }
                        app.render(i);
                    }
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
        WM_LBUTTONDOWN => {
            with_app(|app| {
                if let Some(i) = app.index_of(hwnd) {
                    let c = &mut app.cards[i];
                    let can = app.cfg.behavior.swipe && c.draft.is_none() && c.status.is_none() && !c.flung && matches!(c.phase, Phase::In | Phase::Hold);
                    if can {
                        let mut p = POINT::default();
                        let _ = GetCursorPos(&mut p);
                        c.press_x = Some(p.x);
                        SetCapture(hwnd);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_CAPTURECHANGED => {
            // capture taken away mid-swipe (another window, Alt+Tab): put it back
            with_app(|app| {
                if let Some(i) = app.index_of(hwnd) {
                    let c = &mut app.cards[i];
                    c.press_x = None;
                    if c.swiping {
                        c.swiping = false;
                        app.ensure_timer();
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let x = (lp.0 & 0xffff) as i16 as f32;
            let y = ((lp.0 >> 16) & 0xffff) as i16 as f32;
            let swiped = with_app(|app| {
                let i = app.index_of(hwnd)?;
                let start = app.cards[i].press_x?;
                let mut p = POINT::default();
                let _ = GetCursorPos(&mut p);
                let moved = p.x - start;
                let c = &mut app.cards[i];
                if !c.swiping && moved.abs() < (SWIPE_START as f32 * app.gfx.scale) as i32 {
                    return None;
                }
                c.swiping = true;
                c.close_hover = false;
                c.button_hover = -1;
                // left: resist a little past the line, so it feels anchored
                let px = moved as f32 / app.gfx.scale;
                let width = c.w as f32 / app.gfx.scale;
                let lim = swipe_distance(width, false);
                c.swipe = if px < -lim { -lim - (-px - lim) * 0.35 } else { px };
                app.render(i);
                Some(())
            })
            .flatten();
            if swiped.is_some() {
                return LRESULT(0);
            }
            with_app(|app| {
                if let Some(i) = app.index_of(hwnd) {
                    if !app.cards[i].expanded {
                        app.cards[i].expanded = true;
                        app.resize_card(i);
                    }
                    let s = app.gfx.scale * SHADOW;
                    let ch = app.cards[i].h as f32 - s * 2.0;
                    let ccfg = card_cfg(&app.cfg, true, app.cards[i].notif.id != 0).into_owned();
                    let (l, t, r, b) = app.gfx.close_rect(&ccfg, ch);
                    let btns = app.gfx.action_rects(&ccfg, ch);
                    let c = &mut app.cards[i];
                    c.hover = true;
                    c.close_hover = x >= l && x <= r && y >= t && y <= b;
                    c.button_hover = btns.iter().position(|b| x >= b.0 && x <= b.2 && y >= b.1 && y <= b.3).map(|p| p as i8).unwrap_or(-1);
                    if !c.tracking {
                        let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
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
                    if c.swiping || c.press_x.is_some() {
                        c.tracking = false;
                        return;
                    }
                    c.hover = false;
                    c.close_hover = false;
                    c.button_hover = -1;
                    c.tracking = false;
                    if c.expanded && c.draft.is_none() && c.status.is_none() {
                        c.expanded = false;
                        app.resize_card(i);
                    }
                    app.render(i);
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            // a swipe ends here instead of counting as a click
            let swiped = with_app(|app| {
                let i = app.index_of(hwnd)?;
                let was = app.cards[i].press_x.take().is_some();
                if was {
                    let _ = ReleaseCapture();
                }
                if !app.cards[i].swiping {
                    return None;
                }
                app.end_swipe(i);
                Some(())
            })
            .flatten();
            if swiped.is_some() {
                return LRESULT(0);
            }
            // what to open: (target, args); only Hush's own info cards may open links
            let target = with_app(|app| {
                let i = app.index_of(hwnd)?;
                let c = &app.cards[i];
                let button = c.button_hover;
                let internal = c.notif.id == 0;
                let aumid = c.notif.aumid.clone();
                let open = !c.close_hover && app.cfg.behavior.open_app_on_click;
                // Typing a reply: only the Send button and the close button do anything.
                if c.status.is_some() {
                    return None;
                }
                if c.draft.is_some() {
                    if c.close_hover {
                        app.cards[i].draft = None;
                        app.dismiss_keep(i);
                    } else {
                        let x = (lp.0 & 0xffff) as i16 as f32;
                        let s = app.gfx.scale * SHADOW;
                        let ch = c.h as f32 - s * 2.0;
                        let ccfg = card_cfg(&app.cfg, true, true).into_owned();
                        let btns = app.gfx.action_rects(&ccfg, ch);
                        if btns.len() == 2 && x >= btns[1].2 - app.gfx.px(52.0) {
                            app.send_reply(i);
                        }
                    }
                    return None;
                }
                if button == 0 {
                    // Copy the code, Reply right here in the card, or open
                    // the notification's actions in Notification Center.
                    app.first_action(i);
                    return None;
                }
                app.dismiss(i);
                if aumid.is_empty() || !(open || button == 1) {
                    return None;
                }
                if internal {
                    if aumid.starts_with("ms-settings:") || aumid.starts_with("https://") {
                        return Some((aumid, None));
                    }
                    return None;
                }
                // a real app: launch it by its app id through the shell's apps folder
                if aumid.chars().any(|ch| ch == '"' || ch.is_control()) {
                    return None;
                }
                Some(("explorer.exe".to_string(), Some(format!("shell:AppsFolder\\{aumid}"))))
            })
            .flatten();
            if let Some((t, args)) = target {
                shell_open(&t, args.as_deref());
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

/// A notification kept in History.
pub struct Hist {
    pub app: String,
    pub aumid: String,
    pub title: String,
    pub body: String,
    pub time: String,
    pub icon: Option<std::sync::Arc<listener::Icon>>,
    /// arrived while popups were paused or Do not disturb was on
    pub quiet: bool,
}

/// How many notifications History keeps.
const HISTORY_MAX: usize = 100;

/// A second copy of the same message within this long is not shown again.
const REPEAT_WINDOW: std::time::Duration = std::time::Duration::from_secs(4);

/// What makes two notifications "the same message".
fn repeat_key(n: &Notif) -> String {
    format!("{}\u{1}{}\u{1}{}", n.app.to_lowercase(), n.title.trim(), n.body.trim())
}

/// How far (in DIPs) a card must be swiped before letting go acts:
/// a bit less to close it than to act on it.
fn swipe_distance(card_width: f32, right: bool) -> f32 {
    (card_width * if right { 0.28 } else { 0.24 }).clamp(56.0, 120.0)
}

/// Pixels the mouse must move sideways before a press becomes a swipe.
const SWIPE_START: i32 = 8;

fn mouse_of(lp: LPARAM, scale: f32) -> (f32, f32) {
    let x = (lp.0 & 0xffff) as i16 as f32;
    let y = ((lp.0 >> 16) & 0xffff) as i16 as f32;
    (x / scale, y / scale)
}

/// Shared window procedure for the tray menu and the settings window.
unsafe extern "system" fn panel_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEMOVE => {
            with_app(|app| {
                let kind = app.panel_kind(hwnd);
                let scale = app.gfx.scale;
                let p = mouse_of(lp, scale);
                if let Some((n, track)) = app.drag {
                    app.slider_to(n, track, p.0);
                }
                let pos_drag = app.pos_drag;
                let Some(ps) = app.ps_mut(kind) else { return };
                ps.mouse = p;
                if pos_drag {
                    // the picker's card follows the mouse
                    ps.animating = true;
                    app.ensure_timer();
                    app.redraw(kind);
                    return;
                }
                if !ps.tracking {
                    let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                    let _ = TrackMouseEvent(&mut tme);
                    ps.tracking = true;
                }
                let hov = hit_at(&ps.hits, p).map(|h| h.act.clone());
                if hov != ps.hover {
                    ps.hover = hov;
                    ps.animating = true;
                    app.ensure_timer();
                    app.redraw(kind);
                }
            });
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            with_app(|app| {
                let kind = app.panel_kind(hwnd);
                if let Some(ps) = app.ps_mut(kind) {
                    ps.mouse = (-1.0, -1.0);
                    ps.hover = None;
                    ps.tracking = false;
                    ps.animating = true;
                }
                app.ensure_timer();
                app.redraw(kind);
            });
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let drag_window = with_app(|app| {
                let kind = app.panel_kind(hwnd);
                let scale = app.gfx.scale;
                let p = mouse_of(lp, scale);
                let Some(ps) = app.ps_mut(kind) else { return false };
                let hit = hit_at(&ps.hits, p).map(|h| (h.act.clone(), h.track));
                ps.pressed = hit.as_ref().map(|h| h.0.clone());
                match hit {
                    Some((Act::Slider(n), Some(track))) => {
                        app.drag = Some((n, track));
                        SetCapture(hwnd);
                        app.slider_to(n, track, p.0);
                        false
                    }
                    Some((Act::DragWindow, _)) => true,
                    Some((Act::Position(_), _)) => {
                        // pick the card up: it follows the mouse until let go
                        app.pos_drag = true;
                        SetCapture(hwnd);
                        app.ensure_timer();
                        app.redraw(kind);
                        false
                    }
                    _ => false,
                }
            })
            .unwrap_or(false);
            if drag_window {
                let _ = ReleaseCapture();
                SendMessageW(hwnd, WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), Some(LPARAM(0)));
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let act = with_app(|app| {
                if app.drag.take().is_some() {
                    let _ = ReleaseCapture();
                    config::save(&app.cfg);
                    app.replay_preview();
                    return None;
                }
                let kind = app.panel_kind(hwnd);
                let scale = app.gfx.scale;
                let p = mouse_of(lp, scale);
                if app.pos_drag {
                    // dropped: on a spot it goes there (or, placing freely,
                    // exactly where it was let go); outside the screen nothing changes
                    app.pos_drag = false;
                    let _ = ReleaseCapture();
                    let free = app.cfg.behavior.free_placement;
                    let ps = app.ps_mut(kind)?;
                    ps.pressed = None;
                    ps.animating = true;
                    let area = ps.hits.iter().find(|h| h.act == Act::PickerArea && crate::ui::contains(&h.r, p)).map(|h| h.r);
                    let up = hit_at(&ps.hits, p).map(|h| h.act.clone());
                    app.ensure_timer();
                    app.redraw(kind);
                    if free {
                        return area.map(|r| {
                            let (fx, fy) = crate::ui::picker_fraction(&r, p);
                            Act::FreePos(fx, fy)
                        });
                    }
                    return up.filter(|a| matches!(a, Act::Position(_)));
                }
                let ps = app.ps_mut(kind)?;
                let up = hit_at(&ps.hits, p).map(|h| h.act.clone());
                let down = ps.pressed.take();
                if up.is_some() && up == down {
                    up
                } else {
                    None
                }
            })
            .flatten();
            if let Some(a) = act {
                with_app(|app| app.apply(a));
            }
            LRESULT(0)
        }
        WM_NCHITTEST => {
            // empty header space acts as a title bar, so the window drags natively
            let mut pt = POINT { x: (lp.0 & 0xffff) as i16 as i32, y: ((lp.0 >> 16) & 0xffff) as i16 as i32 };
            let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt);
            let drag = with_app(|app| {
                let kind = app.panel_kind(hwnd);
                let scale = app.gfx.scale;
                let p = (pt.x as f32 / scale, pt.y as f32 / scale);
                app.ps_mut(kind).map(|ps| matches!(hit_at(&ps.hits, p).map(|h| &h.act), Some(Act::DragWindow))).unwrap_or(false)
            })
            .unwrap_or(false);
            LRESULT(if drag { HTCAPTION as isize } else { HTCLIENT as isize })
        }
        WM_ENTERSIZEMOVE => {
            // dragging the menu pins it so it stays where you put it
            with_app(|app| {
                if app.panel_kind(hwnd) == 1 && !app.menu_pinned {
                    app.set_pinned(true);
                    app.draw_menu();
                }
            });
            LRESULT(0)
        }
        WM_MOVE => {
            with_app(|app| {
                let kind = app.panel_kind(hwnd);
                if let Some(ps) = app.ps_mut(kind) {
                    let (x, y) = ps.panel.pos();
                    ps.panel.x = x;
                    ps.panel.y = y;
                }
            });
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) & 0xffff) as i16 as f32;
            with_app(|app| {
                if let Some(s) = app.settings.as_mut() {
                    let t = s.tab as usize % 9;
                    s.scroll[t] = (s.scroll[t] - delta / 120.0 * 48.0).max(0.0);
                    s.ps.animating = true;
                }
                app.ensure_timer();
                app.draw_settings();
            });
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wp.0 as u16 == VK_ESCAPE.0 {
                with_app(|app| match app.panel_kind(hwnd) {
                    1 => app.close_menu(),
                    2 => app.settings = None,
                    _ => {}
                });
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            if (wp.0 & 0xffff) as u32 == WA_INACTIVE {
                with_app(|app| {
                    if app.panel_kind(hwnd) == 1 && !app.menu_pinned {
                        app.close_menu();
                    }
                });
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_SETCURSOR => {
            let hand = with_app(|app| {
                let kind = app.panel_kind(hwnd);
                app.ps_mut(kind).map(|ps| ps.hover.as_ref().map(|a| !matches!(a, Act::DragWindow | Act::None)).unwrap_or(false)).unwrap_or(false)
            })
            .unwrap_or(false);
            if let Ok(c) = LoadCursorW(None, if hand { IDC_HAND } else { IDC_ARROW }) {
                SetCursor(Some(c));
            }
            LRESULT(1)
        }
        WM_CLOSE => {
            with_app(|app| match app.panel_kind(hwnd) {
                1 => app.close_menu(),
                2 => app.settings = None,
                _ => {}
            });
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn main_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE_MENU => {
            with_app(|a| {
                if !a.menu_pinned {
                    a.close_menu();
                }
            });
            LRESULT(0)
        }
        WM_TIMER if wp.0 == TIMER_ID => {
            with_app(|a| a.tick());
            LRESULT(0)
        }
        WM_TIMER if wp.0 == SAVE_TIMER_ID => {
            with_app(|a| a.flush_save());
            LRESULT(0)
        }
        reply::WM_CALL_DONE => {
            with_app(|a| {
                if let Some(is) = a.island.as_mut() {
                    is.call_done(wp.0 == 1, lp.0 == 1);
                }
                a.island_tick();
            });
            LRESULT(0)
        }
        media::WM_MEDIA => {
            with_app(|a| a.island_media());
            LRESULT(0)
        }
        callwin::WM_CALL_WINDOW => {
            with_app(|a| {
                if !(a.cfg.island.enabled && a.cfg.island.calls) || a.paused || a.cfg.is_muted(&callwin::ringing().map(|r| r.app).unwrap_or_default()) {
                    return;
                }
                if let Some(is) = a.island.as_mut() {
                    match callwin::ringing() {
                        Some(r) if wp.0 == 1 => is.set_window_call(&r),
                        _ => {}
                    }
                }
                a.island_tick();
            });
            LRESULT(0)
        }
        WM_TIMER if wp.0 == CLIP_TIMER_ID => {
            let _ = KillTimer(Some(hwnd), CLIP_TIMER_ID);
            use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardSequenceNumber, OpenClipboard};
            // only if the code is still what's on the clipboard
            if GetClipboardSequenceNumber() == CLIP_SEQ.load(Ordering::Relaxed) && OpenClipboard(Some(hwnd)).is_ok() {
                let _ = EmptyClipboard();
                let _ = CloseClipboard();
            }
            LRESULT(0)
        }
        reply::WM_RESTORE_FOCUS => {
            let back = HWND(wp.0 as *mut _);
            if IsWindow(Some(back)).as_bool() {
                force_foreground(back);
            }
            LRESULT(0)
        }
        WM_PICK_SOUND => {
            let owner = with_app(|a| a.settings.as_ref().map(|s| s.ps.panel.hwnd).unwrap_or(a.main)).unwrap_or(hwnd);
            if let Some(f) = pick_wav(owner) {
                with_app(|a| {
                    a.cfg.effects.sound_file = f;
                    a.cfg.effects.sound = "custom".into();
                    play_sound(&a.cfg);
                    a.after_change(true);
                });
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            with_app(|a| a.display_changed());
            LRESULT(0)
        }
        reply::WM_REPLY_DONE => {
            with_app(|a| {
                if let Some(i) = a.index_of(HWND(lp.0 as *mut _)) {
                    let c = &mut a.cards[i];
                    if wp.0 == 1 {
                        c.draft = None;
                        c.status = Some("Sent ✓");
                        c.remaining = c.remaining.min(1.2);
                        c.hover = false;
                    } else {
                        // Keep what was typed; Enter tries again.
                        c.status = Some(NOT_SENT);
                    }
                    a.render(i);
                    a.ensure_timer();
                }
            });
            LRESULT(0)
        }
        WM_HOTKEY => {
            with_app(|a| a.hotkey(wp.0 as i32));
            LRESULT(0)
        }
        update::WM_UPDATE => {
            with_app(|a| {
                let Some(v) = update::found() else { return };
                a.update = Some(v.clone());
                if a.cfg.update_seen != v {
                    a.cfg.update_seen = v.clone();
                    a.save_soon();
                    a.info(&format!("Hush {v} is out"), "Click to see what's new and download it. You can also update with winget or Scoop.", Some(update::LATEST));
                }
                a.redraw_panels();
            });
            LRESULT(0)
        }
        WM_DWMCOLORIZATIONCOLORCHANGED => {
            with_app(|a| a.follow_theme());
            LRESULT(0)
        }
        WM_QUERYENDSESSION => LRESULT(1),
        WM_ENDSESSION => {
            // Windows is shutting down or signing out: keep the latest settings.
            with_app(|a| a.flush_save());
            LRESULT(0)
        }
        listener::WM_PHOTO => {
            // a sender photo finished downloading: put it on its card
            with_app(|a| {
                for (id, p) in listener::take_photos() {
                    if let Some(is) = a.island.as_mut() {
                        is.call_photo(id, p.clone());
                    }
                    for i in 0..a.cards.len() {
                        if a.cards[i].notif.id == id && id != 0 {
                            a.cards[i].notif.photo = Some(p.clone());
                            a.render(i);
                        }
                    }
                }
            });
            LRESULT(0)
        }
        WM_NEW_NOTIFICATION => {
            with_app(|a| {
                let fresh: Vec<Notif> = a.rx.try_iter().collect();
                let d = a.cfg.behavior.duration_secs;
                let mut new_app = false;
                for n in fresh {
                    if !n.app.is_empty() && !a.cfg.known_apps.iter().any(|k| k.eq_ignore_ascii_case(&n.app)) {
                        a.cfg.known_apps.push(n.app.clone());
                        new_app = true;
                    }
                    a.add(n, d, false);
                }
                if new_app {
                    config::save(&a.cfg);
                    a.redraw_panels();
                }
            });
            LRESULT(0)
        }
        WM_ACCESS => {
            if wp.0 as i32 != UserNotificationListenerAccessStatus::Allowed.0 {
                with_app(|a| {
                    a.info(
                        "Hush needs notification access",
                        "Turn on \"Allow apps to access notifications\" in Settings and Hush picks up again on its own. Click here to open Settings.",
                        Some("ms-settings:privacy-notifications"),
                    )
                });
            }
            LRESULT(0)
        }
        WM_TRAY => {
            let ev = (lp.0 & 0xffff) as u32;
            if ev == WM_RBUTTONUP || ev == WM_LBUTTONUP {
                with_app(|a| {
                    if a.menu.is_some() {
                        a.close_menu();
                    } else if a.menu_closed.elapsed().as_millis() > 250 {
                        a.open_menu();
                    }
                });
            } else if ev == WM_LBUTTONDBLCLK {
                with_app(|a| a.open_settings());
            }
            LRESULT(0)
        }
        WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {
            with_app(|a| {
                a.display_changed();
                if msg == WM_SETTINGCHANGE {
                    a.follow_theme();
                }
            });
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_DESTROY => {
            with_app(|a| a.flush_save());
            set_mouse_hook(false);
            with_app(|a| {
                a.menu = None;
                a.settings = None;
            });
            let nid = NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: 1, ..Default::default() };
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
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

/// Hush's own icon (embedded in the exe), small or large, at the right DPI.
pub fn app_icon(large: bool) -> HICON {
    // Loaded once each and kept: the tray re-adds its icon whenever Explorer
    // restarts, and a fresh copy every time would never be freed.
    static ICONS: [AtomicIsize; 2] = [AtomicIsize::new(0), AtomicIsize::new(0)];
    let slot = &ICONS[large as usize];
    let have = slot.load(Ordering::Relaxed);
    if have != 0 {
        return HICON(have as *mut _);
    }
    let icon = load_app_icon(large);
    slot.store(icon.0 as isize, Ordering::Relaxed);
    icon
}

fn load_app_icon(large: bool) -> HICON {
    unsafe {
        // user32 only (LoadIconMetric would need the comctl32 v6 manifest)
        let inst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let dpi = GetDpiForSystem() as i32;
        let base = if large { 32 } else { 16 };
        let size = base * dpi / 96;
        LoadImageW(Some(inst), PCWSTR(1 as _), IMAGE_ICON, size, size, LR_DEFAULTCOLOR)
            .map(|h| HICON(h.0))
            .or_else(|_| LoadIconW(None, IDI_APPLICATION))
            .unwrap_or_default()
    }
}

fn add_tray(hwnd: HWND) {
    unsafe {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_TRAY,
            hIcon: app_icon(false),
            ..Default::default()
        };
        for (i, ch) in "Hush".encode_utf16().enumerate() {
            nid.szTip[i] = ch;
        }
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);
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
                let result = if status == AsyncStatus::Completed { op.as_ref().and_then(|o| o.GetResults().ok()).map(|s| s.0).unwrap_or(2) } else { 2 };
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

/// Puts Windows back the way it was if Hush crashes: the crash goes in
/// hush.log, the tray icon is removed and Windows' own banners come back.
fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        log(&format!("crash: {info}"));
        banner::restore();
        unsafe {
            let main = HWND(MAIN_HWND.load(Ordering::Relaxed) as _);
            if !main.0.is_null() {
                let nid = NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: main, uID: 1, ..Default::default() };
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
        }
    }));
}

fn main() {
    install_panic_hook();
    // `hush.exe --shots <dir>` renders the menu, settings tabs and skins to PNGs (for docs).
    let args: Vec<String> = std::env::args().collect();
    let shots = args.iter().position(|a| a == "--shots").and_then(|i| args.get(i + 1).cloned());

    unsafe {
        // only load system DLLs from System32 (blocks DLL planting next to the exe)
        let _ = windows::Win32::System::LibraryLoader::SetDefaultDllDirectories(windows::Win32::System::LibraryLoader::LOAD_LIBRARY_SEARCH_SYSTEM32);
        let _mutex = if shots.is_none() {
            close_old_versions();
            let Ok(m) = CreateMutexW(None, true, w!("Local\\hush.single")) else { return };
            if GetLastError() == ERROR_ALREADY_EXISTS {
                // Another Hush is running (maybe an older copy somewhere else).
                // Ask it to quit and take over, so there's only ever one.
                if let Ok(old) = FindWindowW(w!("hush.main"), None) {
                    let _ = PostMessageW(Some(old), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
                let r = windows::Win32::System::Threading::WaitForSingleObject(m, 10000);
                if r != WAIT_OBJECT_0 && r != WAIT_ABANDONED {
                    return;
                }
            }
            Some(m)
        } else {
            None
        };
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
        let panel_class = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(panel_proc),
            hInstance: inst,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hIcon: app_icon(true),
            hIconSm: app_icon(false),
            lpszClassName: w!("hush.panel"),
            ..Default::default()
        };
        RegisterClassExW(&panel_class);
        let island_class = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(island::island_proc),
            hInstance: inst,
            hCursor: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
            lpszClassName: w!("hush.island"),
            ..Default::default()
        };
        RegisterClassExW(&island_class);

        let Ok(main) = CreateWindowExW(WS_EX_TOOLWINDOW, w!("hush.main"), w!("hush"), WS_POPUP, 0, 0, 0, 0, None, None, Some(inst), None) else {
            log("could not create main window");
            return;
        };
        MAIN_HWND.store(main.0 as isize, Ordering::Relaxed);

        let (cfg, cfg_err) = config::load();
        if shots.is_none() {
            log(&diag::start_line());
        }
        reply::tidy_debug_files();
        let mut scale = primary_scale();
        // screenshots for docs can be rendered at any size: HUSH_SHOT_SCALE=2
        if shots.is_some() {
            if let Some(s) = std::env::var("HUSH_SHOT_SCALE").ok().and_then(|v| v.parse::<f32>().ok()) {
                scale = s.clamp(0.5, 4.0);
            }
        }
        let gfx = match Gfx::new(scale) {
            Ok(g) => g,
            Err(e) => {
                log(&format!("graphics init failed: {e}"));
                return;
            }
        };

        photo::LOCAL.store(cfg.behavior.sender_photos, Ordering::Relaxed);
        photo::ONLINE.store(cfg.behavior.sender_photos && cfg.behavior.sender_photos_online, Ordering::Relaxed);
        let (tx, rx) = channel();
        if shots.is_none() {
            let poll = cfg.behavior.poll_ms;
            let main_raw = main.0 as isize;
            std::thread::spawn(move || listener::run(tx, main_raw, poll));
        }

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
                skins: skins::all(),
                menu: None,
                menu_pinned: false,
                menu_rows: 2,
                menu_closed: Instant::now(),
                settings: None,
                anims: HashMap::new(),
                drag: None,
                pos_drag: false,
                recent: vec![],
                island: None,
                island_room: None,
                history: std::collections::VecDeque::new(),
                log_copied: None,
                shown_today: 0,
                save_pending: false,
                update: None,
            })
        });

        if let Some(dir) = shots {
            with_app(|a| settings::screenshots(a, &dir));
            return;
        }

        add_tray(main);
        with_app(|a| banner::set(a.cfg.behavior.hide_windows_banners, &a.cfg.behavior.windows_banner_titles));
        with_app(|a| {
            update::ENABLED.store(a.cfg.behavior.check_updates, Ordering::Relaxed);
            a.follow_theme();
            a.apply_shortcuts();
        });
        update::start(main);
        with_app(|a| a.apply_island());
        request_access(main);
        with_app(|a| {
            if !a.cfg.welcome_done {
                a.cfg.welcome_done = true;
                config::save(&a.cfg);
                a.info("Hush is running", "Click the Hush icon in the tray (next to the clock) to change the look, or double-click it for Customise.", None);
            }
        });
        if let Some(e) = cfg_err {
            with_app(|a| a.info("Settings file has an error", &e, None));
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        // Don't wait for the background reader thread on the way out.
        let _ = windows::Win32::System::Threading::TerminateProcess(windows::Win32::System::Threading::GetCurrentProcess(), 0);
    }
}
