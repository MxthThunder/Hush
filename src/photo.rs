//! Sender pictures ("profile pics") for notifications.
//!
//! The notification listener API gives Hush the text of a notification but not
//! its pictures. Windows keeps the full notification (including the picture the
//! app asked to show next to it, `placement="appLogoOverride"`) in its own
//! notification database, so Hush reads that one entry, read-only, with the
//! SQLite library that ships with Windows (winsqlite3.dll).
//!
//! Pictures saved on this PC are loaded straight from disk. Some apps (like
//! WhatsApp) only give a web link; those are downloaded only when the user
//! turns on "Download sender photos", which is off by default.

use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::core::{HSTRING, PCWSTR};
use windows::Foundation::{AsyncStatus, Uri};
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapDecoder, BitmapInterpolationMode, BitmapPixelFormat, BitmapTransform, ColorManagementMode, ExifOrientationMode};
use windows::Storage::Streams::{Buffer, DataReader, IRandomAccessStream, InMemoryRandomAccessStream, InputStreamOptions};
use windows::Storage::{FileAccessMode, StorageFile};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

use crate::listener::Icon;

/// Show pictures that apps saved on this PC (on by default).
pub static LOCAL: AtomicBool = AtomicBool::new(true);
/// Also download pictures that are only given as https links (off by default).
pub static ONLINE: AtomicBool = AtomicBool::new(false);

/// Pictures are decoded at this size (px, square) and scaled down when drawn.
const SIZE: u32 = 128;
/// Largest download accepted.
const MAX_BYTES: u32 = 2 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(6);

/// The picture a notification asked to show next to it.
pub struct Source {
    pub src: String,
}

// ------------------------------------------------------------ notification database

type Open = unsafe extern "C" fn(*const c_char, *mut *mut c_void, c_int, *const c_char) -> c_int;
type Prepare = unsafe extern "C" fn(*mut c_void, *const c_char, c_int, *mut *mut c_void, *mut *const c_char) -> c_int;
type BindInt64 = unsafe extern "C" fn(*mut c_void, c_int, i64) -> c_int;
type BindText = unsafe extern "C" fn(*mut c_void, c_int, *const c_char, c_int, isize) -> c_int;
type Step = unsafe extern "C" fn(*mut c_void) -> c_int;
type ColBlob = unsafe extern "C" fn(*mut c_void, c_int) -> *const c_void;
type ColBytes = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type Finalize = unsafe extern "C" fn(*mut c_void) -> c_int;
type Close = unsafe extern "C" fn(*mut c_void) -> c_int;
type Busy = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;

struct Sqlite {
    open: Open,
    prepare: Prepare,
    bind_int64: BindInt64,
    bind_text: BindText,
    step: Step,
    col_blob: ColBlob,
    col_bytes: ColBytes,
    finalize: Finalize,
    close: Close,
    busy: Busy,
}

const SQLITE_OK: c_int = 0;
const SQLITE_ROW: c_int = 100;
const SQLITE_OPEN_READONLY: c_int = 1;

fn sqlite() -> Option<&'static Sqlite> {
    static LIB: OnceLock<Option<Sqlite>> = OnceLock::new();
    LIB.get_or_init(|| unsafe {
        // Only ever from System32.
        let h = LoadLibraryExW(PCWSTR(HSTRING::from("winsqlite3.dll").as_ptr()), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        macro_rules! f {
            ($n:literal) => {
                std::mem::transmute::<unsafe extern "system" fn() -> isize, _>(GetProcAddress(h, windows::core::s!($n))?)
            };
        }
        Some(Sqlite {
            open: f!("sqlite3_open_v2"),
            prepare: f!("sqlite3_prepare_v2"),
            bind_int64: f!("sqlite3_bind_int64"),
            bind_text: f!("sqlite3_bind_text"),
            step: f!("sqlite3_step"),
            col_blob: f!("sqlite3_column_blob"),
            col_bytes: f!("sqlite3_column_bytes"),
            finalize: f!("sqlite3_finalize"),
            close: f!("sqlite3_close"),
            busy: f!("sqlite3_busy_timeout"),
        })
    })
    .as_ref()
}

/// The notification's XML, looked up by its id (falling back to the app's
/// newest notification).
fn payload(id: u32, aumid: &str, title: &str) -> Option<String> {
    let lib = sqlite()?;
    let base = std::env::var("LOCALAPPDATA").ok()?;
    let path = std::path::Path::new(&base).join(r"Microsoft\Windows\Notifications\wpndatabase.db");
    if !path.exists() {
        return None;
    }
    let cpath = CString::new(path.to_string_lossy().as_bytes()).ok()?;
    unsafe {
        let mut db = std::ptr::null_mut();
        if (lib.open)(cpath.as_ptr(), &mut db, SQLITE_OPEN_READONLY, std::ptr::null()) != SQLITE_OK {
            if !db.is_null() {
                (lib.close)(db);
            }
            return None;
        }
        (lib.busy)(db, 250);
        let query = |sql: &CStr, bind: &dyn Fn(*mut c_void)| -> Option<String> {
            let mut st = std::ptr::null_mut();
            if (lib.prepare)(db, sql.as_ptr(), -1, &mut st, std::ptr::null_mut()) != SQLITE_OK || st.is_null() {
                return None;
            }
            bind(st);
            let mut out = None;
            if (lib.step)(st) == SQLITE_ROW {
                let p = (lib.col_blob)(st, 0) as *const u8;
                let n = (lib.col_bytes)(st, 0);
                if !p.is_null() && n > 0 {
                    out = Some(String::from_utf8_lossy(std::slice::from_raw_parts(p, n as usize)).into_owned());
                }
            }
            (lib.finalize)(st);
            out
        };
        let by_id = || {
            query(c"SELECT Payload FROM Notification WHERE Id = ?1 AND Type = 'toast'", &|st| {
                (lib.bind_int64)(st, 1, id as i64);
            })
        };
        // Windows may still be writing it: one more try a moment later
        let found = by_id().or_else(|| {
            std::thread::sleep(Duration::from_millis(120));
            by_id()
        });
        // one line in hush.log the first time, to confirm how lookups match
        static NOTED: AtomicBool = AtomicBool::new(false);
        if !NOTED.swap(true, Ordering::Relaxed) {
            crate::log(if found.is_some() { "photo: notification found by id" } else { "photo: not found by id, trying the app's newest" });
        }
        let found = found.or_else(|| {
            let a = CString::new(aumid).ok()?;
            query(
                c"SELECT n.Payload FROM Notification n JOIN NotificationHandler h ON n.HandlerId = h.RecordId WHERE h.PrimaryId = ?1 AND n.Type = 'toast' ORDER BY n.ArrivalTime DESC LIMIT 1",
                &|st| {
                    // SQLITE_TRANSIENT = -1: SQLite copies the text
                    (lib.bind_text)(st, 1, a.as_ptr(), -1, -1);
                },
            )
        })
        // the app's newest notification only counts if it's this one
        .filter(|xml| by_title(xml, title));
        (lib.close)(db);
        found
    }
}

/// Whether the notification XML has this title in it.
fn by_title(xml: &str, title: &str) -> bool {
    let t: String = title.chars().take(24).collect();
    let t = t.trim();
    if t.is_empty() {
        return false;
    }
    let esc = t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    xml.contains(t) || xml.contains(&esc) || unescape(xml).contains(t)
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let key = format!("{name}=");
    let mut rest = tag;
    while let Some(i) = rest.find(&key) {
        // make sure it's a whole attribute name
        let ok = i == 0 || rest[..i].ends_with(|c: char| c.is_whitespace());
        let after = &rest[i + key.len()..];
        let q = after.chars().next()?;
        if ok && (q == '"' || q == '\'') {
            let end = after[1..].find(q)?;
            return Some(unescape(&after[1..1 + end]));
        }
        rest = after;
    }
    None
}

fn unescape(s: &str) -> String {
    s.replace("&quot;", "\"").replace("&apos;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

/// The sender picture in a notification's XML: the image placed as the app
/// logo (where chat apps put the contact's photo).
fn sender_image(xml: &str) -> Option<Source> {
    let mut rest = xml;
    while let Some(i) = rest.find("<image") {
        rest = &rest[i..];
        let end = rest.find('>')?;
        let tag = &rest[..end];
        if attr(tag, "placement").as_deref() == Some("appLogoOverride") {
            let src = attr(tag, "src")?;
            if !src.trim().is_empty() {
                return Some(Source { src: src.trim().to_string() });
            }
        }
        rest = &rest[end..];
    }
    None
}

// ------------------------------------------------------------ loading

fn percent_decode(s: &str) -> String {
    // Works on bytes: "%" can be followed by any character, including ones
    // that take several bytes, so never slice the string itself here.
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = b.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
            if let Some(v) = hex {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A picture on this PC: a file path, file:/// link or ms-appdata:/// link.
fn local_path(src: &str, aumid: &str) -> Option<std::path::PathBuf> {
    let lower = src.to_ascii_lowercase();
    let p = if let Some(rest) = lower.strip_prefix("file:///").map(|_| &src[8..]) {
        percent_decode(rest).replace('/', "\\")
    } else if lower.starts_with("ms-appdata:///") {
        let pfn = aumid.split('!').next().filter(|p| p.contains('_'))?;
        let rest = percent_decode(&src[14..]);
        let (kind, file) = rest.split_once('/')?;
        let folder = match kind.to_ascii_lowercase().as_str() {
            "local" => "LocalState",
            "roaming" => "RoamingState",
            "temp" => "TempState",
            _ => return None,
        };
        let base = std::env::var("LOCALAPPDATA").ok()?;
        format!("{base}\\Packages\\{pfn}\\{folder}\\{}", file.replace('/', "\\"))
    } else if src.len() > 2 && src.as_bytes()[1] == b':' && (src.as_bytes()[2] == b'\\' || src.as_bytes()[2] == b'/') {
        src.to_string()
    } else {
        return None;
    };
    let path = std::path::PathBuf::from(p);
    if !is_safe_local(&path) {
        return None;
    }
    let meta = std::fs::metadata(&path).ok()?;
    (meta.is_file() && meta.len() <= MAX_BYTES as u64).then_some(path)
}

/// Only a plain file on a drive letter ("C:\..."). Rejects network shares
/// ("\\server\share", which would make Windows sign in to that server and
/// hand it your login hash), device paths ("\\?\", "\\.\") and "..".
fn is_safe_local(path: &std::path::Path) -> bool {
    use std::path::{Component, Prefix};
    let mut comps = path.components();
    let disk = matches!(comps.next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)));
    let root = matches!(comps.next(), Some(Component::RootDir));
    disk && root && comps.all(|c| matches!(c, Component::Normal(_)))
}

/// Decodes any image Windows can read (PNG, JPEG, WebP, GIF, BMP…) into a
/// square, centre-cropped SIZE x SIZE picture.
pub(crate) fn decode(stream: &IRandomAccessStream) -> windows::core::Result<Icon> {
    let dec = BitmapDecoder::CreateAsync(stream)?.join()?;
    let (w, h) = (dec.OrientedPixelWidth()?, dec.OrientedPixelHeight()?);
    if w == 0 || h == 0 || w > 8000 || h > 8000 {
        return Err(windows::core::Error::empty());
    }
    // scale so the short side is SIZE, then crop the middle square
    let k = SIZE as f32 / w.min(h) as f32;
    let (sw, sh) = (((w as f32 * k).round() as u32).max(SIZE), ((h as f32 * k).round() as u32).max(SIZE));
    let t = BitmapTransform::new()?;
    t.SetScaledWidth(sw)?;
    t.SetScaledHeight(sh)?;
    t.SetInterpolationMode(BitmapInterpolationMode::Fant)?;
    let bmp = dec.GetSoftwareBitmapTransformedAsync(BitmapPixelFormat::Bgra8, BitmapAlphaMode::Premultiplied, &t, ExifOrientationMode::RespectExifOrientation, ColorManagementMode::DoNotColorManage)?.join()?;
    let (bw, bh) = (bmp.PixelWidth()? as u32, bmp.PixelHeight()? as u32);
    let buf = Buffer::Create(bw * bh * 4)?;
    bmp.CopyToBuffer(&buf)?;
    let mut all = vec![0u8; (bw * bh * 4) as usize];
    DataReader::FromBuffer(&buf)?.ReadBytes(&mut all)?;
    let side = bw.min(bh);
    let (x0, y0) = ((bw - side) / 2, (bh - side) / 2);
    let mut px = Vec::with_capacity((side * side * 4) as usize);
    for y in y0..y0 + side {
        let i = ((y * bw + x0) * 4) as usize;
        px.extend_from_slice(&all[i..i + (side * 4) as usize]);
    }
    Ok(Icon::new(side, side, px))
}

fn load_file(path: &std::path::Path) -> windows::core::Result<Icon> {
    // StorageFile only takes backslashes
    let p = path.to_string_lossy().replace('/', "\\");
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(p))?.join()?;
    let stream = file.OpenAsync(FileAccessMode::Read)?.join()?;
    decode(&stream)
}

/// Downloads an https picture (only called when the user turned it on).
fn load_url(url: &str) -> windows::core::Result<Icon> {
    let uri = Uri::CreateUri(&HSTRING::from(url))?;
    if !uri.SchemeName()?.to_string_lossy().eq_ignore_ascii_case("https") {
        return Err(windows::core::Error::empty());
    }
    let client = windows::Web::Http::HttpClient::new()?;
    let op = client.GetAsync(&uri)?;
    let start = Instant::now();
    while op.Status()? == AsyncStatus::Started {
        if start.elapsed() > TIMEOUT {
            let _ = op.Cancel();
            return Err(windows::core::Error::empty());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let resp = op.GetResults()?;
    if !resp.IsSuccessStatusCode()? {
        return Err(windows::core::Error::empty());
    }
    let input = resp.Content()?.ReadAsInputStreamAsync()?.join()?;
    let buf = Buffer::Create(MAX_BYTES + 1)?;
    let got = input.ReadAsync(&buf, MAX_BYTES + 1, InputStreamOptions::ReadAhead)?.join()?;
    if got.Length()? > MAX_BYTES {
        return Err(windows::core::Error::empty());
    }
    let mem = InMemoryRandomAccessStream::new()?;
    mem.WriteAsync(&got)?.join()?;
    mem.Seek(0)?;
    decode(&mem.cast()?)
}

use windows::core::Interface;

fn cache() -> &'static Mutex<HashMap<String, Option<Arc<Icon>>>> {
    static C: OnceLock<Mutex<HashMap<String, Option<Arc<Icon>>>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

fn remember(src: &str, icon: Option<Arc<Icon>>) {
    if let Ok(mut c) = cache().lock() {
        if c.len() > 300 {
            c.clear();
        }
        c.insert(src.to_string(), icon);
    }
}

/// What to do for a new notification's picture.
pub enum Found {
    None,
    Ready(Arc<Icon>),
    /// a web picture: call `download` on a background thread
    Remote(String),
}

/// Looks up the sender picture for a notification. Local pictures are
/// loaded right away; web pictures are returned for downloading.
pub fn find(id: u32, aumid: &str, title: &str) -> Found {
    if !LOCAL.load(Ordering::Relaxed) || aumid.is_empty() {
        return Found::None;
    }
    let Some(xml) = payload(id, aumid, title) else { return Found::None };
    let Some(Source { src }) = sender_image(&xml) else { return Found::None };
    if let Ok(c) = cache().lock() {
        if let Some(hit) = c.get(&src) {
            return hit.clone().map(Found::Ready).unwrap_or(Found::None);
        }
    }
    let lower = src.to_ascii_lowercase();
    // WhatsApp's stand-in for contacts without a photo: the app icon looks better
    if lower.starts_with("https://static.whatsapp.net/") {
        return Found::None;
    }
    if lower.starts_with("https://") {
        return if ONLINE.load(Ordering::Relaxed) { Found::Remote(src) } else { Found::None };
    }
    let icon = local_path(&src, aumid).and_then(|p| load_file(&p).ok()).map(Arc::new);
    remember(&src, icon.clone());
    icon.map(Found::Ready).unwrap_or(Found::None)
}

/// Downloads a web picture (blocking; run off the UI thread).
pub fn download(url: &str) -> Option<Arc<Icon>> {
    if !ONLINE.load(Ordering::Relaxed) {
        return None;
    }
    // the same picture may have been queued more than once
    if let Ok(c) = cache().lock() {
        if let Some(hit) = c.get(url) {
            return hit.clone();
        }
    }
    let icon = match load_url(url) {
        Ok(i) => Some(Arc::new(i)),
        Err(_) => {
            crate::log("photo: couldn't download a sender photo");
            None
        }
    };
    remember(url, icon.clone());
    icon
}

/// Loads a picture file for the --shots screenshots (logos trimmed like real
/// app logos).
pub fn load_for_shots(path: &str, logo: bool) -> Option<Arc<Icon>> {
    let p = std::path::Path::new(path);
    if !p.exists() {
        return None;
    }
    let i = load_file(p).ok()?;
    Some(Arc::new(if logo { Icon::trimmed(i.w, i.h, i.px) } else { i }))
}

#[cfg(test)]
mod tests {
    use super::{is_safe_local, percent_decode};
    use std::path::Path;

    #[test]
    fn percent_decode_never_panics() {
        assert_eq!(percent_decode("/C:/a%20b.png"), "/C:/a b.png");
        // "%" followed by a multi-byte character used to crash Hush
        assert_eq!(percent_decode("/C:/x%€1.png"), "/C:/x%€1.png");
        assert_eq!(percent_decode("%é%"), "%é%");
        assert_eq!(percent_decode("%4"), "%4");
        assert_eq!(percent_decode("%zz"), "%zz");
    }

    #[test]
    fn only_local_drive_paths() {
        assert!(is_safe_local(Path::new(r"C:\Users\me\AppData\Local\pic.png")));
        assert!(is_safe_local(Path::new("C:/Users/me/pic.png")));
        // network shares would make Windows sign in to someone else's server
        assert!(!is_safe_local(Path::new(r"\\evil.example\share\a.png")));
        assert!(!is_safe_local(Path::new(r"\\?\UNC\evil.example\share\a.png")));
        assert!(!is_safe_local(Path::new(r"\\?\C:\a.png")));
        assert!(!is_safe_local(Path::new(r"\\.\C:\a.png")));
        assert!(!is_safe_local(Path::new(r"\a.png")));
        assert!(!is_safe_local(Path::new(r"C:a.png")));
        assert!(!is_safe_local(Path::new(r"C:\Users\..\Windows\a.png")));
    }
}
