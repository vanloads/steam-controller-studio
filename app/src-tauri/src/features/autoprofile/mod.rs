//! Game mode and automatic per-program profiles.
//!
//! **Game mode is manual by default.** Steam + View ([`on_frame`]) reads the exe path of the
//! program in front **once**, at the press. If it is a game (inside a game folder the user
//! chose, or on the "Always a game" list, and not on "Never a game": [`classify`],
//! [`manual_toggle`]), the game changes are laid on the active profile (or that game's preset,
//! `features::games`). Pressing again turns it off: same profile, pads back to normal. While on,
//! only that game's process is watched for exit ([`ExitWatch`], `win::wait_exit`); when it
//! exits, Game mode turns off by itself. Switching windows changes nothing. Steam + RB / LB
//! cycles the running game's presets while on.
//!
//! **The poll** runs only while "Switch automatically" ([`GameMode::auto_switch`]) or the
//! per-program profile rules ([`AutoConfig::enabled`]) need it ([`needs_poll`]); both are off
//! by default, and then there is no thread. Every [`POLL`] it reads which program owns the
//! foreground window. When that program *changes* (and has stayed in front for
//! [`STABLE_POLLS`] polls, so Alt+Tab passing over windows doesn't flip profiles), the first
//! matching [`Rule`] picks the profile; else a game turns Game mode on and a non-game turns it
//! off; else [`AutoConfig::fallback`] says whether to stay or go to a set profile. Nothing
//! happens while the same program stays in front, so a manual switch (Profiles page,
//! Steam + D-pad, a "switch profile" button) is kept until the foreground program changes.
//! The Studio's own windows are ignored.
//!
//! Privacy: only the exe path of the foreground window's process is read (no window titles,
//! files, memory or modules of other programs), only at a Steam + View press or by the opt-in
//! poll. It is compared in memory; nothing about non-game programs is stored, logged or shown
//! (a press on a non-game names it in that one toast). Window titles are read only when the
//! user clicks "Add the program in front" or "Pick from open windows" for a per-program rule.
//!
//! Owns `autoprofile.json` in the app config folder ([`AutoConfig`]; not per profile), the
//! events [`EVENT`] and [`DETECTED_EVENT`], and the file dialogs ([`pick_blocking`]). The
//! decision logic ([`Switcher`], [`matches`], [`classify`]) is pure and unit-tested.

use super::overlay::ToastEvent;
use super::profiles::{self, Profiles, SLOTS};
use super::{games, system};
use crate::store::JsonStore;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};
use triton_hid::buttons::Button;
use triton_hid::commands::Rgbw;

mod rules;
pub use rules::*;

/// The program in front, open windows, waiting for a process to exit (Win32; Linux: X11 + /proc).
#[cfg_attr(not(windows), path = "win_linux.rs")]
pub mod win;

/// Folder / program / file picker (Windows' own dialog; Linux: zenity / kdialog).
#[cfg_attr(not(windows), path = "picker_linux.rs")]
pub mod picker;

#[derive(Debug, Clone, Serialize)]
pub struct LastSwitch {
    /// 0-based profile it switched to (None = a game's settings).
    pub profile: Option<usize>,
    /// Exe file name that caused it ("" for a switch back to the desktop: non-game programs
    /// are never named).
    pub app: String,
    /// The rule's pattern, or None for the "no rule matched" fallback.
    pub rule: Option<String>,
    pub why: Why,
}

/// The game in front, for the "Detected now" line (None = desktop).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DetectedNow {
    /// Exe file name.
    pub name: String,
    /// Exe path (inside a game folder, or on the Always list), for the "Never a game" button.
    pub path: String,
    pub reason: GameReason,
}

pub struct AutoProfile {
    config: JsonStore<AutoConfig>,
    switcher: Mutex<Switcher>,
    last: Mutex<Option<LastSwitch>>,
    /// The current manual activation (for the game's exit).
    watch: Arc<Mutex<ExitWatch>>,
    /// The game Game mode was last turned on for (pid, path, name): the tray and the
    /// Controller page can turn it on again while it still runs. Only ever a game.
    last_game: Mutex<Option<App>>,
    /// The poll thread is running.
    polling: AtomicBool,
    /// Game mode is on for a game that runs as administrator (its exe path); cleared when off.
    admin_game: Mutex<Option<String>>,
}

#[derive(Serialize)]
pub struct AutoView {
    config: AutoConfig,
    last: Option<LastSwitch>,
    now: Option<DetectedNow>,
}

/// Event: the game in front changed (payload: `Option<DetectedNow>`).
pub const DETECTED_EVENT: &str = "gamemode-detected";

fn view(a: &AutoProfile) -> AutoView {
    AutoView { config: a.config.get(), last: a.last.lock().unwrap().clone(), now: a.switcher.lock().unwrap().game_now().cloned() }
}

pub fn setup(app: &AppHandle) -> anyhow::Result<()> {
    let config = JsonStore::at(app.path().app_config_dir()?.join("autoprofile.json"));
    app.manage(AutoProfile {
        config,
        switcher: Mutex::new(Switcher::default()),
        last: Mutex::new(None),
        watch: Default::default(),
        last_game: Mutex::new(None),
        polling: AtomicBool::new(false),
        admin_game: Mutex::new(None),
    });
    ensure_poller(app);
    Ok(())
}

/// Starts the poll thread if per-program rules or Switch automatically need it (it stops by
/// itself when neither does).
fn ensure_poller(app: &AppHandle) {
    let state = app.state::<AutoProfile>();
    if !state.config.with(needs_poll) || state.polling.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    let _ = std::thread::Builder::new().name("autoprofile".into()).spawn(move || run(app));
}

/// The poll thread. While the same program stays in front a poll only reads the foreground
/// exe path and compares it: no settings are copied and nothing is sent.
fn run(app: AppHandle) {
    let own = std::process::id();
    let mut shown: Option<DetectedNow> = None;
    loop {
        std::thread::sleep(POLL);
        let state = app.state::<AutoProfile>();
        if !state.config.with(needs_poll) {
            // Nothing needs the poll any more: forget the program in front and stop.
            state.switcher.lock().unwrap().reset();
            if shown.take().is_some() {
                let _ = app.emit(DETECTED_EVENT, None::<DetectedNow>);
            }
            state.polling.store(false, Ordering::SeqCst);
            // Turned back on in the meantime: keep going.
            if state.config.with(needs_poll) && !state.polling.swap(true, Ordering::SeqCst) {
                continue;
            }
            return;
        }
        let Some(p) = app.try_state::<Profiles>() else { continue };
        // Only the exe path of the foreground window's process (no title).
        let front = win::foreground_exe();
        let (active, in_game) = (p.active(), profiles::in_game(&app));
        let (decision, now) = {
            let mut sw = state.switcher.lock().unwrap();
            let d = state.config.with(|cfg| sw.decide(cfg, front.as_ref(), own, active, in_game));
            (d, (sw.game_now() != shown.as_ref()).then(|| sw.game_now().cloned()))
        };
        if let Some(now) = now {
            let _ = app.emit(DETECTED_EVENT, &now);
            shown = now;
        }
        let (Some((target, why)), Some(front)) = (decision, front) else { continue };
        let last = LastSwitch {
            profile: if let Target::Profile(i) = &target { Some(*i) } else { None },
            // Desktop switches don't name the program (it's not a game).
            app: if matches!(why, Why::Desktop) { String::new() } else { front.name },
            rule: if let Why::Rule(p) = &why { Some(p.clone()) } else { None },
            why,
        };
        match tauri::async_runtime::block_on(profiles::finish(&app, apply(&app, target))) {
            Ok(_) => {
                *state.last.lock().unwrap() = Some(last.clone());
                let _ = app.emit(EVENT, &last);
            }
            Err(e) => eprintln!("autoprofile: switching failed: {e}"),
        }
    }
}

/// Puts `target` in use. Returns the LED colour to show: hand it to `profiles::confirm` on the
/// reader thread (with a click), or to `profiles::finish` anywhere else (through the link).
fn apply(app: &AppHandle, target: Target) -> anyhow::Result<Option<Rgbw>> {
    match target {
        Target::Profile(i) => profiles::switch(app, i),
        Target::Game(exe) => games::apply(app, games::use_for_exe(app, exe.as_deref()).ok_or_else(|| anyhow::anyhow!("games aren't ready"))?),
    }
}

/// What turning Game mode off goes back to: the active profile, without the game on top.
fn desktop(app: &AppHandle) -> Target {
    Target::Profile(app.try_state::<Profiles>().map_or(0, |p| p.active()))
}

/// Game mode settings (folders, Always / Never, Desktop profile).
pub fn game_config(app: &AppHandle) -> GameMode {
    app.try_state::<AutoProfile>().map(|s| s.config.with(|c| c.game.clone())).unwrap_or_default()
}

/// A Game mode message: the overlay's pill over the game (if the overlay and its toasts are on),
/// and the in-app toast while the Studio's window is showing.
fn notice(app: &AppHandle, t: ToastEvent) {
    let in_app = match &t.detail {
        Some(d) => format!("{} · {d}", t.text),
        None => t.text.clone(),
    };
    super::overlay::notify(app, t);
    if app.get_webview_window("main").and_then(|w| w.is_visible().ok()).unwrap_or(false) {
        system::notice(app, "gamemode", in_app);
    }
}

/// Pill after turning on: "Game mode on · Toy Shire" (with the preset when it has one).
fn on_notice(app: &AppHandle) {
    let Some(p) = app.try_state::<Profiles>() else { return };
    let detail = match (p.context(), p.current_overlay()) {
        (Some(c), _) => format!("{} · {}", c.game_name, c.preset_name),
        (None, Some(o)) => {
            let mut d = if o.preset_id.is_some() { format!("{} · {}", o.game_name, o.preset_name) } else { o.game_name.clone() };
            // Which controller the game sees, and whether Automatic picked it.
            if o.overrides.virtual_pad != Some(false) {
                d.push_str(if o.overrides.xinput { " · Xbox controller" } else { " · Steam controller" });
                if o.overrides.choice() == super::games::PadChoice::Auto {
                    d.push_str(" (automatic)");
                }
            }
            d
        }
        (None, None) => return,
    };
    notice(app, ToastEvent::new("on", "Game mode on", Some(detail)));
}

/// The game runs as administrator and the Studio doesn't: Windows keeps the Studio's mouse and
/// keys out of it (the virtual controller still works). Checked once at activation; remembered
/// only while Game mode is on for it (for the note on its card).
fn warn_if_admin(app: &AppHandle, game: &App) {
    let elevated = win::is_elevated(game.pid) == Some(true) && win::is_elevated(std::process::id()) != Some(true);
    *app.state::<AutoProfile>().admin_game.lock().unwrap() = elevated.then(|| game.path.clone());
    if elevated {
        let name = exe_stem(&game.path);
        let mut t = ToastEvent::new("error", format!("{name} runs as administrator, so mouse and keyboard from the Studio can't reach it. The virtual controller still works."), None);
        t.ms = 4000;
        notice(app, t);
    }
}

/// The exe of the game Game mode is on for, if it runs as administrator (Games page note).
pub fn admin_game(app: &AppHandle) -> Option<String> {
    app.try_state::<AutoProfile>()?.admin_game.lock().unwrap().clone()
}

/// Game mode went on for `game`: remember it, watch its process for exit (Game mode then goes
/// off by itself), and say so.
fn started(app: &AppHandle, game: &App) {
    let state = app.state::<AutoProfile>();
    let round = state.watch.lock().unwrap().start();
    *state.last_game.lock().unwrap() = Some(game.clone());
    let (watch, watch2, handle, name) = (state.watch.clone(), state.watch.clone(), app.clone(), exe_stem(&game.path));
    win::wait_exit(
        game.pid,
        &game.path,
        Box::new(move || watch.lock().unwrap().watching(round)),
        Box::new(move || {
            if watch2.lock().unwrap().exited(round) && profiles::in_game(&handle) {
                let target = desktop(&handle);
                *handle.state::<AutoProfile>().admin_game.lock().unwrap() = None;
                if tauri::async_runtime::block_on(profiles::finish(&handle, apply(&handle, target))).is_ok() {
                    notice(&handle, ToastEvent::new("off", "Game mode off", Some(format!("{name} closed"))));
                }
            }
        }),
    );
    on_notice(app);
    warn_if_admin(app, game);
}

/// Game mode off by hand.
fn stopped(app: &AppHandle) {
    let state = app.state::<AutoProfile>();
    state.watch.lock().unwrap().stop();
    *state.admin_game.lock().unwrap() = None;
}

/// Steam + View: Game mode on for the game in front (read once, now) or off again. Steam + RB /
/// LB: the running game's next / previous preset (only while on). Each with the LED colour, a
/// click and a toast; a press on a non-game gives a double buzz.
pub fn on_frame(app: &AppHandle, f: &super::Frame) {
    if !f.held(Button::Steam) {
        return;
    }
    if f.pressed(Button::View) {
        let Some(state) = app.try_state::<AutoProfile>() else { return };
        let in_game = profiles::in_game(app);
        let g = state.config.with(|c| c.game.clone());
        let fg = if in_game { None } else { win::foreground_exe() };
        match manual_toggle(&g, in_game, fg.as_ref(), std::process::id()) {
            Toggle::Off => {
                stopped(app);
                match apply(app, desktop(app)).map(|c| profiles::confirm(f.dev, c)) {
                    Ok(()) => notice(app, ToastEvent::new("off", "Game mode off", None)),
                    Err(e) => eprintln!("game mode: switching off failed: {e:#}"),
                }
            }
            Toggle::On(game, _) => match apply(app, Target::Game(Some(game.path.clone()))).map(|c| profiles::confirm(f.dev, c)) {
                Ok(()) => started(app, &game),
                Err(e) => eprintln!("game mode: switching on failed: {e:#}"),
            },
            Toggle::NotAGame(name) => {
                double_buzz(app, f.dev);
                // Linux: nothing readable in front (a native Wayland window, or no X server).
                #[cfg(not(windows))]
                if fg.is_none() {
                    notice(app, ToastEvent::new("error", "Can't tell which program is in front", Some("on Wayland only X11 and Proton games can be seen".into())));
                    return;
                }
                let what = if name.is_empty() { "The program in front".to_string() } else { name };
                notice(app, ToastEvent::new("error", format!("{what} isn't in your game folders"), Some("add a game folder or Always a game on the Games page".into())));
            }
        }
        return;
    }
    if !profiles::in_game(app) {
        return;
    }
    let dir = if f.pressed(Button::Rb) { 1 } else if f.pressed(Button::Lb) { -1 } else { return };
    cycle_preset(app, f.dev, dir);
}

/// The running game's next (`dir` 1) / previous (-1) preset, with a toast (Steam + RB / LB and
/// the radial menu). Reader thread. Without Game mode on: a click and an error toast.
pub fn cycle_preset(app: &AppHandle, dev: &hidapi::HidDevice, dir: i32) {
    let r = if profiles::in_game(app) {
        games::cycle_running(app, dir)
    } else {
        Err("Game mode is off. Press Steam + View in a game first.".to_string())
    };
    match r {
        Ok((u, game, preset)) => match games::apply(app, u).map(|c| profiles::confirm(dev, c)) {
            Ok(()) => notice(app, ToastEvent::new("on", game, Some(preset))),
            Err(e) => eprintln!("game presets: switching failed: {e:#}"),
        },
        Err(why) => {
            let _ = dev.write(&triton_hid::haptics::click(0, 0));
            notice(app, ToastEvent::new("error", why, None));
        }
    }
}

/// Two clicks 120 ms apart on both pads ("no"): the second goes through the link so the
/// reader thread isn't held up.
fn double_buzz(app: &AppHandle, dev: &hidapi::HidDevice) {
    let _ = profiles::click_both(dev);
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(120));
        let _ = app.state::<crate::link::Link>().run(profiles::click_both);
    });
}

/// The game Game mode was last on for, if it still runs (the tray / Controller page can turn
/// it on again; from there the program in front is the Studio itself).
fn recent_game(app: &AppHandle) -> Option<App> {
    let g = app.try_state::<AutoProfile>()?.last_game.lock().unwrap().clone()?;
    win::still_running(g.pid, &g.path).then_some(g)
}

/// The tray item / Controller-page chip can do something now.
pub fn game_mode_available(app: &AppHandle) -> bool {
    profiles::in_game(app) || recent_game(app).is_some()
}

/// The tray's "Game mode" / the Controller page's chip: off if on; else on for the most recent
/// game if it still runs. Returns whether Game mode is on.
#[tauri::command]
pub async fn toggle_game_mode(app: AppHandle) -> Result<bool, String> {
    if profiles::in_game(&app) {
        stopped(&app);
        profiles::finish(&app, apply(&app, desktop(&app))).await?;
        notice(&app, ToastEvent::new("off", "Game mode off", None));
    } else {
        let game = recent_game(&app).ok_or("Press Steam + View in a game")?;
        profiles::finish(&app, apply(&app, Target::Game(Some(game.path.clone())))).await?;
        started(&app, &game);
    }
    let _ = crate::link::on_controller(&app, profiles::click_both).await;
    Ok(profiles::in_game(&app))
}

#[tauri::command]
pub fn get_autoprofile(state: State<AutoProfile>) -> AutoView {
    view(&state)
}

/// Saves the rules / on-off / fallback / Game mode. The next poll decides afresh for the program in front.
#[tauri::command]
pub fn set_autoprofile(app: AppHandle, state: State<AutoProfile>, config: AutoConfig) -> Result<AutoView, String> {
    let config = config.clean()?;
    state.config.update(|c| *c = config);
    state.switcher.lock().unwrap().reset();
    ensure_poller(&app); // Switch automatically / rules turned on: start polling
    system::refresh_profiles(&app); // the tray's Game mode tick
    Ok(view(&state))
}

/// The program in front right now (None if it's the Studio itself or can't be read). Only
/// called when the user clicks "Add the program in front".
#[tauri::command]
pub fn autoprofile_foreground() -> Option<App> {
    win::foreground().filter(|a| a.pid != std::process::id())
}

/// Programs with a window open now (the Studio left out). Only called when the user clicks
/// "Pick from open windows".
#[tauri::command]
pub fn autoprofile_windows() -> Vec<App> {
    let own = std::process::id();
    win::windowed_apps().into_iter().filter(|a| a.pid != own).collect()
}

/// Which dialog to show.
pub enum Pick {
    Folder,
    Exe,
    OpenJson,
    /// Save dialog with this file name suggested.
    SaveJson(String),
}

/// Shows an Open / Save dialog on its own thread; None if cancelled. On Windows the main window
/// owns it (its handle, 0 if unknown); on Linux the dialogs are separate programs.
pub async fn pick_blocking(app: &AppHandle, kind: Pick) -> Option<String> {
    #[cfg(windows)]
    let owner = app.get_webview_window("main").and_then(|w| w.hwnd().ok()).map_or(0, |h| h.0 as isize);
    #[cfg(not(windows))]
    let (owner, _) = (0, app);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(picker::pick(&kind, owner));
    });
    tauri::async_runtime::spawn_blocking(move || rx.recv().ok().flatten()).await.ok().flatten()
}

/// Opens the folder picker (`folder`) or the program picker; None if cancelled.
#[tauri::command]
pub async fn pick_game_path(app: AppHandle, folder: bool) -> Option<String> {
    pick_blocking(&app, if folder { Pick::Folder } else { Pick::Exe }).await
}

#[cfg(test)]
pub(crate) mod tests;
