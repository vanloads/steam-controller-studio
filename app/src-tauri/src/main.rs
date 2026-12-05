// Steam Controller Studio: remapping, haptic audio, lighting and a virtual controller for the
// 2026 Steam Controller. Features live in `features/`; see that module's docs for the layout.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod features;
mod gamepad;
mod hid_shared;
mod link;
mod names;
mod reader;
mod settings;
mod store;

use features::{audio, backup, diagnostics, driver, gyro, haptics, lighting, overlay, pad, pose, profiles, remap, skins, steam_import, system, trackpad, tuning};
use tauri::Manager;

fn main() {
    if std::env::args().any(|a| a == "--cleanup-hints") {
        pad::clear_hints();
        return;
    }
    // Another copy already running: it has been asked to show its window.
    if !system::claim_single_instance() {
        return;
    }
    // Linux: create the virtual keyboard / mouse (uinput) now, so the first remap isn't lost
    // while the desktop picks the new device up. (No-op on Windows: SendInput needs nothing.)
    let _ = vpad::kbm::init(); // failure is reported by `pc_output_available`
    tauri::Builder::default()
        .setup(|app| {
            let dir = app.path().app_config_dir()?;
            let file = settings::SettingsFile::at(dir.join("settings.json"));
            let prefs = file.get();
            app.manage(file);
            app.manage(reader::ActiveController::default());
            app.manage(link::Link::default());

            let handle = app.handle();
            remap::setup(handle, &dir, &prefs)?;
            pad::setup(handle, &prefs);
            app.manage(audio::AudioState::default());
            features::setup_all(handle)?;

            reader::spawn(handle.clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            // Remap
            remap::button_catalog,
            remap::get_pc_output,
            remap::set_pc_output,
            remap::pc_output_available,
            remap::set_output_paused,
            remap::get_actions,
            remap::set_action,
            remap::remove_action,
            remap::set_chord,
            remap::remove_chord,
            remap::window_preset,
            remap::apply_window_preset,
            remap::has_preset_backup,
            remap::undo_preset,
            features::shortcuts::system_actions,
            overlay::get_radial_wheels,
            overlay::set_radial_wheel,
            overlay::radial_latency,
            features::shortcuts::get_web_favourites,
            features::shortcuts::set_web_favourites,
            // Virtual controller
            pad::get_pad_status,
            pad::set_pad_enabled,
            pad::set_pad_controller,
            driver::get_driver_info,
            driver::install_driver,
            driver::remove_driver,
            pad::get_emulator_server,
            pad::set_emulator_server,
            // Raw I/O (creator-only; refuses unless unlocked)
            features::raw_io::raw_io_unlocked,
            features::raw_io::raw_io_set_active,
            features::raw_io::raw_io_set_capture,
            features::raw_io::raw_io_clear,
            features::raw_io::raw_io_save,
            // Haptic audio
            audio::load_audio,
            audio::play_audio,
            audio::stop_audio,
            audio::unload_audio,
            features::snippets::list_snippets,
            features::snippets::save_snippet,
            features::snippets::rename_snippet,
            features::snippets::delete_snippet,
            features::snippets::snippet_play,
            features::jingles::list_jingles,
            features::jingles::play_jingle,
            features::jingles::stop_jingle,
            // Lighting
            lighting::get_lighting,
            lighting::set_led_color,
            lighting::set_led_brightness,
            lighting::reset_lighting,
            // Profiles
            profiles::list_profiles,
            profiles::activate_profile,
            profiles::rename_profile,
            profiles::set_profile_color,
            features::autoprofile::get_autoprofile,
            features::autoprofile::set_autoprofile,
            features::autoprofile::autoprofile_foreground,
            features::autoprofile::autoprofile_windows,
            features::autoprofile::toggle_game_mode,
            features::autoprofile::pick_game_path,
            // Games: library, default layout, per-game presets
            features::games::get_games,
            features::games::rescan_games,
            features::games::set_game_exe,
            features::games::set_game_hidden,
            features::games::set_steam_input_choice,
            features::steam_input::steam_input_status,
            features::steam_input::dismiss_steam_input_prompt,
            features::games::remove_game,
            features::games::game_icon,
            features::games::game_detected,
            features::games::create_preset,
            features::games::rename_preset,
            features::games::delete_preset,
            features::games::set_active_preset,
            features::games::set_preset_color,
            features::games::export_preset,
            features::games::import_preset,
            features::games::finish_preset_import,
            features::games::open_game_setup,
            features::games::reset_game_setup,
            features::games::copy_game_setup,
            // Diagnostics
            diagnostics::get_diagnostics,
            diagnostics::set_diagnostics_active,
            diagnostics::set_diagnostics_imu,
            diagnostics::reset_diagnostics_ranges,
            // Stick & trigger tuning
            tuning::get_tuning,
            tuning::get_tuning_defaults,
            tuning::set_tuning,
            tuning::get_tuning_live,
            // Gyro mouse
            gyro::get_gyro_settings,
            gyro::set_gyro_settings,
            gyro::start_gyro_calibration,
            gyro::clear_gyro_calibration,
            gyro::get_gyro_live,
            pose::set_pose_tracking,
            // Trackpads
            trackpad::get_trackpad_settings,
            trackpad::set_trackpad_settings,
            trackpad::get_trackpad_live,
            // Haptics on events
            haptics::get_haptics,
            haptics::set_haptics,
            haptics::get_haptic_master,
            haptics::set_haptic_master,
            haptics::forget_haptic_master,
            haptics::test_haptic,
            // Steam layout import
            steam_import::list_steam_layouts,
            steam_import::preview_steam_layout,
            steam_import::import_steam_layout,
            // On-screen overlay
            overlay::get_overlay_settings,
            overlay::set_overlay_settings,
            overlay::preview_overlay,
            // 3D view skin
            skins::load_skin,
            skins::save_skin,
            skins::export_skin_files,
            // System: tray, start with Windows, backup
            system::get_system_settings,
            system::set_system_settings,
            system::set_autostart,
            system::restart_studio,
            features::ingame::ingame_back,
            features::ingame::ingame_status,
            backup::backup_settings,
            backup::inspect_backup,
            backup::restore_settings_backup,
        ])
        .build(tauri::generate_context!())
        .expect("error while starting Steam Controller Studio")
        // Exit: stop the reader so it releases held keys and unplugs the virtual pad.
        .run(|app, e| system::on_run_event(app, &e));
}

/// The window permissions (capabilities/, permissions/) and the CSP stay in step with the code.
#[cfg(test)]
mod acl_tests {
    use std::collections::BTreeSet;

    /// Command names in `generate_handler![...]` above.
    fn handler_commands() -> BTreeSet<String> {
        let src = include_str!("main.rs");
        let start = src.find("generate_handler![").unwrap() + "generate_handler![".len();
        let body = &src[start..start + src[start..].find(']').unwrap()];
        body.lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with("//"))
            .map(|l| l.trim_end_matches(',').rsplit("::").next().unwrap().to_owned())
            .collect()
    }

    fn json(text: &str) -> serde_json::Value {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn app_commands_match_the_handler() {
        let toml = include_str!("../permissions/app-commands.toml");
        let allow = &toml[toml.find("commands.allow = [").unwrap()..];
        let listed: BTreeSet<String> = allow[..allow.find(']').unwrap()].split('"').skip(1).step_by(2).map(str::to_owned).collect();
        let handler = handler_commands();
        assert!(handler.len() > 50, "{handler:?}");
        assert_eq!(listed, handler, "permissions/app-commands.toml must list exactly the commands in main.rs");
    }

    #[test]
    fn only_the_main_window_gets_app_commands() {
        let main = json(include_str!("../capabilities/main.json"));
        assert_eq!(main["windows"], serde_json::json!(["main"]));
        assert!(main["permissions"].as_array().unwrap().iter().any(|p| p == "app-commands"));
        let overlay = json(include_str!("../capabilities/overlay.json"));
        assert_eq!(overlay["windows"], serde_json::json!(["overlay"]));
        for p in overlay["permissions"].as_array().unwrap() {
            assert!(p.as_str().unwrap().starts_with("core:event:allow-"), "overlay permission {p}");
        }
        // The overlay page calls no commands (events only), so it needs none.
        let js = include_str!("../../ui/overlay/overlay.js");
        assert!(!js.contains("invoke"), "overlay.js calls a command: give the overlay capability that command only");
    }

    #[test]
    fn a_content_security_policy_is_set() {
        let conf = json(include_str!("../tauri.conf.json"));
        let csp = conf["app"]["security"]["csp"].as_str().expect("tauri.conf.json app.security.csp");
        for d in ["default-src 'self'", "script-src 'self'", "object-src 'none'"] {
            assert!(csp.contains(d), "{d} missing from {csp}");
        }
        assert!(!csp.split(';').any(|d| d.trim_start().starts_with("script-src") && (d.contains("unsafe-inline") || d.contains("unsafe-eval"))));
    }
}
