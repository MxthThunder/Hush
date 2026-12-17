//! Looks on GitHub once a day for a newer Hush. Only the version number is
//! read (from where the "latest release" page points); nothing is sent apart
//! from the request itself, and nothing is downloaded or installed. The Store
//! version skips this, since the Store updates it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::core::HSTRING;
use windows::Foundation::{AsyncStatus, Uri};
use windows::Web::Http::{HttpClient, HttpCompletionOption};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const WM_UPDATE: u32 = WM_APP + 44;
pub const LATEST: &str = "https://github.com/MxthThunder/Hush/releases/latest";

/// turned on and off from the settings
pub static ENABLED: AtomicBool = AtomicBool::new(true);
static FOUND: Mutex<Option<String>> = Mutex::new(None);

/// "v0.3.6" / "0.3.6" -> (0, 3, 6)
pub fn parse(v: &str) -> Option<(u32, u32, u32)> {
    let mut it = v.trim().trim_start_matches(['v', 'V']).split(['.', '-', '+']).map(|p| p.parse::<u32>());
    let a = it.next()?.ok()?;
    let b = it.next().and_then(|r| r.ok()).unwrap_or(0);
    let c = it.next().and_then(|r| r.ok()).unwrap_or(0);
    Some((a, b, c))
}

/// The newer version found, if any (e.g. "0.3.7").
pub fn found() -> Option<String> {
    FOUND.lock().ok()?.clone()
}

/// Version of the latest GitHub release, read from the release page's address.
fn latest() -> windows::core::Result<String> {
    let client = HttpClient::new()?;
    let _ = client.DefaultRequestHeaders()?.UserAgent()?.TryParseAdd(&HSTRING::from(format!("Hush/{}", crate::VERSION)));
    let op = client.GetWithOptionAsync(&Uri::CreateUri(&HSTRING::from(LATEST))?, HttpCompletionOption::ResponseHeadersRead)?;
    let start = Instant::now();
    while op.Status()? == AsyncStatus::Started {
        if start.elapsed() > Duration::from_secs(15) {
            let _ = op.Cancel();
            return Err(windows::core::Error::empty());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let resp = op.GetResults()?;
    // .../releases/tag/v0.3.6
    let url = resp.RequestMessage()?.RequestUri()?.AbsoluteUri()?.to_string_lossy();
    let _ = resp.Close();
    url.rsplit_once("/tag/").map(|(_, t)| t.to_string()).ok_or_else(windows::core::Error::empty)
}

fn check(main: isize) {
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    let Ok(tag) = latest() else {
        crate::log("update: couldn't reach GitHub");
        return;
    };
    let (Some(new), Some(cur)) = (parse(&tag), parse(crate::VERSION)) else { return };
    if new > cur {
        let v = format!("{}.{}.{}", new.0, new.1, new.2);
        if let Ok(mut f) = FOUND.lock() {
            *f = Some(v);
        }
        unsafe {
            let _ = PostMessageW(Some(HWND(main as _)), WM_UPDATE, WPARAM(0), LPARAM(0));
        }
    }
}

/// Starts the daily check in the background (first one a minute after start).
pub fn start(main: HWND) {
    if crate::packaged::is_packaged() {
        return;
    }
    let main = main.0 as isize;
    std::thread::spawn(move || unsafe {
        let _ = windows::Win32::System::WinRT::RoInitialize(windows::Win32::System::WinRT::RO_INIT_MULTITHREADED);
        std::thread::sleep(Duration::from_secs(60));
        loop {
            check(main);
            std::thread::sleep(Duration::from_secs(24 * 60 * 60));
        }
    });
}
