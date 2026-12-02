//! Controller orientation for the 3D view: gyro + accelerometer fused with a Mahony filter, so
//! the on-screen controller turns and tilts exactly like the one in your hands.
//!
//! Sensor frame (= model frame, see gyro.rs): +X right, +Y toward the bumpers, +Z out of the face.
//! Flat on a table face up, the accelerometer reads +1 g on Z (16384 counts per g). Gravity fixes
//! pitch and roll; turning left and right (yaw around gravity) has no reference, so it can drift
//! slowly. The UI's "recentre" takes the current pose as straight-ahead.
//!
//! The quaternion (w, x, y, z) rotates sensor vectors into a world frame with +Z up. It's
//! published at most every 15 ms, rounded to 1/4096, so `controller` events stay quiet at rest.
//!
//! Rest detection (for the 3D view's motion modes): `Rest` watches the gyro
//! jitter. A controller lying on something reads ~1 count of noise (0.06 deg/s); hands never get
//! that quiet. While it rests the filter stops integrating the gyro (no yaw creep on the table),
//! and the leftover gyro offset is learned, so yaw drifts less once it is picked up again.
//! Published as `Pose { q, still, flat }`.
//!
//! Owns `PoseState`. Tracking is off until the 3D view asks ([`set_pose_tracking`]); until then
//! [`on_frame`] does no maths and the IMU is not requested. The gyro bias comes from gyro.rs.
use super::{DeviceNeeds, Frame, Need};
use serde::Serialize;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

const ACCEL_PER_G: f32 = 16384.0;
/// How strongly gravity pulls tilt back (1/s). Higher = less drift, more accelerometer jitter.
const KP: f32 = 1.5;
/// Ignore the accelerometer while it reads far from 1 g (shaking, fast swings).
const G_TOLERANCE: f32 = 0.2;
const PUBLISH_EVERY: Duration = Duration::from_millis(15);

/// Rest detector time constant for the running mean and jitter (s).
const REST_TAU: f32 = 0.15;
/// Quiet enough to be lying on something: gyro jitter (rms deg/s around its running mean)...
const STILL_JITTER_DPS: f32 = 0.35;
/// ...not turning steadily (deg/s after the learned offset; leaves room for an uncalibrated bias)...
const STILL_MEAN_DPS: f32 = 4.0;
/// ...and the accelerometer not shaking (rms g change between samples).
const STILL_ACCEL_G: f32 = 0.006;
/// Quiet for this long (s) before it counts as resting.
const STILL_AFTER: f32 = 0.4;
/// One sample this far off the running mean ends the rest at once (a pickup): deg/s and g.
const WAKE_DPS: f32 = 2.5;
const WAKE_G: f32 = 0.03;
/// Learn the leftover gyro offset after resting this long (s), with this time constant (s).
const LEARN_AFTER: f32 = 1.0;
const LEARN_TAU: f32 = 2.0;
const MAX_RESIDUAL_DPS: f32 = 5.0;
/// Face within this angle of straight up or down counts as lying flat.
const FLAT_DEG: f32 = 25.0;

fn norm(v: [f32; 3]) -> f32 {
    v.iter().map(|x| x * x).sum::<f32>().sqrt()
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quat(pub [f32; 4]); // w, x, y, z

impl Quat {
    pub const IDENTITY: Quat = Quat([1.0, 0.0, 0.0, 0.0]);
    fn mul(self, o: Quat) -> Quat {
        let [a1, b1, c1, d1] = self.0;
        let [a2, b2, c2, d2] = o.0;
        Quat([
            a1 * a2 - b1 * b2 - c1 * c2 - d1 * d2,
            a1 * b2 + b1 * a2 + c1 * d2 - d1 * c2,
            a1 * c2 - b1 * d2 + c1 * a2 + d1 * b2,
            a1 * d2 + b1 * c2 - c1 * b2 + d1 * a2,
        ])
    }
    fn normalized(self) -> Quat {
        let n = self.0.iter().map(|v| v * v).sum::<f32>().sqrt();
        if n < 1e-9 { Quat::IDENTITY } else { Quat(self.0.map(|v| v / n)) }
    }
    /// World up (+Z) expressed in the sensor frame: third row of the rotation matrix.
    fn up_in_body(self) -> [f32; 3] {
        let [w, x, y, z] = self.0;
        [2.0 * (x * z - w * y), 2.0 * (y * z + w * x), w * w - x * x - y * y + z * z]
    }
    /// Shortest rotation taking sensor vector `a` to world up: the starting pose.
    fn from_gravity(a: [f32; 3]) -> Quat {
        let n = norm(a).max(1e-6);
        let [x, y, z] = a.map(|v| v / n);
        // axis = a x up, angle = acos(a . up)
        let (ax, ay) = (y, -x);
        let w = 1.0 + z;
        if w < 1e-6 { return Quat([0.0, 1.0, 0.0, 0.0]); } // upside down
        Quat([w, ax, ay, 0.0]).normalized()
    }
}

/// Mahony complementary filter (no integral term: gyro bias comes from the gyro calibration).
#[derive(Debug, Clone, Copy)]
pub struct Filter {
    pub q: Quat,
    started: bool,
}

impl Default for Filter {
    fn default() -> Self { Self { q: Quat::IDENTITY, started: false } }
}

impl Filter {
    /// `gyro` in rad/s, `accel` in g, both in the sensor frame.
    pub fn step(&mut self, gyro: [f32; 3], accel: [f32; 3], dt: f32) {
        let an = norm(accel);
        if !self.started {
            if (an - 1.0).abs() > G_TOLERANCE { return; }
            self.q = Quat::from_gravity(accel);
            self.started = true;
            return;
        }
        let mut w = gyro;
        if (an - 1.0).abs() < G_TOLERANCE {
            let a = accel.map(|v| v / an);
            let v = self.q.up_in_body();
            // error = measured x estimated: rotates the estimate toward the measurement
            let e = [a[1] * v[2] - a[2] * v[1], a[2] * v[0] - a[0] * v[2], a[0] * v[1] - a[1] * v[0]];
            for i in 0..3 { w[i] += KP * e[i]; }
        }
        let h = 0.5 * dt;
        let dq = Quat([0.0, w[0] * h, w[1] * h, w[2] * h]);
        let q = self.q;
        let d = q.mul(dq);
        self.q = Quat([q.0[0] + d.0[0], q.0[1] + d.0[1], q.0[2] + d.0[2], q.0[3] + d.0[3]]).normalized();
    }
}

/// Is the controller lying still? Gyro in deg/s (calibrated bias removed), accel in g.
#[derive(Debug, Clone, Copy, Default)]
pub struct Rest {
    mean: [f32; 3],
    jitter: f32, // mean squared gyro deviation, (deg/s)^2
    last_accel: [f32; 3],
    ajitter: f32, // mean squared sample-to-sample accel change, g^2 (a tilt that stops is not shaking)
    quiet_for: f32,
    primed: bool,
    pub still: bool,
    /// Gyro offset learned while resting (deg/s), taken off every sample.
    pub residual: [f32; 3],
}

impl Rest {
    /// Feed one sample; returns the gyro (deg/s) with the learned offset removed.
    pub fn step(&mut self, gyro: [f32; 3], accel: [f32; 3], dt: f32) -> [f32; 3] {
        let g = [0, 1, 2].map(|i| gyro[i] - self.residual[i]);
        if !self.primed {
            *self = Rest { mean: g, last_accel: accel, jitter: 1.0, primed: true, ..*self };
            return g;
        }
        let k = 1.0 - (-dt / REST_TAU).exp();
        let dev2 = |v: [f32; 3], m: [f32; 3]| (0..3).map(|i| (v[i] - m[i]).powi(2)).sum::<f32>();
        let (gd, ad) = (dev2(g, self.mean), dev2(accel, self.last_accel));
        for (mean, g) in self.mean.iter_mut().zip(g) {
            *mean += k * (g - *mean);
        }
        self.last_accel = accel;
        self.jitter += k * (gd - self.jitter);
        self.ajitter += k * (ad - self.ajitter);
        let quiet = self.jitter.sqrt() < STILL_JITTER_DPS && norm(self.mean) < STILL_MEAN_DPS && self.ajitter.sqrt() < STILL_ACCEL_G;
        let woke = gd.sqrt() > WAKE_DPS || ad.sqrt() > WAKE_G;
        self.quiet_for = if quiet && !woke { self.quiet_for + dt } else { 0.0 };
        self.still = self.quiet_for >= STILL_AFTER;
        if self.quiet_for >= LEARN_AFTER {
            let l = dt / LEARN_TAU;
            for i in 0..3 {
                self.residual[i] = (self.residual[i] + l * self.mean[i]).clamp(-MAX_RESIDUAL_DPS, MAX_RESIDUAL_DPS);
            }
        }
        g
    }
}

/// The filter plus rest detection: what the reader thread feeds.
#[derive(Debug, Clone, Copy, Default)]
pub struct Tracker {
    pub filter: Filter,
    pub rest: Rest,
}

impl Tracker {
    /// `gyro_dps` in deg/s (calibrated bias removed), `accel` in g, both in the sensor frame.
    pub fn step(&mut self, gyro_dps: [f32; 3], accel: [f32; 3], dt: f32) {
        let g = self.rest.step(gyro_dps, accel, dt);
        // Resting: trust gravity alone, so nothing creeps (zero-velocity update).
        let w = if self.rest.still { [0.0; 3] } else { g.map(|v| v.to_radians()) };
        self.filter.step(w, accel, dt);
    }

    /// 1 face up, -1 face down, 0 on an edge or held at an angle.
    pub fn flat(&self) -> i8 {
        let z = self.filter.q.up_in_body()[2];
        let c = FLAT_DEG.to_radians().cos();
        if z > c { 1 } else if z < -c { -1 } else { 0 }
    }

    pub fn pose(&self) -> Pose {
        Pose { q: self.filter.q.0.map(|v| (v * 4096.0).round() / 4096.0), still: self.rest.still, flat: self.flat() }
    }
}

/// What the `controller` event carries as `pose`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Pose {
    /// Sensor -> world (+Z up): w, x, y, z, rounded to 1/4096.
    pub q: [f32; 4],
    /// Lying still (table, lap): the 3D view can settle and stop following.
    pub still: bool,
    /// 1 face up, -1 face down, 0 otherwise.
    pub flat: i8,
}

#[derive(Default)]
struct Runtime {
    tracker: Tracker,
    tracking: bool,
    /// Push the device modes right away (instead of waiting for the 2 s resend).
    kick: bool,
    published: Option<Pose>,
    published_at: Option<Instant>,
    imu_seen: Option<Instant>,
}

impl Runtime {
    /// Motion data arrived in the last half second.
    fn sensor(&self) -> bool {
        self.imu_seen.is_some_and(|t| t.elapsed() < Duration::from_millis(500))
    }
}

#[derive(Default)]
pub struct PoseState(Mutex<Runtime>);

pub fn setup(app: &AppHandle) -> anyhow::Result<()> {
    app.manage(PoseState::default());
    Ok(())
}

/// Reader-thread hook (every state report). One short lock; no maths unless tracking is on.
pub fn on_frame(app: &AppHandle, f: &Frame) {
    let Some(ps) = app.try_state::<PoseState>() else { return };
    let kick = {
        let mut r = ps.0.lock().unwrap();
        if r.tracking && f.state.accel != [0; 3] {
            let now = Instant::now();
            r.imu_seen = Some(now);
            let bias = super::gyro::bias(app);
            let g = [0, 1, 2].map(|i| (f.state.gyro[i] as f32 - bias[i]) * super::gyro::DPS_PER_COUNT);
            let a = f.state.accel.map(|v| v as f32 / ACCEL_PER_G);
            r.tracker.step(g, a, f.dt.as_secs_f32().clamp(0.0, 0.05));
            if r.tracker.filter.started && r.published_at.is_none_or(|t| now - t >= PUBLISH_EVERY) {
                r.published = Some(r.tracker.pose());
                r.published_at = Some(now);
            }
        }
        std::mem::take(&mut r.kick)
    };
    if kick {
        app.state::<DeviceNeeds>().maintain(f.dev);
    }
}

/// The latest pose for the `controller` event, or None (not tracking / no motion data yet).
pub fn current(app: &AppHandle) -> Option<Pose> {
    let ps = app.try_state::<PoseState>()?;
    let r = ps.0.lock().unwrap();
    if r.tracking && r.sensor() { r.published } else { None }
}

#[derive(Debug, Clone, Serialize)]
pub struct PoseStatus {
    pub tracking: bool,
    /// Motion data is arriving.
    pub sensor: bool,
}

/// Turn orientation tracking on or off (the 3D view asks while it follows the controller).
#[tauri::command]
pub fn set_pose_tracking(app: AppHandle, on: bool) -> PoseStatus {
    let ps = app.state::<PoseState>();
    let mut r = ps.0.lock().unwrap();
    if r.tracking != on {
        r.tracking = on;
        r.kick = true;
        if !on { r.tracker = Tracker::default(); r.published = None; }
        app.state::<DeviceNeeds>().set("pose", Need::Imu, on);
    }
    PoseStatus { tracking: r.tracking, sensor: r.sensor() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rotate(q: Quat, v: [f32; 3]) -> [f32; 3] {
        let p = q.mul(Quat([0.0, v[0], v[1], v[2]])).mul(Quat([q.0[0], -q.0[1], -q.0[2], -q.0[3]]));
        [p.0[1], p.0[2], p.0[3]]
    }

    #[test]
    fn pose_starts_from_gravity() {
        let mut f = Filter::default();
        f.step([0.0; 3], [0.0, 0.0, 1.0], 0.004);
        assert!((f.q.0[0] - 1.0).abs() < 1e-5, "flat face up = identity");
        // Standing on its bottom edge, bumpers up: gravity reads along +Y.
        let mut f = Filter::default();
        f.step([0.0; 3], [0.0, 1.0, 0.0], 0.004);
        let up = rotate(f.q, [0.0, 1.0, 0.0]);
        assert!((up[2] - 1.0).abs() < 1e-4, "sensor +Y maps to world up: {up:?}");
    }

    #[test]
    fn pose_integrates_gyro() {
        // Spin about Z (yaw) at 90 deg/s for 1 s while flat: +X ends up at +Y.
        let mut f = Filter::default();
        f.step([0.0; 3], [0.0, 0.0, 1.0], 0.004);
        for _ in 0..250 {
            f.step([0.0, 0.0, 90f32.to_radians()], [0.0, 0.0, 1.0], 0.004);
        }
        let x = rotate(f.q, [1.0, 0.0, 0.0]);
        assert!((x[1] - 1.0).abs() < 0.02 && x[0].abs() < 0.03, "{x:?}");
    }

    #[test]
    fn pose_gravity_corrects_tilt_drift() {
        // Start wrongly tilted; held still face up, gravity pulls it back to flat.
        let mut f = Filter::default();
        f.step([0.0; 3], [0.0, 0.0, 1.0], 0.004);
        f.q = Quat([0.97, 0.24, 0.0, 0.0]).normalized();
        for _ in 0..2500 {
            f.step([0.0; 3], [0.0, 0.0, 1.0], 0.004);
        }
        let up = f.q.up_in_body();
        assert!((up[2] - 1.0).abs() < 1e-3, "{up:?}");
    }

    /// Deterministic noise in -1..1.
    fn noise(i: u32, k: u32) -> f32 {
        let x = (i.wrapping_mul(2_654_435_761) ^ k.wrapping_mul(40_503)).wrapping_mul(2_246_822_519);
        (x >> 8) as f32 / (1u32 << 23) as f32 - 1.0
    }

    /// Lying face up on a table: ~1 count (0.06 deg/s) of gyro noise, plus an optional yaw offset.
    fn table(t: &mut Tracker, secs: f32, yaw_offset: f32, from: u32) {
        for i in from..from + (secs / 0.004) as u32 {
            let g = [0.06 * noise(i, 1), 0.06 * noise(i, 2), yaw_offset + 0.06 * noise(i, 3)];
            t.step(g, [0.001 * noise(i, 4), 0.001 * noise(i, 5), 1.0], 0.004);
        }
    }

    /// In hand, tilted 40 deg (bumpers up), with a few deg/s of 8-11 Hz tremor.
    fn hands(t: &mut Tracker, secs: f32, from: u32) {
        let (s, c) = 40f32.to_radians().sin_cos();
        for i in from..from + (secs / 0.004) as u32 {
            let tt = i as f32 * 0.004;
            let g = [1.5 * (tt * 55.0).sin(), 1.2 * (tt * 70.0).cos(), 1.0 * (tt * 62.0).sin()];
            t.step(g, [0.004 * noise(i, 6), s, c], 0.004);
        }
    }

    fn angle_between(a: Quat, b: Quat) -> f32 {
        let d = a.0.iter().zip(b.0).map(|(x, y)| x * y).sum::<f32>().abs().min(1.0);
        2.0 * d.acos().to_degrees()
    }

    #[test]
    fn rest_is_a_table_not_hands_and_a_pickup_ends_it() {
        let mut t = Tracker::default();
        hands(&mut t, 3.0, 0);
        assert!(!t.rest.still, "hand tremor is not rest");
        assert_eq!(t.flat(), 0, "held at 40 deg is not flat");
        table(&mut t, 0.3, 0.0, 10_000);
        assert!(!t.rest.still, "not before STILL_AFTER");
        table(&mut t, 1.2, 0.0, 20_000);
        assert!(t.rest.still, "1.5 s on the table is rest: {:?}", t.rest);
        let p = t.pose();
        assert!(p.still && p.flat == 1, "{p:?}");
        t.step([30.0, 0.0, 0.0], [0.0, 0.1, 1.05], 0.004); // first sample of a pickup
        assert!(!t.rest.still, "a pickup ends rest at once");
    }

    #[test]
    fn face_down_is_flat_minus_one() {
        let mut t = Tracker::default();
        for _ in 0..400 {
            t.step([0.0; 3], [0.0, 0.0, -1.0], 0.004);
        }
        assert_eq!(t.flat(), -1);
    }

    #[test]
    fn resting_stops_yaw_creep_and_learns_the_offset() {
        // A 1 deg/s yaw offset the calibration missed would turn the model 20 deg in 20 s.
        let mut t = Tracker::default();
        table(&mut t, 1.0, 1.0, 0);
        let start = t.filter.q;
        table(&mut t, 20.0, 1.0, 10_000);
        let crept = angle_between(start, t.filter.q);
        assert!(crept < 1.0, "yaw crept {crept} deg while resting");
        assert!((t.rest.residual[2] - 1.0).abs() < 0.1, "learned {:?}", t.rest.residual);
        assert!(t.rest.residual[0].abs() < 0.1 && t.rest.residual[1].abs() < 0.1);
        // Picked up: the learned offset is taken off, so the same offset no longer turns it.
        t.step([20.0, 0.0, 1.0], [0.0, 0.0, 1.0], 0.004);
        assert!(!t.rest.still);
        let q0 = t.filter.q;
        for _ in 0..250 {
            t.step([0.0, 0.0, 1.0], [0.0, 0.0, 1.0], 0.004);
        }
        let turned = angle_between(q0, t.filter.q);
        assert!(turned < 0.2, "turned {turned} deg in 1 s after learning");
    }
}
