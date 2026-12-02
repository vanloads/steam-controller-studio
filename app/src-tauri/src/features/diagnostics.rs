//! Diagnostics: a live "what is the controller doing" page.
//!
//! The reader thread feeds [`on_frame`] (~264 state reports/s) and [`on_report`] (battery
//! 0x43, link 0x7B, wireless status 0x79, anything else). Both only update a small struct
//! under a mutex. A timer thread started in [`setup`] turns that into a `diagnostics` event
//! at ~30 Hz, and only while the Diagnostics page (under Settings) is open ([`set_diagnostics_active`]).

use super::{DeviceNeeds, Need};
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use triton_hid::buttons;
use triton_hid::device::Transport;
use triton_hid::report;
use triton_hid::state::State;

/// UI refresh period (~30 Hz).
const EMIT_EVERY: Duration = Duration::from_millis(33);
/// Report rate is measured over windows of this length.
const RATE_WINDOW: Duration = Duration::from_millis(500);
/// No state report for this long: show "not connected".
const STALE_AFTER: Duration = Duration::from_secs(2);
/// Bytes of 0x7B shown raw. Past byte 17 the report is zeros, then (from byte 30) stale
/// bytes of the previous state report, so they say nothing about the link.
const LINK_RAW_LEN: usize = 18;
/// State packets per second the puck delivers on a clean link (132..=133 per ~504 ms window,
/// measured 2026-11-21). Link quality is shown against this.
pub const NOMINAL_PACKETS_PER_S: f32 = 264.0;
/// 0x7B windows kept for the link-quality history (~500 ms each: the last 30 s).
const LINK_HISTORY: usize = 60;

/// Share of the nominal packet rate that got through, 0..=100.
pub fn link_quality_pct(q: &LinkQuality) -> f32 {
    (q.packets_per_s / NOMINAL_PACKETS_PER_S * 100.0).clamp(0.0, 100.0)
}

// ---------- report parsers (pure, unit-tested) ----------

/// Battery report 0x43 (SDL layout). Offsets include the report id at 0.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Battery {
    pub charge_state: u8,
    pub charge_state_label: &'static str,
    pub level_percent: u8,
    pub battery_mv: u16,
    pub system_mv: u16,
    pub input_mv: u16,
    /// Battery current, mA (sign unverified: 0 seen when full).
    pub current_ma: i16,
    pub input_current_ma: i16,
    /// Raw value; unit unknown (constant 22422 = 0x5796 in every capture so far).
    pub temperature_raw: u16,
}

pub fn parse_battery(r: &[u8]) -> Option<Battery> {
    if r.len() < 15 || r[0] != report::BATTERY {
        return None;
    }
    let u = |o: usize| u16::from_le_bytes([r[o], r[o + 1]]);
    Some(Battery {
        charge_state: r[1],
        charge_state_label: match r[1] {
            0 => "Resetting",
            1 => "On battery",
            2 => "Charging",
            3 => "Checking charger",
            4 => "Fully charged",
            _ => "Unknown",
        },
        level_percent: r[2].min(100),
        battery_mv: u(3),
        system_mv: u(5),
        input_mv: u(7),
        current_ma: u(9) as i16,
        input_current_ma: u(11) as i16,
        temperature_raw: u(13),
    })
}

/// Link report 0x7B, sent by the puck about every 500 ms. Only two fields are understood.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LinkQuality {
    /// u16 at bytes 1..3: length of the measuring window in ms (502..=507 seen).
    pub window_ms: u16,
    /// Byte 3: state packets delivered in that window (equals the state reports the PC
    /// received, 132..=133 seen).
    pub packets: u8,
    /// `packets` per second.
    pub packets_per_s: f32,
}

pub fn parse_link_quality(r: &[u8]) -> Option<LinkQuality> {
    if r.len() < 4 || r[0] != report::LINK_QUALITY {
        return None;
    }
    let window_ms = u16::from_le_bytes([r[1], r[2]]);
    let packets = r[3];
    let packets_per_s = if window_ms > 0 { packets as f32 * 1000.0 / window_ms as f32 } else { 0.0 };
    Some(LinkQuality { window_ms, packets, packets_per_s })
}

/// Wireless status 0x79: byte 1 is 1 = controller disconnected, 2 = connected.
pub fn parse_wireless(r: &[u8]) -> Option<&'static str> {
    if r.len() < 2 || r[0] != report::LINK_STATUS {
        return None;
    }
    Some(match r[1] {
        1 => "disconnected",
        2 => "connected",
        _ => "unknown",
    })
}

// ---------- live state ----------

/// Smallest and largest value seen per axis since the last reset (the "stick check").
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Range {
    pub min: i32,
    pub max: i32,
}

/// Axis names, in the order `axes()` returns them.
pub const AXES: [&str; 12] = ["lx", "ly", "rx", "ry", "lt", "rt", "lpx", "lpy", "lpp", "rpx", "rpy", "rpp"];

fn axes(s: &State) -> [i32; 12] {
    [
        s.left_x as i32,
        s.left_y as i32,
        s.right_x as i32,
        s.right_y as i32,
        s.trigger_left as i32,
        s.trigger_right as i32,
        s.left_pad_x as i32,
        s.left_pad_y as i32,
        s.left_pad_pressure as i32,
        s.right_pad_x as i32,
        s.right_pad_y as i32,
        s.right_pad_pressure as i32,
    ]
}

#[derive(Default)]
pub struct Ranges([Option<Range>; 12]);

impl Ranges {
    pub fn update(&mut self, s: &State) {
        for (slot, v) in self.0.iter_mut().zip(axes(s)) {
            *slot = Some(match *slot {
                None => Range { min: v, max: v },
                Some(r) => Range { min: r.min.min(v), max: r.max.max(v) },
            });
        }
    }
    fn to_map(&self) -> BTreeMap<&'static str, Range> {
        AXES.iter().zip(self.0.iter()).filter_map(|(n, r)| r.map(|r| (*n, r))).collect()
    }
}

/// Counts reports over [`RATE_WINDOW`] and keeps the longest gap between two of them.
#[derive(Default)]
pub struct RateMeter {
    window_start: Option<Instant>,
    count: u32,
    gap: Duration,
    /// Last completed window: (reports per second, longest gap).
    pub last: Option<(f32, Duration)>,
}

impl RateMeter {
    pub fn tick(&mut self, now: Instant, dt: Duration) {
        let Some(start) = self.window_start else {
            // First report: start the window; its `dt` spans the time before we were listening.
            self.window_start = Some(now);
            return;
        };
        self.count += 1;
        self.gap = self.gap.max(dt);
        let span = now - start;
        if span >= RATE_WINDOW {
            self.last = Some((self.count as f32 / span.as_secs_f32(), self.gap));
            self.window_start = Some(now);
            self.count = 0;
            self.gap = Duration::ZERO;
        }
    }
}

#[derive(Default)]
struct Live {
    state: State,
    transport: Option<Transport>,
    last_frame: Option<Instant>,
    rate: RateMeter,
    ranges: Ranges,
    battery: Option<(Battery, Instant)>,
    link: Option<(LinkQuality, Instant)>,
    link_raw: Vec<u8>,
    /// Link quality (percent) of the last [`LINK_HISTORY`] 0x7B reports, oldest first.
    link_history: std::collections::VecDeque<f32>,
    /// Per-byte (min, max) of the raw 0x7B bytes since reset, to spot a signal-strength byte.
    link_byte_ranges: Vec<(u8, u8)>,
    wireless: Option<(&'static str, Vec<u8>, Instant)>,
    /// Every non-state report id seen, with a count.
    report_counts: BTreeMap<u8, u32>,
}

#[derive(Default)]
pub struct Diagnostics {
    /// The tab is open: emit events.
    active: AtomicBool,
    /// The user ticked "Show motion sensors".
    imu_wanted: AtomicBool,
    live: Mutex<Live>,
}

// ---------- what the UI gets ----------

#[derive(Clone, Serialize)]
pub struct Pad {
    x: i16,
    y: i16,
    pressure: u16,
}

#[derive(Clone, Serialize)]
pub struct LinkView {
    #[serde(flatten)]
    quality: LinkQuality,
    raw: Vec<u8>,
    byte_ranges: Vec<(u8, u8)>,
    age_ms: u64,
    /// Packets delivered as a share of a clean link, 0..=100.
    quality_pct: f32,
    /// `quality_pct` of recent windows (~2 per second), oldest first.
    history: Vec<f32>,
}

#[derive(Clone, Serialize)]
pub struct BatteryView {
    #[serde(flatten)]
    battery: Battery,
    age_s: u64,
}

#[derive(Clone, Serialize)]
pub struct WirelessView {
    event: &'static str,
    raw: Vec<u8>,
    age_s: u64,
}

#[derive(Clone, Serialize)]
pub struct Snapshot {
    connected: bool,
    /// "Cable", "Bluetooth" or "Puck slot N".
    transport: Option<String>,
    report_rate_hz: Option<f32>,
    longest_gap_ms: Option<f32>,
    /// Pressed buttons by id ("A", "LeftPadTouch", ...: `Button` serialises as its variant name).
    buttons: Vec<buttons::Button>,
    left_stick: [i16; 2],
    right_stick: [i16; 2],
    triggers: [i16; 2],
    left_pad: Pad,
    right_pad: Pad,
    accel: [i16; 3],
    gyro: [i16; 3],
    imu_on: bool,
    ranges: BTreeMap<&'static str, Range>,
    battery: Option<BatteryView>,
    link: Option<LinkView>,
    wireless: Option<WirelessView>,
    /// Non-state report ids seen ("0x43") and how many.
    other_reports: Vec<(String, u32)>,
}

impl Diagnostics {
    fn snapshot(&self) -> Snapshot {
        let l = self.live.lock().unwrap();
        let now = Instant::now();
        let connected = l.last_frame.is_some_and(|t| now - t < STALE_AFTER);
        let s = &l.state;
        let rate = l.rate.last.filter(|_| connected);
        Snapshot {
            connected,
            transport: l.transport.filter(|_| connected).map(crate::reader::transport_name),
            report_rate_hz: rate.map(|r| r.0),
            longest_gap_ms: rate.map(|r| r.1.as_secs_f32() * 1000.0),
            buttons: buttons::decode(s.buttons),
            left_stick: [s.left_x, s.left_y],
            right_stick: [s.right_x, s.right_y],
            triggers: [s.trigger_left, s.trigger_right],
            left_pad: Pad { x: s.left_pad_x, y: s.left_pad_y, pressure: s.left_pad_pressure },
            right_pad: Pad { x: s.right_pad_x, y: s.right_pad_y, pressure: s.right_pad_pressure },
            accel: s.accel,
            gyro: s.gyro,
            imu_on: self.imu_wanted.load(Ordering::Relaxed),
            ranges: l.ranges.to_map(),
            battery: l.battery.as_ref().map(|(b, t)| BatteryView { battery: b.clone(), age_s: (now - *t).as_secs() }),
            link: l.link.as_ref().map(|(q, t)| LinkView {
                quality: q.clone(),
                raw: l.link_raw.clone(),
                byte_ranges: l.link_byte_ranges.clone(),
                age_ms: (now - *t).as_millis() as u64,
                quality_pct: link_quality_pct(q),
                history: l.link_history.iter().copied().collect(),
            }),
            wireless: l.wireless.as_ref().map(|(e, raw, t)| WirelessView { event: e, raw: raw.clone(), age_s: (now - *t).as_secs() }),
            other_reports: l.report_counts.iter().map(|(id, n)| (format!("0x{id:02X}"), *n)).collect(),
        }
    }

    /// IMU is requested only while the tab is open and the box is ticked.
    fn apply_imu(&self, app: &AppHandle) {
        let on = self.active.load(Ordering::Relaxed) && self.imu_wanted.load(Ordering::Relaxed);
        app.state::<DeviceNeeds>().set("diagnostics", Need::Imu, on);
    }
}

// ---------- hooks ----------

pub fn setup(app: &AppHandle) -> anyhow::Result<()> {
    app.manage(Diagnostics::default());
    let app = app.clone();
    std::thread::Builder::new().name("diagnostics".into()).spawn(move || {
        let diag = app.state::<Diagnostics>();
        loop {
            if diag.active.load(Ordering::Relaxed) {
                let _ = app.emit("diagnostics", diag.snapshot());
                std::thread::sleep(EMIT_EVERY);
            } else {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    })?;
    Ok(())
}

pub fn on_frame(app: &AppHandle, f: &super::Frame) {
    let Some(diag) = app.try_state::<Diagnostics>() else { return };
    let now = Instant::now();
    let mut l = diag.live.lock().unwrap();
    l.state = *f.state;
    l.transport = Some(f.transport);
    l.last_frame = Some(now);
    l.rate.tick(now, f.dt);
    if diag.active.load(Ordering::Relaxed) {
        l.ranges.update(f.state);
    }
}

pub fn on_report(app: &AppHandle, r: &[u8]) {
    let Some(diag) = app.try_state::<Diagnostics>() else { return };
    let Some(&id) = r.first() else { return };
    let now = Instant::now();
    let mut l = diag.live.lock().unwrap();
    *l.report_counts.entry(id).or_default() += 1;
    match id {
        report::BATTERY => {
            if let Some(b) = parse_battery(r) {
                l.battery = Some((b, now));
            }
        }
        report::LINK_QUALITY => {
            if let Some(q) = parse_link_quality(r) {
                let raw = &r[..r.len().min(LINK_RAW_LEN)];
                if l.link_byte_ranges.len() != raw.len() {
                    l.link_byte_ranges = raw.iter().map(|&b| (b, b)).collect();
                }
                for (rg, &b) in l.link_byte_ranges.iter_mut().zip(raw) {
                    *rg = (rg.0.min(b), rg.1.max(b));
                }
                l.link_raw.clear();
                l.link_raw.extend_from_slice(raw);
                if l.link_history.len() >= LINK_HISTORY {
                    l.link_history.pop_front();
                }
                l.link_history.push_back(link_quality_pct(&q));
                l.link = Some((q, now));
            }
        }
        report::LINK_STATUS => {
            if let Some(e) = parse_wireless(r) {
                l.wireless = Some((e, r[..r.len().min(8)].to_vec(), now));
            }
        }
        _ => {}
    }
}

// ---------- commands ----------

/// The current snapshot (the page calls this when it opens; updates then come as events).
#[tauri::command]
pub fn get_diagnostics(diag: tauri::State<'_, Diagnostics>) -> Snapshot {
    diag.snapshot()
}

/// The tab calls this with `true` when shown and `false` when hidden; events only flow
/// (and the IMU is only requested) while active.
#[tauri::command]
pub fn set_diagnostics_active(app: AppHandle, diag: tauri::State<'_, Diagnostics>, active: bool) {
    diag.active.store(active, Ordering::Relaxed);
    diag.apply_imu(&app);
}

/// "Show motion sensors": asks for IMU mode (setting 48 = 0x18) while the tab is open.
#[tauri::command]
pub fn set_diagnostics_imu(app: AppHandle, diag: tauri::State<'_, Diagnostics>, on: bool) {
    diag.imu_wanted.store(on, Ordering::Relaxed);
    diag.apply_imu(&app);
}

/// Forget the min/max seen per axis and per 0x7B byte.
#[tauri::command]
pub fn reset_diagnostics_ranges(diag: tauri::State<'_, Diagnostics>) {
    let mut l = diag.live.lock().unwrap();
    l.ranges = Ranges::default();
    l.link_byte_ranges.clear();
    l.link_history.clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
    }

    /// Captured 2026-11-21, puck slot 0, controller on its charger (first 20 of 54 bytes).
    #[test]
    fn battery_from_hardware() {
        let r = hex("43 04 64 25 10 A4 10 74 13 00 00 85 00 96 57 01 E0 04 00 00");
        let b = parse_battery(&r).unwrap();
        assert_eq!(b.charge_state, 4);
        assert_eq!(b.charge_state_label, "Fully charged");
        assert_eq!(b.level_percent, 100);
        assert_eq!(b.battery_mv, 4133);
        assert_eq!(b.system_mv, 4260);
        assert_eq!(b.input_mv, 4980);
        assert_eq!(b.current_ma, 0);
        assert_eq!(b.input_current_ma, 133);
        assert_eq!(b.temperature_raw, 0x5796);
        assert!(parse_battery(&r[..10]).is_none());
        assert!(parse_battery(&hex("7B 04 64 25 10 A4 10 74 13 00 00 85 00 96 57")).is_none());
    }

    #[test]
    fn link_quality_from_hardware() {
        let r = hex("7B F8 01 85 00 00 00 04 00 EC 00 4E 02 02 10 01 0F 05 00 00");
        let q = parse_link_quality(&r).unwrap();
        assert_eq!(q.window_ms, 504);
        assert_eq!(q.packets, 133);
        assert!((q.packets_per_s - 263.9).abs() < 0.1);
        assert_eq!(parse_link_quality(&hex("7B 00 00 00")).unwrap().packets_per_s, 0.0);
        assert!(parse_link_quality(&hex("43 F8 01 85")).is_none());
        assert!((link_quality_pct(&q) - 99.97).abs() < 0.1);
        let half = parse_link_quality(&hex("7B F8 01 42")).unwrap();
        assert!((link_quality_pct(&half) - 50.0).abs() < 1.0);
        assert_eq!(link_quality_pct(&parse_link_quality(&hex("7B 00 00 00")).unwrap()), 0.0);
    }

    #[test]
    fn wireless_status() {
        assert_eq!(parse_wireless(&[0x79, 1]), Some("disconnected"));
        assert_eq!(parse_wireless(&[0x79, 2]), Some("connected"));
        assert_eq!(parse_wireless(&[0x79, 9]), Some("unknown"));
        assert_eq!(parse_wireless(&[0x79]), None);
    }

    #[test]
    fn ranges_track_min_max() {
        let mut r = Ranges::default();
        let mut s = State { left_x: -100, trigger_right: 5, ..Default::default() };
        r.update(&s);
        s.left_x = 300;
        s.trigger_right = 2;
        r.update(&s);
        let m = r.to_map();
        assert_eq!(m["lx"], Range { min: -100, max: 300 });
        assert_eq!(m["rt"], Range { min: 2, max: 5 });
        assert_eq!(m.len(), 12);
    }

    #[test]
    fn rate_meter_counts_per_window() {
        let mut m = RateMeter::default();
        let t0 = Instant::now();
        let step = Duration::from_micros(3790); // ~264 Hz
        for i in 0..=140u32 {
            m.tick(t0 + step * i, if i == 70 { Duration::from_millis(12) } else { step });
        }
        let (hz, gap) = m.last.unwrap();
        assert!((hz - 263.9).abs() < 1.0, "{hz}");
        assert_eq!(gap, Duration::from_millis(12));
    }
}
