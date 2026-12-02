//! The part of the Linux input / uinput kernel ABI (`linux/input.h`,
//! `linux/input-event-codes.h`, `linux/uinput.h`) the virtual keyboard / mouse needs, written
//! out by hand so nothing beyond `libc::ioctl` is needed.
//!
//! Plain data with no OS calls, so it builds (and its layout tests run) on every target. Sizes
//! assume a 64-bit target, which is all Studio ships for. Values cross-checked against the C
//! headers (Ubuntu 26.04, kernel 6.18).

pub const EV_SYN: u16 = 0x00;
pub const EV_KEY: u16 = 0x01;
pub const EV_REL: u16 = 0x02;

pub const SYN_REPORT: u16 = 0;

pub const REL_X: u16 = 0x00;
pub const REL_Y: u16 = 0x01;
pub const REL_WHEEL: u16 = 0x08;
pub const REL_WHEEL_HI_RES: u16 = 0x0b;

pub const BTN_LEFT: u16 = 0x110;
pub const BTN_RIGHT: u16 = 0x111;
pub const BTN_MIDDLE: u16 = 0x112;
pub const BTN_SIDE: u16 = 0x113;
pub const BTN_EXTRA: u16 = 0x114;

pub const BUS_VIRTUAL: u16 = 0x06;

// ---------- ioctl numbers (asm-generic encoding, used by x86-64 and arm64) ----------

const IOC_WRITE: u32 = 1;
const fn ioc(dir: u32, ty: u8, nr: u8, size: usize) -> u32 {
    (dir << 30) | ((size as u32) << 16) | ((ty as u32) << 8) | nr as u32
}
const U: u8 = b'U';

pub const UI_DEV_CREATE: u32 = ioc(0, U, 1, 0);
pub const UI_DEV_DESTROY: u32 = ioc(0, U, 2, 0);
pub const UI_DEV_SETUP: u32 = ioc(IOC_WRITE, U, 3, size_of::<UinputSetup>());
pub const UI_SET_EVBIT: u32 = ioc(IOC_WRITE, U, 100, 4);
pub const UI_SET_KEYBIT: u32 = ioc(IOC_WRITE, U, 101, 4);
pub const UI_SET_RELBIT: u32 = ioc(IOC_WRITE, U, 102, 4);

// ---------- Structs ----------

/// `struct input_event` on 64-bit: `struct timeval` (two longs), type, code, value.
/// The kernel stamps the time itself on events written to uinput.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InputEvent {
    pub sec: i64,
    pub usec: i64,
    pub kind: u16,
    pub code: u16,
    pub value: i32,
}

impl InputEvent {
    pub const fn new(kind: u16, code: u16, value: i32) -> Self {
        Self { sec: 0, usec: 0, kind, code, value }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct InputId {
    pub bustype: u16,
    pub vendor: u16,
    pub product: u16,
    pub version: u16,
}

pub const UINPUT_MAX_NAME_SIZE: usize = 80;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct UinputSetup {
    pub id: InputId,
    pub name: [u8; UINPUT_MAX_NAME_SIZE],
    pub ff_effects_max: u32,
}

impl UinputSetup {
    pub fn new(id: InputId, name: &str, ff_effects_max: u32) -> Self {
        let mut n = [0u8; UINPUT_MAX_NAME_SIZE];
        let b = name.as_bytes();
        let len = b.len().min(UINPUT_MAX_NAME_SIZE - 1);
        n[..len].copy_from_slice(&b[..len]);
        Self { id, name: n, ff_effects_max }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn struct_layouts_match_the_kernel() {
        assert_eq!(size_of::<InputEvent>(), 24);
        assert_eq!(size_of::<UinputSetup>(), 92);
    }

    #[test]
    fn ioctl_numbers_match_the_kernel() {
        // Values printed by a C program including <linux/uinput.h> on x86-64.
        assert_eq!(UI_DEV_CREATE, 0x5501);
        assert_eq!(UI_DEV_DESTROY, 0x5502);
        assert_eq!(UI_DEV_SETUP, 0x405c_5503);
        assert_eq!(UI_SET_EVBIT, 0x4004_5564);
        assert_eq!(UI_SET_KEYBIT, 0x4004_5565);
        assert_eq!(UI_SET_RELBIT, 0x4004_5566);
    }

    #[test]
    fn setup_name_is_nul_terminated() {
        let s = UinputSetup::new(InputId::default(), &"x".repeat(200), 0);
        assert_eq!(s.name[UINPUT_MAX_NAME_SIZE - 1], 0);
        assert_eq!(s.name[0], b'x');
    }
}
