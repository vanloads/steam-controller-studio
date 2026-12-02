//! Steam Input conflicts: Steam reading the controller at the same time as the Studio.
//!
//! Two checks, both read-only (Steam rewrites its files while it runs; nothing here writes them):
//! - **Generic controllers**: the user's `userdata/<id>/config/localconfig.vdf` (the most
//!   recently written one when several Steam accounts used this PC) has
//!   `"SteamController_GenericGamepadSupport" "1"` when "Enable Steam Input for generic
//!   controllers" is on. The UI then shows a one-time prompt with the menu path
//!   (`Settings::steam_input_prompt_dismissed` remembers "Got it").
//! - **Games that force Steam Input**: the developer's setting lives in Steam's binary
//!   `appinfo.vdf`, which isn't parsed; [`FORCED`] is a short built-in list instead. A game of the
//!   Studio's library is matched to its app id through its folder (`steamapps\common\<dir>`) and
//!   that library's `appmanifest_<appid>.acf` `installdir`. A game is fine when the user already
//!   turned Steam Input off for it (`apps/<appid>/UseSteamControllerConfig` "0" in localconfig).
//!   The per-game answer is `Game::steam_input` (applied by `games::steam_handles`).
//!
//! Read on demand (Games page open, app start), never polled. Steam ids and paths stay in this
//! process: nothing is logged or sent.

use super::games::{Game, Games, SteamInputChoice};
use super::steam_import::{steam_dir, vdf};
use crate::settings::SettingsFile;
use serde::Serialize;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager, State};

/// Games known to force Steam Input on (app id, name): Valve's own Source 2 games.
pub const FORCED: &[(&str, &str)] = &[("730", "Counter-Strike 2"), ("570", "Dota 2"), ("1422450", "Deadlock")];

/// Steam's wording (its English `Settings_Controller_GenericGamepadSupport` string).
pub const MENU_PATH: &str = "Steam → Settings → Controller → turn off “Enable Steam Input for generic controllers”";
/// Steam's wording (`GameAction_GameProperties`, `AppProperties_ControllerPage`, `AppProperties_SteamInputOff`).
pub const GAME_PATH: &str = "In your Steam Library, right-click the game → Properties… → Controller → set the override to “Disable Steam Input”, then restart the game";

/// What localconfig.vdf says about Steam Input.
#[derive(Debug, Default, PartialEq)]
pub struct LocalConfig {
    pub generic_support_on: bool,
    /// App ids the user turned Steam Input off for.
    pub off_apps: Vec<String>,
}

/// Reads a localconfig.vdf's text. Both settings sit right under the root block
/// (`UserLocalConfigStore`); per-game ones are in its `apps/<appid>` blocks.
pub fn parse_localconfig(text: &str) -> LocalConfig {
    let Ok(v) = vdf::parse(text) else { return LocalConfig::default() };
    let Some((_, root)) = v.pairs().first() else { return LocalConfig::default() };
    let generic_support_on = root.str_of("SteamController_GenericGamepadSupport") == Some("1");
    let off_apps = root
        .all("apps")
        .flat_map(|a| a.pairs())
        .filter(|(_, app)| app.str_of("UseSteamControllerConfig") == Some("0"))
        .map(|(id, _)| id.clone())
        .collect();
    LocalConfig { generic_support_on, off_apps }
}

/// An appmanifest's `installdir`.
pub fn manifest_installdir(text: &str) -> Option<String> {
    vdf::parse(text).ok()?.get("AppState")?.str_of("installdir").map(str::to_owned)
}

/// For a path inside a Steam library's games (`<lib>\steamapps\common\<dir>\...`): the library's
/// `steamapps` folder and `<dir>`. Case-insensitive, either slash.
pub fn steam_common_dir(path: &str) -> Option<(PathBuf, String)> {
    let parts: Vec<&str> = path.split(['\\', '/']).collect();
    let i = parts.windows(2).position(|w| w[0].eq_ignore_ascii_case("steamapps") && w[1].eq_ignore_ascii_case("common"))?;
    let dir = parts.get(i + 2).filter(|d| !d.is_empty())?;
    let steamapps = parts[..=i].join(std::path::MAIN_SEPARATOR_STR);
    Some((PathBuf::from(steamapps), (*dir).to_owned()))
}

/// The forced app id a library game is, if any (reads at most one manifest per forced app).
fn forced_appid(game: &Game) -> Option<(&'static str, &'static str)> {
    let path = game.root.as_deref().unwrap_or(&game.exe);
    let (steamapps, dir) = steam_common_dir(path)?;
    FORCED.iter().copied().find(|(id, _)| {
        std::fs::read_to_string(steamapps.join(format!("appmanifest_{id}.acf")))
            .ok()
            .and_then(|t| manifest_installdir(&t))
            .is_some_and(|d| d.eq_ignore_ascii_case(&dir))
    })
}

/// The most recently written `userdata/<id>/config/localconfig.vdf`.
fn newest_localconfig(steam: &Path) -> Option<PathBuf> {
    std::fs::read_dir(steam.join("userdata"))
        .ok()?
        .flatten()
        .map(|e| e.path().join("config").join("localconfig.vdf"))
        .filter_map(|p| Some((std::fs::metadata(&p).ok()?.modified().ok()?, p)))
        .max_by_key(|(t, _)| *t)
        .map(|(_, p)| p)
}

#[derive(Debug, Clone, Serialize)]
pub struct ForcedGame {
    pub game_id: String,
    pub appid: String,
    pub name: String,
    /// Steam Input is already off for it in Steam: no conflict.
    pub steam_input_off_by_user: bool,
    pub choice: SteamInputChoice,
}

#[derive(Debug, Clone, Serialize)]
pub struct SteamInputStatus {
    pub generic_support_on: bool,
    /// Show the one-time "turn this off in Steam" prompt now.
    pub prompt: bool,
    pub menu_path: String,
    /// What to flip for one game ("Use Studio").
    pub game_path: String,
    pub forced: Vec<ForcedGame>,
}

fn status(app: &AppHandle) -> SteamInputStatus {
    let cfg = steam_dir().and_then(|s| newest_localconfig(&s)).and_then(|p| std::fs::read_to_string(p).ok()).map(|t| parse_localconfig(&t)).unwrap_or_default();
    let games = app.try_state::<Games>().map(|g| g.library().games).unwrap_or_default();
    let forced = games
        .iter()
        .filter(|g| !g.hidden)
        .filter_map(|g| {
            let (appid, _) = forced_appid(g)?;
            Some(ForcedGame {
                game_id: g.id.clone(),
                appid: appid.to_owned(),
                name: g.name.clone(),
                steam_input_off_by_user: cfg.off_apps.iter().any(|a| a == appid),
                choice: g.steam_input,
            })
        })
        .collect();
    let dismissed = app.try_state::<SettingsFile>().is_some_and(|f| f.with(|s| s.steam_input_prompt_dismissed));
    SteamInputStatus {
        generic_support_on: cfg.generic_support_on,
        prompt: cfg.generic_support_on && !dismissed,
        menu_path: MENU_PATH.into(),
        game_path: GAME_PATH.into(),
        forced,
    }
}

/// Reads Steam's settings now (a few small files; off the main thread).
#[tauri::command]
pub async fn steam_input_status(app: AppHandle) -> SteamInputStatus {
    tauri::async_runtime::spawn_blocking(move || status(&app)).await.unwrap_or_else(|_| SteamInputStatus {
        generic_support_on: false,
        prompt: false,
        menu_path: MENU_PATH.into(),
        game_path: GAME_PATH.into(),
        forced: Vec::new(),
    })
}

/// "Got it" on the generic-controllers prompt: not shown again.
#[tauri::command]
pub fn dismiss_steam_input_prompt(file: State<SettingsFile>) {
    file.update(|s| s.steam_input_prompt_dismissed = true);
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCALCONFIG: &str = r#"
"UserLocalConfigStore"
{
	"Software" { "Valve" { "Steam" { "apps" { "730" { "LastPlayed" "1" } } } } }
	"apps"
	{
		"271590" { "UseSteamControllerConfig" "2" }
		"730"
		{
			"UseSteamControllerConfig"		"0"
			"SteamControllerRumble"		"-1"
		}
		"570" { "UseSteamControllerConfig" "1" }
	}
	"SteamController_GenericGamepadSupport"		"1"
	"SteamController_PSSupport"		"2"
}
"#;

    #[test]
    fn localconfig_generic_on_and_games_turned_off() {
        let c = parse_localconfig(LOCALCONFIG);
        assert!(c.generic_support_on);
        assert_eq!(c.off_apps, vec!["730".to_string()]);
    }

    #[test]
    fn localconfig_generic_off_missing_or_broken() {
        assert!(!parse_localconfig(r#""UserLocalConfigStore" { "SteamController_GenericGamepadSupport" "0" }"#).generic_support_on);
        assert_eq!(parse_localconfig(r#""UserLocalConfigStore" { }"#), LocalConfig::default());
        assert_eq!(parse_localconfig("\"UserLocalConfigStore\" {"), LocalConfig::default());
        assert_eq!(parse_localconfig(""), LocalConfig::default());
    }

    #[test]
    fn manifest_installdir_reads_appstate() {
        let acf = r#""AppState" { "appid" "730" "name" "Counter-Strike 2" "installdir" "Counter-Strike Global Offensive" }"#;
        assert_eq!(manifest_installdir(acf).as_deref(), Some("Counter-Strike Global Offensive"));
        assert_eq!(manifest_installdir(r#""Other" { }"#), None);
    }

    #[test]
    fn common_dir_from_game_paths() {
        let (sa, dir) = steam_common_dir(r"D:\SteamLibrary\SteamApps\common\Counter-Strike Global Offensive\game\bin\win64\cs2.exe").unwrap();
        assert_eq!(dir, "Counter-Strike Global Offensive");
        assert_eq!(sa, PathBuf::from(["D:", "SteamLibrary", "SteamApps"].join(std::path::MAIN_SEPARATOR_STR)));
        assert_eq!(steam_common_dir("/home/u/.local/share/Steam/steamapps/common/dota 2 beta").unwrap().1, "dota 2 beta");
        assert_eq!(steam_common_dir(r"C:\Games\Foo\foo.exe"), None);
        assert_eq!(steam_common_dir(r"C:\Steam\steamapps\common\"), None);
    }
}
