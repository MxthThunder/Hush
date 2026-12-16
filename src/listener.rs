//! Watches Windows' notification list on a background thread and hands new
//! ones to the UI thread.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::Duration;

use windows::Foundation::Size;
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat};
use windows::Storage::Streams::{Buffer, DataReader};
use windows::UI::Notifications::Management::{UserNotificationListener, UserNotificationListenerAccessStatus};
use windows::UI::Notifications::{KnownNotificationBindings, NotificationKinds, UserNotification};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub const WM_NEW_NOTIFICATION: u32 = 0x8000 + 2; // WM_APP + 2

/// App logo as premultiplied BGRA pixels.
pub struct Icon {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

#[derive(Clone, Default)]
pub struct Notif {
    pub id: u32,
    pub app: String,
    pub aumid: String,
    pub title: String,
    pub body: String,
    pub icon: Option<Arc<Icon>>,
}

fn load_logo(info: &windows::ApplicationModel::AppInfo) -> windows::core::Result<Icon> {
    let stream = info.DisplayInfo()?.GetLogo(Size { Width: 64.0, Height: 64.0 })?.OpenReadAsync()?.join()?;
    let decoder = BitmapDecoder::CreateAsync(&stream)?.join()?;
    let bmp = decoder.GetSoftwareBitmapConvertedAsync(BitmapPixelFormat::Bgra8, BitmapAlphaMode::Premultiplied)?.join()?;
    let (w, h) = (bmp.PixelWidth()? as u32, bmp.PixelHeight()? as u32);
    if w == 0 || h == 0 || w > 1024 || h > 1024 {
        return Err(windows::core::Error::empty());
    }
    let buf = Buffer::Create(w * h * 4)?;
    bmp.CopyToBuffer(&buf)?;
    let mut px = vec![0u8; (w * h * 4) as usize];
    DataReader::FromBuffer(&buf)?.ReadBytes(&mut px)?;
    Ok(Icon { w, h, px })
}

fn read(n: &UserNotification, icons: &mut HashMap<String, Option<Arc<Icon>>>) -> windows::core::Result<Notif> {
    let id = n.Id()?;
    let mut icon = None;
    let (app, aumid) = match n.AppInfo() {
        Ok(info) => {
            let aumid = info.AppUserModelId().map(|s| s.to_string_lossy()).unwrap_or_default();
            let name = info
                .DisplayInfo()
                .and_then(|d| d.DisplayName())
                .map(|s| s.to_string_lossy())
                .unwrap_or_default();
            icon = icons
                .entry(aumid.clone())
                .or_insert_with(|| match load_logo(&info) {
                    Ok(i) => Some(Arc::new(i)),
                    Err(e) => {
                        crate::log(&format!("no logo for {aumid}: {e}"));
                        None
                    }
                })
                .clone();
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
    Ok(Notif { id, app, aumid, title, body, icon })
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
    let mut icons: HashMap<String, Option<Arc<Icon>>> = HashMap::new();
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
                if let Ok(notif) = read(n, &mut icons) {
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
