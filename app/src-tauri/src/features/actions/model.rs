//! The bindings data model: what `bindings.json` holds (version 2; the older `[{from, to}]`
//! list still loads), what an output id means ([`classify`]), the checks an edit must pass
//! ([`check_binding`], [`check_chord`]) and the "Window control" preset.

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;
use triton_hid::buttons::Button;

pub const VERSION: u32 = 2;
pub const DEFAULT_LONG_MS: u32 = 400;
pub const DEFAULT_DOUBLE_MS: u32 = 250;
pub const DEFAULT_CHORD_MS: u32 = 60;
pub const DEFAULT_TURBO_HZ: f32 = 10.0;
/// A press that is decided after the button was already let go (a tap) is sent as a pulse
/// this long, so games polling at 60 Hz still see it. Held outputs also last at least this long.
pub const TAP_MS: u64 = 50;
/// How long a macro key with zero hold time (`tap`, or `down` then `up` with no wait) is held.
pub const MACRO_TAP_MS: u64 = 30;
pub const MAX_OUTPUTS: usize = 4;
pub const MAX_LAYER: u8 = 3;
pub const PROFILE_SLOTS: usize = 4;
pub const MAX_MACRO_STEPS: usize = 64;

// ---------------------------------------------------------------- data model

/// When an activator fires.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum When {
    /// As soon as the press is known to be a normal press (at once, unless the button also
    /// has a long press or double tap, which delay it until that is ruled out).
    #[default]
    Press,
    /// When a normal press is let go (release-press timing). Sent as a short pulse.
    Release,
    /// After the button has been held `ms` (default 400).
    Long,
    /// On the second press, if it starts within `ms` (default 250) of letting go the first.
    Double,
}

/// How an activator's outputs behave once it fires.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    /// Held while the button is held (a pulse if it fired after the button was let go).
    #[default]
    Hold,
    /// Each firing flips the outputs on or off.
    Toggle,
    /// Pressed and released `hz` times a second while the button is held.
    Turbo,
    /// Pressed when it fires and kept down until the layer the binding is saved on turns off
    /// (the layer button is let go), however often it fires in between. Made for Alt+Tab on a
    /// layer: Alt latches on the first Tab and is let go with the layer, which picks the
    /// window. On the base layer it acts like `Hold`. Outputs can't be layers or profiles.
    Latch,
}

/// One step of a macro. JSON: `{"down":"Key:ControlLeft"}`, `{"tap":"Key:KeyC"}`,
/// `{"up":"Key:ControlLeft"}`, `{"wait":50}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Down(String),
    Up(String),
    Tap(String),
    Wait(u32),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Activator {
    pub on: When,
    pub style: Style,
    pub outputs: Vec<String>,
    #[serde(rename = "macro", skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<Step>,
    /// Long press: hold time. Double tap: the gap allowed between the taps.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ms: Option<u32>,
    /// Turbo rate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hz: Option<f32>,
}

impl Activator {
    pub fn press(outputs: Vec<String>) -> Self {
        Self { outputs, ..Default::default() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ButtonBinding {
    pub from: String,
    /// 0 = base; 1..=MAX_LAYER = only while that layer is on.
    #[serde(default)]
    pub layer: u8,
    pub activators: Vec<Activator>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Chord {
    /// 2 or 3 buttons, kept sorted.
    pub buttons: Vec<String>,
    #[serde(default)]
    pub layer: u8,
    /// How close together the presses must start (default 60 ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_ms: Option<u32>,
    /// What the chord does (`on` is ignored: a chord fires when it is recognised).
    pub action: Activator,
}

/// The whole `bindings.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionSet {
    pub version: u32,
    #[serde(default)]
    pub bindings: Vec<ButtonBinding>,
    #[serde(default)]
    pub chords: Vec<Chord>,
}

impl Default for ActionSet {
    fn default() -> Self {
        Self { version: VERSION, bindings: Vec::new(), chords: Vec::new() }
    }
}

#[derive(Deserialize)]
struct LegacyBinding {
    from: String,
    to: String,
}

impl ActionSet {
    /// Reads either format: version 2 (`{"version":2,...}`) or the original list of
    /// `{from, to}` pairs, which become plain-press bindings on the base layer.
    pub fn parse(text: &str) -> Result<Self> {
        let v: serde_json::Value = serde_json::from_str(text)?;
        let mut set = if v.is_array() {
            let list: Vec<LegacyBinding> = serde_json::from_value(v)?;
            let mut s = ActionSet::default();
            for b in list {
                s.bindings.push(ButtonBinding { from: b.from, layer: 0, activators: vec![Activator::press(vec![b.to])] });
            }
            s
        } else {
            let s: ActionSet = serde_json::from_value(v)?;
            if s.version > VERSION {
                bail!("bindings file is version {}, this Studio reads up to {VERSION}", s.version);
            }
            s
        };
        set.version = VERSION;
        set.normalize();
        Ok(set)
    }

    /// Sorts (by layer, then button) and keeps one binding per (button, layer).
    pub fn normalize(&mut self) {
        self.bindings.sort_by(|a, b| (a.layer, &a.from).cmp(&(b.layer, &b.from)));
        self.bindings.dedup_by(|a, b| a.layer == b.layer && a.from == b.from);
        self.bindings.retain(|b| !b.activators.is_empty());
        for c in &mut self.chords {
            c.buttons.sort();
        }
        self.chords.sort_by(|a, b| (a.layer, &a.buttons).cmp(&(b.layer, &b.buttons)));
        self.chords.dedup_by(|a, b| a.layer == b.layer && a.buttons == b.buttons);
    }

    pub fn binding(&self, from: &str, layer: u8) -> Option<&ButtonBinding> {
        self.bindings.iter().find(|b| b.from == from && b.layer == layer)
    }

    /// This set with a game's own button remaps laid on top (`features::games::GameOverrides`
    /// `bindings`): a game binding replaces this set's binding for the same button and layer;
    /// every other binding, and every chord, stays as it is. A game binding with no activators
    /// changes nothing (the button falls through to this set). Pure: nothing is saved.
    pub fn layered(&self, game: &[ButtonBinding]) -> ActionSet {
        let mut out = self.clone();
        for g in game.iter().filter(|g| !g.activators.is_empty()) {
            out.bindings.retain(|b| !(b.from == g.from && b.layer == g.layer));
            out.bindings.push(g.clone());
        }
        out.normalize();
        out
    }
}

// ---------------------------------------------------------------- validation

/// Button ids (the variant names, e.g. "L4") in `Button::ALL` order, which is bit order.
static BUTTON_IDS: LazyLock<Vec<String>> = LazyLock::new(|| Button::ALL.iter().map(|b| format!("{b:?}")).collect());

pub fn button_by_id(id: &str) -> Option<Button> {
    BUTTON_IDS.iter().position(|n| n == id).map(|i| Button::ALL[i])
}

/// The id of the button at `bit` of the controller's button field.
pub(super) fn button_id(bit: usize) -> &'static str {
    &BUTTON_IDS[bit]
}

/// What an output id means.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Output<'a> {
    Pad(Button),
    Pc(vpad::Target),
    Layer(u8),
    /// 0-based profile index.
    Profile(usize),
    /// A saved sound snippet, by id. Fires once per firing (never auto-repeats while held).
    Sound(&'a str),
    /// A trackpad jingle, by id. Fires like [`Output::Sound`].
    Jingle(&'a str),
    /// An OS shortcut (`Sys:`, `Url:`, `Run:`; see `features/shortcuts.rs`). Fires like
    /// [`Output::Sound`]: once per firing, never held or repeated.
    Shortcut(&'a str),
}

impl Output<'_> {
    pub(super) fn is_sound(&self) -> bool {
        matches!(self, Output::Sound(_) | Output::Jingle(_))
    }

    /// Fires once per firing (a sound or a shortcut): can't be held, latched or turbo'd.
    pub(super) fn is_oneshot(&self) -> bool {
        self.is_sound() || matches!(self, Output::Shortcut(_))
    }
}

/// True for a snippet id: 1-64 of `a-z A-Z 0-9 - _` (also safe as a file name).
pub fn valid_sound_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub fn classify(id: &str) -> Option<Output<'_>> {
    if let Some(n) = id.strip_prefix("Layer:") {
        return n.parse::<u8>().ok().filter(|n| (1..=MAX_LAYER).contains(n)).map(Output::Layer);
    }
    if let Some(n) = id.strip_prefix("Profile:") {
        return n.parse::<usize>().ok().filter(|n| (1..=PROFILE_SLOTS).contains(n)).map(|n| Output::Profile(n - 1));
    }
    if let Some(s) = id.strip_prefix("Sound:") {
        return valid_sound_id(s).then_some(Output::Sound(s));
    }
    if let Some(s) = id.strip_prefix("Jingle:") {
        return valid_sound_id(s).then_some(Output::Jingle(s));
    }
    if crate::features::shortcuts::is_shortcut(id) {
        return Some(Output::Shortcut(id));
    }
    if let Some(t) = vpad::Target::parse(id) {
        return Some(Output::Pc(t));
    }
    button_by_id(id).map(Output::Pad)
}

fn check_activator(a: &Activator) -> Result<()> {
    if a.outputs.is_empty() && a.steps.is_empty() {
        bail!("an action needs at least one output or macro step");
    }
    if a.outputs.len() > MAX_OUTPUTS {
        bail!("at most {MAX_OUTPUTS} outputs at once");
    }
    for o in &a.outputs {
        if classify(o).is_none() {
            bail!("unknown output {o}");
        }
    }
    if a.steps.len() > MAX_MACRO_STEPS {
        bail!("a macro can have at most {MAX_MACRO_STEPS} steps");
    }
    for s in &a.steps {
        match s {
            Step::Down(o) | Step::Up(o) | Step::Tap(o) => {
                if !matches!(classify(o), Some(Output::Pad(_) | Output::Pc(_))) {
                    bail!("macros can only press keys, mouse buttons and controller buttons ({o})");
                }
            }
            Step::Wait(ms) if *ms > 10_000 => bail!("a macro wait can be at most 10 s"),
            Step::Wait(_) => {}
        }
    }
    if let Some(ms) = a.ms
        && !(50..=5000).contains(&ms) {
            bail!("timing must be between 50 and 5000 ms");
        }
    if let Some(hz) = a.hz
        && !(1.0..=30.0).contains(&hz) {
            bail!("turbo rate must be between 1 and 30 per second");
        }
    if a.style == Style::Latch && a.outputs.iter().any(|o| matches!(classify(o), Some(Output::Layer(_) | Output::Profile(_))) || classify(o).is_some_and(|o| o.is_oneshot())) {
        bail!("an output held until the layer turns off can't be a layer or profile switch, a sound or a system shortcut");
    }
    if a.style == Style::Turbo && a.outputs.iter().any(|o| classify(o).is_some_and(|o| o.is_oneshot())) {
        bail!("a sound or a system shortcut can't be on turbo");
    }
    Ok(())
}

pub fn check_binding(b: &ButtonBinding) -> Result<()> {
    if button_by_id(&b.from).is_none() {
        bail!("unknown button {}", b.from);
    }
    if b.layer > MAX_LAYER {
        bail!("layer {} doesn't exist", b.layer);
    }
    for a in &b.activators {
        check_activator(a)?;
    }
    for w in [When::Release, When::Long, When::Double] {
        if b.activators.iter().filter(|a| a.on == w).count() > 1 {
            bail!("only one {w:?} action per button");
        }
    }
    Ok(())
}

pub fn check_chord(c: &Chord) -> Result<()> {
    if !(2..=3).contains(&c.buttons.len()) {
        bail!("a chord is 2 or 3 buttons");
    }
    for (i, id) in c.buttons.iter().enumerate() {
        match button_by_id(id) {
            Some(b) if !b.is_touch() => {}
            _ => bail!("{id} can't be part of a chord"),
        }
        if c.buttons[..i].contains(id) {
            bail!("a chord needs different buttons");
        }
    }
    if c.layer > MAX_LAYER {
        bail!("layer {} doesn't exist", c.layer);
    }
    if let Some(ms) = c.window_ms
        && !(20..=500).contains(&ms) {
            bail!("chord window must be between 20 and 500 ms");
        }
    check_activator(&c.action)
}

// ---------------------------------------------------------------- presets

/// One line of a preset, for the "this is what you get" table in the UI.
#[derive(Debug, Clone, Serialize)]
pub struct PresetRow {
    /// Button id.
    pub button: String,
    /// "press", "long" (held [`DEFAULT_LONG_MS`]) or "hold" (the layer button, held down).
    pub gesture: String,
    /// What it does, in words.
    pub does: String,
    /// The keys sent, e.g. "Win+Left" (empty for the layer button).
    pub keys: String,
}

/// A ready-made set of bindings: the hold button on the base layer, the rest on `layer`.
#[derive(Debug, Clone, Serialize)]
pub struct Preset {
    pub hold: String,
    pub layer: u8,
    pub bindings: Vec<ButtonBinding>,
    pub rows: Vec<PresetRow>,
}

/// Back buttons the "Window control" layer can be held on, and the paddle on the same side
/// that moves windows between monitors.
pub const WINDOW_HOLD_BUTTONS: [(&str, &str); 4] = [("L4", "L5"), ("R4", "R5"), ("L5", "L4"), ("R5", "R4")];

/// The "Window control" preset: hold a back button to turn on `layer`, where the D-pad snaps
/// windows, the bumpers switch virtual desktops, A/B are Alt+Tab (Alt stays down while the
/// layer is held) and so on. Only Windows' own shortcuts are used (all of them work when sent
/// with `SendInput`; Win+L would not, Windows blocks it, so it isn't used).
pub fn window_preset(hold: &str, layer: u8) -> Result<Preset> {
    let Some(&(hold, side)) = WINDOW_HOLD_BUTTONS.iter().find(|(h, _)| *h == hold) else {
        bail!("the window layer can be held on L4, R4, L5 or R5, not {hold}");
    };
    if !(1..=MAX_LAYER).contains(&layer) {
        bail!("layer {layer} doesn't exist");
    }
    let k = |keys: &[&str]| keys.iter().map(|x| format!("Key:{x}")).collect::<Vec<_>>();
    let press = |keys: &[&str]| Activator::press(k(keys));
    let long = |keys: &[&str]| Activator { on: When::Long, ms: Some(DEFAULT_LONG_MS), ..Activator::press(k(keys)) };
    let latch = |keys: &[&str]| Activator { style: Style::Latch, ..Activator::press(k(keys)) };
    let mut bindings = vec![ButtonBinding { from: hold.into(), layer: 0, activators: vec![Activator::press(vec![format!("Layer:{layer}")])] }];
    let mut rows = vec![PresetRow { button: hold.into(), gesture: "hold".into(), does: format!("Window controls on (layer {layer}) while held"), keys: String::new() }];
    let switch = format!("Switch windows: Alt stays down while {hold} is held, each A moves on; let go of {hold} to pick");
    // Button, what it does on `layer`, and the table's lines for it: (gesture, in words, keys).
    for (button, activators, lines) in [
        ("DpadLeft", vec![press(&["MetaLeft", "ArrowLeft"])], vec![("press", "Snap the window left", "Win+Left")]),
        ("DpadRight", vec![press(&["MetaLeft", "ArrowRight"])], vec![("press", "Snap the window right", "Win+Right")]),
        ("DpadUp", vec![press(&["MetaLeft", "ArrowUp"])], vec![("press", "Maximise the window", "Win+Up")]),
        ("DpadDown", vec![press(&["MetaLeft", "ArrowDown"])], vec![("press", "Restore, then minimise the window", "Win+Down")]),
        ("Lb", vec![press(&["MetaLeft", "ControlLeft", "ArrowLeft"])], vec![("press", "Previous virtual desktop", "Win+Ctrl+Left")]),
        ("Rb", vec![press(&["MetaLeft", "ControlLeft", "ArrowRight"])], vec![("press", "Next virtual desktop", "Win+Ctrl+Right")]),
        ("X", vec![press(&["MetaLeft", "ControlLeft", "KeyD"])], vec![("press", "New virtual desktop", "Win+Ctrl+D")]),
        ("Y", vec![press(&["MetaLeft", "Tab"])], vec![("press", "Task View (all windows and desktops)", "Win+Tab")]),
        ("A", vec![latch(&["AltLeft"]), press(&["Tab"])], vec![("press", switch.as_str(), "Alt+Tab")]),
        ("B", vec![latch(&["AltLeft"]), press(&["ShiftLeft", "Tab"])], vec![("press", "Switch windows, backwards", "Alt+Shift+Tab")]),
        ("Menu", vec![press(&["MetaLeft", "KeyZ"]), long(&["MetaLeft", "ControlLeft", "F4"])], vec![("press", "Snap layouts", "Win+Z"), ("long", "Close this virtual desktop (its windows move to the next one)", "Win+Ctrl+F4")]),
        ("View", vec![long(&["MetaLeft", "KeyD"])], vec![("long", "Show the desktop (again to bring the windows back)", "Win+D")]),
        (side, vec![press(&["MetaLeft", "ShiftLeft", "ArrowRight"]), long(&["MetaLeft", "ShiftLeft", "ArrowLeft"])], vec![("press", "Move the window to the next monitor (right)", "Win+Shift+Right"), ("long", "Move the window to the monitor on the left", "Win+Shift+Left")]),
    ] {
        bindings.push(ButtonBinding { from: button.into(), layer, activators });
        rows.extend(lines.into_iter().map(|(gesture, does, keys)| PresetRow { button: button.into(), gesture: gesture.into(), does: does.into(), keys: keys.into() }));
    }
    Ok(Preset { hold: hold.into(), layer, bindings, rows })
}

/// A binding that applying `preset` replaces: the hold button's base one and all on its layer.
fn replaced(preset: &Preset, b: &ButtonBinding) -> bool {
    b.layer == preset.layer || (b.layer == 0 && b.from == preset.hold)
}

impl ActionSet {
    /// What applying `preset` would replace: the hold button's base binding and every binding
    /// and chord on the preset's layer. (Base chords that use the hold button are kept: they
    /// only hold the button back for the chord window.)
    pub fn preset_conflicts(&self, preset: &Preset) -> (Vec<ButtonBinding>, Vec<Chord>) {
        let binds = self.bindings.iter().filter(|b| replaced(preset, b)).cloned().collect();
        let chords = self.chords.iter().filter(|c| c.layer == preset.layer).cloned().collect();
        (binds, chords)
    }

    /// Applies `preset`: removes what [`preset_conflicts`](Self::preset_conflicts) lists and
    /// adds the preset's bindings. Everything else is kept.
    pub fn apply_preset(&mut self, preset: &Preset) {
        self.bindings.retain(|b| !replaced(preset, b));
        self.chords.retain(|c| c.layer != preset.layer);
        self.bindings.extend(preset.bindings.iter().cloned());
        self.normalize();
    }
}
