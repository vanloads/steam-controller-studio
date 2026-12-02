//! Stick & trigger tuning for the virtual controller: calibration, dead zones, response curves,
//! sensitivity, invert, and trigger modes (normal / hair trigger / digital).
//!
//! The maths are pure functions ([`process_stick`], [`process_trigger`], [`tune()`]).
//! `pad::build_pad_state` calls [`apply`] every loop, then [`record_pad`] with what it sent.
//! The settings in effect, the hair-trigger latches and the latest raw + output values (for
//! the UI's live preview, [`get_tuning_live`]) live in one static behind one lock, so each
//! of those calls locks once.
//!
//! Settings are per profile (`profiles/<n>/tuning.json`, see `profiles::follow`), except the
//! stick calibration (`StickTuning.cal`): that measures this controller's sticks, so it is
//! kept once in `tuning_calibration.json` and filled into every profile's settings. The first
//! start imports it from the old global `tuning.json`.

use super::profiles::{self, Follower};
use crate::store::JsonStore;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};
use triton_hid::state::State;

// ---------------------------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------------------------

crate::store::with_defaults! {
/// Raw centre and travel limits of one stick, as measured by the calibration wizard.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct StickCal {
    pub center_x: i16 = 0,
    pub center_y: i16 = 0,
    pub min_x: i16 = i16::MIN,
    pub max_x: i16 = i16::MAX,
    pub min_y: i16 = i16::MIN,
    pub max_y: i16 = i16::MAX,
}
}

/// Smallest accepted distance (raw units) between the centre and a measured edge.
const MIN_CAL_SPAN: i32 = 4000;

impl StickCal {
    fn sanitize(&mut self) {
        let d = Self::default();
        let ok = |c: i16, lo: i16, hi: i16| hi as i32 - c as i32 >= MIN_CAL_SPAN && c as i32 - lo as i32 >= MIN_CAL_SPAN;
        if !ok(self.center_x, self.min_x, self.max_x) {
            (self.center_x, self.min_x, self.max_x) = (d.center_x, d.min_x, d.max_x);
        }
        if !ok(self.center_y, self.min_y, self.max_y) {
            (self.center_y, self.min_y, self.max_y) = (d.center_y, d.min_y, d.max_y);
        }
    }
}

crate::store::with_defaults! {
/// One stick. All distances are fractions of full deflection (0..1).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct StickTuning {
    /// Radial dead zone: closer to the centre than this reads as centred.
    pub dead_zone: f32 = 0.08,
    /// Output jumps to at least this as soon as the stick leaves the dead zone
    /// (cancels a game's own dead zone).
    pub anti_dead_zone: f32 = 0.0,
    /// The outermost part of the travel that already counts as full (saturation).
    pub outer_dead_zone: f32 = 0.03,
    /// Response curve exponent: 1 = linear, >1 = finer control near the centre,
    /// <1 = faster start.
    pub curve: f32 = 1.0,
    /// Multiplier after the curve; above 1 reaches full sooner.
    pub sensitivity: f32 = 1.0,
    pub invert_x: bool = false,
    pub invert_y: bool = false,
    pub cal: StickCal = StickCal::default(),
}
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum TriggerMode {
    /// Analog, shaped by start / end / curve.
    #[default]
    Normal,
    /// Full as soon as it moves `hair_step` deeper; off as soon as it lets up `hair_step`.
    Hair,
    /// Only 0 or full, switching at `threshold`.
    Digital,
}

crate::store::with_defaults! {
/// One trigger. Positions are fractions of full travel (0..1).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TriggerTuning {
    pub mode: TriggerMode = TriggerMode::Normal,
    /// Dead zone at the top: pulls lighter than this are ignored.
    pub start: f32 = 0.02,
    /// Full-press point: pulled this far already counts as fully pressed.
    pub end: f32 = 1.0,
    /// Exponent, as for sticks.
    pub curve: f32 = 1.0,
    /// Digital mode: on/off point.
    pub threshold: f32 = 0.5,
    /// Hair-trigger mode: how far it must move (in or out) to switch.
    pub hair_step: f32 = 0.05,
}
}

crate::store::with_defaults! {
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Tuning {
    /// Off = sticks and triggers pass through untouched.
    pub enabled: bool = true,
    pub left_stick: StickTuning = StickTuning::default(),
    pub right_stick: StickTuning = StickTuning::default(),
    pub left_trigger: TriggerTuning = TriggerTuning::default(),
    pub right_trigger: TriggerTuning = TriggerTuning::default(),
}
}

fn clampf(v: f32, lo: f32, hi: f32, fallback: f32) -> f32 {
    if v.is_finite() { v.clamp(lo, hi) } else { fallback }
}

impl StickTuning {
    pub fn sanitize(&mut self) {
        let d = Self::default();
        self.dead_zone = clampf(self.dead_zone, 0.0, 0.5, d.dead_zone);
        self.anti_dead_zone = clampf(self.anti_dead_zone, 0.0, 0.5, d.anti_dead_zone);
        self.outer_dead_zone = clampf(self.outer_dead_zone, 0.0, 0.3, d.outer_dead_zone);
        self.curve = clampf(self.curve, 0.2, 5.0, d.curve);
        self.sensitivity = clampf(self.sensitivity, 0.1, 3.0, d.sensitivity);
        self.cal.sanitize();
    }
}

impl TriggerTuning {
    pub fn sanitize(&mut self) {
        let d = Self::default();
        self.start = clampf(self.start, 0.0, 0.9, d.start);
        self.end = clampf(self.end, self.start + 0.05, 1.0, 1.0);
        self.curve = clampf(self.curve, 0.2, 5.0, d.curve);
        self.threshold = clampf(self.threshold, 0.02, 0.98, d.threshold);
        self.hair_step = clampf(self.hair_step, 0.01, 0.5, d.hair_step);
    }
}

impl Tuning {
    pub fn sanitize(&mut self) {
        self.left_stick.sanitize();
        self.right_stick.sanitize();
        self.left_trigger.sanitize();
        self.right_trigger.sanitize();
    }
}

// ---------------------------------------------------------------------------------------------
// Maths
// ---------------------------------------------------------------------------------------------

/// Raw axis to -1..=1 around the calibrated centre (each side scaled to its own measured edge).
pub fn calibrate_axis(v: i16, center: i16, lo: i16, hi: i16) -> f32 {
    let d = v as f32 - center as f32;
    let span = if d >= 0.0 { hi as f32 - center as f32 } else { center as f32 - lo as f32 };
    if span <= 0.0 { 0.0 } else { (d / span).clamp(-1.0, 1.0) }
}

/// -1..=1 to a pad axis value: +1 reaches 32767, -1 reaches -32768.
pub fn to_axis(v: f32) -> i16 {
    if !v.is_finite() {
        return 0;
    }
    let s = if v >= 0.0 { v * 32767.0 } else { v * 32768.0 };
    s.round().clamp(-32768.0, 32767.0) as i16
}

/// Distance from centre (0..1) to output distance (0..1): rescale between the dead zones,
/// curve, sensitivity, then anti-dead-zone.
pub fn shape_magnitude(t: &StickTuning, m: f32) -> f32 {
    let inner = t.dead_zone;
    let outer = (1.0 - t.outer_dead_zone).max(inner + 0.05);
    if m > inner {
        let x = ((m - inner) / (outer - inner)).clamp(0.0, 1.0);
        let x = (x.powf(t.curve) * t.sensitivity).min(1.0);
        if x > 0.0 {
            return t.anti_dead_zone + (1.0 - t.anti_dead_zone) * x;
        }
    }
    0.0 // inside the dead zone, or a NaN somewhere
}

/// Full stick pipeline: calibrate → radial dead zone + outer saturation → curve →
/// sensitivity → anti-dead-zone → invert. Direction is kept; only the distance is reshaped.
pub fn process_stick(t: &StickTuning, x: i16, y: i16) -> (i16, i16) {
    let c = &t.cal;
    let nx = calibrate_axis(x, c.center_x, c.min_x, c.max_x);
    let ny = calibrate_axis(y, c.center_y, c.min_y, c.max_y);
    let m = nx.hypot(ny);
    let out = shape_magnitude(t, m.min(1.0));
    if out > 0.0 && m > 0.0 {
        let sign = |invert: bool| if invert { -out } else { out };
        (to_axis(nx / m * sign(t.invert_x)), to_axis(ny / m * sign(t.invert_y)))
    } else {
        (0, 0)
    }
}

/// Per-trigger memory for hair-trigger and digital modes.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TriggerLatch {
    pub pressed: bool,
    /// Hair trigger: deepest point while pressed, shallowest while released.
    pub anchor: f32,
}

/// Hysteresis for digital mode so it doesn't flicker at the threshold.
const DIGITAL_HYSTERESIS: f32 = 0.03;

/// Raw trigger (0..=32767) to the pad trigger (also 0..=32767, full resolution).
pub fn process_trigger(t: &TriggerTuning, raw: i16, latch: &mut TriggerLatch) -> i16 {
    let v = raw.max(0) as f32 / 32767.0;
    match t.mode {
        TriggerMode::Normal => {
            *latch = TriggerLatch::default();
            let span = (t.end - t.start).max(0.01);
            let x = ((v - t.start) / span).clamp(0.0, 1.0).powf(t.curve);
            (x * 32767.0).round().clamp(0.0, 32767.0) as i16
        }
        TriggerMode::Digital => {
            latch.pressed = if latch.pressed { v > t.threshold - DIGITAL_HYSTERESIS } else { v >= t.threshold };
            if latch.pressed { TRIGGER_MAX } else { 0 }
        }
        TriggerMode::Hair => {
            if v <= t.start {
                *latch = TriggerLatch { pressed: false, anchor: v };
            } else if v >= t.end {
                *latch = TriggerLatch { pressed: true, anchor: v };
            } else if latch.pressed {
                latch.anchor = latch.anchor.max(v);
                if v <= latch.anchor - t.hair_step {
                    *latch = TriggerLatch { pressed: false, anchor: v };
                }
            } else {
                latch.anchor = latch.anchor.min(v);
                if v >= latch.anchor + t.hair_step {
                    *latch = TriggerLatch { pressed: true, anchor: v };
                }
            }
            if latch.pressed { TRIGGER_MAX } else { 0 }
        }
    }
}

/// A fully pressed trigger.
pub const TRIGGER_MAX: i16 = 32767;

// ---------------------------------------------------------------------------------------------
// Live state (shared with pad::build_pad_state)
// ---------------------------------------------------------------------------------------------

/// What the reader thread and the commands share, under one lock.
#[derive(Default)]
struct Live {
    tuning: Tuning,
    /// Trigger latches for the real virtual pad and for the preview (pad off).
    pad_latch: [TriggerLatch; 2],
    preview_latch: [TriggerLatch; 2],
    last: Option<LiveView>,
}

static LIVE: LazyLock<Mutex<Live>> = LazyLock::new(Default::default);

/// Sticks (full i16 range) and triggers (0..=32767) of one report: raw, tuned, or as sent.
#[derive(Debug, Clone, Copy, Default, Serialize, PartialEq)]
pub struct Axes {
    pub lx: i16,
    pub ly: i16,
    pub rx: i16,
    pub ry: i16,
    pub lt: i16,
    pub rt: i16,
}

impl Axes {
    fn raw(st: &State) -> Self {
        Self { lx: st.left_x, ly: st.left_y, rx: st.right_x, ry: st.right_y, lt: st.trigger_left, rt: st.trigger_right }
    }
}

/// Latest raw input and what the pad got, for the UI's live preview.
#[derive(Clone, Copy, Serialize)]
pub struct LiveView {
    pub raw: Axes,
    pub out: Axes,
    /// True when `out` is what the virtual controller really got (remaps included);
    /// false for a preview computed while the pad is off.
    pub from_pad: bool,
    /// Left / right stick output came from a trackpad in Joystick mode this report (not the
    /// physical stick).
    pub trackpad: [bool; 2],
    pub age_ms: u64,
    #[serde(skip)]
    at: Instant,
}

/// The whole pipeline for one frame with explicit settings and latches (pure).
pub fn tune(t: &Tuning, st: &State, latch: &mut [TriggerLatch; 2]) -> Axes {
    if !t.enabled {
        // Untouched, except that negative trigger noise is clamped.
        return Axes { lt: st.trigger_left.max(0), rt: st.trigger_right.max(0), ..Axes::raw(st) };
    }
    let (lx, ly) = process_stick(&t.left_stick, st.left_x, st.left_y);
    let (rx, ry) = process_stick(&t.right_stick, st.right_x, st.right_y);
    let lt = process_trigger(&t.left_trigger, st.trigger_left, &mut latch[0]);
    let rt = process_trigger(&t.right_trigger, st.trigger_right, &mut latch[1]);
    Axes { lx, ly, rx, ry, lt, rt }
}

/// Called by `pad::build_pad_state` every loop: tunes with the current settings.
pub fn apply(st: &State) -> Axes {
    let l = &mut *LIVE.lock().unwrap();
    tune(&l.tuning, st, &mut l.pad_latch)
}

/// Called by `pad::build_pad_state` with what was finally sent (after remaps and trackpad
/// joysticks; `trackpad` says which stick a trackpad drove this report).
pub fn record_pad(st: &State, out: &crate::gamepad::PadState, trackpad: [bool; 2]) {
    let [lx, ly] = out.left_stick;
    let [rx, ry] = out.right_stick;
    let out = Axes { lx, ly, rx, ry, lt: out.left_trigger, rt: out.right_trigger };
    LIVE.lock().unwrap().last = Some(LiveView { raw: Axes::raw(st), out, from_pad: true, trackpad, age_ms: 0, at: Instant::now() });
}

/// While the pad is on, `record_pad` keeps the snapshot fresh; `on_frame` only fills in
/// when it hasn't for this long (pad off), so the preview works either way.
const PAD_FRESH: Duration = Duration::from_millis(100);

/// Reader-thread hook (every state report): keeps a preview of the tuned output when the
/// virtual pad is off.
pub fn on_frame(_app: &AppHandle, f: &super::Frame) {
    let l = &mut *LIVE.lock().unwrap();
    if matches!(l.last, Some(s) if s.from_pad && s.at.elapsed() < PAD_FRESH) {
        return;
    }
    let out = tune(&l.tuning, f.state, &mut l.preview_latch);
    l.last = Some(LiveView { raw: Axes::raw(f.state), out, from_pad: false, trackpad: [false; 2], age_ms: 0, at: Instant::now() });
}

fn install(t: Tuning) {
    let mut l = LIVE.lock().unwrap();
    (l.tuning, l.pad_latch, l.preview_latch) = (t, Default::default(), Default::default());
}

// ---------------------------------------------------------------------------------------------
// Tauri side
// ---------------------------------------------------------------------------------------------

/// Stick calibration, shared by all profiles (`tuning_calibration.json`).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct StickCals {
    pub left_stick: StickCal,
    pub right_stick: StickCal,
}

/// Opens `<dir>/tuning_calibration.json`; the first time, takes the calibration from the old
/// global `<dir>/tuning.json` (left as it was).
fn open_calibration(dir: &Path) -> JsonStore<StickCals> {
    crate::store::open_with_import(dir, "tuning_calibration.json", "tuning.json", |t: Tuning| {
        let c = StickCals { left_stick: t.left_stick.cal, right_stick: t.right_stick.cal };
        (c != StickCals::default()).then_some(c)
    })
}

/// Profile settings with the shared calibration filled in, cleaned up.
fn merged(mut t: Tuning, cal: &JsonStore<StickCals>) -> Tuning {
    let c = cal.get();
    t.left_stick.cal = c.left_stick;
    t.right_stick.cal = c.right_stick;
    t.sanitize();
    t
}

/// Saves `t` (already sanitized): calibration to the shared file (only when it changed),
/// everything to the active profile's file.
fn save(file: &JsonStore<Tuning>, cal: &JsonStore<StickCals>, t: Tuning) {
    let c = StickCals { left_stick: t.left_stick.cal, right_stick: t.right_stick.cal };
    if cal.get() != c {
        cal.update(|v| *v = c);
    }
    file.update(|v| *v = t);
}

/// Profiles-tab lines for one profile's `tuning.json` (nothing when it's all default).
fn summary(path: &Path) -> Vec<String> {
    let t: Tuning = JsonStore::read(path);
    if !t.enabled {
        return vec!["Stick and trigger tuning off".into()];
    }
    let d = Tuning::default();
    let feel = |s: StickTuning| StickTuning { cal: StickCal::default(), ..s };
    let mut out = Vec::new();
    if feel(t.left_stick) != d.left_stick || feel(t.right_stick) != d.right_stick {
        out.push("Custom stick feel".into());
    }
    let mut custom_trigger = false;
    for (name, tr) in [("Left trigger", t.left_trigger), ("Right trigger", t.right_trigger)] {
        match tr.mode {
            TriggerMode::Hair => out.push(format!("{name}: hair trigger")),
            TriggerMode::Digital => out.push(format!("{name}: on or off")),
            TriggerMode::Normal => custom_trigger |= tr != d.left_trigger,
        }
    }
    if custom_trigger {
        out.push("Custom trigger feel".into());
    }
    out
}

/// Profile switched: load and apply the new profile's settings now.
fn reload(app: &AppHandle) {
    let (Some(file), Some(cal)) = (app.try_state::<JsonStore<Tuning>>(), app.try_state::<JsonStore<StickCals>>()) else {
        return;
    };
    install(merged(file.switch_to(profiles::settings_path(app, "tuning")), &cal));
}

pub fn setup(app: &AppHandle) -> anyhow::Result<()> {
    let cal = open_calibration(&app.path().app_config_dir()?);
    let store = JsonStore::<Tuning>::at(profiles::follow(app, Follower { name: "tuning", reload, summary })?);
    install(merged(store.get(), &cal));
    app.manage(store);
    app.manage(cal);
    Ok(())
}

#[tauri::command]
pub fn get_tuning() -> Tuning {
    LIVE.lock().unwrap().tuning
}

#[tauri::command]
pub fn get_tuning_defaults() -> Tuning {
    Tuning::default()
}

/// Saves (into the active profile; stick calibration into the shared file) and applies new
/// settings; returns them as cleaned up (ranges clamped, a bad calibration dropped).
#[tauri::command]
pub fn set_tuning(file: tauri::State<JsonStore<Tuning>>, cal: tauri::State<JsonStore<StickCals>>, mut tuning: Tuning) -> Tuning {
    tuning.sanitize();
    save(&file, &cal, tuning);
    install(tuning);
    tuning
}

/// Latest raw input and tuned output, or None if nothing arrived in the last half second.
#[tauri::command]
pub fn get_tuning_live() -> Option<LiveView> {
    let mut s = LIVE.lock().unwrap().last?;
    s.age_ms = s.at.elapsed().as_millis() as u64;
    (s.age_ms < 500).then_some(s)
}

// ---------------------------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn stick() -> StickTuning {
        StickTuning::default()
    }

    #[test]
    fn centre_stays_zero() {
        for t in [stick(), StickTuning { anti_dead_zone: 0.3, curve: 0.5, sensitivity: 2.0, ..stick() }] {
            assert_eq!(process_stick(&t, 0, 0), (0, 0));
            assert_eq!(process_stick(&t, 300, -400), (0, 0)); // noise inside the dead zone
        }
        // Even with no dead zone at all.
        let t = StickTuning { dead_zone: 0.0, ..stick() };
        assert_eq!(process_stick(&t, 0, 0), (0, 0));
    }

    #[test]
    fn full_deflection_reaches_full_scale() {
        let t = stick();
        assert_eq!(process_stick(&t, i16::MAX, 0), (32767, 0));
        assert_eq!(process_stick(&t, i16::MIN, 0), (-32768, 0));
        assert_eq!(process_stick(&t, 0, i16::MAX), (0, 32767));
        assert_eq!(process_stick(&t, 0, i16::MIN), (0, -32768));
        // Within the outer dead zone already counts as full.
        assert_eq!(process_stick(&t, 32000, 0), (32767, 0));
        // Square corner: clamped to the circle, no overflow.
        let (x, y) = process_stick(&t, i16::MAX, i16::MAX);
        assert!((x - 23170).abs() < 3 && (y - 23170).abs() < 3, "{x} {y}");
        let (x, y) = process_stick(&t, i16::MIN, i16::MIN);
        assert!(x < -23000 && y < -23000);
    }

    #[test]
    fn monotonic_along_axis() {
        for t in [
            stick(),
            StickTuning { curve: 2.0, anti_dead_zone: 0.2, ..stick() },
            StickTuning { curve: 0.5, sensitivity: 1.5, dead_zone: 0.0, outer_dead_zone: 0.0, ..stick() },
        ] {
            let mut prev = i16::MIN;
            for raw in (i16::MIN as i32..=i16::MAX as i32).step_by(97) {
                let (x, y) = process_stick(&t, raw as i16, 0);
                assert_eq!(y, 0);
                assert!(x >= prev, "not monotonic at {raw}: {x} < {prev}");
                prev = x;
            }
        }
    }

    #[test]
    fn dead_zone_and_anti_dead_zone() {
        let t = stick(); // 8 %
        assert_eq!(process_stick(&t, -1000, 0), (0, 0));
        assert_eq!(process_stick(&t, (0.07 * 32767.0) as i16, 0), (0, 0));
        assert!(process_stick(&t, (0.09 * 32767.0) as i16, 0).0 > 0);
        // Anti-dead-zone: just outside the dead zone already outputs ~25 %.
        let t = StickTuning { anti_dead_zone: 0.25, ..stick() };
        let (x, _) = process_stick(&t, (0.081 * 32767.0) as i16, 0);
        assert!((x as f32 / 32767.0 - 0.25).abs() < 0.01, "{x}");
    }

    #[test]
    fn curve_shapes_mid_travel() {
        let mid = |curve| {
            let t = StickTuning { dead_zone: 0.0, outer_dead_zone: 0.0, curve, ..stick() };
            process_stick(&t, 16384, 0).0
        };
        assert!((mid(1.0) - 16384).abs() < 3);
        assert!(mid(2.0) < 8500); // smooth: finer near centre
        assert!(mid(0.5) > 23000); // aggressive
    }

    #[test]
    fn invert_and_direction() {
        let t = StickTuning { invert_y: true, ..stick() };
        assert_eq!(process_stick(&t, 0, 32767), (0, -32768));
        let t = StickTuning { invert_x: true, ..stick() };
        assert_eq!(process_stick(&t, i16::MIN, 0), (32767, 0));
        // Direction preserved through the radial maths.
        let (x, y) = process_stick(&stick(), 20000, -10000);
        assert!(x > 0 && y < 0 && (x as f32 / -y as f32 - 2.0).abs() < 0.01);
    }

    #[test]
    fn calibration_offsets_and_range() {
        let cal = StickCal { center_x: 1500, center_y: -800, min_x: -30000, max_x: 28000, min_y: -31000, max_y: 30000 };
        let t = StickTuning { cal, ..stick() };
        assert_eq!(process_stick(&t, 1500, -800), (0, 0));
        assert_eq!(process_stick(&t, 28000, -800), (32767, 0));
        assert_eq!(process_stick(&t, -30000, -800), (-32768, 0));
        assert_eq!(process_stick(&t, 1500, 30000), (0, 32767));
        // Beyond the measured edge: still full, no overflow.
        assert_eq!(process_stick(&t, i16::MAX, -800), (32767, 0));
        // A bogus calibration (edge on the wrong side) is dropped by sanitize.
        let mut bad = StickTuning { cal: StickCal { center_x: 0, min_x: 10, max_x: 20, ..cal }, ..stick() };
        bad.sanitize();
        assert_eq!(bad.cal.min_x, i16::MIN);
        assert_eq!(bad.cal.max_x, i16::MAX);
        assert_eq!(bad.cal.center_y, -800); // the good axis is kept
    }

    #[test]
    fn i16_extremes_never_panic() {
        let cals = [
            StickCal::default(),
            StickCal { center_x: i16::MAX, center_y: i16::MIN, ..StickCal::default() }, // unsanitized
            StickCal { center_x: 0, min_x: 0, max_x: 0, ..StickCal::default() },
        ];
        for cal in cals {
            for t in [
                StickTuning { cal, ..stick() },
                StickTuning { cal, dead_zone: 0.0, outer_dead_zone: 0.0, sensitivity: 3.0, anti_dead_zone: 0.5, ..stick() },
                StickTuning { cal, curve: f32::NAN, dead_zone: f32::NAN, ..stick() },
                StickTuning { cal, curve: f32::NAN, ..stick() },
            ] {
                for &a in &[i16::MIN, -1, 0, 1, i16::MAX] {
                    for &b in &[i16::MIN, 0, i16::MAX] {
                        let _ = process_stick(&t, a, b);
                    }
                }
            }
        }
        assert_eq!(to_axis(-1.0), -32768);
        assert_eq!(to_axis(1.0), 32767);
        assert_eq!(to_axis(5.0), 32767);
        assert_eq!(to_axis(f32::NAN), 0);
    }

    #[test]
    fn sanitize_clamps_everything() {
        let mut t = Tuning::default();
        t.left_stick.dead_zone = 9.0;
        t.left_stick.curve = f32::NAN;
        t.right_trigger.start = 0.8;
        t.right_trigger.end = 0.1;
        t.sanitize();
        assert_eq!(t.left_stick.dead_zone, 0.5);
        assert_eq!(t.left_stick.curve, 1.0);
        assert!(t.right_trigger.end > t.right_trigger.start);
    }

    fn trig(mode: TriggerMode) -> TriggerTuning {
        TriggerTuning { mode, ..TriggerTuning::default() }
    }

    fn raw(f: f32) -> i16 {
        (f * 32767.0) as i16
    }

    #[test]
    fn normal_trigger_range() {
        let t = trig(TriggerMode::Normal);
        let mut l = TriggerLatch::default();
        assert_eq!(process_trigger(&t, 0, &mut l), 0);
        assert_eq!(process_trigger(&t, i16::MIN, &mut l), 0);
        assert_eq!(process_trigger(&t, raw(0.01), &mut l), 0); // inside the start dead zone
        assert_eq!(process_trigger(&t, i16::MAX, &mut l), 32767);
        let mut prev = 0;
        for r in (0..=32767).step_by(50) {
            let o = process_trigger(&t, r as i16, &mut l);
            assert!(o >= prev);
            prev = o;
        }
        // Early full-press point.
        let t = TriggerTuning { end: 0.6, ..t };
        assert_eq!(process_trigger(&t, raw(0.61), &mut l), 32767);
        assert!(process_trigger(&t, raw(0.3), &mut l) < 32767);
    }

    #[test]
    fn digital_trigger_with_hysteresis() {
        let t = trig(TriggerMode::Digital); // threshold 0.5
        let mut l = TriggerLatch::default();
        assert_eq!(process_trigger(&t, raw(0.49), &mut l), 0);
        assert_eq!(process_trigger(&t, raw(0.51), &mut l), 32767);
        assert_eq!(process_trigger(&t, raw(0.49), &mut l), 32767); // within hysteresis
        assert_eq!(process_trigger(&t, raw(0.45), &mut l), 0);
        assert_eq!(process_trigger(&t, raw(0.49), &mut l), 0);
    }

    #[test]
    fn hair_trigger_hysteresis() {
        let t = trig(TriggerMode::Hair); // start 0.02, step 0.05
        let mut l = TriggerLatch::default();
        let mut f = |v: f32| process_trigger(&t, raw(v), &mut l);
        assert_eq!(f(0.0), 0);
        assert_eq!(f(0.04), 0); // moved, but less than one step
        assert_eq!(f(0.08), 32767); // a small press = full
        assert_eq!(f(0.30), 32767);
        assert_eq!(f(0.27), 32767); // small wobble back: still held
        assert_eq!(f(0.24), 0); // let up one step from the deepest point: released
        assert_eq!(f(0.22), 0);
        assert_eq!(f(0.25), 0); // not yet one step deeper than the shallowest point
        assert_eq!(f(0.28), 32767); // pressed again without going back to the top
        assert_eq!(f(0.01), 0); // fully released
        assert_eq!(f(1.0), 32767); // bottomed out
        assert_eq!(f(0.98), 32767);
    }

    #[test]
    fn disabled_passes_through() {
        let t = Tuning { enabled: false, ..Tuning::default() };
        let st = State { left_x: -1000, right_y: 5, trigger_left: 32767, ..Default::default() };
        let o = tune(&t, &st, &mut Default::default());
        assert_eq!((o.lx, o.ry, o.lt), (-1000, 5, 32767));
    }

    #[test]
    fn per_profile_settings_with_shared_stick_calibration() {
        let d = crate::store::test_dir("tuning");
        let cal1 = StickCal { center_x: 900, center_y: -700, min_x: -31000, max_x: 30000, min_y: -30000, max_y: 31000 };
        let mut old = Tuning::default();
        old.left_stick.cal = cal1;
        old.left_stick.dead_zone = 0.2;
        std::fs::write(d.join("tuning.json"), serde_json::to_string(&old).unwrap()).unwrap();

        // Migration: calibration taken from the old global file.
        let cal = open_calibration(&d);
        assert_eq!(cal.get().left_stick, cal1);
        assert_eq!(cal.get().right_stick, StickCal::default());

        let (a, b) = (d.join("profiles/1/tuning.json"), d.join("profiles/2/tuning.json"));
        std::fs::create_dir_all(a.parent().unwrap()).unwrap();
        std::fs::copy(d.join("tuning.json"), &a).unwrap();
        let file = JsonStore::<Tuning>::at(a.clone());
        assert_eq!(merged(file.get(), &cal).left_stick.dead_zone, 0.2);

        // Other profile: default feel, same calibration.
        let t = merged(file.switch_to(b.clone()), &cal);
        assert_eq!(t.left_stick.dead_zone, 0.08);
        assert_eq!(t.left_stick.cal, cal1);

        // Recalibrating in profile 2 reaches profile 1; the feel stays per profile.
        let mut t2 = t;
        t2.right_trigger.mode = TriggerMode::Hair;
        t2.right_stick.cal.center_x = 1234;
        t2.sanitize();
        save(&file, &cal, t2);
        let t1 = merged(file.switch_to(a.clone()), &cal);
        assert_eq!(t1.right_stick.cal.center_x, 1234);
        assert_eq!(t1.right_trigger.mode, TriggerMode::Normal);
        assert_eq!(t1.left_stick.dead_zone, 0.2);

        assert_eq!(summary(&a), vec!["Custom stick feel".to_string()]);
        assert_eq!(summary(&b), vec!["Right trigger: hair trigger".to_string()]);
        assert!(summary(&d.join("profiles/3/tuning.json")).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn old_settings_files_load_with_defaults() {
        let t: Tuning = serde_json::from_str(r#"{"left_stick":{"dead_zone":0.2},"right_trigger":{"mode":"hair"}}"#).unwrap();
        assert_eq!(t.left_stick.dead_zone, 0.2);
        assert_eq!(t.left_stick.curve, 1.0);
        assert_eq!(t.right_trigger.mode, TriggerMode::Hair);
        assert!(t.enabled);
    }
}
