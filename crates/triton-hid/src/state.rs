//! The controller-state report (0x42 / 0x45) and the rumble output report (0x80). Layout
//! from SDL's `SDL_hidapi_steam_triton.c` (`TritonMTUNoQuat_t`, packed); offsets below include
//! the report-ID byte at 0.

use crate::buttons;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct State {
    pub buttons: u32,
    /// 0..=32767 (SDL scales `v * 2 - 32768`).
    pub trigger_left: i16,
    pub trigger_right: i16,
    /// Signed, +X right, +Y up (SDL negates Y for its down-positive convention).
    pub left_x: i16,
    pub left_y: i16,
    pub right_x: i16,
    pub right_y: i16,
    pub left_pad_x: i16,
    pub left_pad_y: i16,
    pub left_pad_pressure: u16,
    pub right_pad_x: i16,
    pub right_pad_y: i16,
    pub right_pad_pressure: u16,
    pub accel: [i16; 3],
    pub gyro: [i16; 3],
}

fn i16_at(r: &[u8], o: usize) -> i16 {
    i16::from_le_bytes([r[o], r[o + 1]])
}

/// Parses a 0x42 / 0x45 report (needs at least 46 bytes).
pub fn parse(r: &[u8]) -> Option<State> {
    if r.len() < 46 || !matches!(r[0], crate::report::STATE | crate::report::STATE_COMBINED) {
        return None;
    }
    Some(State {
        buttons: buttons::field_from_report(r)?,
        trigger_left: i16_at(r, 6),
        trigger_right: i16_at(r, 8),
        left_x: i16_at(r, 10),
        left_y: i16_at(r, 12),
        right_x: i16_at(r, 14),
        right_y: i16_at(r, 16),
        left_pad_x: i16_at(r, 18),
        left_pad_y: i16_at(r, 20),
        left_pad_pressure: i16_at(r, 22) as u16,
        right_pad_x: i16_at(r, 24),
        right_pad_y: i16_at(r, 26),
        right_pad_pressure: i16_at(r, 28) as u16,
        accel: [i16_at(r, 34), i16_at(r, 36), i16_at(r, 38)],
        gyro: [i16_at(r, 40), i16_at(r, 42), i16_at(r, 44)],
    })
}

/// Output report 0x80: rumble with two motor speeds (SDL `MsgHapticRumble`). The controller
/// stops on its own after ~50 ms, so resend every ~40 ms while non-zero.
pub fn rumble(low_freq: u16, high_freq: u16) -> [u8; 10] {
    let l = low_freq.to_le_bytes();
    let h = high_freq.to_le_bytes();
    [0x80, 0, 0, 0, l[0], l[1], 0, h[0], h[1], 0]
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_offsets() {
        let mut r = [0u8; 54];
        r[0] = 0x42;
        r[2] = 0x01; // A
        r[6..8].copy_from_slice(&1000i16.to_le_bytes());
        r[10..12].copy_from_slice(&(-5i16).to_le_bytes());
        r[16..18].copy_from_slice(&32767i16.to_le_bytes());
        let s = super::parse(&r).unwrap();
        assert_eq!(s.buttons, 1);
        assert_eq!(s.trigger_left, 1000);
        assert_eq!(s.left_x, -5);
        assert_eq!(s.right_y, 32767);
        assert!(super::parse(&r[..40]).is_none());
    }

    #[test]
    fn rumble_is_byte_exact() {
        assert_eq!(super::rumble(0x1234, 0xABCD), [0x80, 0, 0, 0, 0x34, 0x12, 0, 0xCD, 0xAB, 0]);
    }
}
