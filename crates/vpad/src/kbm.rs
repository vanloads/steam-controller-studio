//! Keyboard and mouse output: `SendInput` on Windows, a uinput device on Linux.
//!
//! Keys are named by browser `KeyboardEvent.code` and stored as set-1 scan codes (what Windows
//! wants); Linux translates those to evdev key codes (`linux_keycode`).

/// A keyboard key: either a set-1 scan code (most keys) or a virtual key (media keys,
/// which have no stable scan code).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    Scan { code: u16, extended: bool },
    Vk(u16),
}

const fn s(code: u16) -> Option<Key> {
    Some(Key::Scan { code, extended: false })
}
const fn e(code: u16) -> Option<Key> {
    Some(Key::Scan { code, extended: true })
}

impl Key {
    /// Maps a browser `KeyboardEvent.code` ("KeyW", "Space", "ShiftLeft", "F13", ...).
    pub fn from_code(code: &str) -> Option<Key> {
        if let Some(l) = code.strip_prefix("Key").filter(|l| l.len() == 1) {
            const ROW: &[(&str, u16)] = &[
                ("Q", 0x10), ("W", 0x11), ("E", 0x12), ("R", 0x13), ("T", 0x14), ("Y", 0x15), ("U", 0x16),
                ("I", 0x17), ("O", 0x18), ("P", 0x19), ("A", 0x1E), ("S", 0x1F), ("D", 0x20), ("F", 0x21),
                ("G", 0x22), ("H", 0x23), ("J", 0x24), ("K", 0x25), ("L", 0x26), ("Z", 0x2C), ("X", 0x2D),
                ("C", 0x2E), ("V", 0x2F), ("B", 0x30), ("N", 0x31), ("M", 0x32),
            ];
            return ROW.iter().find(|(n, _)| *n == l).and_then(|&(_, c)| s(c));
        }
        if let Some(d) = code.strip_prefix("Digit").and_then(|d| d.parse::<u16>().ok()).filter(|d| *d <= 9) {
            return s(if d == 0 { 0x0B } else { 0x01 + d });
        }
        if let Some(n) = code.strip_prefix("Numpad").and_then(|d| d.parse::<u16>().ok()).filter(|d| *d <= 9) {
            const PAD: [u16; 10] = [0x52, 0x4F, 0x50, 0x51, 0x4B, 0x4C, 0x4D, 0x47, 0x48, 0x49];
            return s(PAD[n as usize]);
        }
        if let Some(f) = code.strip_prefix('F').and_then(|d| d.parse::<u16>().ok()) {
            return match f {
                1..=10 => s(0x3A + f),
                11 => s(0x57),
                12 => s(0x58),
                13..=23 => s(0x64 + (f - 13)),
                24 => s(0x76),
                _ => None,
            };
        }
        match code {
            "Escape" => s(0x01),
            "Minus" => s(0x0C),
            "Equal" => s(0x0D),
            "Backspace" => s(0x0E),
            "Tab" => s(0x0F),
            "BracketLeft" => s(0x1A),
            "BracketRight" => s(0x1B),
            "Enter" => s(0x1C),
            "ControlLeft" => s(0x1D),
            "Semicolon" => s(0x27),
            "Quote" => s(0x28),
            "Backquote" => s(0x29),
            "ShiftLeft" => s(0x2A),
            "Backslash" => s(0x2B),
            "Comma" => s(0x33),
            "Period" => s(0x34),
            "Slash" => s(0x35),
            "ShiftRight" => s(0x36),
            "NumpadMultiply" => s(0x37),
            "AltLeft" => s(0x38),
            "Space" => s(0x39),
            "CapsLock" => s(0x3A),
            "NumLock" => e(0x45),
            "ScrollLock" => s(0x46),
            "NumpadSubtract" => s(0x4A),
            "NumpadAdd" => s(0x4E),
            "NumpadDecimal" => s(0x53),
            "IntlBackslash" => s(0x56),
            "NumpadEnter" => e(0x1C),
            "ControlRight" => e(0x1D),
            "NumpadDivide" => e(0x35),
            "PrintScreen" => e(0x37),
            "AltRight" => e(0x38),
            "Home" => e(0x47),
            "ArrowUp" => e(0x48),
            "PageUp" => e(0x49),
            "ArrowLeft" => e(0x4B),
            "ArrowRight" => e(0x4D),
            "End" => e(0x4F),
            "ArrowDown" => e(0x50),
            "PageDown" => e(0x51),
            "Insert" => e(0x52),
            "Delete" => e(0x53),
            "MetaLeft" => e(0x5B),
            "MetaRight" => e(0x5C),
            "ContextMenu" => e(0x5D),
            "AudioVolumeMute" => Some(Key::Vk(0xAD)),
            "AudioVolumeDown" => Some(Key::Vk(0xAE)),
            "AudioVolumeUp" => Some(Key::Vk(0xAF)),
            "MediaTrackNext" => Some(Key::Vk(0xB0)),
            "MediaTrackPrevious" => Some(Key::Vk(0xB1)),
            "MediaStop" => Some(Key::Vk(0xB2)),
            "MediaPlayPause" => Some(Key::Vk(0xB3)),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    Back,
    Forward,
    /// One wheel notch per press.
    WheelUp,
    WheelDown,
}

impl MouseButton {
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "Left" => Self::Left,
            "Right" => Self::Right,
            "Middle" => Self::Middle,
            "Back" => Self::Back,
            "Forward" => Self::Forward,
            "WheelUp" => Self::WheelUp,
            "WheelDown" => Self::WheelDown,
            _ => return None,
        })
    }
}

#[cfg(windows)]
mod sys {
    use super::{Key, MouseButton};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP,
        KEYEVENTF_SCANCODE, MOUSE_EVENT_FLAGS, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN,
        MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL,
        MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT, SendInput, VIRTUAL_KEY,
    };

    fn send(inputs: &[INPUT]) {
        unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
    }

    pub fn key(k: Key, down: bool) {
        let up = if down { KEYBD_EVENT_FLAGS(0) } else { KEYEVENTF_KEYUP };
        let ki = match k {
            Key::Scan { code, extended } => KEYBDINPUT {
                wScan: code,
                dwFlags: KEYEVENTF_SCANCODE | up | if extended { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) },
                ..Default::default()
            },
            Key::Vk(vk) => KEYBDINPUT { wVk: VIRTUAL_KEY(vk), dwFlags: up, ..Default::default() },
        };
        send(&[INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } }]);
    }

    fn mouse_input(flags: MOUSE_EVENT_FLAGS, data: i32, dx: i32, dy: i32) -> INPUT {
        INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 { mi: MOUSEINPUT { dx, dy, mouseData: data as u32, dwFlags: flags, ..Default::default() } },
        }
    }

    pub fn mouse(b: MouseButton, down: bool) {
        use MouseButton::*;
        const XBUTTON1: i32 = 1;
        const XBUTTON2: i32 = 2;
        const NOTCH: i32 = 120;
        let (flags, data) = match (b, down) {
            (Left, true) => (MOUSEEVENTF_LEFTDOWN, 0),
            (Left, false) => (MOUSEEVENTF_LEFTUP, 0),
            (Right, true) => (MOUSEEVENTF_RIGHTDOWN, 0),
            (Right, false) => (MOUSEEVENTF_RIGHTUP, 0),
            (Middle, true) => (MOUSEEVENTF_MIDDLEDOWN, 0),
            (Middle, false) => (MOUSEEVENTF_MIDDLEUP, 0),
            (Back, true) => (MOUSEEVENTF_XDOWN, XBUTTON1),
            (Back, false) => (MOUSEEVENTF_XUP, XBUTTON1),
            (Forward, true) => (MOUSEEVENTF_XDOWN, XBUTTON2),
            (Forward, false) => (MOUSEEVENTF_XUP, XBUTTON2),
            (WheelUp, true) => (MOUSEEVENTF_WHEEL, NOTCH),
            (WheelDown, true) => (MOUSEEVENTF_WHEEL, -NOTCH),
            (WheelUp | WheelDown, false) => return,
        };
        send(&[mouse_input(flags, data, 0, 0)]);
    }

    /// Relative mouse movement in mickeys.
    pub fn mouse_move(dx: i32, dy: i32) {
        if dx != 0 || dy != 0 {
            send(&[mouse_input(MOUSEEVENTF_MOVE, 0, dx, dy)]);
        }
    }

    pub fn init() -> anyhow::Result<()> {
        Ok(())
    }

    /// SendInput needs nothing installed.
    pub fn available() -> bool {
        true
    }
}

pub use sys::{available, init, key, mouse, mouse_move};

/// Presses `keys` in order, holds them for `hold`, then lets go in reverse order (a shortcut
/// like Win+Left). Blocks for `hold`; call it off the reader thread.
pub fn chord(keys: &[Key], hold: std::time::Duration) {
    for &k in keys {
        key(k, true);
    }
    std::thread::sleep(hold);
    for &k in keys.iter().rev() {
        key(k, false);
    }
}

/// Evdev key code (`linux/input-event-codes.h`) for a key, as the kernel's AT keyboard driver
/// translates set-1 scan codes, plus the media keys. Pure, so it is tested on every OS.
pub fn linux_keycode(k: Key) -> Option<u16> {
    Some(match k {
        // Plain set-1 codes 1..=0x58 are the evdev codes (KEY_ESC = 1 ... KEY_F12 = 88).
        Key::Scan { code: c @ 0x01..=0x58, extended: false } => c,
        Key::Scan { code: c @ 0x64..=0x6E, extended: false } => 183 + (c - 0x64), // KEY_F13..KEY_F23
        Key::Scan { code: 0x76, extended: false } => 194,                         // KEY_F24
        Key::Scan { code, extended: true } => match code {
            0x1C => 96,  // KEY_KPENTER
            0x1D => 97,  // KEY_RIGHTCTRL
            0x35 => 98,  // KEY_KPSLASH
            0x37 => 99,  // KEY_SYSRQ (PrintScreen)
            0x38 => 100, // KEY_RIGHTALT
            0x45 => 69,  // KEY_NUMLOCK
            0x47 => 102, // KEY_HOME
            0x48 => 103, // KEY_UP
            0x49 => 104, // KEY_PAGEUP
            0x4B => 105, // KEY_LEFT
            0x4D => 106, // KEY_RIGHT
            0x4F => 107, // KEY_END
            0x50 => 108, // KEY_DOWN
            0x51 => 109, // KEY_PAGEDOWN
            0x52 => 110, // KEY_INSERT
            0x53 => 111, // KEY_DELETE
            0x5B => 125, // KEY_LEFTMETA
            0x5C => 126, // KEY_RIGHTMETA
            0x5D => 127, // KEY_COMPOSE (ContextMenu)
            _ => return None,
        },
        Key::Vk(vk) => match vk {
            0xAD => 113, // KEY_MUTE
            0xAE => 114, // KEY_VOLUMEDOWN
            0xAF => 115, // KEY_VOLUMEUP
            0xB0 => 163, // KEY_NEXTSONG
            0xB1 => 165, // KEY_PREVIOUSSONG
            0xB2 => 166, // KEY_STOPCD
            0xB3 => 164, // KEY_PLAYPAUSE
            _ => return None,
        },
        _ => return None,
    })
}

/// Most evdev events one key / mouse call sends on Linux, before its SYN_REPORT (a wheel notch
/// and a diagonal move send 2).
pub const MAX_EVENTS: usize = 2;

/// Up to [`MAX_EVENTS`] evdev events in a fixed buffer, so sending allocates nothing.
#[derive(Debug, Clone, Copy, Default)]
pub struct Events {
    buf: [crate::abi::InputEvent; MAX_EVENTS],
    len: usize,
}

impl Events {
    pub fn push(&mut self, e: crate::abi::InputEvent) {
        debug_assert!(self.len < MAX_EVENTS, "more than {MAX_EVENTS} events in one call");
        if self.len < MAX_EVENTS {
            self.buf[self.len] = e;
            self.len += 1;
        }
    }
}

impl std::ops::Deref for Events {
    type Target = [crate::abi::InputEvent];
    fn deref(&self) -> &Self::Target {
        &self.buf[..self.len]
    }
}

impl<const N: usize> From<[crate::abi::InputEvent; N]> for Events {
    fn from(a: [crate::abi::InputEvent; N]) -> Self {
        let mut e = Events::default();
        for x in a {
            e.push(x);
        }
        e
    }
}

/// The evdev events a mouse button press / release sends on Linux (without the SYN_REPORT).
pub fn linux_mouse_events(b: MouseButton, down: bool) -> Events {
    use crate::abi::*;
    use MouseButton::*;
    let ev = InputEvent::new;
    let btn = |code| Events::from([ev(EV_KEY, code, down as i32)]);
    match b {
        Left => btn(BTN_LEFT),
        Right => btn(BTN_RIGHT),
        Middle => btn(BTN_MIDDLE),
        Back => btn(BTN_SIDE),
        Forward => btn(BTN_EXTRA),
        // One notch: the classic wheel event plus its hi-res twin (120 per notch), as real mice send.
        WheelUp | WheelDown if down => {
            let dir = if b == WheelUp { 1 } else { -1 };
            Events::from([ev(EV_REL, REL_WHEEL, dir), ev(EV_REL, REL_WHEEL_HI_RES, dir * 120)])
        }
        WheelUp | WheelDown => Events::default(),
    }
}

#[cfg(target_os = "linux")]
mod sys {
    use super::{Events, Key, MAX_EVENTS, MouseButton, linux_keycode, linux_mouse_events};
    use crate::abi::*;
    use crate::uinput::Device;
    use anyhow::Result;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    enum State {
        Unopened,
        Ready(Device),
        /// Creating the device failed (no access to /dev/uinput?); retried after `RETRY`.
        Failed(Instant),
    }

    static DEV: Mutex<State> = Mutex::new(State::Unopened);
    const RETRY: Duration = Duration::from_secs(5);

    fn create() -> Result<Device> {
        let mut d = Device::open()?;
        d.set(UI_SET_EVBIT, EV_KEY)?;
        d.set(UI_SET_EVBIT, EV_REL)?;
        // Every keyboard key code below the button range, so udev / libinput / X / Wayland
        // treat it as a full keyboard.
        for code in 1..=255 {
            d.set(UI_SET_KEYBIT, code)?;
        }
        for code in [BTN_LEFT, BTN_RIGHT, BTN_MIDDLE, BTN_SIDE, BTN_EXTRA] {
            d.set(UI_SET_KEYBIT, code)?;
        }
        for code in [REL_X, REL_Y, REL_WHEEL, REL_WHEEL_HI_RES] {
            d.set(UI_SET_RELBIT, code)?;
        }
        let id = InputId { bustype: BUS_VIRTUAL, vendor: 0, product: 0, version: 1 };
        d.create(&UinputSetup::new(id, "Steam Controller Studio keyboard and mouse", 0))?;
        Ok(d)
    }

    /// True if the virtual keyboard / mouse can be created (this process may use /dev/uinput).
    pub fn available() -> bool {
        crate::uinput::accessible()
    }

    /// Creates the virtual keyboard / mouse now, so the desktop has picked it up before the
    /// first key is sent (otherwise it is created on first use, and that first event can be
    /// missed while the compositor is still opening the new device).
    pub fn init() -> Result<()> {
        let mut st = DEV.lock().unwrap_or_else(|e| e.into_inner());
        if !matches!(*st, State::Ready(_)) {
            *st = State::Ready(create()?);
        }
        Ok(())
    }

    fn send(events: &[InputEvent]) {
        if events.is_empty() {
            return;
        }
        let mut st = DEV.lock().unwrap_or_else(|e| e.into_inner());
        let retry = match &*st {
            State::Unopened => true,
            State::Failed(at) => at.elapsed() >= RETRY,
            State::Ready(_) => false,
        };
        if retry {
            *st = match create() {
                Ok(d) => State::Ready(d),
                Err(e) => {
                    eprintln!("vpad: no virtual keyboard / mouse: {e:#}");
                    State::Failed(Instant::now())
                }
            };
        }
        if let State::Ready(d) = &*st {
            // The events and their SYN_REPORT in one write, from a stack buffer.
            let mut all = [InputEvent::default(); MAX_EVENTS + 1];
            let n = events.len().min(MAX_EVENTS);
            all[..n].copy_from_slice(&events[..n]);
            all[n] = InputEvent::new(EV_SYN, SYN_REPORT, 0);
            if let Err(e) = d.write(&all[..=n]) {
                eprintln!("vpad: writing to the virtual keyboard / mouse: {e:#}");
            }
        }
    }

    pub fn key(k: Key, down: bool) {
        if let Some(code) = linux_keycode(k) {
            send(&[InputEvent::new(EV_KEY, code, down as i32)]);
        }
    }

    pub fn mouse(b: MouseButton, down: bool) {
        send(&linux_mouse_events(b, down));
    }

    /// Relative mouse movement in device units (the desktop's pointer acceleration applies).
    pub fn mouse_move(dx: i32, dy: i32) {
        let mut ev = Events::default();
        if dx != 0 {
            ev.push(InputEvent::new(EV_REL, REL_X, dx));
        }
        if dy != 0 {
            ev.push(InputEvent::new(EV_REL, REL_Y, dy));
        }
        send(&ev);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_map() {
        assert_eq!(Key::from_code("KeyW"), Some(Key::Scan { code: 0x11, extended: false }));
        assert_eq!(Key::from_code("Digit0"), Some(Key::Scan { code: 0x0B, extended: false }));
        assert_eq!(Key::from_code("Digit1"), Some(Key::Scan { code: 0x02, extended: false }));
        assert_eq!(Key::from_code("F10"), Some(Key::Scan { code: 0x44, extended: false }));
        assert_eq!(Key::from_code("F13"), Some(Key::Scan { code: 0x64, extended: false }));
        assert_eq!(Key::from_code("ArrowUp"), Some(Key::Scan { code: 0x48, extended: true }));
        assert_eq!(Key::from_code("Numpad0"), Some(Key::Scan { code: 0x52, extended: false }));
        assert_eq!(Key::from_code("KeyWW"), None);
        assert_eq!(Key::from_code("Nope"), None);
    }

    /// Every key the binding UI can produce has its own evdev code, and the codes are right.
    #[test]
    fn every_key_has_a_linux_code() {
        let mut names: Vec<String> = Vec::new();
        names.extend(('A'..='Z').map(|c| format!("Key{c}")));
        names.extend((0..=9).map(|d| format!("Digit{d}")));
        names.extend((0..=9).map(|d| format!("Numpad{d}")));
        names.extend((1..=24).map(|f| format!("F{f}")));
        for n in [
            "Escape", "Minus", "Equal", "Backspace", "Tab", "BracketLeft", "BracketRight", "Enter", "ControlLeft",
            "Semicolon", "Quote", "Backquote", "ShiftLeft", "Backslash", "Comma", "Period", "Slash", "ShiftRight",
            "NumpadMultiply", "AltLeft", "Space", "CapsLock", "NumLock", "ScrollLock", "NumpadSubtract", "NumpadAdd",
            "NumpadDecimal", "IntlBackslash", "NumpadEnter", "ControlRight", "NumpadDivide", "PrintScreen", "AltRight",
            "Home", "ArrowUp", "PageUp", "ArrowLeft", "ArrowRight", "End", "ArrowDown", "PageDown", "Insert", "Delete",
            "MetaLeft", "MetaRight", "ContextMenu", "AudioVolumeMute", "AudioVolumeDown", "AudioVolumeUp",
            "MediaTrackNext", "MediaTrackPrevious", "MediaStop", "MediaPlayPause",
        ] {
            names.push(n.into());
        }
        let mut seen = std::collections::HashSet::new();
        for n in &names {
            let k = Key::from_code(n).unwrap_or_else(|| panic!("{n} should parse"));
            let c = linux_keycode(k).unwrap_or_else(|| panic!("{n} has no Linux key code"));
            assert!(seen.insert(c), "{n}: code {c} used twice");
            assert!((1..=255).contains(&c), "{n}: {c} is outside the registered key range");
        }
        let code = |n| linux_keycode(Key::from_code(n).unwrap()).unwrap();
        // Spot checks against linux/input-event-codes.h.
        assert_eq!(code("Escape"), 1);
        assert_eq!(code("KeyW"), 17);
        assert_eq!(code("Digit0"), 11);
        assert_eq!(code("Space"), 57);
        assert_eq!(code("F1"), 59);
        assert_eq!(code("F11"), 87);
        assert_eq!(code("F12"), 88);
        assert_eq!(code("F13"), 183);
        assert_eq!(code("F23"), 193);
        assert_eq!(code("F24"), 194);
        assert_eq!(code("IntlBackslash"), 86);
        assert_eq!(code("NumLock"), 69);
        assert_eq!(code("Numpad7"), 71);
        assert_eq!(code("NumpadEnter"), 96);
        assert_eq!(code("ControlRight"), 97);
        assert_eq!(code("ArrowUp"), 103);
        assert_eq!(code("Delete"), 111);
        assert_eq!(code("MetaLeft"), 125);
        assert_eq!(code("ContextMenu"), 127);
        assert_eq!(code("AudioVolumeMute"), 113);
        assert_eq!(code("MediaPlayPause"), 164);
        assert_eq!(code("MediaTrackPrevious"), 165);
    }

    #[test]
    fn mouse_events_on_linux() {
        use crate::abi::*;
        let ev = InputEvent::new;
        assert_eq!(*linux_mouse_events(MouseButton::Left, true), [ev(EV_KEY, BTN_LEFT, 1)]);
        assert_eq!(*linux_mouse_events(MouseButton::Forward, false), [ev(EV_KEY, BTN_EXTRA, 0)]);
        assert_eq!(*linux_mouse_events(MouseButton::Back, true), [ev(EV_KEY, BTN_SIDE, 1)]);
        assert_eq!(
            *linux_mouse_events(MouseButton::WheelDown, true),
            [ev(EV_REL, REL_WHEEL, -1), ev(EV_REL, REL_WHEEL_HI_RES, -120)]
        );
        assert!(linux_mouse_events(MouseButton::WheelUp, false).is_empty());
    }

    /// Injects F24 (unused by anything) and checks Windows sees it held, then released.
    #[cfg(windows)]
    #[test]
    fn injected_key_is_seen_by_windows() {
        use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
        // CI runners (GitHub Actions) have no interactive desktop, so injected input isn't seen there.
        if std::env::var_os("CI").is_some() {
            return;
        }
        const VK_F24: i32 = 0x87;
        let f24 = Key::from_code("F24").unwrap();
        key(f24, true);
        std::thread::sleep(std::time::Duration::from_millis(30));
        let held = unsafe { GetAsyncKeyState(VK_F24) } as u16 & 0x8000 != 0;
        key(f24, false);
        std::thread::sleep(std::time::Duration::from_millis(30));
        let after = unsafe { GetAsyncKeyState(VK_F24) } as u16 & 0x8000 != 0;
        assert!(held, "F24 should read as held after injecting it");
        assert!(!after, "F24 should read as released");
    }
}
