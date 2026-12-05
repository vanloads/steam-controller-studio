//! Optional raw I/O tap, for a diagnostics view of every byte sent to and read from the
//! controller by this crate (feature reports, haptic and stream output reports, the stream's
//! feedback reads).
//!
//! Off by default. The app installs one hook ([`install`]) and turns it on and off
//! ([`set_on`]); while off each I/O call costs one atomic load. The hook runs on the thread
//! doing the I/O, so it must be quick.
//!
//! Apps that write to a `HidDevice` themselves should write through [`write`] too, so a capture
//! misses nothing.

use hidapi::{HidDevice, HidResult};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

/// What kind of transfer the bytes were.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Io {
    /// An output report written to the controller (report id first).
    Write,
    /// A feature report sent to the controller (report id first).
    FeatureSet,
    /// A feature report read back from the controller (report id first).
    FeatureGet,
    /// An input report read by this crate (the haptic stream's feedback reads).
    Read,
}

/// Called with each transfer and its result (`Err` carries the error text).
pub type Hook = fn(Io, &[u8], Result<(), &str>);

static ON: AtomicBool = AtomicBool::new(false);
static HOOK: OnceLock<Hook> = OnceLock::new();

/// Sets the hook (once per process; later calls are ignored).
pub fn install(hook: Hook) {
    let _ = HOOK.set(hook);
}

/// Turns the tap on or off.
pub fn set_on(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

pub fn is_on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// Hands `bytes` to the hook while the tap is on.
#[inline]
pub fn record<T, E: std::fmt::Display>(io: Io, bytes: &[u8], result: &Result<T, E>) {
    if !ON.load(Ordering::Relaxed) {
        return;
    }
    if let Some(hook) = HOOK.get() {
        match result {
            Ok(_) => hook(io, bytes, Ok(())),
            Err(e) => hook(io, bytes, Err(&e.to_string())),
        }
    }
}

/// `dev.write(bytes)`, tapped.
pub fn write(dev: &HidDevice, bytes: &[u8]) -> HidResult<usize> {
    let r = dev.write(bytes);
    record(Io::Write, bytes, &r);
    r
}

/// `dev.send_feature_report(bytes)`, tapped.
pub fn send_feature(dev: &HidDevice, bytes: &[u8]) -> HidResult<()> {
    let r = dev.send_feature_report(bytes);
    record(Io::FeatureSet, bytes, &r);
    r
}

/// `dev.get_feature_report(buf)`, tapped (the bytes read; on error the request buffer).
pub fn get_feature(dev: &HidDevice, buf: &mut [u8]) -> HidResult<usize> {
    let r = dev.get_feature_report(buf);
    let n = *r.as_ref().unwrap_or(&buf.len().min(1));
    record(Io::FeatureGet, &buf[..n.min(buf.len())], &r);
    r
}

/// `dev.read(buf)`, tapped (only reads that returned a report).
pub fn read(dev: &HidDevice, buf: &mut [u8]) -> HidResult<usize> {
    let r = dev.read(buf);
    if let Ok(n) = r
        && n > 0
    {
        record(Io::Read, &buf[..n.min(buf.len())], &r);
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static SEEN: Mutex<Vec<(Io, Vec<u8>, bool)>> = Mutex::new(Vec::new());

    fn hook(io: Io, b: &[u8], r: Result<(), &str>) {
        SEEN.lock().unwrap().push((io, b.to_vec(), r.is_ok()));
    }

    #[test]
    fn records_only_while_on() {
        install(hook);
        set_on(false);
        record::<(), String>(Io::Write, &[1], &Ok(()));
        assert!(SEEN.lock().unwrap().is_empty());
        set_on(true);
        record::<(), String>(Io::Write, &[0x80, 1], &Ok(()));
        record::<(), String>(Io::FeatureSet, &[1, 0x87], &Err("gone".into()));
        set_on(false);
        let seen = SEEN.lock().unwrap().clone();
        assert_eq!(seen, vec![(Io::Write, vec![0x80, 1], true), (Io::FeatureSet, vec![1, 0x87], false)]);
    }
}
