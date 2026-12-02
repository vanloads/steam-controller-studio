//! The tray icon and its menu: Open Studio, the profile list, Game mode, Pause remaps, Quit.
//! Left click opens the window. [`refresh_profiles`] keeps the list and ticks current.

use super::*;
use crate::features::autoprofile::game_mode_available;

pub(super) fn build_tray(app: &AppHandle) -> anyhow::Result<()> {
    let view = crate::features::profiles::list_profiles(app.clone());
    let profiles: Vec<CheckMenuItem<tauri::Wry>> = view
        .profiles
        .iter()
        .map(|p| CheckMenuItem::with_id(app, format!("profile-{}", p.index), profile_label(p.index, &p.name), true, p.index == view.active, None::<&str>))
        .collect::<Result<_, _>>()?;
    let refs: Vec<&dyn tauri::menu::IsMenuItem<tauri::Wry>> = profiles.iter().map(|p| p as &dyn tauri::menu::IsMenuItem<tauri::Wry>).collect();
    let active_name = view.profiles.get(view.active).map(|p| p.name.clone()).unwrap_or_default();
    let profiles_menu = Submenu::with_id_and_items(app, "profiles", format!("Profile: {active_name}"), true, &refs)?;
    let paused = !app.state::<PcOutput>().enabled.load(Ordering::Relaxed);
    let pause = CheckMenuItem::with_id(app, "pause", "Pause remaps", true, paused, None::<&str>)?;
    let available = game_mode_available(app);
    let game = CheckMenuItem::with_id(app, "gamemode", game_label(available), available, crate::features::profiles::in_game(app), None::<&str>)?;
    let open = MenuItem::with_id(app, "open", "Open Studio", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[&open, &PredefinedMenuItem::separator(app)?, &profiles_menu, &game, &pause, &PredefinedMenuItem::separator(app)?, &quit],
    )?;
    let mut b = TrayIconBuilder::with_id("studio")
        .tooltip(tooltip(false, None, paused))
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| on_menu(app, e.id().as_ref()))
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        b = b.icon(icon.clone());
    }
    let icon = b.build(app)?;
    *app.state::<System>().tray.lock().unwrap() = Some(TrayParts { icon, profiles_menu, profiles, pause, game, tip: (false, None, paused) });
    Ok(())
}

/// The tray's Game mode item: usable while on, or for the most recent game while it still runs
/// (from the tray, the program in front is the taskbar, so it can't pick a game itself).
fn game_label(available: bool) -> &'static str {
    if available { "Game mode" } else { "Game mode (press Steam + View in a game)" }
}

fn profile_label(index: usize, name: &str) -> String {
    format!("{}  {name}", index + 1)
}

fn on_menu(app: &AppHandle, id: &str) {
    match id {
        "open" => show_main(app),
        "quit" => app.exit(0),
        "gamemode" => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(e) = crate::features::autoprofile::toggle_game_mode(app.clone()).await {
                    notice(&app, "gamemode", e);
                }
                refresh_profiles(&app);
            });
        }
        "pause" => {
            let pc = app.state::<PcOutput>();
            let sending = !pc.enabled.load(Ordering::Relaxed);
            pc.enabled.store(sending, Ordering::Relaxed);
            app.state::<SettingsFile>().update(|s| s.pc_output = sending);
            let _ = app.emit(PC_OUTPUT_EVENT, sending);
            if let Some(t) = app.state::<System>().tray.lock().unwrap().as_ref() {
                let _ = t.pause.set_checked(!sending);
            }
        }
        _ => {
            if let Some(i) = id.strip_prefix("profile-").and_then(|n| n.parse::<usize>().ok()) {
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(e) = crate::features::profiles::activate_profile(app.clone(), i).await {
                        eprintln!("tray: switching to profile {} failed: {e}", i + 1);
                    }
                    // A check item ticks itself when clicked; put the real state back.
                    refresh_profiles(&app);
                });
            }
        }
    }
}

/// Updates the tray's profile list, its "Profile:" title and the Game mode tick.
pub fn refresh_profiles(app: &AppHandle) {
    let view = crate::features::profiles::list_profiles(app.clone());
    let sys = app.state::<System>();
    let g = sys.tray.lock().unwrap();
    let Some(t) = g.as_ref() else { return };
    for (item, p) in t.profiles.iter().zip(&view.profiles) {
        let _ = item.set_text(profile_label(p.index, &p.name));
        let _ = item.set_checked(p.index == view.active);
    }
    if let Some(g) = &view.game {
        let _ = t.profiles_menu.set_text(format!("Game: {} · {}", g.game_name, g.preset_name));
    } else if let Some(p) = view.profiles.get(view.active) {
        let _ = t.profiles_menu.set_text(format!("Profile: {}", p.name));
    }
    let _ = t.game.set_checked(crate::features::profiles::in_game(app));
    let available = game_mode_available(app);
    let _ = t.game.set_enabled(available);
    let _ = t.game.set_text(game_label(available));
}
