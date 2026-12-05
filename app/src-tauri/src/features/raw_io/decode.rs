//! One-line readings of raw entries, for the live view and saved captures. Cheap and
//! forgiving: anything not understood gets a short generic line.

use super::capture::{Dir, Entry, Kind};
use scpad_proto::sinput::{self, HostCommand};
use std::fmt::Write;

/// "80 00 00 00 ff ff 00 ..."
pub fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 3);
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 {
            s.push(' ');
        }
        let _ = write!(s, "{b:02x}");
    }
    s
}

pub fn decode(e: &Entry) -> String {
    let b = &e.bytes[..];
    match (e.dir, e.kind) {
        (Dir::ControllerToStudio, Kind::Input) => controller_input(b),
        (Dir::ControllerToStudio, Kind::FeatureGet) => feature(b, "got"),
        (Dir::StudioToController, Kind::FeatureSet) => feature(b, "set"),
        (Dir::StudioToController, _) => controller_output(b),
        (Dir::StudioToGame, Kind::Xinput) => xinput_gamepad(b).unwrap_or_else(|| format!("XInput ({} bytes)", b.len())),
        (Dir::StudioToGame, _) => sinput_to_game(b),
        (Dir::GameToStudio, _) => from_game(b),
        (Dir::XinputReadback, _) => xinput_state(b),
        _ => String::new(),
    }
}

fn i16_at(b: &[u8], i: usize) -> i16 {
    b.get(i..i + 2).map_or(0, |v| i16::from_le_bytes([v[0], v[1]]))
}

fn u16_at(b: &[u8], i: usize) -> u16 {
    i16_at(b, i) as u16
}

// ---------- the real controller ----------

fn controller_input(b: &[u8]) -> String {
    use triton_hid::report;
    let Some(&id) = b.first() else { return "empty".into() };
    match id {
        report::STATE | report::STATE_COMBINED => match triton_hid::state::parse(b) {
            Some(s) => {
                let buttons: Vec<String> = triton_hid::buttons::decode(s.buttons).iter().map(|b| format!("{b:?}")).collect();
                format!(
                    "state [{}] ls {},{} rs {},{} lt {} rt {} lpad {},{} p{} rpad {},{} p{}",
                    buttons.join(" "),
                    s.left_x,
                    s.left_y,
                    s.right_x,
                    s.right_y,
                    s.trigger_left,
                    s.trigger_right,
                    s.left_pad_x,
                    s.left_pad_y,
                    s.left_pad_pressure,
                    s.right_pad_x,
                    s.right_pad_y,
                    s.right_pad_pressure
                )
            }
            None => "state (short)".into(),
        },
        report::BATTERY => match crate::features::diagnostics::parse_battery(b) {
            Some(x) => format!("battery {}% {} mV {}", x.level_percent, x.battery_mv, x.charge_state_label),
            None => "battery (short)".into(),
        },
        report::LINK_QUALITY => match crate::features::diagnostics::parse_link_quality(b) {
            Some(q) => format!("link {} packets in {} ms", q.packets, q.window_ms),
            None => "link (short)".into(),
        },
        report::LINK_STATUS => format!("wireless {}", crate::features::diagnostics::parse_wireless(b).unwrap_or("?")),
        report::AUDIO_FEEDBACK => {
            let s = b.get(2).copied().unwrap_or(0);
            let flags: Vec<&str> = [(0x01, "overrun"), (0x02, "underrun"), (0x04, "low"), (0x08, "high"), (0x20, "accepted")]
                .iter()
                .filter(|(m, _)| s & m != 0)
                .map(|(_, n)| *n)
                .collect();
            format!("haptic stream feedback {s:#04x} {}", flags.join(" "))
        }
        report::MOUSE => "lizard mouse".into(),
        report::KEYBOARD => "lizard keyboard".into(),
        id => format!("report {id:#04x}"),
    }
}

fn side(s: u8) -> &'static str {
    match s {
        0 => "left",
        1 => "right",
        2 => "both",
        _ => "?",
    }
}

fn controller_output(b: &[u8]) -> String {
    let Some(&id) = b.first() else { return "empty".into() };
    let at = |i: usize| b.get(i).copied().unwrap_or(0);
    match id {
        0x80 => {
            let (large, small) = (u16_at(b, 4), u16_at(b, 7));
            format!("rumble large {large} small {small} ({}/{} of 255)", large / 257, small / 257)
        }
        0x81 => format!("haptic pulse {}", side(at(1))),
        0x82 => {
            let wave = match at(2) {
                0 => "off",
                1 => "tick",
                2 => "click",
                3 => "tone",
                4 => "rumble",
                5 => "noise",
                _ => "other",
            };
            format!("haptic {wave} {} pad, {} dB", side(at(1)), at(3) as i8)
        }
        0x83 => format!("haptic tone {} pad, {} dB, {} Hz, {} ms", side(at(1)), at(2) as i8, u16_at(b, 3), u16_at(b, 5)),
        0x86 => match at(1) {
            1 => format!("haptic stream stop, {} grip", side(at(2))),
            2 => format!("haptic stream configure, {} grip, mode {}", side(at(2)), at(3)),
            op => format!("haptic stream op {op}"),
        },
        0x87 => format!("haptic stream samples, {} grip", if at(1) == 4 { "right" } else { "left" }),
        0x88 => "haptic stream samples, both grips".into(),
        id => format!("output {id:#04x}"),
    }
}

fn setting_name(id: u8) -> String {
    use triton_hid::commands::setting;
    match id {
        setting::LIZARD_MODE => "lizard".into(),
        setting::RGBW_LED_OVERRIDE => "led override".into(),
        setting::LED_BASELINE_BRIGHTNESS => "led baseline".into(),
        setting::LED_USER_BRIGHTNESS => "led brightness".into(),
        setting::IMU_MODE => "imu".into(),
        setting::HAPTIC_MASTER_GAIN_DB => "haptic gain".into(),
        id => format!("setting {id}"),
    }
}

/// Feature report `01 <op> <len> <body>`.
fn feature(b: &[u8], what: &str) -> String {
    use triton_hid::commands as c;
    if b.len() < 3 {
        return format!("feature {what} (short)");
    }
    let body = &b[3..3 + (b[2] as usize).min(b.len() - 3)];
    match b[1] {
        c::SET_SETTINGS => {
            let pairs: Vec<String> = body.as_chunks::<3>().0.iter().map(|p| format!("{}={}", setting_name(p[0]), u16_at(p, 1) as i16)).collect();
            format!("{what} settings {}", pairs.join(" "))
        }
        c::GET_SETTINGS if what == "set" => format!("ask setting {}", body.first().map_or("?".into(), |&id| setting_name(id))),
        c::GET_SETTINGS => match body {
            [id, lo, hi, ..] => format!("setting {} = {}", setting_name(*id), i16::from_le_bytes([*lo, *hi])),
            _ => "setting reply (short)".into(),
        },
        c::SET_LED_COLOR => format!("led colour {:?}", body),
        c::GET_LED_COLOR if what == "set" => "ask led colour".into(),
        c::GET_LED_COLOR => format!("led colour is {:?}", body),
        op => format!("feature {what} op {op:#04x}"),
    }
}

// ---------- the virtual pad ----------

fn sinput_to_game(b: &[u8]) -> String {
    use sinput::idx;
    match b.first() {
        Some(&sinput::REPORT_ID_INPUT) if b.len() >= sinput::INPUT_REPORT_SIZE => {
            let buttons = u32::from_le_bytes([b[idx::BUTTONS], b[idx::BUTTONS + 1], b[idx::BUTTONS + 2], b[idx::BUTTONS + 3]]);
            format!(
                "SInput buttons {buttons:#010x} ls {},{} rs {},{} lt {} rt {}",
                i16_at(b, idx::LEFT_X),
                i16_at(b, idx::LEFT_Y),
                i16_at(b, idx::RIGHT_X),
                i16_at(b, idx::RIGHT_Y),
                i16_at(b, idx::LEFT_TRIGGER),
                i16_at(b, idx::RIGHT_TRIGGER)
            )
        }
        Some(&sinput::REPORT_ID_INPUT_CMDDAT) if b.get(1) == Some(&sinput::CMD_FEATURES) => "SInput features reply".into(),
        Some(&id) => format!("SInput report {id:#04x}"),
        None => "empty".into(),
    }
}

fn from_game(b: &[u8]) -> String {
    match sinput::parse_output(b) {
        Some(HostCommand::Rumble { left, right }) => format!("game rumble large {left} small {right} (of 255)"),
        Some(HostCommand::FeaturesRequest) => "game asks for features".into(),
        Some(HostCommand::Precise { left, right }) => format!("game precise haptics left {left:?} right {right:?}"),
        Some(HostCommand::PlayerLed(n)) => format!("game player LED {n}"),
        Some(HostCommand::Rgb(c)) => format!("game RGB {c:?}"),
        None => format!("unknown output ({} bytes)", b.len()),
    }
}

/// XInput button names, low bit first.
const XBUTTONS: [(u16, &str); 15] = {
    use scpad_proto::xinput::xbtn as x;
    [
        (x::DPAD_UP, "Up"),
        (x::DPAD_DOWN, "Down"),
        (x::DPAD_LEFT, "Left"),
        (x::DPAD_RIGHT, "Right"),
        (x::START, "Start"),
        (x::BACK, "Back"),
        (x::LEFT_THUMB, "LS"),
        (x::RIGHT_THUMB, "RS"),
        (x::LEFT_SHOULDER, "LB"),
        (x::RIGHT_SHOULDER, "RB"),
        (x::GUIDE, "Guide"),
        (x::A, "A"),
        (x::B, "B"),
        (x::X, "X"),
        (x::Y, "Y"),
    ]
};

/// `XINPUT_GAMEPAD` (12 bytes).
fn xinput_gamepad(b: &[u8]) -> Option<String> {
    if b.len() < 12 {
        return None;
    }
    let buttons = u16_at(b, 0);
    let names: Vec<&str> = XBUTTONS.iter().filter(|(m, _)| buttons & m != 0).map(|(_, n)| *n).collect();
    Some(format!(
        "XInput [{}] lt {} rt {} ls {},{} rs {},{}",
        names.join(" "),
        b[2],
        b[3],
        i16_at(b, 4),
        i16_at(b, 6),
        i16_at(b, 8),
        i16_at(b, 10)
    ))
}

/// `XINPUT_STATE`: packet number, then `XINPUT_GAMEPAD`.
fn xinput_state(b: &[u8]) -> String {
    if b.is_empty() {
        return "not connected".into();
    }
    let packet = b.get(0..4).map_or(0, |p| u32::from_le_bytes([p[0], p[1], p[2], p[3]]));
    match b.get(4..).and_then(xinput_gamepad) {
        Some(g) => format!("packet {packet} {g}"),
        None => format!("packet {packet} (short)"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::borrow::Cow;

    fn e(dir: Dir, kind: Kind, bytes: Vec<u8>) -> Entry {
        Entry { seq: 0, t_us: 0, dir, kind, source: Cow::Borrowed("t"), bytes, err: None }
    }

    #[test]
    fn hex_is_spaced_lowercase() {
        assert_eq!(hex(&[0x80, 0, 0xff]), "80 00 ff");
        assert_eq!(hex(&[]), "");
    }

    #[test]
    fn rumble_both_ways() {
        let out = e(Dir::StudioToController, Kind::Output, triton_hid::state::rumble(200 * 257, 52 * 257).to_vec());
        assert_eq!(decode(&out), "rumble large 51400 small 13364 (200/52 of 255)");
        let mut cmd = vec![0u8; 48];
        cmd[..7].copy_from_slice(&[0x03, sinput::CMD_HAPTIC, 2, 0xC8, 0, 0x34, 0]);
        assert_eq!(decode(&e(Dir::GameToStudio, Kind::Sinput, cmd)), "game rumble large 200 small 52 (of 255)");
        assert_eq!(decode(&e(Dir::GameToStudio, Kind::Sinput, vec![0x03, sinput::CMD_FEATURES, 0])), "game asks for features");
    }

    #[test]
    fn trackpad_haptics() {
        let click = e(Dir::StudioToController, Kind::Output, triton_hid::haptics::click(1, -6));
        assert_eq!(decode(&click), "haptic tick right pad, -6 dB");
        let tone = e(Dir::StudioToController, Kind::Output, triton_hid::haptics::lfo_tone(0, -3, 440, 40, 0, 0));
        assert_eq!(decode(&tone), "haptic tone left pad, -3 dB, 440 Hz, 40 ms");
    }

    #[test]
    fn feature_reports() {
        use triton_hid::commands::{SET_SETTINGS, setting};
        let mut f = vec![1, SET_SETTINGS, 6, setting::LIZARD_MODE, 0, 0, setting::IMU_MODE, 0x18, 0];
        f.resize(64, 0);
        assert_eq!(decode(&e(Dir::StudioToController, Kind::FeatureSet, f)), "set settings lizard=0 imu=24");
    }

    #[test]
    fn xinput_pad_and_readback() {
        use scpad_proto::xinput::xbtn;
        let mut g = [0u8; 12];
        g[0..2].copy_from_slice(&(xbtn::A | xbtn::LEFT_SHOULDER).to_le_bytes());
        g[3] = 255;
        g[4..6].copy_from_slice(&(-32768i16).to_le_bytes());
        let want = "XInput [LB A] lt 0 rt 255 ls -32768,0 rs 0,0";
        assert_eq!(decode(&e(Dir::StudioToGame, Kind::Xinput, g.to_vec())), want);
        let mut st = 7u32.to_le_bytes().to_vec();
        st.extend_from_slice(&g);
        assert_eq!(decode(&e(Dir::XinputReadback, Kind::XinputState, st)), format!("packet 7 {want}"));
        assert_eq!(decode(&e(Dir::XinputReadback, Kind::XinputState, vec![])), "not connected");
    }

    #[test]
    fn sinput_report_to_game() {
        let s = scpad_client::PadState { left_stick: [1000, 0], ..Default::default() };
        let r = scpad_proto::sinput::pack_input(&s);
        assert!(decode(&e(Dir::StudioToGame, Kind::Sinput, r.to_vec())).starts_with("SInput buttons 0x00000000 ls 1000,"));
    }

    #[test]
    fn controller_state_and_battery() {
        let mut r = [0u8; 54];
        r[0] = triton_hid::report::STATE;
        r[2] = 0x01; // A
        let d = decode(&e(Dir::ControllerToStudio, Kind::Input, r.to_vec()));
        assert!(d.starts_with("state [A] ls 0,0"), "{d}");
        let batt = [0x43, 4, 100, 0x25, 0x10, 0xA4, 0x10, 0x74, 0x13, 0, 0, 0x85, 0, 0x96, 0x57];
        assert_eq!(decode(&e(Dir::ControllerToStudio, Kind::Input, batt.to_vec())), "battery 100% 4133 mV Fully charged");
    }
}
