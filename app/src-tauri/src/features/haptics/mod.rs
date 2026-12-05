//! Haptics: every vibration the Studio plays itself, in one place.
//!
//! - Trackpad **press / release clicks** (the controller gives none without Steam),
//! - **ticks** while a pad moves the pointer (by distance, also during a trackball glide), per
//!   scroll-wheel notch, and when a D-pad / key-grid pad enters a new zone,
//! - optional extra **zone ticks** (grid / ring) on any pad, and **button clicks**,
//! - Steam-style **intensity** (Off / Low / Medium / High) for both pads plus a per-pad override,
//! - the controller's own **master strength** (setting 76), which is device-wide.
//!
//! The default settings are the "Stock" preset (meant to feel like Steam's stock haptics for
//! mouse/keyboard use of the pads; see the doc for what is verified and what is assumed).
//!
//! Interface with the trackpad feature: `trackpad::on_frame` runs first and returns one
//! [`PadEvents`] per pad; `features::on_frame` passes them to [`on_frame`], which turns them,
//! plus button edges, into at most one 0x82 report per actuator. While haptic audio plays,
//! nothing is sent (it owns the motors).
//!
//! Settings are per profile (`profiles/<n>/haptics.json`); the master strength is global
//! (`haptics_device.json`). Old `haptic_events.json` and the old `click_feel` block of
//! `trackpad.json` are migrated once (see [`legacy`]).

use crate::features::profiles::{self, Follower};
use crate::link::on_controller;
use crate::store::JsonStore;
use hidapi::HidDevice;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, State};
use triton_hid::buttons::Button;
use triton_hid::commands::{get_setting, set_settings, setting};
use triton_hid::haptics::{self as hx, Waveform};

pub mod legacy;
mod logic;
mod settings;
pub use logic::*;
pub use settings::*;

// ---------- Runtime ----------

/// Device-wide part (the controller's own master gain), in `haptics_device.json`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeviceHaptics {
    /// Master strength (dB) to re-apply on connect; `None` = leave the controller's own value.
    pub master_db: Option<i8>,
}

type Store = JsonStore<HapticsSettings>;
type DeviceStore = JsonStore<DeviceHaptics>;

struct Inner {
    pads: [PadTicker; 2],
    /// Tick rate limiting counts milliseconds from here.
    epoch: Instant,
}

pub struct Runtime(Mutex<Inner>);

fn summary(path: &Path) -> Vec<String> {
    Store::read(path).summary()
}

fn reload(app: &AppHandle) {
    if let Some(store) = app.try_state::<Store>() {
        store.switch_to(profiles::settings_path(app, "haptics"));
    }
    if let Some(rt) = app.try_state::<Runtime>() {
        rt.0.lock().unwrap().pads = Default::default();
    }
}

pub fn setup(app: &AppHandle) -> anyhow::Result<()> {
    let dir = app.path().app_config_dir()?;
    let n = legacy::migrate(&dir, profiles::SLOTS);
    if n > 0 {
        eprintln!("haptics: migrated old click-feel / haptic-event settings into {n} profile(s)");
    }
    app.manage(Store::at(profiles::follow(app, Follower { name: "haptics", reload, summary })?));
    app.manage(DeviceStore::open(app, "haptics_device")?);
    app.manage(Runtime(Mutex::new(Inner { pads: Default::default(), epoch: Instant::now() })));
    Ok(())
}

fn audio_playing(app: &AppHandle) -> bool {
    app.try_state::<crate::features::audio::AudioState>().is_some_and(|a| a.is_playing())
}

fn encode_db(db: i8) -> u16 {
    db as i16 as u16
}

/// Re-applies the saved master strength.
pub fn on_connect(app: &AppHandle, dev: &HidDevice) {
    let Some(store) = app.try_state::<DeviceStore>() else { return };
    if let Some(v) = store.with(|s| s.master_db) {
        let _ = super::raw_io::labeled("haptic strength", || set_settings(dev, &[(setting::HAPTIC_MASTER_GAIN_DB, encode_db(db(v)))]));
    }
}

/// Reader-thread hook (every state report). `pads` = what each trackpad did on this report
/// (from `trackpad::on_frame`). Nothing is allocated or written unless something fires.
pub fn on_frame(app: &AppHandle, f: &super::Frame, pads: [PadEvents; 2]) {
    let Some(store) = app.try_state::<Store>() else { return };
    let Some(rt) = app.try_state::<Runtime>() else { return };
    let out = {
        let r = &mut *rt.0.lock().unwrap();
        let now_ms = r.epoch.elapsed().as_millis() as u64;
        store.with(|s| {
            let buttons = button_fires(s, f.state.buttons, f.prev.buttons);
            [hx::SIDE_LEFT_PAD, hx::SIDE_RIGHT_PAD].map(|side| {
                let i = side as usize;
                let pad = r.pads[i].step(s.pad(i), s.pad_base(i), &pads[i], now_ms, s.min_tick_gap_ms as u64);
                merge(buttons[i], pad).map(|fire| report(side, fire, s))
            })
        })
    };
    if out.iter().all(Option::is_none) || audio_playing(app) {
        return; // haptic audio owns the motors while a clip plays
    }
    for r in out.iter().flatten() {
        let _ = super::raw_io::write(f.dev, "pad haptics", r);
    }
}

/// A light tick on one pad (0 left, 1 right) with the profile's haptics settings (its intensity
/// and tick strength); None while haptics are off for that pad or haptic audio owns the motors.
/// Used by the radial menu when its selection changes.
pub fn tick_report(app: &AppHandle, pad: usize) -> Option<Vec<u8>> {
    if audio_playing(app) {
        return None;
    }
    let store = app.try_state::<Store>()?;
    store.with(|s| Some(report(pad as u8, Fire::Tick(db(s.pad_base(pad)? + s.pad(pad).tick_db)), s)))
}

// ---------- Commands ----------

#[derive(Serialize)]
pub struct ButtonInfo {
    pub id: &'static str,
    pub label: &'static str,
    /// 0 = left, 1 = right.
    pub side: u8,
}

#[derive(Serialize)]
pub struct HapticsInfo {
    pub settings: HapticsSettings,
    /// The Stock preset, for "reset" and for showing what differs.
    pub stock: HapticsSettings,
    pub buttons: Vec<ButtonInfo>,
    /// Saved master strength (None = not overridden).
    pub master_db: Option<i8>,
}

#[tauri::command]
pub fn get_haptics(store: State<Store>, device: State<DeviceStore>) -> HapticsInfo {
    HapticsInfo {
        settings: store.get().sanitized(),
        stock: HapticsSettings::default(),
        buttons: BUTTONS.iter().map(|(id, label, _, side)| ButtonInfo { id, label, side: *side }).collect(),
        master_db: device.with(|d| d.master_db),
    }
}

/// Saves into the active profile (clamped) and returns the settings as saved.
#[tauri::command]
pub fn set_haptics(store: State<Store>, settings: HapticsSettings) -> HapticsSettings {
    let s = settings.sanitized();
    store.update(|v| *v = s.clone());
    s
}

/// Reads the controller's current master haptic strength in dB.
#[tauri::command]
pub async fn get_haptic_master(app: AppHandle) -> Result<i8, String> {
    let v = on_controller(&app, |dev| super::raw_io::labeled("haptic strength", || Ok(get_setting(dev, setting::HAPTIC_MASTER_GAIN_DB)? as i16))).await?;
    Ok(v.clamp(-24, 6) as i8)
}

/// Sets the master strength now and remembers it for next time.
#[tauri::command]
pub async fn set_haptic_master(app: AppHandle, db: i8) -> Result<i8, String> {
    let db = db.clamp(-24, 6);
    app.state::<DeviceStore>().update(|s| s.master_db = Some(db));
    on_controller(&app, move |dev| super::raw_io::labeled("haptic strength", || set_settings(dev, &[(setting::HAPTIC_MASTER_GAIN_DB, encode_db(db))]))).await?;
    Ok(db)
}

/// Stops re-applying a saved master strength (the controller keeps whatever it has now).
#[tauri::command]
pub fn forget_haptic_master(device: State<DeviceStore>) {
    device.update(|s| s.master_db = None);
}

/// Plays one sample with the saved settings. `kind`: "press" | "release" | "tick" | "zone"
/// (`side` 0/1) | "buttons" (`side` 0/1, 255 = both) | "master" (both sides, 0 dB).
#[tauri::command]
pub async fn test_haptic(app: AppHandle, kind: String, side: u8) -> Result<(), String> {
    if audio_playing(&app) {
        return Err("Haptic audio is playing right now.".into());
    }
    let s = app.state::<Store>().get().sanitized();
    let pad = side.min(1) as usize;
    let p = s.pad(pad);
    let base = || s.pad_base(pad).ok_or_else(|| "Haptics are off for this pad.".to_string());
    let (sides, fire): (Vec<u8>, Fire) = match kind.as_str() {
        "master" => (vec![0, 1], Fire::Click(0)),
        "press" => (vec![pad as u8], Fire::Click(db(base()? + p.press_db))),
        "release" => (vec![pad as u8], Fire::Click(db(base()? + p.release_db))),
        "tick" => (vec![pad as u8], Fire::Tick(db(base()? + p.tick_db))),
        "zone" => (vec![pad as u8], Fire::Tick(db(base()? + p.zones.strength_db))),
        "buttons" => {
            let b = s.intensity.base_db().ok_or("Haptics are off.")?;
            (if side > 1 { vec![0, 1] } else { vec![side] }, Fire::Click(db(b + s.buttons.db)))
        }
        _ => return Err("unknown test".into()),
    };
    let reports: Vec<Vec<u8>> = sides.into_iter().map(|sd| report(sd, fire, &s)).collect();
    on_controller(&app, move |dev| {
        for r in &reports {
            super::raw_io::write(dev, "haptics test", r)?;
            std::thread::sleep(Duration::from_millis(120));
        }
        Ok(())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAP: u64 = 30;

    fn grid(n: u8) -> ZoneSettings {
        ZoneSettings { mode: ZoneMode::Grid, grid_n: n, ..Default::default() }
    }
    fn ring(n: u8) -> ZoneSettings {
        ZoneSettings { mode: ZoneMode::Ring, ring_n: n, ..Default::default() }
    }
    fn touch() -> PadEvents {
        PadEvents { touch: true, ..Default::default() }
    }

    #[test]
    fn grid_cells_and_ring_slices() {
        let g = grid(3);
        assert_eq!(zone_of(&g, -32767, 32767), Some(0));
        assert_eq!(zone_of(&g, 32767, 32767), Some(2));
        assert_eq!(zone_of(&g, 0, 0), Some(4));
        assert_eq!(zone_of(&g, -32768, -32768), Some(6));
        assert_eq!(zone_of(&g, 32767, -32767), Some(8));
        assert_eq!(zone_of(&ZoneSettings::default(), 100, 100), None);
        let r = ring(4);
        assert_eq!(zone_of(&r, 0, 20000), Some(0));
        assert_eq!(zone_of(&r, 20000, 0), Some(1));
        assert_eq!(zone_of(&r, 0, -20000), Some(2));
        assert_eq!(zone_of(&r, -20000, 0), Some(3));
        assert_eq!(zone_of(&r, 1000, 1000), None);
        assert_eq!(zone_of(&r, -3000, 20000), Some(0));
    }

    #[test]
    fn zone_tracker_first_zone_silent_dead_area_silent() {
        let mut t = ZoneTracker::default();
        assert!(!t.step(true, Some(4)));
        assert!(t.step(true, Some(5)));
        assert!(!t.step(true, Some(5)));
        assert!(!t.step(true, None));
        assert!(t.step(true, Some(1)));
        t.step(false, None);
        assert!(!t.step(true, Some(7)), "new touch is silent");
    }

    #[test]
    fn stock_press_and_release_gains() {
        let s = HapticsSettings::default();
        let mut t = PadTicker::default();
        let press = PadEvents { pressed: true, ..touch() };
        assert_eq!(t.step(&s.left, s.pad_base(0), &press, 0, GAP), Some(Fire::Click(0)));
        let rel = PadEvents { released: true, ..touch() };
        assert_eq!(t.step(&s.left, s.pad_base(0), &rel, 5, GAP), Some(Fire::Click(-6)), "clicks are never rate-limited");
    }

    #[test]
    fn intensity_levels_and_per_pad_override() {
        let mut s = HapticsSettings { intensity: Intensity::High, ..Default::default() };
        assert_eq!(s.pad_base(0), Some(4));
        s.right.intensity = Some(Intensity::Off);
        assert_eq!(s.pad_base(1), None);
        s.left.intensity = Some(Intensity::Low);
        assert_eq!(s.pad_base(0), Some(-6));
        let mut t = PadTicker::default();
        let press = PadEvents { pressed: true, ..touch() };
        assert_eq!(t.step(&s.right, s.pad_base(1), &press, 0, GAP), None, "off pad is silent");
        s.enabled = false;
        assert_eq!(s.pad_base(0), None);
    }

    #[test]
    fn mouse_ticks_every_spacing_units_and_reset_on_lift() {
        let p = PadHaptics::default(); // 4000 units
        let mut t = PadTicker::default();
        let mv = PadEvents { travel: 1000.0, ..touch() };
        let ticks: Vec<bool> = (0..12).map(|i| t.step(&p, Some(0), &mv, i * 100, GAP).is_some()).collect();
        assert_eq!(ticks.iter().filter(|&&b| b).count(), 3, "12,000 units = 3 ticks");
        assert!(ticks[3] && ticks[7] && ticks[11]);
        assert_eq!(t.step(&p, Some(0), &mv, 2000, GAP), None);
        // Lifting drops the part-travelled distance.
        t.step(&p, Some(0), &PadEvents::default(), 2100, GAP);
        let n = (0..3).filter(|i| t.step(&p, Some(0), &mv, 2200 + i * 100, GAP).is_some()).count();
        assert_eq!(n, 0);
    }

    #[test]
    fn ticks_rate_limited_without_backlog() {
        let p = PadHaptics::default();
        let mut t = PadTicker::default();
        let fast = PadEvents { travel: 9000.0, ..touch() };
        assert!(t.step(&p, Some(0), &fast, 0, GAP).is_some());
        assert!(t.step(&p, Some(0), &fast, 10, GAP).is_none(), "within the gap");
        assert!(t.step(&p, Some(0), &fast, 40, GAP).is_some());
        // After the swipe stops, at most one stored tick is left.
        let still = touch();
        let n = (0..10).filter(|i| t.step(&p, Some(0), &still, 100 + i * 50, GAP).is_some()).count();
        assert!(n <= 1, "got {n}");
    }

    #[test]
    fn glide_scroll_and_zone_ticks_follow_their_settings() {
        let mut p = PadHaptics::default();
        let glide = PadEvents { travel: 5000.0, gliding: true, ..Default::default() };
        assert!(PadTicker::default().step(&p, Some(0), &glide, 0, GAP).is_some());
        p.glide_ticks = false;
        assert!(PadTicker::default().step(&p, Some(0), &glide, 0, GAP).is_none());
        let mut t = PadTicker::default();
        let notch = PadEvents { notches: -2, ..touch() };
        assert_eq!(t.step(&p, Some(0), &notch, 0, GAP), Some(Fire::Tick(-6)));
        let zone = PadEvents { zone_entered: true, ..touch() };
        assert_eq!(t.step(&p, Some(0), &zone, 100, GAP), Some(Fire::Tick(-6)));
        p.scroll_ticks = false;
        p.zone_ticks = false;
        assert_eq!(t.step(&p, Some(0), &notch, 200, GAP), None);
        assert_eq!(t.step(&p, Some(0), &zone, 300, GAP), None);
    }

    #[test]
    fn extra_zones_use_their_own_gain() {
        let p = PadHaptics { zones: grid(2), ..Default::default() };
        let mut t = PadTicker::default();
        let at = |x: i16| PadEvents { x, y: 10000, ..touch() };
        assert_eq!(t.step(&p, Some(0), &at(-10000), 0, GAP), None);
        assert_eq!(t.step(&p, Some(0), &at(10000), 100, GAP), Some(Fire::Tick(-9)));
    }

    #[test]
    fn merge_prefers_clicks_then_louder() {
        assert_eq!(merge(Some(Fire::Tick(5)), Some(Fire::Click(-20))), Some(Fire::Click(-20)));
        assert_eq!(merge(Some(Fire::Tick(-5)), Some(Fire::Tick(-2))), Some(Fire::Tick(-2)));
        assert_eq!(merge(None, Some(Fire::Tick(1))), Some(Fire::Tick(1)));
    }

    #[test]
    fn button_clicks_on_edges() {
        let mut s = HapticsSettings::default();
        let l4 = 1u32 << Button::L4.bit();
        assert_eq!(button_fires(&s, l4, 0), [None, None], "off by default");
        s.buttons.enabled = true;
        assert_eq!(button_fires(&s, l4, 0), [Some(Fire::Click(0)), None]);
        assert_eq!(button_fires(&s, 0, l4), [None, None]);
        s.buttons.on_release = true;
        assert_eq!(button_fires(&s, 0, l4), [Some(Fire::Click(-6)), None]);
        // Trigger full pulls click on their own side once picked.
        let (lt, rt) = (1u32 << Button::LeftTriggerClick.bit(), 1u32 << Button::RightTriggerClick.bit());
        assert_eq!(button_fires(&s, lt | rt, 0), [None, None], "not picked by default");
        s.buttons.ids = vec!["LT".into(), "RT".into()];
        assert_eq!(button_fires(&s, lt | rt, 0), [Some(Fire::Click(0)), Some(Fire::Click(0))]);
    }

    #[test]
    fn sanitize_clamps_and_filters() {
        let mut s = HapticsSettings { min_tick_gap_ms: 0, ..Default::default() };
        s.left.tick_spacing = 5;
        s.left.press_db = 100;
        s.left.zones.grid_n = 99;
        s.buttons.ids = vec!["L4".into(), "nope".into()];
        let s = s.sanitized();
        assert_eq!(s.min_tick_gap_ms, 10);
        assert_eq!((s.left.tick_spacing, s.left.press_db, s.left.zones.grid_n), (1000, 6, 6));
        assert_eq!(s.buttons.ids, vec!["L4".to_string()]);
        assert_eq!(encode_db(-3), 0xFFFD);
    }

    #[test]
    fn json_defaults_and_waveform_names() {
        let s: HapticsSettings = serde_json::from_str(r#"{"intensity":"low","left":{"intensity":"high"}}"#).unwrap();
        assert_eq!(s.intensity, Intensity::Low);
        assert_eq!(s.left.intensity, Some(Intensity::High));
        assert_eq!(s.right, PadHaptics::default());
        let json = serde_json::to_string(&HapticsSettings::default()).unwrap();
        assert!(json.contains(r#""click_wave":"tick""#), "{json}");
        assert_eq!(HapticsSettings::default().summary(), vec!["Haptics: stock".to_string()]);
    }

    #[test]
    fn legacy_defaults_are_stock_and_values_carry_over() {
        let (cf, ev) = (legacy::ClickFeel::default(), legacy::Events::default());
        assert_eq!(legacy::convert(Some(&ev), Some(&cf)), HapticsSettings::default());

        let cf: legacy::ClickFeel = serde_json::from_str(r#"{"enabled":true,"strength_db":-4,"on_release":false}"#).unwrap();
        let ev: legacy::Events = serde_json::from_str(
            r#"{"master_db":-6,"buttons_enabled":true,"buttons":["A","RB"],"button_db":3,"on_release":true,
                "left_zones":{"mode":"ring","ring_n":6,"strength_db":-12}}"#,
        )
        .unwrap();
        let s = legacy::convert(Some(&ev), Some(&cf));
        assert_eq!((s.left.press_db, s.left.release, s.right.press_db), (-4, false, -4));
        assert_eq!(s.buttons, ButtonClicks { enabled: true, ids: vec!["A".into(), "RB".into()], db: 3, on_release: true });
        assert_eq!(s.left.zones, ZoneSettings { mode: ZoneMode::Ring, grid_n: 3, ring_n: 6, strength_db: -12 });
        assert_eq!(s.right.zones.mode, ZoneMode::Off);

        let off = legacy::ClickFeel { enabled: false, ..Default::default() };
        let s = legacy::convert(None, Some(&off));
        assert!(!s.left.press && !s.right.release && !s.left.mouse_ticks && !s.right.scroll_ticks);
    }

    #[test]
    fn legacy_migration_writes_each_profile_once() {
        let d = crate::store::test_dir("haptics");
        std::fs::create_dir_all(d.join("profiles/1")).unwrap();
        std::fs::create_dir_all(d.join("profiles/2")).unwrap();
        std::fs::write(d.join("haptic_events.json"), r#"{"master_db":-8,"buttons_enabled":true}"#).unwrap();
        std::fs::write(
            d.join("profiles/1/trackpad.json"),
            r#"{"left":{"mode":"mouse"},"click_feel":{"enabled":true,"strength_db":3,"on_release":true}}"#,
        )
        .unwrap();
        // Profile 2 already has new settings: untouched.
        std::fs::write(d.join("profiles/2/haptics.json"), r#"{"intensity":"high"}"#).unwrap();

        assert_eq!(legacy::migrate(&d, 4), 3, "profiles 1, 3, 4");
        let p1 = Store::read(&d.join("profiles/1/haptics.json"));
        assert_eq!((p1.left.press_db, p1.buttons.enabled), (3, true));
        assert_eq!(Store::read(&d.join("profiles/2/haptics.json")).intensity, Intensity::High);
        let p3 = Store::read(&d.join("profiles/3/haptics.json"));
        assert_eq!((p3.left.press_db, p3.buttons.enabled), (0, true), "no click_feel there: stock clicks");
        let dev: DeviceHaptics = JsonStore::read(&d.join("haptics_device.json"));
        assert_eq!(dev.master_db, Some(-8));
        assert_eq!(legacy::migrate(&d, 4), 0, "second run does nothing");

        // Nothing old at all: nothing written.
        let e = d.join("empty");
        std::fs::create_dir_all(&e).unwrap();
        assert_eq!(legacy::migrate(&e, 4), 0);
        assert!(!e.join("profiles/1/haptics.json").exists());
        let _ = std::fs::remove_dir_all(&d);
    }
}
