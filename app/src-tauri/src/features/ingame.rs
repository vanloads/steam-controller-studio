//! Remap from inside a game: Steam + Y (the button is a Settings option; [`COMBO_BUTTONS`])
//! brings the Studio's window to the front on the Controller page, showing the setup of the game
//! in Game mode (that setup is already in use, so every change made there is the game's own and
//! never a desktop profile's), and the same combo (or "Back to game", or B on the page) hides it and gives the game its
//! window back.
//!
//! - **Pressed in Game mode** ([`on_frame`]): the window in front (the game's) is noted, by its
//!   handle only, so focus can go back to it. Nothing else about it is read. The Studio's window
//!   is shown and brought to the front (restored from the tray or the taskbar if need be), and the
//!   page opens for that game with controller navigation on.
//! - **While the Studio is in front this way** the game gets nothing from the controller: the
//!   rest of the app sees a neutral controller ([`Hold`]: no buttons, sticks centred, no pad
//!   touches, no rotation), so the action engine lets go of everything and the virtual controller
//!   sits idle, and key and mouse output is off (`PcOutput::studio_front`). The page still gets
//!   the real presses (the reader's `controller` event is the raw report) to move around with.
//! - **Back to the game**: the game's window is restored if it was minimised (exclusive
//!   fullscreen games minimise when another window comes to the front) and brought to the front,
//!   the Studio's window goes back to how it was (in the tray, minimised, or open behind the
//!   game), and the controller is handed back. Buttons still held from the combo stay hidden from
//!   the game until they are let go, so the game never sees half a combo.
//! - The Studio losing focus some other way (Alt+Tab, a click elsewhere) also hands the
//!   controller back, so a game is never left without input.
//! - **Pressed with no game in Game mode**: the Studio opens on the Games page with a hint.
//!
//! The combo and the hold logic are pure and unit-tested ([`combo_pressed`], [`Hold`]).

use crate::reader::PcOutput;
use serde::Serialize;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use tauri::{AppHandle, Emitter, Manager};
use triton_hid::buttons::Button;
use triton_hid::state::State;

/// Event for the UI (payload: [`RemoteView`]): the Studio came to the front from a game, went
/// back, or was asked for with no game on.
pub const EVENT: &str = "ingame-remap";
/// Buttons that can go with Steam for the combo (none of them is used with Steam elsewhere:
/// Steam + View is Game mode, Steam + D-pad switches profile, Steam + RB / LB cycles presets).
pub const COMBO_BUTTONS: [&str; 4] = ["Y", "X", "B", "A"];
/// The default combo button.
pub const DEFAULT_COMBO: &str = "Y";

/// True on the report where every button of `mask` is down and they weren't all down before
/// (pressed in any order; held, it doesn't fire again). An empty mask never fires.
pub fn combo_pressed(now: u32, prev: u32, mask: u32) -> bool {
    mask != 0 && now & mask == mask && prev & mask != mask
}

/// The combo's buttons as a mask: Steam + `button` (one of [`COMBO_BUTTONS`]); 0 = off.
pub fn combo_mask(button: Option<&str>) -> u32 {
    let Some(b) = button.filter(|b| COMBO_BUTTONS.contains(b)).and_then(crate::features::actions::button_by_id) else { return 0 };
    (1 << Button::Steam.bit()) | (1 << b.bit())
}

/// What the rest of the app sees of the controller while the Studio has it.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Hold {
    /// The Studio has the controller: everything reads neutral.
    pub on: bool,
    /// After handing it back: buttons that were down then, hidden until each is let go.
    stuck: u32,
}

impl Hold {
    pub fn start(&mut self) {
        self.on = true;
    }

    /// Hands the controller back; `buttons` (down now) stay hidden until let go.
    pub fn release(&mut self, buttons: u32) {
        self.on = false;
        self.stuck = buttons;
    }

    /// The state the rest of the app should see for the raw report `s`.
    pub fn mask(&mut self, s: &State) -> State {
        if self.on {
            // Gravity stays (the controller still lies the same way); no rotation, no input.
            return State { accel: s.accel, ..State::default() };
        }
        self.stuck &= s.buttons;
        State { buttons: s.buttons & !self.stuck, ..*s }
    }
}

/// The Studio's window before it came to the front, to put it back that way.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Was {
    Hidden,
    Minimized,
    Open,
    /// It was the window in front already (the combo was pressed in the Studio): left as it is.
    Front,
}

#[derive(Debug, Clone)]
struct Remote {
    game_id: String,
    game_name: String,
    /// The game's window (Win32 handle; 0 = unknown, e.g. on Linux).
    window: isize,
    was: Was,
}

/// What the UI hears and asks for.
#[derive(Debug, Clone, Serialize, Default)]
pub struct RemoteView {
    /// The Studio is in front for a game, holding its controller.
    pub on: bool,
    pub game_id: String,
    pub game_name: String,
    /// The combo was pressed with no game in Game mode.
    pub no_game: bool,
}

struct Live {
    hold: Hold,
    /// The masked state of the previous report (the `prev` the rest of the app sees).
    prev_out: State,
    /// The raw buttons of the last report (to know what is still held on a hand-back).
    raw: u32,
}

pub struct InGame {
    combo: AtomicU32,
    live: Mutex<Live>,
    remote: Mutex<Option<Remote>>,
}

pub fn setup(app: &AppHandle) {
    app.manage(InGame {
        combo: AtomicU32::new(combo_mask(Some(DEFAULT_COMBO))),
        live: Mutex::new(Live { hold: Hold::default(), prev_out: State::default(), raw: 0 }),
        remote: Mutex::new(None),
    });
}

/// The combo from Settings (`None` = off). Unknown buttons turn it off.
pub fn set_combo(app: &AppHandle, button: Option<&str>) {
    if let Some(s) = app.try_state::<InGame>() {
        s.combo.store(combo_mask(button), Ordering::Relaxed);
    }
}

/// Reader thread, every report (raw). Watches for the combo and returns the state (now and
/// previous) the rest of the app should see.
pub fn on_frame(app: &AppHandle, f: &super::Frame) -> (State, State) {
    let Some(s) = app.try_state::<InGame>() else { return (*f.state, *f.prev) };
    let pressed = combo_pressed(f.state.buttons, f.prev.buttons, s.combo.load(Ordering::Relaxed));
    let mut live = s.live.lock().unwrap();
    live.raw = f.state.buttons;
    if pressed {
        let remote = s.remote.lock().unwrap().is_some();
        if remote {
            live.hold.release(f.state.buttons);
            drop(live);
            back(app);
            live = s.live.lock().unwrap();
        } else if let Some((game_id, game_name)) = game_on(app) {
            // Take the controller now, so not even this press reaches the game.
            live.hold.start();
            hold_output(app, true);
            let window = win::foreground();
            *s.remote.lock().unwrap() = Some(Remote { game_id, game_name, window, was: Was::Open });
            let _ = super::raw_io::write(f.dev, "in-game remap click", &triton_hid::haptics::click(1, 0));
            come_forward(app);
        } else {
            let _ = super::profiles::click_both(f.dev);
            no_game(app);
        }
    }
    let out = live.hold.mask(f.state);
    let prev = std::mem::replace(&mut live.prev_out, out);
    (out, prev)
}

/// The game in Game mode: (id, name).
fn game_on(app: &AppHandle) -> Option<(String, String)> {
    super::profiles::game_context(app).map(|c| (c.game_id, c.game_name))
}

/// Key and mouse output off (on) while the Studio has the controller.
fn hold_output(app: &AppHandle, held: bool) {
    if let Some(pc) = app.try_state::<PcOutput>() {
        pc.studio_front.store(held, Ordering::Relaxed);
    }
}

fn view(app: &AppHandle) -> RemoteView {
    match app.try_state::<InGame>().and_then(|s| s.remote.lock().unwrap().clone()) {
        Some(r) => RemoteView { on: true, game_id: r.game_id, game_name: r.game_name, no_game: false },
        None => RemoteView::default(),
    }
}

/// Shows the Studio in front (main thread) and tells the page which game.
fn come_forward(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let was = window_state(&handle);
        let studio = studio_window(&handle);
        if let Some(r) = handle.state::<InGame>().remote.lock().unwrap().as_mut() {
            r.was = was;
            if studio.is_some_and(|h| h == r.window) {
                (r.window, r.was) = (0, Was::Front);
            }
        }
        super::system::show_main(&handle);
        if let Some(h) = studio {
            win::bring_to_front(h);
        }
        let _ = handle.emit(EVENT, view(&handle));
    });
}

/// The combo with no game in Game mode: the Studio on the Games page, with a hint.
fn no_game(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        super::system::show_main(&handle);
        if let Some(h) = studio_window(&handle) {
            win::bring_to_front(h);
        }
        let _ = handle.emit(EVENT, RemoteView { no_game: true, ..Default::default() });
    });
}

/// Back to the game: the controller is handed back (the caller has released the hold), the
/// game's window comes to the front and the Studio's goes back to how it was.
fn back(app: &AppHandle) {
    let Some(r) = app.state::<InGame>().remote.lock().unwrap().take() else { return };
    hold_output(app, false);
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        // While the Studio is still in front it may hand the foreground on.
        if r.window != 0 {
            win::bring_to_front(r.window);
        }
        if let Some(w) = handle.get_webview_window("main") {
            match r.was {
                Was::Hidden => super::system::hide_main(&handle),
                Was::Minimized => {
                    let _ = w.minimize();
                }
                // It stays open, behind the game (or in front, if the game is gone).
                Was::Open if r.window == 0 => {
                    let _ = w.minimize();
                }
                Was::Open | Was::Front => {}
            }
        }
        let _ = handle.emit(EVENT, RemoteView::default());
    });
}

/// Hands the controller back from outside the reader thread (button on the page, focus lost).
fn release(app: &AppHandle) -> bool {
    let Some(s) = app.try_state::<InGame>() else { return false };
    if s.remote.lock().unwrap().is_none() {
        return false;
    }
    let mut live = s.live.lock().unwrap();
    let raw = live.raw;
    live.hold.release(raw);
    true
}

/// The Studio's window lost focus while it had the controller (the user went elsewhere): the
/// controller goes back to the game, nothing else is moved.
pub fn focus_lost(app: &AppHandle) {
    if !release(app) {
        return;
    }
    if app.state::<InGame>().remote.lock().unwrap().take().is_some() {
        hold_output(app, false);
        let _ = app.emit(EVENT, RemoteView::default());
    }
}

fn window_state(app: &AppHandle) -> Was {
    let Some(w) = app.get_webview_window("main") else { return Was::Hidden };
    if !w.is_visible().unwrap_or(false) {
        Was::Hidden
    } else if w.is_minimized().unwrap_or(false) {
        Was::Minimized
    } else {
        Was::Open
    }
}

#[cfg(windows)]
fn studio_window(app: &AppHandle) -> Option<isize> {
    app.get_webview_window("main").and_then(|w| w.hwnd().ok()).map(|h| h.0 as isize)
}

#[cfg(not(windows))]
fn studio_window(_: &AppHandle) -> Option<isize> {
    None
}

// ---------- Commands ----------

/// "Back to game" on the page (or B there): same as pressing the combo again.
#[tauri::command]
pub fn ingame_back(app: AppHandle) {
    if release(&app) {
        back(&app);
    }
}

/// Whether the Studio has a game's controller now (the page asks when it loads).
#[tauri::command]
pub fn ingame_status(app: AppHandle) -> RemoteView {
    view(&app)
}

// ---------- Windows: the window in front ----------

#[cfg(windows)]
mod win {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, IsIconic, IsWindow, SW_RESTORE, SetForegroundWindow, ShowWindow,
    };

    /// The window in front now (its handle only; 0 = none).
    pub fn foreground() -> isize {
        unsafe { GetForegroundWindow().0 as isize }
    }

    /// Restores `window` if minimised and brings it to the front. Windows only lets the program
    /// in front (or one it allows) do that; when it refuses, the usual way round it is used: our
    /// thread shares input state with the front window's thread for the call.
    pub fn bring_to_front(window: isize) {
        let h = HWND(window as *mut _);
        unsafe {
            if !IsWindow(Some(h)).as_bool() {
                return;
            }
            if IsIconic(h).as_bool() {
                let _ = ShowWindow(h, SW_RESTORE);
            }
            if GetForegroundWindow() == h || SetForegroundWindow(h).as_bool() {
                return;
            }
            let front = GetWindowThreadProcessId(GetForegroundWindow(), None);
            let me = GetCurrentThreadId();
            let attached = front != 0 && front != me && AttachThreadInput(me, front, true).as_bool();
            let _ = BringWindowToTop(h);
            let _ = SetForegroundWindow(h);
            if attached {
                let _ = AttachThreadInput(me, front, false);
            }
        }
    }
}

#[cfg(not(windows))]
mod win {
    pub fn foreground() -> isize {
        0
    }
    pub fn bring_to_front(_: isize) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bit(b: Button) -> u32 {
        1 << b.bit()
    }

    #[test]
    fn the_combo_fires_once_per_press() {
        let m = combo_mask(Some("Y"));
        let (steam, y) = (bit(Button::Steam), bit(Button::Y));
        assert_eq!(m, steam | y);
        assert!(!combo_pressed(steam, 0, m), "Steam alone");
        assert!(combo_pressed(steam | y, steam, m), "Steam, then Y");
        assert!(!combo_pressed(steam | y, steam | y, m), "held: no repeat");
        assert!(combo_pressed(steam | y, y, m), "Y, then Steam");
        assert!(combo_pressed(steam | y | bit(Button::A), steam, m), "other buttons don't matter");
        assert!(!combo_pressed(y, 0, m), "Y alone");
        // Let go of Y (Steam still held), press it again: fires again.
        assert!(!combo_pressed(steam, steam | y, m));
        assert!(combo_pressed(steam | y, steam, m));
        // Off, or a button that isn't offered: never.
        assert_eq!(combo_mask(None), 0);
        assert_eq!(combo_mask(Some("View")), 0, "Steam + View is Game mode");
        assert_eq!(combo_mask(Some("Nope")), 0);
        assert!(!combo_pressed(steam | y, 0, 0));
        assert_eq!(combo_mask(Some("X")), steam | bit(Button::X));
    }

    #[test]
    fn while_held_nothing_reaches_the_game_and_held_buttons_stay_hidden_after() {
        let (steam, y, a) = (bit(Button::Steam), bit(Button::Y), bit(Button::A));
        let mut h = Hold::default();
        let raw = State { buttons: a, left_x: 9000, trigger_right: 30000, gyro: [5, 6, 7], accel: [0, 0, 4096], right_pad_pressure: 900, ..Default::default() };
        assert_eq!(h.mask(&raw), raw, "not held: everything passes");

        // The combo press itself: held from that report on.
        h.start();
        let combo = State { buttons: steam | y, ..raw };
        let out = h.mask(&combo);
        assert_eq!(out.buttons, 0, "the captured press does not reach outputs");
        assert_eq!((out.left_x, out.trigger_right, out.gyro, out.right_pad_pressure), (0, 0, [0, 0, 0], 0));
        assert_eq!(out.accel, raw.accel);
        // Anything pressed while the Studio has it (choosing a button to remap) is hidden too.
        assert_eq!(h.mask(&State { buttons: a | bit(Button::B), ..raw }).buttons, 0);

        // Handed back with Steam + Y still down: hidden until each is let go.
        h.release(steam | y);
        assert_eq!(h.mask(&State { buttons: steam | y, ..raw }).buttons, 0);
        assert_eq!(h.mask(&State { buttons: steam | y | a, ..raw }).buttons, a, "a new press goes through");
        assert_eq!(h.mask(&State { buttons: steam, ..raw }).buttons, 0, "Steam still hidden");
        assert_eq!(h.mask(&State { buttons: steam | y, ..raw }).buttons, y, "Y let go and pressed again: the game sees it");
        assert_eq!(h.mask(&State { buttons: 0, ..raw }).buttons, 0);
        assert_eq!(h.mask(&State { buttons: steam, ..raw }).buttons, steam, "everything let go once: all back to normal");
        assert_eq!(h.mask(&raw).left_x, 9000, "sticks pass as soon as it's handed back");
    }
}
