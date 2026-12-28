//! What goes at the top of a copied log: Hush's version and build, where it
//! came from, and the Windows version. Never anything from a notification.

use windows::core::{w, PCWSTR};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ};
use windows::Win32::System::SystemInformation::{IMAGE_FILE_MACHINE, IMAGE_FILE_MACHINE_ARM64};
use windows::Win32::System::Threading::{GetCurrentProcess, IsWow64Process2};

const NT: PCWSTR = w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion");

fn reg_str(name: PCWSTR) -> Option<String> {
    let mut buf = [0u16; 128];
    let mut len = (buf.len() * 2) as u32;
    let r = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, NT, name, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut len)) };
    if r.is_err() {
        return None;
    }
    let n = (len as usize / 2).saturating_sub(1).min(buf.len());
    Some(String::from_utf16_lossy(&buf[..n]).trim().to_string())
}

fn reg_dword(name: PCWSTR) -> Option<u32> {
    let mut v = 0u32;
    let mut len = 4u32;
    let r = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, NT, name, RRF_RT_REG_DWORD, None, Some((&mut v as *mut u32).cast()), Some(&mut len)) };
    r.is_ok().then_some(v)
}

/// "Windows 11 24H2 (26100.2605)"
pub fn windows_version() -> String {
    let build: u32 = reg_str(w!("CurrentBuildNumber")).and_then(|b| b.parse().ok()).unwrap_or(0);
    let ubr = reg_dword(w!("UBR")).unwrap_or(0);
    let display = reg_str(w!("DisplayVersion")).unwrap_or_default();
    // The registry still says "Windows 10" on Windows 11, so go by the build.
    let name = if build >= 22000 { "Windows 11" } else { "Windows 10" };
    windows_name(name, &display, build, ubr)
}

fn windows_name(name: &str, display: &str, build: u32, ubr: u32) -> String {
    let mut s = name.to_string();
    if !display.is_empty() {
        s.push(' ');
        s.push_str(display);
    }
    if build > 0 {
        s.push_str(&format!(" ({build}.{ubr})"));
    }
    s
}

/// "x64", "ARM64", or "x64 on an ARM64 PC" when running emulated.
pub fn arch() -> String {
    let own = if cfg!(target_arch = "aarch64") { "ARM64" } else { "x64" };
    let mut process = IMAGE_FILE_MACHINE(0);
    let mut native = IMAGE_FILE_MACHINE(0);
    let arm_pc = unsafe { IsWow64Process2(GetCurrentProcess(), &mut process, Some(&mut native)) }.is_ok() && native == IMAGE_FILE_MACHINE_ARM64;
    if arm_pc && own == "x64" {
        "x64 on an ARM64 PC".into()
    } else {
        own.into()
    }
}

pub fn source() -> &'static str {
    if crate::packaged::is_packaged() {
        "Microsoft Store"
    } else {
        "hush.exe"
    }
}

/// One line for the start of each run in hush.log.
pub fn start_line() -> String {
    format!("start: Hush {} ({}, {}) on {}", crate::VERSION, arch(), source(), windows_version())
}

/// The log as it's copied for a bug report: a short header, then the newest
/// lines of hush.log (and the older file if the new one is short).
pub fn log_for_report() -> String {
    let dir = crate::config::data_dir();
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap_or_default();
    let mut text = read("hush.log.old");
    text.push_str(&read("hush.log"));
    let tail = last_lines(&text, 200);
    let mut out = format!("Hush {} ({}, {})\n{}\n\n", crate::VERSION, arch(), source(), windows_version());
    if tail.is_empty() {
        out.push_str("(the log is empty)\n");
    } else {
        out.push_str(&tail);
    }
    out
}

fn last_lines(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let from = lines.len().saturating_sub(n);
    let mut s = lines[from..].join("\n");
    if !s.is_empty() {
        s.push('\n');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::{last_lines, windows_name};

    #[test]
    fn windows_names() {
        assert_eq!(windows_name("Windows 11", "24H2", 26100, 2605), "Windows 11 24H2 (26100.2605)");
        assert_eq!(windows_name("Windows 10", "", 17763, 0), "Windows 10 (17763.0)");
        assert_eq!(windows_name("Windows 11", "", 0, 0), "Windows 11");
    }

    #[test]
    fn keeps_the_newest_lines() {
        assert_eq!(last_lines("a\nb\n\nc\nd\n", 2), "c\nd\n");
        assert_eq!(last_lines("a\n", 5), "a\n");
        assert_eq!(last_lines("", 5), "");
    }
}
