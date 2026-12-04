//! Trackpad settings as saved per profile (`profiles/<n>/trackpad.json`; field names and
//! defaults are the file format), the click pressure gate, and a game's changes to a pad.

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Off,
    Mouse,
    Scroll,
    Dpad,
    Grid,
    /// A stick on the virtual controller (needs the virtual pad on; see `pad.rs`).
    Joystick,
}

/// Which stick a pad in Joystick mode drives. `Auto` = the stick on the pad's own side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StickSide {
    #[default]
    Auto,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StickStyle {
    /// Thumb position on the pad = stick deflection; centred when you lift.
    #[default]
    Absolute,
    /// Swipe speed = stick deflection, easing back to centre (third-person cameras).
    Camera,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClickAction {
    #[default]
    Left,
    Right,
    Middle,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Activation {
    Touch,
    #[default]
    Click,
}

crate::store::with_defaults! {
/// Settings for one trackpad. Only the fields of the chosen `mode` matter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PadSettings {
    pub mode: Mode = Mode::Off,
    // Mouse
    /// Speed multiplier, 0.1..=5 (1 = a full swipe moves about 1000 pixels).
    pub sensitivity: f32 = 1.0,
    /// 0..=1: how much faster quick swipes move than slow ones.
    pub acceleration: f32 = 0.0,
    /// Keep gliding after a flick.
    pub trackball: bool = false,
    /// 0..=1: how quickly a glide slows down.
    pub friction: f32 = 0.5,
    /// Legacy mouse-mode click (before `press`); only read to fill in `press`.
    #[serde(skip_serializing)]
    pub click: ClickAction = ClickAction::Left,
    /// What pressing the pad down does, in every mode except Off (and except D-pad/grid when
    /// they are set to work on press, where the press picks the zone). Output id as in remap:
    /// `Mouse:<button>` or `Key:<KeyboardEvent.code>`; "" = nothing. None = old file, use `click`.
    #[serde(default)] // missing in old files = None, so `click` is used
    pub press: Option<String> = Some("Mouse:Left".into()),
    // Scroll
    /// Notch multiplier, 0.25..=4 (1 = about 16 notches per full swipe or per circle).
    pub scroll_speed: f32 = 1.0,
    /// Scroll by drawing circles (clockwise = down) instead of swiping up/down.
    pub circular: bool = false,
    pub invert_scroll: bool = false,
    // D-pad and grid
    pub activation: Activation = Activation::Click,
    /// D-pad: 8 directions (diagonals press two keys) instead of 4.
    pub eight_way: bool = false,
    /// D-pad: centre area that does nothing, as a fraction of the radius (0..=0.8).
    pub dead_zone: f32 = 0.3,
    /// D-pad keys: up, down, left, right. Ids as in remap: `Key:<KeyboardEvent.code>` or
    /// `Mouse:<button>`; "" = nothing.
    pub dpad_keys: [String; 4] = ["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"].map(|k| format!("Key:{k}")),
    /// How hard a press must be before it counts as a click (all modes).
    pub click_pressure: ClickPressure = ClickPressure::Medium,
    /// Mouse mode: hold the pointer still while clicking, so clicks land where you aimed.
    pub steady_click: bool = true,
    /// Mouse and camera stick: ignore the slide of a thumb leaving the pad (slow moves wait 20 ms).
    pub lift_guard: bool = true,
    /// Grid keys, row by row from the top-left; "" = nothing.
    pub grid_keys: [String; 9] = std::array::from_fn(|i| format!("Key:Digit{}", i + 1)),
    // Joystick
    pub stick: StickSide = StickSide::Auto,
    pub stick_style: StickStyle = StickStyle::Absolute,
    /// Absolute: centre area that reads as a centred stick (fraction of the radius, 0..=0.5).
    pub stick_inner: f32 = 0.12,
    /// Absolute: distance from the centre where the stick is fully pushed (0.4..=1).
    pub stick_outer: f32 = 0.75,
    /// Camera: speed multiplier, 0.1..=5 (1 = a quick swipe of about 2/3 pad width per second is full tilt).
    pub camera_speed: f32 = 1.0,
    /// Camera: 0..=1, how long the stick keeps turning after the thumb lifts (0 = stops at once).
    pub camera_glide: f32 = 0.3,
    /// Camera: smallest deflection a moving thumb gives (0..=0.5), to get past games' own dead zone.
    pub camera_min: f32 = 0.15,
    /// Camera: tilt toward the thumb while it is on the pad's rim, like a held stick (0 = off, ..=1).
    pub edge_spin: f32 = 0.5,
    /// What pressing the pad does in Joystick mode: "auto" = the stick's click (L3 / R3), a
    /// controller button id ("A", "L3", ...), a `Key:` / `Mouse:` id, or "" for nothing.
    pub stick_press: String = STICK_PRESS_AUTO.into(),
}
}

/// `stick_press` value meaning "the target stick's own click".
pub const STICK_PRESS_AUTO: &str = "auto";

impl PadSettings {
    /// Clamps numbers into range and blanks key ids that can't be sent.
    pub fn sanitized(mut self) -> Self {
        let fix = |v: f32, lo: f32, hi: f32, def: f32| if v.is_finite() { v.clamp(lo, hi) } else { def };
        self.sensitivity = fix(self.sensitivity, 0.1, 5.0, 1.0);
        self.acceleration = fix(self.acceleration, 0.0, 1.0, 0.0);
        self.friction = fix(self.friction, 0.0, 1.0, 0.5);
        self.scroll_speed = fix(self.scroll_speed, 0.25, 4.0, 1.0);
        self.dead_zone = fix(self.dead_zone, 0.0, 0.8, 0.3);
        self.stick_inner = fix(self.stick_inner, 0.0, 0.5, 0.12);
        self.stick_outer = fix(self.stick_outer, 0.4, 1.0, 0.75).max(self.stick_inner + 0.1);
        self.camera_speed = fix(self.camera_speed, 0.1, 5.0, 1.0);
        self.camera_glide = fix(self.camera_glide, 0.0, 1.0, 0.3);
        self.camera_min = fix(self.camera_min, 0.0, 0.5, 0.15);
        self.edge_spin = fix(self.edge_spin, 0.0, 1.0, 0.5);
        let sp = self.stick_press.trim();
        if !(sp.is_empty() || sp == STICK_PRESS_AUTO || Target::parse(sp).is_some() || crate::features::pad::pad_bits(sp).is_some()) {
            self.stick_press = STICK_PRESS_AUTO.into();
        }
        let press = self.press.take().unwrap_or_else(|| match self.click {
            ClickAction::None => String::new(),
            button => format!("Mouse:{button:?}"),
        });
        self.press = Some(press);
        for k in self.dpad_keys.iter_mut().chain(self.grid_keys.iter_mut()).chain(self.press.iter_mut()) {
            if Target::parse(k).is_none() {
                k.clear();
            }
        }
        self
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TrackpadSettings {
    pub left: PadSettings,
    pub right: PadSettings,
}

/// Click threshold. Measured 2026-11-21 (pad_click_capture): a resting thumb reads ~400–600,
/// the controller's own click fires at ~8,900 of a 10,000–14,000 press, which feels late and
/// mushy. Light/Medium let the Studio decide the click from pressure, earlier and crisper.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClickPressure {
    Light,
    #[default]
    Medium,
    /// The controller's own click switch point.
    Firm,
}

impl ClickPressure {
    /// Decides the click for one pad from pressure, with hysteresis (`down` = it was clicked on
    /// the last report), or from the controller's own click `bit`.
    pub(super) fn click(self, down: bool, touch: bool, bit: bool, pressure: f32) -> bool {
        // (press, release) pressure levels.
        let (on, off) = match self {
            ClickPressure::Light => (3500.0, 2200.0),
            ClickPressure::Medium => (5500.0, 3500.0),
            ClickPressure::Firm => return bit,
        };
        touch && (bit || if down { pressure > off } else { pressure >= on })
    }
}

impl TrackpadSettings {
    pub(super) fn any_on(&self) -> bool {
        self.left.mode != Mode::Off || self.right.mode != Mode::Off
    }

    /// Profiles-tab lines, e.g. ["Right pad: mouse"] or ["Trackpads off"].
    pub(super) fn summary(&self) -> Vec<String> {
        let name = |m: Mode| match m {
            Mode::Joystick => "joystick",
            Mode::Off => "off",
            Mode::Mouse => "mouse",
            Mode::Scroll => "scroll wheel",
            Mode::Dpad => "arrow keys",
            Mode::Grid => "key grid",
        };
        if !self.any_on() {
            return vec!["Trackpads off".into()];
        }
        [("Left pad", self.left.mode), ("Right pad", self.right.mode)]
            .into_iter()
            .filter(|(_, m)| *m != Mode::Off)
            .map(|(pad, m)| format!("{pad}: {}", name(m)))
            .collect()
    }
}

pub(super) fn summary(path: &Path) -> Vec<String> {
    let mut lines = Store::read(path).summary();
    // Desktop profiles (profiles/<n>/) never use Joystick mode; game presets do.
    if path.components().any(|c| c.as_os_str() == "profiles") {
        for l in &mut lines {
            if l.ends_with("joystick") {
                l.push_str(" (games only)");
            }
        }
    }
    lines
}

/// A game's change to one pad (Games page, "In games"): applied on top of the profile's pad
/// while a game is in front.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PadOverride {
    /// None = keep the profile's pad as it is (mode and press).
    pub mode: Option<Mode>,
    /// Joystick: which stick and how it moves.
    pub stick: StickSide,
    pub stick_style: StickStyle,
    /// What pressing the pad does: a controller button id ("L3", "A", ...), `Key:` / `Mouse:`
    /// (e.g. "Mouse:Left"), or "" for nothing.
    pub press: String,
    /// Joystick fine-tuning; None = the profile pad's own values (or their defaults).
    pub stick_inner: Option<f32>,
    pub stick_outer: Option<f32>,
    pub camera_speed: Option<f32>,
    pub camera_glide: Option<f32>,
    pub camera_min: Option<f32>,
    pub edge_spin: Option<f32>,
    /// The rest of the Trackpads page's settings for this pad; None = the profile pad's own value.
    pub sensitivity: Option<f32>,
    pub acceleration: Option<f32>,
    pub trackball: Option<bool>,
    pub friction: Option<f32>,
    pub steady_click: Option<bool>,
    pub lift_guard: Option<bool>,
    pub click_pressure: Option<ClickPressure>,
    pub scroll_speed: Option<f32>,
    pub circular: Option<bool>,
    pub invert_scroll: Option<bool>,
}

/// The profile's pad with a game's change on top (pure).
pub fn apply_override(pad: &PadSettings, o: &PadOverride) -> PadSettings {
    let Some(mode) = o.mode else { return pad.clone() };
    let mut p = PadSettings { mode, ..pad.clone() };
    let press = o.press.trim().to_owned();
    if mode == Mode::Joystick {
        p.stick = o.stick;
        p.stick_style = o.stick_style;
        p.stick_press = press;
        let set = |v: &mut f32, x: Option<f32>| if let Some(x) = x { *v = x };
        set(&mut p.stick_inner, o.stick_inner);
        set(&mut p.stick_outer, o.stick_outer);
        set(&mut p.camera_speed, o.camera_speed);
        set(&mut p.camera_glide, o.camera_glide);
        set(&mut p.camera_min, o.camera_min);
        set(&mut p.edge_spin, o.edge_spin);
    } else if press.is_empty() || Target::parse(&press).is_some() {
        p.press = Some(press);
    }
    let set = |v: &mut f32, x: Option<f32>| if let Some(x) = x { *v = x };
    set(&mut p.sensitivity, o.sensitivity);
    set(&mut p.acceleration, o.acceleration);
    set(&mut p.friction, o.friction);
    set(&mut p.scroll_speed, o.scroll_speed);
    let flag = |v: &mut bool, x: Option<bool>| if let Some(x) = x { *v = x };
    flag(&mut p.trackball, o.trackball);
    flag(&mut p.steady_click, o.steady_click);
    flag(&mut p.lift_guard, o.lift_guard);
    flag(&mut p.circular, o.circular);
    flag(&mut p.invert_scroll, o.invert_scroll);
    if let Some(c) = o.click_pressure {
        p.click_pressure = c;
    }
    p.sanitized()
}

/// What the runtime uses: the game's pad changes on top (`game` = the overrides in use, if a
/// game is in front), and Joystick mode only in games (`in_game`: a game is in front or a
/// game's own full preset is in use); in a plain desktop profile a Joystick pad is Off.
pub fn effective(s: &TrackpadSettings, in_game: bool, game: Option<[&PadOverride; 2]>) -> TrackpadSettings {
    let (left, right) = match game {
        Some([l, r]) => (apply_override(&s.left, l), apply_override(&s.right, r)),
        None => (s.left.clone(), s.right.clone()),
    };
    let fix = |p: PadSettings| if p.mode == Mode::Joystick && !in_game { PadSettings { mode: Mode::Off, ..p } } else { p };
    TrackpadSettings { left: fix(left), right: fix(right) }
}

/// The settings to run now (profile file + game changes while a game is in front).
pub(super) fn runtime_settings(app: &AppHandle, s: &TrackpadSettings) -> TrackpadSettings {
    let ov = profiles::overlay(app);
    effective(s, profiles::in_game(app), ov.as_ref().map(|o| [&o.overrides.left, &o.overrides.right]))
}
