//! The virtual controller games see: an scpad virtual Steam Controller (`scpad-client`), on
//! Windows (the scpad driver) and Linux (`/dev/uhid`). Studio decides what it reports (remaps,
//! tuning, trackpad joysticks: `features::pad`); scpad does no remapping.

pub use scpad_client::{Button, HostCommand, Pad, PadState, Power, Probe, Touch, probe};
use scpad_client::{GamepadType, Output, PadConfig};

/// Studio's pad slot. Studio drives one controller at a time (cable, Bluetooth or puck), so it
/// has one pad.
pub const SLOT: u8 = 0;

/// The serial a pad slot always uses, so SDL keeps the player slot and Windows keeps
/// per-device settings across reconnects, and when the controller moves between cable, Bluetooth
/// and puck (still the same pad). Locally administered (0x02), "SCS", slot. Not derived from the
/// real controller's serial so nothing about the device leaks to games.
pub fn serial(slot: u8) -> [u8; 6] {
    [0x02, b'S', b'C', b'S', 0, slot]
}

/// Button names in `Button::ALL` order. Engine targets are the controller's own button ids
/// (`format!("{:?}", triton_hid::buttons::Button)`), and the two enums share names and bit order
/// (`tests::scpad_buttons_match_the_controller`), so a target maps to a pad bit by name.
const NAMES: [&str; 30] = [
    "A", "B", "X", "Y", "Qam", "R3", "Menu", "R4", "R5", "Rb", "DpadDown", "DpadRight", "DpadLeft", "DpadUp", "View", "L3", "Steam",
    "L4", "L5", "Lb", "RightStickTouch", "RightPadTouch", "RightPadClick", "RightTriggerClick", "LeftStickTouch", "LeftPadTouch",
    "LeftPadClick", "LeftTriggerClick", "RightGrip", "LeftGrip",
];

/// The pad button for a controller button id ("A", "L4", "LeftPadClick", ...); None for
/// key / mouse / other ids.
pub fn button(id: &str) -> Option<Button> {
    NAMES.iter().position(|n| *n == id).map(|i| Button::ALL[i])
}

/// Bit of `b` in `PadState::buttons`.
pub const fn bit(b: Button) -> u32 {
    1 << b.bit()
}

/// Plugs in one virtual controller; it is unplugged (after a neutral report) when dropped.
/// `xinput`: an Xbox (XInput) controller instead of the Steam one, for games that read only
/// XInput (Windows; elsewhere games read the Steam pad, so the flag is ignored).
pub fn plug_in(slot: u8, xinput: bool) -> anyhow::Result<Pad> {
    // The rest (the USB id) stays at scpad's default, so new PadConfig fields don't break the build.
    let cfg = PadConfig {
        serial: serial(slot),
        index: slot,
        name: None,
        gamepad_type: GamepadType::Steam,
        output: if xinput && cfg!(windows) { Output::XInput } else { Output::SInput },
        ..PadConfig::default()
    };
    Pad::create(&cfg).map_err(|e| match probe() {
        // The driver is there but can't make an Xbox pad: it predates XInput mode.
        Probe::Available { .. } if cfg.output == Output::XInput && e.kind() == std::io::ErrorKind::Unsupported => {
            anyhow::anyhow!("Xbox mode needs a newer scpad driver: update the driver, or turn Xbox mode off for this game")
        }
        Probe::Available { .. } => anyhow::anyhow!("couldn't create the virtual controller: {e}"),
        p => anyhow::anyhow!("{}", p.explain()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scpad_buttons_match_the_controller() {
        use triton_hid::buttons::Button as Hw;
        assert_eq!(Button::ALL.len(), Hw::ALL.len());
        for (i, (p, h)) in Button::ALL.iter().zip(Hw::ALL.iter()).enumerate() {
            assert_eq!(format!("{p:?}"), format!("{h:?}"), "bit {i}");
            assert_eq!(p.bit() as usize, i);
            assert_eq!(h.bit() as usize, i, "{h:?}");
            assert_eq!(NAMES[i], format!("{p:?}"));
            assert_eq!(button(NAMES[i]), Some(*p));
        }
        assert_eq!(button("Key:Space"), None);
        assert_eq!(Button::Menu.bit(), 6);
        assert_eq!(Button::View.bit(), 14);
    }

    #[test]
    fn serial_is_stable_and_local() {
        assert_ne!(serial(0), serial(1));
        assert_eq!(serial(0)[0] & 0x02, 0x02);
    }

    /// Creates a real pad (needs the scpad driver / uhid access, and games see it for a
    /// moment): `cargo test -- --ignored creates_a_real_pad`.
    #[test]
    #[ignore]
    fn creates_a_real_pad() {
        let mut p = plug_in(5, false).expect("pad");
        let mut s = PadState::default();
        s.set(Button::A, true);
        p.send(&s).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(200));
        let t = std::time::Instant::now();
        drop(p);
        eprintln!("pad unplugged in {:?}", t.elapsed());
        assert!(t.elapsed() < std::time::Duration::from_secs(1), "unplugging must not hold up quitting");
    }
}
