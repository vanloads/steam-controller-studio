//! A uinput device: `/dev/uinput` opened, configured with the raw ioctls from `abi`, created,
//! and destroyed again on drop. Linux only.

use crate::abi::*;
use anyhow::{Context, Result, bail};
use std::ffi::CString;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};

/// Usual path, and the one some older distros used.
const PATHS: [&str; 2] = ["/dev/uinput", "/dev/input/uinput"];

/// True if this process may create uinput devices (the node exists and is writable).
pub fn accessible() -> bool {
    PATHS.iter().any(|p| {
        let c = CString::new(*p).unwrap();
        unsafe { libc::access(c.as_ptr(), libc::R_OK | libc::W_OK) == 0 }
    })
}

pub struct Device {
    fd: OwnedFd,
    created: bool,
}

fn check(r: libc::c_int, what: &str) -> Result<()> {
    if r < 0 { Err(io::Error::last_os_error()).with_context(|| what.to_string()) } else { Ok(()) }
}

impl Device {
    pub fn open() -> Result<Device> {
        let mut last = None;
        for p in PATHS {
            let c = CString::new(p).unwrap();
            let fd = unsafe { libc::open(c.as_ptr(), libc::O_RDWR | libc::O_NONBLOCK | libc::O_CLOEXEC) };
            if fd >= 0 {
                return Ok(Device { fd: unsafe { OwnedFd::from_raw_fd(fd) }, created: false });
            }
            let e = io::Error::last_os_error();
            if e.kind() != io::ErrorKind::NotFound || last.is_none() {
                last = Some((p, e));
            }
        }
        let (p, e) = last.unwrap();
        let hint = match e.kind() {
            io::ErrorKind::PermissionDenied => " (install scripts/linux/70-steam-controller-studio.rules, see the note in it)",
            io::ErrorKind::NotFound => " (the uinput kernel module is not loaded: sudo modprobe uinput)",
            _ => "",
        };
        Err(e).with_context(|| format!("opening {p}{hint}"))
    }

    fn raw(&self) -> RawFd {
        self.fd.as_raw_fd()
    }

    /// `UI_SET_*BIT` with one code.
    pub fn set(&self, request: u32, code: u16) -> Result<()> {
        check(unsafe { libc::ioctl(self.raw(), request as _, code as libc::c_int) }, "uinput: enabling an event code")
    }

    /// `UI_DEV_SETUP` + `UI_DEV_CREATE`: the device appears to the system.
    pub fn create(&mut self, setup: &UinputSetup) -> Result<()> {
        check(unsafe { libc::ioctl(self.raw(), UI_DEV_SETUP as _, setup as *const UinputSetup) }, "uinput: UI_DEV_SETUP")?;
        check(unsafe { libc::ioctl(self.raw(), UI_DEV_CREATE as _) }, "uinput: UI_DEV_CREATE")?;
        self.created = true;
        Ok(())
    }

    /// Writes events (the caller ends a frame with `EV_SYN`/`SYN_REPORT`).
    pub fn write(&self, events: &[InputEvent]) -> Result<()> {
        if events.is_empty() {
            return Ok(());
        }
        let len = size_of_val(events);
        let n = unsafe { libc::write(self.raw(), events.as_ptr() as *const libc::c_void, len) };
        if n < 0 {
            return Err(io::Error::last_os_error()).context("uinput: write");
        }
        if n as usize != len {
            bail!("uinput: short write ({n} of {len} bytes)");
        }
        Ok(())
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        if self.created {
            unsafe { libc::ioctl(self.raw(), UI_DEV_DESTROY as _) };
        }
        // The fd itself is closed by OwnedFd.
    }
}
