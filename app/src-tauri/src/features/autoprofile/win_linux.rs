//! Linux: the program in front, its exe path, open windows and waiting for a process to exit.
//!
//! The window in front comes from X11 (`_NET_ACTIVE_WINDOW`, then its `_NET_WM_PID`), through
//! Xlib loaded at run time (`x11-dl`, already used by the window toolkit). On a Wayland desktop
//! this sees the programs that run through XWayland (most games, every Proton / Wine game); a
//! native Wayland window in front reads as "nothing", because Wayland has no portable way to ask.
//! The exe path is `/proc/<pid>/exe`; for a Wine / Proton process (whose exe is the Wine loader)
//! it is the Windows program Wine started, from `/proc/<pid>/cmdline`, with Wine's `Z:` drive
//! turned back into the Linux path. Nothing else about the process is read.

use super::App;
use std::ffi::{CString, c_int, c_long, c_uchar, c_ulong};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use x11_dl::xlib::{self, Display, Xlib};

/// Waits for process `pid` to end, then calls `done`. `still_wanted` is checked once a second
/// so the wait can be given up (Game mode turned off by hand). Polls `/proc/<pid>` once a
/// second until the process is gone (or no longer runs `exe`, so a reused process id isn't
/// followed).
pub fn wait_exit(pid: u32, exe: &str, still_wanted: Box<dyn Fn() -> bool + Send>, done: Box<dyn FnOnce() + Send>) {
    let exe = exe.to_owned();
    let _ = std::thread::Builder::new().name("game-exit".into()).spawn(move || {
        if !still_running(pid, &exe) {
            return;
        }
        loop {
            std::thread::sleep(Duration::from_millis(1000));
            if !still_wanted() {
                break;
            }
            if !still_running(pid, &exe) {
                done();
                break;
            }
        }
    });
}

/// Linux has no per-window elevation that keeps the Studio's input out of a game.
pub fn is_elevated(_pid: u32) -> Option<bool> {
    None
}

/// The process `pid` still runs `exe` (for the tray's "most recent game").
pub fn still_running(pid: u32, exe: &str) -> bool {
    exe_path(pid).is_some_and(|p| p == exe)
}

/// Wine's loader binaries: the real program is in the command line.
fn is_wine_loader(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    matches!(name, "wine" | "wine64" | "wine-preloader" | "wine64-preloader" | "wineserver")
}

/// The program a Wine process runs, from its first command-line argument: `Z:\home\x\game.exe`
/// becomes `/home/x/game.exe`; another drive letter is kept as Wine shows it.
pub fn wine_program(cmdline: &[u8]) -> Option<String> {
    let arg0 = cmdline.split(|&b| b == 0).next()?;
    let s = String::from_utf8_lossy(arg0).trim().to_string();
    let b = s.as_bytes();
    if b.len() < 3 || b[1] != b':' || !(b[2] == b'\\' || b[2] == b'/') || !s.to_lowercase().ends_with(".exe") {
        return None;
    }
    if b[0].eq_ignore_ascii_case(&b'z') {
        Some(s[2..].replace('\\', "/"))
    } else {
        Some(s)
    }
}

fn exe_path(pid: u32) -> Option<String> {
    let link = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    let path = link.to_string_lossy();
    let path = path.strip_suffix(" (deleted)").unwrap_or(&path).to_string();
    if is_wine_loader(&path) {
        let cmd = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
        return wine_program(&cmd);
    }
    Some(path)
}

// ---------------------------------------------------------------- X11

/// Xlib, loaded once (None: no libX11 on this system).
fn xlib() -> Option<&'static Xlib> {
    static LIB: OnceLock<Option<Xlib>> = OnceLock::new();
    LIB.get_or_init(|| Xlib::open().ok()).as_ref()
}

/// One X connection, opened on first use and kept (None: no X server, e.g. a pure Wayland
/// session without XWayland).
struct Conn(*mut Display);
// SAFETY: the display is only used while the mutex is held.
unsafe impl Send for Conn {}
static CONN: Mutex<Option<Conn>> = Mutex::new(None);

unsafe extern "C" fn ignore_errors(_: *mut Display, _: *mut xlib::XErrorEvent) -> c_int {
    0
}

/// Runs `f` with the X connection. Xlib's default error handler exits the process, so X errors
/// (a window closing while it's read) are ignored for the duration.
fn with_x<T>(f: impl FnOnce(&X) -> Option<T>) -> Option<T> {
    let lib = xlib()?;
    let mut conn = CONN.lock().unwrap();
    if conn.is_none() {
        // SAFETY: XOpenDisplay(NULL) opens $DISPLAY; null when there is none.
        let d = unsafe { (lib.XOpenDisplay)(std::ptr::null()) };
        if d.is_null() {
            return None;
        }
        *conn = Some(Conn(d));
    }
    let d = conn.as_ref()?.0;
    // SAFETY: valid display; the old handler is put back before returning.
    let old = unsafe { (lib.XSetErrorHandler)(Some(ignore_errors)) };
    let x = X { lib, d, root: unsafe { (lib.XDefaultRootWindow)(d) } };
    let r = f(&x);
    unsafe {
        (lib.XSync)(d, xlib::False);
        (lib.XSetErrorHandler)(old);
    }
    r
}

struct X {
    lib: &'static Xlib,
    d: *mut Display,
    root: c_ulong,
}

impl X {
    fn atom(&self, name: &str) -> c_ulong {
        let c = CString::new(name).unwrap();
        // SAFETY: valid display and NUL-terminated name.
        unsafe { (self.lib.XInternAtom)(self.d, c.as_ptr(), xlib::False) }
    }

    /// A property as raw items (format 8 = bytes, 32 = `c_long`s). Empty if missing.
    fn prop(&self, win: c_ulong, name: &str) -> (c_int, Vec<u8>) {
        let mut actual_type = 0;
        let mut format = 0;
        let mut n = 0;
        let mut after = 0;
        let mut data: *mut c_uchar = std::ptr::null_mut();
        // SAFETY: out-pointers are valid; `data` is freed below with XFree.
        let ok = unsafe {
            (self.lib.XGetWindowProperty)(
                self.d, win, self.atom(name), 0, 4096, xlib::False, xlib::AnyPropertyType as c_ulong,
                &mut actual_type, &mut format, &mut n, &mut after, &mut data,
            )
        } == xlib::Success as c_int;
        if !ok || data.is_null() {
            return (0, Vec::new());
        }
        let bytes = match format {
            8 => n as usize,
            16 => n as usize * std::mem::size_of::<std::ffi::c_short>(),
            32 => n as usize * std::mem::size_of::<c_long>(),
            _ => 0,
        };
        // SAFETY: Xlib returned `n` items of `format` in `data`.
        let v = unsafe { std::slice::from_raw_parts(data, bytes).to_vec() };
        unsafe { (self.lib.XFree)(data.cast()) };
        (format, v)
    }

    /// A 32-bit-format property's items (window ids, pids, atoms).
    fn longs(&self, win: c_ulong, name: &str) -> Vec<c_ulong> {
        match self.prop(win, name) {
            (32, v) => v.chunks_exact(std::mem::size_of::<c_long>()).map(|c| c_ulong::from_ne_bytes(c.try_into().unwrap())).collect(),
            _ => Vec::new(),
        }
    }

    fn pid(&self, win: c_ulong) -> Option<u32> {
        self.longs(win, "_NET_WM_PID").first().map(|&p| p as u32).filter(|&p| p != 0)
    }

    fn title(&self, win: c_ulong) -> String {
        for name in ["_NET_WM_NAME", "WM_NAME"] {
            if let (8, v) = self.prop(win, name)
                && !v.is_empty() {
                    return String::from_utf8_lossy(&v).into_owned();
                }
        }
        String::new()
    }

    fn active(&self) -> Option<c_ulong> {
        self.longs(self.root, "_NET_ACTIVE_WINDOW").first().copied().filter(|&w| w != 0)
    }
}

fn app_of(x: &X, win: c_ulong, with_title: bool) -> Option<App> {
    let pid = x.pid(win)?;
    let title = if with_title { x.title(win) } else { String::new() };
    Some(App::new(pid, &exe_path(pid)?, &title))
}

/// The program that owns the window in front: pid and exe path only (no window title).
/// This is all the automatic poll reads.
pub fn foreground_exe() -> Option<App> {
    with_x(|x| app_of(x, x.active()?, false))
}

/// The program that owns the window in front, with the window's title ("Add the program in
/// front").
pub fn foreground() -> Option<App> {
    with_x(|x| app_of(x, x.active()?, true))
}

/// Programs with a window in the taskbar (`_NET_CLIENT_LIST`, minus skip-taskbar windows), one
/// entry per exe, sorted by name.
pub fn windowed_apps() -> Vec<App> {
    with_x(|x| {
        let skip = x.atom("_NET_WM_STATE_SKIP_TASKBAR");
        let mut out: Vec<App> = Vec::new();
        for w in x.longs(x.root, "_NET_CLIENT_LIST") {
            if x.longs(w, "_NET_WM_STATE").contains(&skip) {
                continue;
            }
            if let Some(a) = app_of(x, w, true)
                && !a.title.is_empty()
                && !out.iter().any(|o| o.path == a.path) {
                    out.push(a);
                }
        }
        out.sort_by_key(|a| a.name.to_lowercase());
        Some(out)
    })
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wine_program_maps_the_z_drive_back() {
        assert_eq!(wine_program(b"Z:\\home\\u\\Games\\Toy Shire\\ToyShire.exe\0-dx11\0").as_deref(), Some("/home/u/Games/Toy Shire/ToyShire.exe"));
        assert_eq!(wine_program(b"C:\\Program Files\\Game\\game.EXE\0").as_deref(), Some("C:\\Program Files\\Game\\game.EXE"));
        assert_eq!(wine_program(b"/usr/bin/wineserver\0"), None);
        assert_eq!(wine_program(b"C:\\windows\\system32\\explorer\0"), None);
        assert!(is_wine_loader("/opt/proton/files/bin/wine64-preloader"));
        assert!(!is_wine_loader("/usr/bin/winecfg-not"));
    }

    #[test]
    fn own_process_reads_its_exe() {
        let me = std::env::current_exe().unwrap().to_string_lossy().into_owned();
        assert!(still_running(std::process::id(), &me));
        assert!(!still_running(std::process::id(), "/nonexistent"));
    }

    /// Needs an X server with a window open (`cargo test -- --ignored x11` under a desktop).
    #[test]
    #[ignore]
    fn x11_lookup_reads_programs() {
        let apps = windowed_apps();
        for a in &apps {
            assert!(a.pid != 0 && a.path.ends_with(&a.name), "{a:?}");
        }
        eprintln!("{} windowed programs: {:?}; in front: {:?}", apps.len(), apps.iter().map(|a| (&a.name, &a.title)).collect::<Vec<_>>(), foreground().map(|a| a.path));
        // A known window (hex id, e.g. from `xwininfo`): its pid, exe and title are read.
        // For compositors without `_NET_CLIENT_LIST` / a live `_NET_ACTIVE_WINDOW` (WSLg).
        if let Ok(id) = std::env::var("SCS_X11_WINDOW") {
            let win = c_ulong::from_str_radix(id.trim_start_matches("0x"), 16).unwrap();
            let a = with_x(|x| app_of(x, win, true)).expect("window readable");
            eprintln!("window {id}: {a:?}");
            assert!(a.pid != 0 && a.path.starts_with('/') && !a.title.is_empty());
            assert_eq!(with_x(|x| app_of(x, 0x1, true)), None, "a bad window id reads as nothing (no X error exit)");
            return;
        }
        assert!(!apps.is_empty());
    }
}
