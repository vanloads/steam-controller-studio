//! One-time migration from the two old places haptics were configured:
//! - `<config>/haptic_events.json` (global): master strength, button clicks, zone ticks,
//! - `click_feel` inside `profiles/<n>/trackpad.json` (or the pre-profiles `trackpad.json`).
//!
//! For every profile without a `haptics.json`, one is written from those (only when one of
//! them exists, else the profile simply gets the Stock defaults). The old files are left
//! alone (the trackpad feature drops `click_feel` the next time it saves).
use super::*;

crate::store::with_defaults! {
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ClickFeel {
    pub enabled: bool = true,
    pub strength_db: i8 = 0,
    pub on_release: bool = true,
}
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Events {
    pub master_db: Option<i8>,
    pub buttons_enabled: bool,
    pub buttons: Vec<String>,
    pub button_db: i8,
    pub on_release: bool,
    pub left_zones: ZoneSettings,
    pub right_zones: ZoneSettings,
}
impl Default for Events {
    fn default() -> Self {
        let b = ButtonClicks::default();
        Self {
            master_db: None,
            buttons_enabled: b.enabled,
            buttons: b.ids,
            button_db: b.db,
            on_release: b.on_release,
            left_zones: ZoneSettings::default(),
            right_zones: ZoneSettings::default(),
        }
    }
}

/// New settings from the old pieces (both optional).
pub fn convert(ev: Option<&Events>, cf: Option<&ClickFeel>) -> HapticsSettings {
    let mut s = HapticsSettings::default();
    if let Some(cf) = cf {
        for p in [&mut s.left, &mut s.right] {
            if cf.enabled {
                p.press_db = cf.strength_db;
                p.release = cf.on_release;
                p.release_db = cf.strength_db.saturating_sub(6);
            } else {
                // Click feel was turned off (usually because Steam plays its own): keep
                // the pads quiet rather than adding the new ticks on top of Steam's.
                p.press = false;
                p.release = false;
                p.mouse_ticks = false;
                p.scroll_ticks = false;
                p.zone_ticks = false;
            }
        }
    }
    if let Some(ev) = ev {
        s.buttons = ButtonClicks {
            enabled: ev.buttons_enabled,
            ids: ev.buttons.clone(),
            db: ev.button_db,
            on_release: ev.on_release,
        };
        s.left.zones = ev.left_zones;
        s.right.zones = ev.right_zones;
    }
    s.sanitized()
}

fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

fn click_feel_in(path: &Path) -> Option<ClickFeel> {
    let v: serde_json::Value = read(path)?;
    serde_json::from_value(v.get("click_feel")?.clone()).ok()
}

/// Runs the migration in config folder `dir` for profiles 1..=`slots`. Returns how many
/// `haptics.json` files were written. Safe to run on every start.
pub fn migrate(dir: &Path, slots: usize) -> usize {
    let ev: Option<Events> = read(&dir.join("haptic_events.json"));
    let device = dir.join("haptics_device.json");
    if let Some(m) = ev.as_ref().and_then(|e| e.master_db).filter(|_| !device.exists()) {
        JsonStore::at(device).update(|d| *d = DeviceHaptics { master_db: Some(db(m)) });
    }
    let global_cf = click_feel_in(&dir.join("trackpad.json"));
    let mut n = 0;
    for i in 1..=slots {
        let folder = dir.join("profiles").join(i.to_string());
        let target = folder.join("haptics.json");
        if target.exists() {
            continue;
        }
        let cf = click_feel_in(&folder.join("trackpad.json")).or_else(|| global_cf.clone());
        if ev.is_none() && cf.is_none() {
            continue;
        }
        JsonStore::at(target).update(|s| *s = convert(ev.as_ref(), cf.as_ref()));
        n += 1;
    }
    n
}
