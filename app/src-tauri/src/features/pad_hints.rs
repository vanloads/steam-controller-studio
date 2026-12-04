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
//!
//! While the pad on is the Steam pad (not Xbox / XInput mode), Windows also gets scpad's SDL
//! mapping line in `SDL_GAMECONTROLLERCONFIG`, so games whose SDL can't read the pad natively see a
//! gamepad with the right layout instead of an unmapped joystick:
//! - SDL2 and SDL3 read the variable through `SDL_GetHint`, which falls back to the environment,
//!   and split it on `'\n'` only (SDL2 2.32 `SDL_gamecontroller.c` `SDL_GameControllerLoadHints`,
//!   SDL3 3.4 `SDL_gamepad.c` `SDL_LoadGamepadHints`). That covers SDL2 games (LOVE 11, Ren'Py,
//!   MonoGame DesktopGL, FNA on SDL2) and SDL3 older than 3.4 (Godot 4.5 to 4.7).
//! - Godot 3.x and 4.x parse it themselves as well, also split on `"\n"` (Godot 3.6
//!   `main/input_default.cpp`, 4.4 and 4.6 `core/input/input.cpp`, the `Input` constructor). Godot
//!   up to 4.4 builds DirectInput GUIDs with version 0 and no name CRC, which this line matches.
//! - GLFW doesn't read it (it has only `glfwUpdateGamepadMappings`).
//! - SDL 3.4 and later never use the line: they open the pad through HIDAPI, whose GUID carries
//!   the driver byte `'h'` (3.4 `SDL_hidapijoystick.c`), and mappings match the whole GUID.
//!
//! The line's GUID has the name CRC zeroed, so while it is set it also applies to any other device
//! on SInput's shared USB id 2E8A:10C6 that SDL2 or SDL3 < 3.4 sees through DirectInput. A line
//! with scpad's name CRC (`crc:` field, SDL 2.26+) would not narrow it: SDL2's DirectInput backend
//! takes the CRC of `DIPROP_PRODUCTNAME`, which Windows takes from the per-VID/PID `OEMName` key
//! (the scpad installer sets "Virtual Steam Controller" for the whole id), so every 2E8A:10C6
//! device gets the same name and CRC; SDL2 before 2.26 and Godot ignore the CRC anyway. An own USB
//! id for scpad is the real fix.

use std::sync::Mutex;

/// The real controller's USB IDs (wired, receiver / puck, Bluetooth variants).
pub const IGNORED: [&str; 4] = ["0x28DE/0x1302", "0x28DE/0x1303", "0x28DE/0x1304", "0x28DE/0x1305"];
#[cfg_attr(not(windows), allow(dead_code))]
pub const VARS: [&str; 2] = ["SDL_GAMECONTROLLER_IGNORE_DEVICES", "SDL_HIDAPI_IGNORE_DEVICES"];
/// SDL's mapping variable: mapping lines separated by `'\n'`.
#[cfg_attr(not(windows), allow(dead_code))]
pub const CONFIG_VAR: &str = "SDL_GAMECONTROLLERCONFIG";

/// What games started from now on are told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hints {
    /// Ignore the real controller.
    pub ignore: bool,
    /// The Steam pad's SDL mapping line.
    pub mapping: bool,
}

impl Hints {
    pub const OFF: Hints = Hints { ignore: false, mapping: false };

    /// `on`: a virtual controller is on. `steam_pad`: it is the Steam pad, not the Xbox one.
    pub fn new(on: bool, steam_pad: bool) -> Self {
        Hints { ignore: on, mapping: on && steam_pad }
    }
}

/// What was last written (None: nothing yet this run, so the first call always writes; that
/// also clears what a crashed run left behind).
static APPLIED: Mutex<Option<Hints>> = Mutex::new(None);

/// Applies `h` in the background if it changed (the broadcast can take a moment).
pub fn set(h: Hints) {
    {
        let mut a = APPLIED.lock().unwrap_or_else(|e| e.into_inner());
        if *a == Some(h) {
            return;
        }
        *a = Some(h);
    }
    std::thread::spawn(move || write(h));
}

/// Applies `h` now (exit).
pub fn set_now(h: Hints) {
    *APPLIED.lock().unwrap_or_else(|e| e.into_inner()) = Some(h);
    write(h);
}

/// Serializes writers (a quick on / off can overlap).
static WRITING: Mutex<()> = Mutex::new(());

fn write(h: Hints) {
    let _g = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    // A newer request may have superseded this one while it waited.
    if *APPLIED.lock().unwrap_or_else(|e| e.into_inner()) != Some(h) {
        return;
    }
    if let Err(e) = os::write(h) {
        eprintln!("pad: couldn't update the SDL hints: {e}");
    }
}

/// The new value of `var` (one of [`VARS`] or [`CONFIG_VAR`]) for `h`, given the user's `old`
/// one; None deletes the variable.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn new_value(var: &str, old: Option<&str>, h: Hints) -> Option<String> {
    if var == CONFIG_VAR {
        let ours = our_mapping();
        return if h.mapping { Some(config_with(old, &ours)) } else { config_without(old, &ours) };
    }
    if h.ignore { Some(with_ours(old)) } else { without_ours(old) }
}

/// scpad's Windows (DirectInput) mapping line for the USB id Studio's pad uses, from the driver
/// crate, so it follows the driver revision Studio is built with.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn our_mapping() -> String {
    use scpad_client::sdl_mapping::{Platform, mapping};
    mapping(scpad_client::PadConfig::default().usb_id, Platform::Windows)
}

/// A mapping line's GUID and name (its first two fields).
fn guid_name(line: &str) -> (String, &str) {
    let mut f = line.split(',').map(str::trim);
    (f.next().unwrap_or("").to_ascii_lowercase(), f.next().unwrap_or(""))
}

/// `line` is a line Studio wrote: our GUID and our name. This also catches the line of an
/// older driver revision, so an update doesn't leave it behind.
fn is_our_line(line: &str, ours: &str) -> bool {
    !line.trim().is_empty() && guid_name(line) == guid_name(ours)
}

/// `existing` mapping lines plus `ours`. A line of the user's own for the same GUID wins: the
/// value is left as it is (in SDL the later line for a GUID replaces the earlier one).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn config_with(existing: Option<&str>, ours: &str) -> String {
    let existing = existing.unwrap_or("");
    let guid = guid_name(ours).0;
    if existing.split('\n').any(|l| !is_our_line(l, ours) && guid_name(l).0 == guid) {
        return existing.to_string();
    }
    let mut out = config_without(Some(existing), ours).unwrap_or_default();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(ours);
    out
}

/// `existing` without our line; None when nothing is left (delete the variable).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn config_without(existing: Option<&str>, ours: &str) -> Option<String> {
    let lines: Vec<&str> = existing.unwrap_or("").split('\n').filter(|l| !is_our_line(l, ours)).collect();
    let v = lines.join("\n");
    (!v.trim().is_empty()).then_some(v)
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

    pub fn write(hints: super::Hints) -> anyhow::Result<()> {
        let mut h = HKEY::default();
        unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from("Environment"), None, KEY_QUERY_VALUE | KEY_SET_VALUE, &mut h) }.ok()?;
        let key = Key(h);
        let mut changed = false;
        for var in super::VARS.into_iter().chain([super::CONFIG_VAR]) {
            let name = HSTRING::from(var);
            let old = read(&key, &name);
            let new = super::new_value(var, old.as_deref(), hints);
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

    pub fn write(_h: super::Hints) -> anyhow::Result<()> {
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

    const OTHER: &str = "03000000aaaa0000bbbb000000000000,Some Pad,a:b0,platform:Windows,";

    #[test]
    fn our_mapping_is_the_steam_pads_windows_line() {
        let ours = our_mapping();
        // SInput's generic id 2E8A:10C6, DirectInput (version 0), name CRC zeroed.
        assert!(ours.starts_with("030000008a2e0000c610000000000000,Virtual Steam Controller,a:b0,"), "{ours}");
        assert!(ours.ends_with("platform:Windows,") && !ours.contains('\n'));
    }

    #[test]
    fn config_adds_and_removes_only_our_line() {
        let ours = our_mapping();
        assert_eq!(config_with(None, &ours), ours);
        assert_eq!(config_with(Some(""), &ours), ours);
        assert_eq!(config_with(Some(OTHER), &ours), format!("{OTHER}\n{ours}"));
        assert_eq!(config_with(Some(&format!("{OTHER}\n")), &ours), format!("{OTHER}\n{ours}"));
        assert_eq!(config_with(Some(&format!("{OTHER}\n{ours}")), &ours), format!("{OTHER}\n{ours}"), "already there: unchanged");
        assert_eq!(config_without(Some(&ours), &ours), None);
        assert_eq!(config_without(None, &ours), None);
        assert_eq!(config_without(Some(&format!("{OTHER}\n{ours}")), &ours), Some(OTHER.into()));
        assert_eq!(config_without(Some(&config_with(Some(OTHER), &ours)), &ours), Some(OTHER.into()));
        assert_eq!(config_without(Some(OTHER), &ours), Some(OTHER.into()));
    }

    #[test]
    fn config_replaces_an_older_revision_of_our_line() {
        let ours = our_mapping();
        let old = "030000008A2E0000C610000000000000,Virtual Steam Controller,a:b1,platform:Windows,";
        assert_eq!(config_with(Some(&format!("{old}\n{OTHER}")), &ours), format!("{OTHER}\n{ours}"));
        assert_eq!(config_without(Some(&format!("{OTHER}\n{old}")), &ours), Some(OTHER.into()));
    }

    #[test]
    fn config_keeps_the_users_own_line_for_our_guid() {
        let ours = our_mapping();
        let theirs = "030000008a2e0000c610000000000000,My Pad,a:b1,platform:Windows,";
        assert_eq!(config_with(Some(theirs), &ours), theirs, "their mapping wins, ours isn't added");
        assert_eq!(config_without(Some(theirs), &ours), Some(theirs.into()), "never removed");
    }

    #[test]
    fn mapping_only_for_the_steam_pad() {
        let ours = our_mapping();
        let steam = Hints::new(true, true);
        let xbox = Hints::new(true, false);
        assert_eq!(new_value(CONFIG_VAR, None, steam), Some(ours.clone()));
        assert_eq!(new_value(CONFIG_VAR, Some(&ours), xbox), None, "Xbox mode removes it");
        assert_eq!(new_value(VARS[0], None, xbox), Some(OURS.into()), "still ignores the real one");
        assert_eq!(new_value(CONFIG_VAR, Some(&format!("{OTHER}\n{ours}")), Hints::OFF), Some(OTHER.into()));
        assert_eq!(new_value(VARS[1], Some(OURS), Hints::OFF), None);
        assert_eq!(Hints::new(false, true), Hints::OFF);
    }
}
