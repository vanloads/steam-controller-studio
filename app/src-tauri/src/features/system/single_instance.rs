//! One running copy: a named event the first copy waits on (a second start signals it and exits).

use super::*;
use std::sync::atomic::AtomicIsize;
use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};
use windows::core::HSTRING;

static HANDLE_RAW: AtomicIsize = AtomicIsize::new(0);
static STOP: AtomicBool = AtomicBool::new(false);
static CLOSED: AtomicBool = AtomicBool::new(false);

fn name() -> HSTRING {
    // Debug builds (cargo run) get their own name, so they don't hand off to an installed copy.
    HSTRING::from(if cfg!(debug_assertions) { r"Local\SteamControllerStudio.Show.debug" } else { r"Local\SteamControllerStudio.Show" })
}

pub fn claim(wait: Duration) -> bool {
    let start = Instant::now();
    loop {
        // SAFETY: creating/opening a named auto-reset event.
        let h = match unsafe { CreateEventW(None, false, false, &name()) } {
            Ok(h) => h,
            Err(_) => return true, // can't tell: run anyway
        };
        if unsafe { GetLastError() } != ERROR_ALREADY_EXISTS {
            let raw = h.0 as isize;
            HANDLE_RAW.store(raw, Ordering::Relaxed);
            std::thread::spawn(move || watch(raw));
            return true;
        }
        if start.elapsed() >= wait {
            // Another copy runs: ask it to show itself.
            unsafe {
                let _ = SetEvent(h);
                let _ = CloseHandle(h);
            }
            return false;
        }
        unsafe {
            let _ = CloseHandle(h);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn watch(raw: isize) {
    let h = HANDLE(raw as *mut _);
    loop {
        // SAFETY: `h` stays open until this thread closes it below.
        let r = unsafe { WaitForSingleObject(h, 500) };
        if STOP.load(Ordering::Relaxed) {
            break;
        }
        if r == WAIT_OBJECT_0 {
            second_start();
        }
    }
    unsafe {
        let _ = CloseHandle(h);
    }
    CLOSED.store(true, Ordering::Relaxed);
}

/// Closes our event so a restarted copy can take over.
pub fn release() {
    let raw = HANDLE_RAW.swap(0, Ordering::Relaxed);
    if raw == 0 {
        return;
    }
    STOP.store(true, Ordering::Relaxed);
    unsafe {
        let _ = SetEvent(HANDLE(raw as *mut _));
    }
    let t = Instant::now();
    while !CLOSED.load(Ordering::Relaxed) && t.elapsed() < Duration::from_millis(1000) {
        std::thread::sleep(Duration::from_millis(5));
    }
}
