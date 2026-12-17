//! Watches Windows' notification list on a background thread and hands new
//! ones to the UI thread.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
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
/// A sender photo finished downloading; see `take_photos`.
pub const WM_PHOTO: u32 = 0x8000 + 43; // WM_APP + 43

static PHOTOS: Mutex<Vec<(u32, Arc<Icon>)>> = Mutex::new(Vec::new());

/// Photos downloaded since the last call: (notification id, picture).
pub fn take_photos() -> Vec<(u32, Arc<Icon>)> {
    PHOTOS.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default()
}

/// A picture (app logo or sender photo) as premultiplied BGRA pixels.
pub struct Icon {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
    /// fills its whole square (a "plated" tile or a photo) rather than being
    /// a shape on a transparent background
    pub opaque: bool,
    /// average brightness (0..1) of its visible pixels
    pub luma: f32,
    /// how colourful it is (0 = black/white/grey)
    pub chroma: f32,
    /// the last size it was drawn at, already scaled (px, pixels)
    sized: Mutex<Option<(u32, Arc<Vec<u8>>)>>,
}

impl Icon {
    pub fn new(w: u32, h: u32, px: Vec<u8>) -> Self {
        let a = |x: u32, y: u32| px[((y * w + x) * 4 + 3) as usize];
        let opaque = w > 2 && h > 2 && [a(1, 1), a(w - 2, 1), a(1, h - 2), a(w - 2, h - 2)].iter().all(|&v| v > 200);
        let (mut sum, mut csum, mut wt) = (0f32, 0f32, 0f32);
        for p in px.chunks_exact(4).step_by(3) {
            let al = p[3] as f32 / 255.0;
            if al > 0.1 {
                // premultiplied: un-premultiply first
                let (b, g, r) = (p[0] as f32 / 255.0 / al, p[1] as f32 / 255.0 / al, p[2] as f32 / 255.0 / al);
                let l = 0.0722 * b + 0.7152 * g + 0.2126 * r;
                let c = r.max(g).max(b) - r.min(g).min(b);
                sum += l.min(1.0) * al;
                csum += c.min(1.0) * al;
                wt += al;
            }
        }
        let (luma, chroma) = if wt > 0.0 { (sum / wt, csum / wt) } else { (0.5, 0.0) };
        Self { w, h, px, opaque, luma, chroma, sized: Mutex::new(None) }
    }

    /// An app logo with its empty margin cut off, centred on a square canvas,
    /// so the logo itself fills the space it's drawn in.
    pub fn trimmed(w: u32, h: u32, px: Vec<u8>) -> Self {
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
        for y in 0..h {
            for x in 0..w {
                if px[((y * w + x) * 4 + 3) as usize] > 12 {
                    x0 = x0.min(x);
                    y0 = y0.min(y);
                    x1 = x1.max(x);
                    y1 = y1.max(y);
                }
            }
        }
        if x1 < x0 || y1 < y0 {
            return Self::new(w, h, px);
        }
        let (cw, ch) = (x1 - x0 + 1, y1 - y0 + 1);
        let side = cw.max(ch);
        let (ox, oy) = ((side - cw) / 2, (side - ch) / 2);
        let mut out = vec![0u8; (side * side * 4) as usize];
        for y in 0..ch {
            let s = (((y0 + y) * w + x0) * 4) as usize;
            let d = (((oy + y) * side + ox) * 4) as usize;
            out[d..d + (cw * 4) as usize].copy_from_slice(&px[s..s + (cw * 4) as usize]);
        }
        Self::new(side, side, out)
    }

    /// The picture scaled to `n` x `n` pixels (area-averaged, so small sizes
    /// stay sharp and smooth). The last size is kept.
    pub fn sized(&self, n: u32) -> Arc<Vec<u8>> {
        let n = n.clamp(1, 512);
        if let Ok(g) = self.sized.lock() {
            if let Some((m, v)) = g.as_ref() {
                if *m == n {
                    return v.clone();
                }
            }
        }
        let v = Arc::new(resample(&self.px, self.w, self.h, n));
        if let Ok(mut g) = self.sized.lock() {
            *g = Some((n, v.clone()));
        }
        v
    }
}

/// Area-average resample of premultiplied BGRA into an n x n square.
fn resample(px: &[u8], w: u32, h: u32, n: u32) -> Vec<u8> {
    let mut out = vec![0u8; (n * n * 4) as usize];
    let (sx, sy) = (w as f32 / n as f32, h as f32 / n as f32);
    for oy in 0..n {
        let (fy0, fy1) = (oy as f32 * sy, (oy + 1) as f32 * sy);
        for ox in 0..n {
            let (fx0, fx1) = (ox as f32 * sx, (ox + 1) as f32 * sx);
            let mut acc = [0f32; 4];
            let mut wsum = 0f32;
            let mut y = fy0.floor() as u32;
            while (y as f32) < fy1 && y < h {
                let wy = (fy1.min(y as f32 + 1.0) - fy0.max(y as f32)).max(0.0);
                let mut x = fx0.floor() as u32;
                while (x as f32) < fx1 && x < w {
                    let wx = (fx1.min(x as f32 + 1.0) - fx0.max(x as f32)).max(0.0);
                    let k = wx * wy;
                    let i = ((y * w + x) * 4) as usize;
                    for c in 0..4 {
                        acc[c] += px[i + c] as f32 * k;
                    }
                    wsum += k;
                    x += 1;
                }
                y += 1;
            }
            let o = ((oy * n + ox) * 4) as usize;
            if wsum > 0.0 {
                for c in 0..4 {
                    out[o + c] = (acc[c] / wsum).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
    out
}

#[derive(Clone, Default)]
pub struct Notif {
    pub id: u32,
    pub app: String,
    pub aumid: String,
    pub title: String,
    pub body: String,
    pub icon: Option<Arc<Icon>>,
    /// the sender's picture, when the notification has one
    pub photo: Option<Arc<Icon>>,
}

fn load_logo(info: &windows::ApplicationModel::AppInfo) -> windows::core::Result<Icon> {
    let stream = info.DisplayInfo()?.GetLogo(Size { Width: 128.0, Height: 128.0 })?.OpenReadAsync()?.join()?;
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
    Ok(Icon::trimmed(w, h, px))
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
    Ok(Notif { id, app, aumid, title, body, icon, photo: None })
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
                if let Ok(mut notif) = read(n, &mut icons) {
                    match crate::photo::find(notif.id, &notif.aumid, &notif.title) {
                        crate::photo::Found::Ready(p) => notif.photo = Some(p),
                        crate::photo::Found::Remote(url) => {
                            // download in the background; the card gets the picture when it arrives
                            let nid = notif.id;
                            std::thread::spawn(move || {
                                let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                                if let Some(p) = crate::photo::download(&url) {
                                    if let Ok(mut q) = PHOTOS.lock() {
                                        q.push((nid, p));
                                    }
                                    unsafe {
                                        let _ = PostMessageW(Some(HWND(ui_hwnd as _)), WM_PHOTO, WPARAM(0), LPARAM(0));
                                    }
                                }
                            });
                        }
                        crate::photo::Found::None => {}
                    }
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
