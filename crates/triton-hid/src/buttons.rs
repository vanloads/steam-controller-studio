//! Button bitfield of the controller-state reports 0x42 / 0x45: u32 little-endian at byte
//! offset 2. VERIFIED 2026-11-21 on real hardware (puck, slot 0): every button decodes
//! correctly. Bit 6 is Menu (hamburger, right) and bit 14 is View (two screens, left), as in
//! SDL (bit 6 = Start, bit 14 = Back).

use serde::Serialize;

/// Declared in bit order: the discriminant is the bit index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum Button {
    A, B, X, Y,
    Qam, R3, Menu, R4, R5, Rb,
    DpadDown, DpadRight, DpadLeft, DpadUp,
    View, L3, Steam, L4, L5, Lb,
    RightStickTouch, RightPadTouch, RightPadClick, RightTriggerClick,
    LeftStickTouch, LeftPadTouch, LeftPadClick, LeftTriggerClick,
    RightGrip, LeftGrip,
}

impl Button {
    pub const ALL: [Button; 30] = [
        Button::A, Button::B, Button::X, Button::Y,
        Button::Qam, Button::R3, Button::Menu, Button::R4, Button::R5, Button::Rb,
        Button::DpadDown, Button::DpadRight, Button::DpadLeft, Button::DpadUp,
        Button::View, Button::L3, Button::Steam, Button::L4, Button::L5, Button::Lb,
        Button::RightStickTouch, Button::RightPadTouch, Button::RightPadClick, Button::RightTriggerClick,
        Button::LeftStickTouch, Button::LeftPadTouch, Button::LeftPadClick, Button::LeftTriggerClick,
        Button::RightGrip, Button::LeftGrip,
    ];

    /// Bit index in the u32 button field. Matches the order of `ALL`.
    pub fn bit(self) -> u32 {
        self as u32
    }

    /// Plain-English name for people, not protocol docs.
    pub fn label(self) -> &'static str {
        match self {
            Button::A => "A", Button::B => "B", Button::X => "X", Button::Y => "Y",
            Button::Qam => "··· (quick access)", Button::R3 => "R3 (right stick click)",
            Button::View => "View (left small button)", Button::R4 => "R4 (back, right upper)",
            Button::R5 => "R5 (back, right lower)", Button::Rb => "RB (right bumper)",
            Button::DpadDown => "D-pad down", Button::DpadRight => "D-pad right",
            Button::DpadLeft => "D-pad left", Button::DpadUp => "D-pad up",
            Button::Menu => "Menu (right small button)", Button::L3 => "L3 (left stick click)",
            Button::Steam => "Steam", Button::L4 => "L4 (back, left upper)",
            Button::L5 => "L5 (back, left lower)", Button::Lb => "LB (left bumper)",
            Button::RightStickTouch => "right stick touch", Button::RightPadTouch => "right pad touch",
            Button::RightPadClick => "right pad click", Button::RightTriggerClick => "RT full pull",
            Button::LeftStickTouch => "left stick touch", Button::LeftPadTouch => "left pad touch",
            Button::LeftPadClick => "left pad click", Button::LeftTriggerClick => "LT full pull",
            Button::RightGrip => "right grip", Button::LeftGrip => "left grip",
        }
    }

    /// True for capacitive/touch sensors rather than physical presses.
    pub fn is_touch(self) -> bool {
        matches!(
            self,
            Button::RightStickTouch | Button::RightPadTouch | Button::LeftStickTouch
                | Button::LeftPadTouch | Button::RightGrip | Button::LeftGrip
        )
    }
}

/// Decode the set of pressed buttons from a raw u32 field.
pub fn decode(field: u32) -> Vec<Button> {
    Button::ALL.iter().copied().filter(|b| field & (1 << b.bit()) != 0).collect()
}

/// Read the u32 button field from a 0x42 / 0x45 report (report ID at byte 0).
pub fn field_from_report(report: &[u8]) -> Option<u32> {
    report.get(2..6).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bits_match_documented_layout() {
        assert_eq!(Button::A.bit(), 0);
        assert_eq!(Button::Rb.bit(), 9);
        assert_eq!(Button::L3.bit(), 15);
        assert_eq!(Button::Steam.bit(), 16);
        assert_eq!(Button::L4.bit(), 17);
        assert_eq!(Button::LeftGrip.bit(), 29);
        assert!(Button::ALL.iter().enumerate().all(|(i, b)| b.bit() as usize == i));
    }

    #[test]
    fn decodes_report() {
        let mut r = [0u8; 46];
        r[0] = 0x45;
        r[2..6].copy_from_slice(&((1u32 << 15) | (1 << 2)).to_le_bytes());
        let f = field_from_report(&r).unwrap();
        assert_eq!(decode(f), vec![Button::X, Button::L3]);
    }
}
