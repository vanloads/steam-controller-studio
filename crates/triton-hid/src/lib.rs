//! Raw HID access to the 2026 Steam Controller ("Triton") and its wireless puck ("Proteus").
//!
//! Owns the protocol: device discovery ([`device`]), input parsing ([`buttons`], [`state`]),
//! feature commands ([`commands`]) and haptic output ([`haptics`]); [`tap`] shows every byte of it
//! for diagnostics. Protocol facts come from
//! SDL and community reverse-engineering (iczero/steam-controller-stuff, ded811/CounterPuck,
//! safijari/openpuck). Anything marked UNVERIFIED or UNTESTED has not been confirmed on real
//! hardware.

pub mod buttons;
pub mod commands;
pub mod device;
pub mod haptics;
pub mod state;
pub mod tap;

pub const VALVE_VID: u16 = 0x28DE;
/// Controller plugged in by USB-C cable.
pub const PID_CONTROLLER_WIRED: u16 = 0x1302;
/// Controller over Bluetooth.
pub const PID_CONTROLLER_BT: u16 = 0x1303;
/// Wireless puck (4 radio slots on interfaces 2..=5, dock on interface 6).
pub const PID_PUCK: u16 = 0x1304;

/// Vendor usage page used by the controller-state collection on each slot.
pub const VENDOR_USAGE_PAGE: u16 = 0xFF00;
/// Usage of the per-slot controller collection (0x02 is the puck's dock collection).
pub const SLOT_USAGE: u16 = 0x0001;
pub const DOCK_USAGE: u16 = 0x0002;

/// Input report IDs.
pub mod report {
    pub const MOUSE: u8 = 0x40;
    pub const KEYBOARD: u8 = 0x41;
    /// Controller state, firmware from July 2026 onward. Button field verified at bytes 2..6;
    /// axis offsets still UNVERIFIED.
    pub const STATE: u8 = 0x42;
    pub const BATTERY: u8 = 0x43;
    /// Haptic PCM stream flow-control feedback.
    pub const AUDIO_FEEDBACK: u8 = 0x44;
    /// Combined controller state (older firmware).
    pub const STATE_COMBINED: u8 = 0x45;
    pub const LINK_STATUS: u8 = 0x79;
    pub const LINK_QUALITY: u8 = 0x7B;
}
