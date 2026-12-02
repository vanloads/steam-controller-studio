//! The pure haptics logic: which pulse each event gets (unit-tested in `mod.rs`).

use super::*;

/// Ring mode: the middle area (fraction of the radius) where no slice applies.
pub const RING_DEAD: f32 = 0.2;

/// Which zone a pad position (raw i16, assumed +-32767) is in. `None` = no zone (ring centre
/// dead area, or mode off).
pub fn zone_of(s: &ZoneSettings, x: i16, y: i16) -> Option<u16> {
    let nx = (x as f32 / 32767.0).clamp(-1.0, 1.0);
    let ny = (y as f32 / 32767.0).clamp(-1.0, 1.0);
    match s.mode {
        ZoneMode::Off => None,
        ZoneMode::Grid => {
            let n = s.grid_n.clamp(2, 6) as usize;
            let cell = |v: f32| (((v + 1.0) / 2.0 * n as f32) as usize).min(n - 1);
            // Raw +Y is up; row 0 is the top.
            Some((cell(-ny) * n + cell(nx)) as u16)
        }
        ZoneMode::Ring => {
            if (nx * nx + ny * ny).sqrt() < RING_DEAD {
                return None;
            }
            let n = s.ring_n.clamp(3, 16) as usize;
            // Angle clockwise from "up"; slices are centred on up.
            let a = nx.atan2(ny).rem_euclid(std::f32::consts::TAU);
            let slice = ((a / std::f32::consts::TAU * n as f32 + 0.5) as usize) % n;
            Some(slice as u16)
        }
    }
}

/// Notices a thumb moving into a different zone. The first zone of a touch never counts, and
/// moving into a dead area doesn't either (entering the next zone does).
#[derive(Debug, Default, Clone)]
pub struct ZoneTracker {
    last_zone: Option<u16>,
    touching: bool,
}

impl ZoneTracker {
    pub fn step(&mut self, touch: bool, zone: Option<u16>) -> bool {
        if !touch {
            *self = Self::default();
            return false;
        }
        if !self.touching {
            self.touching = true;
            self.last_zone = zone;
            return false;
        }
        if zone == self.last_zone {
            return false;
        }
        self.last_zone = zone;
        zone.is_some()
    }
}

/// What to play on one actuator.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Fire {
    /// Press or release click, gain dB.
    Click(i8),
    /// Tick, gain dB.
    Tick(i8),
}

/// Per-pad haptic state: travel accumulator, tick rate limit, extra-zone tracker.
#[derive(Debug, Default, Clone)]
pub struct PadTicker {
    travel: f32,
    last_tick_ms: Option<u64>,
    zones: ZoneTracker,
}

impl PadTicker {
    /// One report. `base` = the pad's intensity gain (None = off); `gap_ms` = min tick gap.
    pub fn step(&mut self, p: &PadHaptics, base: Option<i8>, ev: &PadEvents, now_ms: u64, gap_ms: u64) -> Option<Fire> {
        let zone = if ev.touch { zone_of(&p.zones, ev.x, ev.y) } else { None };
        let zone_crossed = p.zones.mode != ZoneMode::Off && self.zones.step(ev.touch, zone);
        if !ev.touch && !ev.gliding {
            self.travel = 0.0;
        }
        let base = base?;
        if (ev.pressed && p.press) || (ev.released && p.release) {
            // A click restarts the tick spacing so a tick never lands right on top of it.
            self.travel = 0.0;
            self.last_tick_ms = Some(now_ms);
            let off = if ev.pressed { p.press_db } else { p.release_db };
            return Some(Fire::Click(db(base.saturating_add(off))));
        }
        let spacing = p.tick_spacing.max(1) as f32;
        if p.mouse_ticks && (!ev.gliding || p.glide_ticks) {
            // Bounded, so a fast swipe that is rate-limited doesn't queue up ticks.
            self.travel = (self.travel + ev.travel.max(0.0)).min(spacing * 2.0);
        }
        let travel_due = self.travel >= spacing;
        let gain = if zone_crossed {
            p.zones.strength_db
        } else if (p.zone_ticks && ev.zone_entered) || (p.scroll_ticks && ev.notches != 0) || travel_due {
            p.tick_db
        } else {
            return None;
        };
        if self.last_tick_ms.is_some_and(|t| now_ms.saturating_sub(t) < gap_ms) {
            return None;
        }
        self.last_tick_ms = Some(now_ms);
        if travel_due {
            self.travel -= spacing;
        }
        Some(Fire::Tick(db(base.saturating_add(gain))))
    }
}

/// Merges two wishes for one actuator: a click beats a tick, else the louder one wins.
pub(super) fn merge(a: Option<Fire>, b: Option<Fire>) -> Option<Fire> {
    match (a, b) {
        (Some(Fire::Click(x)), Some(Fire::Click(y))) => Some(Fire::Click(x.max(y))),
        (Some(c @ Fire::Click(_)), _) | (_, Some(c @ Fire::Click(_))) => Some(c),
        (Some(Fire::Tick(x)), Some(Fire::Tick(y))) => Some(Fire::Tick(x.max(y))),
        (a, b) => a.or(b),
    }
}

/// Button clicks for this report, per side.
pub(super) fn button_fires(s: &HapticsSettings, state_buttons: u32, prev_buttons: u32) -> [Option<Fire>; 2] {
    let mut out = [None, None];
    let b = &s.buttons;
    let Some(base) = s.enabled.then(|| s.intensity.base_db()).flatten() else { return out };
    if !b.enabled {
        return out;
    }
    for (id, _, button, side) in BUTTONS.iter() {
        let m = 1u32 << button.bit();
        let (now, before) = (state_buttons & m != 0, prev_buttons & m != 0);
        if now == before || !b.ids.iter().any(|n| n == id) {
            continue;
        }
        let g = if now {
            b.db
        } else if b.on_release {
            b.db.saturating_sub(6)
        } else {
            continue;
        };
        let i = *side as usize;
        out[i] = merge(out[i], Some(Fire::Click(db(base.saturating_add(g)))));
    }
    out
}

pub(super) fn report(side: u8, fire: Fire, s: &HapticsSettings) -> Vec<u8> {
    match fire {
        Fire::Click(g) => hx::command(side, s.click_wave, g),
        Fire::Tick(g) => hx::command(side, s.tick_wave, g),
    }
}
