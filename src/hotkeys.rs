//! Global keyboard shortcuts: dismiss all cards, reply to the newest one,
//! and pause / resume Hush. Keys are set in hush.toml under [shortcuts].

use std::sync::Mutex;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
};

use crate::config::Shortcuts;

pub const DISMISS_ALL: i32 = 1;
pub const REPLY_LATEST: i32 = 2;
pub const QUIET: i32 = 3;
pub const HISTORY: i32 = 4;
pub const ISLAND: i32 = 5;

/// "Ctrl+Shift+Alt+X" -> (modifiers, virtual key). Needs at least one modifier.
pub fn parse(spec: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let mut mods = HOT_KEY_MODIFIERS(0);
    let mut key = None;
    for part in spec.split('+').map(|p| p.trim().to_ascii_lowercase()) {
        match part.as_str() {
            "ctrl" | "control" => mods |= MOD_CONTROL,
            "alt" => mods |= MOD_ALT,
            "shift" => mods |= MOD_SHIFT,
            "win" | "windows" => mods |= MOD_WIN,
            "" => return None,
            k => {
                if key.is_some() {
                    return None;
                }
                key = Some(vk(k)?);
            }
        }
    }
    (mods.0 != 0).then_some(())?;
    Some((mods | MOD_NOREPEAT, key?))
}

fn vk(k: &str) -> Option<u32> {
    let b = k.as_bytes();
    if b.len() == 1 && (b[0].is_ascii_alphanumeric()) {
        return Some(b[0].to_ascii_uppercase() as u32);
    }
    if let Some(n) = k.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
        if (1..=24).contains(&n) {
            return Some(0x70 + n - 1);
        }
    }
    Some(match k {
        "space" => 0x20,
        "enter" | "return" => 0x0d,
        "esc" | "escape" => 0x1b,
        "backspace" => 0x08,
        "tab" => 0x09,
        "up" => 0x26,
        "down" => 0x28,
        "left" => 0x25,
        "right" => 0x27,
        "home" => 0x24,
        "end" => 0x23,
        "insert" | "ins" => 0x2d,
        "delete" | "del" => 0x2e,
        "," | "comma" => 0xbc,
        "." | "period" => 0xbe,
        "/" | "slash" => 0xbf,
        ";" => 0xba,
        "`" => 0xc0,
        "-" | "minus" => 0xbd,
        "=" | "equals" => 0xbb,
        _ => return None,
    })
}

static LAST: Mutex<String> = Mutex::new(String::new());

/// (Re-)registers the shortcuts on `main` if they changed. Returns the ones
/// that couldn't be used (bad text, or another app already owns the keys).
pub fn apply(main: HWND, s: &Shortcuts) -> Vec<String> {
    let sig = format!("{}|{}|{}|{}|{}|{}", s.enabled, s.dismiss_all, s.reply_latest, s.quiet, s.history, s.island);
    let Ok(mut last) = LAST.lock() else { return vec![] };
    if *last == sig {
        return vec![];
    }
    *last = sig;
    let mut failed = vec![];
    unsafe {
        for id in [DISMISS_ALL, REPLY_LATEST, QUIET, HISTORY, ISLAND] {
            let _ = UnregisterHotKey(Some(main), id);
        }
        if !s.enabled {
            return failed;
        }
        for (id, spec) in [(DISMISS_ALL, &s.dismiss_all), (REPLY_LATEST, &s.reply_latest), (QUIET, &s.quiet), (HISTORY, &s.history), (ISLAND, &s.island)] {
            if spec.trim().is_empty() {
                continue;
            }
            match parse(spec) {
                Some((m, k)) if RegisterHotKey(Some(main), id, m, k).is_ok() => {}
                _ => failed.push(spec.clone()),
            }
        }
    }
    if !failed.is_empty() {
        crate::log(&format!("shortcuts not available: {failed:?}"));
    }
    failed
}

#[cfg(test)]
mod tests {
    use super::parse;
    use windows::Win32::UI::Input::KeyboardAndMouse::{MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN};

    #[test]
    fn parses_shortcuts() {
        assert_eq!(parse("Ctrl+Shift+Alt+X"), Some((MOD_CONTROL | MOD_SHIFT | MOD_ALT | MOD_NOREPEAT, 'X' as u32)));
        assert_eq!(parse("win + shift + f9"), Some((MOD_WIN | MOD_SHIFT | MOD_NOREPEAT, 0x78)));
        assert_eq!(parse("X"), None); // needs a modifier
        assert_eq!(parse("Ctrl+"), None);
        assert_eq!(parse("Ctrl+A+B"), None);
        assert_eq!(parse("Ctrl+Nope"), None);
    }
}
