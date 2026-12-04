//! Trackpad modes: each trackpad can act as a mouse (with optional trackball glide), a scroll
//! wheel, a D-pad (arrow keys / WASD), a 3×3 grid of keys, or a joystick on the virtual
//! pad (absolute: thumb position = stick deflection; camera: swipe speed = deflection).
//! Joystick output goes to `pad::build_pad_state` through [`feed`]; it never moves the mouse.
//!
//! Pad facts: X/Y are i16, (0, 0) is the centre and is also
//! what an untouched pad reads, so positions are only used while the touch bit is set. Raw +Y
//! is up. The ±32767 range is assumed, not yet measured.
//!
//! The per-pad logic lives in [`Engine`] (`engine.rs`: pure, tested here); [`on_frame`] feeds
//! it the state report and turns its [`Step`] into mouse movement, wheel notches and held
//! keys. It works on settings compiled when they change (key ids parsed once), under one lock.
//!
//! Settings (`settings.rs`) are per profile: `profiles/<n>/trackpad.json`, reloaded and
//! re-applied on a profile switch (see `profiles::follow`). A game in front can change the
//! pads on top of the profile ([`effective`]).
//!
//! Haptics (click feel, ticks) live in `features::haptics`: every report, [`on_frame`] returns
//! one [`PadEvents`] per pad (press/release edges of the pressure gate, pointer travel, wheel
//! notches, zone changes), which `features::on_frame` passes on to `haptics::on_frame`.

use crate::features::haptics::PadEvents;
use crate::features::profiles::{self, Follower};
use crate::features::{DeviceNeeds, Need};
use crate::reader::PcOutput;
use crate::store::JsonStore;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, State};
use triton_hid::buttons::Button;
use vpad::Target;
use vpad::kbm::MouseButton;

mod engine;
mod settings;

pub use engine::*;
pub use settings::*;

// ---------- Runtime (reader thread) ----------

/// Settings with key ids already parsed, so `on_frame` never parses strings.
#[derive(Default)]
struct Compiled {
    s: PadSettings,
    /// Target for each slot bit (0..=15).
    targets: [Option<Target>; 16],
    /// Joystick mode: the pad stick it drives (0 = left, 1 = right).
    stick_index: usize,
    /// Joystick mode: pad button bits the pad press holds (L3 / R3 by default).
    pad_press: u32,
}

impl Compiled {
    /// `side`: 0 = left trackpad, 1 = right.
    fn new(s: PadSettings, side: usize) -> Self {
        let s = s.sanitized(); // fills `press` from an old `click`
        let mut targets = [None; 16];
        let keys: &[String] = match s.mode {
            Mode::Dpad => &s.dpad_keys,
            Mode::Grid => &s.grid_keys,
            _ => &[],
        };
        for (t, k) in targets.iter_mut().zip(keys) {
            *t = Target::parse(k);
        }
        let stick_index = match s.stick {
            StickSide::Auto => side.min(1),
            StickSide::Left => 0,
            StickSide::Right => 1,
        };
        let mut pad_press = 0;
        match s.mode {
            Mode::Off => {}
            Mode::Joystick => {
                let id = s.stick_press.trim();
                if id == STICK_PRESS_AUTO {
                    pad_press = crate::gamepad::bit(if stick_index == 0 { crate::gamepad::Button::L3 } else { crate::gamepad::Button::R3 });
                } else {
                    pad_press = super::pad::pad_bits(id).unwrap_or(0);
                    targets[15] = Target::parse(id);
                }
            }
            _ => targets[15] = s.press.as_deref().and_then(Target::parse),
        }
        Self { s, targets, stick_index, pad_press }
    }
}

/// What the preview in the UI shows for one pad.
#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct PadLive {
    touch: bool,
    click: bool,
    /// -1..=1, +y up.
    x: f32,
    y: f32,
    /// Slots being held (D-pad bits / grid cell bits / click).
    active: u16,
    /// Joystick mode: the deflection sent to the pad stick (-1..=1, +y up).
    stick: (f32, f32),
}

/// What the trackpads in Joystick mode give the virtual controller this report.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct StickFeed {
    /// Deflection for the left / right stick (-1..=1, +y up); None = no pad drives it.
    pub sticks: [Option<(f32, f32)>; 2],
    /// Pad button bits held by pad presses (L3 / R3 by default).
    pub buttons: u32,
    /// Left / right trackpad is acting as a stick (touched, Joystick mode): the game doesn't
    /// also get it as a touchpad.
    pub joystick: [bool; 2],
}

impl StickFeed {
    const NONE: Self = Self { sticks: [None, None], buttons: 0, joystick: [false; 2] };

    /// Adds one pad's deflection to `stick`; when both pads drive the same stick the bigger one wins.
    fn add(&mut self, stick: usize, v: (f32, f32)) {
        let slot = &mut self.sticks[stick.min(1)];
        if slot.is_none_or(|o| v.0.hypot(v.1) > o.0.hypot(o.1)) {
            *slot = Some(v);
        }
    }
}

/// Latest feed and when it was written (the reader thread writes it in `on_frame`, then reads it
/// in `pad::build_pad_state` the same loop); None = no pad is a joystick right now.
static FEED: Mutex<(StickFeed, Option<Instant>)> = Mutex::new((StickFeed::NONE, None));
/// A feed older than this is ignored (controller gone, or the pads left Joystick mode).
const FEED_FRESH: Duration = Duration::from_millis(150);

/// The trackpads' joystick output for the virtual pad (all None when no pad is a joystick).
pub fn feed() -> StickFeed {
    let g = FEED.lock().unwrap();
    if g.1.is_some_and(|t| t.elapsed() < FEED_FRESH) { g.0 } else { StickFeed::NONE }
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct TrackpadLive {
    /// True while state reports are arriving.
    connected: bool,
    left: PadLive,
    right: PadLive,
}

#[derive(Default)]
struct Inner {
    pads: [Compiled; 2],
    engines: [Engine; 2],
    /// Each pad's click, as decided from pressure on the last report.
    clicked: [bool; 2],
    outputs: vpad::Outputs,
    held: [u16; 2],
    /// Last D-pad / grid zone bits per pad (for "entered a new zone" haptics).
    zones: [u16; 2],
    live: [PadLive; 2],
    last_frame: Option<Instant>,
    /// The last report wrote a joystick feed (so the next one must refresh or clear it).
    feeding: bool,
}

impl Inner {
    fn configure(&mut self, s: &TrackpadSettings) {
        self.pads = [Compiled::new(s.left.clone(), 0), Compiled::new(s.right.clone(), 1)];
        self.reset();
    }

    /// Forgets the fingers and lets go of everything held (new settings, or the controller left).
    fn reset(&mut self) {
        self.engines = Default::default();
        self.outputs.release_all();
        self.held = [0; 2];
        self.feeding = false;
        *FEED.lock().unwrap() = (StickFeed::NONE, None);
    }
}

pub struct Runtime(Mutex<Inner>);

type Store = JsonStore<TrackpadSettings>;

/// Runs the profile's settings `s` now, with a game's changes on top (held keys are let go).
fn apply(app: &AppHandle, s: &TrackpadSettings) {
    let s = runtime_settings(app, s);
    if let Some(rt) = app.try_state::<Runtime>() {
        rt.0.lock().unwrap().configure(&s);
    }
    if let Some(n) = app.try_state::<DeviceNeeds>() {
        n.set("trackpad", Need::LizardOff, s.any_on());
    }
}

/// Profile switched: load the new profile's settings and apply them now.
fn reload(app: &AppHandle) {
    if let Some(store) = app.try_state::<Store>() {
        apply(app, &store.switch_to(profiles::settings_path(app, "trackpad")));
    }
}

pub fn setup(app: &AppHandle) -> anyhow::Result<()> {
    let store = Store::at(profiles::follow(app, Follower { name: "trackpad", reload, summary })?);
    app.manage(Runtime(Mutex::new(Inner::default())));
    apply(app, &store.get());
    app.manage(store);
    // on_frame stops when the controller goes away; release anything still held then.
    let app = app.clone();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_millis(150));
            let rt = app.state::<Runtime>();
            let mut r = rt.0.lock().unwrap();
            if r.last_frame.is_some_and(|t| t.elapsed() > Duration::from_millis(300)) {
                r.last_frame = None;
                r.live = Default::default();
                r.reset();
            }
        }
    });
    Ok(())
}

/// Reader-thread hook (every state report). Returns what each pad did, for `haptics::on_frame`.
pub fn on_frame(app: &AppHandle, f: &super::Frame) -> [PadEvents; 2] {
    let mut feel = [PadEvents::default(); 2];
    let Some(rt) = app.try_state::<Runtime>() else { return feel };
    let pc = app.try_state::<PcOutput>();
    let send = pc.as_ref().is_none_or(|p| p.active());
    let keys = pc.as_ref().is_none_or(|p| p.keys_active());
    let st = f.state;
    let sides = [
        (Button::LeftPadTouch, Button::LeftPadClick, st.left_pad_pressure, st.left_pad_x, st.left_pad_y),
        (Button::RightPadTouch, Button::RightPadClick, st.right_pad_pressure, st.right_pad_x, st.right_pad_y),
    ];
    let dt = f.dt.as_secs_f32();
    let (mut mx, mut my, mut wheel) = (0, 0, 0);
    {
        let mut guard = rt.0.lock().unwrap();
        let r = &mut *guard;
        let now = Instant::now();
        r.last_frame = Some(now);
        let mut want = [0u16; 2];
        let mut sticks = StickFeed::NONE;
        let mut any_stick = false;
        for (i, (touch, click, pressure, x, y)) in sides.into_iter().enumerate() {
            let mut inp = Input { touch: f.held(touch), click: f.held(click), pressure: pressure as f32, x: x as f32, y: y as f32 };
            // The click is decided from pressure (unless "Firm"); haptics click on its edges.
            let before = r.clicked[i];
            inp.click = r.pads[i].s.click_pressure.click(before, inp.touch, inp.click, inp.pressure);
            r.clicked[i] = inp.click;
            let step = r.engines[i].step(&r.pads[i].s, inp, dt);
            let zone = if matches!(r.pads[i].s.mode, Mode::Dpad | Mode::Grid) { step.slots & !CLICK_SLOT } else { 0 };
            feel[i] = PadEvents {
                touch: inp.touch,
                x,
                y,
                pressed: inp.click && !before,
                released: !inp.click && before,
                travel: step.travel,
                gliding: step.gliding,
                notches: step.wheel,
                zone_entered: (zone != 0 && zone != r.zones[i]) || step.edge,
            };
            r.zones[i] = zone;
            // Joystick output goes to the virtual pad whether or not key/mouse output is on.
            if let Some(v) = step.stick {
                any_stick = true;
                sticks.joystick[i] = true;
                sticks.add(r.pads[i].stick_index, v);
                if step.slots & CLICK_SLOT != 0 {
                    sticks.buttons |= r.pads[i].pad_press;
                }
            }
            if send {
                mx += step.mouse.0;
                my += step.mouse.1;
                wheel += step.wheel;
                want[i] = step.slots;
            }
            r.live[i] = PadLive {
                touch: inp.touch,
                click: inp.click,
                x: if inp.touch { norm(inp.x) } else { 0.0 },
                y: if inp.touch { norm(inp.y) } else { 0.0 },
                active: want[i],
                stick: step.stick.unwrap_or_default(),
            };
        }
        if any_stick || r.feeding {
            *FEED.lock().unwrap() = (sticks, any_stick.then_some(now));
            r.feeding = any_stick;
        }
        if want != r.held {
            let mut targets: Vec<Target> = Vec::with_capacity(4);
            for (pad, mask) in r.pads.iter().zip(want) {
                for (bit, t) in pad.targets.iter().enumerate() {
                    if let Some(t) = t.filter(|t| mask & (1 << bit) != 0 && !targets.contains(t)) {
                        targets.push(t);
                    }
                }
            }
            r.outputs.apply(&crate::reader::allowed_targets(targets, keys));
            r.held = want;
        }
    }
    vpad::kbm::mouse_move(mx, my);
    // vpad only has one-notch wheel presses; a big turn is sent as several notches.
    let notch = if wheel > 0 { MouseButton::WheelUp } else { MouseButton::WheelDown };
    for _ in 0..wheel.unsigned_abs() {
        vpad::kbm::mouse(notch, true);
    }
    feel
}

// ---------- Commands ----------

#[tauri::command]
pub fn get_trackpad_settings(store: State<Store>) -> TrackpadSettings {
    let s = store.get();
    TrackpadSettings { left: s.left.sanitized(), right: s.right.sanitized() }
}

/// Saves (into the active profile) and applies both pads' settings. Returns them as saved
/// (values clamped, unknown keys blanked).
#[tauri::command]
pub fn set_trackpad_settings(app: AppHandle, store: State<Store>, settings: TrackpadSettings) -> TrackpadSettings {
    let s = TrackpadSettings { left: settings.left.sanitized(), right: settings.right.sanitized() };
    store.update(|v| *v = s.clone());
    apply(&app, &s);
    s
}

/// Finger position and held outputs for the preview (poll ~20 times a second while visible).
#[tauri::command]
pub fn get_trackpad_live(rt: State<Runtime>) -> TrackpadLive {
    let r = rt.0.lock().unwrap();
    let connected = r.last_frame.is_some_and(|t| t.elapsed() < Duration::from_millis(500));
    TrackpadLive { connected, left: r.live[0], right: r.live[1] }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 0.004;
    const LIFTED: Input = Input { touch: false, click: false, pressure: 0.0, x: 0.0, y: 0.0 };

    /// The lift-off guard and edge spin are off here so other tests see each move at once; they
    /// have their own tests.
    fn pad(mode: Mode) -> PadSettings {
        PadSettings { mode, lift_guard: false, edge_spin: 0.0, ..Default::default() }
    }
    fn at(x: f32, y: f32) -> Input {
        Input { touch: true, click: false, pressure: 500.0, x, y }
    }

    #[test]
    fn trackpad_first_touch_does_not_jump() {
        let s = pad(Mode::Mouse);
        let mut e = Engine::default();
        // Finger lands somewhere: no movement during the settle reports.
        assert_eq!(e.step(&s, at(20000.0, -20000.0), DT).mouse, (0, 0));
        assert_eq!(e.step(&s, at(20640.0, -20000.0), DT).mouse, (0, 0));
        // Then 640 units right = 10 px at sensitivity 1.
        assert_eq!(e.step(&s, at(21280.0, -20000.0), DT).mouse, (10, 0));
        // Finger up (+y raw) moves the cursor up (screen -y).
        assert_eq!(e.step(&s, at(21280.0, -19360.0), DT).mouse, (0, -10));
    }

    #[test]
    fn trackpad_subpixel_moves_add_up() {
        let s = pad(Mode::Mouse);
        let mut e = Engine::default();
        e.step(&s, at(0.0, 0.0), DT);
        e.step(&s, at(0.0, 0.0), DT);
        // 16 units = 0.25 px per report: one pixel every 4 reports, nothing lost.
        let total: i32 = (1..=40).map(|i| e.step(&s, at(16.0 * i as f32, 0.0), DT).mouse.0).sum();
        assert_eq!(total, 10);
    }

    #[test]
    fn trackpad_big_single_report_jump_is_ignored() {
        let s = pad(Mode::Mouse);
        let mut e = Engine::default();
        for _ in 0..3 {
            e.step(&s, at(-30000.0, 0.0), DT);
        }
        assert_eq!(e.step(&s, at(30000.0, 0.0), DT).mouse, (0, 0));
    }

    #[test]
    fn trackpad_acceleration_boosts_fast_swipes_only() {
        let run = |accel: f32, step: f32| {
            let s = PadSettings { acceleration: accel, ..pad(Mode::Mouse) };
            let mut e = Engine::default();
            (0..50).map(|i| e.step(&s, at(step * i as f32 - 30000.0, 0.0), DT).mouse.0).sum::<i32>()
        };
        assert!(run(1.0, 1000.0) > run(0.0, 1000.0) * 3 / 2, "fast swipe should be boosted");
        let slow = (run(1.0, 10.0) - run(0.0, 10.0)).abs();
        assert!(slow <= 1, "slow moves stay almost unchanged, got diff {slow}");
    }

    /// A slow aim, a stop, then the roll of a lifting thumb (per-report moves taken from a
    /// recorded lift: still, then 120, 300, 580, 510 units in the last 16 ms), then the lift.
    fn aim_then_lift(s: &PadSettings) -> (i32, Engine) {
        let mut e = Engine::default();
        let mut x = -5000.0;
        let mut px = 0;
        for i in 0..150 {
            if i < 100 {
                x += 8.0; // 2000 units/s: a slow aim
            } else {
                x += if i % 2 == 0 { 150.0 } else { -150.0 }; // a resting thumb jitters (recorded)
            }
            px += e.step(s, at(x, 0.0), DT).mouse.0;
        }
        let before = px;
        for roll in [120.0, 300.0, 580.0, 510.0] {
            x += roll;
            px += e.step(s, at(x, 0.0), DT).mouse.0;
        }
        px += e.step(s, LIFTED, DT).mouse.0;
        (px - before, e)
    }

    #[test]
    fn trackpad_lift_guard_drops_the_roll_of_a_lifting_thumb() {
        let on = PadSettings { lift_guard: true, ..pad(Mode::Mouse) };
        let (slip, _) = aim_then_lift(&on);
        assert_eq!(slip, 0, "the cursor stays where you aimed");
        let (slip, _) = aim_then_lift(&pad(Mode::Mouse));
        assert!(slip >= 20, "without the guard the roll moves it ({slip} px)");
        // The slow aim itself still arrives in full (it only waits 20 ms).
        let mut e = Engine::default();
        let total: i32 = (0..150).map(|i| e.step(&on, at(-5000.0 + 8.0 * i.min(100) as f32, 0.0), DT).mouse.0).sum();
        assert!((total - 12).abs() <= 1, "aim of 800 units = 12.5 px, got {total}");
        // With trackball on, the roll does not start a glide.
        let tb = PadSettings { trackball: true, ..on };
        let (_, e) = aim_then_lift(&tb);
        assert!(!e.gliding);
    }

    #[test]
    fn trackpad_lift_guard_lets_fast_moves_through_at_once() {
        let on = PadSettings { lift_guard: true, trackball: true, ..pad(Mode::Mouse) };
        let off = PadSettings { lift_guard: false, ..on.clone() };
        let (mut a, mut b) = (Engine::default(), Engine::default());
        let (mut pa, mut pb) = (0, 0);
        for i in 0..20 {
            let p = at(i as f32 * 800.0 - 8000.0, 0.0);
            pa += a.step(&on, p, DT).mouse.0;
            pb += b.step(&off, p, DT).mouse.0;
        }
        assert!(pa >= pb - 30, "a flick is held at most at its very start ({pa} vs {pb} px)");
        a.step(&on, LIFTED, DT);
        assert!(a.gliding, "a flick still glides");
    }

    #[test]
    fn trackpad_lift_guard_keeps_the_camera_still_when_lifting() {
        let cam = |guard: bool| PadSettings { stick_style: StickStyle::Camera, camera_glide: 0.0, lift_guard: guard, ..pad(Mode::Joystick) };
        let run = |s: &PadSettings| {
            let mut e = Engine::default();
            for _ in 0..50 {
                e.step(s, at(1000.0, 0.0), DT); // resting on a target
            }
            let mut x = 1000.0;
            let mut moved = false;
            for roll in [120.0, 300.0, 580.0, 510.0] {
                x += roll;
                moved |= e.step(s, at(x, 0.0), DT).stick.unwrap().0 != 0.0;
            }
            moved |= e.step(s, LIFTED, DT).stick.unwrap().0 != 0.0;
            moved
        };
        assert!(!run(&cam(true)), "the guard keeps the stick centred through the roll");
        assert!(run(&cam(false)), "without it the roll turns the camera");
    }

    fn flick(s: &PadSettings) -> Engine {
        let mut e = Engine::default();
        for i in 0..20 {
            e.step(s, at(i as f32 * 800.0 - 8000.0, 0.0), DT);
        }
        e
    }

    #[test]
    fn trackpad_trackball_glides_then_stops() {
        let s = PadSettings { trackball: true, friction: 0.5, ..pad(Mode::Mouse) };
        let mut e = flick(&s);
        let first: i32 = (0..10).map(|_| e.step(&s, LIFTED, DT).mouse.0).sum();
        assert!(first > 0, "keeps moving after the finger lifts");
        let mut late = 0;
        for _ in 0..2000 {
            late = e.step(&s, LIFTED, DT).mouse.0;
        }
        assert_eq!(late, 0, "glide decays to a stop");
        assert!(!e.gliding);
        // More friction, shorter glide.
        let glide = |friction: f32| {
            let s = PadSettings { trackball: true, friction, ..pad(Mode::Mouse) };
            let mut e = flick(&s);
            (0..2000).map(|_| e.step(&s, LIFTED, DT).mouse.0).sum::<i32>()
        };
        assert!(glide(0.0) > glide(1.0) * 3);
    }

    #[test]
    fn trackpad_no_glide_without_trackball_and_touch_stops_glide() {
        let s = pad(Mode::Mouse);
        let mut e = flick(&s);
        assert_eq!(e.step(&s, LIFTED, DT).mouse, (0, 0));

        let s = PadSettings { trackball: true, ..pad(Mode::Mouse) };
        let mut e = flick(&s);
        e.step(&s, LIFTED, DT);
        assert!(e.gliding);
        assert_eq!(e.step(&s, at(0.0, 0.0), DT).mouse, (0, 0));
        assert!(!e.gliding);
    }

    #[test]
    fn trackpad_bursty_reports_give_similar_glide_speed() {
        // Same finger motion, delivered evenly or in bursts of 2 (dt 8 ms then 0).
        let s = PadSettings { trackball: true, ..pad(Mode::Mouse) };
        let mut even = Engine::default();
        let mut burst = Engine::default();
        for i in 0..40 {
            let p = at(i as f32 * 400.0 - 8000.0, 0.0);
            even.step(&s, p, DT);
            burst.step(&s, p, if i % 2 == 0 { 2.0 * DT } else { 0.0 });
        }
        let (a, b) = (even.vel.0, burst.vel.0);
        assert!((a - b).abs() / a < 0.2, "even {a} vs burst {b}");
    }

    #[test]
    fn trackpad_press_gate_light_medium_firm() {
        use ClickPressure::*;
        assert!(!Medium.click(false, true, false, 5000.0));
        assert!(Medium.click(false, true, false, 5600.0), "clicks before the firmware bit");
        assert!(Medium.click(true, true, false, 4000.0), "hysteresis keeps it down");
        assert!(!Medium.click(true, true, false, 3000.0), "releases below the off level");
        assert!(Light.click(false, true, false, 3600.0));
        assert!(!Firm.click(false, true, false, 9000.0), "firm follows the controller bit only");
        assert!(Firm.click(false, true, true, 9000.0));
        assert!(!Light.click(false, false, false, 9000.0), "no touch, no click");
    }

    #[test]
    fn trackpad_steady_click_holds_pointer_then_allows_drag() {
        let s = PadSettings { mode: Mode::Mouse, ..PadSettings::default() };
        let mut e = Engine::default();
        for i in 0..5 { e.step(&s, at(i as f32 * 100.0, 0.0), DT); }
        // pressing (pressure rises) while the thumb wobbles 600 units: pointer must not move
        let mut moved = 0;
        for i in 0..10 {
            let inp = Input { pressure: 6000.0, click: i > 3, ..at(500.0 + i as f32 * 60.0, 0.0) };
            moved += e.step(&s, inp, DT).mouse.0.abs();
        }
        assert_eq!(moved, 0, "steady click keeps the pointer still");
        // a long slide while clicked becomes a drag
        let mut dragged = 0;
        for i in 0..20 {
            let inp = Input { pressure: 6000.0, click: true, ..at(1100.0 + i as f32 * 400.0, 0.0) };
            dragged += e.step(&s, inp, DT).mouse.0;
        }
        assert!(dragged > 0, "dragging moves the pointer");
    }

    #[test]
    fn trackpad_press_slot_in_mouse_scroll_and_touch_zones() {
        let slots = |s: PadSettings| Engine::default().step(&s, Input { click: true, ..at(0.0, 0.0) }, DT).slots;
        assert_eq!(slots(pad(Mode::Mouse)), CLICK_SLOT);
        assert_eq!(slots(PadSettings { press: Some(String::new()), ..pad(Mode::Mouse) }), 0);
        assert_eq!(slots(pad(Mode::Scroll)), CLICK_SLOT);
        assert_eq!(slots(pad(Mode::Dpad)) & CLICK_SLOT, 0, "press picks the zone");
        assert_eq!(slots(PadSettings { activation: Activation::Touch, ..pad(Mode::Dpad) }) & CLICK_SLOT, CLICK_SLOT);
        assert_eq!(slots(pad(Mode::Off)), 0);
    }

    #[test]
    fn trackpad_old_click_setting_becomes_press() {
        let old: PadSettings = serde_json::from_str(r#"{"mode":"mouse","click":"right"}"#).unwrap();
        assert_eq!(old.sanitized().press.as_deref(), Some("Mouse:Right"));
        let none: PadSettings = serde_json::from_str(r#"{"mode":"mouse","click":"none"}"#).unwrap();
        assert_eq!(none.sanitized().press.as_deref(), Some(""));
        let json = serde_json::to_string(&PadSettings::default()).unwrap();
        assert!(json.contains("\"press\":\"Mouse:Left\"") && !json.contains("\"click\":"), "{json}");
    }

    #[test]
    fn trackpad_scroll_notches_from_vertical_swipe() {
        let s = pad(Mode::Scroll);
        let mut e = Engine::default();
        e.step(&s, at(0.0, -10000.0), DT);
        e.step(&s, at(0.0, -10000.0), DT);
        // Swipe up 3.5 notches' worth: 3 notches up, the half is kept.
        let up: i32 = (1..=7).map(|i| e.step(&s, at(0.0, -10000.0 + 2048.0 * i as f32), DT).wheel).sum();
        assert_eq!(up, 3);
        // Half a notch more completes the 4th.
        assert_eq!(e.step(&s, at(0.0, -10000.0 + 2048.0 * 8.0), DT).wheel, 1);
        // Lifting drops any partial notch.
        e.step(&s, at(0.0, 7000.0), DT);
        e.step(&s, LIFTED, DT);
        assert_eq!(e.scroll_acc, 0.0);

        // Inverted: swiping up scrolls down. 10 reports = 2 settle + 8 moves of one notch.
        let s = PadSettings { invert_scroll: true, ..pad(Mode::Scroll) };
        let mut e = Engine::default();
        let w: i32 = (0..10).map(|i| e.step(&s, at(0.0, i as f32 * 4096.0 - 20000.0), DT).wheel).sum();
        assert_eq!(w, -8);
    }

    #[test]
    fn trackpad_circular_scroll_clockwise_is_down() {
        let s = PadSettings { circular: true, ..pad(Mode::Scroll) };
        let mut e = Engine::default();
        let r = 25000.0;
        // Clockwise (+y up) quarter turn starting at the top, in 2° steps.
        let w: i32 = (0..=45)
            .map(|i| {
                let a = std::f32::consts::FRAC_PI_2 - (i as f32 * 2.0).to_radians();
                e.step(&s, at(r * a.cos(), r * a.sin()), DT).wheel
            })
            .sum();
        // 86° counted (settle reports skipped) / 22.5° per notch = 3 notches, downward.
        assert_eq!(w, -3);
        // Wrapping past ±180° doesn't produce a huge jump.
        assert!((wrap_angle(3.1 - (-3.1)) - (6.2 - std::f32::consts::TAU)).abs() < 1e-4);
        // Near the centre nothing scrolls.
        let mut e = Engine::default();
        let w: i32 =
            (0..60).map(|i| e.step(&s, at(3000.0 * (i as f32).cos(), 3000.0 * (i as f32).sin()), DT).wheel).sum();
        assert_eq!(w, 0);
    }

    #[test]
    fn trackpad_dpad_zones_and_grid_cells() {
        let d = 0.3;
        assert_eq!(dpad_mask(0.0, 0.0, false, d), 0);
        assert_eq!(dpad_mask(0.1, 0.1, false, d), 0, "inside dead zone");
        assert_eq!(dpad_mask(0.0, 0.9, false, d), UP);
        assert_eq!(dpad_mask(0.0, -0.9, false, d), DOWN);
        assert_eq!(dpad_mask(-0.9, 0.2, false, d), LEFT);
        assert_eq!(dpad_mask(0.9, -0.2, false, d), RIGHT);
        assert_eq!(dpad_mask(0.6, 0.6, true, d), UP | RIGHT);
        assert_eq!(dpad_mask(-0.6, -0.6, true, d), DOWN | LEFT);
        assert_eq!(dpad_mask(-0.9, 0.05, true, d), LEFT);
        assert_eq!(dpad_mask(0.6, -0.6, true, d), DOWN | RIGHT);
        assert_eq!(grid_cell(-0.9, 0.9), 0);
        assert_eq!(grid_cell(0.0, 0.9), 1);
        assert_eq!(grid_cell(0.9, 0.9), 2);
        assert_eq!(grid_cell(0.0, 0.0), 4);
        assert_eq!(grid_cell(-1.0, -1.0), 6);
        assert_eq!(grid_cell(1.0, -1.0), 8);
    }

    #[test]
    fn trackpad_dpad_click_activation_latches_zone() {
        let s = pad(Mode::Dpad); // click activation by default
        let mut e = Engine::default();
        let p = at(0.0, 30000.0);
        for _ in 0..3 {
            assert_eq!(e.step(&s, p, DT).slots, 0, "touch alone does nothing in click mode");
        }
        assert_eq!(e.step(&s, Input { click: true, ..p }, DT).slots, UP);
        // Sliding while still clicked keeps the clicked zone.
        assert_eq!(e.step(&s, Input { click: true, ..at(30000.0, 0.0) }, DT).slots, UP);
        assert_eq!(e.step(&s, at(30000.0, 0.0), DT).slots, 0);
    }

    #[test]
    fn trackpad_grid_touch_activation_follows_finger() {
        let s = PadSettings { activation: Activation::Touch, ..pad(Mode::Grid) };
        let mut e = Engine::default();
        // The first touched report is ignored; zones use the position from the second on.
        assert_eq!(e.step(&s, at(-30000.0, 30000.0), DT).slots, 0, "settling");
        assert_eq!(e.step(&s, at(-30000.0, 30000.0), DT).slots, 1 << 0);
        assert_eq!(e.step(&s, at(30000.0, -30000.0), DT).slots, 1 << 8);
        assert_eq!(e.step(&s, LIFTED, DT).slots, 0);
    }

    #[test]
    fn trackpad_compiled_targets_and_sanitize() {
        let mut s = pad(Mode::Dpad);
        s.dpad_keys[1] = "Key:Nope".into();
        s.sensitivity = 99.0;
        let s = s.sanitized();
        assert_eq!(s.dpad_keys[1], "");
        assert_eq!(s.sensitivity, 5.0);
        let c = Compiled::new(s, 0);
        assert!(c.targets[0].is_some());
        assert!(c.targets[1].is_none());
        let c = Compiled::new(pad(Mode::Mouse), 0);
        assert_eq!(c.targets[15], Some(Target::Mouse(MouseButton::Left)));
    }

    #[test]
    fn trackpad_profile_files_and_summary() {
        let d = crate::store::test_dir("trackpad");
        let (a, b) = (d.join("profiles/1/trackpad.json"), d.join("profiles/2/trackpad.json"));
        let store = Store::at(a.clone());
        store.update(|s| s.right.mode = Mode::Mouse);
        assert_eq!(summary(&a), vec!["Right pad: mouse".to_string()]);
        // The other profile starts from defaults and saves separately.
        assert_eq!(store.switch_to(b.clone()), TrackpadSettings::default());
        assert_eq!(summary(&b), vec!["Trackpads off".to_string()]);
        store.update(|s| {
            s.left.mode = Mode::Scroll;
            s.right.mode = Mode::Grid;
        });
        assert_eq!(summary(&b), vec!["Left pad: scroll wheel".to_string(), "Right pad: key grid".to_string()]);
        assert_eq!(store.switch_to(a).right.mode, Mode::Mouse);
        let _ = std::fs::remove_dir_all(&d);
    }

    fn stick_pad(style: StickStyle) -> PadSettings {
        PadSettings { stick_style: style, ..pad(Mode::Joystick) }
    }

    #[test]
    fn trackpad_joystick_absolute_follows_thumb_and_centres_on_lift() {
        let s = stick_pad(StickStyle::Absolute);
        let mut e = Engine::default();
        // The first touched report (settling) gives a centred stick, never a jump.
        assert_eq!(e.step(&s, at(30000.0, 0.0), DT).stick, Some((0.0, 0.0)));
        // Past the outer ring (0.75 of the radius): fully right.
        let (x, y) = e.step(&s, at(30000.0, 0.0), DT).stick.unwrap();
        assert!((x - 1.0).abs() < 1e-4 && y.abs() < 1e-4, "{x} {y}");
        // Thumb up (+y) is stick up, about half way between the dead zone and the ring.
        let (x, y) = e.step(&s, at(0.0, 0.435 * FULL), DT).stick.unwrap();
        assert!(x.abs() < 1e-4 && (y - 0.5).abs() < 0.01, "{x} {y}");
        // Inside the centre dead zone: centred.
        assert_eq!(e.step(&s, at(2000.0, 1000.0), DT).stick, Some((0.0, 0.0)));
        // Lift: centred at once. No mouse movement in any of it.
        let st = e.step(&s, LIFTED, DT);
        assert_eq!(st.stick, Some((0.0, 0.0)));
        assert_eq!(st.mouse, (0, 0));
        assert_eq!(absolute_stick(0.6, 0.6, 0.12, 0.75), (0.6 / 0.6f32.hypot(0.6), 0.6 / 0.6f32.hypot(0.6)));
    }

    #[test]
    fn trackpad_joystick_camera_uses_swipe_speed_and_decays() {
        let s = stick_pad(StickStyle::Camera);
        let mut e = Engine::default();
        // A steady swipe right of 100 units per 4 ms report = 25,000 units/s.
        let mut last = (0.0, 0.0);
        for i in 0..40 {
            let st = e.step(&s, at(i as f32 * 100.0 - 10000.0, 0.0), DT);
            assert_eq!(st.mouse, (0, 0), "a joystick pad never moves the mouse");
            last = st.stick.unwrap();
        }
        let want = 0.15 + 0.85 * (25000.0 / CAMERA_FULL);
        assert!((last.0 - want).abs() < 0.03 && last.1.abs() < 1e-3, "{last:?} vs {want}");
        // Holding still: back to centre quickly.
        let mut held = last;
        for _ in 0..50 {
            held = e.step(&s, at(3900.0 - 10000.0, 0.0), DT).stick.unwrap();
        }
        assert_eq!(held, (0.0, 0.0));
        // Flick and lift: keeps turning a moment, then stops.
        e.step(&s, LIFTED, DT);
        for i in 0..20 {
            e.step(&s, at(i as f32 * -150.0, 0.0), DT);
        }
        let after = e.step(&s, LIFTED, DT).stick.unwrap();
        assert!(after.0 < -0.3, "glides after the lift: {after:?}");
        let mut end = after;
        for _ in 0..500 {
            end = e.step(&s, LIFTED, DT).stick.unwrap();
        }
        assert_eq!(end, (0.0, 0.0));
        // Faster swipe = more deflection, capped at full.
        assert!(camera_stick(30000.0, 0.0, 1.0, 0.15).0 > camera_stick(10000.0, 0.0, 1.0, 0.15).0);
        assert_eq!(camera_stick(400000.0, 0.0, 1.0, 0.15), (1.0, 0.0));
    }

    #[test]
    fn trackpad_camera_keeps_turning_while_the_thumb_rests_on_the_rim() {
        let s = PadSettings { edge_spin: 0.5, ..stick_pad(StickStyle::Camera) };
        let mut e = Engine::default();
        let stick = |e: &mut Engine, x: f32, y: f32| e.step(&s, at(x * FULL, y * FULL), DT).stick.unwrap();
        // Swipe right onto the rim, then rest there: keeps turning right at the edge-spin tilt.
        for i in 0..30 {
            stick(&mut e, 0.1 + i as f32 * 0.025, 0.0);
        }
        let mut held = (0.0, 0.0);
        for _ in 0..200 {
            held = stick(&mut e, 0.85, 0.0);
        }
        assert!((held.0 - 0.5).abs() < 1e-3 && held.1.abs() < 1e-3, "{held:?}");
        // Slide up along the rim: the turn follows the slide.
        for i in 0..20 {
            stick(&mut e, 0.85, i as f32 * 0.02);
        }
        for _ in 0..100 {
            held = stick(&mut e, 0.85, 0.38);
        }
        assert!(held.1 > 0.45 && held.0.abs() < 0.1, "steers up: {held:?}");
        // Back inside the rim: stops like before.
        for _ in 0..100 {
            held = stick(&mut e, 0.3, 0.0);
        }
        assert_eq!(held, (0.0, 0.0));
        // Lifting stops it.
        e.step(&s, LIFTED, DT);
        // A thumb put down on the rim without a swipe does nothing.
        for _ in 0..100 {
            held = stick(&mut e, -0.9, 0.0);
        }
        assert_eq!(held, (0.0, 0.0));
        // Off (0): resting on the rim stops as before.
        let off = PadSettings { edge_spin: 0.0, ..s.clone() };
        let mut e = Engine::default();
        for i in 0..30 {
            e.step(&off, at((0.1 + i as f32 * 0.025) * FULL, 0.0), DT);
        }
        for _ in 0..200 {
            held = e.step(&off, at(0.85 * FULL, 0.0), DT).stick.unwrap();
        }
        assert_eq!(held, (0.0, 0.0));
    }

    #[test]
    fn trackpad_joystick_press_is_stick_click_by_default() {
        let s = stick_pad(StickStyle::Absolute);
        let left = Compiled::new(s.clone(), 0);
        let right = Compiled::new(s.clone(), 1);
        use crate::gamepad::{Button, bit};
        assert_eq!((left.stick_index, left.pad_press), (0, bit(Button::L3)));
        assert_eq!((right.stick_index, right.pad_press), (1, bit(Button::R3)));
        assert!(right.targets[15].is_none(), "the press is not a mouse click");
        // Left pad driving the right stick clicks R3; a key press is a key; "" is nothing.
        let c = Compiled::new(PadSettings { stick: StickSide::Right, ..s.clone() }, 0);
        assert_eq!((c.stick_index, c.pad_press), (1, bit(Button::R3)));
        let c = Compiled::new(PadSettings { stick_press: "A".into(), ..s.clone() }, 0);
        assert_eq!(c.pad_press, bit(Button::A));
        let c = Compiled::new(PadSettings { stick_press: "Key:Space".into(), ..s.clone() }, 0);
        assert_eq!(c.pad_press, 0);
        assert!(c.targets[15].is_some());
        let none = PadSettings { stick_press: String::new(), ..s.clone() };
        let click = Input { click: true, ..at(0.0, 0.0) };
        assert_eq!(Engine::default().step(&none, click, DT).slots, 0);
        assert_eq!(Engine::default().step(&s, click, DT).slots, CLICK_SLOT);
        // Unknown ids fall back to the stick click.
        let bad = PadSettings { stick_press: "Nope".into(), ..s }.sanitized();
        assert_eq!(bad.stick_press, STICK_PRESS_AUTO);
    }

    #[test]
    fn trackpad_joystick_haptic_events() {
        // Absolute: an edge when leaving the centre and when reaching full tilt, not while held there.
        let s = PadSettings { stick_style: StickStyle::Absolute, ..pad(Mode::Joystick) };
        let mut e = Engine::default();
        let edges: Vec<bool> = [0.0, 0.0, 0.3, 0.5, 0.95, 0.95, 0.2, 0.0]
            .iter()
            .map(|&x| e.step(&s, at(x * FULL, 0.0), DT).edge)
            .collect();
        assert_eq!(edges, vec![false, false, true, false, true, false, false, false]);
        assert!(e.step(&s, LIFTED, DT).stick == Some((0.0, 0.0)));
        assert!(!e.step(&s, at(0.5 * FULL, 0.0), DT).edge, "settling report");
        assert!(e.step(&s, at(0.5 * FULL, 0.0), DT).edge, "a new touch ticks again");
        // Camera: finger travel is reported (for travel ticks at the profile's spacing).
        let c = PadSettings { stick_style: StickStyle::Camera, ..pad(Mode::Joystick) };
        let mut e = Engine::default();
        e.step(&c, at(0.0, 0.0), DT);
        e.step(&c, at(0.0, 0.0), DT);
        assert_eq!(e.step(&c, at(300.0, 400.0), DT).travel, 500.0);
    }

    #[test]
    fn trackpad_game_overrides_apply_on_top_of_the_profile() {
        // The user's desktop pads: left circular scroll, right mouse with trackball.
        let profile = TrackpadSettings {
            left: PadSettings { mode: Mode::Scroll, circular: true, ..PadSettings::default() },
            right: PadSettings { mode: Mode::Mouse, trackball: true, sensitivity: 0.8, ..PadSettings::default() },
        };
        let left = PadOverride { mode: Some(Mode::Joystick), stick: StickSide::Left, stick_style: StickStyle::Absolute, press: "L3".into(), ..Default::default() };
        let right = PadOverride { mode: Some(Mode::Joystick), stick: StickSide::Right, stick_style: StickStyle::Camera, press: "Mouse:Left".into(), camera_speed: Some(2.0), ..Default::default() };
        let g = effective(&profile, true, Some([&left, &right]));
        assert_eq!((g.left.mode, g.left.stick, g.left.stick_press.as_str()), (Mode::Joystick, StickSide::Left, "L3"));
        assert_eq!((g.right.stick_style, g.right.stick_press.as_str(), g.right.camera_speed), (StickStyle::Camera, "Mouse:Left", 2.0));
        assert!(g.right.trackball && g.right.sensitivity == 0.8, "everything else comes from the profile");
        let c = Compiled::new(g.right.clone(), 1);
        assert_eq!(c.targets[15], Some(Target::Mouse(MouseButton::Left)), "right pad press = a real left click");
        assert_eq!(c.pad_press, 0);
        assert_eq!(Compiled::new(g.left.clone(), 0).pad_press, crate::gamepad::bit(crate::gamepad::Button::L3));
        // Game gone: back to the profile's pads as they are.
        assert_eq!(effective(&profile, false, None), profile);
        // "Keep the profile's" leaves a pad alone; a non-joystick mode with a press changes the press.
        assert_eq!(apply_override(&profile.left, &PadOverride::default()), profile.left);
        let m = apply_override(&profile.left, &PadOverride { mode: Some(Mode::Mouse), press: "Mouse:Right".into(), ..Default::default() });
        assert_eq!((m.mode, m.press.as_deref()), (Mode::Mouse, Some("Mouse:Right")));
        // A game can set every Trackpads-page setting; the ones it leaves unset stay the profile's.
        let m = apply_override(&profile.right, &PadOverride {
            mode: Some(Mode::Mouse),
            press: "Mouse:Left".into(),
            trackball: Some(false),
            steady_click: Some(false),
            click_pressure: Some(ClickPressure::Light),
            acceleration: Some(9.0),
            ..Default::default()
        });
        assert_eq!((m.trackball, m.steady_click, m.click_pressure), (false, false, ClickPressure::Light));
        assert_eq!((m.sensitivity, m.acceleration), (0.8, 1.0), "unset kept, out of range clamped");
        let s = apply_override(&profile.left, &PadOverride { mode: Some(Mode::Scroll), scroll_speed: Some(2.0), invert_scroll: Some(true), ..Default::default() });
        assert_eq!((s.circular, s.scroll_speed, s.invert_scroll), (true, 2.0, true));
        let j = apply_override(&profile.right, &PadOverride { mode: Some(Mode::Joystick), stick_style: StickStyle::Camera, camera_glide: Some(0.0), ..Default::default() });
        assert_eq!(j.camera_glide, 0.0, "Keeps turning after you lift, set per game");
        // Old files without the new fields still load.
        let old: PadOverride = serde_json::from_str(r#"{"mode":"joystick","stick":"right","camera_glide":0.3}"#).unwrap();
        assert_eq!((old.camera_glide, old.trackball, old.sensitivity), (Some(0.3), None, None));
    }

    #[test]
    fn trackpad_joystick_only_in_games() {
        let s = TrackpadSettings { left: pad(Mode::Joystick), right: pad(Mode::Mouse) };
        assert_eq!(effective(&s, true, None), s);
        let desk = effective(&s, false, None);
        assert_eq!((desk.left.mode, desk.right.mode), (Mode::Off, Mode::Mouse));
        let d = crate::store::test_dir("tp-games");
        let (prof, game) = (d.join("profiles").join("1").join("trackpad.json"), d.join("games").join("default").join("trackpad.json"));
        Store::at(prof.clone()).update(|v| *v = s.clone());
        Store::at(game.clone()).update(|v| *v = s.clone());
        assert_eq!(summary(&prof)[0], "Left pad: joystick (games only)");
        assert_eq!(summary(&game)[0], "Left pad: joystick");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn trackpad_stick_feed_bigger_wins() {
        let mut f = StickFeed::NONE;
        f.add(0, (0.2, 0.0));
        f.add(0, (0.0, -0.9));
        f.add(0, (0.1, 0.1));
        assert_eq!(f.sticks, [Some((0.0, -0.9)), None]);
        let old: TrackpadSettings = serde_json::from_str(r#"{"left":{"mode":"joystick"}}"#).unwrap();
        assert_eq!((old.left.stick, &old.right), (StickSide::Auto, &PadSettings::default()));
        assert!(old.any_on() && !TrackpadSettings::default().any_on());
        assert_eq!(old.summary(), vec!["Left pad: joystick".to_string()]);
    }
}
