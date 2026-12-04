//! System: the tray icon, start with Windows, close-to-tray, one running copy, a clean exit,
//! and low-battery / connection notices. Settings backup lives in `backup.rs`.
//!
//! - **Tray** (always shown): left click opens the window; the menu has Open Studio, the profile
//!   list (switches profile), Game mode (off, or on again for the most recent game), Pause
//!   remaps (the same switch as "Send remaps to Windows" on the Controller page: key/mouse
//!   output only, the virtual controller keeps working) and Quit. The tooltip shows the
//!   controller's battery.
//! - **Start with Windows**: the HKCU `Software\Microsoft\Windows\CurrentVersion\Run` value
//!   [`RUN_VALUE`] holds `"<this exe>" --minimized` (Linux: the same command in an XDG autostart
//!   entry). The registry is the truth (no copy in a file).
//!   With "Start minimised to the tray" on, a launch with `--minimized` stays in the tray;
//!   opening the Studio yourself always shows the window. The main window is created hidden
//!   (`tauri.conf.json` visible: false) and [`setup`] shows it, so there is no flash.
//! - **Close to tray** (default on, remaps only work while the Studio runs): closing the window
//!   hides it (and its web view, so the 3D view stops drawing). Quit is in the tray menu.
//! - **One copy**: a second start (e.g. from the Start menu while it sits in the tray) signals the
//!   first one (a named event; Linux: an abstract socket), which shows its window, and exits.
//! - **Clean exit**: on `RunEvent::Exit` the reader thread is asked to stop ([`Shutdown`]); it
//!   returns from its loop, which releases held keys/mouse buttons and unplugs the virtual pad.
//! - **Notices**: a background thread (4 Hz) looks at when the last frame and battery
//!   report came and emits `system-notice` (`{kind, text}`) for the UI's toast, each only when
//!   its state changes: battery at 20% and 10% (once per level, re-armed after charging),
//!   connection lost (after it stays lost for a few seconds) and back. The same thread keeps
//!   the tray tooltip and Pause tick current, touching the tray only when they change.
//!
//! Settings: `<config dir>/system.json` ([`SystemSettings`]).

use crate::reader::PcOutput;
use crate::settings::SettingsFile;
use crate::store::JsonStore;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Listener, Manager, RunEvent, WindowEvent};
use triton_hid::device::Transport;

/// Name of the value under HKCU\...\Run.
pub const RUN_VALUE: &str = "Steam Controller Studio";
/// Command-line flag the Run entry passes.
pub const MINIMIZED_FLAG: &str = "--minimized";
/// Event the UI shows as a toast.
pub const NOTICE_EVENT: &str = "system-notice";
/// Sent when the tray changes "Send remaps to Windows" (payload: bool, true = sending).
pub const PC_OUTPUT_EVENT: &str = "pc-output-changed";
const MAIN: &str = "main";

crate::store::with_defaults! {
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SystemSettings {
    /// Stay in the tray when started with Windows (`--minimized`).
    pub start_minimized: bool = true,
    /// Closing the window hides it to the tray instead of quitting.
    pub close_to_tray: bool = true,
    /// Low-battery and connection toasts.
    pub notices: bool = true,
    /// Steam + this button (`ingame::COMBO_BUTTONS`) brings the Studio to the front to remap the
    /// game in Game mode; None = off.
    pub in_game_button: Option<String> = Some(super::ingame::DEFAULT_COMBO.into()),
}
}

/// What the Settings page shows.
#[derive(Debug, Clone, Serialize)]
pub struct SystemView {
    #[serde(flatten)]
    settings: SystemSettings,
    /// The Run entry exists and points at this exe.
    autostart: bool,
    /// The Run entry exists but points at another copy of the Studio.
    autostart_elsewhere: Option<String>,
    backups_dir: Option<String>,
}

pub struct System {
    store: JsonStore<SystemSettings>,
    live: Mutex<Live>,
    tray: Mutex<Option<TrayParts>>,
}

#[derive(Default)]
struct Live {
    last_frame: Option<Instant>,
    transport: Option<Transport>,
    /// (percent, charging) from the last 0x43 report.
    battery: Option<(u8, bool)>,
}

struct TrayParts {
    icon: TrayIcon,
    profiles_menu: Submenu<tauri::Wry>,
    profiles: Vec<CheckMenuItem<tauri::Wry>>,
    pause: CheckMenuItem<tauri::Wry>,
    /// Ticked while Game mode is on; clicking toggles it.
    game: CheckMenuItem<tauri::Wry>,
    /// What the tooltip shows now (its last part is also the Pause tick).
    tip: Tip,
}

/// The arguments of `tooltip()`: connected, battery (percent, charging), remaps paused.
type Tip = (bool, Option<(u8, bool)>, bool);

mod autostart;
mod notices;
mod shutdown;
mod tray;
pub use autostart::*;
pub use notices::*;
pub use shutdown::*;
pub use tray::*;

/// The app, once it is set up: a second start shows this copy's window.
static SHOW: Mutex<Option<AppHandle>> = Mutex::new(None);

/// A second start signalled this copy (the single-instance watcher thread calls this).
fn second_start() {
    if let Some(app) = SHOW.lock().unwrap().clone() {
        show_main(&app);
    }
}

/// Call first thing in `main`. Returns false when another copy is running (it has been told to
/// show its window; this one should exit).
pub fn claim_single_instance() -> bool {
    // After "restart" (restore), the old copy may still be closing: wait for it.
    let wait = std::env::var_os("SCS_RESTARTED").is_some();
    // SAFETY: called first thing in main, before any other thread exists.
    unsafe { std::env::remove_var("SCS_RESTARTED") };
    single_instance::claim(if wait { Duration::from_secs(8) } else { Duration::ZERO })
}

#[cfg_attr(not(windows), path = "single_instance_linux.rs")]
mod single_instance;

/// The real HKCU Run key (Linux: the XDG autostart entry). Tests never touch it.
#[cfg_attr(not(windows), path = "run_key_linux.rs")]
mod run_key;

/// Called from `features::setup_all`. Shows the main window (unless starting in the tray),
/// builds the tray and starts the notices thread.
pub fn setup(app: &AppHandle) -> anyhow::Result<()> {
    app.manage(Shutdown::default());
    let store = JsonStore::<SystemSettings>::open(app, "system")?;
    let settings = store.get();
    super::ingame::set_combo(app, settings.in_game_button.as_deref());
    app.manage(System { store, live: Mutex::new(Live::default()), tray: Mutex::new(None) });
    *SHOW.lock().unwrap() = Some(app.clone());

    let tray_ok = match build_tray(app) {
        Ok(()) => true,
        Err(e) => {
            eprintln!("system: no tray icon: {e:#}");
            false
        }
    };
    let launched_minimized = std::env::args().any(|a| a == MINIMIZED_FLAG);
    if !(tray_ok && launched_minimized && settings.start_minimized) {
        show_main(app);
    } else if let Some(w) = app.get_webview_window(MAIN) {
        // Started in the tray: keep the page from drawing until it's opened.
        let _ = AsRef::<tauri::Webview>::as_ref(&w).hide();
        main_hidden(app);
    }

    if let Some(w) = app.get_webview_window(MAIN) {
        let handle = app.clone();
        let win = w.clone();
        w.on_window_event(move |e| {
            // Gone from the front while it had a game's controller: hand it back.
            if let WindowEvent::Focused(false) = e {
                super::ingame::focus_lost(&handle);
            }
            if let WindowEvent::CloseRequested { api, .. } = e {
                let sys = handle.state::<System>();
                let to_tray = sys.store.with(|s| s.close_to_tray) && sys.tray.lock().unwrap().is_some();
                if to_tray {
                    api.prevent_close();
                    let _ = win.hide();
                    let _ = AsRef::<tauri::Webview>::as_ref(&win).hide();
                    main_hidden(&handle);
                }
            }
        });
    }

    let handle = app.clone();
    app.listen_any(super::profiles::EVENT, move |_| refresh_profiles(&handle));

    let handle = app.clone();
    std::thread::Builder::new().name("system".into()).spawn(move || watch(handle))?;
    Ok(())
}

pub fn on_frame(app: &AppHandle, f: &super::Frame) {
    let Some(sys) = app.try_state::<System>() else { return };
    let mut l = sys.live.lock().unwrap();
    l.last_frame = Some(Instant::now());
    l.transport = Some(f.transport);
}

pub fn on_report(app: &AppHandle, r: &[u8]) {
    let Some(b) = super::diagnostics::parse_battery(r) else { return };
    // 0 = "resetting": the level isn't real yet.
    if b.charge_state == 0 {
        return;
    }
    let Some(sys) = app.try_state::<System>() else { return };
    // 2 = charging, 3 = checking charger, 4 = full (on the charger).
    sys.live.lock().unwrap().battery = Some((b.level_percent, matches!(b.charge_state, 2..=4)));
}

/// The main window went to the tray: the reader stops streaming axes to it and the 3D view's
/// pose tracking stops (the page turns it back on when it is visible again).
fn main_hidden(app: &AppHandle) {
    crate::reader::set_main_visible(false);
    // Nobody can finish a remap or macro edit in a hidden window: never leave output paused.
    app.state::<PcOutput>().resume();
    // Nor remap a game from it: the game gets its controller back.
    super::ingame::focus_lost(app);
    super::pose::set_pose_tracking(app.clone(), false);
}

/// Hides the main window to the tray (as closing it does).
pub fn hide_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.hide();
        let _ = AsRef::<tauri::Webview>::as_ref(&w).hide();
    }
    main_hidden(app);
}

/// Shows (and focuses) the main window and its page.
pub fn show_main(app: &AppHandle) {
    crate::reader::set_main_visible(true);
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = AsRef::<tauri::Webview>::as_ref(&w).show();
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

pub(crate) fn notice(app: &AppHandle, kind: &'static str, text: String) {
    let _ = app.emit(NOTICE_EVENT, serde_json::json!({ "kind": kind, "text": text }));
}

/// The notices thread (4 Hz): connection/battery notices, tray tooltip and Pause tick. A tick
/// where nothing changed takes two short locks and builds no text.
fn watch(app: AppHandle) {
    let sys = app.state::<System>();
    let pc = app.state::<PcOutput>();
    let mut battery = BatteryWatch::default();
    let mut link = LinkWatch::default();
    let mut last_battery = None;
    let mut cable = CableWatch::default();
    loop {
        std::thread::sleep(Duration::from_millis(250));
        if shutting_down(&app) {
            return;
        }
        let now = Instant::now();
        let (connected, transport, batt) = {
            let l = sys.live.lock().unwrap();
            (l.last_frame.is_some_and(|t| now - t < Duration::from_secs(1)), l.transport, l.battery)
        };
        let on = sys.store.with(|s| s.notices);
        match link.update(now, connected) {
            Some(LinkNotice::Lost) if on => notice(&app, "connection", "Controller disconnected or asleep. Remaps resume when it's back.".into()),
            Some(LinkNotice::Back) if on => {
                let how = transport.map(|t| format!(" ({})", transport_name(t))).unwrap_or_default();
                notice(&app, "connection", format!("Controller reconnected{how}."))
            }
            _ => {}
        }
        if connected && batt != last_battery {
            last_battery = batt;
            if let Some((p, charging)) = batt
                && let Some(level) = battery.update(p, charging)
                    && on {
                        let text = if level <= 10 {
                            format!("Controller battery at {p}%. Plug it in soon.")
                        } else {
                            format!("Controller battery low ({p}%).")
                        };
                        notice(&app, "battery", text);
                    }
        }

        if connected && cable.update(batt.is_some_and(|(_, c)| c), transport) && on {
            notice(&app, "connection", CableWatch::TEXT.into());
        }

        let paused = !pc.enabled.load(Ordering::Relaxed);
        let tip: Tip = (connected, batt.filter(|_| connected), paused);
        if let Some(t) = sys.tray.lock().unwrap().as_mut().filter(|t| t.tip != tip) {
            let _ = t.icon.set_tooltip(Some(&tooltip(tip.0, tip.1, tip.2)));
            let _ = t.pause.set_checked(paused);
            t.tip = tip;
        }
    }
}

fn view(app: &AppHandle) -> SystemView {
    let settings = app.state::<System>().store.get();
    let exe = this_exe().ok();
    let entry = run_key::get();
    let (autostart, elsewhere) = match (&entry, &exe) {
        (Some(v), Some(exe)) if same_path(&run_target(v), exe) => (true, None),
        (Some(v), _) => (false, Some(run_target(v))),
        (None, _) => (false, None),
    };
    let backups_dir = super::backup::backups_dir(app).ok().map(|p| p.display().to_string());
    SystemView { settings, autostart, autostart_elsewhere: elsewhere, backups_dir }
}

#[tauri::command]
pub fn get_system_settings(app: AppHandle) -> SystemView {
    view(&app)
}

#[tauri::command]
pub fn set_system_settings(app: AppHandle, mut settings: SystemSettings) -> SystemView {
    settings.in_game_button = settings.in_game_button.filter(|b| super::ingame::COMBO_BUTTONS.contains(&b.as_str()));
    super::ingame::set_combo(&app, settings.in_game_button.as_deref());
    app.state::<System>().store.update(|s| *s = settings);
    view(&app)
}

/// Adds or removes the HKCU Run entry for this exe.
#[tauri::command]
pub fn set_autostart(app: AppHandle, enabled: bool) -> Result<SystemView, String> {
    let r = if enabled {
        this_exe().map_err(anyhow::Error::from).and_then(|exe| run_key::set(Some(&run_command(&exe))))
    } else {
        run_key::set(None)
    };
    r.map_err(|e| format!("{e:#}"))?;
    Ok(view(&app))
}

/// Restarts the Studio (after a restore). Shuts down cleanly first (see [`on_run_event`]).
#[tauri::command]
pub fn restart_studio(app: AppHandle) {
    // SAFETY: set before the restart spawns the new copy, which waits for this one to go.
    unsafe { std::env::set_var("SCS_RESTARTED", "1") };
    app.request_restart();
}

#[cfg(test)]
mod tests;
