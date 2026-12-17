//! Windows' own theme: light or dark apps, and the accent colour. The "Auto"
//! skin is built from these and follows them live.

use windows::core::w;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};

fn dword(key: windows::core::PCWSTR, name: windows::core::PCWSTR) -> Option<u32> {
    unsafe {
        let mut v = 0u32;
        let mut sz = 4u32;
        RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as *mut _), Some(&mut sz))
            .is_ok()
            .then_some(v)
    }
}

/// True when Windows is set to light mode for apps (the default).
pub fn light_mode() -> bool {
    dword(w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"), w!("AppsUseLightTheme")) != Some(0)
}

/// Windows' accent colour as (r, g, b), if one is set.
pub fn accent() -> Option<(u8, u8, u8)> {
    // stored as 0xAABBGGRR
    let v = dword(w!("Software\\Microsoft\\Windows\\DWM"), w!("AccentColor"))
        .or_else(|| dword(w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent"), w!("AccentColorMenu")))?;
    Some(((v & 0xff) as u8, ((v >> 8) & 0xff) as u8, ((v >> 16) & 0xff) as u8))
}
