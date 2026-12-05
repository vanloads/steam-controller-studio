//! What games read through XInput (Windows): while capture is on and the virtual pad is the
//! Xbox one, polls `XInputGetState` for the four slots about every 4 ms and records the raw
//! `XINPUT_STATE` whenever its packet number changes, or the slot comes or goes.
//!
//! This is the real end of the XInput path: the same call, through the same DLL, that games
//! make. There is no equivalent for the Steam (SInput / HID) pad: each game opens the HID device
//! itself and Windows gives it its own copy of the report, so the closest Studio can show is
//! what it handed to the driver (`studio_to_game`).

use std::time::{Duration, Instant};

/// Poll period (~250 Hz).
const PERIOD: Duration = Duration::from_millis(4);

/// Runs until `keep_going` says stop. `xbox` says whether the pad is in Xbox mode now.
#[cfg(windows)]
pub fn run(keep_going: impl Fn() -> bool, xbox: impl Fn() -> bool) {
    use windows::Win32::UI::Input::XboxController::{XINPUT_STATE, XInputGetState};
    // Last packet number per slot; None while the slot isn't connected.
    let mut last: [Option<u32>; 4] = [None; 4];
    while keep_going() {
        if !xbox() {
            last = [None; 4];
            std::thread::sleep(Duration::from_millis(100));
            continue;
        }
        for slot in 0..4u32 {
            let mut st = XINPUT_STATE::default();
            // SAFETY: a valid out pointer to a live XINPUT_STATE.
            let r = unsafe { XInputGetState(slot, &mut st) };
            let now = Instant::now();
            let i = slot as usize;
            if r == 0 {
                if last[i] != Some(st.dwPacketNumber) {
                    last[i] = Some(st.dwPacketNumber);
                    super::capture::xinput_state(now, slot as u8, &state_bytes(&st));
                }
            } else if last[i].take().is_some() {
                super::capture::xinput_state(now, slot as u8, &[]);
            }
        }
        std::thread::sleep(PERIOD);
    }
}

#[cfg(not(windows))]
pub fn run(_keep_going: impl Fn() -> bool, _xbox: impl Fn() -> bool) {}

/// `XINPUT_STATE` as it lies in memory: packet number, buttons, triggers, sticks (16 bytes,
/// little-endian).
#[cfg(windows)]
fn state_bytes(st: &windows::Win32::UI::Input::XboxController::XINPUT_STATE) -> Vec<u8> {
    let g = &st.Gamepad;
    let mut b = Vec::with_capacity(16);
    b.extend_from_slice(&st.dwPacketNumber.to_le_bytes());
    b.extend_from_slice(&g.wButtons.0.to_le_bytes());
    b.push(g.bLeftTrigger);
    b.push(g.bRightTrigger);
    for v in [g.sThumbLX, g.sThumbLY, g.sThumbRX, g.sThumbRY] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn state_bytes_match_the_c_layout() {
        use windows::Win32::UI::Input::XboxController::{XINPUT_GAMEPAD, XINPUT_GAMEPAD_BUTTON_FLAGS, XINPUT_STATE};
        let st = XINPUT_STATE {
            dwPacketNumber: 0x0102_0304,
            Gamepad: XINPUT_GAMEPAD { wButtons: XINPUT_GAMEPAD_BUTTON_FLAGS(0x1001), bLeftTrigger: 5, bRightTrigger: 6, sThumbLX: -1, sThumbLY: 2, sThumbRX: 3, sThumbRY: -4 },
        };
        let b = super::state_bytes(&st);
        assert_eq!(b.len(), std::mem::size_of::<XINPUT_STATE>());
        assert_eq!(b, [4, 3, 2, 1, 0x01, 0x10, 5, 6, 0xff, 0xff, 2, 0, 3, 0, 0xfc, 0xff]);
    }
}
