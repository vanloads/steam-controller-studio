//! Opening the connected controller from the short-lived playback threads (haptic audio,
//! `Sound:` / `Jingle:` presses), next to the reader's own handle.
//!
//! Owns one process-wide `HidApi`. `HidApi::new()` enumerates every HID device, too slow to do
//! on each press; opening by path never consults that list, so one lazily created instance is
//! enough. (Not `new_without_enumerate`: it turns discovery off process-wide.)

use crate::reader::ActiveController;
use hidapi::{HidApi, HidDevice};
use std::ffi::{CStr, CString};
use std::sync::{Mutex, OnceLock};
use tauri::{AppHandle, Manager};
use triton_hid::device::Transport;

static API: OnceLock<Mutex<HidApi>> = OnceLock::new();

/// HID path and transport of the connected controller, or the message the UI shows without one.
pub fn active(app: &AppHandle) -> Result<(CString, Transport), String> {
    app.state::<ActiveController>().get().ok_or_else(|| "Controller not connected. Turn it on first.".into())
}

/// A new handle to the controller at `path` (hidapi opens shared on Windows). The `HidApi` is
/// created on first use; a failed creation is not cached, so the next call tries again.
pub fn open(path: &CStr) -> anyhow::Result<HidDevice> {
    if API.get().is_none() {
        let api = HidApi::new()?;
        let _ = API.set(Mutex::new(api)); // a racing thread's instance is simply dropped
    }
    let api = API.get().expect("just set").lock().unwrap_or_else(|p| p.into_inner());
    Ok(api.open_path(path)?)
}
