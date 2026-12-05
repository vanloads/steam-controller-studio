//! Background thread: finds the controller (cable or puck), reads state reports, and
//! emits a `controller` event to the UI whenever buttons, connection, or battery change.

use hidapi::{HidApi, HidDevice};
use serde::Serialize;
use std::ffi::CString;
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use triton_hid::buttons::Button;
use triton_hid::{buttons, device, report};

/// The HID path and transport of the endpoint currently sending controller state, so other
/// features (haptic audio) can open their own handle to the same controller.
#[derive(Default)]
pub struct ActiveController(Mutex<Option<(CString, device::Transport)>>);

impl ActiveController {
    pub fn get(&self) -> Option<(CString, device::Transport)> {
        self.0.lock().unwrap().clone()
    }
    fn set(&self, v: Option<(CString, device::Transport)>) {
        *self.0.lock().unwrap() = v;
    }
}

crate::store::with_defaults! {
/// Whether key/mouse remaps are sent to Windows. The UI pauses them while it listens:
/// `paused` (everything) while it waits for the user to press a controller button for a remap,
/// `keys_paused` (keyboard keys and OS shortcuts only) while the user types keys on the keyboard
/// for a macro or a key slot, so the controller's own keys aren't captured but its trackpad
/// mouse and clicks keep working. Both are lifted when the main window goes to the tray.
/// `game_off`: the game in front is one the user left to Steam Input (`games::steam_handles`),
/// so nothing goes out while it is on, whatever the user's switch says.
/// `studio_front`: the Studio was brought in front of a game to remap it (`features::ingame`)
/// and has the controller: nothing goes out until it hands it back.
pub struct PcOutput {
    pub enabled: AtomicBool = AtomicBool::new(true),
    pub game_off: AtomicBool = AtomicBool::new(false),
    pub studio_front: AtomicBool = AtomicBool::new(false),
    pub paused: AtomicBool = AtomicBool::new(false),
    pub keys_paused: AtomicBool = AtomicBool::new(false),
}
}

impl PcOutput {
    /// Mouse output (and, unless `keys_paused`, keys) may be sent.
    pub fn active(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
            && !self.game_off.load(Ordering::Relaxed)
            && !self.paused.load(Ordering::Relaxed)
            && !self.studio_front.load(Ordering::Relaxed)
    }

    /// Keyboard keys and OS shortcuts may be sent.
    pub fn keys_active(&self) -> bool {
        self.active() && !self.keys_paused.load(Ordering::Relaxed)
    }

    /// Lifts both pauses (the UI that set them is gone or hidden).
    pub fn resume(&self) {
        self.paused.store(false, Ordering::Relaxed);
        self.keys_paused.store(false, Ordering::Relaxed);
    }
}

/// `targets` without keyboard keys when only keys are paused.
pub fn allowed_targets(targets: Vec<vpad::Target>, keys: bool) -> Vec<vpad::Target> {
    if keys { targets } else { targets.into_iter().filter(|t| !matches!(t, vpad::Target::Key(_))).collect() }
}

/// The `controller` event, and what the reader samples every pass (<= ~4 ms apart): plain
/// values, no allocation, so building and comparing it is cheap. Serialised only when the
/// coalescer sends one.
#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
struct Sample {
    connected: bool,
    /// Sent as "Cable", "Bluetooth", or "Puck slot N".
    #[serde(serialize_with = "transport_label")]
    transport: Option<device::Transport>,
    /// Button field, only the bits [`buttons::decode`] knows ([`BUTTON_BITS`]). Sent as the
    /// pressed buttons by id ("A", "L4", ...: `Button` serialises as its variant name), touch
    /// sensors included.
    #[serde(serialize_with = "button_ids")]
    buttons: u32,
    battery_percent: Option<u8>,
    /// Sticks (-1..1) and triggers (0..1), rounded to 1/512 (resting noise inside 2% reads 0). Drives the 3D view.
    axes: Option<Axes>,
    /// Controller orientation `q` (w, x, y, z, sensor -> world, +Z up) and rest flags `still` /
    /// `flat` (features/pose.rs), while the 3D view tracks it.
    pose: Option<crate::features::pose::Pose>,
}

fn transport_label<S: serde::Serializer>(t: &Option<device::Transport>, s: S) -> Result<S::Ok, S::Error> {
    t.map(transport_name).serialize(s)
}

fn button_ids<S: serde::Serializer>(field: &u32, s: S) -> Result<S::Ok, S::Error> {
    buttons::decode(*field).serialize(s)
}

const BUTTON_BITS: u32 = (1 << Button::ALL.len()) - 1;

impl Sample {
    const DISCONNECTED: Sample = Sample { connected: false, transport: None, buttons: 0, battery_percent: None, axes: None, pose: None };
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
pub struct Axes {
    pub lx: f32,
    pub ly: f32,
    pub rx: f32,
    pub ry: f32,
    pub lt: f32,
    pub rt: f32,
    /// Trackpad finger positions, -1..1 (+y up); 0 when not touched.
    pub lpx: f32,
    pub lpy: f32,
    pub rpx: f32,
    pub rpy: f32,
    /// Trackpad pressure, 0..1 (a resting thumb reads ~0.04, the click fires near 0.75); 0 when not touched.
    pub lpz: f32,
    pub rpz: f32,
}

impl Axes {
    fn from_state(s: &triton_hid::state::State, lt_touch: bool, rt_touch: bool) -> Self {
        let q_ = |v: i16| ((v as f32 / 32767.0).clamp(-1.0, 1.0) * 512.0).round() / 512.0;
        let pad = |v: i16, on: bool| if on { q_(v) } else { 0.0 };
        let q = |v: i16| ((v as f32 / 32767.0) * 512.0).round() / 512.0;
        let t = |v: i16| ((v.max(0) as f32 / 32767.0) * 512.0).round() / 512.0;
        // Tiny resting offsets read as exactly 0.
        let dz = |v: f32| if v.abs() <= 0.02 { 0.0 } else { v };
        Self {
            lx: dz(q(s.left_x)),
            ly: dz(q(s.left_y)),
            rx: dz(q(s.right_x)),
            ry: dz(q(s.right_y)),
            lt: t(s.trigger_left),
            rt: t(s.trigger_right),
            lpx: pad(s.left_pad_x, lt_touch),
            lpy: pad(s.left_pad_y, lt_touch),
            rpx: pad(s.right_pad_x, rt_touch),
            rpy: pad(s.right_pad_y, rt_touch),
            lpz: if lt_touch { ((s.left_pad_pressure as f32 / 12000.0).clamp(0.0, 1.0) * 256.0).round() / 256.0 } else { 0.0 },
            rpz: if rt_touch { ((s.right_pad_pressure as f32 / 12000.0).clamp(0.0, 1.0) * 256.0).round() / 256.0 } else { 0.0 },
        }
    }
}

/// No state report for this long means the controller went to sleep or was unplugged.
const STALE_AFTER: Duration = Duration::from_secs(2);

/// Read loop period: the action engine (long press, turbo, macros) ticks at least this often.
const LOOP_PERIOD: Duration = Duration::from_millis(4);
/// When the connect-time settings (light, profile colour, haptic strength) are sent a second time.
const RECONNECT_SETTLE: Duration = Duration::from_secs(2);

/// With exactly one HID endpoint open, wait for the next report with `read_timeout(LOOP_PERIOD)`
/// instead of sleeping, so a report is handled as soon as it lands (about 2 ms less input
/// latency on average). Switch: set this to false, or set the environment variable
/// `SCS_READER_SLEEP=1` before starting Studio, to go back to sleeping 4 ms per pass.
const WAIT_FOR_REPORTS: bool = true;

fn wait_for_reports() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| WAIT_FOR_REPORTS && std::env::var_os("SCS_READER_SLEEP").is_none_or(|v| v.is_empty() || v == "0"))
}

/// Decides, per pass, whether the reader waits on the device or sleeps. A timed-out wait that
/// overshoots badly (coarse system timer and no reports coming) would slow the action engine's
/// ticks, so after a few in a row the connection goes back to sleeping for good.
struct LoopPacer {
    /// Wait on the device this pass (else read without waiting, then sleep `LOOP_PERIOD`).
    wait: bool,
    slow_timeouts: u32,
}

impl LoopPacer {
    /// A timed-out wait this long counts as an overshoot (`LOOP_PERIOD` plus timer slack).
    const SLOW: Duration = Duration::from_millis(7);
    /// Overshoots in a row before falling back to sleeping.
    const MAX_SLOW: u32 = 3;

    fn new(endpoints: usize, enabled: bool) -> Self {
        Self { wait: enabled && endpoints == 1, slow_timeouts: 0 }
    }

    /// After a waiting read: `got_report` false means it timed out after `took`.
    /// Returns true when this call switched the pacer back to sleeping.
    fn waited(&mut self, got_report: bool, took: Duration) -> bool {
        if !self.wait {
            return false;
        }
        if got_report || took < Self::SLOW {
            self.slow_timeouts = 0;
            return false;
        }
        self.slow_timeouts += 1;
        if self.slow_timeouts >= Self::MAX_SLOW {
            self.wait = false;
            return true;
        }
        false
    }
}

/// Minimum gap between two `controller` events that only move axes or the pose
/// (about 100 Hz; with the ~4 ms read loop that is one event every 8 to 12 ms).
const AXIS_EVENT_INTERVAL: Duration = Duration::from_millis(10);

/// Decides when a `controller` event goes to the UI. Edges (buttons, connection, transport,
/// battery) go out at once, so focus navigation and the remap prompt never lag. Changes that
/// only move axes or the pose are rate-limited to `AXIS_EVENT_INTERVAL`, latest value wins.
/// The reader offers the current state on every loop pass (<= ~4 ms apart), so a held-back
/// value is flushed by the first offer after the interval; an edge carries the newest axes.
#[derive(Default)]
struct EventCoalescer {
    last_sent: Option<Sample>,
    last_emit: Option<Instant>,
}

/// The main window is shown. While it is hidden (closed to the tray, started minimised) nobody
/// sees the 3D view, so only edges go out: axes and pose stay as last sent. `show_main` sets it
/// back and asks for the full current state once ([`RESEND`]).
static MAIN_VISIBLE: AtomicBool = AtomicBool::new(true);
static RESEND: AtomicBool = AtomicBool::new(false);

/// Called when the main window is hidden (false) or shown (true).
pub fn set_main_visible(visible: bool) {
    let was = MAIN_VISIBLE.swap(visible, Ordering::Relaxed);
    if visible && !was {
        RESEND.store(true, Ordering::Relaxed);
    }
}

impl EventCoalescer {
    fn is_edge(prev: &Sample, next: &Sample) -> bool {
        prev.connected != next.connected
            || prev.transport != next.transport
            || prev.buttons != next.buttons
            || prev.battery_percent != next.battery_percent
    }

    /// The current state; returns it when it should be emitted now. `hidden`: the main window
    /// is hidden, so axis and pose changes are dropped (edges still go out, carrying the axes
    /// and pose last sent).
    fn offer(&mut self, mut state: Sample, now: Instant, hidden: bool) -> Option<Sample> {
        if let Some(prev) = &self.last_sent {
            if hidden && state.connected {
                state.axes = prev.axes;
                state.pose = prev.pose;
            }
            if *prev == state {
                return None;
            }
            let due = self.last_emit.is_none_or(|t| now.saturating_duration_since(t) >= AXIS_EVENT_INTERVAL);
            if !Self::is_edge(prev, &state) && !due {
                return None; // held back: the next offer after the interval sends the newest value
            }
        }
        self.last_emit = Some(now);
        self.last_sent = Some(state);
        Some(state)
    }

    /// Send the next offered state whatever it is (the window was just shown).
    fn resend(&mut self) {
        self.last_sent = None;
    }
}

/// The connected controller's [`Sample`] for this pass.
fn sample(st: &triton_hid::state::State, transport: Option<device::Transport>, battery_percent: Option<u8>, pose: Option<crate::features::pose::Pose>) -> Sample {
    let pressed = |b: Button| st.buttons & (1 << b.bit()) != 0;
    Sample {
        connected: true,
        transport,
        buttons: st.buttons & BUTTON_BITS,
        battery_percent,
        axes: Some(Axes::from_state(st, pressed(Button::LeftPadTouch), pressed(Button::RightPadTouch))),
        pose,
    }
}

pub fn spawn(app: AppHandle) {
    std::thread::spawn(move || run(app));
}

/// How the controller is connected, as shown in the UI (the `controller` event and Diagnostics).
pub fn transport_name(t: device::Transport) -> String {
    match t {
        device::Transport::Wired => "Cable".into(),
        device::Transport::Bluetooth => "Bluetooth".into(),
        device::Transport::Puck { slot } => format!("Puck slot {slot}"),
    }
}

fn run(app: AppHandle) {
    let mut api = match HidApi::new() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("hidapi init failed: {e}");
            return;
        }
    };
    let mut coalescer = EventCoalescer::default();
    let mut send = |state: Sample| {
        if RESEND.swap(false, Ordering::Relaxed) {
            coalescer.resend();
        }
        let hidden = !MAIN_VISIBLE.load(Ordering::Relaxed);
        if let Some(state) = coalescer.offer(state, Instant::now(), hidden) {
            let _ = app.emit("controller", &state);
        }
    };
    // While nothing is found: wait for the OS to report a Valve HID device (slow poll as a
    // safety net) instead of enumerating and opening every second.
    let arrivals = hotplug::Arrivals::start();
    let mut last_arrival: Option<Instant> = None;

    // The virtual controller lives here, not in one connection, so a short link drop doesn't
    // unplug it (games would see the controller vanish and come back).
    let mut pad = crate::features::pad::PadSlot::default();
    let pad_out = app.state::<crate::features::pad::PadOutput>();

    loop {
        // App exiting: the last connection has released its keys (see features::system).
        if crate::features::system::shutting_down(&app) {
            pad.unplug(&app);
            crate::features::system::reader_stopped(&app);
            return;
        }
        arrivals.clear(); // anything arriving from here on wakes the wait below
        let _ = api.refresh_devices();
        let devs: Vec<(device::Endpoint, HidDevice)> = device::controller_endpoints(&api)
            .into_iter()
            .filter_map(|ep| {
                let dev = device::open(&api, &ep).ok()?;
                dev.set_blocking_mode(false).ok()?;
                Some((ep, dev))
            })
            .collect();
        if devs.is_empty() {
            app.state::<crate::link::Link>().discard();
            send(Sample::DISCONNECTED);
            // No controller: the pad stays (neutral) for a moment in case it comes straight back.
            pad.tick(&app, pad_out.0.load(Ordering::Relaxed), false);
            let mut wait = hotplug::discovery_wait(arrivals.watching(), last_arrival, Instant::now());
            if let Some(left) = pad.grace_left() {
                wait = wait.min(left + Duration::from_millis(20));
            }
            if wait_for_arrival(&app, &arrivals, wait) {
                last_arrival = Some(Instant::now());
            }
            continue;
        }
        read_until_lost(&app, &devs, &mut send, &mut pad);
        app.state::<ActiveController>().set(None);
        send(Sample::DISCONNECTED);
    }
}

/// Waits up to `total` for a controller to arrive, checking for app exit at least every second
/// (the exit handshake waits 1.5 s for the reader). True if one arrived.
fn wait_for_arrival(app: &AppHandle, arrivals: &hotplug::Arrivals, total: Duration) -> bool {
    let end = Instant::now() + total;
    loop {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() || crate::features::system::shutting_down(app) {
            return false;
        }
        if arrivals.wait(left.min(Duration::from_secs(1))) {
            return true;
        }
    }
}

/// Reads until no endpoint has produced a state report for `STALE_AFTER`, or a read fails
/// (device unplugged). Keeps re-listening so a sleeping controller is picked up on wake.
/// Remapped key/mouse outputs are released when this returns (`vpad::Outputs` drop).
fn read_until_lost(app: &AppHandle, devs: &[(device::Endpoint, HidDevice)], send: &mut impl FnMut(Sample), pad: &mut crate::features::pad::PadSlot) {
    let active_ep = app.state::<ActiveController>();
    let pc = app.state::<PcOutput>();
    let store = app.state::<Mutex<crate::features::remap::BindingStore>>();
    let mut outputs = vpad::Outputs::default();
    // Advanced button actions (long press, turbo, macros, layers...). Runs every loop
    // (~4 ms) because it needs time, not just input changes. Dropped with this connection.
    let mut engine = crate::features::actions::Engine::default();
    let mut engine_gen = 0u64;
    let pad_out = app.state::<crate::features::pad::PadOutput>();
    let audio = app.state::<crate::features::audio::AudioState>();
    let mut st = triton_hid::state::State::default();
    let mut st_raw = triton_hid::state::State::default();
    let mut prev_frame_at = Instant::now();
    let needs = app.state::<crate::features::DeviceNeeds>();
    let mut needs_sent_at: Option<Instant> = None;
    let link = app.state::<crate::link::Link>();
    // Connect-time settings go out at the first state report and again shortly after: a
    // controller that has just booted (for example powered on over the cable) can ignore the
    // first ones, leaving its own LED colour.
    let mut connected_at: Option<Instant> = None;
    let mut settled = false;
    let mut buf = [0u8; 65];
    let mut last_state_at: Option<Instant> = None;
    let opened_at = Instant::now();
    let mut active: Option<usize> = None;
    let mut battery = None;
    // One endpoint: block in the first read of each pass (hidapi's Windows read_timeout runs an
    // overlapped ReadFile and waits on its event, whatever set_blocking_mode says; a timed-out
    // read stays pending and is picked up by the next read, so nothing is lost). The later
    // reads of the pass stay non-blocking (set_blocking_mode(false) in `run`).
    let mut pacer = LoopPacer::new(devs.len(), wait_for_reports());
    // 1 ms system timer while the controller is talking (so the 4 ms waits and sleeps are
    // 4 ms), released while it is quiet and when this returns.
    let mut precise: Option<vpad::PreciseTimers> = None;

    loop {
        // App exiting: returning drops `outputs` (releases held keys); `run` unplugs the pad.
        if crate::features::system::shutting_down(app) {
            return;
        }
        for (i, (_, dev)) in devs.iter().enumerate() {
            let mut first = pacer.wait;
            loop {
                let read = if std::mem::take(&mut first) {
                    let t = Instant::now();
                    let r = dev.read_timeout(&mut buf, LOOP_PERIOD.as_millis() as i32);
                    if pacer.waited(!matches!(r, Ok(0)), t.elapsed()) {
                        eprintln!("reader: report waits overshoot (coarse timer?); sleeping {LOOP_PERIOD:?} per pass instead");
                    }
                    r
                } else {
                    dev.read(&mut buf)
                };
                match read {
                    Ok(0) => break,
                    Ok(n) => {
                        let r = &buf[..n];
                        crate::features::raw_io::controller_in(devs[i].0.transport, r);
                        match r[0] {
                            report::STATE | report::STATE_COMBINED => {
                                if let Some(s) = triton_hid::state::parse(r) {
                                    let now = Instant::now();
                                    // The engine and the pad get the state without what the
                                    // open radial menu holds; features and the UI the raw one.
                                    let out = crate::features::on_frame(
                                        app,
                                        &crate::features::Frame {
                                            state: &s,
                                            prev: &st_raw,
                                            dev,
                                            transport: devs[i].0.transport,
                                            dt: now - prev_frame_at,
                                        },
                                    );
                                    prev_frame_at = now;
                                    st = out;
                                    st_raw = s;
                                    if active != Some(i) {
                                        let ep = &devs[i].0;
                                        active_ep.set(Some((ep.path.clone(), ep.transport)));
                                    }
                                    active = Some(i);
                                    last_state_at = Some(Instant::now());
                                }
                            }
                            // Byte 2 of the battery report is the charge level in percent.
                            report::BATTERY if n > 2 => {
                                battery = Some(r[2].min(100));
                                crate::features::on_report(app, r);
                            }
                            _ => crate::features::on_report(app, r),
                        }
                    }
                    Err(_) => return,
                }
            }
        }

        let seen_recently = last_state_at.is_some_and(|t| t.elapsed() < STALE_AFTER);
        if seen_recently != precise.is_some() {
            precise = seen_recently.then(vpad::PreciseTimers::hold);
            if seen_recently {
                // Waits that overshot on the coarse timer while the controller was quiet
                // may have switched the pacer to sleeping: start fresh now that it is 1 ms.
                pacer = LoopPacer::new(devs.len(), wait_for_reports());
            }
        }
        {
            let s = store.lock().unwrap();
            if s.generation() != engine_gen {
                engine_gen = s.generation();
                // The profile's bindings, with a game's own on top while it is on.
                engine.set_actions(s.actions().clone());
            }
        }
        if seen_recently {
            let tick = engine.update(st.buttons, opened_at.elapsed().as_millis() as u64);
            if let Some(index) = tick.profile {
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(e) = crate::features::profiles::activate_profile(app, index).await {
                        eprintln!("actions: switching to profile {} failed: {e}", index + 1);
                    }
                });
            }
            if let Some(layer) = tick.layer_changed {
                let _ = app.emit("actions-layer", layer);
            }
            // Sound bindings: each call only hands the job to a player thread (never blocks
            // here). Muted while the UI is picking a remap target, like key outputs.
            if !pc.paused.load(Ordering::Relaxed) {
                for o in &tick.sounds {
                    if let Err(e) = crate::features::snippets::play_output(app, o) {
                        eprintln!("actions: {o}: {e}");
                    }
                }
            }
            // OS shortcuts (snap a window, open a website...): each runs on its own thread.
            // Like keys, only while key / mouse output is on and not paused.
            if pc.keys_active() {
                for o in &tick.shortcuts {
                    crate::features::shortcuts::run(o);
                }
            }
        } else {
            engine.reset();
        }
        if seen_recently && pc.active() {
            // Already parsed by the engine; copied only while keys alone are paused.
            if pc.keys_active() {
                outputs.apply(engine.pc_targets());
            } else {
                outputs.apply(&allowed_targets(engine.pc_targets().to_vec(), false));
            }
        } else {
            outputs.release_all();
        }
        // Virtual controller: plugged in while on and the controller is talking; kept (neutral)
        // through short silences (`PadSlot`).
        let pad_on = pad_out.0.load(Ordering::Relaxed);
        needs.set("pad", crate::features::Need::LizardOff, seen_recently && pad_on);
        let mut pad_failed = false;
        if let (Some(p), Some(i), Some(at)) = (pad.tick(app, pad_on, seen_recently), active, last_state_at) {
            let mut s = crate::features::pad::build_pad_state(&st, &engine);
            s.power = crate::features::pad::power(battery, Some(devs[i].0.transport));
            if p.update(s, at).is_err() {
                pad_failed = true;
            } else {
                p.maintain(&devs[i].1, audio.is_playing());
            }
        }
        if pad_failed {
            pad.unplug(app);
        }

        match (seen_recently, active) {
            (true, Some(i)) => {
                if connected_at.is_none() {
                    connected_at = Some(Instant::now());
                    crate::features::on_connect(app, &devs[i].1);
                } else if !settled && connected_at.is_some_and(|t| t.elapsed() >= RECONNECT_SETTLE) {
                    settled = true;
                    crate::features::on_connect(app, &devs[i].1);
                }
                link.drain(&devs[i].1);
                if needs_sent_at.is_none_or(|t| t.elapsed() >= Duration::from_secs(2)) {
                    needs.maintain(&devs[i].1);
                    crate::features::lighting::keep(app, &devs[i].1);
                    needs_sent_at = Some(Instant::now());
                }
            }
            _ => link.discard(),
        }

        if seen_recently {
            send(sample(&st_raw, active.map(|i| devs[i].0.transport), battery, crate::features::pose::current(app)));
        } else if last_state_at.is_some() || opened_at.elapsed() > Duration::from_secs(5) {
            // Went quiet, or never spoke: drop handles and rescan (cable may have been plugged in).
            return;
        }
        if !pacer.wait {
            std::thread::sleep(LOOP_PERIOD);
        }
    }
}

#[path = "hotplug.rs"]
mod hotplug;

#[cfg(test)]
mod pacer_tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn waits_only_with_one_endpoint_and_when_enabled() {
        assert!(LoopPacer::new(1, true).wait);
        assert!(!LoopPacer::new(2, true).wait, "two or more endpoints keep the 4 ms sleep");
        assert!(!LoopPacer::new(0, true).wait);
        assert!(!LoopPacer::new(1, false).wait, "switched off");
        // A pass ends after one wait of at most LOOP_PERIOD (plus timer slack, policed below).
        assert_eq!(LOOP_PERIOD, Duration::from_millis(4));
        assert!(LoopPacer::SLOW < 2 * LOOP_PERIOD);
    }

    #[test]
    fn only_repeated_overshooting_timeouts_fall_back_to_sleeping() {
        let mut p = LoopPacer::new(1, true);
        for _ in 0..100 {
            // Reports and on-time timeouts keep waiting.
            assert!(!p.waited(true, 2 * MS));
            assert!(!p.waited(false, 4 * MS));
            assert!(!p.waited(false, 6 * MS));
            // Two overshoots are forgiven when a report follows: the wait did its job.
            assert!(!p.waited(false, 15 * MS));
            assert!(!p.waited(false, 15 * MS));
            assert!(!p.waited(true, 15 * MS));
        }
        assert!(p.wait);
        assert!(!p.waited(false, 15 * MS));
        assert!(!p.waited(false, 15 * MS));
        assert!(p.waited(false, 15 * MS), "third in a row switches");
        assert!(!p.wait);
        assert!(!p.waited(false, 15 * MS), "reports the switch once");
    }
}

#[cfg(test)]
mod coalescer_tests {
    use super::*;

    fn state(buttons: &[&str], lx: f32) -> Sample {
        let bit = |name: &&str| 1u32 << Button::ALL.iter().find(|b| format!("{b:?}") == *name).unwrap().bit();
        Sample {
            connected: true,
            transport: Some(device::Transport::Wired),
            buttons: buttons.iter().map(bit).fold(0, |a, b| a | b),
            battery_percent: Some(80),
            axes: Some(Axes { lx, ly: 0.0, rx: 0.0, ry: 0.0, lt: 0.0, rt: 0.0, lpx: 0.0, lpy: 0.0, rpx: 0.0, rpy: 0.0, lpz: 0.0, rpz: 0.0 }),
            pose: None,
        }
    }

    fn at(t0: Instant, us: u64) -> Instant {
        t0 + Duration::from_micros(us)
    }

    #[test]
    fn first_state_and_button_edges_go_out_immediately() {
        let t0 = Instant::now();
        let mut c = EventCoalescer::default();
        assert!(c.offer(state(&[], 0.0), t0, false).is_some());
        // 1 ms later: an axis-only change is held back, a button press is not.
        assert!(c.offer(state(&[], 0.5), at(t0, 1000), false).is_none());
        let s = c.offer(state(&["A"], 0.6), at(t0, 1500), false).expect("edge emits at once");
        assert_eq!(buttons::decode(s.buttons), vec![Button::A]);
        assert_eq!(s.axes.unwrap().lx, 0.6, "an edge carries the newest axes");
        // Release is an edge too, even right after the press.
        assert!(c.offer(state(&[], 0.6), at(t0, 1600), false).is_some());
    }

    #[test]
    fn connection_and_battery_changes_are_edges() {
        let t0 = Instant::now();
        let mut c = EventCoalescer::default();
        c.offer(state(&[], 0.0), t0, false);
        let mut low = state(&[], 0.0);
        low.battery_percent = Some(79);
        assert!(c.offer(low, at(t0, 100), false).is_some());
        let gone = Sample::DISCONNECTED;
        assert!(c.offer(gone, at(t0, 200), false).is_some());
        assert!(c.offer(gone, at(t0, 300), false).is_none(), "unchanged state is never re-sent");
    }

    #[test]
    fn axis_stream_is_rate_limited_and_last_value_is_delivered() {
        let t0 = Instant::now();
        let mut c = EventCoalescer::default();
        c.offer(state(&[], 0.0), t0, false);
        let mut emitted = Vec::new();
        // 100 axis changes within 40 ms (one every 0.4 ms).
        for k in 1..=100u64 {
            if let Some(s) = c.offer(state(&[], k as f32 / 100.0), at(t0, k * 400 - 399), false) {
                emitted.push(s);
            }
        }
        // The reader keeps offering the current (last) value every loop pass.
        let mut t = 40_000;
        while t <= 60_000 {
            if let Some(s) = c.offer(state(&[], 1.0), at(t0, t), false) {
                emitted.push(s);
            }
            t += 4000;
        }
        assert!(emitted.len() <= 5, "{} emits", emitted.len());
        assert_eq!(emitted.last().unwrap().axes.unwrap().lx, 1.0, "final value delivered");
    }

    #[test]
    fn idle_state_and_a_held_back_value_that_returns_to_the_sent_one_emit_nothing() {
        let t0 = Instant::now();
        let mut c = EventCoalescer::default();
        c.offer(state(&["A"], 0.25), t0, false);
        assert!(c.offer(state(&["A"], 0.3), at(t0, 2000), false).is_none());
        // Back to what the UI shows before the interval: nothing to send, now or later.
        for k in 1..=500u64 {
            assert!(c.offer(state(&["A"], 0.25), at(t0, k * 4000), false).is_none());
        }
    }

    #[test]
    fn hidden_window_gets_edges_only_and_the_full_state_on_show() {
        let t0 = Instant::now();
        let mut c = EventCoalescer::default();
        c.offer(state(&[], 0.0), t0, false);
        // Hidden: axis changes never go out, however long they last.
        for k in 1..=100u64 {
            assert!(c.offer(state(&[], k as f32 / 100.0), at(t0, k * 20_000), true).is_none());
        }
        // A button edge still goes out at once, with the axes the UI last saw.
        let s = c.offer(state(&["A"], 0.9), at(t0, 2_100_000), true).expect("edge");
        assert_eq!(buttons::decode(s.buttons), vec![Button::A]);
        assert_eq!(s.axes.unwrap().lx, 0.0, "axes stay as last sent while hidden");
        let mut low = state(&["A"], 0.9);
        low.battery_percent = Some(10);
        assert!(c.offer(low, at(t0, 2_200_000), true).is_some(), "battery is an edge");
        // Shown again: the next offer sends the full current state, even if nothing changed since.
        c.resend();
        let s = c.offer(low, at(t0, 2_201_000), false).expect("full state on show");
        assert_eq!(s.axes.unwrap().lx, 0.9);
        assert!(c.offer(low, at(t0, 2_300_000), false).is_none());
    }
}

/// The `controller` event's JSON is what the UI reads: these pin its exact shape.
#[cfg(test)]
mod event_tests {
    use super::*;
    use crate::features::pose::Pose;

    #[test]
    fn event_json_shape() {
        let bit = |b: Button| 1u32 << b.bit();
        let st = triton_hid::state::State {
            buttons: bit(Button::A) | bit(Button::L4) | bit(Button::RightPadTouch) | 1 << 30 | 1 << 31,
            left_x: 32767,
            left_y: -300, // inside the 2% rest zone: reads 0
            right_y: i16::MIN,
            trigger_left: 16384,
            trigger_right: -5, // never negative
            left_pad_x: 20000, // not touched: reads 0
            right_pad_x: -16384,
            right_pad_y: 32767,
            right_pad_pressure: 6000,
            ..Default::default()
        };
        let pose = Some(Pose { q: [1.0, 0.0, 0.0, 0.0], still: true, flat: -1 });
        let s = sample(&st, Some(device::Transport::Puck { slot: 3 }), Some(80), pose);
        assert_eq!(
            serde_json::to_string(&s).unwrap(),
            r#"{"connected":true,"transport":"Puck slot 3","buttons":["A","L4","RightPadTouch"],"battery_percent":80,"axes":{"lx":1.0,"ly":0.0,"rx":0.0,"ry":-1.0,"lt":0.5,"rt":0.0,"lpx":0.0,"lpy":0.0,"rpx":-0.5,"rpy":1.0,"lpz":0.0,"rpz":0.5},"pose":{"q":[1.0,0.0,0.0,0.0],"still":true,"flat":-1}}"#
        );
        assert_eq!(transport_name(device::Transport::Wired), "Cable");
        assert_eq!(transport_name(device::Transport::Bluetooth), "Bluetooth");
        assert_eq!(
            serde_json::to_string(&Sample::DISCONNECTED).unwrap(),
            r#"{"connected":false,"transport":null,"buttons":[],"battery_percent":null,"axes":null,"pose":null}"#
        );
    }

    #[test]
    fn samples_differ_exactly_when_their_events_do() {
        let st = triton_hid::state::State::default();
        let a = sample(&st, Some(device::Transport::Wired), Some(50), None);
        // Button bits `decode` doesn't know (30, 31) never make a new event.
        let unknown = triton_hid::state::State { buttons: 0xC000_0000, ..st };
        assert_eq!(a, sample(&unknown, Some(device::Transport::Wired), Some(50), None));
        // Movement below the event's resolution doesn't either; a visible step does.
        let nudge = triton_hid::state::State { left_x: 20, ..st };
        assert_eq!(a, sample(&nudge, Some(device::Transport::Wired), Some(50), None));
        let moved = triton_hid::state::State { left_x: 2000, ..st };
        let b = sample(&moved, Some(device::Transport::Wired), Some(50), None);
        assert_ne!(a, b);
        assert_ne!(serde_json::to_string(&a).unwrap(), serde_json::to_string(&b).unwrap());
    }
}
