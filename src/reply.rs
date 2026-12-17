//! Replying to notifications.
//!
//! Windows only lets its own panels use a notification's Reply box. So when
//! you reply from a Hush card, Hush opens Notification Center off-screen,
//! finds that notification through UI Automation (the accessibility interface
//! screen readers use), types your text into its Reply box and presses its
//! Send button, then hands focus back. If that fails, Notification Center is
//! shown with your text already filled in, so nothing is lost.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use windows::core::{w, BSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, IsWindow, IsWindowVisible, PostMessageW, WM_APP};

/// Sent to Hush's main window when a reply finishes: wParam 1 = sent,
/// 0 = Notification Center was shown instead. lParam = the card's window.
pub const WM_REPLY_DONE: u32 = WM_APP + 41;

/// How often to re-check while waiting for Notification Center to update.
const STEP: Duration = Duration::from_millis(25);

fn fail(msg: &str) -> windows::core::Error {
    windows::core::Error::new(windows::Win32::Foundation::E_FAIL, msg)
}

fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

struct Ua {
    ua: IUIAutomation,
    cache: IUIAutomationCacheRequest,
}

impl Ua {
    unsafe fn new() -> windows::core::Result<Self> {
        let ua: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        // Fetch names and ids in one round trip instead of one call each.
        let cache = ua.CreateCacheRequest()?;
        cache.AddProperty(UIA_NamePropertyId)?;
        cache.AddProperty(UIA_AutomationIdPropertyId)?;
        cache.AddProperty(UIA_ControlTypePropertyId)?;
        Ok(Self { ua, cache })
    }

    unsafe fn cond_type(&self, t: UIA_CONTROLTYPE_ID) -> windows::core::Result<IUIAutomationCondition> {
        self.ua.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(t.0))
    }

    unsafe fn cond_id(&self, id: &str) -> windows::core::Result<IUIAutomationCondition> {
        self.ua.CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from(id))
    }

    /// Elements under `root` matching `cond`, with their (cached) names.
    unsafe fn find(&self, root: &IUIAutomationElement, cond: &IUIAutomationCondition) -> Vec<(IUIAutomationElement, String, String)> {
        let mut v = Vec::new();
        if let Ok(all) = root.FindAllBuildCache(TreeScope_Descendants, cond, &self.cache) {
            for i in 0..all.Length().unwrap_or(0) {
                if let Ok(el) = all.GetElement(i) {
                    let name = el.CachedName().map(|b| String::from_utf16_lossy(&b)).unwrap_or_default();
                    let id = el.CachedAutomationId().map(|b| String::from_utf16_lossy(&b)).unwrap_or_default();
                    v.push((el, name, id));
                }
            }
        }
        v
    }

    /// The Notification Center flyout, once it's open. The banner hook records
    /// its window when Windows shows it (ordinary window searches can't see it).
    unsafe fn center(&self) -> Option<IUIAutomationElement> {
        let h = crate::banner::NOTIFICATION_CENTER.load(Ordering::Relaxed);
        if h != 0 {
            let hwnd = HWND(h as *mut _);
            if IsWindow(Some(hwnd)).as_bool() && IsWindowVisible(hwnd).as_bool() {
                if let Ok(el) = self.ua.ElementFromHandle(hwnd) {
                    return Some(el);
                }
            }
        }
        if let Ok(h) = FindWindowW(None, w!("Notification Center")) {
            return self.ua.ElementFromHandle(h).ok();
        }
        None
    }

    unsafe fn wait_center(&self) -> windows::core::Result<IUIAutomationElement> {
        let start = Instant::now();
        loop {
            if let Some(el) = self.center() {
                return Ok(el);
            }
            if start.elapsed() > Duration::from_millis(2500) {
                return Err(fail("Notification Center didn't open"));
            }
            std::thread::sleep(STEP);
        }
    }

    /// The notification in Notification Center. Entries read
    /// "<title>. <text>. . Received at 14:09". Chat apps update one entry per
    /// conversation with the newest message, so the title (the sender) is what
    /// matters; the text only breaks ties.
    unsafe fn target(&self, root: &IUIAutomationElement, title: &str, body: &str) -> windows::core::Result<IUIAutomationElement> {
        let t = norm(title);
        let b: String = norm(body).chars().take(30).collect();
        let items = self.cond_type(UIA_ListItemControlTypeId)?;
        let more = self.cond_id("SeeMoreLessButton")?;
        let start = Instant::now();
        let mut opened_groups = false;
        loop {
            let list = self.find(root, &items);
            let named: Vec<_> = list.iter().filter(|(_, n, _)| !t.is_empty() && norm(n).contains(&t)).collect();
            let pick = named
                .iter()
                .find(|(_, n, _)| !b.is_empty() && norm(n).contains(&b))
                .or(named.first())
                .map(|(e, _, _)| e.clone())
                .or_else(|| list.iter().find(|(_, n, _)| !b.is_empty() && norm(n).contains(&b)).map(|(e, _, _)| e.clone()));
            if let Some(el) = pick {
                return Ok(el);
            }
            // Hidden in a collapsed group ("+12 notifications")? Open groups once.
            if !opened_groups && !list.is_empty() {
                for (el, name, _) in self.find(root, &more) {
                    if name.trim_start().starts_with('+') {
                        invoke(&el);
                    }
                }
                opened_groups = true;
            }
            if start.elapsed() > Duration::from_millis(1500) {
                return Err(fail("notification not found in Notification Center"));
            }
            std::thread::sleep(STEP);
        }
    }

    /// Expands the notification and returns its Reply box and Send button.
    unsafe fn reply_box(&self, target: &IUIAutomationElement) -> windows::core::Result<(IUIAutomationElement, Option<IUIAutomationElement>)> {
        let edit_cond = self.cond_type(UIA_EditControlTypeId)?;
        let start = Instant::now();
        let mut expanded = false;
        loop {
            if let Ok(edit) = target.FindFirst(TreeScope_Descendants, &edit_cond) {
                return Ok((edit.clone(), self.send_button(target, &edit)));
            }
            if !expanded {
                expanded = true;
                if !expand(target) {
                    if let Ok(btn) = target.FindFirst(TreeScope_Descendants, &self.cond_id("ExpandButton")?) {
                        invoke(&btn);
                    }
                }
            }
            if start.elapsed() > Duration::from_millis(1200) {
                return Err(fail("that notification has no Reply box"));
            }
            std::thread::sleep(STEP);
        }
    }

    /// The Send button: the button right after the Reply box, or any button
    /// named "Send".
    unsafe fn send_button(&self, target: &IUIAutomationElement, edit: &IUIAutomationElement) -> Option<IUIAutomationElement> {
        if let Ok(walker) = self.ua.ControlViewWalker() {
            let mut cur = walker.GetNextSiblingElement(edit).ok();
            for _ in 0..4 {
                let Some(el) = cur else { break };
                if el.CurrentControlType().ok() == Some(UIA_ButtonControlTypeId) {
                    return Some(el);
                }
                cur = walker.GetNextSiblingElement(&el).ok();
            }
        }
        let buttons = self.cond_type(UIA_ButtonControlTypeId).ok()?;
        self.find(target, &buttons)
            .into_iter()
            .find(|(_, n, id)| norm(n).contains("send") || id.to_lowercase().contains("send"))
            .map(|(e, _, _)| e)
    }
}

unsafe fn expand(el: &IUIAutomationElement) -> bool {
    if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId) {
        if p.CurrentExpandCollapseState().ok() == Some(ExpandCollapseState_Collapsed) {
            return p.Expand().is_ok();
        }
    }
    false
}

unsafe fn invoke(el: &IUIAutomationElement) -> bool {
    el.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId).and_then(|p| p.Invoke()).is_ok()
}

/// Sends `text` as a reply to the notification with this title and text,
/// without showing anything. `back_to` is the window to give focus back to.
pub fn send(title: String, body: String, text: String, main: isize, card: isize, back_to: isize) {
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let t0 = Instant::now();
        crate::banner::SILENT_CENTER.store(true, Ordering::Relaxed);
        crate::shell_open("ms-actioncenter:", None);
        let r = Ua::new().and_then(|ua| send_inner(&ua, &title, &body, &text));
        // Hand focus back; Notification Center closes when it loses focus.
        if back_to != 0 {
            crate::force_foreground(HWND(back_to as *mut _));
        }
        std::thread::sleep(Duration::from_millis(120));
        crate::banner::SILENT_CENTER.store(false, Ordering::Relaxed);
        let ok = match r {
            Ok(()) => {
                crate::log(&format!("reply: sent in {} ms", t0.elapsed().as_millis()));
                true
            }
            Err(e) => {
                crate::log(&format!("reply: couldn't send directly ({e}); showing Notification Center"));
                let _ = Ua::new().and_then(|ua| show(&ua, &title, &body, Some(&text)));
                false
            }
        };
        let _ = PostMessageW(Some(HWND(main as *mut _)), WM_REPLY_DONE, WPARAM(ok as usize), LPARAM(card));
    });
}

unsafe fn send_inner(ua: &Ua, title: &str, body: &str, text: &str) -> windows::core::Result<()> {
    let root = ua.wait_center()?;
    let target = ua.target(&root, title, body)?;
    let (edit, send) = ua.reply_box(&target)?;
    debug_dump(ua, &target);
    let value: IUIAutomationValuePattern = edit.GetCurrentPatternAs(UIA_ValuePatternId)?;
    value.SetValue(&BSTR::from(text))?;
    let send = send.ok_or_else(|| fail("no Send button next to the Reply box"))?;
    let invoke: IUIAutomationInvokePattern = send.GetCurrentPatternAs(UIA_InvokePatternId)?;
    invoke.Invoke()?;
    // Give Windows a moment to hand the reply to the app before closing.
    std::thread::sleep(Duration::from_millis(150));
    Ok(())
}

/// Shows Notification Center with this notification open (and `text` typed
/// into its Reply box, if given), cursor in the box.
unsafe fn show(ua: &Ua, title: &str, body: &str, text: Option<&str>) -> windows::core::Result<()> {
    crate::shell_open("ms-actioncenter:", None);
    let root = ua.wait_center()?;
    let target = ua.target(&root, title, body)?;
    match ua.reply_box(&target) {
        Ok((edit, _)) => {
            if let Some(t) = text {
                if let Ok(v) = edit.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) {
                    let _ = v.SetValue(&BSTR::from(t));
                }
            }
            edit.SetFocus()
        }
        Err(_) => target.SetFocus(),
    }
}

/// For apps without a Reply box ("Actions"): open that notification in
/// Notification Center so its buttons can be used.
pub fn open(title: String, body: String) {
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        if let Err(e) = Ua::new().and_then(|ua| show(&ua, &title, &body, None)) {
            crate::log(&format!("reply: {e}"));
        }
    });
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
        if let Ok(ua) = Ua::new() {
            if let Ok(root) = ua.ua.ElementFromHandle(HWND(hwnd as *mut _)) {
                debug_dump(&ua, &root);
            }
        }
    });
}

/// If %APPDATA%\Hush\debug-reply exists, write what's under `root` to
/// reply-dump.txt, to help adapt to new Windows versions. Off by default,
/// because the dump contains notification text.
unsafe fn debug_dump(ua: &Ua, root: &IUIAutomationElement) {
    let dir = crate::config::data_dir();
    if !dir.join("debug-reply").exists() {
        return;
    }
    let mut out = String::new();
    let Ok(cond) = ua.ua.CreateTrueCondition() else { return };
    if let Ok(all) = root.FindAll(TreeScope_Descendants, &cond) {
        for i in 0..all.Length().unwrap_or(0) {
            if let Ok(el) = all.GetElement(i) {
                let s = |b: windows::core::Result<BSTR>| b.map(|b| String::from_utf16_lossy(&b)).unwrap_or_default();
                let name = s(el.CurrentName());
                let cls = s(el.CurrentClassName());
                let ct = el.CurrentControlType().unwrap_or_default().0;
                let auto = s(el.CurrentAutomationId());
                out.push_str(&format!("{ct}\t{cls}\t{auto}\t{name}\n"));
            }
        }
    }
    crate::log(&format!("reply: dumped {} lines", out.lines().count()));
    let _ = std::fs::write(dir.join("reply-dump.txt"), out);
}
