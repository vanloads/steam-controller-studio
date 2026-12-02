//! Operating-system shortcuts that a remap output or a radial-menu slice can trigger:
//!
//! - `Sys:<Name>`: a system action (snap / maximise / close a window, virtual desktops, lock,
//!   screenshot, media keys, open a terminal / file manager / browser / settings / calculator),
//!   each with a Windows and a Linux (GNOME / KDE) implementation,
//! - `Url:<http(s) url>`: opens a website in the default browser,
//! - `Run:<program>` or `Run:["<program>", "<arg>", ...]`: starts a program directly (never
//!   through a shell); the arguments are stored as a list.
//!
//! Parsing, validation and the per-OS plan ([`plan`]) are pure and tested on every OS; only
//! [`run`] touches the system. It always runs on its own thread (key chords hold for a moment,
//! launches may block), never on the reader thread. Callers check the "Send key & mouse
//! remaps" switch and pause first. Nothing here reads which program is in front. Also owns
//! the favourite websites the pickers offer (`web_favourites.json`).
//!
//! Key chords are sent through `vpad::kbm` (SendInput on Windows, the uinput keyboard on
//! Linux). Linux shortcuts follow the GNOME 48 and KDE Plasma 6 defaults (see [`plan`]); other
//! desktops get GNOME's. Not checked on a real GNOME / KDE session: the key events themselves are
//! verified by reading the uinput device back.

use serde::Serialize;
use std::time::Duration;

/// How long a shortcut's keys are held (games and shells poll; a 0 ms tap can be missed).
pub const HOLD: Duration = Duration::from_millis(40);
pub const MAX_URL: usize = 2048;
pub const MAX_ARG: usize = 1024;
pub const MAX_ARGS: usize = 16;

// ---------- System actions ----------

macro_rules! sys_actions {
    ($($name:ident: $label:literal, $icon:literal, $group:literal;)*) => {
        /// A system action (`Sys:<Name>`).
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Sys { $($name),* }
        impl Sys {
            pub const ALL: &[Sys] = &[$(Sys::$name),*];
            pub fn name(self) -> &'static str {
                match self { $(Sys::$name => stringify!($name)),* }
            }
            pub fn from_name(n: &str) -> Option<Sys> {
                match n { $(stringify!($name) => Some(Sys::$name),)* _ => None }
            }
            /// Words for the UI: (label, Material Symbols icon, group).
            fn words(self) -> (&'static str, &'static str, &'static str) {
                match self { $(Sys::$name => ($label, $icon, $group)),* }
            }
        }
    };
}

// Name (the id is `Sys:<Name>`): label, icon, group ("window", "session", "media" or "launch").
sys_actions! {
    SnapLeft: "Snap window left", "left_panel_open", "window";
    SnapRight: "Snap window right", "right_panel_open", "window";
    Maximize: "Maximise window", "open_in_full", "window";
    Minimize: "Minimise window", "minimize", "window";
    Restore: "Restore window", "close_fullscreen", "window";
    CloseWindow: "Close window", "close", "window";
    ShowDesktop: "Show the desktop", "desktop_windows", "window";
    Overview: "All windows", "view_cozy", "window";
    SwitchWindow: "Switch window", "swap_horiz", "window";
    NextDesktop: "Next desktop", "arrow_forward", "window";
    PrevDesktop: "Previous desktop", "arrow_back", "window";
    Lock: "Lock the screen", "lock", "session";
    Screenshot: "Screenshot", "screenshot_monitor", "session";
    ScreenshotRegion: "Screenshot of an area", "screenshot_region", "session";
    Emoji: "Emoji panel", "mood", "session";
    Clipboard: "Clipboard history", "content_paste", "session";
    VolumeUp: "Volume up", "volume_up", "media";
    VolumeDown: "Volume down", "volume_down", "media";
    Mute: "Mute", "volume_off", "media";
    PlayPause: "Play / pause", "play_pause", "media";
    NextTrack: "Next track", "skip_next", "media";
    PrevTrack: "Previous track", "skip_previous", "media";
    Terminal: "Open a terminal", "terminal", "launch";
    Files: "Open the file manager", "folder_open", "launch";
    Browser: "Open the web browser", "public", "launch";
    Settings: "Open settings", "settings", "launch";
    Calculator: "Open the calculator", "calculate", "launch";
}

/// Which operating system a plan is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Windows,
    Linux(Desktop),
}

/// Linux desktop, from `XDG_CURRENT_DESKTOP`. Shortcuts differ between them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Desktop {
    Gnome,
    Kde,
    /// Anything else: GNOME's shortcuts are used (most GTK desktops share them). ASSUMED.
    Other,
}

impl Desktop {
    /// `XDG_CURRENT_DESKTOP` is a colon-separated list ("ubuntu:GNOME", "KDE").
    pub fn from_xdg(v: Option<&str>) -> Desktop {
        let v = v.unwrap_or("").to_ascii_lowercase();
        let has = |n: &str| v.split(':').any(|p| p == n);
        if has("kde") {
            Desktop::Kde
        } else if has("gnome") {
            Desktop::Gnome
        } else {
            Desktop::Other
        }
    }
}

impl Os {
    /// The OS (and desktop) this process runs on.
    pub fn current() -> Os {
        if cfg!(windows) {
            Os::Windows
        } else {
            Os::Linux(Desktop::from_xdg(std::env::var("XDG_CURRENT_DESKTOP").ok().as_deref()))
        }
    }
}

/// Window operations Windows does through the window itself (its key shortcut depends on the
/// window's state: Win+Down restores a maximised window but minimises a normal one).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WinOp {
    Minimize,
    Restore,
}

/// What to do for a system action on one OS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// Press these keys (`KeyboardEvent.code` names) in order, hold briefly, release in reverse.
    Keys(&'static [&'static str]),
    /// Windows: minimise / restore the window in front.
    Window(WinOp),
    /// Lock the session (Windows `LockWorkStation`, Linux `loginctl lock-session`).
    Lock,
    /// Start the first of these programs that exists (each an argv list; no shell).
    Launch(Vec<Vec<String>>),
    /// Windows: open a URI with its registered handler (`ms-settings:`).
    Open(String),
    /// Start the default web browser with no page.
    Browser,
}

/// argv lists from string slices.
fn argvs(list: &[&[&str]]) -> Vec<Vec<String>> {
    list.iter().map(|a| a.iter().map(|s| s.to_string()).collect()).collect()
}

/// `$VAR` split on whitespace (e.g. `TERMINAL="kitty -1"`), if set and not empty.
fn env_argv(env: &dyn Fn(&str) -> Option<String>, var: &str) -> Option<Vec<String>> {
    let v = env(var)?;
    let a: Vec<String> = v.split_whitespace().map(str::to_owned).collect();
    (!a.is_empty()).then_some(a)
}

/// The plan for `a` on `os`, or None when that OS has no equivalent (hidden in the UI).
/// `env` reads environment variables (`TERMINAL`, `HOME`, `BROWSER`); tests pass a fake.
pub fn plan(a: Sys, os: Os, env: &dyn Fn(&str) -> Option<String>) -> Option<Plan> {
    use Sys::*;
    let keys = |k: &'static [&'static str]| Some(Plan::Keys(k));
    let launch = |list: &[&[&str]]| Some(Plan::Launch(argvs(list)));
    let same = |p: Option<Plan>| [p.clone(), p.clone(), p];
    // Per action: Windows, GNOME (and other desktops), KDE.
    let [windows, gnome, kde] = match a {
        VolumeUp => same(keys(&["AudioVolumeUp"])),
        VolumeDown => same(keys(&["AudioVolumeDown"])),
        Mute => same(keys(&["AudioVolumeMute"])),
        PlayPause => same(keys(&["MediaPlayPause"])),
        NextTrack => same(keys(&["MediaTrackNext"])),
        PrevTrack => same(keys(&["MediaTrackPrevious"])),
        Lock => same(Some(Plan::Lock)),
        Browser => same(Some(Plan::Browser)),
        CloseWindow => same(keys(&["AltLeft", "F4"])),
        SwitchWindow => same(keys(&["AltLeft", "Tab"])),
        SnapLeft => same(keys(&["MetaLeft", "ArrowLeft"])),
        SnapRight => same(keys(&["MetaLeft", "ArrowRight"])),
        // Linux: KDE's Peek at Desktop; Ubuntu binds it, plain GNOME leaves it unset.
        ShowDesktop => same(keys(&["MetaLeft", "KeyD"])),
        // KDE: Meta+Up/Down tile to the top / bottom half; Meta+PgUp / PgDn (un)maximise
        // and minimise. Its maximise is a toggle; it has no separate "restore" shortcut.
        Maximize => [keys(&["MetaLeft", "ArrowUp"]), keys(&["MetaLeft", "ArrowUp"]), keys(&["MetaLeft", "PageUp"])],
        Minimize => [Some(Plan::Window(WinOp::Minimize)), keys(&["MetaLeft", "KeyH"]), keys(&["MetaLeft", "PageDown"])],
        Restore => [Some(Plan::Window(WinOp::Restore)), keys(&["MetaLeft", "ArrowDown"]), None],
        Overview => [keys(&["MetaLeft", "Tab"]), keys(&["MetaLeft"]), keys(&["MetaLeft", "KeyW"])],
        NextDesktop => [keys(&["MetaLeft", "ControlLeft", "ArrowRight"]), keys(&["MetaLeft", "PageDown"]), keys(&["ControlLeft", "MetaLeft", "ArrowRight"])],
        PrevDesktop => [keys(&["MetaLeft", "ControlLeft", "ArrowLeft"]), keys(&["MetaLeft", "PageUp"]), keys(&["ControlLeft", "MetaLeft", "ArrowLeft"])],
        // Windows: Win+PrtScn saves the whole screen to Pictures\Screenshots; Win+Shift+S is the
        // Snipping Tool's region capture. Linux: Shift+Print is the whole screen (GNOME saves it
        // at once, KDE opens Spectacle with it).
        Screenshot => [keys(&["MetaLeft", "PrintScreen"]), keys(&["ShiftLeft", "PrintScreen"]), keys(&["ShiftLeft", "PrintScreen"])],
        ScreenshotRegion => [keys(&["MetaLeft", "ShiftLeft", "KeyS"]), keys(&["PrintScreen"]), keys(&["MetaLeft", "ShiftLeft", "KeyS"])],
        // GNOME has no emoji or clipboard-history panel of its own.
        Emoji => [keys(&["MetaLeft", "Period"]), None, keys(&["MetaLeft", "Period"])],
        Clipboard => [keys(&["MetaLeft", "KeyV"]), None, keys(&["MetaLeft", "KeyV"])],
        Terminal => {
            // Linux: `$TERMINAL` first.
            let linux = |rest: &[&[&str]]| Some(Plan::Launch(env_argv(env, "TERMINAL").into_iter().chain(argvs(rest)).collect()));
            [
                // Windows Terminal, else the classic console.
                launch(&[&["wt.exe"], &["cmd.exe"]]),
                linux(&[&["x-terminal-emulator"], &["gnome-terminal"], &["ptyxis"], &["kgx"], &["konsole"], &["xterm"]]),
                linux(&[&["x-terminal-emulator"], &["konsole"], &["gnome-terminal"], &["ptyxis"], &["kgx"], &["xterm"]]),
            ]
        }
        Files => {
            let home = Some(Plan::Launch(vec![vec!["xdg-open".into(), env("HOME").filter(|h| !h.is_empty()).unwrap_or_else(|| "/".into())]]));
            [launch(&[&["explorer.exe"]]), home.clone(), home]
        }
        Settings => [Some(Plan::Open("ms-settings:".into())), launch(&[&["gnome-control-center"], &["systemsettings"], &["xfce4-settings-manager"]]), launch(&[&["systemsettings"], &["gnome-control-center"]])],
        Calculator => [launch(&[&["calc.exe"]]), launch(&[&["gnome-calculator"], &["kcalc"], &["galculator"], &["xcalc"]]), launch(&[&["kcalc"], &["gnome-calculator"], &["galculator"], &["xcalc"]])],
    };
    match os {
        Os::Windows => windows,
        Os::Linux(Desktop::Kde) => kde,
        Os::Linux(_) => gnome,
    }
}

/// A key name as people know it on this OS ("Win" / "Super", "Ctrl", "←").
fn key_word(code: &str, os: Os) -> String {
    let meta = if os == Os::Windows { "Win" } else { "Super" };
    match code {
        "MetaLeft" | "MetaRight" => meta.into(),
        "ControlLeft" => "Ctrl".into(),
        "ShiftLeft" => "Shift".into(),
        "AltLeft" => "Alt".into(),
        "ArrowLeft" => "Left".into(),
        "ArrowRight" => "Right".into(),
        "ArrowUp" => "Up".into(),
        "ArrowDown" => "Down".into(),
        "PageUp" => "PgUp".into(),
        "PageDown" => "PgDn".into(),
        "PrintScreen" => "PrtScn".into(),
        "Period" => ".".into(),
        c if c.starts_with("Key") && c.len() == 4 => c[3..].into(),
        c => c.into(),
    }
}

/// One system action as the UI lists it.
#[derive(Debug, Clone, Serialize)]
pub struct SysInfo {
    /// Output id, `Sys:<Name>`.
    pub id: String,
    pub label: &'static str,
    pub icon: &'static str,
    /// "window", "session", "media" or "launch".
    pub group: &'static str,
    /// The shortcut it sends, e.g. "Win+Left" (empty for launchers and media keys).
    pub keys: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SysCatalog {
    /// "windows" or "linux".
    pub os: &'static str,
    /// Linux desktop ("gnome", "kde", "other"); None on Windows.
    pub desktop: Option<Desktop>,
    /// Only the actions this OS / desktop has.
    pub actions: Vec<SysInfo>,
}

pub fn catalog_for(os: Os) -> SysCatalog {
    let env = |_: &str| None;
    let actions = Sys::ALL
        .iter()
        .filter_map(|&a| {
            let p = plan(a, os, &env)?;
            let (label, icon, group) = a.words();
            let keys = match p {
                Plan::Keys(k) if group != "media" => k.iter().map(|c| key_word(c, os)).collect::<Vec<_>>().join("+"),
                _ => String::new(),
            };
            Some(SysInfo { id: format!("Sys:{}", a.name()), label, icon, group, keys })
        })
        .collect();
    let (os_name, desktop) = match os {
        Os::Windows => ("windows", None),
        Os::Linux(d) => ("linux", Some(d)),
    };
    SysCatalog { os: os_name, desktop, actions }
}

/// System actions available here, for the remap panel and the radial slice editor.
#[tauri::command]
pub fn system_actions() -> SysCatalog {
    catalog_for(Os::current())
}

// ---------- Website favourites ----------

pub const MAX_FAVOURITES: usize = 12;

/// A favourite website offered in the pickers (`web_favourites.json`).
#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize, Default)]
#[serde(default)]
pub struct Favourite {
    pub name: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize, Default)]
#[serde(default)]
pub struct Favourites {
    pub sites: Vec<Favourite>,
}

impl Favourites {
    /// Drops invalid URLs and duplicates, trims names (default: the host), keeps the first 12.
    pub fn clean(mut self) -> Self {
        let mut seen = Vec::new();
        self.sites.retain_mut(|f| {
            f.url = f.url.trim().to_owned();
            if !valid_url(&f.url) || seen.contains(&f.url) {
                return false;
            }
            seen.push(f.url.clone());
            f.name = f.name.trim().chars().take(40).collect();
            if f.name.is_empty() {
                f.name = f.url.split("://").nth(1).unwrap_or("").split(['/', '?', '#']).next().unwrap_or("").trim_start_matches("www.").to_owned();
            }
            true
        });
        self.sites.truncate(MAX_FAVOURITES);
        self
    }
}

type FavStore = crate::store::JsonStore<Favourites>;

pub fn setup(app: &tauri::AppHandle) -> anyhow::Result<()> {
    use tauri::Manager;
    app.manage(FavStore::open(app, "web_favourites")?);
    Ok(())
}

#[tauri::command]
pub fn get_web_favourites(store: tauri::State<FavStore>) -> Favourites {
    store.get().clean()
}

/// Saves the list (cleaned up and returned).
#[tauri::command]
pub fn set_web_favourites(store: tauri::State<FavStore>, favourites: Favourites) -> Favourites {
    let f = favourites.clean();
    store.update(|v| *v = f.clone());
    f
}

// ---------- Websites and programs ----------

/// True for an `http://` / `https://` URL with a host and no spaces or control characters.
pub fn valid_url(url: &str) -> bool {
    let lower = url.get(..8).unwrap_or(url).to_ascii_lowercase();
    let rest = if lower.starts_with("https://") {
        &url[8..]
    } else if lower.starts_with("http://") {
        &url[7..]
    } else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    url.len() <= MAX_URL
        && !host.is_empty()
        && !host.starts_with('@')
        && !url.chars().any(|c| c.is_whitespace() || c.is_control() || c == '"' || c == '<' || c == '>' || c == '`' || c == '\\')
}

/// A program and its arguments (`Run:`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub path: String,
    pub args: Vec<String>,
}

fn clean_arg(s: &str) -> bool {
    s.len() <= MAX_ARG && !s.chars().any(|c| c.is_control())
}

impl Program {
    /// `Run:` payload: a JSON list `["<program>", "<arg>", ...]`, or a bare program path.
    pub fn parse(v: &str) -> Option<Program> {
        let list: Vec<String> = if v.trim_start().starts_with('[') {
            serde_json::from_str(v).ok()?
        } else {
            vec![v.to_owned()]
        };
        let (path, args) = list.split_first()?;
        let ok = !path.trim().is_empty() && clean_arg(path) && args.len() <= MAX_ARGS && args.iter().all(|a| clean_arg(a));
        ok.then(|| Program { path: path.clone(), args: args.to_vec() })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shortcut {
    Sys(Sys),
    Url(String),
    Run(Program),
}

impl Shortcut {
    /// Parses `Sys:<Name>`, `Url:<url>`, `Run:<program>`; None for anything else or invalid.
    /// A `Sys:` action this OS has no equivalent for still parses (a profile may be shared
    /// between PCs); it does nothing when fired.
    pub fn parse(id: &str) -> Option<Shortcut> {
        if let Some(n) = id.strip_prefix("Sys:") {
            return Sys::from_name(n).map(Shortcut::Sys);
        }
        if let Some(u) = id.strip_prefix("Url:") {
            return valid_url(u).then(|| Shortcut::Url(u.to_owned()));
        }
        if let Some(p) = id.strip_prefix("Run:") {
            return Program::parse(p).map(Shortcut::Run);
        }
        None
    }
}

/// True for a valid `Sys:` / `Url:` / `Run:` output id.
pub fn is_shortcut(id: &str) -> bool {
    Shortcut::parse(id).is_some()
}

// ---------- Running ----------

/// Runs a shortcut on its own thread. The caller has checked that key / mouse output is on.
pub fn run(id: &str) {
    let Some(s) = Shortcut::parse(id) else { return };
    let id = id.to_owned();
    let _ = std::thread::Builder::new().name("shortcut".into()).spawn(move || {
        if let Err(e) = run_blocking(&s) {
            eprintln!("shortcut {id}: {e:#}");
        }
    });
}

fn run_blocking(s: &Shortcut) -> anyhow::Result<()> {
    match s {
        Shortcut::Sys(a) => {
            let env = |k: &str| std::env::var(k).ok();
            match plan(*a, Os::current(), &env) {
                Some(p) => exec(&p),
                None => anyhow::bail!("not available on this system"),
            }
        }
        Shortcut::Url(u) => os::open(u),
        Shortcut::Run(p) => {
            let mut argv = vec![p.path.clone()];
            argv.extend(p.args.iter().cloned());
            spawn_first(&[argv])
        }
    }
}

fn exec(p: &Plan) -> anyhow::Result<()> {
    match p {
        Plan::Keys(codes) => {
            let keys: Vec<_> = codes.iter().filter_map(|c| vpad::kbm::Key::from_code(c)).collect();
            vpad::kbm::chord(&keys, HOLD);
            Ok(())
        }
        Plan::Window(op) => os::window(*op),
        Plan::Lock => os::lock(),
        Plan::Launch(list) => spawn_first(list),
        Plan::Open(uri) => os::open(uri),
        Plan::Browser => os::browser(),
    }
}

/// Starts the first argv in `list` whose program exists. Nothing waits for the program here.
fn spawn_first(list: &[Vec<String>]) -> anyhow::Result<()> {
    let mut last = None;
    for argv in list {
        let Some((prog, args)) = argv.split_first() else { continue };
        let mut c = std::process::Command::new(prog);
        c.args(args).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        // Windows: console programs (cmd.exe) get their own window (CREATE_NEW_CONSOLE).
        #[cfg(windows)]
        if prog.eq_ignore_ascii_case("cmd.exe") {
            std::os::windows::process::CommandExt::creation_flags(&mut c, 0x10);
        }
        match c.spawn() {
            Ok(child) => {
                // Windows: dropping the `Child` closes its handles; the program runs on.
                #[cfg(windows)]
                drop(child);
                // Linux: an exited child stays a zombie until it is waited for, so it goes to
                // the one shared reaper instead of parking a thread per launch in `wait()`.
                #[cfg(not(windows))]
                reaper::adopt(child);
                return Ok(());
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => last = Some(e),
            Err(e) => return Err(anyhow::Error::new(e).context(format!("starting {prog}"))),
        }
    }
    match last {
        Some(e) => Err(anyhow::Error::new(e).context("none of the programs for this is installed")),
        None => anyhow::bail!("nothing to start"),
    }
}

/// Linux: waits for launched programs. One thread, started with the first launch, checks them
/// about once a second (`try_wait`, never blocks) and ends when none are left.
#[cfg(not(windows))]
mod reaper {
    use std::process::Child;
    use std::sync::Mutex;
    use std::time::Duration;

    const EVERY: Duration = Duration::from_secs(1);

    #[derive(Default)]
    pub(super) struct Reaper {
        children: Vec<Child>,
        pub(super) running: bool,
    }

    impl Reaper {
        pub(super) fn push(&mut self, child: Child) {
            self.children.push(child);
        }

        /// Waits for every child that has exited; returns how many are still running.
        pub(super) fn sweep(&mut self) -> usize {
            self.children.retain_mut(|c| matches!(c.try_wait(), Ok(None)));
            self.children.len()
        }
    }

    pub(super) static REAPER: Mutex<Reaper> = Mutex::new(Reaper { children: Vec::new(), running: false });

    pub(super) fn adopt(child: Child) {
        let mut r = REAPER.lock().unwrap();
        r.push(child);
        if r.running {
            return;
        }
        let started = std::thread::Builder::new().name("reaper".into()).spawn(|| loop {
            std::thread::sleep(EVERY);
            let mut r = REAPER.lock().unwrap();
            if r.sweep() == 0 {
                r.running = false;
                return;
            }
        });
        r.running = started.is_ok();
    }
}

#[cfg(windows)]
mod os {
    use super::WinOp;
    use anyhow::{Result, bail};
    use windows::Win32::UI::Shell::{ASSOCF_IS_PROTOCOL, ASSOCSTR_EXECUTABLE, AssocQueryStringW, ShellExecuteW};
    use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetForegroundWindow, SW_MINIMIZE, SW_RESTORE, SW_SHOWNORMAL, ShowWindowAsync};
    use windows::core::{HSTRING, PCWSTR, w};

    /// Opens a URI (`https://...`, `ms-settings:`) with its registered handler. No shell
    /// command line is built: the URI is handed to ShellExecute as the file to open.
    pub fn open(uri: &str) -> Result<()> {
        let r = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(uri), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
        // Values above 32 mean success.
        if r.0 as isize <= 32 {
            bail!("ShellExecute failed ({})", r.0 as isize);
        }
        Ok(())
    }

    /// The default browser's program, started with no page.
    pub fn browser() -> Result<()> {
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let hr = unsafe {
            AssocQueryStringW(ASSOCF_IS_PROTOCOL, ASSOCSTR_EXECUTABLE, w!("https"), PCWSTR::null(), Some(windows::core::PWSTR(buf.as_mut_ptr())), &mut len)
        };
        if hr.is_err() {
            bail!("no default browser is set ({hr:?})");
        }
        let exe = String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(0)]);
        super::spawn_first(&[vec![exe]])
    }

    /// The window in front, unless it is the desktop or the taskbar.
    fn front_window() -> Option<windows::Win32::Foundation::HWND> {
        let h = unsafe { GetForegroundWindow() };
        if h.is_invalid() {
            return None;
        }
        let mut cls = [0u16; 64];
        let n = unsafe { GetClassNameW(h, &mut cls) } as usize;
        let cls = String::from_utf16_lossy(&cls[..n]);
        (!matches!(cls.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd")).then_some(h)
    }

    pub fn window(op: WinOp) -> Result<()> {
        let Some(h) = front_window() else { return Ok(()) };
        let cmd = match op {
            WinOp::Minimize => SW_MINIMIZE,
            WinOp::Restore => SW_RESTORE,
        };
        // Async: never waits on a hung window.
        let _ = unsafe { ShowWindowAsync(h, cmd) };
        Ok(())
    }

    pub fn lock() -> Result<()> {
        // Win+L can't be sent with SendInput (Windows blocks it); this is the documented API.
        unsafe { windows::Win32::System::Shutdown::LockWorkStation() }.map_err(|e| anyhow::anyhow!("LockWorkStation: {e}"))
    }
}

#[cfg(not(windows))]
mod os {
    use super::WinOp;
    use anyhow::{Result, bail};

    /// `xdg-open <uri>`: the URI is one argument, never parsed by a shell.
    pub fn open(uri: &str) -> Result<()> {
        super::spawn_first(&[vec!["xdg-open".into(), uri.into()]])
    }

    /// `$BROWSER`, else the desktop's default browser (`xdg-settings` + `gtk-launch`), else
    /// the Debian alternative, else Firefox.
    pub fn browser() -> Result<()> {
        let env = |k: &str| std::env::var(k).ok();
        let mut list: Vec<Vec<String>> = super::env_argv(&env, "BROWSER").into_iter().collect();
        if let Ok(out) = std::process::Command::new("xdg-settings").args(["get", "default-web-browser"]).output() {
            let id = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            if out.status.success() && id.ends_with(".desktop") && !id.contains('/') {
                list.push(vec!["gtk-launch".into(), id]);
            }
        }
        list.extend([vec!["x-www-browser".into()], vec!["sensible-browser".into()], vec!["firefox".into()]]);
        super::spawn_first(&list)
    }

    pub fn window(_op: WinOp) -> Result<()> {
        bail!("not used on Linux")
    }

    pub fn lock() -> Result<()> {
        super::spawn_first(&[vec!["loginctl".into(), "lock-session".into()], vec!["xdg-screensaver".into(), "lock".into()]])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GNOME: Os = Os::Linux(Desktop::Gnome);
    const KDE: Os = Os::Linux(Desktop::Kde);
    const OTHER: Os = Os::Linux(Desktop::Other);

    fn no_env(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn names_round_trip() {
        for &a in Sys::ALL {
            assert_eq!(Shortcut::parse(&format!("Sys:{}", a.name())), Some(Shortcut::Sys(a)));
        }
        assert_eq!(Sys::ALL.len(), 27);
        assert_eq!(Shortcut::parse("Sys:Nope"), None);
        assert_eq!(Shortcut::parse("Sys:"), None);
        assert_eq!(Shortcut::parse("Key:KeyW"), None);
    }

    #[test]
    fn desktop_from_xdg() {
        assert_eq!(Desktop::from_xdg(Some("ubuntu:GNOME")), Desktop::Gnome);
        assert_eq!(Desktop::from_xdg(Some("GNOME")), Desktop::Gnome);
        assert_eq!(Desktop::from_xdg(Some("KDE")), Desktop::Kde);
        assert_eq!(Desktop::from_xdg(Some("X-Cinnamon")), Desktop::Other);
        assert_eq!(Desktop::from_xdg(None), Desktop::Other);
    }

    /// Every key a plan sends is one `vpad` can send, on Linux too (the uinput device
    /// registers codes 1..=255).
    #[test]
    fn every_planned_key_exists() {
        for os in [Os::Windows, GNOME, KDE, OTHER] {
            for &a in Sys::ALL {
                if let Some(Plan::Keys(keys)) = plan(a, os, &no_env) {
                    assert!(!keys.is_empty());
                    for k in keys {
                        let key = vpad::kbm::Key::from_code(k).unwrap_or_else(|| panic!("{a:?}: {k}"));
                        let code = vpad::kbm::linux_keycode(key).unwrap_or_else(|| panic!("{a:?}: {k} has no Linux code"));
                        assert!((1..=255).contains(&code));
                    }
                }
            }
        }
    }

    #[test]
    fn plans_follow_the_os_and_desktop() {
        let p = |a, os| plan(a, os, &no_env);
        // One column per OS / desktop.
        assert_eq!(p(Sys::NextDesktop, Os::Windows), Some(Plan::Keys(&["MetaLeft", "ControlLeft", "ArrowRight"])));
        assert_eq!(p(Sys::NextDesktop, GNOME), Some(Plan::Keys(&["MetaLeft", "PageDown"])));
        assert_eq!(p(Sys::NextDesktop, KDE), Some(Plan::Keys(&["ControlLeft", "MetaLeft", "ArrowRight"])));
        // Windows minimises / restores through the window itself, and has everything.
        assert_eq!(p(Sys::Minimize, Os::Windows), Some(Plan::Window(WinOp::Minimize)));
        assert_eq!(p(Sys::Restore, Os::Windows), Some(Plan::Window(WinOp::Restore)));
        assert!(Sys::ALL.iter().all(|&a| p(a, Os::Windows).is_some()));
        assert_eq!((p(Sys::Restore, KDE), p(Sys::Emoji, GNOME), p(Sys::Clipboard, GNOME)), (None, None, None));
        // Other desktops use GNOME's column.
        for &a in Sys::ALL {
            assert_eq!(p(a, OTHER), p(a, GNOME), "{a:?}");
        }
    }

    #[test]

    fn linux_terminal_and_files_order() {
        let env = |k: &str| match k {
            "TERMINAL" => Some("kitty --single-instance".to_string()),
            "HOME" => Some("/home/player".to_string()),
            _ => None,
        };
        let Some(Plan::Launch(l)) = plan(Sys::Terminal, GNOME, &env) else { panic!() };
        assert_eq!(l[0], vec!["kitty".to_string(), "--single-instance".to_string()]);
        let names: Vec<&str> = l.iter().map(|a| a[0].as_str()).collect();
        assert_eq!(names, ["kitty", "x-terminal-emulator", "gnome-terminal", "ptyxis", "kgx", "konsole", "xterm"]);
        let Some(Plan::Launch(l)) = plan(Sys::Terminal, KDE, &no_env) else { panic!() };
        assert_eq!(l[0][0], "x-terminal-emulator");
        assert_eq!(l[1][0], "konsole");
        assert_eq!(plan(Sys::Files, GNOME, &env), Some(Plan::Launch(vec![vec!["xdg-open".into(), "/home/player".into()]])));
        assert_eq!(plan(Sys::Files, GNOME, &no_env), Some(Plan::Launch(vec![vec!["xdg-open".into(), "/".into()]])));
    }

    #[test]
    fn catalog_hides_what_an_os_lacks() {
        let w = catalog_for(Os::Windows);
        assert_eq!(w.os, "windows");
        assert_eq!(w.actions.len(), Sys::ALL.len());
        let snap = w.actions.iter().find(|a| a.id == "Sys:SnapLeft").unwrap();
        assert_eq!(snap.keys, "Win+Left");
        assert_eq!(w.actions.iter().find(|a| a.id == "Sys:VolumeUp").unwrap().keys, "");
        let g = catalog_for(GNOME);
        assert!(g.actions.iter().all(|a| a.id != "Sys:Emoji" && a.id != "Sys:Clipboard"));
        assert_eq!(g.actions.iter().find(|a| a.id == "Sys:SnapLeft").unwrap().keys, "Super+Left");
        let k = catalog_for(KDE);
        assert!(k.actions.iter().all(|a| a.id != "Sys:Restore"));
        assert_eq!(k.actions.iter().find(|a| a.id == "Sys:Maximize").unwrap().keys, "Super+PgUp");
        let json = serde_json::to_string(&k).unwrap();
        assert!(json.contains(r#""desktop":"kde""#), "{json}");
    }

    #[test]
    fn urls_are_checked() {
        for ok in ["https://example.com", "http://example.com/a?b=c#d", "HTTPS://Example.com/path", "https://localhost:8080"] {
            assert!(valid_url(ok), "{ok}");
            assert_eq!(Shortcut::parse(&format!("Url:{ok}")), Some(Shortcut::Url(ok.into())));
        }
        for bad in [
            "", "example.com", "ftp://example.com", "file:///C:/Windows", "javascript:alert(1)", "https://", "https:///path",
            "https://exa mple.com", "https://example.com/\n", "https://example.com/\"x", "ms-settings:", "https://@host",
        ] {
            assert!(!valid_url(bad), "{bad:?}");
        }
        assert!(!valid_url(&format!("https://e.com/{}", "a".repeat(MAX_URL))));
    }

    #[test]
    fn programs_parse_as_list_or_path() {
        let p = Program::parse(r#"["C:\\Games\\tool.exe", "--fast", "a b"]"#).unwrap();
        assert_eq!(p.path, r"C:\Games\tool.exe");
        assert_eq!(p.args, vec!["--fast".to_string(), "a b".to_string()]);
        assert_eq!(Shortcut::parse(r#"Run:["C:\\Games\\tool.exe", "--fast", "a b"]"#), Some(Shortcut::Run(p)));
        let bare = Program::parse("/usr/bin/steam").unwrap();
        assert_eq!((bare.path.as_str(), bare.args.len()), ("/usr/bin/steam", 0));
        assert_eq!(Shortcut::parse("Run:/usr/bin/steam"), Some(Shortcut::Run(bare)));
        for bad in ["", "  ", "[]", r#"[""]"#, "[1]", "[not json","a\u{0}b", r#"["x", "a\nb"]"#] {
            assert_eq!(Program::parse(bad), None, "{bad:?}");
        }
        let many = serde_json::to_string(&vec!["x"; MAX_ARGS + 2]).unwrap();
        assert_eq!(Program::parse(&many), None);
        assert!(is_shortcut("Sys:Lock") && is_shortcut("Url:https://a.b") && !is_shortcut("Url:ftp://a.b"));
    }

    #[test]
    fn favourites_are_cleaned() {
        let f = |name: &str, url: &str| Favourite { name: name.into(), url: url.into() };
        let mut sites = vec![f("", " https://www.example.com/a "), f("Docs", "https://docs.example.org"), f("x", "ftp://nope"), f("dup", "https://www.example.com/a")];
        sites.extend((0..20).map(|i| f("", &format!("https://s{i}.example.net"))));
        let c = Favourites { sites }.clean();
        assert_eq!(c.sites.len(), MAX_FAVOURITES);
        assert_eq!(c.sites[0], f("example.com", "https://www.example.com/a"));
        assert_eq!(c.sites[1].name, "Docs");
        assert_eq!(c.sites[2].url, "https://s0.example.net");
        let empty: Favourites = serde_json::from_str("{}").unwrap();
        assert!(empty.clean().sites.is_empty());
    }

    /// The first program that exists is started.
    #[test]
    fn launch_falls_through_missing_programs() {
        let missing = vec!["scs-no-such-program-here".to_string()];
        #[cfg(windows)]
        let ok = vec!["hostname.exe".to_string()];
        #[cfg(not(windows))]
        let ok = vec!["true".to_string()];
        assert!(spawn_first(&[missing.clone(), ok]).is_ok());
        assert!(spawn_first(&[missing]).is_err());
        assert!(spawn_first(&[]).is_err());
    }

    /// A launch returns at once; nothing waits for the program to exit.
    #[test]
    fn launch_does_not_wait_for_the_program() {
        #[cfg(windows)]
        let slow = vec!["ping.exe".to_string(), "-n".into(), "3".into(), "127.0.0.1".into()];
        #[cfg(not(windows))]
        let slow = vec!["sleep".to_string(), "2".into()];
        let t = std::time::Instant::now();
        assert!(spawn_first(&[slow]).is_ok());
        assert!(t.elapsed() < Duration::from_millis(1000), "{:?}", t.elapsed());
    }

    /// Linux: exited programs are waited for (no zombie left), running ones are kept.
    #[cfg(not(windows))]
    #[test]
    fn reaper_waits_for_exited_programs() {
        use std::process::Command;
        let mut r = reaper::Reaper::default();
        let done = Command::new("true").spawn().unwrap();
        let pid = done.id();
        let busy = Command::new("sleep").arg("30").spawn().unwrap();
        let busy_pid = busy.id();
        r.push(done);
        r.push(busy);
        std::thread::sleep(Duration::from_millis(300));
        assert!(std::path::Path::new(&format!("/proc/{pid}")).exists(), "exited but not yet waited for: a zombie");
        assert_eq!(r.sweep(), 1, "the exited one is reaped, the running one kept");
        assert!(!std::path::Path::new(&format!("/proc/{pid}")).exists(), "no zombie left for pid {pid}");
        let _ = Command::new("kill").arg(busy_pid.to_string()).status();
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(r.sweep(), 0);
    }

    /// Linux: the shared reaper thread waits for a launched program, then ends.
    #[cfg(not(windows))]
    #[test]
    fn shared_reaper_ends_when_idle() {
        assert!(spawn_first(&[vec!["true".to_string()]]).is_ok());
        let t = std::time::Instant::now();
        loop {
            let idle = { let r = reaper::REAPER.lock().unwrap(); !r.running };
            if idle { break; }
            assert!(t.elapsed() < Duration::from_secs(8), "reaper still running");
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// Linux: sends the planned chords through the real uinput keyboard and reads them back from
/// its /dev/input/eventN node. Needs write access to /dev/uinput (root or the udev rule);
/// without it the test says so and passes.
#[cfg(all(test, target_os = "linux"))]
mod uinput_tests {
    use super::*;
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    use std::time::Instant;

    const O_NONBLOCK: i32 = 0o4000;
    const EV_KEY: u16 = 1;
    const EV_SYN: u16 = 0;

    fn node() -> Option<std::path::PathBuf> {
        std::fs::read_dir("/sys/class/input").ok()?.flatten().find_map(|e| {
            let n = e.file_name().into_string().ok()?;
            let name = std::fs::read_to_string(e.path().join("device/name")).unwrap_or_default();
            (n.starts_with("event") && name.trim() == "Steam Controller Studio keyboard and mouse")
                .then(|| std::path::PathBuf::from("/dev/input").join(n))
        })
    }

    /// Key events (code, value) read until `want` events arrived or 2 s passed.
    fn read_keys(f: &mut std::fs::File, want: usize) -> Vec<(u16, i32)> {
        let mut out = Vec::new();
        let until = Instant::now() + Duration::from_secs(2);
        let mut buf = [0u8; 24]; // struct input_event on 64-bit: timeval (16), type, code, value
        while out.len() < want && Instant::now() < until {
            match f.read(&mut buf) {
                Ok(24) => {
                    let kind = u16::from_ne_bytes([buf[16], buf[17]]);
                    let code = u16::from_ne_bytes([buf[18], buf[19]]);
                    let value = i32::from_ne_bytes([buf[20], buf[21], buf[22], buf[23]]);
                    if kind == EV_KEY {
                        out.push((code, value));
                    } else {
                        assert_eq!(kind, EV_SYN, "only key and sync events");
                    }
                }
                _ => std::thread::sleep(Duration::from_millis(2)),
            }
        }
        out
    }

    #[test]
    fn linux_shortcut_chords_reach_the_uinput_keyboard() {
        if !vpad::kbm::available() {
            println!("SKIPPED: no write access to /dev/uinput (run as root or install the udev rule)");
            return;
        }
        vpad::kbm::init().unwrap();
        let until = Instant::now() + Duration::from_secs(2);
        let path = loop {
            if let Some(p) = node() {
                break p;
            }
            assert!(Instant::now() < until, "no Studio keyboard device");
            std::thread::sleep(Duration::from_millis(10));
        };
        let mut f = std::fs::OpenOptions::new().read(true).custom_flags(O_NONBLOCK).open(&path).unwrap();
        let env = |_: &str| None;
        // (action, desktop, expected evdev codes in press order)
        let cases: &[(Sys, Desktop, &[u16])] = &[
            (Sys::SnapLeft, Desktop::Gnome, &[125, 105]),           // KEY_LEFTMETA, KEY_LEFT
            (Sys::Maximize, Desktop::Kde, &[125, 104]),             // KEY_LEFTMETA, KEY_PAGEUP
            (Sys::NextDesktop, Desktop::Kde, &[29, 125, 106]),      // KEY_LEFTCTRL, KEY_LEFTMETA, KEY_RIGHT
            (Sys::NextDesktop, Desktop::Gnome, &[125, 109]),        // KEY_LEFTMETA, KEY_PAGEDOWN
            (Sys::Overview, Desktop::Gnome, &[125]),                // Super alone
            (Sys::ScreenshotRegion, Desktop::Gnome, &[99]),         // KEY_SYSRQ (Print)
            (Sys::ScreenshotRegion, Desktop::Kde, &[125, 42, 31]),  // Meta+Shift+S
            (Sys::SwitchWindow, Desktop::Kde, &[56, 15]),           // KEY_LEFTALT, KEY_TAB
            (Sys::CloseWindow, Desktop::Gnome, &[56, 62]),          // Alt+F4
            (Sys::VolumeUp, Desktop::Gnome, &[115]),                // KEY_VOLUMEUP
            (Sys::Mute, Desktop::Kde, &[113]),                      // KEY_MUTE
            (Sys::PlayPause, Desktop::Gnome, &[164]),               // KEY_PLAYPAUSE
            (Sys::NextTrack, Desktop::Gnome, &[163]),               // KEY_NEXTSONG
            (Sys::Emoji, Desktop::Kde, &[125, 52]),                 // Meta+.
        ];
        for &(a, de, codes) in cases {
            let p = plan(a, Os::Linux(de), &env).unwrap();
            assert!(matches!(p, Plan::Keys(_)), "{a:?}");
            exec(&p).unwrap();
            let got = read_keys(&mut f, codes.len() * 2);
            let mut want: Vec<(u16, i32)> = codes.iter().map(|&c| (c, 1)).collect();
            want.extend(codes.iter().rev().map(|&c| (c, 0)));
            println!("{a:?} on {de:?}: {got:?}");
            assert_eq!(got, want, "{a:?} on {de:?}");
        }
    }
}
