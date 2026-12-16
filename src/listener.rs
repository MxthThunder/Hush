//! Watches Windows' notification list on a background thread and hands new
//! ones to the UI thread.

use std::collections::HashSet;
use std::sync::mpsc::Sender;
use std::time::Duration;

use windows::UI::Notifications::Management::{UserNotificationListener, UserNotificationListenerAccessStatus};
use windows::UI::Notifications::{KnownNotificationBindings, NotificationKinds, UserNotification};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub const WM_NEW_NOTIFICATION: u32 = 0x8000 + 2; // WM_APP + 2

#[derive(Clone, Debug)]
pub struct Notif {
    pub id: u32,
    pub app: String,
    pub aumid: String,
    pub title: String,
    pub body: String,
}

fn read(n: &UserNotification) -> windows::core::Result<Notif> {
    let id = n.Id()?;
    let (app, aumid) = match n.AppInfo() {
        Ok(info) => {
            let aumid = info.AppUserModelId().map(|s| s.to_string_lossy()).unwrap_or_default();
            let name = info
                .DisplayInfo()
                .and_then(|d| d.DisplayName())
                .map(|s| s.to_string_lossy())
                .unwrap_or_default();
            (if name.is_empty() { "Notification".to_string() } else { name }, aumid)
        }
        Err(_) => ("Notification".to_string(), String::new()),
    };

    let mut lines: Vec<String> = Vec::new();
    if let Ok(binding) = n
        .Notification()
        .and_then(|t| t.Visual())
        .and_then(|v| v.GetBinding(&KnownNotificationBindings::ToastGeneric()?))
    {
        if let Ok(texts) = binding.GetTextElements() {
            for t in &texts {
                if let Ok(s) = t.Text() {
                    let s = s.to_string_lossy();
                    if !s.trim().is_empty() {
                        lines.push(s);
                    }
                }
            }
        }
    }
    let title = if lines.is_empty() { app.clone() } else { lines.remove(0) };
    let body = lines.join("\n");
    Ok(Notif { id, app, aumid, title, body })
}

/// Runs forever. `ui_hwnd` is the hidden main window (as isize so it is Send).
pub fn run(tx: Sender<Notif>, ui_hwnd: isize, poll_ms: u64) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let listener = match UserNotificationListener::Current() {
        Ok(l) => l,
        Err(e) => {
            crate::log(&format!("listener unavailable: {e}"));
            return;
        }
    };

    // Wait until the user has allowed access (the UI thread asks for it).
    loop {
        if let Ok(s) = listener.GetAccessStatus() {
            if s == UserNotificationListenerAccessStatus::Allowed {
                break;
            }
        }
        std::thread::sleep(Duration::from_secs(2));
    }

    let fetch = || -> windows::core::Result<Vec<UserNotification>> {
        let list = listener.GetNotificationsAsync(NotificationKinds::Toast)?.join()?;
        Ok((&list).into_iter().collect())
    };

    // Notifications already in Notification Center at startup are not shown.
    let mut seen: HashSet<u32> = fetch()
        .map(|v| v.iter().filter_map(|n| n.Id().ok()).collect())
        .unwrap_or_default();

    loop {
        std::thread::sleep(Duration::from_millis(poll_ms.max(150)));
        let list = match fetch() {
            Ok(l) => l,
            Err(e) => {
                crate::log(&format!("read failed: {e}"));
                continue;
            }
        };
        let mut current = HashSet::with_capacity(list.len());
        let mut fresh = false;
        for n in &list {
            let Ok(id) = n.Id() else { continue };
            current.insert(id);
            if !seen.contains(&id) {
                if let Ok(notif) = read(n) {
                    if tx.send(notif).is_err() {
                        return;
                    }
                    fresh = true;
                }
            }
        }
        seen = current;
        if fresh {
            unsafe {
                let _ = PostMessageW(Some(HWND(ui_hwnd as _)), WM_NEW_NOTIFICATION, WPARAM(0), LPARAM(0));
            }
        }
    }
}

/// Removes a notification from Notification Center.
pub fn remove(id: u32) {
    if let Ok(l) = UserNotificationListener::Current() {
        let _ = l.RemoveNotification(id);
    }
}
