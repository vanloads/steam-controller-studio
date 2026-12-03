//! One controller per game: while the virtual controller is on, SDL games (and Steam) started
//! from then on are told to ignore the real Steam Controller, so they see only the virtual one.
//!
//! User-wide environment variables, set while the output is on and removed when it is off or
//! Studio quits:
//! - Windows: `HKCU\Environment`, then `WM_SETTINGCHANGE "Environment"` so Explorer (and what it
//!   starts next) picks them up. Programs already running keep what they had.
//! - Linux: nothing is set. `environment.d` is read only at login, so it can't follow the pad being
//!   turned on and off; the README gives the launch options instead. A file written by an older
//!   Studio is removed.
//!
//! A value the user already had for these variables is kept: ours are appended, and only ours
//! are removed again.

use std::sync::Mutex;

/// The real controller's USB IDs (wired, receiver / puck, Bluetooth variants).
pub const IGNORED: [&str; 4] = ["0x28DE/0x1302", "0x28DE/0x1303", "0x28DE/0x1304", "0x28DE/0x1305"];
#[cfg_attr(not(windows), allow(dead_code))]
pub const VARS: [&str; 2] = ["SDL_GAMECONTROLLER_IGNORE_DEVICES", "SDL_HIDAPI_IGNORE_DEVICES"];

/// What was last written (None: nothing yet this run, so the first call always writes; that
/// also clears what a crashed run left behind).
static APPLIED: Mutex<Option<bool>> = Mutex::new(None);

/// Applies `on` in the background if it changed (the broadcast can take a moment).
pub fn set(on: bool) {
    {
        let mut a = APPLIED.lock().unwrap_or_else(|e| e.into_inner());
        if *a == Some(on) {
            return;
        }
        *a = Some(on);
    }
    std::thread::spawn(move || write(on));
}

/// Applies `on` now (exit).
pub fn set_now(on: bool) {
    *APPLIED.lock().unwrap_or_else(|e| e.into_inner()) = Some(on);
    write(on);
}

/// Serializes writers (a quick on / off can overlap).
static WRITING: Mutex<()> = Mutex::new(());

fn write(on: bool) {
    let _g = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    // A newer request may have superseded this one while it waited.
    if *APPLIED.lock().unwrap_or_else(|e| e.into_inner()) != Some(on) {
        return;
    }
    if let Err(e) = os::write(on) {
        eprintln!("pad: couldn't {} the SDL ignore hints: {e}", if on { "set" } else { "clear" });
    }
}

/// `existing` plus our IDs (those not already listed).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn with_ours(existing: Option<&str>) -> String {
    let mut items: Vec<String> = split(existing);
    for id in IGNORED {
        if !items.iter().any(|i| i.eq_ignore_ascii_case(id)) {
            items.push(id.to_string());
        }
    }
    items.join(",")
}

/// `existing` without our IDs; None when nothing is left (delete the variable).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn without_ours(existing: Option<&str>) -> Option<String> {
    let items: Vec<String> = split(existing).into_iter().filter(|i| !IGNORED.iter().any(|id| i.eq_ignore_ascii_case(id))).collect();
    (!items.is_empty()).then(|| items.join(","))
}

#[cfg_attr(not(windows), allow(dead_code))] // Windows merges into the registry value; Linux writes its own file
fn split(v: Option<&str>) -> Vec<String> {
    v.unwrap_or("").split(',').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect()
}

#[cfg(windows)]
mod os {
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, LPARAM, WPARAM};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegDeleteValueW, RegOpenKeyExW,
        RegQueryValueExW, RegSetValueExW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE};
    use windows::core::{HSTRING, PCWSTR};

    struct Key(HKEY);
    impl Drop for Key {
        fn drop(&mut self) {
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }

    fn read(key: &Key, name: &HSTRING) -> Option<String> {
        let mut ty = REG_VALUE_TYPE(0);
        let mut len = 0u32;
        unsafe { RegQueryValueExW(key.0, name, None, Some(&mut ty), None, Some(&mut len)) }.ok().ok()?;
        let mut buf = vec![0u16; (len as usize).div_ceil(2)];
        unsafe { RegQueryValueExW(key.0, name, None, Some(&mut ty), Some(buf.as_mut_ptr().cast()), Some(&mut len)) }.ok().ok()?;
        let s = String::from_utf16_lossy(&buf);
        Some(s.trim_end_matches('\0').to_string())
    }

    pub fn write(on: bool) -> anyhow::Result<()> {
        let mut h = HKEY::default();
        unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from("Environment"), None, KEY_QUERY_VALUE | KEY_SET_VALUE, &mut h) }.ok()?;
        let key = Key(h);
        let mut changed = false;
        for var in super::VARS {
            let name = HSTRING::from(var);
            let old = read(&key, &name);
            let new = if on { Some(super::with_ours(old.as_deref())) } else { super::without_ours(old.as_deref()) };
            if new == old {
                continue;
            }
            changed = true;
            match new {
                Some(v) => {
                    let w: Vec<u16> = v.encode_utf16().chain(Some(0)).collect();
                    let bytes = unsafe { std::slice::from_raw_parts(w.as_ptr().cast::<u8>(), w.len() * 2) };
                    unsafe { RegSetValueExW(key.0, &name, None, REG_SZ, Some(bytes)) }.ok()?;
                }
                None => {
                    let r = unsafe { RegDeleteValueW(key.0, &name) };
                    if r != ERROR_FILE_NOT_FOUND {
                        r.ok()?;
                    }
                }
            }
        }
        if changed {
            let env = HSTRING::from("Environment");
            unsafe {
                SendMessageTimeoutW(
                    HWND_BROADCAST,
                    WM_SETTINGCHANGE,
                    WPARAM(0),
                    LPARAM(PCWSTR(env.as_ptr()).0 as isize),
                    SMTO_ABORTIFHUNG,
                    2000,
                    None,
                );
            }
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod os {
    use std::path::PathBuf;

    fn file() -> Option<PathBuf> {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
        Some(base.join("environment.d").join("90-steam-controller-studio.conf"))
    }

    pub fn write(_on: bool) -> anyhow::Result<()> {
        let Some(path) = file() else { anyhow::bail!("no home folder") };
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OURS: &str = "0x28DE/0x1302,0x28DE/0x1303,0x28DE/0x1304,0x28DE/0x1305";

    #[test]
    fn adds_and_removes_only_ours() {
        assert_eq!(with_ours(None), OURS);
        assert_eq!(with_ours(Some("")), OURS);
        assert_eq!(with_ours(Some("0x045E/0x028E")), format!("0x045E/0x028E,{OURS}"));
        assert_eq!(with_ours(Some(OURS)), OURS, "already there: unchanged");
        assert_eq!(with_ours(Some("0x28de/0x1302")), "0x28de/0x1302,0x28DE/0x1303,0x28DE/0x1304,0x28DE/0x1305");
        assert_eq!(without_ours(Some(OURS)), None);
        assert_eq!(without_ours(None), None);
        assert_eq!(without_ours(Some(&format!("0x045E/0x028E, {OURS}"))), Some("0x045E/0x028E".into()));
        assert_eq!(without_ours(Some(&with_ours(Some("0x1234/0x5678")))), Some("0x1234/0x5678".into()));
    }
}
