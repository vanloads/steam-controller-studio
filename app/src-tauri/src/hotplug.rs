//! Controller arrival notifications, so the reader can wait for a controller instead of
//! enumerating and opening HID devices every second while none is connected.
//!
//! - Windows: `CM_Register_Notification` for the HID device interface class; the callback
//!   (a system thread-pool thread) only wakes the reader, and only for Valve devices (VID 0x28DE).
//! - Linux: a kernel uevent netlink socket (the kernel's and udev's multicast groups, no udev
//!   library); the reader polls it while it waits. A `hidraw` node added under a Valve HID device
//!   (`.../0003:28DE:1304.0005/hidraw/hidraw3`) wakes it.
//! - Elsewhere, or if registering fails: no notifications ([`Arrivals::watching`] is false) and
//!   the reader keeps polling as before.
//!
//! A controller turning on behind a puck that is already plugged in is not an arrival (the puck's
//! slots are there all along and simply start sending reports); the reader keeps those handles
//! open and sees the reports directly.

use std::time::{Duration, Instant};

/// After the first arrival, wait until this long passes without another one before scanning
/// (a controller brings several HID interfaces up within a few ms) ...
const SETTLE: Duration = Duration::from_millis(80);
/// ... but never longer than this.
const SETTLE_MAX: Duration = Duration::from_millis(400);

/// Valve's USB vendor id as it appears in device paths.
const VALVE_VID: &str = "28DE";

/// Whether a Windows device interface path belongs to a Valve device. USB: `\\?\HID#VID_28DE&PID_1304&MI_02#...`;
/// Bluetooth LE: `...#{00001812-...}_Dev_VID&0228de_PID&...`; Bluetooth: `..._VID&000228de_PID&...`.
#[cfg_attr(not(windows), allow(dead_code))] // unit-tested on every OS
pub fn is_valve_interface(path: &str) -> bool {
    let up = path.to_ascii_uppercase();
    up.match_indices("VID").any(|(i, _)| {
        let hex: String = up[i + 3..]
            .trim_start_matches(['_', '&'])
            .chars()
            .take_while(|c| c.is_ascii_hexdigit())
            .take(8)
            .collect();
        hex.ends_with(VALVE_VID)
    })
}

/// Whether a kernel / udev uevent message says a `hidraw` node of a Valve device was added.
/// Fields are NUL-separated `KEY=value` strings (udev's binary header just yields junk fields).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))] // unit-tested on every OS
pub fn is_valve_hidraw_added(msg: &[u8]) -> bool {
    let (mut add, mut hidraw, mut valve) = (false, false, false);
    for f in msg.split(|&b| b == 0) {
        match f {
            b"ACTION=add" => add = true,
            b"SUBSYSTEM=hidraw" => hidraw = true,
            _ => {
                if let Some(p) = f.strip_prefix(b"DEVPATH=") {
                    // HID device names are BUS:VID:PID.N in upper-case hex.
                    let p = String::from_utf8_lossy(p).to_ascii_uppercase();
                    valve = p.contains(&format!(":{VALVE_VID}:"));
                }
            }
        }
    }
    add && hidraw && valve
}

/// How long the reader waits for a controller before scanning anyway.
pub fn discovery_wait(watching: bool, last_arrival: Option<Instant>, now: Instant) -> Duration {
    /// Without notifications: today's poll.
    const POLL: Duration = Duration::from_secs(1);
    /// With them: a slow safety net in case one is missed.
    const FALLBACK: Duration = Duration::from_secs(10);
    /// Just after an arrival the device may not open yet (driver still starting, permissions
    /// not applied): keep looking quickly for a while.
    const BURST: Duration = Duration::from_secs(5);
    const BURST_POLL: Duration = Duration::from_millis(500);
    if !watching {
        POLL
    } else if last_arrival.is_some_and(|t| now.saturating_duration_since(t) < BURST) {
        BURST_POLL
    } else {
        FALLBACK
    }
}

/// Controller arrivals. Create once on the reader thread; `wait` blocks until one or a timeout.
pub struct Arrivals {
    #[cfg(windows)]
    win: Option<win::Watch>,
    #[cfg(target_os = "linux")]
    linux: Option<linux::Monitor>,
}

impl Arrivals {
    pub fn start() -> Self {
        Self {
            #[cfg(windows)]
            win: win::Watch::start().map_err(|e| eprintln!("reader: no device arrival notifications ({e}); polling")).ok(),
            #[cfg(target_os = "linux")]
            linux: linux::Monitor::open().map_err(|e| eprintln!("reader: no uevent monitor ({e}); polling")).ok(),
        }
    }

    /// Notifications work (else waits just time out).
    pub fn watching(&self) -> bool {
        #[cfg(windows)]
        let on = self.win.is_some();
        #[cfg(target_os = "linux")]
        let on = self.linux.is_some();
        #[cfg(not(any(windows, target_os = "linux")))]
        let on = false;
        on
    }

    /// Forgets arrivals so far (call right before a scan: anything after it wakes the next wait).
    pub fn clear(&self) {
        #[cfg(windows)]
        if let Some(w) = &self.win {
            w.take();
        }
        #[cfg(target_os = "linux")]
        if let Some(m) = &self.linux {
            m.drain(is_valve_hidraw_added);
        }
    }

    /// Waits up to `timeout` for a controller to arrive; true if one did (and the burst of
    /// interfaces that comes with it has settled).
    pub fn wait(&self, timeout: Duration) -> bool {
        if !self.wait_once(timeout) {
            return false;
        }
        let t = Instant::now();
        while t.elapsed() < SETTLE_MAX && self.wait_once(SETTLE) {}
        true
    }

    fn wait_once(&self, timeout: Duration) -> bool {
        #[cfg(windows)]
        if let Some(w) = &self.win {
            return w.wait(timeout);
        }
        #[cfg(target_os = "linux")]
        if let Some(m) = &self.linux {
            return m.wait(timeout, is_valve_hidraw_added);
        }
        std::thread::sleep(timeout);
        false
    }
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::Duration;
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CM_NOTIFY_ACTION, CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL, CM_NOTIFY_EVENT_DATA, CM_NOTIFY_EVENT_DATA_0_0,
        CM_NOTIFY_FILTER, CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE, CM_Register_Notification, CM_Unregister_Notification,
        CR_SUCCESS, HCMNOTIFICATION,
    };
    use windows::core::GUID;

    /// GUID_DEVINTERFACE_HID (hidclass.h).
    const GUID_DEVINTERFACE_HID: GUID = GUID::from_u128(0x4d1e55b2_f16f_11cf_88cb_001111000030);

    /// Set by the callback, taken by the reader.
    #[derive(Default)]
    struct Signal {
        arrived: Mutex<bool>,
        cv: Condvar,
    }

    pub struct Watch {
        handle: HCMNOTIFICATION,
        signal: *const Signal,
    }

    // The handle and the signal (shared with the callback through an Arc) are thread-safe.
    unsafe impl Send for Watch {}

    impl Watch {
        pub fn start() -> Result<Self, String> {
            let mut filter = CM_NOTIFY_FILTER {
                cbSize: size_of::<CM_NOTIFY_FILTER>() as u32,
                FilterType: CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE,
                ..Default::default()
            };
            filter.u.DeviceInterface.ClassGuid = GUID_DEVINTERFACE_HID;
            let signal = Arc::into_raw(Arc::new(Signal::default()));
            let mut handle = HCMNOTIFICATION(std::ptr::null_mut());
            // SAFETY: `filter` and `handle` outlive the call; `signal` stays alive until Drop,
            // which unregisters (waiting for running callbacks) before releasing it.
            let r = unsafe { CM_Register_Notification(&filter, Some(signal as *const c_void), Some(callback), &mut handle) };
            if r != CR_SUCCESS {
                // SAFETY: from Arc::into_raw above, not shared (registration failed).
                drop(unsafe { Arc::from_raw(signal) });
                return Err(format!("CM_Register_Notification failed ({})", r.0));
            }
            Ok(Self { handle, signal })
        }

        fn signal(&self) -> &Signal {
            // SAFETY: alive until Drop.
            unsafe { &*self.signal }
        }

        pub fn take(&self) -> bool {
            std::mem::take(&mut *self.signal().arrived.lock().unwrap())
        }

        pub fn wait(&self, timeout: Duration) -> bool {
            let s = self.signal();
            let g = s.arrived.lock().unwrap();
            let (mut g, _) = s.cv.wait_timeout_while(g, timeout, |a| !*a).unwrap();
            std::mem::take(&mut *g)
        }
    }

    impl Drop for Watch {
        fn drop(&mut self) {
            // SAFETY: registered in `start`; this waits for callbacks in progress, so the signal
            // can be released afterwards.
            unsafe {
                let _ = CM_Unregister_Notification(self.handle);
                drop(Arc::from_raw(self.signal));
            }
        }
    }

    /// Runs on a system thread-pool thread: only looks at the path and wakes the reader.
    unsafe extern "system" fn callback(
        _h: HCMNOTIFICATION,
        context: *const c_void,
        action: CM_NOTIFY_ACTION,
        data: *const CM_NOTIFY_EVENT_DATA,
        size: u32,
    ) -> u32 {
        if action != CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL || context.is_null() || data.is_null() {
            return 0;
        }
        // SymbolicLink: a NUL-terminated UTF-16 string running to the end of the event data.
        let offset = std::mem::offset_of!(CM_NOTIFY_EVENT_DATA, u) + std::mem::offset_of!(CM_NOTIFY_EVENT_DATA_0_0, SymbolicLink);
        let len = (size as usize).saturating_sub(offset) / 2;
        // SAFETY: the system passes `size` bytes at `data`; the string lies inside them.
        let link = unsafe { std::slice::from_raw_parts((data as *const u8).add(offset) as *const u16, len) };
        let link = &link[..link.iter().position(|&c| c == 0).unwrap_or(link.len())];
        if super::is_valve_interface(&String::from_utf16_lossy(link)) {
            // SAFETY: the context is the Watch's signal, alive while registered.
            let s = unsafe { &*(context as *const Signal) };
            *s.arrived.lock().unwrap() = true;
            s.cv.notify_all();
        }
        0 // ERROR_SUCCESS
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::io;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::time::{Duration, Instant};

    /// The kernel's uevents (1) and udev's, sent once it has applied its rules (2): the
    /// kernel's come first; udev's follow once the node's permissions are set.
    const GROUPS: u32 = 1 | 2;

    pub struct Monitor {
        fd: OwnedFd,
    }

    impl Monitor {
        pub fn open() -> io::Result<Self> {
            // SAFETY: plain socket calls; the fd is owned from here on.
            unsafe {
                let fd = libc::socket(
                    libc::AF_NETLINK,
                    libc::SOCK_DGRAM | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK,
                    libc::NETLINK_KOBJECT_UEVENT,
                );
                if fd < 0 {
                    return Err(io::Error::last_os_error());
                }
                let fd = OwnedFd::from_raw_fd(fd);
                let mut addr: libc::sockaddr_nl = std::mem::zeroed();
                addr.nl_family = libc::AF_NETLINK as libc::sa_family_t;
                addr.nl_groups = GROUPS;
                let r = libc::bind(
                    fd.as_raw_fd(),
                    &addr as *const libc::sockaddr_nl as *const libc::sockaddr,
                    size_of::<libc::sockaddr_nl>() as libc::socklen_t,
                );
                if r < 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(Self { fd })
            }
        }

        /// Reads every queued message; true if one matched (or messages were lost: the
        /// socket's buffer overflowed, so look anyway).
        pub fn drain(&self, matches: impl Fn(&[u8]) -> bool) -> bool {
            let mut buf = [0u8; 8192];
            let mut found = false;
            loop {
                // SAFETY: reads into `buf`, at most its length.
                let n = unsafe { libc::recv(self.fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), libc::MSG_DONTWAIT) };
                if n < 0 {
                    let e = io::Error::last_os_error();
                    match e.raw_os_error() {
                        Some(libc::EINTR) => continue,
                        Some(libc::ENOBUFS) => found = true,
                        _ => return found, // EAGAIN: nothing more queued
                    }
                    continue;
                }
                let n = (n as usize).min(buf.len());
                found |= matches(&buf[..n]);
            }
        }

        /// Waits up to `timeout` for a matching message.
        pub fn wait(&self, timeout: Duration, matches: impl Fn(&[u8]) -> bool + Copy) -> bool {
            let end = Instant::now() + timeout;
            loop {
                let left = end.saturating_duration_since(Instant::now());
                let mut p = libc::pollfd { fd: self.fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
                let ms = left.as_millis().min(i32::MAX as u128) as i32;
                // SAFETY: one valid pollfd.
                let r = unsafe { libc::poll(&mut p, 1, ms) };
                if r > 0 && self.drain(matches) {
                    return true;
                }
                if r < 0 && io::Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
                    // Broken socket: behave like a plain sleep for the rest of the wait.
                    std::thread::sleep(left);
                    return false;
                }
                if Instant::now() >= end {
                    return false;
                }
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Root only (writes to sysfs): a synthetic uevent on /dev/null's device reaches the
        /// monitor. No uinput / uhid device is created. Run with `--ignored` as root.
        #[test]
        #[ignore]
        fn monitor_sees_a_synthetic_uevent() {
            let m = Monitor::open().expect("netlink uevent socket");
            m.drain(|_| false);
            std::fs::write("/sys/class/mem/null/uevent", "change").expect("needs root");
            let t = Instant::now();
            let seen = m.wait(Duration::from_secs(2), |msg| {
                let has = |f: &[u8]| msg.split(|&b| b == 0).any(|x| x == f);
                has(b"ACTION=change") && has(b"SUBSYSTEM=mem")
            });
            assert!(seen, "no uevent within 2 s");
            eprintln!("uevent seen after {:?}", t.elapsed());
        }

        #[test]
        fn opening_the_monitor_needs_no_privileges() {
            // NETLINK_KOBJECT_UEVENT multicast is readable by anyone.
            let m = Monitor::open().expect("netlink uevent socket");
            assert!(!m.wait(Duration::from_millis(20), |_| false));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valve_interfaces_are_recognised() {
        let hid = "{4d1e55b2-f16f-11cf-88cb-001111000030}";
        assert!(is_valve_interface(&format!(r"\\?\HID#VID_28DE&PID_1304&MI_02#8&2c0f1b2&0&0000#{hid}")));
        assert!(is_valve_interface(&format!(r"\\?\hid#vid_28de&pid_1302&mi_00#7&1a&0&0000#{hid}")));
        assert!(is_valve_interface(&format!(
            r"\\?\HID#{{00001812-0000-1000-8000-00805f9b34fb}}_Dev_VID&0228de_PID&1303_REV&0001_d3a1b2c4e5f6#9&1&0&0000#{hid}"
        )));
        assert!(is_valve_interface(&format!(r"\\?\HID#{{00001124-0000-1000-8000-00805f9b34fb}}_VID&000228de_PID&1106#a&2&0&0000#{hid}")));
        assert!(!is_valve_interface(&format!(r"\\?\HID#VID_046D&PID_C52B&MI_01#8&1&0&0000#{hid}")));
        assert!(!is_valve_interface(&format!(r"\\?\HID#VID_045E&PID_028E#28de#{hid}")), "28DE elsewhere is not the vendor");
        assert!(!is_valve_interface(&format!(r"\\?\HID#ConvertedDevice&Col01#5&28de&0&0000#{hid}")));
    }

    fn kernel(action: &str, subsystem: &str, devpath: &str) -> Vec<u8> {
        format!("{action}@{devpath}\0ACTION={action}\0DEVPATH={devpath}\0SUBSYSTEM={subsystem}\0SEQNUM=4711\0").into_bytes()
    }

    fn udev(action: &str, subsystem: &str, devpath: &str) -> Vec<u8> {
        // "libudev\0", magic, header size and offsets (binary, with NULs), then the properties.
        let mut v = b"libudev\0\xfe\xed\xca\xfe\x28\0\0\0\x28\0\0\0\x60\0\0\0".to_vec();
        v.extend(format!("ACTION={action}\0DEVPATH={devpath}\0SUBSYSTEM={subsystem}\0DEVNAME=/dev/hidraw3\0").bytes());
        v
    }

    #[test]
    fn valve_hidraw_arrivals_are_recognised() {
        let usb = "/devices/pci0000:00/0000:00:14.0/usb1/1-2/1-2:1.2/0003:28DE:1304.0005/hidraw/hidraw3";
        let bt = "/devices/virtual/misc/uhid/0005:28DE:1106.0007/hidraw/hidraw4";
        for msg in [kernel("add", "hidraw", usb), udev("add", "hidraw", usb), kernel("add", "hidraw", bt)] {
            assert!(is_valve_hidraw_added(&msg), "{}", String::from_utf8_lossy(&msg));
        }
        let other = "/devices/pci0000:00/0000:00:14.0/usb1/1-3/1-3:1.0/0003:046D:C52B.0002/hidraw/hidraw1";
        let parent = "/devices/pci0000:00/0000:00:14.0/usb1/1-2/1-2:1.2/0003:28DE:1304.0005";
        for msg in [
            kernel("remove", "hidraw", usb),
            udev("bind", "hidraw", usb),
            kernel("add", "hidraw", other),
            kernel("add", "hid", parent),
            kernel("add", "input", &format!("{parent}/input/input12")),
        ] {
            assert!(!is_valve_hidraw_added(&msg), "{}", String::from_utf8_lossy(&msg));
        }
    }

    #[test]
    fn discovery_waits_long_only_when_notifications_work() {
        let now = Instant::now();
        assert_eq!(discovery_wait(false, None, now), Duration::from_secs(1), "no notifications: poll as before");
        assert_eq!(discovery_wait(true, None, now), Duration::from_secs(10));
        let just = now - Duration::from_secs(2);
        assert_eq!(discovery_wait(true, Some(just), now), Duration::from_millis(500), "just after an arrival");
        let old = now - Duration::from_secs(6);
        assert_eq!(discovery_wait(true, Some(old), now), Duration::from_secs(10));
    }

    #[test]
    fn a_wait_without_notifications_times_out() {
        let a = Arrivals { #[cfg(windows)] win: None, #[cfg(target_os = "linux")] linux: None };
        assert!(!a.watching());
        let t = Instant::now();
        assert!(!a.wait(Duration::from_millis(30)));
        assert!(t.elapsed() >= Duration::from_millis(25));
    }

    /// Registers for real (no device needed) and checks that a wait with nothing arriving times
    /// out on time.
    #[cfg(windows)]
    #[test]
    fn windows_notifications_register() {
        let a = Arrivals::start();
        assert!(a.watching());
        a.clear();
        let t = Instant::now();
        assert!(!a.wait(Duration::from_millis(50)));
        assert!(t.elapsed() < Duration::from_millis(500));
    }
}
