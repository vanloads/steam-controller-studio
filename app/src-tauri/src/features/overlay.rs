//! On-screen overlay: a radial menu and a profile toast drawn over games.
//!
//! A second webview window, labelled [`LABEL`], loads `ui/overlay/overlay.html`. It is created on
//! first use, not at startup (see [`Win`]): the first toast, a preview, or a controller talking
//! while a radial menu is set up (pre-warmed so the first press opens at full speed). It is transparent,
//! undecorated, always on top, not in the taskbar, never takes focus and ignores the mouse
//! (click-through), and covers the primary monitor's work area. Windows only draws it over
//! windowed and borderless-fullscreen games; exclusive fullscreen hides it.
//!
//! Events sent to the overlay window (it only draws; all decisions are made here):
//! - [`EVENT_RADIAL`] ([`RadialEvent`]): the radial menu opened, moved to another slice or closed,
//! - [`EVENT_TOAST`] ([`ToastEvent`]): a pill at the top of the screen: the active profile
//!   changed, or a Game mode message ([`notify`]); only if the overlay and its toasts are on.
//!
//! The page answers with [`EVENT_READY`] (it listens; what waited for it is sent) and
//! [`EVENT_SHOWN`] (an opened menu is painted; feeds [`radial_latency`]).
//!
//! Owns `overlay.json` (the switches and the global wheel) and each profile's / game preset's
//! `radial.json`.
//!
//! The radial menu: hold the configured button; the right stick (or the right trackpad) points
//! at a slice; letting go fires that slice's action (or, with flick to fire on, pushing the stick
//! all the way onto a slice and holding it briefly). The slice maths is in [`select_slice`]
//! (pure, unit-tested) and the open/move/close logic in [`Radial::step`].
//!
//! While the menu is open it has the button and the pointer to itself ([`Capture`]): the rest of
//! the app (remaps, virtual pad, trackpad mouse, gyro) sees the button up and the stick centred
//! (or the pad untouched) until the button is let go and the stick is back near the centre (or
//! the finger lifts). A light haptic tick marks each new selection.
//!
//! Which slices: the active game preset's own wheel, else the app-wide game changes' wheel
//! (while Game mode is on), else the profile's (or full game preset's) own wheel
//! (`radial.json` in its folder), else the global wheel in `overlay.json`.

use crate::features::actions::{self, Step};
use crate::features::profiles;
use crate::reader::PcOutput;
use crate::store::JsonStore;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use triton_hid::state::State;
use tauri::{
    AppHandle, Emitter, Listener, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindowBuilder,
    WindowEvent,
};
use triton_hid::buttons::Button;

pub const LABEL: &str = "overlay";
pub const EVENT_RADIAL: &str = "overlay-radial";
pub const EVENT_TOAST: &str = "overlay-toast";
/// The overlay's answer to an opened menu (it has been painted).
pub const EVENT_SHOWN: &str = "overlay-radial-shown";
/// The overlay page has registered its listeners (also asks the main window for the theme).
pub const EVENT_READY: &str = "overlay-ready";
/// Sent to the whole app when a wheel was given or taken away (the Profiles page summary changes).
pub const EVENT_WHEELS: &str = "radial-wheels-changed";
pub const MAX_SLICES: usize = 8;
/// Stick / pad deflection (0..1) below which the selection doesn't change.
pub const DEAD_ZONE: f32 = 0.4;
/// A selected slice stays selected until the pointer is this many degrees past its edge.
pub const HYSTERESIS_DEG: f32 = 7.0;
/// How long a key/mouse slice action is held down (games poll; a 0 ms tap can be missed).
const TAP: Duration = Duration::from_millis(40);
/// Flick to fire: deflection (0..1) that counts as pushed all the way, and how long it must be held.
pub const FLICK_RADIUS: f32 = 0.9;
pub const FLICK_MS: u64 = 150;
/// After the menu closes, the stick stays centred for the rest of the app until it is back
/// inside this deflection (so a game never sees it jump to where it was pointing).
pub const NEUTRAL: f32 = 0.3;
/// File stem of a profile's / game preset's own wheel.
pub const WHEEL_FILE: &str = "radial";
const MAX_LABEL: usize = 24;

// ---------- Settings ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RadialSource {
    #[default]
    RightStick,
    RightPad,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Slice {
    pub label: String,
    /// A Material Symbols name ("swords", "home", ...).
    pub icon: String,
    /// What it does: `Key:<KeyboardEvent.code>`, `Mouse:<button>`, `Profile:<1..4>`,
    /// `Combo` (the keys in [`combo`](Self::combo)), `Macro` (the steps in
    /// [`steps`](Self::steps)), `GameMode` (on / off), `Preset:next` / `Preset:prev` (the running
    /// game's presets), `Sound:<id>`, `Jingle:<id>`, an OS shortcut (`Sys:`, `Url:`, `Run:`, see
    /// `shortcuts.rs`), or "" (does nothing).
    pub action: String,
    /// `Combo`: up to 4 keys / mouse buttons pressed together (modifiers first).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub combo: Vec<String>,
    /// `Macro`: the same steps as a remap macro (keys and mouse buttons only).
    #[serde(rename = "macro", skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<Step>,
}

/// How the radial menu opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Animation {
    /// A quick zoom (about 120 ms).
    #[default]
    Fast,
    /// No animation: the menu is simply there.
    Off,
    /// A spring (about 380 ms).
    Smooth,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OverlaySettings {
    /// Whether the overlay window exists at all.
    pub enabled: bool,
    /// Show a toast when the active profile changes.
    pub toast: bool,
    /// Button id as in remap (`"L4"`, `"R5"`, ...); None = no radial menu.
    pub radial_button: Option<String>,
    pub radial_source: RadialSource,
    /// The global wheel (used where no profile or game preset has its own).
    pub slices: Vec<Slice>,
    pub animation: Animation,
    /// A light haptic tick when the selection changes.
    pub tick: bool,
    /// Pushing the stick all the way onto a slice and holding it briefly fires it.
    pub flick: bool,
}

impl Default for OverlaySettings {
    fn default() -> Self {
        Self {
            enabled: true,
            toast: true,
            radial_button: None,
            radial_source: RadialSource::default(),
            slices: Vec::new(),
            animation: Animation::default(),
            tick: true,
            flick: false,
        }
    }
}

/// A profile's or game preset's own wheel (`radial.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Wheel {
    /// None = use the wheel one level up (the global one for a profile).
    pub slices: Option<Vec<Slice>>,
}

/// Clamps a wheel to what the overlay can show; unknown actions are cleared.
fn normalize_slices(mut slices: Vec<Slice>) -> Vec<Slice> {
    slices.truncate(MAX_SLICES);
    for s in &mut slices {
        s.label = s.label.trim().chars().take(MAX_LABEL).collect();
        s.icon = s.icon.trim().to_ascii_lowercase();
        if s.icon.len() > 40 || !s.icon.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            s.icon.clear();
        }
        if Action::parse(s).is_none() {
            s.action.clear();
        }
        if s.action != "Combo" {
            s.combo.clear();
        }
        if s.action != "Macro" {
            s.steps.clear();
        }
    }
    slices
}

impl OverlaySettings {
    /// Cleans up the global wheel; an unknown button is cleared.
    fn normalize(&mut self) {
        if self.radial_button.as_deref().and_then(actions::button_by_id).is_none() {
            self.radial_button = None;
        }
        self.slices = normalize_slices(std::mem::take(&mut self.slices));
    }
}

/// What a slice does when the menu is released on it.
#[derive(Debug, Clone, PartialEq)]
enum Action {
    Nothing,
    /// Keys / mouse buttons (one for a plain `Key:` / `Mouse:` action) pressed together in
    /// order, held [`TAP`], released in reverse.
    Combo(Vec<vpad::Target>),
    Macro(Vec<Step>),
    /// 0-based profile index.
    Profile(usize),
    /// Game mode on (for the game it was last on) / off, like the tray item.
    GameMode,
    /// The running game's next (1) / previous (-1) preset.
    Preset(i32),
    /// `Sound:<id>` or `Jingle:<id>`.
    Sound(String),
    /// `Sys:` / `Url:` / `Run:`.
    Shortcut(String),
}

impl Action {
    fn parse(s: &Slice) -> Option<Self> {
        let id = s.action.as_str();
        let pc = |o: &str| vpad::Target::parse(o);
        Some(match id {
            "" => Action::Nothing,
            "GameMode" => Action::GameMode,
            "Preset:next" => Action::Preset(1),
            "Preset:prev" => Action::Preset(-1),
            "Combo" => {
                let keys: Option<Vec<_>> = s.combo.iter().map(|o| pc(o)).collect();
                let keys = keys?;
                if keys.is_empty() || keys.len() > actions::MAX_OUTPUTS {
                    return None;
                }
                Action::Combo(keys)
            }
            "Macro" => {
                let ok = !s.steps.is_empty()
                    && s.steps.len() <= actions::MAX_MACRO_STEPS
                    && s.steps.iter().all(|st| match st {
                        Step::Down(o) | Step::Up(o) | Step::Tap(o) => pc(o).is_some(),
                        Step::Wait(ms) => *ms <= 10_000,
                    });
                if !ok {
                    return None;
                }
                Action::Macro(s.steps.clone())
            }
            _ => match actions::classify(id)? {
                actions::Output::Profile(n) => Action::Profile(n),
                actions::Output::Pc(t) => Action::Combo(vec![t]),
                actions::Output::Sound(_) | actions::Output::Jingle(_) => Action::Sound(id.to_owned()),
                actions::Output::Shortcut(_) => Action::Shortcut(id.to_owned()),
                actions::Output::Pad(_) | actions::Output::Layer(_) => return None,
            },
        })
    }
}

// ---------- Radial maths (pure) ----------

/// Degrees clockwise from straight up (0..360) for a point with +x right and +y up.
fn bearing(x: f32, y: f32) -> f32 {
    x.atan2(y).to_degrees().rem_euclid(360.0)
}

/// Smallest angle between two bearings (0..=180).
fn angle_between(a: f32, b: f32) -> f32 {
    let d = (a - b).rem_euclid(360.0);
    d.min(360.0 - d)
}

/// Which of `n` slices the point (x, y) (each -1..1, +y up) points at. Slice 0 is centred
/// straight up, the others follow clockwise. Inside `dead_zone` the previous selection is
/// kept; a previous selection also stays until the point is `hysteresis` degrees past its edge.
pub fn select_slice(x: f32, y: f32, n: usize, prev: Option<usize>, dead_zone: f32, hysteresis: f32) -> Option<usize> {
    let prev = prev.filter(|&p| p < n);
    if n == 0 {
        return None;
    }
    if x.hypot(y) < dead_zone {
        return prev;
    }
    let width = 360.0 / n as f32;
    let b = bearing(x, y);
    if let Some(p) = prev
        && angle_between(b, p as f32 * width) <= width / 2.0 + hysteresis {
            return Some(p);
        }
    Some(((b + width / 2.0) / width).floor() as usize % n)
}

/// What changed in the radial menu on one report.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Change {
    Opened,
    Moved(Option<usize>),
    /// Closed; carries the slice to fire (if any).
    Closed(Option<usize>),
}

#[derive(Debug, Default)]
struct Radial {
    open: bool,
    selected: Option<usize>,
    /// Flick to fire: the slice pushed all the way and since when (ms).
    flick_since: Option<(usize, u64)>,
    /// Fired by a flick while the button is still held: stays closed until it is let go.
    flicked: bool,
}

impl Radial {
    /// `held`: the trigger button is down. `pos`: pointer position (None = pad not touched).
    /// `flick`: flick to fire is on; `now`: time in ms (for the flick hold).
    fn step(&mut self, held: bool, pos: Option<(f32, f32)>, n: usize, flick: bool, now: u64) -> Option<Change> {
        if self.flicked {
            self.flicked = held;
            return None;
        }
        match (self.open, held) {
            (false, true) => {
                self.open = true;
                self.selected = None;
                self.flick_since = None;
                Some(Change::Opened)
            }
            (true, true) => {
                let (x, y) = pos.unwrap_or((0.0, 0.0));
                let s = select_slice(x, y, n, self.selected, DEAD_ZONE, HYSTERESIS_DEG);
                if flick && x.hypot(y) >= FLICK_RADIUS && let Some(i) = s {
                    match self.flick_since {
                        Some((j, t)) if j == i => {
                            if now.saturating_sub(t) >= FLICK_MS {
                                self.open = false;
                                self.flicked = true;
                                self.flick_since = None;
                                self.selected = None;
                                return Some(Change::Closed(Some(i)));
                            }
                        }
                        _ => self.flick_since = Some((i, now)),
                    }
                } else {
                    self.flick_since = None;
                }
                (s != self.selected).then(|| {
                    self.selected = s;
                    Change::Moved(s)
                })
            }
            (true, false) => {
                self.open = false;
                self.flick_since = None;
                Some(Change::Closed(self.selected.take()))
            }
            (false, false) => None,
        }
    }
}

/// What the radial menu keeps from the rest of the app (remaps, virtual pad, trackpad mouse,
/// gyro): its button from the moment it opens until it is let go, and its pointer (the right
/// stick, or the right pad) until the menu is closed and the stick is back near the centre
/// (or the finger is lifted).
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Capture {
    button: Option<Button>,
    stick: bool,
    pad: bool,
}

impl Capture {
    fn start(&mut self, button: Option<Button>, source: RadialSource) {
        self.button = button;
        self.stick = source == RadialSource::RightStick;
        self.pad = source == RadialSource::RightPad;
    }

    /// Lets go of what is no longer held / pointed (`open`: the menu is open now).
    fn update(&mut self, open: bool, s: &State) {
        if open {
            return;
        }
        if self.button.is_some_and(|b| s.buttons & (1 << b.bit()) == 0) {
            self.button = None;
        }
        let n = |v: i16| v as f32 / 32767.0;
        if self.stick && n(s.right_x).hypot(n(s.right_y)) < NEUTRAL {
            self.stick = false;
        }
        if self.pad && s.buttons & (1 << Button::RightPadTouch.bit()) == 0 {
            self.pad = false;
        }
    }

    /// The state as the rest of the app should see it.
    fn mask(&self, s: &State) -> State {
        let mut o = *s;
        let clear = |o: &mut State, b: Button| o.buttons &= !(1u32 << b.bit());
        if let Some(b) = self.button {
            clear(&mut o, b);
        }
        if self.stick {
            o.right_x = 0;
            o.right_y = 0;
            clear(&mut o, Button::RightStickTouch);
        }
        if self.pad {
            o.right_pad_x = 0;
            o.right_pad_y = 0;
            o.right_pad_pressure = 0;
            clear(&mut o, Button::RightPadTouch);
            clear(&mut o, Button::RightPadClick);
        }
        o
    }
}

// ---------- Managed state ----------

/// Settings compiled for the hot path.
struct Compiled {
    /// The switches as saved (the wheel in use is in `actions` / `views`, not its `slices`).
    s: OverlaySettings,
    button: Option<Button>,
    actions: Vec<Action>,
    views: Vec<SliceView>,
}

impl Compiled {
    /// A radial menu is set up (the overlay is on, a button is set and the wheel has choices).
    fn wants_window(&self) -> bool {
        self.s.enabled && self.button.is_some() && !self.actions.is_empty()
    }

    /// `slices`: the wheel in use (see [`effective_wheel`]). Choices that do nothing (just added,
    /// or their action can't run here) are left out of the wheel; the saved list keeps them.
    fn from(s: &OverlaySettings, slices: &[Slice]) -> Self {
        let used: Vec<(&Slice, Action)> = slices
            .iter()
            .filter_map(|x| Some((x, Action::parse(x).filter(|a| *a != Action::Nothing)?)))
            .collect();
        Self {
            s: s.clone(),
            button: s.radial_button.as_deref().and_then(actions::button_by_id),
            views: used.iter().map(|(x, _)| SliceView { label: x.label.clone(), icon: x.icon.clone() }).collect(),
            actions: used.into_iter().map(|(_, a)| a).collect(),
        }
    }
}

struct Live {
    cfg: Compiled,
    radial: Radial,
    capture: Capture,
    /// The masked state of the previous report (the `prev` of what the rest of the app sees).
    prev_out: State,
    /// Last profile / game preset seen (`settings_key`), so renames and colour edits don't toast.
    last_profile: Option<String>,
    /// Open-latency test hook: the open event's number and when its report arrived.
    opened: Option<(u32, Instant)>,
    seq: u32,
}

impl Live {
    /// The "menu opened" event: numbers it and notes when its report arrived (`now`), for the
    /// open-latency hook.
    fn open_event(&mut self, now: Instant) -> RadialEvent {
        self.seq = self.seq.wrapping_add(1);
        self.opened = Some((self.seq, now));
        RadialEvent::opened(self.cfg.views.clone(), self.cfg.s.animation, self.seq)
    }
}

pub struct Overlay {
    store: JsonStore<OverlaySettings>,
    live: Mutex<Live>,
    /// Open latency (report in -> overlay painted), last samples in microseconds.
    latency: Mutex<Vec<u64>>,
    /// The overlay window's lifecycle and what waits for it.
    win: Mutex<Win>,
    /// Fast path for the reader thread: the window exists or is being created.
    win_up: AtomicBool,
}

/// Which wheel a setting applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// The global wheel (`overlay.json`).
    Everywhere,
    /// The active profile's folder (or the full game preset's folder in use).
    Profile,
    /// The game changes in use (the game's overlay preset, or the app-wide game changes).
    Game,
}

/// Where the active game changes keep their wheel, if a game is on with game changes.
fn game_wheel_files(app: &AppHandle) -> Vec<std::path::PathBuf> {
    let Some(o) = profiles::overlay(app) else { return Vec::new() };
    let mut v = Vec::new();
    if o.preset_id.is_some() {
        v.extend(super::games::changes_file(app, Some(&o.game_id), o.preset_id.as_deref(), WHEEL_FILE));
    }
    v.extend(super::games::changes_file(app, None, None, WHEEL_FILE));
    v
}

fn read_wheel(path: &std::path::Path) -> Option<Vec<Slice>> {
    JsonStore::<Wheel>::read(path).slices.map(normalize_slices)
}

/// The wheel in use and where it comes from.
fn effective_wheel(app: &AppHandle, global: &OverlaySettings) -> (Scope, Vec<Slice>) {
    if let Some(sl) = game_wheel_files(app).iter().find_map(|f| read_wheel(f)) {
        return (Scope::Game, sl);
    }
    if let Some(sl) = wheel_file(app, Scope::Profile).and_then(|f| read_wheel(&f)) {
        return (Scope::Profile, sl);
    }
    (Scope::Everywhere, global.slices.clone())
}

/// Recompiles the live settings from the global file and the wheel in use; an open menu is
/// closed (its slices may have changed).
fn recompile(app: &AppHandle) {
    let Some(o) = app.try_state::<Overlay>() else { return };
    let s = o.store.get();
    let (_, slices) = effective_wheel(app, &s);
    let mut live = o.live.lock().unwrap();
    live.cfg = Compiled::from(&s, &slices);
    let was_open = std::mem::take(&mut live.radial).open;
    let warm = live.cfg.wants_window();
    drop(live);
    if was_open {
        send(app, Pending::Radial(RadialEvent::closed(None)));
    }
    // A radial menu was just set up while the controller is talking: get the window ready.
    if warm && app.try_state::<crate::reader::ActiveController>().is_some_and(|a| a.get().is_some()) {
        ensure_window(app);
    }
}

// ---------- Events ----------

#[derive(Debug, Clone, Serialize)]
pub struct SliceView {
    pub label: String,
    pub icon: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct RadialEvent {
    pub open: bool,
    pub selected: Option<usize>,
    /// Sent when the menu opens.
    pub slices: Option<Vec<SliceView>>,
    /// Sent when the menu closes: the slice whose action ran.
    pub fired: Option<usize>,
    /// Sent when the menu opens: "fast", "off" or "smooth".
    pub animation: Option<Animation>,
    /// Sent when the menu opens: the overlay answers "overlay-radial-shown" with it once the
    /// menu is painted (open-latency test hook).
    pub seq: Option<u32>,
}

impl RadialEvent {
    fn opened(slices: Vec<SliceView>, animation: Animation, seq: u32) -> Self {
        Self { open: true, selected: None, slices: Some(slices), fired: None, animation: Some(animation), seq: Some(seq) }
    }
    fn moved(selected: Option<usize>) -> Self {
        Self { open: true, selected, slices: None, fired: None, animation: None, seq: None }
    }
    fn closed(fired: Option<usize>) -> Self {
        Self { open: false, selected: fired, slices: None, fired, animation: None, seq: None }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ToastEvent {
    /// "profile", "on" (blue dot), "off" (neutral) or "error" (amber, may wrap to two lines).
    pub kind: &'static str,
    /// The main text, e.g. "Game mode on" or the profile's name.
    pub text: String,
    /// A second, muted part after a dot, e.g. the game's name.
    pub detail: Option<String>,
    /// How long it stays, in ms.
    pub ms: u32,
    /// Profile toasts: LED colour as `#rrggbb` (None = the controller's own colour).
    pub color: Option<String>,
}

impl ToastEvent {
    pub fn new(kind: &'static str, text: impl Into<String>, detail: Option<String>) -> Self {
        let ms = if kind == "error" { 3000 } else { 1800 };
        Self { kind, text: text.into(), detail, ms, color: None }
    }
}

/// Shows a pill over whatever is on screen (games included), if the overlay and its toasts are
/// on. Returns whether it was sent.
pub fn notify(app: &AppHandle, t: ToastEvent) -> bool {
    let on = app.try_state::<Overlay>().is_some_and(|o| {
        let l = o.live.lock().unwrap();
        l.cfg.s.enabled && l.cfg.s.toast
    });
    on && send(app, Pending::Toast(t))
}

// ---------- Window ----------

/// Creates the overlay window if it doesn't exist yet. Never call from the main thread or a
/// sync command (creating windows there deadlocks on Windows); [`ensure_window`] uses its own thread.
fn open_window(app: &AppHandle) -> tauri::Result<()> {
    if app.get_webview_window(LABEL).is_some() {
        return Ok(());
    }
    let mut b = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("overlay/overlay.html".into()))
        .title("Steam Controller Studio overlay")
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .focused(false)
        .focusable(false);
    // Initial placement in logical pixels; corrected in physical pixels below (mixed-DPI setups).
    let monitor = app.primary_monitor()?;
    if let Some(m) = &monitor {
        let (a, s) = (m.work_area(), m.scale_factor());
        b = b
            .position(a.position.x as f64 / s, a.position.y as f64 / s)
            .inner_size(a.size.width as f64 / s, a.size.height as f64 / s);
    }
    let win = b.build()?;
    if let Some(m) = &monitor {
        let a = m.work_area();
        win.set_position(PhysicalPosition::new(a.position.x, a.position.y))?;
        win.set_size(PhysicalSize::new(a.size.width, a.size.height))?;
    }
    win.set_ignore_cursor_events(true)?;
    Ok(())
}

/// Destroys the overlay window (switched off, or the app is going away); anything queued for it
/// is dropped. It is created again on the next use while the overlay is on.
fn close_window(app: &AppHandle) {
    if let Some(o) = app.try_state::<Overlay>() {
        let mut w = o.win.lock().unwrap();
        w.reset();
        o.win_up.store(false, Ordering::Relaxed);
    }
    if let Some(w) = app.get_webview_window(LABEL) {
        let _ = w.destroy();
    }
}

/// After a failed creation, wait this long before trying again.
const RETRY_AFTER: Duration = Duration::from_secs(30);
/// A created window that never says "overlay-ready" gets its queue anyway after this long.
const READY_TIMEOUT: Duration = Duration::from_secs(10);
/// At most this many toasts wait for the window.
const MAX_QUEUED_TOASTS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Phase {
    /// No window.
    #[default]
    Closed,
    /// Being built, or built and its page not listening yet.
    Creating,
    /// Its page listens: events go straight to it.
    Ready,
}

/// Something for the overlay window.
#[derive(Debug, Clone)]
enum Pending {
    Radial(RadialEvent),
    Toast(ToastEvent),
}

impl Pending {
    fn emit(&self, app: &AppHandle) -> bool {
        match self {
            Pending::Radial(e) => app.emit_to(LABEL, EVENT_RADIAL, e).is_ok(),
            Pending::Toast(t) => app.emit_to(LABEL, EVENT_TOAST, t).is_ok(),
        }
    }
}

/// The overlay window's lifecycle. It is created on first use (a toast, a preview, the radial
/// menu: pre-warmed as soon as a controller talks while a radial button is set), and what is
/// sent meanwhile waits here until its page says "overlay-ready".
#[derive(Debug, Default)]
struct Win {
    phase: Phase,
    queue: Vec<Pending>,
    failed_at: Option<Instant>,
    /// Bumped by [`Win::reset`], so a creation that finishes after the window was switched off
    /// throws its window away.
    generation: u32,
    /// The main window is gone (the app is exiting): never create the overlay again.
    main_gone: bool,
}

impl Win {
    fn reset(&mut self) {
        self.phase = Phase::Closed;
        self.queue.clear();
        self.generation = self.generation.wrapping_add(1);
    }

    /// Whether a creation should start now (and marks it started).
    fn start_creating(&mut self, now: Instant) -> bool {
        if self.phase != Phase::Closed || self.main_gone || self.failed_at.is_some_and(|t| now - t < RETRY_AFTER) {
            return false;
        }
        self.phase = Phase::Creating;
        self.failed_at = None;
        true
    }

    /// Queues an event while the window isn't listening yet. A radial menu that opened and
    /// closed before the window could show it is dropped whole; toasts keep their order.
    /// Returns whether the event needs the window (so it should be created).
    fn queue(&mut self, p: Pending) -> bool {
        let is_radial = |q: &Pending| matches!(q, Pending::Radial(_));
        match p {
            Pending::Radial(e) if e.slices.is_some() => {
                self.queue.retain(|q| !is_radial(q));
                self.queue.push(Pending::Radial(e));
                true
            }
            Pending::Radial(e) => {
                if !self.queue.iter().any(is_radial) {
                    return false; // nothing on screen to move or close
                }
                if e.open {
                    // Only the newest selection matters.
                    if let Some(i) = self.queue.iter().rposition(|q| matches!(q, Pending::Radial(r) if r.slices.is_none())) {
                        self.queue.remove(i);
                    }
                    self.queue.push(Pending::Radial(e));
                } else {
                    self.queue.retain(|q| !is_radial(q));
                }
                false
            }
            Pending::Toast(t) => {
                let toasts = self.queue.iter().filter(|q| !is_radial(q)).count();
                if toasts >= MAX_QUEUED_TOASTS
                    && let Some(i) = self.queue.iter().position(|q| !is_radial(q)) {
                        self.queue.remove(i);
                    }
                self.queue.push(Pending::Toast(t));
                true
            }
        }
    }
}

/// Starts creating the overlay window on its own thread if it doesn't exist (any thread may
/// call this; the window is built off the main thread). Returns false if it won't exist
/// (overlay off, app exiting, or a creation failed less than [`RETRY_AFTER`] ago).
fn ensure_window(app: &AppHandle) -> bool {
    let Some(o) = app.try_state::<Overlay>() else { return false };
    if !o.live.lock().unwrap().cfg.s.enabled {
        return false;
    }
    let generation = {
        let mut w = o.win.lock().unwrap();
        if w.phase != Phase::Closed {
            return true;
        }
        if !w.start_creating(Instant::now()) {
            return false;
        }
        o.win_up.store(true, Ordering::Relaxed);
        w.generation
    };
    let app = app.clone();
    let spawned = std::thread::Builder::new().name("overlay-window".into()).spawn(move || {
        let t = Instant::now();
        let r = open_window(&app);
        let o = app.state::<Overlay>();
        let mut w = o.win.lock().unwrap();
        if w.generation != generation {
            // Switched off (or the app is exiting) while it was being built.
            let stale = !o.win_up.load(Ordering::Relaxed);
            drop(w);
            if r.is_ok() && stale
                && let Some(win) = app.get_webview_window(LABEL) {
                    let _ = win.destroy();
                }
            return;
        }
        if let Err(e) = r {
            eprintln!("overlay: could not create the overlay window: {e}");
            w.reset();
            w.failed_at = Some(Instant::now());
            o.win_up.store(false, Ordering::Relaxed);
            return;
        }
        if std::env::var_os("SCS_RADIAL_LATENCY").is_some() {
            eprintln!("overlay: window created in {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
        }
        drop(w);
        // Its page normally answers within a fraction of a second; if it never does, send anyway.
        std::thread::sleep(READY_TIMEOUT);
        let mut w = o.win.lock().unwrap();
        if w.generation == generation && w.phase == Phase::Creating {
            eprintln!("overlay: no overlay-ready after {READY_TIMEOUT:?}; sending anyway");
            flush(&app, &mut w);
        }
    });
    if spawned.is_err() {
        let mut w = o.win.lock().unwrap();
        w.reset();
        w.failed_at = Some(Instant::now());
        o.win_up.store(false, Ordering::Relaxed);
        return false;
    }
    true
}

/// The window's page listens: it gets what waited, in order.
fn flush(app: &AppHandle, w: &mut Win) {
    w.phase = Phase::Ready;
    for p in std::mem::take(&mut w.queue) {
        p.emit(app);
    }
}

/// The overlay page says it is listening ("overlay-ready").
fn on_ready(app: &AppHandle) {
    let Some(o) = app.try_state::<Overlay>() else { return };
    let mut w = o.win.lock().unwrap();
    if w.phase == Phase::Creating {
        if std::env::var_os("SCS_RADIAL_LATENCY").is_some() {
            eprintln!("overlay: window listening, {} event(s) were waiting", w.queue.len());
        }
        flush(app, &mut w);
    }
}

/// Sends an event to the overlay window: at once if it is listening, else it waits for it (and
/// the window is created if the event needs one). Returns whether it was sent or queued.
fn send(app: &AppHandle, p: Pending) -> bool {
    let Some(o) = app.try_state::<Overlay>() else { return false };
    let mut w = o.win.lock().unwrap();
    // Sent under the lock so nothing overtakes what `flush` is sending.
    if w.phase == Phase::Ready {
        return p.emit(app);
    }
    if w.main_gone {
        return false;
    }
    let needs = w.queue(p);
    let creating = w.phase == Phase::Creating;
    drop(w);
    if creating || !needs {
        return creating;
    }
    if ensure_window(app) {
        return true;
    }
    // It won't come: forget what was queued for it.
    let mut w = o.win.lock().unwrap();
    if w.phase == Phase::Closed {
        w.queue.clear();
    }
    false
}

/// Waits (up to `max`) until the overlay window listens; creates it if needed.
async fn window_ready(app: &AppHandle, max: Duration) -> bool {
    if !ensure_window(app) {
        return false;
    }
    let t = Instant::now();
    while t.elapsed() < max {
        if app.state::<Overlay>().win.lock().unwrap().phase == Phase::Ready {
            return true;
        }
        sleep(Duration::from_millis(15)).await;
    }
    false
}

// ---------- Hooks ----------

pub fn setup(app: &AppHandle) -> anyhow::Result<()> {
    let settings = JsonStore::<OverlaySettings>::open(app, "overlay")?;
    // A profile's own wheel follows the active profile (and a full game preset's folder).
    let _ = profiles::follow(app, profiles::Follower { name: WHEEL_FILE, reload: recompile, summary: wheel_summary });
    let s = settings.get();
    let cfg = Compiled::from(&s, &effective_wheel(app, &s).1);
    let last_profile = app.try_state::<profiles::Profiles>().map(|p| p.active().to_string() + "||");
    let live = Live { cfg, radial: Radial::default(), capture: Capture::default(), prev_out: State::default(), last_profile, opened: None, seq: 0 };
    app.manage(Overlay {
        store: settings,
        live: Mutex::new(live),
        latency: Mutex::new(Vec::new()),
        win: Mutex::new(Win::default()),
        win_up: AtomicBool::new(false),
    });

    // The overlay page listens: send what waited for it.
    let handle = app.clone();
    app.listen_any(EVENT_READY, move |_| on_ready(&handle));

    // Open-latency hook: the overlay says when an opened menu is on screen.
    let handle = app.clone();
    app.listen_any(EVENT_SHOWN, move |e| on_shown(&handle, e.payload()));

    // Toast on profile switches (profile-changed also fires for renames and colour edits).
    let handle = app.clone();
    app.listen_any(profiles::EVENT, move |e| on_profile_changed(&handle, e.payload()));

    // The app only exits when its last window closes, so the overlay goes with the main window.
    if let Some(main) = app.get_webview_window("main") {
        let handle = app.clone();
        main.on_window_event(move |e| {
            // Only when it is really gone: with "close to tray" the close request is cancelled
            // (`features/system`) and the overlay must keep working.
            if matches!(e, WindowEvent::Destroyed) {
                if let Some(o) = handle.try_state::<Overlay>() {
                    o.win.lock().unwrap().main_gone = true;
                }
                close_window(&handle);
            }
        });
    }
    // No window yet: it is created on first use (see `Win`).
    Ok(())
}

/// Profiles page line for a profile's own wheel.
fn wheel_summary(path: &std::path::Path) -> Vec<String> {
    JsonStore::<Wheel>::read(path).slices.map(|_| "Own radial menu".into()).into_iter().collect()
}

/// The overlay painted an opened menu: records report-to-screen time for that open.
fn on_shown(app: &AppHandle, payload: &str) {
    let Some(o) = app.try_state::<Overlay>() else { return };
    let seq = serde_json::from_str::<serde_json::Value>(payload).ok().and_then(|v| v["seq"].as_u64());
    let at = {
        let mut l = o.live.lock().unwrap();
        match l.opened {
            Some((s, t)) if Some(s as u64) == seq => {
                l.opened = None;
                t
            }
            _ => return,
        }
    };
    let us = at.elapsed().as_micros() as u64;
    let mut v = o.latency.lock().unwrap();
    v.push(us);
    if v.len() > 64 {
        v.remove(0);
    }
    if std::env::var_os("SCS_RADIAL_LATENCY").is_some() {
        eprintln!("overlay: radial menu on screen {:.1} ms after the report", us as f64 / 1000.0);
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct LatencyView {
    pub samples: usize,
    pub last_ms: f64,
    pub median_ms: f64,
    pub max_ms: f64,
}

fn latency_view(v: &[u64]) -> Option<LatencyView> {
    let last = *v.last()?;
    let mut s = v.to_vec();
    s.sort_unstable();
    let ms = |us: u64| (us as f64 / 100.0).round() / 10.0;
    Some(LatencyView { samples: s.len(), last_ms: ms(last), median_ms: ms(s[s.len() / 2]), max_ms: ms(s[s.len() - 1]) })
}

/// Open latency of the radial menu (a controller report arriving -> the overlay has painted the
/// opened menu), over the last opens; None before the first.
#[tauri::command]
pub fn radial_latency(app: AppHandle) -> Option<LatencyView> {
    latency_view(&app.state::<Overlay>().latency.lock().unwrap())
}


fn on_profile_changed(app: &AppHandle, payload: &str) {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(payload) else { return };
    let Some(key) = settings_key(&v) else { return };
    let Some(o) = app.try_state::<Overlay>() else { return };
    let show = {
        let mut live = o.live.lock().unwrap();
        // Only a change of profile toasts here; Game mode on / off sends its own pill.
        let profile_of = |k: &str| k.split('|').next().map(str::to_owned);
        let switched = live.last_profile.as_deref().and_then(profile_of) != profile_of(&key);
        live.last_profile = Some(key);
        switched && live.cfg.s.enabled && live.cfg.s.toast
    };
    if show
        && let Some(t) = toast_from_view(&v) {
            send(app, Pending::Toast(t));
        }
}

/// Which settings a `ProfilesView` says are in use: "<profile>|<game id>|<preset id>".
fn settings_key(v: &serde_json::Value) -> Option<String> {
    let active = v["active"].as_u64()?;
    let g = &v["game"];
    Some(format!("{active}|{}|{}", g["game_id"].as_str().unwrap_or(""), g["preset_id"].as_str().unwrap_or("")))
}

/// Builds the profile pill from a `ProfilesView` (as JSON): "<name> · Profile n". In a game:
/// "<game> · <preset>".
fn toast_from_view(v: &serde_json::Value) -> Option<ToastEvent> {
    let index = v["active"].as_u64()? as usize;
    if let Some(g) = v["game"].as_object() {
        let s = |k: &str| g.get(k).and_then(|x| x.as_str()).unwrap_or("").to_owned();
        return Some(ToastEvent::new("on", s("game_name"), Some(s("preset_name"))));
    }
    let p = &v["profiles"][index];
    let max = v["channel_max"].as_f64().filter(|&m| m > 0.0).unwrap_or(255.0);
    let color = p["color"].as_object().map(|c| {
        let ch = |k: &str| (c.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0) / max * 255.0).round().clamp(0.0, 255.0) as u8;
        format!("#{:02x}{:02x}{:02x}", ch("r"), ch("g"), ch("b"))
    });
    let name = p["name"].as_str().unwrap_or("").to_owned();
    Some(ToastEvent { color, ..ToastEvent::new("profile", name, Some(format!("Profile {}", index + 1))) })
}

/// Normalised (-1..1, +y up) pointer for the radial menu; None while the pad isn't touched.
fn pointer(source: RadialSource, f: &super::Frame) -> Option<(f32, f32)> {
    let n = |v: i16| (v as f32 / 32767.0).clamp(-1.0, 1.0);
    let s = f.state;
    match source {
        RadialSource::RightStick => Some((n(s.right_x), n(s.right_y))),
        RadialSource::RightPad => f.held(Button::RightPadTouch).then(|| (n(s.right_pad_x), n(s.right_pad_y))),
    }
}

/// Runs the radial menu on one report and returns the state the rest of the app should see
/// now and on the previous report (with the menu's button and pointer taken out while it has
/// them; see [`Capture`]).
pub fn on_frame(app: &AppHandle, f: &super::Frame) -> (State, State) {
    let now = Instant::now();
    let Some(o) = app.try_state::<Overlay>() else { return (*f.state, *f.prev) };
    let (event, action, out, prev, tick, warm) = {
        let mut live = o.live.lock().unwrap();
        let l = &mut *live;
        let held = l.cfg.s.enabled && !l.cfg.actions.is_empty() && l.cfg.button.is_some_and(|b| f.held(b));
        let change = if held || l.radial.open || l.radial.flicked {
            // Flick to fire is for the stick (the pad's edge is too easy to reach by accident).
            let flick = l.cfg.s.flick && l.cfg.s.radial_source == RadialSource::RightStick;
            l.radial.step(held, pointer(l.cfg.s.radial_source, f), l.cfg.actions.len(), flick, epoch_ms(now))
        } else {
            None
        };
        let event = match change {
            Some(Change::Opened) => {
                l.capture.start(l.cfg.button, l.cfg.s.radial_source);
                Some(l.open_event(now))
            }
            Some(Change::Moved(s)) => Some(RadialEvent::moved(s)),
            Some(Change::Closed(s)) => Some(RadialEvent::closed(s)),
            None => None,
        };
        l.capture.update(l.radial.open, f.state);
        let out = l.capture.mask(f.state);
        let prev = std::mem::replace(&mut l.prev_out, out);
        let action = match change {
            Some(Change::Closed(Some(i))) => l.cfg.actions.get(i).cloned(),
            _ => None,
        };
        let tick = l.cfg.s.tick && matches!(change, Some(Change::Moved(Some(_))));
        // Pre-warm: a controller is talking and a radial menu is set up, so the first press
        // finds the window ready.
        let warm = l.cfg.wants_window() && !o.win_up.load(Ordering::Relaxed);
        (event, action, out, prev, tick, warm)
    };
    if warm {
        ensure_window(app);
    }
    let Some(event) = event else { return (out, prev) };
    send(app, Pending::Radial(event));
    if tick && let Some(r) = super::haptics::tick_report(app, 1) {
        let _ = f.dev.write(&r);
    }
    if let Some(a) = action {
        run_action(app, f.dev, a);
    }
    (out, prev)
}

/// Milliseconds since the first call (for the flick timer).
fn epoch_ms(now: Instant) -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    now.duration_since(*START.get_or_init(Instant::now)).as_millis() as u64
}

/// Runs a slice's action. Reader thread: anything that waits runs on another thread.
fn run_action(app: &AppHandle, dev: &hidapi::HidDevice, a: Action) {
    let pc = app.try_state::<PcOutput>();
    // Keys, mouse and OS shortcuts: only while "Send key & mouse remaps" is on and not paused.
    let pc_allowed = pc.as_ref().is_none_or(|p| p.keys_active());
    let paused = pc.as_ref().is_some_and(|p| p.paused.load(Ordering::Relaxed));
    match a {
        Action::Nothing => {}
        Action::Combo(keys) if pc_allowed => {
            // Off the reader thread: hold briefly so games that poll see it, then let go.
            std::thread::spawn(move || {
                for t in &keys {
                    t.press();
                }
                std::thread::sleep(TAP);
                for t in keys.iter().rev() {
                    t.release();
                }
            });
        }
        Action::Macro(steps) if pc_allowed => {
            std::thread::spawn(move || play_macro(&steps));
        }
        Action::Shortcut(id) if pc_allowed => super::shortcuts::run(&id),
        Action::Combo(_) | Action::Macro(_) | Action::Shortcut(_) => {}
        Action::Sound(id) if !paused => {
            if let Err(e) = super::snippets::play_output(app, &id) {
                eprintln!("overlay: {id}: {e}");
            }
        }
        Action::Sound(_) => {}
        Action::Profile(index) => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(e) = profiles::activate_profile(app, index).await {
                    eprintln!("overlay: switching to profile {} failed: {e}", index + 1);
                }
            });
        }
        // Like the tray item: never reads which program is in front (that only happens on
        // Steam + View); turns on for the game Game mode was last on, if it still runs.
        Action::GameMode => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(e) = super::autoprofile::toggle_game_mode(app.clone()).await {
                    notify(&app, ToastEvent::new("error", e, None));
                }
            });
        }
        Action::Preset(dir) => super::autoprofile::cycle_preset(app, dev, dir),
    }
}

/// Plays a slice macro (keys and mouse buttons only) with its waits; anything still held at the
/// end is let go.
fn play_macro(steps: &[Step]) {
    let mut held: Vec<vpad::Target> = Vec::new();
    for s in steps {
        match s {
            Step::Down(o) => {
                if let Some(t) = vpad::Target::parse(o) {
                    t.press();
                    held.push(t);
                }
            }
            Step::Up(o) => {
                if let Some(t) = vpad::Target::parse(o) {
                    t.release();
                    held.retain(|h| *h != t);
                }
            }
            Step::Tap(o) => {
                if let Some(t) = vpad::Target::parse(o) {
                    t.press();
                    std::thread::sleep(Duration::from_millis(actions::MACRO_TAP_MS));
                    t.release();
                }
            }
            Step::Wait(ms) => std::thread::sleep(Duration::from_millis(*ms as u64)),
        }
    }
    for t in held.into_iter().rev() {
        t.release();
    }
}

// ---------- Commands ----------

#[tauri::command]
pub fn get_overlay_settings(app: AppHandle) -> OverlaySettings {
    app.state::<Overlay>().store.get()
}

/// Saves the settings (cleaned up and returned); switched off, the overlay window is destroyed.
#[tauri::command]
pub async fn set_overlay_settings(app: AppHandle, settings: OverlaySettings) -> Result<OverlaySettings, String> {
    let mut s = settings;
    s.normalize();
    app.state::<Overlay>().store.update(|v| *v = s.clone());
    // On: the window is created on first use (recompile pre-warms it for a radial menu). Off:
    // recompiled first, so the reader can't pre-warm it again right after it is destroyed.
    recompile(&app);
    if !s.enabled {
        close_window(&app);
    }
    Ok(s)
}

/// Previews the overlay: `what` = "toast" shows the active profile's toast, "radial" opens the
/// radial menu and walks through its slices (nothing fires).
#[tauri::command]
pub async fn preview_overlay(app: AppHandle, what: String) -> Result<(), String> {
    if !app.state::<Overlay>().live.lock().unwrap().cfg.s.enabled {
        return Err("The overlay is switched off.".into());
    }
    if !window_ready(&app, Duration::from_secs(5)).await {
        return Err("could not create the overlay window".into());
    }
    match what.as_str() {
        "toast" => {
            let v = serde_json::to_value(profiles::list_profiles(app.clone())).map_err(|e| e.to_string())?;
            let t = toast_from_view(&v).ok_or("no active profile")?;
            app.emit_to(LABEL, EVENT_TOAST, t).map_err(|e| e.to_string())
        }
        "radial" => {
            let open = app.state::<Overlay>().live.lock().unwrap().open_event(Instant::now());
            let n = open.slices.as_ref().map_or(0, Vec::len);
            if n == 0 {
                return Err("Add a choice and pick what it does first.".into());
            }
            app.emit_to(LABEL, EVENT_RADIAL, open).map_err(|e| e.to_string())?;
            for i in 0..n {
                sleep(Duration::from_millis(1600 / n as u64)).await;
                let _ = app.emit_to(LABEL, EVENT_RADIAL, RadialEvent::moved(Some(i)));
            }
            sleep(Duration::from_millis(400)).await;
            let _ = app.emit_to(LABEL, EVENT_RADIAL, RadialEvent { selected: None, ..RadialEvent::closed(None) });
            Ok(())
        }
        _ => Err(format!("unknown preview {what:?}")),
    }
}

/// One wheel as the Radial menu page shows it.
#[derive(Debug, Clone, Serialize)]
pub struct WheelView {
    pub scope: Scope,
    /// "Profile 2 · Racing", "Toy Shire · Camera fast", "Toy Shire · game changes".
    pub label: String,
    /// It has its own slices (else it uses the wheel one level up).
    pub own: bool,
    pub slices: Vec<Slice>,
}

#[derive(Debug, Clone, Serialize)]
pub struct WheelsView {
    /// The wheel the menu uses right now.
    pub in_use: Scope,
    pub profile: WheelView,
    /// Only while a game is on with game changes.
    pub game: Option<WheelView>,
}

/// Where a scope's own wheel is saved (None: the global one / no game on).
fn wheel_file(app: &AppHandle, scope: Scope) -> Option<std::path::PathBuf> {
    match scope {
        Scope::Everywhere => None,
        Scope::Profile => app.try_state::<profiles::Profiles>().map(|_| profiles::settings_path(app, WHEEL_FILE)),
        Scope::Game => game_wheel_files(app).into_iter().next(),
    }
}

/// The wheels the Radial menu page can edit: the profile's (or full game preset's) and, while a
/// game is on with game changes, the game's.
#[tauri::command]
pub fn get_radial_wheels(app: AppHandle) -> WheelsView {
    let app = &app;
    let global = app.state::<Overlay>().store.get();
    let (in_use, _) = effective_wheel(app, &global);
    let view = |scope, label: String| {
        let own = wheel_file(app, scope).and_then(|f| read_wheel(&f));
        WheelView { scope, label, own: own.is_some(), slices: own.unwrap_or_default() }
    };
    let pv = profiles::list_profiles(app.clone());
    let pv = serde_json::to_value(&pv).unwrap_or_default();
    let profile_label = match app.try_state::<profiles::Profiles>().and_then(|p| p.context()) {
        Some(c) => format!("{} · {}", c.game_name, c.preset_name),
        None => {
            let i = pv["active"].as_u64().unwrap_or(0) as usize;
            let name = pv["profiles"][i]["name"].as_str().unwrap_or("").to_owned();
            if name.is_empty() { format!("Profile {}", i + 1) } else { format!("Profile {} · {name}", i + 1) }
        }
    };
    let game = profiles::overlay(app).map(|o| {
        let label = match o.preset_id {
            Some(_) => format!("{} · {}", o.game_name, o.preset_name),
            None => format!("{} · game changes", o.game_name),
        };
        view(Scope::Game, label)
    });
    WheelsView { in_use, profile: view(Scope::Profile, profile_label), game }
}

/// Gives a profile / game its own wheel (`slices` Some, cleaned up) or hands it back to the one
/// above (None). `Everywhere` edits the global wheel (same as saving the settings).
#[tauri::command]
pub fn set_radial_wheel(app: AppHandle, scope: Scope, slices: Option<Vec<Slice>>) -> Result<WheelsView, String> {
    let slices = slices.map(normalize_slices);
    match scope {
        Scope::Everywhere => {
            let sl = slices.unwrap_or_default();
            app.state::<Overlay>().store.update(|v| v.slices = sl);
        }
        _ => {
            let path = wheel_file(&app, scope).ok_or("No game is on right now.")?;
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            }
            let text = serde_json::to_string_pretty(&Wheel { slices }).map_err(|e| e.to_string())?;
            std::fs::write(&path, text).map_err(|e| format!("saving {}: {e}", path.display()))?;
        }
    }
    recompile(&app);
    let _ = app.emit(EVENT_WHEELS, ());
    Ok(get_radial_wheels(app))
}

/// Sleeps without blocking an async worker (the app has no direct tokio dependency).
async fn sleep(d: Duration) {
    let _ = tauri::async_runtime::spawn_blocking(move || std::thread::sleep(d)).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    const DZ: f32 = DEAD_ZONE;
    const H: f32 = HYSTERESIS_DEG;

    /// Point at `deg` clockwise from up, at radius `r`.
    fn at(deg: f32, r: f32) -> (f32, f32) {
        let a = deg.to_radians();
        (r * a.sin(), r * a.cos())
    }

    fn sel(deg: f32, n: usize, prev: Option<usize>) -> Option<usize> {
        let (x, y) = at(deg, 1.0);
        select_slice(x, y, n, prev, DZ, H)
    }

    #[test]
    fn angle_maps_to_slice() {
        // 8 slices of 45°, slice 0 centred on up, the others clockwise.
        assert_eq!(sel(0.0, 8, None), Some(0));
        assert_eq!(sel(21.0, 8, None), Some(0));
        assert_eq!(sel(24.0, 8, None), Some(1));
        assert_eq!(sel(90.0, 8, None), Some(2));
        assert_eq!(sel(180.0, 8, None), Some(4));
        assert_eq!(sel(270.0, 8, None), Some(6));
        assert_eq!(sel(340.0, 8, None), Some(0));
        assert_eq!(sel(330.0, 8, None), Some(7));
        // 4 slices: up, right, down, left.
        assert_eq!(sel(44.0, 4, None), Some(0));
        assert_eq!(sel(46.0, 4, None), Some(1));
        assert_eq!(sel(200.0, 4, None), Some(2));
        assert_eq!(sel(300.0, 4, None), Some(3));
        // 1 slice: anywhere outside the dead zone. 0 slices: nothing.
        assert_eq!(sel(123.0, 1, None), Some(0));
        assert_eq!(sel(0.0, 0, None), None);
    }

    #[test]
    fn dead_zone_keeps_previous_selection() {
        let (x, y) = at(90.0, DZ * 0.9);
        assert_eq!(select_slice(x, y, 8, None, DZ, H), None);
        assert_eq!(select_slice(x, y, 8, Some(5), DZ, H), Some(5));
        assert_eq!(select_slice(0.0, 0.0, 8, Some(3), DZ, H), Some(3));
        // A stale selection from a longer menu is dropped.
        assert_eq!(select_slice(0.0, 0.0, 4, Some(6), DZ, H), None);
        let (x, y) = at(90.0, DZ * 1.1);
        assert_eq!(select_slice(x, y, 8, None, DZ, H), Some(2));
    }

    #[test]
    fn hysteresis_holds_near_edges() {
        // The edge between slices 0 and 1 (of 8) is at 22.5°.
        assert_eq!(sel(22.5 + H - 0.5, 8, Some(0)), Some(0));
        assert_eq!(sel(22.5 + H + 0.5, 8, Some(0)), Some(1));
        // Coming back, slice 1 holds until 22.5 - H.
        assert_eq!(sel(22.5 - H + 0.5, 8, Some(1)), Some(1));
        assert_eq!(sel(22.5 - H - 0.5, 8, Some(1)), Some(0));
        // Across the 0/360 wrap.
        assert_eq!(sel(360.0 - 22.5 - H + 0.5, 8, Some(0)), Some(0));
        assert_eq!(sel(360.0 - 22.5 - H - 0.5, 8, Some(0)), Some(7));
        // A far jump always switches.
        assert_eq!(sel(180.0, 8, Some(0)), Some(4));
    }

    #[test]
    fn radial_opens_moves_and_fires_on_release() {
        let mut r = Radial::default();
        assert_eq!(r.step(false, Some(at(90.0, 1.0)), 4, false, 0), None);
        assert_eq!(r.step(true, Some((0.0, 0.0)), 4, false, 0), Some(Change::Opened));
        assert_eq!(r.step(true, Some((0.0, 0.0)), 4, false, 0), None);
        assert_eq!(r.step(true, Some(at(90.0, 1.0)), 4, false, 0), Some(Change::Moved(Some(1))));
        assert_eq!(r.step(true, Some(at(95.0, 1.0)), 4, false, 0), None, "only changes are reported");
        // The stick springs back to the centre: the selection is kept.
        assert_eq!(r.step(true, Some((0.0, 0.0)), 4, false, 0), None);
        assert_eq!(r.step(false, None, 4, false, 0), Some(Change::Closed(Some(1))));
        assert!(!r.open);
        // Open and let go without pointing anywhere: nothing fires.
        assert_eq!(r.step(true, None, 4, false, 0), Some(Change::Opened));
        assert_eq!(r.step(true, None, 4, false, 0), None);
        assert_eq!(r.step(false, None, 4, false, 0), Some(Change::Closed(None)));
    }

    #[test]
    fn flick_fires_after_a_brief_full_push_and_waits_for_release() {
        let mut r = Radial::default();
        let full = Some(at(90.0, 0.95));
        assert_eq!(r.step(true, None, 4, true, 0), Some(Change::Opened));
        assert_eq!(r.step(true, full, 4, true, 10), Some(Change::Moved(Some(1))));
        assert_eq!(r.step(true, full, 4, true, 10 + FLICK_MS - 1), None, "not held long enough yet");
        assert_eq!(r.step(true, full, 4, true, 10 + FLICK_MS), Some(Change::Closed(Some(1))));
        assert!(!r.open);
        // Still held: stays closed, nothing reopens or fires.
        assert_eq!(r.step(true, full, 4, true, 500), None);
        assert_eq!(r.step(true, None, 4, true, 600), None);
        assert_eq!(r.step(false, None, 4, true, 700), None);
        // Let go, press again: a fresh menu.
        assert_eq!(r.step(true, None, 4, true, 800), Some(Change::Opened));
        // A push below the flick radius, or moving to another slice, restarts the timer.
        let part = Some(at(90.0, 0.8));
        assert_eq!(r.step(true, part, 4, true, 810), Some(Change::Moved(Some(1))));
        assert_eq!(r.step(true, part, 4, true, 2000), None);
        assert_eq!(r.step(true, Some(at(180.0, 1.0)), 4, true, 2010), Some(Change::Moved(Some(2))));
        assert_eq!(r.step(true, Some(at(0.0, 1.0)), 4, true, 2100), Some(Change::Moved(Some(0))));
        assert_eq!(r.step(true, Some(at(0.0, 1.0)), 4, true, 2100 + FLICK_MS), Some(Change::Closed(Some(0))));
        // Off: a full push never fires.
        let mut r = Radial::default();
        r.step(true, None, 4, false, 0);
        r.step(true, full, 4, false, 10);
        assert_eq!(r.step(true, full, 4, false, 5000), None);
        assert!(r.open);
    }

    #[test]
    fn capture_hides_button_and_pointer_until_released() {
        let bit = |b: Button| 1u32 << b.bit();
        let st = |buttons: u32, rx: i16, ry: i16| State { buttons, right_x: rx, right_y: ry, ..Default::default() };
        let mut c = Capture::default();
        c.start(Some(Button::L4), RadialSource::RightStick);
        // Open: L4 and the stick (and its touch) are hidden, other buttons pass.
        let raw = st(bit(Button::L4) | bit(Button::A) | bit(Button::RightStickTouch), 30000, 0);
        c.update(true, &raw);
        let m = c.mask(&raw);
        assert_eq!(m.buttons, bit(Button::A));
        assert_eq!((m.right_x, m.right_y), (0, 0));
        // Closed while L4 is still held and the stick still pushed: still hidden.
        c.update(false, &raw);
        assert_eq!(c.mask(&raw).buttons, bit(Button::A));
        // L4 let go, stick still out: the button is back, the stick stays centred.
        let raw = st(bit(Button::A), 30000, 0);
        c.update(false, &raw);
        assert_eq!(c.button, None);
        assert_eq!(c.mask(&raw).right_x, 0);
        // The stick back near the centre: everything passes again.
        let raw = st(bit(Button::L4), 3000, -2000);
        c.update(false, &raw);
        assert_eq!(c, Capture::default());
        assert_eq!(c.mask(&raw), raw);
        // Right pad: touch, click, position and pressure hidden until the finger lifts.
        let mut c = Capture::default();
        c.start(Some(Button::R5), RadialSource::RightPad);
        let raw = State { buttons: bit(Button::R5) | bit(Button::RightPadTouch) | bit(Button::RightPadClick), right_pad_x: 9000, right_pad_pressure: 400, right_x: 5000, ..Default::default() };
        c.update(false, &raw);
        let m = c.mask(&raw);
        assert_eq!((m.buttons, m.right_pad_x, m.right_pad_pressure, m.right_x), (0, 0, 0, 5000));
        let lifted = State { right_x: 5000, ..Default::default() };
        c.update(false, &lifted);
        assert_eq!(c, Capture::default());
    }

    #[test]
    fn choices_without_an_action_stay_out_of_the_wheel() {
        let sl = |label: &str, action: &str| Slice { label: label.into(), icon: "home".into(), action: action.into(), ..Default::default() };
        let slices = [sl("New", ""), sl("Heal", "Key:KeyH"), sl("Bad", "Key:Nope"), sl("Map", "Key:KeyM")];
        let c = Compiled::from(&OverlaySettings::default(), &slices);
        assert_eq!(c.views.iter().map(|v| v.label.as_str()).collect::<Vec<_>>(), ["Heal", "Map"]);
        assert_eq!(c.actions.len(), 2);
        assert!(c.actions.iter().all(|a| *a != Action::Nothing));
        // Only empty choices: no wheel, so the button isn't taken over.
        assert!(Compiled::from(&OverlaySettings::default(), &[sl("", "")]).actions.is_empty());
    }

    #[test]
    fn old_settings_files_keep_their_wheel_and_get_new_defaults() {
        let s: OverlaySettings = serde_json::from_str(r#"{"enabled":true,"toast":true,"radial_button":"L4","radial_source":"right_stick",
            "slices":[{"label":"Heal","icon":"healing","action":"Key:KeyH"}]}"#).unwrap();
        assert_eq!(s.slices.len(), 1);
        assert_eq!((s.animation, s.tick, s.flick), (Animation::Fast, true, false));
        // A partial file: the rest are defaults.
        let s: OverlaySettings = serde_json::from_str(r#"{"toast": false}"#).unwrap();
        assert!(s.enabled && !s.toast && s.slices.is_empty());
        let s: OverlaySettings = serde_json::from_str(r#"{"radial_source": "right_pad", "slices": [{"label": "A"}]}"#).unwrap();
        assert_eq!((s.radial_source, s.slices[0].action.as_str()), (RadialSource::RightPad, ""));
        let w: Wheel = serde_json::from_str("{}").unwrap();
        assert_eq!(w.slices, None);
        let w: Wheel = serde_json::from_str(r#"{"slices":[{"label":"A","action":"Key:Nope"}]}"#).unwrap();
        assert_eq!(normalize_slices(w.slices.unwrap())[0].action, "");
        assert_eq!(serde_json::to_string(&Animation::Smooth).unwrap(), r#""smooth""#);
        let v = latency_view(&[3000, 1000, 2000]).unwrap();
        assert_eq!((v.samples, v.last_ms, v.median_ms, v.max_ms), (3, 2.0, 2.0, 3.0));
        assert!(latency_view(&[]).is_none());
    }

    #[test]
    fn settings_are_cleaned_up() {
        let mut s = OverlaySettings {
            radial_button: Some("NotAButton".into()),
            slices: (0..10)
                .map(|i| Slice {
                    label: format!("  slice {i} with a very long label indeed  "),
                    icon: "Home".into(),
                    action: "Key:KeyW".into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        s.slices[0].icon = "<script>".into();
        s.slices[1].action = "Key:Nope".into();
        s.slices[2].action = "Profile:4".into();
        s.slices[3].action = "Profile:5".into();
        s.slices[4].action = "Mouse:Left".into();
        s.normalize();
        assert_eq!(s.radial_button, None);
        assert_eq!(s.slices.len(), MAX_SLICES);
        assert_eq!(s.slices[0].label.chars().count(), MAX_LABEL);
        assert_eq!(s.slices[0].icon, "");
        assert_eq!(s.slices[5].icon, "home");
        assert_eq!(s.slices[1].action, "");
        assert_eq!(s.slices[2].action, "Profile:4");
        assert_eq!(s.slices[3].action, "");
        assert_eq!(s.slices[4].action, "Mouse:Left");

        let mut ok = OverlaySettings { radial_button: Some("L4".into()), ..Default::default() };
        ok.normalize();
        assert_eq!(ok.radial_button.as_deref(), Some("L4"));
        let a = |id: &str| Action::parse(&Slice { action: id.into(), ..Default::default() });
        assert_eq!(a("Profile:1"), Some(Action::Profile(0)));
        assert_eq!(a("Profile:0"), None);
        assert_eq!(a(""), Some(Action::Nothing));
    }

    #[test]
    fn more_slice_actions_parse_and_clean_up() {
        let sl = |action: &str, combo: &[&str], steps: Vec<Step>| Slice {
            action: action.into(),
            combo: combo.iter().map(|s| s.to_string()).collect(),
            steps,
            ..Default::default()
        };
        let a = |s: &Slice| Action::parse(s);
        let t = |id: &str| vpad::Target::parse(id).unwrap();
        assert_eq!(a(&sl("Combo", &["Key:ControlLeft", "Key:KeyZ"], vec![])), Some(Action::Combo(vec![t("Key:ControlLeft"), t("Key:KeyZ")])));
        assert_eq!(a(&sl("Combo", &[], vec![])), None);
        assert_eq!(a(&sl("Combo", &["Key:KeyA", "Key:KeyB", "Key:KeyC", "Key:KeyD", "Key:KeyE"], vec![])), None);
        assert_eq!(a(&sl("Combo", &["A"], vec![])), None, "no pad buttons");
        let m = vec![Step::Down("Key:ShiftLeft".into()), Step::Tap("Key:KeyA".into()), Step::Wait(50), Step::Up("Key:ShiftLeft".into())];
        assert_eq!(a(&sl("Macro", &[], m.clone())), Some(Action::Macro(m.clone())));
        assert_eq!(a(&sl("Macro", &[], vec![])), None);
        assert_eq!(a(&sl("Macro", &[], vec![Step::Tap("X".into())])), None, "no pad buttons in slice macros");
        assert_eq!(a(&sl("Macro", &[], vec![Step::Wait(20_000)])), None);
        assert_eq!(a(&sl("GameMode", &[], vec![])), Some(Action::GameMode));
        assert_eq!(a(&sl("Preset:next", &[], vec![])), Some(Action::Preset(1)));
        assert_eq!(a(&sl("Preset:prev", &[], vec![])), Some(Action::Preset(-1)));
        assert_eq!(a(&sl("Preset:up", &[], vec![])), None);
        assert_eq!(a(&sl("Sound:boom_1", &[], vec![])), Some(Action::Sound("Sound:boom_1".into())));
        assert_eq!(a(&sl("Jingle:chime", &[], vec![])), Some(Action::Sound("Jingle:chime".into())));
        assert_eq!(a(&sl("Sys:SnapLeft", &[], vec![])), Some(Action::Shortcut("Sys:SnapLeft".into())));
        assert_eq!(a(&sl("Url:https://example.com", &[], vec![])), Some(Action::Shortcut("Url:https://example.com".into())));
        assert_eq!(a(&sl("Url:file:///etc/passwd", &[], vec![])), None);
        assert_eq!(a(&sl(r#"Run:["/usr/bin/foot"]"#, &[], vec![])), Some(Action::Shortcut(r#"Run:["/usr/bin/foot"]"#.into())));
        assert_eq!(a(&sl("Layer:1", &[], vec![])), None);
        assert_eq!(a(&sl("X", &[], vec![])), None);
        // Combo / macro data only stays with its kind; it round-trips through JSON.
        let mut s = OverlaySettings {
            slices: vec![sl("Key:KeyA", &["Key:KeyB"], m.clone()), sl("Macro", &["Key:KeyB"], m.clone()), sl("Combo", &["Key:AltLeft", "Key:F4"], vec![])],
            ..Default::default()
        };
        s.normalize();
        assert!(s.slices[0].combo.is_empty() && s.slices[0].steps.is_empty());
        assert!(s.slices[1].combo.is_empty() && s.slices[1].steps == m);
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains(r#""macro":[{"down":"Key:ShiftLeft"}"#), "{json}");
        assert!(!json.contains(r#""combo":[]"#), "{json}");
        let back: OverlaySettings = serde_json::from_str(&json).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn toast_reads_profiles_view() {
        let v = serde_json::json!({
            "active": 1, "channel_max": 200,
            "profiles": [
                { "index": 0, "name": "Desktop", "color": null },
                { "index": 1, "name": "Racing", "color": { "r": 200, "g": 100, "b": 0, "w": 0 } }
            ]
        });
        let t = toast_from_view(&v).unwrap();
        assert_eq!((t.kind, t.text.as_str(), t.detail.as_deref(), t.ms), ("profile", "Racing", Some("Profile 2"), 1800));
        assert_eq!(t.color.as_deref(), Some("#ff8000"));
        let v0 = serde_json::json!({ "active": 0, "channel_max": 200, "profiles": [{ "name": "Desktop", "color": null }] });
        assert_eq!(toast_from_view(&v0).unwrap().color, None);
        // In a game: the game and what it uses.
        let g = serde_json::json!({ "active": 0, "channel_max": 200, "profiles": [{ "name": "Desktop" }],
            "game": { "game_name": "Toy Shire", "preset_name": "Profile + game changes" } });
        let t = toast_from_view(&g).unwrap();
        assert_eq!((t.kind, t.text.as_str(), t.detail.as_deref()), ("on", "Toy Shire", Some("Profile + game changes")));
        assert_eq!(ToastEvent::new("error", "x", None).ms, 3000);
    }

    fn kinds(w: &Win) -> Vec<String> {
        w.queue
            .iter()
            .map(|q| match q {
                Pending::Toast(t) => format!("toast {}", t.text),
                Pending::Radial(r) if r.slices.is_some() => "open".into(),
                Pending::Radial(r) if r.open => format!("move {:?}", r.selected),
                Pending::Radial(_) => "close".into(),
            })
            .collect()
    }

    #[test]
    fn queue_keeps_what_the_new_window_must_show() {
        let open = || Pending::Radial(RadialEvent::opened(vec![], Animation::Fast, 1));
        let mv = |i| Pending::Radial(RadialEvent::moved(Some(i)));
        let toast = |s: &str| Pending::Toast(ToastEvent::new("profile", s, None));
        let mut w = Win::default();
        // A move or close with no menu waiting needs no window.
        assert!(!w.queue(mv(0)));
        assert!(!w.queue(Pending::Radial(RadialEvent::closed(None))));
        assert!(w.queue.is_empty());
        // An open (and toasts) need it; only the newest selection is kept.
        assert!(w.queue(toast("A")));
        assert!(w.queue(open()));
        assert!(!w.queue(mv(1)));
        assert!(!w.queue(mv(2)));
        assert_eq!(kinds(&w), ["toast A", "open", "move Some(2)"]);
        // Closed before the window could show it: the menu is dropped whole, toasts stay.
        assert!(!w.queue(Pending::Radial(RadialEvent::closed(Some(2)))));
        assert_eq!(kinds(&w), ["toast A"]);
        // A second open replaces the first.
        w.queue(open());
        w.queue(open());
        assert_eq!(kinds(&w), ["toast A", "open"]);
        // At most three toasts wait (the oldest goes).
        for t in ["B", "C", "D"] {
            assert!(w.queue(toast(t)));
        }
        assert_eq!(kinds(&w), ["open", "toast B", "toast C", "toast D"]);
    }

    #[test]
    fn window_creation_retries_after_a_failure_and_never_after_exit() {
        let t0 = Instant::now();
        let mut w = Win::default();
        assert!(w.start_creating(t0));
        assert!(!w.start_creating(t0), "already being created");
        w.reset();
        w.failed_at = Some(t0);
        assert!(!w.start_creating(t0 + Duration::from_secs(5)));
        assert!(w.start_creating(t0 + RETRY_AFTER));
        let g = w.generation;
        w.reset();
        assert_ne!(w.generation, g, "a creation still running is told it is stale");
        assert!(w.queue.is_empty());
        w.main_gone = true;
        assert!(!w.start_creating(t0 + RETRY_AFTER * 2));
    }
}
