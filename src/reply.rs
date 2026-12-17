//! "Reply" support.
//!
//! Windows doesn't let other apps use a notification's own Reply box, so Hush
//! opens Notification Center and then uses UI Automation (the accessibility
//! interface screen readers use) to find that notification, expand its group
//! if it's collapsed, open it, and put the cursor in its Reply box. You type
//! and press Enter there, exactly as if you'd opened it yourself.

use std::time::{Duration, Instant};
use windows::core::{w, BSTR};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, IsWindow, IsWindowVisible};

/// Opens Notification Center and focuses the Reply box of the notification
/// with this app, title and text. Runs in the background; never blocks the UI.
pub fn start(app: String, title: String, body: String) {
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        if let Err(e) = run(&app, &title, &body) {
            crate::log(&format!("reply: {e}"));
        }
    });
}

fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

struct Item {
    el: IUIAutomationElement,
    name: String,
    id: String,
    ctype: UIA_CONTROLTYPE_ID,
}

unsafe fn items(ua: &IUIAutomation, root: &IUIAutomationElement) -> Vec<Item> {
    let mut v = Vec::new();
    let Ok(cond) = ua.CreateTrueCondition() else { return v };
    let Ok(all) = root.FindAll(TreeScope_Descendants, &cond) else { return v };
    let n = all.Length().unwrap_or(0);
    for i in 0..n {
        if let Ok(el) = all.GetElement(i) {
            let name = el.CurrentName().map(|b| String::from_utf16_lossy(&b)).unwrap_or_default();
            let ctype = el.CurrentControlType().unwrap_or_default();
            let id = el.CurrentAutomationId().map(|b| String::from_utf16_lossy(&b)).unwrap_or_default();
            v.push(Item { el, name, id, ctype });
        }
    }
    v
}

/// The Notification Center flyout, once it's open. The banner hook records
/// its window when Windows shows it (ordinary window searches can't see it).
unsafe fn find_center(ua: &IUIAutomation, desktop: &IUIAutomationElement) -> Option<IUIAutomationElement> {
    let h = crate::banner::NOTIFICATION_CENTER.load(std::sync::atomic::Ordering::Relaxed);
    if h != 0 {
        let hwnd = HWND(h as *mut _);
        if IsWindow(Some(hwnd)).as_bool() && IsWindowVisible(hwnd).as_bool() {
            if let Ok(el) = ua.ElementFromHandle(hwnd) {
                return Some(el);
            }
        }
    }
    if let Ok(h) = FindWindowW(None, w!("Notification Center")) {
        if let Ok(el) = ua.ElementFromHandle(h) {
            return Some(el);
        }
    }
    let cond = ua.CreateTrueCondition().ok()?;
    let kids = desktop.FindAll(TreeScope_Children, &cond).ok()?;
    for i in 0..kids.Length().unwrap_or(0) {
        let Ok(el) = kids.GetElement(i) else { continue };
        let name = el.CurrentName().map(|b| String::from_utf16_lossy(&b)).unwrap_or_default().to_lowercase();
        if name == "notification center" || name == "action center" {
            return Some(el);
        }
    }
    None
}

/// Called by the banner hook when Notification Center appears. Only used for
/// the optional debug dump.
pub fn center_seen(hwnd: isize) {
    if !crate::config::data_dir().join("debug-reply").exists() {
        return;
    }
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        std::thread::sleep(Duration::from_millis(600));
        let Ok(ua) = CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER) else { return };
        match ua.ElementFromHandle(HWND(hwnd as *mut _)) {
            Ok(root) => debug_dump(&ua, &root),
            Err(e) => crate::log(&format!("reply: can't read Notification Center: {e}")),
        }
    });
}

fn fail(msg: &str) -> windows::core::Error {
    windows::core::Error::new(windows::Win32::Foundation::E_FAIL, msg)
}

unsafe fn try_expand(el: &IUIAutomationElement) -> bool {
    if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId) {
        if p.CurrentExpandCollapseState().ok() == Some(ExpandCollapseState_Collapsed) {
            return p.Expand().is_ok();
        }
        return false;
    }
    false
}

unsafe fn try_invoke(el: &IUIAutomationElement) -> bool {
    el.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
        .and_then(|p| p.Invoke())
        .is_ok()
}

/// Does a Notification Center entry's accessible name describe this
/// notification? Entries read "<title>. <text>. . Received at 13:37".
fn matches(name: &str, title: &str, body: &str) -> bool {
    let n = norm(name);
    let t = norm(title);
    let b: String = norm(body).chars().take(30).collect();
    (!t.is_empty() || !b.is_empty()) && (t.is_empty() || n.contains(&t)) && (b.is_empty() || n.contains(&b))
}

unsafe fn run(_app: &str, title: &str, body: &str) -> windows::core::Result<()> {
    let ua: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;

    // Wait for the flyout to open.
    let desktop = ua.GetRootElement()?;
    let start = Instant::now();
    let root = loop {
        if let Some(el) = find_center(&ua, &desktop) {
            break el;
        }
        if start.elapsed() > Duration::from_millis(3000) {
            return Err(fail("Notification Center didn't open"));
        }
        std::thread::sleep(Duration::from_millis(80));
    };
    std::thread::sleep(Duration::from_millis(300)); // let its contents appear

    // 1. Find the notification (a list item). If it's hidden in a collapsed
    //    group ("+12 notifications"), open the groups and look again. Only
    //    the "+N notifications" buttons are ever pressed here.
    let mut target = None;
    for _ in 0..3 {
        let all = items(&ua, &root);
        target = all
            .iter()
            .find(|i| i.ctype == UIA_ListItemControlTypeId && matches(&i.name, title, body))
            .map(|i| i.el.clone());
        if target.is_some() {
            break;
        }
        let mut opened = false;
        for i in &all {
            if i.id == "SeeMoreLessButton" && i.name.trim_start().starts_with('+') && try_invoke(&i.el) {
                opened = true;
            }
        }
        if !opened {
            break;
        }
        std::thread::sleep(Duration::from_millis(350));
    }
    crate::log(&format!("reply: center open, notification {}", if target.is_some() { "found" } else { "not found" }));
    let Some(target) = target else {
        return Err(fail("notification not found in Notification Center"));
    };

    // 2. Expand the notification so its Reply box shows, then focus the box.
    for attempt in 0..4 {
        let inner = items(&ua, &target);
        if let Some(edit) = inner.iter().find(|i| i.ctype == UIA_EditControlTypeId) {
            edit.el.SetFocus()?;
            crate::log("reply: reply box focused");
            return Ok(());
        }
        if attempt == 0 && !try_expand(&target) {
            if let Some(b) = inner.iter().find(|i| i.id == "ExpandButton") {
                try_invoke(&b.el);
            }
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    crate::log("reply: no reply box in that notification");
    // No Reply box (the app doesn't offer one): at least select it.
    let _ = target.SetFocus();
    Ok(())
}

/// If %APPDATA%\Hush\debug-reply exists, write what Notification Center
/// contains to reply-dump.txt, to help adapt to new Windows versions.
/// Off by default, because the dump contains notification text.
unsafe fn debug_dump(ua: &IUIAutomation, root: &IUIAutomationElement) {
    let dir = crate::config::data_dir();
    if !dir.join("debug-reply").exists() {
        return;
    }
    let mut out = String::new();
    let Ok(cond) = ua.CreateTrueCondition() else { return };
    if let Ok(all) = root.FindAll(TreeScope_Descendants, &cond) {
        for i in 0..all.Length().unwrap_or(0) {
            if let Ok(el) = all.GetElement(i) {
                let s = |b: windows::core::Result<BSTR>| b.map(|b| String::from_utf16_lossy(&b)).unwrap_or_default();
                let name = s(el.CurrentName());
                let cls = s(el.CurrentClassName());
                let ct = el.CurrentControlType().unwrap_or_default().0;
                let auto = s(el.CurrentAutomationId());
                let ec = el.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId).is_ok();
                let inv = el.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId).is_ok();
                out.push_str(&format!("{ct}\t{cls}\t{auto}\tec={ec} inv={inv}\t{name}\n"));
            }
        }
    }
    crate::log(&format!("reply: dumped {} lines", out.lines().count()));
    let _ = std::fs::write(dir.join("reply-dump.txt"), out);
}

