//! The per-pad logic: one [`Engine`] per trackpad turns each report ([`Input`]) into a
//! [`Step`] (mouse pixels, wheel notches, held output slots, stick deflection, haptic hints).
//! Pure: no I/O and no clock (time comes in as `dt`), so `mod.rs` tests it with made-up reports.

use super::*;

/// Assumed half range of pad X/Y (unverified, see the doc).
pub(super) const FULL: f32 = 32767.0;
/// Mouse pixels per raw unit at sensitivity 1: a full swipe (65534 units) is ~1024 px.
const MOUSE_BASE: f32 = 1.0 / 64.0;
/// Raw units/s at which acceleration reaches 1 + `acceleration` (one pad width per second).
const ACCEL_REF: f32 = 65536.0;
/// Touched reports ignored at the start of every touch (the first contact can jump).
const SETTLE_FRAMES: u8 = 2;
/// A single-report move bigger than this is treated as a glitch and re-anchors.
const JUMP: f32 = 16384.0;
/// Steady click: pressure where the pointer starts holding still (a resting thumb is ~400–600).
const STEADY_PRESSURE: f32 = 1800.0;
/// Finger travel (raw units) while holding the click that counts as a deliberate drag.
const DRAG_UNITS: f32 = 2500.0;
/// Pointer stays put this long after letting go (release jitter), seconds.
const RELEASE_HOLD: f32 = 0.06;
/// Smoothing time for speed estimates. Reports can arrive in bursts (dt ≈ 0), so speeds are
/// averaged over time rather than computed per report.
const TAU: f32 = 0.03;
/// Glide only starts above this speed (px/s) and stops below `GLIDE_STOP`.
const FLICK_MIN: f32 = 150.0;
const GLIDE_STOP: f32 = 15.0;
/// Lift-off guard. A thumb leaving the pad rolls: in the last 12–20 ms before the touch bit drops
/// the point slides 300–1000 units in one direction, even after holding still (measured, 23 lifts,
/// 2026-12-04; pressure is 0 for a light touch, so it can't warn). While the finger moves slowly,
/// motion is held back this long and dropped if the finger lifts; fast motion passes at once.
const LIFT_HOLD: f32 = 0.02;
/// Finger speed (raw units/s, of the averaged velocity of what was let through, so a resting
/// thumb's 30–200 unit jitter cancels out) below which motion is held back, and above which it is
/// let through at once (hysteresis). Replaying the 23 recorded lifts, this catches every lift
/// that was near still beforehand (each had slipped 6–35 px) and lets real swipes through.
const HOLD_BELOW: f32 = 8000.0;
const PASS_ABOVE: f32 = 15000.0;
/// Raw units per wheel notch at scroll speed 1 (16 notches per full swipe).
const NOTCH_UNITS: f32 = 4096.0;
/// Radians per wheel notch in circular scrolling (16 notches per turn).
const NOTCH_ANGLE: f32 = std::f32::consts::TAU / 16.0;
/// Circular scrolling ignores the finger closer to the centre than this (fraction of radius).
const CIRCLE_MIN_R: f32 = 0.3;
/// Most wheel notches sent for one report.
const MAX_NOTCHES: i32 = 8;

/// D-pad slot bits in [`Step::slots`] (same order as `dpad_keys`).
pub const UP: u16 = 1;
pub const DOWN: u16 = 2;
pub const LEFT: u16 = 4;
pub const RIGHT: u16 = 8;
/// The pad press output (`PadSettings::press`).
pub const CLICK_SLOT: u16 = 1 << 15;

fn press_slot(s: &PadSettings, inp: Input) -> u16 {
    let bound = s.press.as_deref().map_or(s.click != ClickAction::None, |p| !p.is_empty());
    if inp.click && bound { CLICK_SLOT } else { 0 }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Input {
    pub touch: bool,
    pub click: bool,
    /// Pad pressure (0 when not pressing; a resting thumb reads ~400–600).
    pub pressure: f32,
    /// Raw pad position (only meaningful while `touch`).
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Step {
    /// Relative mouse movement in pixels (screen +y is down).
    pub mouse: (i32, i32),
    /// How far the pointer moved this report, in raw pad units (for haptic ticks). A glide is
    /// converted back from pixels at the pad's sensitivity.
    pub travel: f32,
    /// The movement came from a trackball glide.
    pub gliding: bool,
    /// Wheel notches, + = up.
    pub wheel: i32,
    /// Outputs to hold: D-pad bits (UP..RIGHT), grid cells (bit = cell 0..8), or CLICK_SLOT.
    pub slots: u16,
    /// Joystick mode: stick deflection, -1..=1 each, +y up (None in other modes).
    pub stick: Option<(f32, f32)>,
    /// Joystick (absolute): the stick just left the centre dead zone or just reached full tilt
    /// (a haptic zone tick).
    pub edge: bool,
}

#[derive(Debug, Default)]
pub struct Engine {
    last: Option<(f32, f32)>,
    settle: u8,
    acc: (f32, f32),
    /// Smoothed cursor velocity, px/s.
    pub(super) vel: (f32, f32),
    /// Smoothed finger speed, raw units/s (for acceleration).
    speed: f32,
    pub(super) gliding: bool,
    pub(super) scroll_acc: f32,
    last_angle: Option<f32>,
    latched: Option<u16>,
    /// Steady click: pointer frozen while pressing; finger travel since the freeze began
    /// (a long enough slide turns it into a drag); seconds of freeze left after release.
    frozen: bool,
    freeze_travel: f32,
    unfreeze_in: f32,
    /// Joystick camera: smoothed finger velocity, raw units/s (+y up).
    cam_vel: (f32, f32),
    /// Joystick absolute: 0 = centred, 1 = tilted, 2 = full tilt (for edge ticks).
    stick_level: u8,
    /// Lift-off guard: moves not let through yet (age in s, dx, dy), the speed of what was let
    /// through (raw units/s), and whether moves are being held (the finger is slow).
    held: std::collections::VecDeque<(f32, f32, f32)>,
    passed_vel: (f32, f32),
    passing: bool,
    /// Camera edge spin: direction (unit, +y up) the stick keeps while the thumb rests on the rim.
    edge_dir: Option<(f32, f32)>,
}

/// Camera style: finger speed (raw units/s) that gives full deflection at camera speed 1.
pub const CAMERA_FULL: f32 = 40000.0;
/// Camera style: outputs smaller than this (before the minimum is added) count as still.
const CAMERA_STILL: f32 = 0.01;
/// Camera edge spin: the rim starts this far from the centre (fraction of the radius).
pub const EDGE_RING: f32 = 0.7;
/// Camera edge spin: swipes faster than this (deflection before the minimum) set the direction.
const EDGE_AIM: f32 = 0.08;

/// Absolute joystick: normalised thumb position (+y up) to a stick deflection with a centre
/// dead zone and an outer ring where it saturates. Direction is kept.
pub fn absolute_stick(nx: f32, ny: f32, inner: f32, outer: f32) -> (f32, f32) {
    let m = nx.hypot(ny);
    if m > inner {
        let out = ((m - inner) / (outer - inner).max(0.01)).clamp(0.0, 1.0);
        (nx / m * out, ny / m * out)
    } else {
        (0.0, 0.0) // also for NaN
    }
}

/// Camera joystick: smoothed finger velocity (raw units/s) to a deflection, with a minimum
/// for any real movement so slow swipes get past the game's own dead zone.
pub fn camera_stick(vx: f32, vy: f32, speed: f32, min: f32) -> (f32, f32) {
    let (x, y) = (vx * speed / CAMERA_FULL, vy * speed / CAMERA_FULL);
    let m = x.hypot(y);
    if m > CAMERA_STILL {
        let out = min + (1.0 - min) * m.min(1.0);
        (x / m * out, y / m * out)
    } else {
        (0.0, 0.0) // also for NaN
    }
}

/// Time-based exponential average of a rate: `amount` happened over `dt`. Stays finite when
/// `dt` is ~0 (a burst of reports).
fn smooth(v: f32, amount: f32, dt: f32) -> f32 {
    (v * TAU + amount) / (TAU + dt)
}

pub(super) fn wrap_angle(a: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    (a + PI).rem_euclid(TAU) - PI
}

pub(super) fn norm(v: f32) -> f32 {
    (v / FULL).clamp(-1.0, 1.0)
}

/// D-pad direction bits for a normalised position (+y up).
pub fn dpad_mask(nx: f32, ny: f32, eight_way: bool, dead_zone: f32) -> u16 {
    if nx.hypot(ny) < dead_zone.max(0.0001) {
        return 0;
    }
    let deg = ny.atan2(nx).to_degrees(); // 0 = right, 90 = up
    if eight_way {
        const SECTORS: [u16; 8] = [RIGHT, UP | RIGHT, UP, UP | LEFT, LEFT, DOWN | LEFT, DOWN, DOWN | RIGHT];
        SECTORS[((deg / 45.0).round() as i32).rem_euclid(8) as usize]
    } else {
        const SECTORS: [u16; 4] = [RIGHT, UP, LEFT, DOWN];
        SECTORS[((deg / 90.0).round() as i32).rem_euclid(4) as usize]
    }
}

/// Grid cell 0..=8, row by row from the top-left, for a normalised position (+y up).
pub fn grid_cell(nx: f32, ny: f32) -> usize {
    let col = (((nx + 1.0) / 2.0 * 3.0).floor() as i32).clamp(0, 2);
    let row = (((1.0 - ny) / 2.0 * 3.0).floor() as i32).clamp(0, 2);
    (row * 3 + col) as usize
}

impl Engine {
    /// Tracks the finger; returns the move since the last report once the touch has settled.
    fn delta(&mut self, inp: Input) -> Option<(f32, f32)> {
        if !inp.touch {
            self.last = None;
            self.settle = 0;
            return None;
        }
        let prev = self.last.replace((inp.x, inp.y));
        if self.settle < SETTLE_FRAMES {
            self.settle += 1;
            return None;
        }
        let (px, py) = prev?;
        let d = (inp.x - px, inp.y - py);
        if d.0.abs() > JUMP || d.1.abs() > JUMP {
            return None;
        }
        Some(d)
    }

    /// Lift-off guard: the move to use now. While the finger is slow, moves wait `LIFT_HOLD`
    /// and the ones still waiting when it lifts are dropped. Some((0, 0)) = touching, nothing
    /// let through yet; None = no move (lifted, settling, or a glitch).
    fn guard(&mut self, on: bool, touch: bool, d: Option<(f32, f32)>, dt: f32) -> Option<(f32, f32)> {
        if !touch {
            self.held.clear();
            self.passed_vel = (0.0, 0.0);
            self.passing = false;
            return None;
        }
        if !on {
            return d;
        }
        for h in &mut self.held {
            h.0 += dt;
        }
        let d = d?;
        self.held.push_back((0.0, d.0, d.1));
        let mut out = (0.0, 0.0);
        while let Some(&(age, x, y)) = self.held.front() {
            if !self.passing && age < LIFT_HOLD {
                break;
            }
            out = (out.0 + x, out.1 + y);
            self.held.pop_front();
        }
        self.passed_vel = (smooth(self.passed_vel.0, out.0, dt), smooth(self.passed_vel.1, out.1, dt));
        let speed = self.passed_vel.0.hypot(self.passed_vel.1);
        if !self.passing && speed > PASS_ABOVE {
            self.passing = true;
            for (_, x, y) in self.held.drain(..) {
                out = (out.0 + x, out.1 + y);
            }
        } else if self.passing && speed < HOLD_BELOW {
            self.passing = false;
        }
        Some(out)
    }

    /// One report. `dt` in seconds.
    pub fn step(&mut self, s: &PadSettings, inp: Input, dt: f32) -> Step {
        let dt = dt.clamp(0.0, 0.1);
        match s.mode {
            Mode::Off => {
                *self = Engine::default();
                Step::default()
            }
            Mode::Mouse => self.mouse(s, inp, dt),
            Mode::Scroll => Step { wheel: self.scroll(s, inp), slots: press_slot(s, inp), ..Default::default() },
            Mode::Joystick => self.joystick(s, inp, dt),
            Mode::Dpad | Mode::Grid => {
                // Zones that work on press use the press to pick the zone; on touch, the press is free.
                let press = if s.activation == Activation::Touch { press_slot(s, inp) } else { 0 };
                Step { slots: self.zones(s, inp) | press, ..Default::default() }
            }
        }
    }

    fn mouse(&mut self, s: &PadSettings, inp: Input, dt: f32) -> Step {
        let was_touching = self.last.is_some();
        let delta = self.delta(inp);
        let delta = self.guard(s.lift_guard, inp.touch, delta, dt);
        // Steady click: freeze as soon as the press starts building (before the click), keep it
        // through the click and a moment after release; a deliberate slide (> DRAG_UNITS) while
        // holding the click unfreezes so drag-select still works.
        if s.steady_click {
            let pressing = inp.touch && (inp.click || inp.pressure >= STEADY_PRESSURE);
            if pressing && !self.frozen && self.unfreeze_in <= 0.0 {
                self.frozen = true;
                self.freeze_travel = 0.0;
            }
            if self.frozen {
                if let Some((dx, dy)) = delta {
                    self.freeze_travel += dx.hypot(dy);
                }
                if inp.click && self.freeze_travel > DRAG_UNITS {
                    self.frozen = false; // dragging
                    self.unfreeze_in = -1.0;
                } else if !pressing {
                    self.frozen = false;
                    self.unfreeze_in = RELEASE_HOLD;
                }
            }
            if self.unfreeze_in > 0.0 {
                self.unfreeze_in = (self.unfreeze_in - dt).max(0.0);
            } else if self.unfreeze_in < 0.0 && !inp.click {
                self.unfreeze_in = 0.0; // drag finished
            }
        }
        let still = s.steady_click && (self.frozen || self.unfreeze_in > 0.0);
        let delta = delta.filter(|_| !still);
        if still {
            self.vel = (0.0, 0.0);
            self.gliding = false;
        }
        let mut travel = 0.0;
        if let Some((dx, dy)) = delta {
            travel = dx.hypot(dy);
            self.gliding = false;
            self.speed = smooth(self.speed, travel, dt);
            let gain = 1.0 + s.acceleration * (self.speed / ACCEL_REF).min(4.0);
            let k = MOUSE_BASE * s.sensitivity * gain;
            let (px, py) = (dx * k, -dy * k);
            self.vel = (smooth(self.vel.0, px, dt), smooth(self.vel.1, py, dt));
            self.acc.0 += px;
            self.acc.1 += py;
        } else if inp.touch || still {
            // New touch (or a glitch, or a steady click): grabbing the pad stops any glide.
            self.gliding = false;
            self.vel = (0.0, 0.0);
            self.speed = 0.0;
        } else {
            if was_touching && s.trackball && self.vel.0.hypot(self.vel.1) > FLICK_MIN {
                self.gliding = true;
            }
            if self.gliding {
                self.acc.0 += self.vel.0 * dt;
                self.acc.1 += self.vel.1 * dt;
                travel = self.vel.0.hypot(self.vel.1) * dt / (MOUSE_BASE * s.sensitivity.max(0.1));
                let decay = (-(0.8 + s.friction * 11.2) * dt).exp();
                self.vel = (self.vel.0 * decay, self.vel.1 * decay);
                if self.vel.0.hypot(self.vel.1) < GLIDE_STOP {
                    self.gliding = false;
                }
            }
            if !self.gliding {
                self.vel = (0.0, 0.0);
            }
            self.speed = 0.0;
        }
        let out = (self.acc.0.trunc(), self.acc.1.trunc());
        self.acc.0 -= out.0;
        self.acc.1 -= out.1;
        Step {
            mouse: (out.0 as i32, out.1 as i32),
            travel,
            gliding: self.gliding && !inp.touch,
            slots: press_slot(s, inp),
            ..Default::default()
        }
    }

    fn joystick(&mut self, s: &PadSettings, inp: Input, dt: f32) -> Step {
        let delta = self.delta(inp);
        let camera = s.stick_style == StickStyle::Camera;
        let delta = self.guard(s.lift_guard && camera, inp.touch, delta, dt);
        let settled = inp.touch && self.settle >= SETTLE_FRAMES;
        let mut travel = 0.0;
        let mut edge = false;
        let stick = match s.stick_style {
            StickStyle::Absolute => {
                self.cam_vel = (0.0, 0.0);
                let v = if settled { absolute_stick(norm(inp.x), norm(inp.y), s.stick_inner, s.stick_outer) } else { (0.0, 0.0) };
                let m = v.0.hypot(v.1);
                let level = if m >= 0.999 { 2 } else if m > 0.0 { 1 } else { 0 };
                edge = level > self.stick_level;
                self.stick_level = level;
                v
            }
            StickStyle::Camera => {
                self.stick_level = 0;
                if let Some((dx, dy)) = delta {
                    travel = dx.hypot(dy);
                    self.cam_vel = (smooth(self.cam_vel.0, dx, dt), smooth(self.cam_vel.1, dy, dt));
                } else if inp.touch {
                    self.cam_vel = (0.0, 0.0); // a new touch starts from rest
                } else {
                    // Lifted: ease back to centre (glide 0 stops within a few reports).
                    let tau = 0.01 + s.camera_glide * 0.4;
                    let k = (-dt / tau).exp();
                    self.cam_vel = (self.cam_vel.0 * k, self.cam_vel.1 * k);
                }
                let swipe = camera_stick(self.cam_vel.0, self.cam_vel.1, s.camera_speed, s.camera_min);
                self.edge_spin(s, inp, settled, swipe)
            }
        };
        let slots = if inp.click && !s.stick_press.trim().is_empty() { CLICK_SLOT } else { 0 };
        Step { stick: Some(stick), slots, travel, edge, ..Default::default() }
    }

    /// Camera edge spin: while the thumb rests on the rim after a swipe, the stick keeps
    /// turning the way the swipe went (at least `edge_spin` tilt) until it lifts or leaves the
    /// rim. Sliding along the rim steers it.
    fn edge_spin(&mut self, s: &PadSettings, inp: Input, settled: bool, swipe: (f32, f32)) -> (f32, f32) {
        let on_rim = settled && s.edge_spin > 0.0 && norm(inp.x).hypot(norm(inp.y)) >= EDGE_RING;
        if !on_rim {
            self.edge_dir = None;
            return swipe;
        }
        let raw = self.cam_vel.0.hypot(self.cam_vel.1) * s.camera_speed / CAMERA_FULL;
        let m = swipe.0.hypot(swipe.1);
        if raw > EDGE_AIM && m > 0.0 {
            self.edge_dir = Some((swipe.0 / m, swipe.1 / m));
        }
        match self.edge_dir {
            Some((dx, dy)) if m < s.edge_spin => (dx * s.edge_spin, dy * s.edge_spin),
            _ => swipe,
        }
    }

    fn scroll(&mut self, s: &PadSettings, inp: Input) -> i32 {
        let sign = if s.invert_scroll { -1.0 } else { 1.0 };
        match self.delta(inp) {
            Some((_, dy)) if !s.circular => self.scroll_acc += dy / NOTCH_UNITS * s.scroll_speed * sign,
            Some(_) => {
                let (nx, ny) = (norm(inp.x), norm(inp.y));
                if nx.hypot(ny) < CIRCLE_MIN_R {
                    self.last_angle = None;
                } else {
                    let a = ny.atan2(nx);
                    if let Some(la) = self.last_angle {
                        // Counter-clockwise is positive = up; clockwise scrolls down.
                        self.scroll_acc += wrap_angle(a - la) / NOTCH_ANGLE * s.scroll_speed * sign;
                    }
                    self.last_angle = Some(a);
                }
            }
            None => {
                self.last_angle = None;
                if !inp.touch {
                    self.scroll_acc = 0.0; // drop a part-turned notch when the finger lifts
                }
            }
        }
        let n = self.scroll_acc.trunc();
        self.scroll_acc -= n;
        (n as i32).clamp(-MAX_NOTCHES, MAX_NOTCHES)
    }

    fn zones(&mut self, s: &PadSettings, inp: Input) -> u16 {
        // Only the position matters here; `delta` keeps the settle count.
        self.delta(inp);
        let settled = inp.touch && self.settle >= SETTLE_FRAMES;
        let active = settled && (s.activation == Activation::Touch || inp.click);
        if !active {
            self.latched = None;
            return 0;
        }
        let (nx, ny) = (norm(inp.x), norm(inp.y));
        let mask = match s.mode {
            Mode::Grid => 1 << grid_cell(nx, ny),
            _ => dpad_mask(nx, ny, s.eight_way, s.dead_zone),
        };
        match s.activation {
            // Touch: follow the finger. Click: keep the zone that was clicked until release.
            Activation::Touch => mask,
            Activation::Click => *self.latched.get_or_insert(mask),
        }
    }
}
