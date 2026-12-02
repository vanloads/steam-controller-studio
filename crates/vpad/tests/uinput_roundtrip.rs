//! Linux: creates the real uinput keyboard / mouse device and reads it back through its
//! /dev/input/eventN node, the way the desktop would. Needs write access to /dev/uinput (root,
//! or the udev rule in scripts/linux); without it the test says so and passes.
//!
//! cargo test -p vpad --test uinput_roundtrip -- --nocapture --test-threads=1
#![cfg(target_os = "linux")]

use std::ffi::CString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use vpad::abi::*;

fn can_test() -> bool {
    if vpad::kbm::available() {
        return true;
    }
    println!("SKIPPED: no write access to /dev/uinput (run as root or install the udev rule)");
    false
}

struct Evdev(libc::c_int);

impl Evdev {
    fn open(path: &Path) -> Evdev {
        let c = CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
        // The node can take a moment to appear after UI_DEV_CREATE.
        let until = Instant::now() + Duration::from_secs(2);
        loop {
            let fd = unsafe { libc::open(c.as_ptr(), libc::O_RDWR | libc::O_NONBLOCK | libc::O_CLOEXEC) };
            if fd >= 0 {
                return Evdev(fd);
            }
            assert!(Instant::now() < until, "opening {path:?}: {}", std::io::Error::last_os_error());
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn name(&self) -> String {
        let mut buf = [0u8; 256];
        let req = (2u32 << 30) | ((buf.len() as u32) << 16) | ((b'E' as u32) << 8) | 0x06; // EVIOCGNAME(256)
        let n = unsafe { libc::ioctl(self.0, req as _, buf.as_mut_ptr()) };
        assert!(n > 0);
        String::from_utf8_lossy(&buf[..buf.iter().position(|&b| b == 0).unwrap()]).into_owned()
    }

    fn frame(&self) -> Vec<(u16, u16, i32)> {
        let mut out = Vec::new();
        let until = Instant::now() + Duration::from_secs(2);
        loop {
            let mut ev = InputEvent::default();
            let n = unsafe { libc::read(self.0, &mut ev as *mut _ as *mut libc::c_void, size_of::<InputEvent>()) };
            if n == size_of::<InputEvent>() as isize {
                if ev.kind == EV_SYN && ev.code == SYN_REPORT {
                    return out;
                }
                out.push((ev.kind, ev.code, ev.value));
                continue;
            }
            assert!(Instant::now() < until, "no SYN_REPORT; got {out:?}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

impl Drop for Evdev {
    fn drop(&mut self) {
        unsafe { libc::close(self.0) };
    }
}

/// Polls for up to 2 s: the evdev handler (a module on some kernels) may still
/// be loading when the first input device is created.
fn wait_for<T>(what: &str, f: impl Fn() -> Option<T>) -> T {
    let until = Instant::now() + Duration::from_secs(2);
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < until, "no {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The keyboard / mouse device, found by name.
fn kbm_node() -> Option<PathBuf> {
    for e in std::fs::read_dir("/sys/class/input").unwrap().flatten() {
        let n = e.file_name().into_string().unwrap();
        if n.starts_with("event")
            && std::fs::read_to_string(e.path().join("device/name")).unwrap_or_default().trim()
                == "Steam Controller Studio keyboard and mouse"
        {
            return Some(PathBuf::from("/dev/input").join(n));
        }
    }
    None
}

#[test]
fn keyboard_and_mouse_round_trip() {
    use vpad::kbm::{self, Key, MouseButton};
    if !can_test() {
        return;
    }
    kbm::init().unwrap();
    let node = wait_for("Studio keyboard / mouse device", kbm_node);
    let ev = Evdev::open(&node);
    println!("kbm: {node:?} name={:?}", ev.name());
    let mut seen = Vec::new();
    let mut step = |what: &str, f: &dyn Fn()| {
        f();
        let fr = ev.frame();
        println!("{what}: {fr:?}");
        seen.push(fr);
    };
    let f24 = Key::from_code("F24").unwrap();
    let up = Key::from_code("ArrowUp").unwrap();
    step("F24 down", &|| kbm::key(f24, true));
    step("F24 up", &|| kbm::key(f24, false));
    step("ArrowUp down", &|| kbm::key(up, true));
    step("ArrowUp up", &|| kbm::key(up, false));
    step("move (5, -3)", &|| kbm::mouse_move(5, -3));
    step("left down", &|| kbm::mouse(MouseButton::Left, true));
    step("left up", &|| kbm::mouse(MouseButton::Left, false));
    step("wheel up", &|| kbm::mouse(MouseButton::WheelUp, true));
    step("back down", &|| kbm::mouse(MouseButton::Back, true));
    step("back up", &|| kbm::mouse(MouseButton::Back, false));
    // EV_MSC/MSC_SCAN is never sent; the kernel adds nothing else on uinput.
    assert_eq!(
        seen,
        vec![
            vec![(EV_KEY, 194, 1)],
            vec![(EV_KEY, 194, 0)],
            vec![(EV_KEY, 103, 1)],
            vec![(EV_KEY, 103, 0)],
            vec![(EV_REL, REL_X, 5), (EV_REL, REL_Y, -3)],
            vec![(EV_KEY, BTN_LEFT, 1)],
            vec![(EV_KEY, BTN_LEFT, 0)],
            vec![(EV_REL, REL_WHEEL, 1), (EV_REL, REL_WHEEL_HI_RES, 120)],
            vec![(EV_KEY, BTN_SIDE, 1)],
            vec![(EV_KEY, BTN_SIDE, 0)],
        ]
    );
}
