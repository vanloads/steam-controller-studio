//! Feature-report commands (report ID 0x01): settings and LED colour.
//!
//! Format: `01 <opcode> <body length> <body...>`, 64 bytes. Replies are read back with a
//! GET_FEATURE on the same report ID; over the puck the first read often fails while the
//! request is still in flight, so reads are retried.
//!
//! Safety: only opcodes on [`ALLOWED`] can be sent through this module. Valve's feature space
//! also holds factory reset (0x86), bootloader (0x90), reboot (0x95), power off (0x9F),
//! calibration and radio-record writes; none of those are reachable from here.
//!
//! Verified on hardware 2026-11-21 (puck): GET_SETTINGS 0x89 (one id per request answered),
//! GET_LED_COLOR 0xE9 -> `[r, g, b, w]`, SET_LED_COLOR 0xC5 `[r, g, b, w]` (each channel
//! clamped to 0..=200), shown only while setting 37 is 1. The LED itself shows full colour
//! (orange 200/60/0 verified by eye); only the 0xE9 readback is coarse (1..=99 reads 0,
//! 100..=199 reads 100, 200 reads 200).

use anyhow::{Context, Result, bail};
use hidapi::HidDevice;
use std::time::Duration;

pub const SET_SETTINGS: u8 = 0x87;
pub const GET_SETTINGS: u8 = 0x89;
pub const SET_LED_COLOR: u8 = 0xC5;
pub const GET_LED_COLOR: u8 = 0xE9;

/// The only opcodes this module will send.
pub const ALLOWED: &[u8] = &[SET_SETTINGS, GET_SETTINGS, SET_LED_COLOR, GET_LED_COLOR];

/// Setting ids (SDL `controller_constants.h`; ranges from sc26re's registry).
pub mod setting {
    /// 0 turns the built-in mouse/keyboard emulation off. The controller turns it back on by
    /// itself unless this is resent every ~3 s.
    pub const LIZARD_MODE: u8 = 9;
    /// 0/1: the LED shows the colour from SET_LED_COLOR only while this is 1 (stock: 0).
    /// VERIFIED 2026-11-21: with 0 the colour is stored but not shown; with 1 it shows.
    pub const RGBW_LED_OVERRIDE: u8 = 37;
    pub const LED_BASELINE_BRIGHTNESS: u8 = 44;
    /// 0..=100, stock reads 100.
    pub const LED_USER_BRIGHTNESS: u8 = 45;
    pub const IMU_MODE: u8 = 48;
    /// Signed dB, -24..=6, stock reads -3.
    pub const HAPTIC_MASTER_GAIN_DB: u8 = 76;
}

/// Highest value the controller accepts per LED channel.
pub const LED_CHANNEL_MAX: u8 = 200;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Rgbw {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub w: u8,
}

fn send(dev: &HidDevice, op: u8, body: &[u8]) -> Result<()> {
    if !ALLOWED.contains(&op) {
        bail!("feature opcode {op:#04x} is not allowed");
    }
    if body.len() > 61 {
        bail!("feature body too long");
    }
    let mut f = [0u8; 64];
    f[0] = 0x01;
    f[1] = op;
    f[2] = body.len() as u8;
    f[3..3 + body.len()].copy_from_slice(body);
    crate::tap::send_feature(dev, &f).with_context(|| format!("sending feature {op:#04x}"))?;
    Ok(())
}

/// Sends a request and returns the reply body (after `01 <op> <len>`).
fn request(dev: &HidDevice, op: u8, body: &[u8]) -> Result<Vec<u8>> {
    send(dev, op, body)?;
    for _ in 0..8 {
        std::thread::sleep(Duration::from_millis(15));
        let mut buf = [0u8; 65];
        buf[0] = 0x01;
        if let Ok(n) = crate::tap::get_feature(dev, &mut buf)
            && n >= 3 && buf[1] == op {
                let len = (buf[2] as usize).min(n - 3);
                return Ok(buf[3..3 + len].to_vec());
            }
    }
    bail!("no reply to feature {op:#04x}")
}

/// Writes settings as `(id, value)` pairs (values are 16-bit; negative numbers two's complement).
pub fn set_settings(dev: &HidDevice, settings: &[(u8, u16)]) -> Result<()> {
    let body: Vec<u8> = settings.iter().flat_map(|&(id, v)| [id, v as u8, (v >> 8) as u8]).collect();
    send(dev, SET_SETTINGS, &body)
}

/// Reads one setting.
pub fn get_setting(dev: &HidDevice, id: u8) -> Result<u16> {
    let r = request(dev, GET_SETTINGS, &[id])?;
    match r.as_slice() {
        [rid, lo, hi, ..] if *rid == id => Ok(u16::from_le_bytes([*lo, *hi])),
        _ => bail!("unexpected settings reply {r:02x?}"),
    }
}

/// Shows `c` on the LED: turns the colour override on, then sets the colour.
pub fn show_led_color(dev: &HidDevice, c: Rgbw) -> Result<()> {
    set_settings(dev, &[(setting::RGBW_LED_OVERRIDE, 1)])?;
    set_led(dev, c)
}

/// Hands the LED back to the firmware's own colour.
pub fn release_led_color(dev: &HidDevice) -> Result<()> {
    set_settings(dev, &[(setting::RGBW_LED_OVERRIDE, 0)])
}

/// Stores the override colour (only visible while [`setting::RGBW_LED_OVERRIDE`] is 1).
pub fn set_led(dev: &HidDevice, c: Rgbw) -> Result<()> {
    let m = LED_CHANNEL_MAX;
    send(dev, SET_LED_COLOR, &[c.r.min(m), c.g.min(m), c.b.min(m), c.w.min(m)])
}

pub fn get_led(dev: &HidDevice) -> Result<Rgbw> {
    let r = request(dev, GET_LED_COLOR, &[])?;
    match r.as_slice() {
        [r, g, b, w, ..] => Ok(Rgbw { r: *r, g: *g, b: *b, w: *w }),
        _ => bail!("unexpected LED reply {r:02x?}"),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn dangerous_opcodes_are_not_allowed() {
        for op in [0x86u8, 0x88, 0x8E, 0x90, 0x95, 0x9F, 0xA1, 0xA2, 0xA9, 0xAF, 0xB0, 0xDC, 0xEE, 0xEF, 0xF0, 0xFE] {
            assert!(!super::ALLOWED.contains(&op), "{op:#04x} must stay blocked");
        }
    }
}
