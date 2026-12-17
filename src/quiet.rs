//! Is Windows in "Do not disturb" (or Focus, presentation, full-screen game)?
//! Hush stays quiet whenever Windows itself would hold back its banners.

use windows::core::{s, w};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::UI::Shell::{
    SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_QUIET_TIME, QUNS_RUNNING_D3D_FULL_SCREEN,
};

/// Do not disturb / Focus Assist profile (0 = off). Read from Windows'
/// notification state store; this is what the Settings app itself uses.
fn focus_profile() -> u32 {
    // WNF_SHEL_QUIETHOURS_ACTIVE_PROFILE_CHANGED
    const STATE: u64 = 0x0D83_063E_A3BF_1C75;
    type Query = unsafe extern "system" fn(*const u64, *const core::ffi::c_void, *const core::ffi::c_void, *mut u32, *mut core::ffi::c_void, *mut u32) -> i32;
    unsafe {
        let Ok(ntdll) = GetModuleHandleW(w!("ntdll.dll")) else { return 0 };
        let Some(f) = GetProcAddress(ntdll, s!("NtQueryWnfStateData")) else { return 0 };
        let f: Query = std::mem::transmute(f);
        let mut stamp = 0u32;
        let mut value = 0u32;
        let mut size = 4u32;
        if f(&STATE, std::ptr::null(), std::ptr::null(), &mut stamp, &mut value as *mut u32 as *mut _, &mut size) >= 0 && size >= 4 {
            value
        } else {
            0
        }
    }
}

/// "Notifications" switched off entirely, or Do not disturb on (Windows 11
/// keeps these in the notification settings key).
fn toasts_disabled() -> bool {
    let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Notifications\\Settings");
    let read = |name| unsafe {
        let mut v = 0u32;
        let mut sz = 4u32;
        RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as *mut _), Some(&mut sz))
            .is_ok()
            .then_some(v)
    };
    read(w!("NOC_GLOBAL_SETTING_TOASTS_ENABLED")) == Some(0) || read(w!("NOC_GLOBAL_SETTING_DND")) == Some(1)
}

/// True when Windows is holding back notifications right now.
pub fn active() -> bool {
    use std::sync::Mutex;
    static LAST: Mutex<String> = Mutex::new(String::new());
    let toasts_off = toasts_disabled();
    let profile = focus_profile();
    let quns = unsafe { SHQueryUserNotificationState() }.map(|s| s.0).unwrap_or(-1);
    // Log only when something changes, to see what each signal reports.
    let state = format!("quiet: toasts_off={toasts_off} focus_profile={profile} quns={quns}");
    if let Ok(mut last) = LAST.lock() {
        if *last != state {
            crate::log(&state);
            *last = state;
        }
    }
    toasts_off
        || profile != 0
        || quns == QUNS_QUIET_TIME.0
        || quns == QUNS_PRESENTATION_MODE.0
        || quns == QUNS_RUNNING_D3D_FULL_SCREEN.0
        || quns == QUNS_BUSY.0
}
