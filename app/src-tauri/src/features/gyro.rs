//! Gyro mouse: aim the Windows cursor by moving the controller (Alpakka / sc26re style).
//!
//! Pipeline, once per state report (~250 Hz):
//! raw gyro -> minus calibrated bias -> deg/s -> pick screen axes (yaw / roll / both, pitch)
//! -> soft dead band ("tightening") -> slow-motion smoothing -> pixels (deg/s x dt x px/deg)
//! -> sub-pixel accumulator -> `vpad::kbm::mouse_move`.
//!
//! Sensor axes (raw, this unit, 2026-11-21): flat on a table, accel Z reads +1 g, so gyro Z is
//! yaw (verified by gravity). Gyro X = pitch and Y = roll follow SDL's mapping (assumed, not
//! seen moving); every sign is user-flippable in the tab.
//!
//! Settings are per profile (`profiles/<n>/gyro.json`, see `profiles::follow`), except the
//! drift calibration (bias), which belongs to the controller's sensor and is kept once in
//! `gyro_calibration.json` for all profiles. `GyroSettings.bias` / `calibrated` are always
//! filled in from that file. The first start imports the calibration from the old global
//! `gyro.json`.
//!
//! [`on_frame`] works on a pre-digested [`Config`] (button ids already turned into bit masks)
//! under one lock, and does nothing while the gyro is off, no calibration runs and the tab's
//! live readout is not being polled.

use super::profiles::{self, Follower};
use super::{DeviceNeeds, Frame, Need};
use crate::store::JsonStore;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};
use triton_hid::buttons::Button;

/// Full-scale gyro range from SDL: +/-2000 deg/s over the i16 range.
pub const DPS_PER_COUNT: f32 = 2000.0 / 32768.0;
/// How long the controller must rest for a calibration.
const CALIBRATION_SECS: f32 = 3.0;
/// A calibration is thrown away if any axis swings more than this (raw counts, ~10 deg/s).
/// Resting on a table the spread is ~10 counts.
const CALIBRATION_MAX_SPREAD: i32 = 160;
/// Time constant of the slow-motion smoothing filter.
const SMOOTHING_TAU: f32 = 0.08;
/// Time constant of the live readout (just for readability).
const READOUT_TAU: f32 = 0.06;

// ---------------------------------------------------------------- settings

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Activation {
    /// Gyro always moves the mouse while enabled.
    Always,
    /// Only while the activation button is held / touched.
    #[default]
    Hold,
    /// Each press of the activation button switches it on or off.
    Toggle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Horizontal {
    /// Turning the controller left/right (like turning a plate on a table).
    #[default]
    Yaw,
    /// Tilting (leaning) the controller left/right, like a steering wheel.
    Roll,
    /// Either one; they add up.
    Both,
}

crate::store::with_defaults! {
/// Saved per profile in `profiles/<n>/gyro.json` (`bias` / `calibrated` come from
/// [`GyroCalibration`] instead).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GyroSettings {
    pub enabled: bool = false,
    pub activation: Activation = Activation::Hold,
    /// Button id as in `button_catalog` ("RightStickTouch", "R5", ...).
    pub activation_button: String = "RightStickTouch".into(),
    /// While held, the gyro is paused so you can re-centre your hands ("ratchet").
    pub ratchet_button: Option<String> = None,
    /// Mouse counts (pixels at default Windows pointer speed) per degree of turn.
    // 1920 px across in a 60 degree turn.
    pub pixels_per_degree: f32 = 32.0,
    pub horizontal: Horizontal = Horizontal::Yaw,
    pub invert_x: bool = false,
    pub invert_y: bool = false,
    /// Flips only the tilt (roll) contribution, for when yaw and roll disagree.
    pub invert_roll: bool = false,
    /// Below this speed (deg/s) motion is scaled down smoothly (soft dead band).
    pub deadband_dps: f32 = 1.0,
    /// Below this speed (deg/s) motion is smoothed; above it, passed straight through.
    pub smoothing_dps: f32 = 5.0,
    /// Resting offset per raw axis, in raw counts (from calibration).
    pub bias: [f32; 3] = [0.0; 3],
    pub calibrated: bool = false,
}
}

impl GyroSettings {
    fn clamped(mut self) -> Self {
        let fin = |v: f32, d: f32| if v.is_finite() { v } else { d };
        self.pixels_per_degree = fin(self.pixels_per_degree, 32.0).clamp(0.5, 500.0);
        self.deadband_dps = fin(self.deadband_dps, 1.0).clamp(0.0, 20.0);
        self.smoothing_dps = fin(self.smoothing_dps, 5.0).clamp(0.0, 60.0);
        if button_mask(&self.activation_button) == 0 {
            self.activation_button = GyroSettings::default().activation_button;
        }
        if self.ratchet_button.as_deref().is_some_and(|b| button_mask(b) == 0) {
            self.ratchet_button = None;
        }
        self
    }
}

/// The drift calibration, shared by all profiles (`gyro_calibration.json`): it's a property of
/// the sensor in this controller, not a preference.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct GyroCalibration {
    pub bias: [f32; 3],
    pub calibrated: bool,
}

/// Opens `<dir>/gyro_calibration.json`. The first time, takes the calibration from the old
/// global `<dir>/gyro.json` (which is left as it was).
fn open_calibration(dir: &Path) -> JsonStore<GyroCalibration> {
    crate::store::open_with_import(dir, "gyro_calibration.json", "gyro.json", |s: GyroSettings| {
        s.calibrated.then_some(GyroCalibration { bias: s.bias, calibrated: true })
    })
}

/// Profile settings with the shared calibration filled in.
fn merged(store: &JsonStore<GyroSettings>, cal: &JsonStore<GyroCalibration>) -> GyroSettings {
    let c = cal.get();
    GyroSettings { bias: c.bias, calibrated: c.calibrated, ..store.get() }
}

/// The calibrated gyro bias (raw counts), for other users of the gyro (pose.rs).
pub fn bias(app: &AppHandle) -> [f32; 3] {
    app.try_state::<GyroState>().map_or([0.0; 3], |s| s.0.lock().unwrap().cfg.bias)
}

fn current(app: &AppHandle) -> GyroSettings {
    merged(&app.state::<JsonStore<GyroSettings>>(), &app.state::<JsonStore<GyroCalibration>>())
}

/// Profiles-tab line for one profile's `gyro.json`.
fn summary(path: &Path) -> Vec<String> {
    let s: GyroSettings = JsonStore::read(path);
    vec![if s.enabled { "Gyro on".into() } else { "Gyro off".into() }]
}

fn button_mask(id: &str) -> u32 {
    Button::ALL.iter().find(|b| format!("{b:?}") == id).map_or(0, |b| 1 << b.bit())
}

// ---------------------------------------------------------------- pure signal math

/// Pre-digested settings for the hot path (no strings, no store lock). Built only when the
/// settings, the profile or the calibration change.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Config {
    pub enabled: bool,
    pub activation: Activation,
    pub button: u32,
    pub ratchet: u32,
    pub pixels_per_degree: f32,
    pub horizontal: Horizontal,
    pub sign_x: f32,
    pub sign_y: f32,
    pub sign_roll: f32,
    pub deadband: f32,
    pub smoothing: f32,
    pub bias: [f32; 3],
}

impl From<&GyroSettings> for Config {
    fn from(s: &GyroSettings) -> Self {
        let sign = |inv: bool| if inv { -1.0 } else { 1.0 };
        Self {
            enabled: s.enabled,
            activation: s.activation,
            button: button_mask(&s.activation_button),
            ratchet: s.ratchet_button.as_deref().map_or(0, button_mask),
            pixels_per_degree: s.pixels_per_degree,
            horizontal: s.horizontal,
            sign_x: sign(s.invert_x),
            sign_y: sign(s.invert_y),
            sign_roll: sign(s.invert_roll),
            deadband: s.deadband_dps,
            smoothing: s.smoothing_dps,
            bias: s.bias,
        }
    }
}

/// Rotation rates in deg/s, named the way people hold the controller.
/// Signs follow SDL: + yaw = turn left, + pitch = nose up, + roll = lean left.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Axes {
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
}

/// Raw counts minus bias, to deg/s, then raw (X, Y, Z) -> (pitch, -roll, yaw) as in SDL.
pub fn axes(raw: [i16; 3], bias: [f32; 3]) -> Axes {
    let d = |i: usize| (raw[i] as f32 - bias[i]) * DPS_PER_COUNT;
    Axes { yaw: d(2), pitch: d(0), roll: -d(1) }
}

/// Screen rates (deg/s, + = right / down) from body rates.
pub fn screen_rates(a: Axes, c: &Config) -> [f32; 2] {
    let roll = a.roll * c.sign_roll;
    let h = match c.horizontal {
        Horizontal::Yaw => -a.yaw,
        Horizontal::Roll => -roll,
        Horizontal::Both => -a.yaw - roll,
    };
    [h * c.sign_x, -a.pitch * c.sign_y]
}

/// Soft dead band: below `threshold` deg/s the speed is scaled by speed/threshold, so tiny
/// hand tremor nearly vanishes but there is no jump at the edge.
pub fn tighten(v: [f32; 2], threshold: f32) -> [f32; 2] {
    let mag = v[0].hypot(v[1]);
    if threshold <= 0.0 || mag >= threshold {
        return v;
    }
    let k = mag / threshold;
    [v[0] * k, v[1] * k]
}

/// The mouse path's memory: the slow-motion average (deg/s) and the fractions of a pixel not
/// sent yet.
#[derive(Debug, Default, Clone, Copy)]
pub struct Motion {
    avg: [f32; 2],
    rem: [f32; 2],
}

impl Motion {
    /// Smoothing for slow movement only: an exponential average is blended in below the
    /// threshold (fully below half of it), the raw value above it, so fast flicks keep no lag.
    pub fn smooth(&mut self, v: [f32; 2], dt: f32, threshold: f32) -> [f32; 2] {
        let a = 1.0 - (-dt / SMOOTHING_TAU).exp();
        for (avg, v) in self.avg.iter_mut().zip(v) {
            *avg += (v - *avg) * a;
        }
        if threshold <= 0.0 {
            return v;
        }
        let mag = v[0].hypot(v[1]);
        let lo = threshold * 0.5;
        let direct = ((mag - lo) / (threshold - lo)).clamp(0.0, 1.0);
        [0, 1].map(|i| v[i] * direct + self.avg[i] * (1.0 - direct))
    }

    /// Keeps the fractions of a pixel so slow, steady turns still move the cursor.
    pub fn whole(&mut self, d: [f32; 2]) -> (i32, i32) {
        let [x, y] = [0, 1].map(|i| {
            let t = self.rem[i] + d[i];
            self.rem[i] = t.fract();
            t.trunc() as i32
        });
        (x, y)
    }

    /// The full mouse path for one report; returns whole mouse counts to send.
    pub fn step(&mut self, a: Axes, c: &Config, dt: f32, active: bool) -> (i32, i32) {
        if !active {
            // Start clean next time, so no leftover fraction or average jumps the cursor.
            *self = Self::default();
            return (0, 0);
        }
        let v = tighten(screen_rates(a, c), c.deadband);
        let v = self.smooth(v, dt, c.smoothing);
        let k = dt * c.pixels_per_degree;
        self.whole([v[0] * k, v[1] * k])
    }
}

/// Activation logic: always / hold / toggle (`toggled` is its memory), and the ratchet button
/// pausing it. `prev` / `now` are the button fields of the previous and current report.
pub fn gate(toggled: &mut bool, c: &Config, prev: u32, now: u32) -> bool {
    if !c.enabled {
        *toggled = false;
        return false;
    }
    let held = |m: u32| m != 0 && now & m != 0;
    let on = match c.activation {
        Activation::Always => true,
        Activation::Hold => held(c.button),
        Activation::Toggle => {
            if held(c.button) && prev & c.button == 0 {
                *toggled = !*toggled;
            }
            *toggled
        }
    };
    on && !held(c.ratchet)
}

// ---------------------------------------------------------------- calibration

#[derive(Debug, Clone, Copy)]
struct Calib {
    started: Instant,
    elapsed: f32,
    n: u32,
    sum: [f64; 3],
    min: [i16; 3],
    max: [i16; 3],
}

impl Calib {
    fn new() -> Self {
        Self { started: Instant::now(), elapsed: 0.0, n: 0, sum: [0.0; 3], min: [i16::MAX; 3], max: [i16::MIN; 3] }
    }
    fn add(&mut self, g: [i16; 3], dt: f32) {
        self.elapsed += dt;
        self.n += 1;
        for (i, g) in g.into_iter().enumerate() {
            self.sum[i] += g as f64;
            self.min[i] = self.min[i].min(g);
            self.max[i] = self.max[i].max(g);
        }
    }
    fn moved(&self) -> bool {
        self.n > 0 && (0..3).any(|i| self.max[i] as i32 - self.min[i] as i32 > CALIBRATION_MAX_SPREAD)
    }
    fn bias(&self) -> [f32; 3] {
        [0, 1, 2].map(|i| (self.sum[i] / self.n.max(1) as f64) as f32)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Default)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum CalibStatus {
    #[default]
    Idle,
    Running { progress: f32 },
    Done { bias_dps: [f32; 3] },
    /// The controller moved during the measurement.
    Moved,
    /// No motion data arrived (controller off, or not sending sensor data).
    NoData,
}

// ---------------------------------------------------------------- runtime state

#[derive(Default)]
struct Runtime {
    cfg: Config,
    /// Toggle activation: currently switched on.
    toggled: bool,
    motion: Motion,
    active: bool,
    readout: Axes,
    screen: [f32; 2],
    imu_seen: Option<Instant>,
    calib: Option<Calib>,
    calib_status: CalibStatus,
    watch_until: Option<Instant>,
    /// Push the device modes right away (instead of waiting for the 2 s resend).
    kick: bool,
}

pub struct GyroState(Mutex<Runtime>);

/// What the tab's live readout shows.
#[derive(Debug, Clone, Serialize)]
pub struct GyroLive {
    /// The controller is sending motion data.
    pub sensor: bool,
    /// The gyro is moving the mouse right now.
    pub active: bool,
    /// Body rates, deg/s, bias removed, before the screen mapping.
    pub axes: Axes,
    /// After mapping/inverts: + right, + down (deg/s).
    pub screen: [f32; 2],
    pub calibration: CalibStatus,
}

pub fn setup(app: &AppHandle) -> anyhow::Result<()> {
    let cal = open_calibration(&app.path().app_config_dir()?);
    let path = profiles::follow(app, Follower { name: "gyro", reload, summary })?;
    let store: JsonStore<GyroSettings> = JsonStore::at(path);
    let s = merged(&store, &cal);
    apply_needs(app, &s);
    app.manage(store);
    app.manage(cal);
    app.manage(GyroState(Mutex::new(Runtime { cfg: Config::from(&s), ..Default::default() })));
    Ok(())
}

/// Profile switched: load the new profile's settings and apply them now. A calibration in
/// progress carries on (it's shared); toggle state and smoothing start fresh.
fn reload(app: &AppHandle) {
    let Some(store) = app.try_state::<JsonStore<GyroSettings>>() else { return };
    store.switch_to(profiles::settings_path(app, "gyro"));
    let s = current(app);
    apply_needs(app, &s);
    let rt = app.state::<GyroState>();
    let mut r = rt.0.lock().unwrap();
    (r.cfg, r.toggled, r.motion, r.kick) = (Config::from(&s), false, Motion::default(), true);
}

fn apply_needs(app: &AppHandle, s: &GyroSettings) {
    let needs = app.state::<DeviceNeeds>();
    needs.set("gyro", Need::Imu, s.enabled);
    needs.set("gyro", Need::LizardOff, s.enabled);
}

pub fn on_frame(app: &AppHandle, f: &Frame) {
    let Some(rt) = app.try_state::<GyroState>() else { return };
    let dt = f.dt.as_secs_f32().clamp(0.0, 0.05);
    let mut finished: Option<[f32; 3]> = None;
    let (dx, dy, kick) = {
        let mut r = rt.0.lock().unwrap();
        let kick = std::mem::take(&mut r.kick);

        if r.watch_until.is_some_and(|until| Instant::now() > until) {
            r.watch_until = None;
            app.state::<DeviceNeeds>().set("gyro-view", Need::Imu, false);
        }

        // All-zero accel means the sensor is off (setting 48 not applied yet).
        let imu = f.state.accel != [0; 3];
        if imu {
            r.imu_seen = Some(Instant::now());
        }

        if let Some(c) = r.calib.as_mut() {
            if imu {
                c.add(f.state.gyro, dt);
            }
            let c = *c;
            if c.moved() {
                r.calib = None;
                r.calib_status = CalibStatus::Moved;
                app.state::<DeviceNeeds>().set("gyro-cal", Need::Imu, false);
            } else if c.elapsed >= CALIBRATION_SECS {
                r.calib = None;
                let b = c.bias();
                r.calib_status = CalibStatus::Done { bias_dps: b.map(|v| v * DPS_PER_COUNT) };
                finished = Some(b);
            } else {
                r.calib_status = CalibStatus::Running { progress: c.elapsed / CALIBRATION_SECS };
            }
        }

        let cfg = r.cfg;
        if !cfg.enabled && r.calib.is_none() && r.watch_until.is_none() {
            // Off, not calibrating, readout not polled: nothing to work out. Leave no stale
            // toggle, smoothing or readout behind for when it is switched on again.
            (r.active, r.toggled, r.motion, r.readout, r.screen) = (false, false, Motion::default(), Axes::default(), [0.0; 2]);
            (0, 0, kick)
        } else {
            let active = imu && gate(&mut r.toggled, &cfg, f.prev.buttons, f.state.buttons);
            r.active = active;
            let a = axes(f.state.gyro, cfg.bias);
            let k = 1.0 - (-dt / READOUT_TAU).exp();
            r.readout.yaw += (a.yaw - r.readout.yaw) * k;
            r.readout.pitch += (a.pitch - r.readout.pitch) * k;
            r.readout.roll += (a.roll - r.readout.roll) * k;
            for (shown, s) in r.screen.iter_mut().zip(screen_rates(a, &cfg)) {
                *shown += (s - *shown) * k;
            }
            let (dx, dy) = r.motion.step(a, &cfg, dt, active);
            (dx, dy, kick)
        }
    };

    if kick {
        app.state::<DeviceNeeds>().maintain(f.dev);
    }
    if let Some(b) = finished {
        app.state::<DeviceNeeds>().set("gyro-cal", Need::Imu, false);
        // One small file write when a calibration completes.
        app.state::<JsonStore<GyroCalibration>>().update(|c| *c = GyroCalibration { bias: b, calibrated: true });
        let s = current(app);
        rt.0.lock().unwrap().cfg = Config::from(&s);
    }
    if (dx, dy) != (0, 0) {
        let paused = app
            .try_state::<crate::reader::PcOutput>()
            .is_some_and(|p| {
                use std::sync::atomic::Ordering::Relaxed;
                p.paused.load(Relaxed) || p.game_off.load(Relaxed) || p.studio_front.load(Relaxed)
            });
        if !paused {
            vpad::kbm::mouse_move(dx, dy);
        }
    }
}

// ---------------------------------------------------------------- commands

/// The active profile's settings (with the shared calibration).
#[tauri::command]
pub fn get_gyro_settings(app: AppHandle) -> GyroSettings {
    current(&app)
}

/// Saves everything except the calibration into the active profile (use the calibration
/// commands for that).
#[tauri::command]
pub fn set_gyro_settings(app: AppHandle, settings: GyroSettings) -> GyroSettings {
    let store = app.state::<JsonStore<GyroSettings>>();
    let c = app.state::<JsonStore<GyroCalibration>>().get();
    let s = store.update(|cur| {
        *cur = GyroSettings { bias: c.bias, calibrated: c.calibrated, ..settings.clamped() };
        cur.clone()
    });
    apply_needs(&app, &s);
    let rt = app.state::<GyroState>();
    let mut r = rt.0.lock().unwrap();
    r.cfg = Config::from(&s);
    r.kick = true;
    s
}

/// Starts a 3 s resting measurement; progress shows in `get_gyro_live`.
#[tauri::command]
pub fn start_gyro_calibration(app: AppHandle) {
    app.state::<DeviceNeeds>().set("gyro-cal", Need::Imu, true);
    let rt = app.state::<GyroState>();
    let mut r = rt.0.lock().unwrap();
    r.calib = Some(Calib::new());
    r.calib_status = CalibStatus::Running { progress: 0.0 };
    r.kick = true;
}

#[tauri::command]
pub fn clear_gyro_calibration(app: AppHandle) -> GyroSettings {
    app.state::<JsonStore<GyroCalibration>>().update(|c| *c = GyroCalibration::default());
    let s = current(&app);
    app.state::<DeviceNeeds>().set("gyro-cal", Need::Imu, false);
    let rt = app.state::<GyroState>();
    let mut r = rt.0.lock().unwrap();
    r.cfg = Config::from(&s);
    r.calib = None;
    r.calib_status = CalibStatus::Idle;
    s
}

/// Live readout for the tab. Polling it also keeps motion data switched on for ~1.5 s, so
/// the readout works before the gyro mouse is enabled.
#[tauri::command]
pub fn get_gyro_live(app: AppHandle) -> GyroLive {
    let rt = app.state::<GyroState>();
    let mut r = rt.0.lock().unwrap();
    if r.watch_until.is_none() {
        app.state::<DeviceNeeds>().set("gyro-view", Need::Imu, true);
        r.kick = true;
    }
    r.watch_until = Some(Instant::now() + Duration::from_millis(1500));
    if r.calib.is_some_and(|c| c.n == 0 && c.started.elapsed() > Duration::from_secs(6)) {
        r.calib = None;
        r.calib_status = CalibStatus::NoData;
        app.state::<DeviceNeeds>().set("gyro-cal", Need::Imu, false);
    }
    let sensor = r.imu_seen.is_some_and(|t| t.elapsed() < Duration::from_millis(500));
    GyroLive {
        sensor,
        active: sensor && r.active,
        axes: if sensor { r.readout } else { Axes::default() },
        screen: if sensor { r.screen } else { [0.0; 2] },
        calibration: r.calib_status,
    }
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> Config {
        Config::from(&GyroSettings { enabled: true, deadband_dps: 0.0, smoothing_dps: 0.0, ..Default::default() })
    }
    const DT: f32 = 0.004;

    #[test]
    fn scale_and_axis_mapping() {
        // 16384 counts = 1000 deg/s.
        let a = axes([16384, 0, 0], [0.0; 3]);
        assert!((a.pitch - 1000.0).abs() < 1e-3 && a.yaw == 0.0 && a.roll == 0.0);
        let a = axes([0, 0, 328], [0.0; 3]);
        assert!((a.yaw - 20.02).abs() < 0.01);
        assert_eq!(axes([0, 100, 0], [0.0; 3]).roll, -100.0 * DPS_PER_COUNT);
        // Bias removed.
        assert_eq!(axes([6, 3, -1], [6.0, 3.0, -1.0]), Axes::default());
    }

    #[test]
    fn screen_mapping_and_inverts() {
        let mut c = cfg();
        let a = Axes { yaw: -10.0, pitch: 5.0, roll: 2.0 };
        // Turn right (-yaw) = right; nose up = up (negative y).
        assert_eq!(screen_rates(a, &c), [10.0, -5.0]);
        c.horizontal = Horizontal::Roll;
        assert_eq!(screen_rates(a, &c), [-2.0, -5.0]);
        c.horizontal = Horizontal::Both;
        assert_eq!(screen_rates(a, &c), [8.0, -5.0]);
        c.sign_roll = -1.0;
        assert_eq!(screen_rates(a, &c), [12.0, -5.0]);
        c.sign_x = -1.0;
        c.sign_y = -1.0;
        assert_eq!(screen_rates(a, &c), [-12.0, 5.0]);
    }

    #[test]
    fn soft_deadband() {
        assert_eq!(tighten([3.0, 4.0], 0.0), [3.0, 4.0]);
        assert_eq!(tighten([3.0, 4.0], 5.0), [3.0, 4.0]);
        // Half the threshold -> half the speed, direction kept.
        let v = tighten([1.5, 2.0], 5.0);
        assert!((v[0] - 0.75).abs() < 1e-6 && (v[1] - 1.0).abs() < 1e-6);
        // Continuous at the edge.
        let v = tighten([4.999, 0.0], 5.0);
        assert!((v[0] - 4.999).abs() < 0.01);
    }

    #[test]
    fn smoothing_only_when_slow() {
        // Fast motion passes straight through.
        assert_eq!(Motion::default().smooth([100.0, 0.0], DT, 10.0), [100.0, 0.0]);
        // Slow motion from rest is averaged (lags behind the input).
        let mut m = Motion::default();
        let out = m.smooth([3.0, 0.0], DT, 10.0);
        assert!(out[0] > 0.0 && out[0] < 1.0, "{out:?}");
        // Holding a slow steady rate converges to it.
        let mut last = [0.0; 2];
        for _ in 0..500 {
            last = m.smooth([3.0, 0.0], DT, 10.0);
        }
        assert!((last[0] - 3.0).abs() < 0.01);
        // Disabled.
        assert_eq!(Motion::default().smooth([3.0, 0.0], DT, 0.0), [3.0, 0.0]);
    }

    #[test]
    fn subpixel_accumulation() {
        let mut m = Motion::default();
        let mut total = (0, 0);
        for _ in 0..10 {
            let (x, y) = m.whole([0.25, -0.3]);
            total.0 += x;
            total.1 += y;
        }
        assert_eq!(total, (2, -3));
        assert!((m.rem[0] - 0.5).abs() < 1e-5);
        assert_eq!(Motion::default().whole([0.9, 0.0]), (0, 0));
    }

    #[test]
    fn slow_turn_moves_exactly_and_inactive_resets() {
        // 1 deg/s for 1 s at 32 px/deg = 32 px, though each report is only 0.128 px.
        let mut m = Motion::default();
        let c = cfg();
        let a = Axes { yaw: -1.0, pitch: 0.0, roll: 0.0 };
        let x: i32 = (0..250).map(|_| m.step(a, &c, DT, true).0).sum();
        assert!((31..=32).contains(&x), "{x}");
        // Inactive: nothing is sent and no fraction is left behind.
        m.rem = [0.9, 0.9];
        assert_eq!(m.step(Axes { yaw: -100.0, ..a }, &c, DT, false), (0, 0));
        assert_eq!(m.rem, [0.0, 0.0]);
    }

    #[test]
    fn activation_modes() {
        let mut c = cfg();
        let b = c.button;
        assert_ne!(b, 0);
        let mut t = false;
        // Hold (default).
        assert!(!gate(&mut t, &c, 0, 0));
        assert!(gate(&mut t, &c, 0, b));
        // Always.
        c.activation = Activation::Always;
        assert!(gate(&mut t, &c, 0, 0));
        // Toggle: flips on the press edge only.
        c.activation = Activation::Toggle;
        assert!(gate(&mut t, &c, 0, b));
        assert!(gate(&mut t, &c, b, b));
        assert!(gate(&mut t, &c, b, 0));
        assert!(!gate(&mut t, &c, 0, b));
        assert!(!gate(&mut t, &c, b, 0));
        // Ratchet pauses.
        c.activation = Activation::Always;
        c.ratchet = button_mask("R5");
        assert!(!gate(&mut t, &c, 0, c.ratchet));
        assert!(gate(&mut t, &c, c.ratchet, 0));
        // Disabled wins.
        c.enabled = false;
        assert!(!gate(&mut t, &c, 0, b));
    }

    #[test]
    fn calibration_mean_and_motion_check() {
        let mut k = Calib::new();
        for g in [[-1, 3, 6], [-1, 2, 6], [0, 3, 7], [-2, 4, 5]] {
            k.add(g, 1.0);
        }
        assert_eq!(k.bias(), [-1.0, 3.0, 6.0]);
        assert!(!k.moved());
        k.add([500, 0, 0], 0.004);
        assert!(k.moved());
    }

    #[test]
    fn calibration_is_shared_and_settings_follow_the_profile() {
        let d = crate::store::test_dir("gyro");
        // Old global file: enabled + calibrated.
        let old = GyroSettings { enabled: true, bias: [1.0, -2.0, 3.0], calibrated: true, ..Default::default() };
        std::fs::write(d.join("gyro.json"), serde_json::to_string(&old).unwrap()).unwrap();
        let cal = open_calibration(&d);
        assert_eq!(cal.get(), GyroCalibration { bias: [1.0, -2.0, 3.0], calibrated: true });
        assert!(d.join("gyro_calibration.json").exists());

        let (a, b) = (d.join("profiles/1/gyro.json"), d.join("profiles/2/gyro.json"));
        std::fs::create_dir_all(a.parent().unwrap()).unwrap();
        std::fs::copy(d.join("gyro.json"), &a).unwrap();
        let store = JsonStore::<GyroSettings>::at(a.clone());
        assert!(merged(&store, &cal).enabled);

        // Switch to a profile with no gyro file: defaults, but the calibration is still there.
        store.switch_to(b.clone());
        let s = merged(&store, &cal);
        assert!(!s.enabled && s.calibrated && s.bias == [1.0, -2.0, 3.0]);
        store.update(|v| v.pixels_per_degree = 10.0);
        assert_eq!(JsonStore::<GyroSettings>::read(&b).pixels_per_degree, 10.0);
        assert_eq!(JsonStore::<GyroSettings>::read(&a).pixels_per_degree, 32.0);

        // A new calibration shows up in every profile.
        cal.update(|c| c.bias = [0.5; 3]);
        store.switch_to(a);
        assert_eq!(merged(&store, &cal).bias, [0.5; 3]);
        assert_eq!(summary(&b), vec!["Gyro off".to_string()]);
        assert_eq!(summary(&store.path()), vec!["Gyro on".to_string()]);

        // Second start: the calibration file wins over the old global file.
        drop(cal);
        assert_eq!(open_calibration(&d).get().bias, [0.5; 3]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn settings_clamp_and_parse() {
        let s = GyroSettings {
            pixels_per_degree: f32::NAN,
            activation_button: "Nope".into(),
            ratchet_button: Some("Bogus".into()),
            ..Default::default()
        }
        .clamped();
        assert_eq!(s.pixels_per_degree, 32.0);
        assert_eq!(s.activation_button, "RightStickTouch");
        assert_eq!(s.ratchet_button, None);
        let j: GyroSettings =
            serde_json::from_str(r#"{"enabled":true,"activation":"toggle","horizontal":"both"}"#).unwrap();
        assert!(j.enabled && j.activation == Activation::Toggle && j.horizontal == Horizontal::Both);
        assert_eq!(j.pixels_per_degree, 32.0);
    }
}
