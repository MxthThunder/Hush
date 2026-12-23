//! Hides Windows' own notification banner by moving it off-screen the moment
//! it appears, so only hush's card is visible. Notification Center is not
//! touched, so the history stays as normal.

use std::cell::RefCell;
use std::collections::HashSet;

use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, HWND, RECT};
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::*;

const OFF: i32 = -32000;

/// The Notification Center window, as last seen by the hook.
pub static NOTIFICATION_CENTER: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
/// While set, Notification Center is kept off-screen: Hush is sending a reply
/// through it in the background.
pub static SILENT_CENTER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
use std::sync::atomic::Ordering;

/// Called when Reply finds Notification Center itself (the hook missed it).
/// Remembers the window and, if a reply is being sent, moves it off-screen
/// right away so it never flashes up.
pub fn found_center(hwnd: HWND) {
    NOTIFICATION_CENTER.store(hwnd.0 as isize, Ordering::Relaxed);
    if SILENT_CENTER.load(Ordering::Relaxed) {
        unsafe {
            let mut r = RECT::default();
            if GetWindowRect(hwnd, &mut r).is_ok() && r.left > OFF / 2 {
                let _ = SetWindowPos(hwnd, None, OFF, OFF, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
            }
        }
    }
}

/// Windows' banners Hush moved off-screen, with where they were, so they can
/// be put back when Hush stops (or crashes). Shared with the panic hook,
/// which may run on another thread.
static MOVED: std::sync::Mutex<Vec<(isize, i32, i32)>> = std::sync::Mutex::new(Vec::new());

/// The banner windows Hush has moved off-screen and that still exist.
pub fn hidden_banners() -> Vec<isize> {
    MOVED.lock().map(|m| m.iter().map(|(h, _, _)| *h).filter(|&h| unsafe { IsWindow(Some(HWND(h as *mut _))).as_bool() }).collect()).unwrap_or_default()
}

/// Moves every banner Hush hid back to where it was, if it's still hidden.
pub fn restore() {
    let Ok(mut moved) = MOVED.lock() else { return };
    for (h, x, y) in moved.drain(..) {
        let hwnd = HWND(h as *mut _);
        unsafe {
            if !IsWindow(Some(hwnd)).as_bool() {
                continue;
            }
            let mut r = RECT::default();
            if GetWindowRect(hwnd, &mut r).is_ok() && r.left <= OFF / 2 {
                let _ = SetWindowPos(hwnd, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
            }
        }
    }
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

#[derive(Default)]
struct State {
    on: bool,
    titles: Vec<String>,
    hooks: Vec<HWINEVENTHOOK>,
    logged: HashSet<String>,
}

fn text(hwnd: HWND, class: bool) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { if class { GetClassNameW(hwnd, &mut buf) } else { GetWindowTextW(hwnd, &mut buf) } };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn process_name(hwnd: HWND) -> String {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(h);
        if !ok {
            return String::new();
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        path.rsplit('\\').next().unwrap_or("").to_ascii_lowercase()
    }
}

/// Is this the toast banner window (and not Notification Center or Start)?
fn is_banner(hwnd: HWND, titles: &[String], logged: &mut HashSet<String>) -> bool {
    if text(hwnd, true) != "Windows.UI.Core.CoreWindow" {
        return false;
    }
    let proc = process_name(hwnd);
    if proc != "shellexperiencehost.exe" {
        return false;
    }
    let title = text(hwnd, false);
    if crate::reply::is_center_title(&title) {
        // Remember it for Reply: normal window searches can't see this window.
        let first = NOTIFICATION_CENTER.swap(hwnd.0 as isize, Ordering::Relaxed) != hwnd.0 as isize;
        if first {
            crate::reply::center_seen(hwnd.0 as isize);
        }
    }
    if logged.insert(title.clone()) {
        crate::log(&format!("ShellExperienceHost window seen: \"{title}\""));
    }
    titles.iter().any(|t| t.eq_ignore_ascii_case(&title))
}

unsafe extern "system" fn on_event(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if id_object != OBJID_WINDOW.0 || hwnd.0.is_null() {
        return;
    }
    STATE.with(|s| {
        let Ok(mut s) = s.try_borrow_mut() else { return };
        let s = &mut *s;
        let banner = is_banner(hwnd, &s.titles, &mut s.logged);
        let silent_center = SILENT_CENTER.load(Ordering::Relaxed) && NOTIFICATION_CENTER.load(Ordering::Relaxed) == hwnd.0 as isize;
        if !banner && !silent_center {
            return;
        }
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_err() {
            return;
        }
        if r.left > OFF / 2 {
            if banner {
                if let Ok(mut moved) = MOVED.lock() {
                    moved.retain(|m| m.0 != hwnd.0 as isize);
                    moved.push((hwnd.0 as isize, r.left, r.top));
                }
            }
            let _ = SetWindowPos(hwnd, None, OFF, OFF, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
        }
    });
}

/// Starts (or stops, with `on = false`) hiding Windows' banners.
pub fn set(on: bool, titles: &[String]) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        // Called after every settings change: only re-hook when something
        // that matters here actually changed.
        if s.on == on && s.titles == titles && on != s.hooks.is_empty() {
            return;
        }
        s.on = on;
        for h in s.hooks.drain(..) {
            unsafe {
                let _ = UnhookWinEvent(h);
            }
        }
        s.titles = titles.to_vec();
        if !on {
            restore();
            return;
        }
        let events = [EVENT_OBJECT_SHOW, EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_UNCLOAKED];
        for e in events {
            let h = unsafe { SetWinEventHook(e, e, None, Some(on_event), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) };
            if !h.is_invalid() {
                s.hooks.push(h);
            }
        }
    });
}
