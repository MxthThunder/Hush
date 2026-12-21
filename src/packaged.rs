//! Support for running as a Microsoft Store (MSIX) app.
//!
//! Store installs have a package identity. Registry startup entries don't work
//! there, so "Start with Windows" uses the package's StartupTask instead.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use windows::core::h;
use windows::ApplicationModel::{Package, StartupTask, StartupTaskState};

/// Must match `TaskId` in packaging/AppxManifest.xml.
const TASK_ID: &windows::core::HSTRING = h!("HushStartup");

static STARTUP_ON: AtomicBool = AtomicBool::new(false);

/// True when Hush was installed from the Store (or as any MSIX package).
pub fn is_packaged() -> bool {
    static P: OnceLock<bool> = OnceLock::new();
    *P.get_or_init(|| Package::Current().is_ok())
}

fn task() -> Option<StartupTask> {
    StartupTask::GetAsync(TASK_ID).ok()?.join().ok()
}

/// Reads the startup state once; call at launch. Runs in the background so
/// the UI thread never waits on it.
pub fn refresh_startup() {
    std::thread::spawn(|| {
        let _com = crate::ComGuard::mta();
        let on = task()
            .and_then(|t| t.State().ok())
            .is_some_and(|s| s == StartupTaskState::Enabled || s == StartupTaskState::EnabledByPolicy);
        STARTUP_ON.store(on, Ordering::Relaxed);
    });
}

pub fn startup_enabled() -> bool {
    STARTUP_ON.load(Ordering::Relaxed)
}

/// Turns the startup task on or off without blocking the UI thread.
pub fn set_startup(on: bool) {
    STARTUP_ON.store(on, Ordering::Relaxed);
    std::thread::spawn(move || {
        let _com = crate::ComGuard::mta();
        let Some(t) = task() else { return };
        if on {
            let state = t.RequestEnableAsync().ok().and_then(|op| op.join().ok());
            let enabled = matches!(state, Some(StartupTaskState::Enabled) | Some(StartupTaskState::EnabledByPolicy));
            STARTUP_ON.store(enabled, Ordering::Relaxed);
        } else {
            let _ = t.Disable();
        }
    });
}
