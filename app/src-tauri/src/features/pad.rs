//! The virtual controller (an scpad virtual Steam Controller, `crate::gamepad`): mirrors the
//! real controller with remaps applied (all buttons including the back buttons, sticks,
//! triggers, both trackpads, gyro), and forwards game rumble to the controller's motors.
//!
//! While it's on, games started from then on are told to ignore the real controller
//! (`pad_hints.rs`), so each game sees exactly one controller.
//!
//! On/off follows the setup in use (`xbox_pad.json` in the profile's or game's folder,
//! `{"enabled": bool, "controller": ...}`); a desktop profile without that value uses the old
//! global `settings.json` `virtual_pad` (the Controller page's switch shows the value in use, and
//! flipping it saves it into the profile). Game setups always have it (`games::setup`). While
//! it's on, the controller's own mouse emulation (lizard mode) is turned off through `DeviceNeeds`.
//! Which controller games see ([`PadChoice`]) is a game setup's choice; desktop profiles always
//! show the Steam controller.
//! Trackpads in Joystick mode feed the sticks (`trackpad::feed`, bigger deflection wins).

use super::actions::Engine;
use crate::settings::SettingsFile;
use tauri::{AppHandle, Manager};
use hidapi::HidDevice;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use triton_hid::state::{self, State};
use crate::gamepad::{self, Button, HostCommand, PadState, Power, Touch};
use std::sync::Mutex;

/// Shared on/off switch (read by the reader thread every loop).
pub struct PadOutput(pub AtomicBool);
/// Shared Xbox (XInput) switch: the game in front asks for an XInput pad (see [`PadSlot::tick`]).
pub struct PadXInput(pub AtomicBool);

#[derive(Clone, Serialize, PartialEq)]
pub struct PadStatus {
    /// The scpad driver (Windows) or /dev/uhid access (Linux) is there.
    pub available: bool,
    /// Why not, in plain words (None while available).
    pub reason: Option<String>,
    pub enabled: bool,
    /// A virtual pad is plugged in right now.
    pub active: bool,
    pub error: Option<String>,
    /// The setup in use is a game's: it has a controller choice.
    pub game: bool,
    /// The game setup's choice (Automatic for desktop profiles, which don't have one).
    pub controller: PadChoice,
    /// The controller games see now: true = Xbox, false = Steam.
    pub xbox: bool,
}

pub fn setup(app: &AppHandle, prefs: &crate::settings::Settings) {
    app.manage(PadOutput(AtomicBool::new(prefs.virtual_pad)));
    app.manage(PadXInput(AtomicBool::new(false)));
    EMULATOR_SERVER.lock().unwrap().status.enabled = prefs.emulator_server;
    let (available, reason) = availability();
    // The latest status, shown in the UI. Changed through `set_status`, which emits `pad-status`.
    app.manage(Mutex::new(PadStatus { available, reason, enabled: prefs.virtual_pad, active: false, error: None, game: false, controller: PadChoice::Auto, xbox: false }));
}

#[tauri::command]
pub fn get_pad_status(status: tauri::State<Mutex<PadStatus>>) -> PadStatus {
    let mut s = status.lock().unwrap().clone();
    (s.available, s.reason) = availability();
    s
}

fn availability() -> (bool, Option<String>) {
    match gamepad::probe() {
        gamepad::Probe::Available { .. } => (true, None),
        p => (false, Some(p.explain().into())),
    }
}

/// Turns the virtual controller on or off for the active profile.
#[tauri::command]
pub fn set_pad_enabled(app: AppHandle, enabled: bool) {
    if let Some(store) = app.try_state::<ProfileStore>() {
        store.update(|p| p.enabled = Some(enabled));
    } else if let Some(file) = app.try_state::<SettingsFile>() {
        file.update(|s| s.virtual_pad = enabled);
    }
    apply_profile(&app);
}

/// Which controller games see while a game's setup is in use (`xbox_pad.json` "controller").
#[tauri::command]
pub fn set_pad_controller(app: AppHandle, controller: PadChoice) -> Result<(), String> {
    if !super::profiles::in_game(&app) {
        return Err("Desktop profiles always use the Steam controller. Open a game's setup to choose.".into());
    }
    if let Some(store) = app.try_state::<ProfileStore>() {
        store.update(|p| p.controller = Some(controller));
    }
    apply_profile(&app);
    Ok(())
}

// ---------- Per profile ----------

/// Which controller games see while a game's setup is in use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PadChoice {
    /// Told from the engine files next to the game when it can be (`games::engine`), else the
    /// Steam one. The only choice that reads anything from the game's folder.
    #[default]
    Auto,
    /// The Steam controller (SInput): most games, through SDL or Windows.Gaming.Input.
    Steam,
    /// The Xbox (XInput) controller: games that read only XInput (Windows, scpad driver).
    Xbox,
}

/// True when the game whose program is `exe` gets the Xbox controller with `choice`.
pub fn wants_xbox(choice: PadChoice, exe: &str) -> bool {
    match choice {
        PadChoice::Steam => false,
        PadChoice::Xbox => true,
        PadChoice::Auto => !exe.is_empty() && super::games::engine::detect(exe) == Some(super::games::engine::PadApi::XInput),
    }
}

/// File stem of the per-profile setting (`profiles/<n>/xbox_pad.json`; the old name is kept so
/// existing profiles keep their choice).
pub const PROFILE_FILE: &str = "xbox_pad";

#[derive(Debug, Clone, Default, PartialEq, Serialize, serde::Deserialize)]
#[serde(default)]
pub struct PadProfile {
    /// None (no file, or an old one) = use the global `settings.json` `virtual_pad`.
    pub enabled: Option<bool>,
    /// Game setups only: which controller games see. None = Automatic.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub controller: Option<PadChoice>,
}

type ProfileStore = crate::store::JsonStore<PadProfile>;

/// The profile's choice, else the old global one.
pub fn effective(profile: &PadProfile, global: bool) -> bool {
    profile.enabled.unwrap_or(global)
}

fn global(app: &AppHandle) -> bool {
    app.try_state::<SettingsFile>().is_some_and(|f| f.with(|s| s.virtual_pad))
}

/// Applies the active profile's on/off to the reader (plug in / unplug) and the UI.
fn apply_profile(app: &AppHandle) {
    let file = app.try_state::<ProfileStore>().map(|s| s.get()).unwrap_or_default();
    let on = effective(&file, global(app));
    // A game left to Steam Input gets the real controller through Steam only.
    let on = on && !super::games::steam_handles(app);
    if let Some(out) = app.try_state::<PadOutput>() {
        out.0.store(on, Ordering::Relaxed);
    }
    // The controller games see: a game setup's choice; desktop profiles: the Steam one.
    let game = super::profiles::game_context(app);
    let choice = file.controller.unwrap_or_default();
    let xinput = game.as_ref().is_some_and(|c| wants_xbox(choice, &c.exe));
    if let Some(x) = app.try_state::<PadXInput>() {
        x.0.store(xinput, Ordering::Relaxed);
    }
    // Without the driver the controller's built-in mouse stays on.
    let available = availability().0;
    if let Some(n) = app.try_state::<super::DeviceNeeds>() {
        n.set("virtual_pad", super::Need::LizardOff, on && available);
    }
    // Hide the real controller from games only when a virtual one can take its place; give older
    // SDL games the Steam pad's layout unless the pad is the Xbox one.
    hints::set(hints::Hints::new(on && available, !xinput));
    set_status(app, |s| {
        s.enabled = on;
        (s.game, s.controller, s.xbox) = (game.is_some(), choice, xinput);
        if !on {
            s.error = None;
        }
    });
}

/// Unplugs the pad while the driver is installed or removed (`driver.rs`); waits briefly for it.
pub fn pause(app: &AppHandle) {
    if let Some(out) = app.try_state::<PadOutput>() {
        out.0.store(false, Ordering::Relaxed);
    }
    let t = Instant::now();
    while app.state::<Mutex<PadStatus>>().lock().unwrap().active && t.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// After [`pause`]: looks for the driver again and puts the profile's choice back.
pub fn resume(app: &AppHandle) {
    let (available, reason) = availability();
    set_status(app, |s| (s.available, s.reason) = (available, reason));
    apply_profile(app);
}

fn reload(app: &AppHandle) {
    if let Some(s) = app.try_state::<ProfileStore>() {
        s.switch_to(super::profiles::settings_path(app, PROFILE_FILE));
    }
    apply_profile(app);
}

/// Profiles-page line. `path` is `<config>/profiles/<n>/xbox_pad.json`; without the file the
/// global setting (`<config>/settings.json`) decides.
fn summary(path: &std::path::Path) -> Vec<String> {
    let p = ProfileStore::read(path);
    // Only desktop profiles leave it to the old app-wide switch (game setups always say).
    let in_profiles = path.components().any(|c| c.as_os_str() == "profiles");
    let global = || {
        in_profiles && path.parent()
            .and_then(|d| d.parent())
            .and_then(|d| d.parent())
            .is_some_and(|dir| SettingsFile::read(&dir.join("settings.json")).virtual_pad)
    };
    if p.enabled.unwrap_or_else(global) { vec!["Virtual controller on".into()] } else { vec![] }
}

/// Registers the per-profile on/off (after `profiles::setup`).
pub fn setup_profile(app: &AppHandle) -> anyhow::Result<()> {
    use super::profiles::{Follower, follow};
    let store = ProfileStore::at(follow(app, Follower { name: PROFILE_FILE, reload, summary })?);
    app.manage(store);
    apply_profile(app);
    Ok(())
}

pub fn set_status(app: &AppHandle, f: impl FnOnce(&mut PadStatus)) {
    use tauri::Emitter;
    let cell = app.state::<Mutex<PadStatus>>();
    let mut s = cell.lock().unwrap();
    let before = s.clone();
    f(&mut s);
    if *s != before {
        let _ = app.emit("pad-status", s.clone());
    }
}

/// The pad button bit for a controller button id ("A", "L4", "LeftPadClick", ...); None for
/// key / mouse / other ids.
pub fn pad_bits(id: &str) -> Option<u32> {
    gamepad::button(id).map(gamepad::bit)
}

/// Buttons the controller's sensors set by themselves (stick and grip capacitive touch, pad
/// touch). They aren't remappable, so they pass straight from the controller.
const SENSOR_BITS: u32 = gamepad::bit(Button::LeftStickTouch)
    | gamepad::bit(Button::RightStickTouch)
    | gamepad::bit(Button::LeftPadTouch)
    | gamepad::bit(Button::RightPadTouch)
    | gamepad::bit(Button::LeftGrip)
    | gamepad::bit(Button::RightGrip);

/// Hidden from the game while Steam is held: Steam + D-pad switches profiles, Steam + View
/// toggles Game mode, Steam + RB / LB cycles the game's presets.
const STEAM_CHORD_BITS: u32 = gamepad::bit(Button::View)
    | gamepad::bit(Button::DpadUp)
    | gamepad::bit(Button::DpadDown)
    | gamepad::bit(Button::DpadLeft)
    | gamepad::bit(Button::DpadRight)
    | gamepad::bit(Button::Lb)
    | gamepad::bit(Button::Rb);

/// Trigger fully pressed (the controller's own range, 0..=32767).
const TRIGGER_FULL: i16 = 32767;

/// Builds the pad state from the real controller state with remaps applied. Which pad buttons
/// are down comes from the action engine (`actions.rs`), already updated for this loop: an
/// unmapped button acts as itself, a remapped one produces what its activators say (another
/// controller button, or nothing if it presses a key). Back buttons, QAM, pad and trigger clicks
/// all exist on the pad. Sticks and analog triggers go through the Tuning tab's settings
/// (`tuning::apply`). Trackpad positions, gyro / accelerometer and the touch sensors pass
/// through; the IMU timestamp and the battery line are filled in by the caller.
///
/// Trackpads in Joystick mode add their deflection (`trackpad::feed`): per stick, the bigger of
/// the physical stick and the pad wins; pad presses add L3 / R3. Such a pad doesn't also report
/// itself as a touchpad (no touch, click or position). While Steam is held, View, the D-pad and
/// the bumpers don't reach the game.
pub fn build_pad_state(st: &State, engine: &Engine) -> PadState {
    build_pad_state_with(st, engine, &super::trackpad::feed())
}

/// The bigger of the physical stick and a trackpad deflection (-1..=1); true = the pad won.
fn merge_stick(phys: (i16, i16), pad: Option<(f32, f32)>) -> ((i16, i16), bool) {
    let Some((x, y)) = pad else { return (phys, false) };
    let p = (super::tuning::to_axis(x), super::tuning::to_axis(y));
    let mag = |v: (i16, i16)| (v.0 as f32).hypot(v.1 as f32);
    if mag(p) > mag(phys) { (p, true) } else { (phys, false) }
}

pub fn build_pad_state_with(st: &State, engine: &Engine, feed: &super::trackpad::StickFeed) -> PadState {
    let t = super::tuning::apply(st);
    let ((lx, ly), lpad) = merge_stick((t.lx, t.ly), feed.sticks[0]);
    let ((rx, ry), rpad) = merge_stick((t.rx, t.ry), feed.sticks[1]);
    let mut r = PadState {
        buttons: feed.buttons | (st.buttons & SENSOR_BITS),
        left_stick: [lx, ly],
        right_stick: [rx, ry],
        left_pad: Touch { x: st.left_pad_x, y: st.left_pad_y, pressure: st.left_pad_pressure.min(32767) },
        right_pad: Touch { x: st.right_pad_x, y: st.right_pad_y, pressure: st.right_pad_pressure.min(32767) },
        ..Default::default()
    };
    r.imu.accel = st.accel;
    r.imu.gyro = st.gyro;
    // Analog triggers pass through (tuned) unless the trigger click is bound on this layer.
    if engine.analog_passthrough(triton_hid::buttons::Button::LeftTriggerClick) {
        r.left_trigger = t.lt;
    }
    if engine.analog_passthrough(triton_hid::buttons::Button::RightTriggerClick) {
        r.right_trigger = t.rt;
    }
    // The engine's mask is in the controller's bit order, which is also the pad's (`gamepad::NAMES`).
    let held = engine.pad_buttons();
    r.buttons |= held;
    if held & gamepad::bit(Button::LeftTriggerClick) != 0 {
        r.left_trigger = TRIGGER_FULL;
    }
    if held & gamepad::bit(Button::RightTriggerClick) != 0 {
        r.right_trigger = TRIGGER_FULL;
    }
    // A trackpad in Joystick mode is a stick for the game, not also a touchpad.
    if feed.joystick[0] {
        r.buttons &= !(gamepad::bit(Button::LeftPadTouch) | gamepad::bit(Button::LeftPadClick));
        r.left_pad = Touch::default();
    }
    if feed.joystick[1] {
        r.buttons &= !(gamepad::bit(Button::RightPadTouch) | gamepad::bit(Button::RightPadClick));
        r.right_pad = Touch::default();
    }
    if st.buttons & (1 << triton_hid::buttons::Button::Steam.bit()) != 0 {
        r.buttons &= !STEAM_CHORD_BITS;
    }
    super::tuning::record_pad(st, &r, [lpad, rpad]);
    r
}

/// The pad's battery line from the controller's last battery report. Over the cable it charges.
pub fn power(battery: Option<u8>, transport: Option<triton_hid::device::Transport>) -> Power {
    use triton_hid::device::Transport;
    match (battery, transport) {
        (Some(p), Some(Transport::Wired)) if p >= 100 => Power::Charged,
        (Some(p), Some(Transport::Wired)) => Power::Charging(p),
        (Some(p), Some(_)) => Power::OnBattery(p.min(100)),
        _ => Power::Unknown,
    }
}

/// Rumble is resent this often while non-zero; the controller stops by itself after ~50 ms.
const RUMBLE_RESEND: Duration = Duration::from_millis(40);

/// A plugged-in virtual pad. Kept across short link drops ([`PadSlot`]) so games don't see the
/// controller vanish and come back.
pub struct PadSession {
    pad: gamepad::Pad,
    /// An Xbox (XInput) pad rather than the Steam one.
    xinput: bool,
    /// large << 8 | small, each 0..=255: the latest rumble request from games.
    rumble: u16,
    last_rumble: u16,
    rumble_sent_at: Instant,
    /// IMU timestamps count from here.
    started: Instant,
    /// The last state sent, for the neutral report on a link drop.
    last: PadState,
    /// The emulator server, while the setting is on (see [`EmulatorServer`]).
    dsu: Option<scpad_dsu::Server>,
    /// The pad's raw reports go to the Raw I/O capture (`raw_io`), which is on.
    tapped: bool,
}

impl PadSession {
    pub fn start(xinput: bool) -> anyhow::Result<Self> {
        Ok(Self {
            pad: gamepad::plug_in(gamepad::SLOT, xinput)?,
            xinput,
            rumble: 0,
            last_rumble: 0,
            rumble_sent_at: Instant::now(),
            started: Instant::now(),
            last: PadState::default(),
            dsu: None,
            tapped: false,
        })
    }

    /// Follows the Raw I/O capture switch: the pad's tap is set only while it is on.
    fn sync_tap(&mut self) {
        let on = super::raw_io::on();
        if on != self.tapped {
            self.pad.set_tap(if on { super::raw_io::tap_sender() } else { None });
            self.tapped = on;
        }
    }

    /// Sends `s`. `sample_at` is when the controller report it came from arrived: the IMU
    /// timestamp changes only with a new report (`triton_hid::State` has none of its own).
    pub fn update(&mut self, mut s: PadState, sample_at: Instant) -> std::io::Result<()> {
        s.imu.timestamp_us = sample_at.saturating_duration_since(self.started).as_micros() as u32;
        self.last = s;
        self.serve_emulators(&s);
        self.sync_tap();
        self.pad.send(&s)
    }

    /// Releases every control (the controller went quiet; the pad stays plugged in for now).
    pub fn neutral(&mut self) {
        let n = self.last.neutral();
        self.last = n;
        self.rumble = 0;
        self.serve_emulators(&n);
        let _ = self.pad.send(&n);
    }

    /// Opens or closes the emulator server to follow the setting, and sends it `s`.
    fn serve_emulators(&mut self, s: &PadState) {
        let mut server = EMULATOR_SERVER.lock().unwrap();
        if !server.status.enabled {
            if self.dsu.take().is_some() {
                server.set(false, None);
            }
            return;
        }
        // A failed bind is retried after `RETRY_AFTER`, not on every controller report.
        if self.dsu.is_none() && server.failed_at.is_none_or(|t| t.elapsed() > RETRY_AFTER) {
            match scpad_dsu::Server::bind_default() {
                Ok(mut d) => {
                    // The pad's own serial: stable, local, and nothing from the real controller.
                    d.set_connected(0, gamepad::serial(gamepad::SLOT));
                    self.dsu = Some(d);
                    server.set(true, None);
                }
                Err(e) => server.set(false, Some(format!("Port 26760 is in use by another program ({e})."))),
            }
        }
        if let Some(d) = self.dsu.as_mut() {
            let r = d.update(0, s);
            server.status.clients = d.client_count();
            if let Err(e) = r {
                self.dsu = None;
                server.set(false, Some(format!("The emulator server stopped: {e}")));
            }
        }
    }

    /// Drains what games sent the pad and keeps the latest rumble request.
    pub fn poll(&mut self) {
        while let Some(cmd) = self.pad.poll_output() {
            if let HostCommand::Rumble { left, right } = cmd {
                self.rumble = (left as u16) << 8 | right as u16;
            }
            // Precise haptics, player LED and RGB requests: not used yet.
        }
    }

    /// Housekeeping on the real controller: forward rumble (left = large / low-frequency
    /// motor, right = small / high-frequency), skipped while haptic audio is playing, which owns
    /// the motors.
    pub fn maintain(&mut self, dev: &HidDevice, audio_playing: bool) {
        self.poll();
        let now = if audio_playing { 0 } else { self.rumble };
        let changed = now != self.last_rumble;
        if changed || (now != 0 && self.rumble_sent_at.elapsed() >= RUMBLE_RESEND) {
            let large = (now >> 8) * 257;
            let small = (now & 0xFF) * 257;
            let _ = super::raw_io::write(dev, "rumble", &state::rumble(large, small));
            self.last_rumble = now;
            self.rumble_sent_at = Instant::now();
        }
    }
}

impl Drop for PadSession {
    fn drop(&mut self) {
        if self.dsu.is_some() {
            EMULATOR_SERVER.lock().unwrap().set(false, None);
        }
    }
}

// ---------- Emulator server (opt-in) ----------

/// Trackpads and motion for emulators that read them over DSU ("cemuhook" UDP: Eden and its
/// builds, Dolphin, Azahar, Cemu, Ryujinx), on 127.0.0.1:26760 only. Off by default: it is a
/// local network port, so only a user who turns it on in Settings gets it. It runs inside the
/// pad session, so there is no extra program, and it is closed while no virtual pad is plugged in.
struct EmulatorServer {
    status: EmulatorServerStatus,
    /// When the last bind failed.
    failed_at: Option<Instant>,
}

static EMULATOR_SERVER: Mutex<EmulatorServer> =
    Mutex::new(EmulatorServer { status: EmulatorServerStatus { enabled: false, running: false, clients: 0, error: None }, failed_at: None });

#[derive(Clone, Serialize, PartialEq, Debug)]
pub struct EmulatorServerStatus {
    pub enabled: bool,
    /// Listening right now (needs the setting on and a virtual pad plugged in).
    pub running: bool,
    /// Emulators reading from it now.
    pub clients: usize,
    pub error: Option<String>,
}

impl EmulatorServer {
    fn set(&mut self, running: bool, error: Option<String>) {
        self.failed_at = error.as_ref().map(|_| Instant::now());
        if !running {
            self.status.clients = 0;
        }
        self.status.running = running;
        self.status.error = error;
    }
}

#[tauri::command]
pub fn get_emulator_server() -> EmulatorServerStatus {
    EMULATOR_SERVER.lock().unwrap().status.clone()
}

#[tauri::command]
pub fn set_emulator_server(file: tauri::State<SettingsFile>, enabled: bool) -> EmulatorServerStatus {
    file.update(|s| s.emulator_server = enabled);
    let mut server = EMULATOR_SERVER.lock().unwrap();
    server.status.enabled = enabled;
    if !enabled {
        server.set(false, None);
    } else {
        server.failed_at = None; // try again now
    }
    server.status.clone()
}

/// How long the pad stays plugged in (neutral) after the controller goes quiet or its link
/// drops, so a short drop or a cable / wireless switch doesn't unplug it.
pub const PAD_GRACE: Duration = Duration::from_secs(3);
/// After a failed plug-in, wait this long before trying again.
const RETRY_AFTER: Duration = Duration::from_secs(5);

/// The reader thread's virtual pad, across connections (owned by `reader::run`).
#[derive(Default)]
pub struct PadSlot {
    session: Option<PadSession>,
    failed_at: Option<Instant>,
    quiet_since: Option<Instant>,
}

impl PadSlot {
    /// Once per reader loop. `on`: the output is on for this profile / game; `talking`: the
    /// controller sent state recently. Plugs in, keeps, or unplugs the pad and returns it while
    /// it should be fed.
    pub fn tick(&mut self, app: &AppHandle, on: bool, talking: bool) -> Option<&mut PadSession> {
        if !on {
            self.failed_at = None;
            self.unplug(app);
            return None;
        }
        if !talking {
            if let Some(s) = self.session.as_mut() {
                let since = *self.quiet_since.get_or_insert_with(|| {
                    s.neutral();
                    Instant::now()
                });
                if since.elapsed() >= PAD_GRACE {
                    self.unplug(app);
                }
            }
            return None;
        }
        self.quiet_since = None;
        // The game in front switched between the Steam and the Xbox pad: plug in the other kind.
        let xinput = app.try_state::<PadXInput>().is_some_and(|x| x.0.load(Ordering::Relaxed));
        if self.session.as_ref().is_some_and(|s| s.xinput != xinput) {
            self.unplug(app);
            self.failed_at = None;
        }
        if self.session.is_none() && self.failed_at.is_none_or(|t| t.elapsed() > RETRY_AFTER) {
            match PadSession::start(xinput) {
                Ok(p) => {
                    self.session = Some(p);
                    self.failed_at = None;
                    set_status(app, |s| {
                        s.active = true;
                        s.error = None;
                    });
                }
                Err(e) => {
                    self.failed_at = Some(Instant::now());
                    set_status(app, |s| {
                        s.active = false;
                        s.error = Some(format!("{e:#}"));
                    });
                }
            }
        }
        self.session.as_mut()
    }

    /// Time left before a quiet pad is unplugged (None: no pad, or not quiet).
    pub fn grace_left(&self) -> Option<Duration> {
        self.session.as_ref()?;
        self.quiet_since.map(|t| PAD_GRACE.saturating_sub(t.elapsed()))
    }

    /// Unplugs now (output off, send failed, app exiting).
    pub fn unplug(&mut self, app: &AppHandle) {
        self.quiet_since = None;
        if self.session.take().is_some() {
            set_status(app, |s| s.active = false);
        }
    }
}

/// From `system::shutdown` on exit: games started later see the real controller again.
pub fn on_exit() {
    hints::set_now(hints::Hints::OFF);
}

/// `studio.exe --cleanup-hints` (the uninstaller runs it): removes what a killed Studio left behind.
pub fn clear_hints() {
    hints::set_now(hints::Hints::OFF);
}

#[path = "pad_hints.rs"]
mod hints;

#[cfg(test)]
mod tests {
    use super::*;
    use gamepad::bit;

    fn hw(id: &str) -> u32 {
        1u32 << triton_hid::buttons::Button::ALL.iter().find(|b| format!("{b:?}") == id).unwrap().bit()
    }

    #[test]
    fn remaps_apply_to_pad() {
        use super::super::remap::BindingStore;
        let path = std::env::temp_dir().join(format!("scs-pad-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut s = BindingStore::load(path.clone()).unwrap();
        s.set("L4", "X").unwrap(); // back button acts as X
        s.set("A", "Key:Space").unwrap(); // A presses Space instead
        s.set("B", "Y").unwrap();
        s.set("R5", "L5").unwrap(); // back button to another back button (Xbox had none)
        let st = State {
            buttons: hw("L4") | hw("A") | hw("B") | hw("Menu") | hw("R5") | hw("LeftStickTouch") | hw("LeftGrip"),
            trigger_right: 32767,
            left_x: -20000,
            right_x: -1000, // inside the default dead zone
            ..Default::default()
        };
        let mut engine = Engine::new(s.actions().clone());
        engine.update(st.buttons, 0);
        let r = build_pad_state(&st, &engine);
        assert_eq!(
            r.buttons,
            bit(Button::X) | bit(Button::Y) | bit(Button::Menu) | bit(Button::L5) | bit(Button::LeftStickTouch) | bit(Button::LeftGrip)
        );
        assert_eq!(r.right_trigger, 32767, "full resolution, not 0..=255");
        // Sticks go through the default tuning (no settings file loaded in tests).
        let tuned = super::super::tuning::process_stick(&Default::default(), -20000, 0);
        assert_eq!((r.left_stick[0], r.left_stick[1]), tuned);
        assert!((-21000..-18000).contains(&r.left_stick[0])); // rescaled between the dead zones, same direction
        assert_eq!(r.right_stick[0], 0);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn every_button_reaches_the_pad_as_itself() {
        let mut engine = Engine::default();
        for (i, b) in triton_hid::buttons::Button::ALL.iter().enumerate() {
            if *b == triton_hid::buttons::Button::Steam {
                continue; // Steam held hides chords; checked below
            }
            let st = State { buttons: 1 << b.bit(), ..Default::default() };
            engine.update(st.buttons, i as u64 * 1000);
            let r = build_pad_state_with(&st, &engine, &Default::default());
            assert_eq!(r.buttons, 1 << b.bit(), "{b:?}");
        }
    }

    #[test]
    fn triggers_trackpads_gyro_and_pressure_pass_through() {
        let st = State {
            trigger_left: 12000,
            buttons: hw("RightTriggerClick") | hw("RightPadTouch") | hw("RightPadClick"),
            right_pad_x: -1234,
            right_pad_y: 4321,
            right_pad_pressure: 20000,
            accel: [1, -2, 3],
            gyro: [-4, 5, -6],
            ..Default::default()
        };
        let mut engine = Engine::default();
        engine.update(st.buttons, 0);
        let r = build_pad_state_with(&st, &engine, &Default::default());
        assert!((11000..=12000).contains(&r.left_trigger), "tuned but full resolution: {}", r.left_trigger);
        assert_eq!(r.right_trigger, 32767);
        assert_eq!(r.right_pad, Touch { x: -1234, y: 4321, pressure: 20000 });
        assert!(r.pressed(Button::RightTriggerClick) && r.pressed(Button::RightPadTouch) && r.pressed(Button::RightPadClick));
        assert_eq!((r.imu.accel, r.imu.gyro), ([1, -2, 3], [-4, 5, -6]));
    }

    #[test]
    fn trackpad_joystick_merges_with_sticks() {
        use super::super::trackpad::StickFeed;
        let st = State { left_x: -20000, buttons: hw("RightPadTouch") | hw("RightPadClick"), right_pad_x: 500, ..Default::default() };
        let mut engine = Engine::default();
        engine.update(st.buttons, 0);
        // Left stick pushed, left pad touched lightly: the stick wins. Right pad drives the right stick.
        let feed = StickFeed { sticks: [Some((0.1, 0.0)), Some((0.0, 1.0))], buttons: bit(Button::R3), joystick: [false, true] };
        let r = build_pad_state_with(&st, &engine, &feed);
        assert!(r.left_stick[0] < -15000, "physical stick kept: {}", r.left_stick[0]);
        assert_eq!(r.right_stick, [0, 32767]);
        assert!(r.pressed(Button::R3));
        // The joystick pad is not also a touchpad.
        assert!(!r.pressed(Button::RightPadTouch) && !r.pressed(Button::RightPadClick));
        assert_eq!(r.right_pad, Touch::default());
        // A pad pushed further than the stick wins.
        let feed = StickFeed { sticks: [Some((1.0, 0.0)), None], ..Default::default() };
        assert_eq!(build_pad_state_with(&st, &engine, &feed).left_stick[0], 32767);
        // No feed: sticks only.
        let r = build_pad_state_with(&State::default(), &Engine::default(), &StickFeed::default());
        assert_eq!((r.left_stick, r.right_stick, r.buttons), ([0, 0], [0, 0], 0));
    }

    #[test]
    fn steam_chords_do_not_reach_the_game() {
        let st = State { buttons: hw("Steam") | hw("View") | hw("DpadUp") | hw("Rb") | hw("A"), ..Default::default() };
        let mut engine = Engine::default();
        engine.update(st.buttons, 0);
        let r = build_pad_state_with(&st, &engine, &Default::default());
        assert_eq!(r.buttons, bit(Button::Steam) | bit(Button::A));
        let st = State { buttons: hw("View"), ..Default::default() };
        engine.update(st.buttons, 1000);
        assert_eq!(build_pad_state_with(&st, &engine, &Default::default()).buttons, bit(Button::View));
    }

    #[test]
    fn power_from_battery_and_link() {
        use triton_hid::device::Transport;
        assert_eq!(power(None, Some(Transport::Wired)), Power::Unknown);
        assert_eq!(power(Some(50), None), Power::Unknown);
        assert_eq!(power(Some(50), Some(Transport::Wired)), Power::Charging(50));
        assert_eq!(power(Some(100), Some(Transport::Wired)), Power::Charged);
        assert_eq!(power(Some(40), Some(Transport::Puck { slot: 1 })), Power::OnBattery(40));
        assert_eq!(power(Some(40), Some(Transport::Bluetooth)), Power::OnBattery(40));
    }

    #[test]
    fn per_profile_pad_falls_back_to_global() {
        assert!(effective(&PadProfile::default(), true));
        assert!(!effective(&PadProfile::default(), false));
        assert!(!effective(&PadProfile { enabled: Some(false), ..Default::default() }, true));
        assert!(effective(&PadProfile { enabled: Some(true), ..Default::default() }, false));
    }
}
