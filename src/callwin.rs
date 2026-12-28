//! Calls that ring in an app's own window instead of a notification:
//! WhatsApp desktop (and Discord, when it pops up a ringing window).
//!
//! About once a second Hush looks at the visible windows of those apps. Only
//! small, popup-sized ones are checked (never the main chat window), and one
//! counts as a call when it has both an answer-type and a decline-type
//! button. Its text gives the caller's name. Answer / Decline on the island
//! press those same buttons. Nothing is read from inside the app beyond what
//! Windows' accessibility tools see on screen, and nothing of it is logged
//! except the button names.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use windows::core::BOOL;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, PostMessageW, WM_APP,
};

/// Posted to the main window: a call window started ringing (wParam 1) or
/// stopped (wParam 0). `ringing()` has the details.
pub const WM_CALL_WINDOW: u32 = WM_APP + 49;

/// The call window that's ringing now.
#[derive(Clone, Debug, PartialEq)]
pub struct Ring {
    pub hwnd: isize,
    /// "WhatsApp" or "Discord"
    pub app: String,
    /// the caller's name and what kind of call, from the window's text
    pub title: String,
    pub body: String,
}

static RUNNING: AtomicBool = AtomicBool::new(false);
static GENERATION: AtomicU32 = AtomicU32::new(0);
static CURRENT: Mutex<Option<Ring>> = Mutex::new(None);

pub fn ringing() -> Option<Ring> {
    CURRENT.lock().ok().and_then(|c| c.clone())
}

/// Which app a program belongs to, by its file name.
fn app_of(exe: &str) -> Option<&'static str> {
    let e = exe.to_lowercase();
    if e.contains("whatsapp") {
        Some("WhatsApp")
    } else if e.starts_with("discord") {
        Some("Discord")
    } else {
        None
    }
}

/// Small enough to be a ringing popup rather than the app's main window.
fn popup_sized(w: i32, h: i32) -> bool {
    w > 80 && h > 60 && w <= 900 && h <= 900 && (w * h) <= 900 * 700
}

pub fn start(main: isize) {
    if RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    let mine = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || unsafe {
        let _com = crate::ComGuard::mta();
        let Ok(ua) = CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER) else {
            crate::log("call windows: accessibility unavailable");
            RUNNING.store(false, Ordering::SeqCst);
            return;
        };
        let mut exe_names: HashMap<u32, Option<&'static str>> = HashMap::new();
        // windows that weren't calls, and how many times they've been checked
        let mut not_calls: HashMap<isize, u8> = HashMap::new();
        let mut last: Option<Ring> = None;
        while RUNNING.load(Ordering::SeqCst) && GENERATION.load(Ordering::SeqCst) == mine {
            let found = scan(&ua, &mut exe_names, &mut not_calls);
            if found != last {
                let started = found.as_ref().is_some_and(|f| last.as_ref().map(|l| l.hwnd) != Some(f.hwnd));
                if let Ok(mut c) = CURRENT.lock() {
                    *c = found.clone();
                }
                if started || found.is_none() {
                    let _ = PostMessageW(Some(HWND(main as *mut _)), WM_CALL_WINDOW, WPARAM(found.is_some() as usize), LPARAM(0));
                }
                last = found;
            }
            if exe_names.len() > 500 {
                exe_names.clear();
            }
            not_calls.retain(|h, _| IsWindow(Some(HWND(*h as *mut _))).as_bool());
            std::thread::sleep(Duration::from_millis(if last.is_some() { 500 } else { 1000 }));
        }
        if let Ok(mut c) = CURRENT.lock() {
            *c = None;
        }
    });
}

pub fn stop() {
    RUNNING.store(false, Ordering::SeqCst);
    if let Ok(mut c) = CURRENT.lock() {
        *c = None;
    }
}

struct Candidates(Vec<(isize, &'static str)>, *mut HashMap<u32, Option<&'static str>>);

unsafe extern "system" fn each_window(hwnd: HWND, lp: LPARAM) -> BOOL {
    let c = &mut *(lp.0 as *mut Candidates);
    if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
        return true.into();
    }
    let mut r = RECT::default();
    if GetWindowRect(hwnd, &mut r).is_err() || !popup_sized(r.right - r.left, r.bottom - r.top) {
        return true.into();
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    let names = &mut *c.1;
    let app = *names.entry(pid).or_insert_with(|| exe_name(pid).as_deref().and_then(app_of));
    if let Some(app) = app {
        c.0.push((hwnd.0 as isize, app));
    }
    true.into()
}

unsafe fn exe_name(pid: u32) -> Option<String> {
    let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
    let mut buf = [0u16; 512];
    let mut len = buf.len() as u32;
    let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
    let _ = CloseHandle(h);
    if !ok {
        return None;
    }
    let path = String::from_utf16_lossy(&buf[..len as usize]);
    path.rsplit(['\\', '/']).next().map(|s| s.to_string())
}

unsafe fn scan(ua: &IUIAutomation, names: &mut HashMap<u32, Option<&'static str>>, not_calls: &mut HashMap<isize, u8>) -> Option<Ring> {
    let mut c = Candidates(Vec::new(), names as *mut _);
    let _ = EnumWindows(Some(each_window), LPARAM(&mut c as *mut Candidates as isize));
    for (hwnd, app) in c.0 {
        // a window that's shown no call buttons a few times is something else
        // (a tooltip, a picture viewer): stop looking at it
        if not_calls.get(&hwnd).is_some_and(|n| *n >= 4) {
            continue;
        }
        match read_call(ua, hwnd, app) {
            Some(ring) => {
                not_calls.remove(&hwnd);
                return Some(ring);
            }
            None => *not_calls.entry(hwnd).or_insert(0) += 1,
        }
    }
    None
}

unsafe fn names_of(ua: &IUIAutomation, root: &IUIAutomationElement, t: UIA_CONTROLTYPE_ID) -> Vec<(IUIAutomationElement, String)> {
    let mut v = Vec::new();
    let Ok(cond) = ua.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(t.0)) else { return v };
    if let Ok(all) = root.FindAll(TreeScope_Descendants, &cond) {
        for i in 0..all.Length().unwrap_or(0).min(60) {
            if let Ok(el) = all.GetElement(i) {
                let name = el.CurrentName().map(|b| String::from_utf16_lossy(&b)).unwrap_or_default();
                if !name.trim().is_empty() {
                    v.push((el, name.trim().to_string()));
                }
            }
        }
    }
    v
}

/// The window's caller name and call kind, if it's a ringing call.
unsafe fn read_call(ua: &IUIAutomation, hwnd: isize, app: &str) -> Option<Ring> {
    let root = ua.ElementFromHandle(HWND(hwnd as *mut _)).ok()?;
    let buttons = names_of(ua, &root, UIA_ButtonControlTypeId);
    let names: Vec<&str> = buttons.iter().map(|(_, n)| n.as_str()).collect();
    if !is_call_window(&names) {
        return None;
    }
    let texts: Vec<String> = names_of(ua, &root, UIA_TextControlTypeId).into_iter().map(|(_, n)| n).collect();
    let mut t = [0u16; 256];
    let n = GetWindowTextW(HWND(hwnd as *mut _), &mut t);
    let title = String::from_utf16_lossy(&t[..n.max(0) as usize]);
    let (who, kind) = caller(&texts, &names, &title, app);
    if CURRENT.lock().ok().and_then(|c| c.as_ref().map(|r| r.hwnd)) != Some(hwnd) {
        crate::log(&format!("call window: {app} ringing, buttons: {}", names.join(" | ")));
    }
    Some(Ring { hwnd, app: app.to_string(), title: who, body: kind })
}

/// Has both an answer-type and a decline-type button.
fn is_call_window(buttons: &[&str]) -> bool {
    buttons.iter().any(|b| crate::reply::is_answer(b)) && buttons.iter().any(|b| crate::reply::is_decline(b))
}

/// Who's calling and how, from the window's texts: the call-kind line
/// ("Incoming voice call") if there is one, and the first other line that
/// isn't a button label, the app's name or a timer.
fn caller(texts: &[String], buttons: &[&str], window_title: &str, app: &str) -> (String, String) {
    let is_kind = |s: &str| {
        let l = s.to_lowercase();
        l.contains("call") || l.contains("ringing") || l.contains("calling")
    };
    let skip = |s: &str| {
        let l = s.to_lowercase();
        l == app.to_lowercase() || buttons.iter().any(|b| b.eq_ignore_ascii_case(s)) || s.chars().all(|c| c.is_ascii_digit() || c == ':') || s.len() > 80
    };
    let kind = texts.iter().find(|t| is_kind(t) && !skip(t)).cloned();
    let who = texts
        .iter()
        .find(|t| !is_kind(t) && !skip(t))
        .cloned()
        .or_else(|| {
            let w = window_title.trim();
            (!w.is_empty() && !w.eq_ignore_ascii_case(app) && !is_kind(w)).then(|| w.to_string())
        })
        .unwrap_or_else(|| "Someone".into());
    (who, kind.unwrap_or_else(|| format!("{app} call")))
}

/// Presses Answer or Decline in the ringing window, then tells the main
/// window how it went (the same message as for notification calls).
pub fn press(hwnd: isize, answer: bool, main: isize) {
    std::thread::spawn(move || unsafe {
        let _com = crate::ComGuard::mta();
        let ok = (|| {
            let ua: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
            if !IsWindow(Some(HWND(hwnd as *mut _))).as_bool() {
                return None;
            }
            let root = ua.ElementFromHandle(HWND(hwnd as *mut _)).ok()?;
            let buttons = names_of(&ua, &root, UIA_ButtonControlTypeId);
            let want = |n: &str| if answer { crate::reply::is_answer(n) } else { crate::reply::is_decline(n) };
            let (el, _) = buttons.iter().find(|(_, n)| want(n))?;
            el.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId).ok()?.Invoke().ok()
        })()
        .is_some();
        crate::log(&format!("call window: {} {}", if answer { "answer" } else { "decline" }, if ok { "pressed" } else { "button not found" }));
        let _ = PostMessageW(Some(HWND(main as *mut _)), crate::reply::WM_CALL_DONE, WPARAM(ok as usize), LPARAM(answer as isize));
    });
}

#[cfg(test)]
mod tests {
    use super::{app_of, caller, is_call_window, popup_sized};

    #[test]
    fn apps_by_program_name() {
        assert_eq!(app_of("WhatsApp.exe"), Some("WhatsApp"));
        assert_eq!(app_of("WhatsApp.Root.exe"), Some("WhatsApp"));
        assert_eq!(app_of("Discord.exe"), Some("Discord"));
        assert_eq!(app_of("DiscordPTB.exe"), Some("Discord"));
        assert_eq!(app_of("chrome.exe"), None);
    }

    #[test]
    fn only_popups() {
        assert!(popup_sized(360, 520));
        assert!(!popup_sized(1400, 900));
        assert!(!popup_sized(40, 20));
    }

    #[test]
    fn call_windows_need_both_buttons() {
        assert!(is_call_window(&["Decline", "Accept"]));
        assert!(is_call_window(&["Ignore", "Join Call"]));
        assert!(!is_call_window(&["Accept"]));
        assert!(!is_call_window(&["Close", "Minimise"]));
    }

    #[test]
    fn finds_the_caller() {
        let t = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            caller(&t(&["WhatsApp", "Lianna", "Incoming voice call"]), &["Decline", "Accept"], "WhatsApp", "WhatsApp"),
            ("Lianna".into(), "Incoming voice call".into())
        );
        assert_eq!(caller(&t(&["Decline", "Accept"]), &["Decline", "Accept"], "Matthew", "WhatsApp"), ("Matthew".into(), "WhatsApp call".into()));
        assert_eq!(caller(&t(&[]), &["Decline", "Accept"], "WhatsApp", "WhatsApp"), ("Someone".into(), "WhatsApp call".into()));
    }
}
