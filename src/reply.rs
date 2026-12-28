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
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, IsWindow, IsWindowVisible, PostMessageW, WM_APP};

/// Sent to Hush's main window when a reply finishes: wParam 1 = sent,
/// 0 = not sent (the card keeps the text so Enter can retry). lParam = the card's window.
pub const WM_REPLY_DONE: u32 = WM_APP + 41;
/// Asks the UI thread to give focus back to a window (wParam).
pub const WM_RESTORE_FOCUS: u32 = WM_APP + 45;

/// How often to re-check while waiting for Notification Center to update.
const STEP: Duration = Duration::from_millis(25);

fn fail(msg: &str) -> windows::core::Error {
    windows::core::Error::new(windows::Win32::Foundation::E_FAIL, msg)
}

/// Notification Center's window title (Windows 11 / Windows 10).
pub(crate) fn is_center_title(t: &str) -> bool {
    t.eq_ignore_ascii_case("Notification Center") || t.eq_ignore_ascii_case("Action Center")
}

fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// Which Notification Center entry a reply should go to. Entries read
/// "<title>. <text>. . Received at 14:09", so the entry must *start* with the
/// sender's name; a name that only appears somewhere inside another entry
/// ("Dad: tell mom hi") doesn't count. When more than one entry fits and the
/// text can't tell them apart, there's no answer: sending to a guess could put
/// a private message in the wrong chat.
pub(crate) fn pick_strict(names: &[String], title: &str, body: &str) -> Option<usize> {
    let t = norm(title);
    if t.is_empty() {
        return None;
    }
    let b: String = norm(body).chars().take(30).collect();
    let starts = |n: &str| {
        let n = norm(n);
        n.starts_with(&t) && n[t.len()..].chars().next().is_none_or(|c| !c.is_alphanumeric())
    };
    let by_title: Vec<usize> = (0..names.len()).filter(|&i| starts(&names[i])).collect();
    match by_title.len() {
        0 => None,
        1 => Some(by_title[0]),
        _ if b.is_empty() => None,
        _ => {
            let both: Vec<usize> = by_title.iter().copied().filter(|&i| norm(&names[i]).contains(&b)).collect();
            match both.len() {
                0 => None,
                1 => Some(both[0]),
                // The same message twice (some apps post it twice): both are
                // the same chat, so the newest (listed first) is safe.
                _ if both.iter().all(|&i| norm(&names[i]) == norm(&names[both[0]])) => Some(both[0]),
                _ => None,
            }
        }
    }
}

/// Looser match, only for *showing* an entry (the user sees it and decides).
pub(crate) fn pick_loose(names: &[String], title: &str, body: &str) -> Option<usize> {
    if let Some(i) = pick_strict(names, title, body) {
        return Some(i);
    }
    let t = norm(title);
    let b: String = norm(body).chars().take(30).collect();
    let named: Vec<usize> = (0..names.len()).filter(|&i| !t.is_empty() && norm(&names[i]).contains(&t)).collect();
    named
        .iter()
        .copied()
        .find(|&i| !b.is_empty() && norm(&names[i]).contains(&b))
        .or(named.first().copied())
        .or_else(|| (0..names.len()).find(|&i| !b.is_empty() && norm(&names[i]).contains(&b)))
}

/// Only one reply (or "open in Notification Center") at a time: they all
/// drive the same Notification Center.
static BUSY: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Keeps Notification Center off-screen while alive; always lets it show
/// again when dropped, even if a reply bails out early.
struct Silent;

impl Silent {
    fn on() -> Self {
        crate::banner::SILENT_CENTER.store(true, Ordering::Relaxed);
        Silent
    }
}

impl Drop for Silent {
    fn drop(&mut self) {
        crate::banner::SILENT_CENTER.store(false, Ordering::Relaxed);
    }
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
    /// its window when Windows shows it; the first time after a while it can
    /// miss that (the window is only uncloaked, or renamed late), so the
    /// desktop's top-level windows are searched too.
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
            if let Ok(el) = self.ua.ElementFromHandle(h) {
                crate::banner::found_center(h);
                return Some(el);
            }
        }
        let root = self.ua.GetRootElement().ok()?;
        let class = self.ua.CreatePropertyCondition(UIA_ClassNamePropertyId, &VARIANT::from("Windows.UI.Core.CoreWindow")).ok()?;
        let all = root.FindAll(TreeScope_Children, &class).ok()?;
        for i in 0..all.Length().unwrap_or(0) {
            let Ok(el) = all.GetElement(i) else { continue };
            let name = el.CurrentName().map(|b| String::from_utf16_lossy(&b)).unwrap_or_default();
            if is_center_title(&name) {
                if let Ok(h) = el.CurrentNativeWindowHandle() {
                    if !h.0.is_null() {
                        crate::banner::found_center(h);
                    }
                }
                return Some(el);
            }
        }
        None
    }

    /// Waits for Notification Center to open. If Windows ignored the first
    /// request (it sometimes does right after being idle), asks once more.
    unsafe fn wait_center(&self) -> windows::core::Result<IUIAutomationElement> {
        let start = Instant::now();
        let mut asked_again = false;
        loop {
            if let Some(el) = self.center() {
                return Ok(el);
            }
            if !asked_again && start.elapsed() > Duration::from_millis(1500) {
                crate::shell_open("ms-actioncenter:", None);
                asked_again = true;
            }
            if start.elapsed() > Duration::from_millis(4500) {
                return Err(fail("Notification Center didn't open"));
            }
            std::thread::sleep(STEP);
        }
    }

    /// The notification in Notification Center. Entries read
    /// "<title>. <text>. . Received at 14:09". Chat apps update one entry per
    /// conversation with the newest message, so the title (the sender) is what
    /// matters; the text only breaks ties.
    unsafe fn target(&self, root: &IUIAutomationElement, title: &str, body: &str, strict: bool) -> windows::core::Result<IUIAutomationElement> {
        let items = self.cond_type(UIA_ListItemControlTypeId)?;
        let more = self.cond_id("SeeMoreLessButton")?;
        let start = Instant::now();
        let mut opened_groups = false;
        loop {
            let list = self.find(root, &items);
            let names: Vec<String> = list.iter().map(|(_, n, _)| n.clone()).collect();
            let pick = if strict { pick_strict(&names, title, body) } else { pick_loose(&names, title, body) };
            if let Some(i) = pick {
                return Ok(list[i].0.clone());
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
                return Err(fail("couldn't tell which notification to reply to"));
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

/// Posted to the main window when Answer / Decline was pressed:
/// wParam 1 = done, 0 = couldn't.
pub const WM_CALL_DONE: u32 = WM_APP + 48;

/// What a call button is called in different apps (lower case).
pub(crate) fn is_answer(name: &str) -> bool {
    let n = name.to_lowercase();
    ["accept", "answer", "pick up", "join"].iter().any(|k| n.contains(k)) && !is_decline(name)
}

pub(crate) fn is_decline(name: &str) -> bool {
    let n = name.to_lowercase();
    ["decline", "reject", "ignore", "hang up", "end call", "dismiss"].iter().any(|k| n.contains(k))
}

/// Presses Answer (or Decline) on an incoming call. The call's own banner is
/// tried first (Hush keeps it off-screen, so nothing flashes); if it's gone,
/// the call is looked for in Notification Center, kept off-screen as well.
pub fn call_button(title: String, body: String, answer: bool, main: isize) {
    std::thread::spawn(move || unsafe {
        let _busy = BUSY.lock().unwrap_or_else(|e| e.into_inner());
        let _com = crate::ComGuard::mta();
        let ok = Ua::new().map(|ua| press_call(&ua, &title, &body, answer)).unwrap_or(false);
        crate::log(&format!("call: {} {}", if answer { "answer" } else { "decline" }, if ok { "pressed" } else { "button not found" }));
        let _ = PostMessageW(Some(HWND(main as *mut _)), WM_CALL_DONE, WPARAM(ok as usize), LPARAM(answer as isize));
    });
}

unsafe fn press_call(ua: &Ua, title: &str, body: &str, answer: bool) -> bool {
    let want = |n: &str| if answer { is_answer(n) } else { is_decline(n) };
    let Ok(buttons) = ua.cond_type(UIA_ButtonControlTypeId) else { return false };
    // 1. the banner(s) Hush hid, then any banner still on screen
    let mut windows: Vec<HWND> = crate::banner::hidden_banners().into_iter().map(|h| HWND(h as *mut _)).collect();
    if let Ok(h) = FindWindowW(None, w!("New notification")) {
        windows.push(h);
    }
    for h in windows {
        let Ok(root) = ua.ua.ElementFromHandle(h) else { continue };
        let found = ua.find(&root, &buttons);
        crate::log(&format!("call: banner buttons: {}", found.iter().map(|(_, n, _)| n.as_str()).collect::<Vec<_>>().join(" | ")));
        if let Some((el, _, _)) = found.iter().find(|(_, n, _)| want(n)) {
            if invoke(el) {
                return true;
            }
        }
    }
    // 2. Notification Center, off-screen like a reply
    let silent = Silent::on();
    crate::shell_open("ms-actioncenter:", None);
    let mut ok = false;
    if let Ok(root) = ua.wait_center() {
        if let Ok(target) = ua.target(&root, title, body, false) {
            let _ = expand(&target);
            std::thread::sleep(Duration::from_millis(150));
            if let Some((el, _, _)) = ua.find(&target, &buttons).into_iter().find(|(_, n, _)| want(n)) {
                ok = invoke(&el);
            }
        }
    }
    close_center();
    drop(silent);
    ok
}

/// Sends `text` as a reply to the notification with this title and text,
/// without showing anything. `back_to` is the window to give focus back to.
pub fn send(title: String, body: String, text: String, main: isize, card: isize, back_to: isize) {
    std::thread::spawn(move || unsafe {
        let _busy = BUSY.lock().unwrap_or_else(|e| e.into_inner());
        let _com = crate::ComGuard::mta();
        let t0 = Instant::now();
        let silent = Silent::on();
        crate::shell_open("ms-actioncenter:", None);
        let r = Ua::new().and_then(|ua| send_inner(&ua, &title, &body, &text));
        // Hand focus back (done by the UI thread); Notification Center closes
        // when it loses focus.
        if back_to != 0 {
            let _ = PostMessageW(Some(HWND(main as *mut _)), WM_RESTORE_FOCUS, WPARAM(back_to as usize), LPARAM(0));
        }
        // Keep it hidden until it has really closed, so it can never pop
        // into view afterwards (it did when a reply failed).
        close_center();
        drop(silent);
        let ok = match r {
            Ok(()) => {
                crate::log(&format!("reply: sent in {} ms", t0.elapsed().as_millis()));
                true
            }
            Err(e) => {
                // Don't throw Notification Center in the user's face: the
                // card keeps the reply so Enter can try again.
                crate::log(&format!("reply: couldn't send ({e})"));
                false
            }
        };
        let _ = PostMessageW(Some(HWND(main as *mut _)), WM_REPLY_DONE, WPARAM(ok as usize), LPARAM(card));
    });
}

/// Waits for Notification Center to close after a reply; if it's still the
/// active window after a moment, presses Escape on it (only on it).
unsafe fn close_center() {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    let nc = HWND(crate::banner::NOTIFICATION_CENTER.load(Ordering::Relaxed) as *mut _);
    let is_open = || !nc.0.is_null() && IsWindowVisible(nc).as_bool() && windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() == nc;
    let start = Instant::now();
    let mut pressed = false;
    while start.elapsed() < Duration::from_millis(1500) {
        if !is_open() {
            break;
        }
        if !pressed && start.elapsed() > Duration::from_millis(400) {
            pressed = true;
            let key = |flags| INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_ESCAPE, wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
            };
            SendInput(&[key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)], std::mem::size_of::<INPUT>() as i32);
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    // a beat for the closing animation, still off-screen
    std::thread::sleep(Duration::from_millis(150));
}

unsafe fn send_inner(ua: &Ua, title: &str, body: &str, text: &str) -> windows::core::Result<()> {
    let root = ua.wait_center()?;
    let target = ua.target(&root, title, body, true)?;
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
    let target = ua.target(&root, title, body, false)?;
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
        let _busy = BUSY.lock().unwrap_or_else(|e| e.into_inner());
        let _com = crate::ComGuard::mta();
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
        let _com = crate::ComGuard::mta();
        std::thread::sleep(Duration::from_millis(600));
        if let Ok(ua) = Ua::new() {
            if let Ok(root) = ua.ua.ElementFromHandle(HWND(hwnd as *mut _)) {
                debug_dump(&ua, &root);
            }
        }
    });
}

/// The debug dump holds notification text, so once debugging is switched
/// off (the debug-reply file removed) the old dump is deleted at startup.
pub fn tidy_debug_files() {
    let dir = crate::config::data_dir();
    if !dir.join("debug-reply").exists() {
        let _ = std::fs::remove_file(dir.join("reply-dump.txt"));
    }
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

#[cfg(test)]
mod tests {
    use super::{is_answer, is_decline, pick_loose, pick_strict};

    #[test]
    fn call_buttons_by_name() {
        for n in ["Accept", "Answer", "Accept video", "Accept audio", "Join call"] {
            assert!(is_answer(n), "{n}");
        }
        for n in ["Decline", "Reject", "Ignore", "Hang up"] {
            assert!(is_decline(n), "{n}");
            assert!(!is_answer(n), "{n}");
        }
    }


    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn strict_needs_the_entry_to_start_with_the_sender() {
        let nc = v(&["Dad. tell mom I'm late. . Received at 14:02", "Mom. are you coming?. . Received at 14:09"]);
        assert_eq!(pick_strict(&nc, "Mom", "are you coming?"), Some(1));
        // only Dad's entry mentions "mom": no match, don't guess
        let only_dad = v(&["Dad. tell mom I'm late. . Received at 14:02"]);
        assert_eq!(pick_strict(&only_dad, "Mom", "are you coming?"), None);
        // "Momo" is someone else
        let momo = v(&["Momo. hey. . Received at 14:00"]);
        assert_eq!(pick_strict(&momo, "Mom", "hey"), None);
    }

    #[test]
    fn strict_takes_the_newest_of_an_exact_repeat() {
        // WhatsApp sometimes posts the same message twice: same chat either way
        let nc = v(&["Matthew. Hello. . Received at 14:16", "Matthew. Hello. . Received at 14:16"]);
        assert_eq!(pick_strict(&nc, "Matthew", "Hello"), Some(0));
        // but two different messages that both contain the text stay ambiguous
        let nc = v(&["Matthew. Hello. . Received at 14:16", "Matthew. Hello there. . Received at 14:17"]);
        assert_eq!(pick_strict(&nc, "Matthew", "Hello"), None);
    }

    #[test]
    fn strict_refuses_to_guess_between_two() {
        let nc = v(&["Priya. see you at 7. . Received", "Priya. bring the charger. . Received"]);
        assert_eq!(pick_strict(&nc, "Priya", "bring the charger"), Some(1));
        assert_eq!(pick_strict(&nc, "Priya", "something else"), None);
        assert_eq!(pick_strict(&nc, "Priya", ""), None);
    }

    #[test]
    fn loose_is_only_for_showing() {
        let only_dad = v(&["Dad. tell mom I'm late. . Received at 14:02"]);
        assert_eq!(pick_loose(&only_dad, "Mom", "x"), Some(0));
    }
}
