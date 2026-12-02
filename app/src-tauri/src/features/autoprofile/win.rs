//! Win32: the program in front, its exe path, open windows and waiting for a process to exit.

use super::App;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW,
    WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GA_ROOTOWNER, GW_OWNER, GWL_EXSTYLE, GetAncestor, GetForegroundWindow, GetWindow,
    GetWindowLongW, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
    WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, PWSTR};

/// A Win32 handle that is closed when dropped.
struct OwnedHandle(HANDLE);

impl OwnedHandle {
    /// Opens the process; `None` if Windows refuses.
    fn open_process(access: windows::Win32::System::Threading::PROCESS_ACCESS_RIGHTS, pid: u32) -> Option<Self> {
        unsafe { OpenProcess(access, false, pid).ok().map(Self) }
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// Waits for process `pid` to end, then calls `done`. `still_wanted` is checked once a second
/// so the wait can be given up (Game mode turned off by hand). Waits on the process handle
/// (`SYNCHRONIZE`) on its own thread. Nothing else about the process is read; the exe path is
/// checked once so a reused process id isn't followed.
pub fn wait_exit(pid: u32, exe: &str, still_wanted: Box<dyn Fn() -> bool + Send>, done: Box<dyn FnOnce() + Send>) {
    let exe = exe.to_owned();
    let _ = std::thread::Builder::new().name("game-exit".into()).spawn(move || unsafe {
        let Some(h) = OwnedHandle::open_process(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, pid) else {
            return; // can't watch (protected process): the user turns it off by hand
        };
        if !still_running(pid, &exe) {
            return;
        }
        loop {
            let r = WaitForSingleObject(h.0, 1000);
            if r == WAIT_OBJECT_0 {
                done();
                break;
            }
            if r != WAIT_TIMEOUT || !still_wanted() {
                break;
            }
        }
    });
}

/// The process runs elevated (as administrator); None if Windows won't say. Reads only the
/// token's elevation flag (`PROCESS_QUERY_LIMITED_INFORMATION` + `TOKEN_QUERY`).
pub fn is_elevated(pid: u32) -> Option<bool> {
    use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
    use windows::Win32::System::Threading::OpenProcessToken;
    unsafe {
        let h = OwnedHandle::open_process(PROCESS_QUERY_LIMITED_INFORMATION, pid)?;
        let mut token = HANDLE::default();
        let opened = OpenProcessToken(h.0, TOKEN_QUERY, &mut token).is_ok();
        drop(h);
        if !opened {
            return None;
        }
        let token = OwnedHandle(token);
        let mut e = TOKEN_ELEVATION::default();
        let mut len = 0u32;
        let ok = GetTokenInformation(
            token.0,
            TokenElevation,
            Some(&mut e as *mut _ as *mut core::ffi::c_void),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        )
        .is_ok();
        drop(token);
        ok.then_some(e.TokenIsElevated != 0)
    }
}

/// The process `pid` still runs `exe` (for the tray's "most recent game").
pub fn still_running(pid: u32, exe: &str) -> bool {
    exe_path(pid).is_some_and(|p| p.eq_ignore_ascii_case(exe))
}

fn exe_path(pid: u32) -> Option<String> {
    unsafe {
        let h = OwnedHandle::open_process(PROCESS_QUERY_LIMITED_INFORMATION, pid)?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h.0, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        drop(h);
        ok.ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

fn title(hwnd: HWND) -> String {
    unsafe {
        let n = GetWindowTextLengthW(hwnd);
        if n <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; n as usize + 1];
        let got = GetWindowTextW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..got.max(0) as usize])
    }
}

fn app_of(hwnd: HWND, with_title: bool) -> Option<App> {
    if hwnd.is_invalid() {
        return None;
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == 0 {
        return None;
    }
    let title = if with_title { title(hwnd) } else { String::new() };
    Some(App::new(pid, &exe_path(pid)?, &title))
}

/// The program that owns the foreground window: pid and exe path only (no window title).
/// This is all the automatic poll reads.
pub fn foreground_exe() -> Option<App> {
    app_of(unsafe { GetForegroundWindow() }, false)
}

/// The program that owns the foreground window, with the window's title ("Add the program in
/// front").
pub fn foreground() -> Option<App> {
    app_of(unsafe { GetForegroundWindow() }, true)
}

unsafe extern "system" fn collect(hwnd: HWND, lp: LPARAM) -> BOOL {
    let list = unsafe { &mut *(lp.0 as *mut Vec<HWND>) };
    list.push(hwnd);
    BOOL(1)
}

/// Programs with a visible, titled top-level window (what Alt+Tab would show, roughly),
/// one entry per exe, sorted by name.
pub fn windowed_apps() -> Vec<App> {
    let mut hwnds: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut hwnds as *mut _ as isize));
    }
    let mut out: Vec<App> = Vec::new();
    for h in hwnds {
        unsafe {
            if !IsWindowVisible(h).as_bool()
                || GetWindowTextLengthW(h) == 0
                || GetWindow(h, GW_OWNER).is_ok_and(|o| !o.is_invalid())
                || GetAncestor(h, GA_ROOTOWNER) != h
                || (GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0) != 0
            {
                continue;
            }
        }
        if let Some(a) = app_of(h, true)
            && !out.iter().any(|x| x.path.eq_ignore_ascii_case(&a.path)) {
                out.push(a);
            }
    }
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}
