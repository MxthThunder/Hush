//! What's playing: Spotify, Apple Music, Media Player (and, if allowed,
//! anything else that tells Windows about its music, like a browser tab).
//!
//! Windows' own media controls API (the one behind the volume flyout's
//! "now playing" box) is read on a background thread about once a second.
//! Nothing is hooked into the apps themselves: Hush only reads what Windows
//! already shows, and sends the same play / pause / skip a keyboard's media
//! keys would.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::IRandomAccessStream;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::Interface;

use crate::listener::Icon;

/// Posted to Hush's main window whenever what's playing changes.
pub const WM_MEDIA: u32 = WM_APP + 47;

/// Which apps the island follows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    Spotify,
    AppleMusic,
    MediaPlayer,
    Other,
}

impl Source {
    /// From the app id Windows gives the session.
    pub fn of(app_id: &str) -> Self {
        let a = app_id.to_lowercase();
        if a.contains("spotify") {
            Source::Spotify
        } else if a.contains("applemusic") || a.contains("apple music") {
            Source::AppleMusic
        } else if a.contains("zunemusic") || a.contains("mediaplayer") || a.contains("wmplayer") {
            Source::MediaPlayer
        } else {
            Source::Other
        }
    }

    pub fn name(self, app_id: &str) -> String {
        match self {
            Source::Spotify => "Spotify".into(),
            Source::AppleMusic => "Apple Music".into(),
            Source::MediaPlayer => "Media Player".into(),
            Source::Other => friendly(app_id),
        }
    }
}

/// A readable app name from the id Windows gives a media session:
/// "msedge.exe" -> "Edge", packaged ids lose their suffix, installed web apps
/// (Chrome / Edge "_crx_" ids) and Firefox's code-like id get proper names.
fn friendly(app_id: &str) -> String {
    let lower = app_id.to_lowercase();
    // web apps installed from Chrome or Edge: "Chrome._crx_<extension id>"
    if let Some(i) = lower.find("_crx_") {
        let crx = &lower[i + 5..];
        let known = [
            ("cinhimbnkkaeohfgghhklpknlkffjgod", "YouTube Music"),
            ("agimnkijcaahngcdmfeangaknmldooml", "YouTube"),
            ("pjibgclleladliembfgfagdaldikeohf", "Spotify"),
            ("mpnpojknpmmopombnjdcgaaiekajbnjb", "SoundCloud"),
        ];
        if let Some((_, name)) = known.iter().find(|(id, _)| crx.starts_with(id)) {
            return (*name).into();
        }
        return if lower.starts_with("msedge") { "Edge".into() } else { "Chrome".into() };
    }
    let base = app_id.rsplit(['\\', '/']).next().unwrap_or(app_id);
    let base = base.split('!').next().unwrap_or(base);
    let base = base.split('_').next().unwrap_or(base);
    let base = base.trim_end_matches(".exe").trim_end_matches(".EXE");
    let last = base.rsplit('.').next().unwrap_or(base);
    // Firefox calls itself by a 16-character hex code
    if last.len() == 16 && last.chars().all(|c| c.is_ascii_hexdigit()) {
        return "Firefox".into();
    }
    let l = base.to_lowercase();
    let known = [
        ("msedge", "Edge"),
        ("chrome", "Chrome"),
        ("firefox", "Firefox"),
        ("opera", "Opera"),
        ("brave", "Brave"),
        ("vivaldi", "Vivaldi"),
        ("arc", "Arc"),
        ("vlc", "VLC"),
        ("tidal", "TIDAL"),
        ("deezer", "Deezer"),
        ("amazonmusic", "Amazon Music"),
        ("amazon music", "Amazon Music"),
        ("youtube-music", "YouTube Music"),
        ("youtubemusic", "YouTube Music"),
        ("musicbee", "MusicBee"),
        ("foobar2000", "foobar2000"),
        ("aimp", "AIMP"),
        ("winamp", "Winamp"),
        ("plex", "Plex"),
        ("audible", "Audible"),
        ("pocketcasts", "Pocket Casts"),
    ];
    if let Some((_, name)) = known.iter().find(|(k, _)| l == *k || last.eq_ignore_ascii_case(k) || l.contains(k) && k.len() > 4) {
        return (*name).into();
    }
    match last {
        "" => "Music".into(),
        _ => {
            let mut c = last.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        }
    }
}

#[derive(Clone)]
pub struct NowPlaying {
    pub app_id: String,
    pub source: Source,
    pub app: String,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    /// seconds into the track when `at` was taken
    pub position: f32,
    /// track length in seconds (0 = unknown, e.g. a live stream)
    pub duration: f32,
    pub at: Instant,
    pub art: Option<Arc<Icon>>,
    /// shuffle on/off, or None when the app doesn't offer it
    pub shuffle: Option<bool>,
    /// repeat: 0 off, 1 this song, 2 the list; None when not offered
    pub repeat: Option<u8>,
}

impl NowPlaying {
    /// The same track (to tell a new song from a pause or a seek).
    pub fn key(&self) -> String {
        format!("{}\u{1}{}\u{1}{}", self.app_id, self.title, self.artist)
    }

    /// Where the track is now, counting on from the last reading while it plays.
    pub fn position_now(&self) -> f32 {
        let p = if self.playing { self.position + self.at.elapsed().as_secs_f32() } else { self.position };
        if self.duration > 0.0 {
            p.clamp(0.0, self.duration)
        } else {
            p.max(0.0)
        }
    }
}

/// The latest reading, shared with the UI thread.
static CURRENT: Mutex<Option<NowPlaying>> = Mutex::new(None);
/// Which sources the user wants followed (set from the config).
static ALLOWED: Mutex<[bool; 4]> = Mutex::new([true, true, true, false]);
static RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn current() -> Option<NowPlaying> {
    CURRENT.lock().ok().and_then(|c| c.clone())
}

pub fn set_allowed(spotify: bool, apple: bool, player: bool, other: bool) {
    if let Ok(mut a) = ALLOWED.lock() {
        *a = [spotify, apple, player, other];
    }
}

fn allowed(s: Source) -> bool {
    let a = ALLOWED.lock().map(|a| *a).unwrap_or([true, true, true, false]);
    match s {
        Source::Spotify => a[0],
        Source::AppleMusic => a[1],
        Source::MediaPlayer => a[2],
        Source::Other => a[3],
    }
}

/// bumped by every start(), so an old thread still asleep after stop() quits
static GENERATION: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Starts watching (once; again after stop()).
pub fn start(main: isize) {
    use std::sync::atomic::Ordering;
    if RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    let mine = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        let _com = crate::ComGuard::mta();
        let mut manager: Option<Manager> = None;
        let mut last_key = String::new();
        let mut last_art: Option<Arc<Icon>> = None;
        let mut last_sent: Option<(String, bool, i32, i32)> = None;
        while RUNNING.load(Ordering::SeqCst) && GENERATION.load(Ordering::SeqCst) == mine {
            if manager.is_none() {
                manager = Manager::RequestAsync().and_then(|op| op.join()).ok();
            }
            let reading = manager.as_ref().and_then(|m| read(m, &last_key, &last_art));
            match &reading {
                Some(np) => {
                    if np.key() != last_key {
                        last_key = np.key();
                    }
                    last_art = np.art.clone();
                }
                None => {
                    last_key.clear();
                    last_art = None;
                }
            }
            // tell the UI only when something it shows changed
            let sig = reading.as_ref().map(|n| (n.key(), n.playing, n.position as i32 / 2, n.duration as i32 * 10 + n.shuffle.map(|v| v as i32 + 1).unwrap_or(0) * 3 + n.repeat.map(|v| v as i32 + 1).unwrap_or(0)));
            let changed = sig != last_sent;
            if let Ok(mut c) = CURRENT.lock() {
                *c = reading;
            }
            if changed {
                last_sent = sig;
                unsafe {
                    let _ = PostMessageW(Some(HWND(main as *mut _)), WM_MEDIA, WPARAM(0), LPARAM(0));
                }
            }
            std::thread::sleep(Duration::from_millis(900));
        }
    });
}

pub fn stop() {
    RUNNING.store(false, std::sync::atomic::Ordering::SeqCst);
    if let Ok(mut c) = CURRENT.lock() {
        *c = None;
    }
}

/// The session to show: Windows' current one if it's an app we follow,
/// otherwise the first followed one that's playing.
fn pick(m: &Manager) -> Option<Session> {
    let ok = |s: &Session| s.SourceAppUserModelId().map(|id| allowed(Source::of(&id.to_string_lossy()))).unwrap_or(false);
    if let Ok(s) = m.GetCurrentSession() {
        if ok(&s) {
            return Some(s);
        }
    }
    let all = m.GetSessions().ok()?;
    let n = all.Size().unwrap_or(0);
    let list: Vec<Session> = (0..n).filter_map(|i| all.GetAt(i).ok()).filter(|s| ok(s)).collect();
    let playing = |s: &Session| s.GetPlaybackInfo().and_then(|p| p.PlaybackStatus()).map(|st| st == Status::Playing).unwrap_or(false);
    list.iter().find(|s| playing(s)).cloned().or_else(|| list.into_iter().next())
}

fn read(m: &Manager, last_key: &str, last_art: &Option<Arc<Icon>>) -> Option<NowPlaying> {
    let s = pick(m)?;
    let app_id = s.SourceAppUserModelId().ok()?.to_string_lossy();
    let props = s.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let title = clean(&props.Title().map(|t| t.to_string_lossy()).unwrap_or_default());
    if title.is_empty() {
        return None;
    }
    let artist = clean(&props.Artist().map(|t| t.to_string_lossy()).unwrap_or_default());
    let info = s.GetPlaybackInfo().ok();
    let status = info.as_ref().and_then(|p| p.PlaybackStatus().ok());
    let playing = status == Some(Status::Playing);
    let controls = info.as_ref().and_then(|p| p.Controls().ok());
    let shuffle = controls
        .as_ref()
        .filter(|c| c.IsShuffleEnabled().unwrap_or(false))
        .map(|_| info.as_ref().and_then(|p| p.IsShuffleActive().ok()).and_then(|r| r.Value().ok()).unwrap_or(false));
    let repeat = controls
        .as_ref()
        .filter(|c| c.IsRepeatEnabled().unwrap_or(false))
        .map(|_| info.as_ref().and_then(|p| p.AutoRepeatMode().ok()).and_then(|r| r.Value().ok()).map(|m| m.0.clamp(0, 2) as u8).unwrap_or(0));
    let (position, duration) = match s.GetTimelineProperties() {
        Ok(t) => {
            let secs = |v: i64| v as f32 / 10_000_000.0;
            let start = t.StartTime().map(|v| secs(v.duration)).unwrap_or(0.0);
            let end = t.EndTime().map(|v| secs(v.duration)).unwrap_or(0.0);
            let mut pos = t.Position().map(|v| secs(v.duration)).unwrap_or(0.0) - start;
            // the position is as of LastUpdatedTime: count on from there while playing
            if playing {
                if let Ok(u) = t.LastUpdatedTime() {
                    let ago = (now_filetime() - u.universal_time) as f32 / 10_000_000.0;
                    if (0.0..600.0).contains(&ago) {
                        pos += ago;
                    }
                }
            }
            (pos.max(0.0), (end - start).max(0.0))
        }
        Err(_) => (0.0, 0.0),
    };
    let source = Source::of(&app_id);
    let key = format!("{app_id}\u{1}{title}\u{1}{artist}");
    // the cover only needs reading once per track
    let art = if key == last_key && last_art.is_some() {
        last_art.clone()
    } else {
        props.Thumbnail().ok().and_then(|r| r.OpenReadAsync().ok()).and_then(|op| op.join().ok()).and_then(|st| st.cast::<IRandomAccessStream>().ok()).and_then(|st| crate::photo::decode(&st).ok()).map(Arc::new)
    };
    Some(NowPlaying { app: source.name(&app_id), app_id, source, title, artist, playing, position, duration: if duration > 1.0 { duration } else { 0.0 }, at: Instant::now(), art, shuffle, repeat })
}

/// Titles come straight from the app: keep them to one tidy line.
fn clean(s: &str) -> String {
    let t: String = s.chars().filter(|c| !c.is_control() && !('\u{202A}'..='\u{202E}').contains(c) && !('\u{2066}'..='\u{2069}').contains(c)).collect();
    t.trim().chars().take(200).collect()
}

fn now_filetime() -> i64 {
    let ft = unsafe { windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime() };
    ((ft.dwHighDateTime as i64) << 32) | ft.dwLowDateTime as i64
}

#[derive(Clone, Copy)]
pub enum Cmd {
    PlayPause,
    Next,
    Previous,
    /// jump to this many seconds into the track
    Seek(f32),
    Shuffle(bool),
    /// 0 off, 1 this song, 2 the list
    Repeat(u8),
}

/// Sends play/pause/skip to the session being shown (off the UI thread:
/// these calls can take a moment).
pub fn command(cmd: Cmd) {
    std::thread::spawn(move || {
        let _com = crate::ComGuard::mta();
        let Ok(m) = Manager::RequestAsync().and_then(|op| op.join()) else { return };
        let Some(s) = pick(&m) else { return };
        let r = match cmd {
            Cmd::PlayPause => s.TryTogglePlayPauseAsync(),
            Cmd::Next => s.TrySkipNextAsync(),
            Cmd::Previous => s.TrySkipPreviousAsync(),
            Cmd::Shuffle(on) => s.TryChangeShuffleActiveAsync(on),
            Cmd::Repeat(m) => s.TryChangeAutoRepeatModeAsync(windows::Media::MediaPlaybackAutoRepeatMode(m as i32)),
            Cmd::Seek(secs) => {
                // positions count from the timeline's start
                let start = s.GetTimelineProperties().and_then(|t| t.StartTime()).map(|v| v.duration).unwrap_or(0);
                s.TryChangePlaybackPositionAsync(start + (secs.max(0.0) * 10_000_000.0) as i64)
            }
        };
        if let Ok(op) = r {
            let _ = op.join();
        }
        // read again straight away so the island doesn't lag behind the click
        if let Ok(mut c) = CURRENT.lock() {
            if let Some(np) = c.as_mut() {
                match cmd {
                    Cmd::PlayPause => {
                        np.position = np.position_now();
                        np.at = Instant::now();
                        np.playing = !np.playing;
                    }
                    Cmd::Seek(secs) => {
                        np.position = secs;
                        np.at = Instant::now();
                    }
                    Cmd::Shuffle(on) => np.shuffle = Some(on),
                    Cmd::Repeat(m) => np.repeat = Some(m),
                    _ => {}
                }
            }
        }
        let main = crate::MAIN_HWND.load(std::sync::atomic::Ordering::Relaxed);
        unsafe {
            let _ = PostMessageW(Some(HWND(main as *mut _)), WM_MEDIA, WPARAM(0), LPARAM(0));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources_and_names() {
        assert_eq!(Source::of("Spotify.exe"), Source::Spotify);
        assert_eq!(Source::of("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"), Source::Spotify);
        assert_eq!(Source::of("AppleInc.AppleMusicWin_nzyj5cx40ttym!App"), Source::AppleMusic);
        assert_eq!(Source::of("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"), Source::MediaPlayer);
        assert_eq!(Source::of("msedge.exe"), Source::Other);
        assert_eq!(Source::Other.name("msedge.exe"), "Edge");
        assert_eq!(Source::Other.name("C:\\Apps\\vlc.exe"), "VLC");
        assert_eq!(Source::Other.name("Chrome._crx_cinhimbnkkaeohfgghhklpknlkffjgod"), "YouTube Music");
        assert_eq!(Source::Other.name("MSEdge._crx_abcdefghijklmnopabcdefghijklmnop"), "Edge");
        assert_eq!(Source::Other.name("Chrome"), "Chrome");
        assert_eq!(Source::Other.name("308046B0AF4A39CB"), "Firefox");
        assert_eq!(Source::Other.name("TIDALMusicAS.TIDALMusic_mtncbz0rsvjnc!TIDAL"), "TIDAL");
        assert_eq!(Source::Other.name("5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App"), "WhatsAppDesktop");
        assert_eq!(Source::Other.name("com.github.th-ch.youtube-music"), "YouTube Music");
        assert_eq!(Source::Other.name("C:\\Program Files\\MusicBee\\MusicBee.exe"), "MusicBee");
        assert_eq!(Source::Other.name("brave.exe"), "Brave");
        assert_eq!(clean("  Song\u{202E}name\n "), "Songname");
    }
}
