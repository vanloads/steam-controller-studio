//! Haptics settings (per profile) and the per-report trackpad events they react to.

use super::*;

/// Steam's "Haptic Intensity" choices (VDF `haptic_intensity` 0..=3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Intensity {
    Off,
    Low,
    #[default]
    Medium,
    High,
}

impl Intensity {
    /// Base gain in dB that the per-event offsets are added to; None = silent. ASSUMED levels
    /// (Steam's real gains are unknown): Medium = 0 dB is the click the user tuned by feel.
    pub fn base_db(self) -> Option<i8> {
        match self {
            Intensity::Off => None,
            Intensity::Low => Some(-6),
            Intensity::Medium => Some(0),
            Intensity::High => Some(4),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ZoneMode {
    #[default]
    Off,
    /// `grid_n` x `grid_n` squares.
    Grid,
    /// `ring_n` pie slices around the centre.
    Ring,
}

crate::store::with_defaults! {
/// Extra "feel the zones" ticks on a pad, whatever its trackpad mode.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ZoneSettings {
    pub mode: ZoneMode = ZoneMode::Off,
    /// Squares per side, 2..=6.
    pub grid_n: u8 = 3,
    /// Slices, 3..=16.
    pub ring_n: u8 = 8,
    /// Tick gain, dB relative to the intensity (-24..=6).
    pub strength_db: i8 = -9,
}
}

crate::store::with_defaults! {
/// One trackpad's haptics. Gains are dB relative to the pad's intensity.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PadHaptics {
    /// None = use the global intensity (Steam's per-trackpad "Haptic Intensity").
    pub intensity: Option<Intensity> = None,
    /// Click when the pad is pressed (on the Studio's click point, see trackpad pressure).
    pub press: bool = true,
    pub press_db: i8 = 0,
    /// Click when the press is let go.
    pub release: bool = true,
    pub release_db: i8 = -6,
    /// Mouse mode: a tick every `tick_spacing` units of pointer travel.
    pub mouse_ticks: bool = true,
    /// Raw pad units between two ticks (a pad is ~65,500 units across), 1000..=16000.
    pub tick_spacing: u16 = 4000,
    /// Keep ticking while a trackball flick glides.
    pub glide_ticks: bool = true,
    /// Scroll mode: a tick per wheel notch.
    pub scroll_ticks: bool = true,
    /// Arrow-key / key-grid modes: a tick when the thumb enters a new key zone.
    pub zone_ticks: bool = true,
    /// Gain of mouse / scroll / zone ticks.
    pub tick_db: i8 = -6,
    pub zones: ZoneSettings = ZoneSettings::default(),
}
}

crate::store::with_defaults! {
/// Clicks on ordinary buttons (Steam's per-binding activator haptics; off by default there too).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ButtonClicks {
    pub enabled: bool = false,
    /// Ids from [`BUTTONS`].
    pub ids: Vec<String> = ["L4", "L5", "R4", "R5", "LB", "RB"].map(String::from).to_vec(),
    pub db: i8 = 0,
    pub on_release: bool = false,
}
}

crate::store::with_defaults! {
/// Saved per profile. `Default` is the "Stock (match Steam)" preset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HapticsSettings {
    /// Everything this feature plays, on or off.
    pub enabled: bool = true,
    pub intensity: Intensity = Intensity::Medium,
    /// 0x82 waveform for press / release clicks and for ticks.
    pub click_wave: Waveform = Waveform::Tick,
    pub tick_wave: Waveform = Waveform::Tick,
    /// Shortest time between two ticks on one pad (clicks are never held back), 10..=200.
    pub min_tick_gap_ms: u16 = 30,
    pub left: PadHaptics = PadHaptics::default(),
    pub right: PadHaptics = PadHaptics::default(),
    pub buttons: ButtonClicks = ButtonClicks::default(),
}
}

pub(super) fn db(v: i8) -> i8 {
    v.clamp(-24, 6)
}

impl PadHaptics {
    fn sanitized(mut self) -> Self {
        self.press_db = db(self.press_db);
        self.release_db = db(self.release_db);
        self.tick_db = db(self.tick_db);
        self.tick_spacing = self.tick_spacing.clamp(1000, 16000);
        self.zones.grid_n = self.zones.grid_n.clamp(2, 6);
        self.zones.ring_n = self.zones.ring_n.clamp(3, 16);
        self.zones.strength_db = db(self.zones.strength_db);
        self
    }
}

impl HapticsSettings {
    pub fn sanitized(mut self) -> Self {
        self.min_tick_gap_ms = self.min_tick_gap_ms.clamp(10, 200);
        self.left = self.left.sanitized();
        self.right = self.right.sanitized();
        self.buttons.db = db(self.buttons.db);
        self.buttons.ids.retain(|n| BUTTONS.iter().any(|(id, ..)| id == n));
        self.buttons.ids.dedup();
        self
    }

    /// Pad `i`'s settings (0 = left, anything else = right).
    pub(super) fn pad(&self, i: usize) -> &PadHaptics {
        if i == 0 { &self.left } else { &self.right }
    }

    /// Base gain for pad `i` (0 = left), None = silent.
    pub(super) fn pad_base(&self, i: usize) -> Option<i8> {
        if !self.enabled {
            return None;
        }
        self.pad(i).intensity.unwrap_or(self.intensity).base_db()
    }

    pub(super) fn summary(&self) -> Vec<String> {
        let line = if !self.enabled || (self.pad_base(0).is_none() && self.pad_base(1).is_none()) {
            "Haptics off".to_string()
        } else if *self == Self::default() {
            "Haptics: stock".to_string()
        } else {
            "Haptics: custom".to_string()
        };
        vec![line]
    }
}

/// Buttons that can click: (id, label, button, haptic side).
pub const BUTTONS: [(&str, &str, Button, u8); 21] = [
    ("L4", "L4 (back, left upper)", Button::L4, 0),
    ("L5", "L5 (back, left lower)", Button::L5, 0),
    ("R4", "R4 (back, right upper)", Button::R4, 1),
    ("R5", "R5 (back, right lower)", Button::R5, 1),
    ("LB", "Left bumper", Button::Lb, 0),
    ("RB", "Right bumper", Button::Rb, 1),
    // The trigger's own full-pull switch (the triggers have no motor: felt on that side's pad).
    ("LT", "Left trigger (full pull)", Button::LeftTriggerClick, 0),
    ("RT", "Right trigger (full pull)", Button::RightTriggerClick, 1),
    ("A", "A", Button::A, 1),
    ("B", "B", Button::B, 1),
    ("X", "X", Button::X, 1),
    ("Y", "Y", Button::Y, 1),
    ("DU", "D-pad up", Button::DpadUp, 0),
    ("DD", "D-pad down", Button::DpadDown, 0),
    ("DL", "D-pad left", Button::DpadLeft, 0),
    ("DR", "D-pad right", Button::DpadRight, 0),
    ("L3", "Left stick click", Button::L3, 0),
    ("R3", "Right stick click", Button::R3, 1),
    ("VIEW", "View (left small button)", Button::View, 0),
    ("MENU", "Menu (right small button)", Button::Menu, 1),
    ("STEAM", "Steam button", Button::Steam, 0),
];

// ---------- Events from the trackpad feature ----------

/// What one trackpad did on one report. Filled by `trackpad::on_frame`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PadEvents {
    pub touch: bool,
    /// Raw position (only meaningful while `touch`).
    pub x: i16,
    pub y: i16,
    /// The effective click (after the trackpad's pressure gate) went down / up.
    pub pressed: bool,
    pub released: bool,
    /// Pointer travel this report in raw pad units (mouse mode; glide converted back to units).
    pub travel: f32,
    /// The travel came from a trackball glide, not the finger.
    pub gliding: bool,
    /// Wheel notches sent this report (scroll mode).
    pub notches: i32,
    /// Arrow-key / key-grid output switched to a new, non-empty zone.
    pub zone_entered: bool,
}
