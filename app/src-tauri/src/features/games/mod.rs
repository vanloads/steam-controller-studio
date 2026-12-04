//! Games page: the games found in the user's game folders, the **game changes** used in every
//! game, and optional **per-game presets**.
//!
//! The model: while a game is in front, **the active profile stays in use** (bindings, layers,
//! haptics, gyro, sticks, LED) and a small set of game changes is laid on top
//! ([`GameOverrides`], `profiles::set_overlay`): virtual controller on, left pad = left stick
//! (absolute, press = L3), right pad = right stick (camera, press = left mouse click). When the
//! game goes, the overlay goes and the profile is exactly as before.
//!
//! Where things live (app config folder):
//! - `games/overrides.json`: the app-wide game changes ("In games" on the Games page).
//! - `games/library.json`: the games ([`Library`]): id, name, main exe (or none yet), the folder
//!   it came from, hidden flag, its presets and which one is active (None = profile + game
//!   changes).
//! - `games/<game-id>/presets/<preset-id>/`: one preset. **Overlay** presets hold only
//!   `overrides.json`: this game's own game changes, still on top of the profile, including its
//!   own button remaps (`buttons.rs`; the first change makes a preset for them). **Full**
//!   presets (the older kind; no longer created from scratch, still read, copied and imported)
//!   hold a whole settings folder like `profiles/<n>/` and replace the profile while in use
//!   (`profiles::enter_context`).
//! - `games/default/`: the one layout older versions used for every game. Not used and left on
//!   disk; when there is no `overrides.json` yet, its joystick tuning and virtual-pad switch
//!   are carried into it ([`GameOverrides::migrated_from`]).
//! - `games/icons/<game-id>.png`: the exe's icon, extracted once.
//!
//! A game's id is a stable hash of its first main exe's normalised path ([`game_id`]); changing
//! which exe is the game keeps the id (and the presets).
//!
//! Privacy: games are found only by [`scan_folder`] over the folders the user chose (4 folder
//! levels deep, enough for Unreal's Binaries\Win64), and only when the user adds a folder or
//! presses Rescan. Icons and version info are read only from exes in that list (or one the user
//! picked). With "Controller games see: Automatic" (the default), Studio also checks which engine
//! files with fixed names sit next to a listed game's exe (or in Unreal's standard layout above
//! it), such as `UnityPlayer.dll`, `data.win`, `nw.dll` or `SDL3.dll`, and reads the version
//! number of three of them (`UnityPlayer.dll`, `SDL3.dll`, `nw.dll`); no file contents, when Game
//! mode starts for it and when its page is open ([`engine`]). Choosing Steam or Xbox reads
//! nothing. All of it stays on this PC. "Running now" means Game mode is on for that game; nothing else is watched.

use super::autoprofile::{Pick, exe_stem, normalize_path, path_forms, pick_blocking, same_path};
use super::profiles::{self, Context, Overlay, Profiles};
use super::trackpad::{Mode, PadOverride, StickSide, StickStyle};
use crate::store::JsonStore;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter, Manager};
use triton_hid::commands::Rgbw;

/// Event: the library changed (payload: [`GamesView`]).
pub const EVENT: &str = "games-changed";
/// Name shown for "no preset": the profile with the app-wide game changes.
pub const PROFILE_PLUS: &str = "Profile + game changes";
/// Folder levels searched below a game folder.
pub const SCAN_DEPTH: usize = 4;
/// Most files and folders looked at in one scan (keeps a huge drive from stalling).
const SCAN_LIMIT: usize = 50_000;
const MAX_PRESETS: usize = 32;
use crate::names::{MAX_NAME, clean_name as clean};
/// Library format: 2 = overlay model (old full presets no longer chosen automatically).
const LIBRARY_VERSION: u32 = 2;

mod buttons;
pub mod engine;
mod icon;
mod model;
mod presets;
mod scan;
pub use buttons::*;
pub use icon::*;
pub use model::*;
pub use presets::*;
pub use scan::*;

/// Exe icons and product names (Win32; only for exes in the library).
#[cfg_attr(not(windows), path = "win_linux.rs")]
pub mod win;

pub struct Games {
    dir: PathBuf,
    lib: JsonStore<Library>,
    overrides: JsonStore<GameOverrides>,
}

/// `<name>.json` holding a feature's own part of the game changes: in the overlay preset's folder
/// (`game` and `preset` given), else in the games folder (the app-wide game changes).
pub fn changes_file(app: &AppHandle, game: Option<&str>, preset: Option<&str>, name: &str) -> Option<PathBuf> {
    let g = app.try_state::<Games>()?;
    let dir = match (game, preset) {
        (Some(gid), Some(pid)) => g.preset_dir(gid, pid),
        _ => g.dir.clone(),
    };
    Some(dir.join(format!("{name}.json")))
}

/// What a game in front uses. Short-lived (made and put in use at once), so its size doesn't matter.
#[allow(clippy::large_enum_variant)]
pub enum Use {
    /// The active profile with game changes on top (the normal case).
    Overlay(Overlay),
    /// A game's full preset folder instead of the profile (the earlier kind).
    Folder(Context),
}

impl Games {
    /// A copy of the games list.
    pub fn library(&self) -> Library {
        self.lib.get()
    }

    fn preset_dir(&self, game: &str, preset: &str) -> PathBuf {
        self.dir.join(game).join("presets").join(preset)
    }
    fn icon_path(&self, game: &str) -> PathBuf {
        self.dir.join("icons").join(format!("{game}.png"))
    }

    /// The game changes of an overlay preset, or the app-wide ones.
    fn overrides_of(&self, game: Option<&str>, preset: Option<&str>) -> GameOverrides {
        match (game, preset) {
            (Some(g), Some(p)) => {
                let path = self.preset_dir(g, p).join(format!("{OVERRIDES}.json"));
                if !path.exists() {
                    return self.overrides.get();
                }
                let own: GameOverrides = JsonStore::read(&path);
                if own.follow {
                    GameOverrides { bindings: own.bindings, follow: true, ..self.overrides.get() }
                } else {
                    own
                }
            }
            _ => self.overrides.get(),
        }
    }

    /// What `game` uses with `preset` (an unknown preset = profile + game changes).
    fn resolve(&self, game: Option<&Game>, preset: Option<&str>, name_if_unknown: &str) -> Use {
        // The controller the game sees, from the game changes' choice. Automatic reads the
        // game's files, and only for a game in the list (as for its icon and name).
        let decide = |mut o: GameOverrides| {
            o.xinput = match o.choice() {
                PadChoice::Steam => false,
                PadChoice::Xbox => true,
                PadChoice::Auto => game.and_then(|g| engine::detect(&g.exe)) == Some(engine::PadApi::XInput),
            };
            o
        };
        let meta = game.and_then(|g| preset.and_then(|p| g.presets.iter().find(|m| m.id == p)));
        let (game_id, game_name) = match game {
            Some(g) => (g.id.clone(), g.name.clone()),
            None => (String::new(), name_if_unknown.to_owned()),
        };
        match meta {
            Some(m) if m.kind == PresetKind::Full => Use::Folder(Context {
                dir: self.preset_dir(&game_id, &m.id),
                game_id,
                game_name,
                preset_id: Some(m.id.clone()),
                preset_name: m.name.clone(),
                color: m.color,
            }),
            Some(m) => Use::Overlay(Overlay {
                overrides: decide(self.overrides_of(Some(&game_id), Some(&m.id))),
                game_id,
                game_name,
                preset_id: Some(m.id.clone()),
                preset_name: m.name.clone(),
            }),
            None => Use::Overlay(Overlay { game_id, game_name, preset_id: None, preset_name: PROFILE_PLUS.into(), overrides: decide(self.overrides.get()) }),
        }
    }
}

/// Puts a [`Use`] in use. Returns the LED colour to show: hand it to `profiles::confirm` on the
/// reader thread (with a click), or to `profiles::finish` anywhere else (through the link).
pub fn apply(app: &AppHandle, u: Use) -> anyhow::Result<Option<Rgbw>> {
    match u {
        Use::Overlay(o) => profiles::set_overlay(app, Some(o)),
        Use::Folder(c) => profiles::enter_context(app, c),
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct GameView {
    #[serde(flatten)]
    pub game: Game,
    pub running: bool,
    /// On the user's "Never a game" list.
    pub not_a_game: bool,
    /// Game mode is on for it and it runs as administrator (mouse / keys can't reach it).
    pub runs_as_admin: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct GamesView {
    pub games: Vec<GameView>,
    pub overrides: GameOverrides,
    pub folders: Vec<String>,
    /// The desktop profile in use (its name), which games build on.
    pub profile: String,
    /// The game that is on now and its preset: (game id, preset id).
    pub playing: Option<(String, Option<String>)>,
    /// A full preset folder is open (edits on the other pages go to it): (game id, preset id).
    pub editing: Option<(String, Option<String>)>,
}

fn view(app: &AppHandle) -> GamesView {
    let g = app.state::<Games>();
    let lib = g.lib.get();
    let cfg = super::autoprofile::game_config(app);
    let p = app.try_state::<Profiles>();
    let profile = p.as_ref().map(|p| p.get().profiles.get(p.active()).map(|x| x.name.clone()).unwrap_or_default()).unwrap_or_default();
    // The paths are resolved once here, not once per game (resolving touches the disk).
    let admin = super::autoprofile::admin_game(app);
    let admin = admin.as_deref().and_then(|p| lib.game_for(p)).map(|g| g.id.as_str());
    let never: Vec<String> = cfg.never.iter().flat_map(|n| path_forms(n)).collect();
    // "Running now" = Game mode is on for it (nothing else watches what runs).
    let playing = playing(app);
    let running = playing.as_ref().map(|p| p.0.as_str());
    GamesView {
        games: lib
            .games
            .iter()
            .map(|x| GameView {
                running: running == Some(x.id.as_str()),
                not_a_game: !never.is_empty() && !x.exe.is_empty() && path_forms(&x.exe).iter().any(|f| never.contains(f)),
                runs_as_admin: admin == Some(x.id.as_str()),
                game: x.clone(),
            })
            .collect(),
        overrides: g.overrides.get(),
        folders: cfg.folders,
        profile,
        playing,
        editing: p.and_then(|p| p.context()).map(|c| (c.game_id, c.preset_id)),
    }
}

fn changed(app: &AppHandle) -> GamesView {
    let v = view(app);
    let _ = app.emit(EVENT, &v);
    v
}

pub fn setup(app: &AppHandle) -> anyhow::Result<()> {
    let dir = app.path().app_config_dir()?.join("games");
    let ov_path = dir.join(format!("{OVERRIDES}.json"));
    let overrides = JsonStore::at(ov_path.clone());
    if !ov_path.exists() {
        // First start of the overlay model (or of games at all): the game changes, with the
        // earlier default layout's joystick tuning if there was one. games/default stays on disk.
        let o = GameOverrides::migrated_from(&dir.join("default"));
        overrides.update(|v| *v = o);
    }
    let lib = JsonStore::<Library>::at(dir.join("library.json"));
    let mut l = lib.get();
    if l.migrate() {
        lib.update(|v| *v = l);
    }
    app.manage(Games { dir, lib, overrides });
    Ok(())
}

/// What a game in front uses (from Game mode): its active preset, else the profile with the
/// app-wide game changes (also for a game in the folders that isn't in the list yet).
pub fn use_for_exe(app: &AppHandle, exe: Option<&str>) -> Option<Use> {
    let g = app.try_state::<Games>()?;
    let lib = g.lib.get();
    let game = exe.and_then(|e| lib.game_for(e));
    let fallback = exe.and_then(|e| Path::new(e).file_stem()).map_or("Game".to_string(), |s| s.to_string_lossy().into_owned());
    Some(g.resolve(game, game.and_then(|x| x.active_preset.as_deref()), &fallback))
}

/// True while the game on now is one the user left to Steam Input. Read when what is in use
/// changes (never per frame).
pub fn steam_handles(app: &AppHandle) -> bool {
    let Some(id) = profiles::game_id(app) else { return false };
    app.try_state::<Games>().is_some_and(|g| g.lib.with(|l| l.game(&id).is_some_and(|x| x.steam_input == SteamInputChoice::Steam)))
}

/// The game on now: (game id, its preset id), from the overlay or a full preset.
fn playing(app: &AppHandle) -> Option<(String, Option<String>)> {
    let p = app.try_state::<Profiles>()?;
    p.context().map(|c| (c.game_id, c.preset_id)).or_else(|| p.current_overlay().map(|o| (o.game_id, o.preset_id)))
}

/// Steam + RB / LB: the running game's next / previous preset ("profile + game changes" counts
/// as one). Returns what to use, the game's name and the preset's name, or a reason it can't.
pub fn cycle_running(app: &AppHandle, dir: i32) -> Result<(Use, String, String), String> {
    let (game_id, preset) = playing(app).ok_or("Not in Game mode")?;
    let g = app.state::<Games>();
    let mut lib = g.lib.get();
    let game = lib.game_mut(&game_id).map_err(|_| "This game isn't in your games list yet".to_string())?;
    if game.presets.is_empty() {
        return Err(format!("{} has no presets yet", game.name));
    }
    let ids: Vec<String> = game.presets.iter().map(|p| p.id.clone()).collect();
    let next = cycle(&ids, preset.as_deref(), dir);
    game.active_preset = next.clone();
    let name = game.name.clone();
    g.lib.update(|l| *l = lib);
    let lib = g.lib.get();
    let u = g.resolve(lib.game(&game_id), next.as_deref(), &name);
    let preset_name = match &u {
        Use::Overlay(o) => o.preset_name.clone(),
        Use::Folder(c) => c.preset_name.clone(),
    };
    changed(app);
    Ok((u, name, preset_name))
}

fn clean_name(name: &str) -> Result<String, String> {
    clean(name, MAX_NAME, false).ok_or_else(|| "a preset needs a name".to_string())
}

fn new_preset_id(game: &Game) -> String {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let mut id = format!("p{t:x}");
    while game.presets.iter().any(|p| p.id == id) {
        id.push('x');
    }
    id
}

fn setting_names(app: &AppHandle) -> Vec<&'static str> {
    app.try_state::<Profiles>().map(|p| p.setting_names()).unwrap_or_else(|| vec!["bindings"])
}

/// The end of every command that edits the library or the game changes: if the game on now
/// (`only_game`, or any) changed on disk (preset edited, renamed, deleted, picked) it is put in
/// use again; then the new view is sent ([`EVENT`]) and returned.
async fn refreshed(app: &AppHandle, only_game: Option<&str>) -> Result<GamesView, String> {
    if let Some((game_id, _)) = playing(app).filter(|(id, _)| only_game.is_none_or(|g| g == id.as_str())) {
        let g = app.state::<Games>();
        let lib = g.lib.get();
        let game = lib.game(&game_id);
        let name = app.try_state::<Profiles>().and_then(|p| p.current_overlay().map(|o| o.game_name).or(p.context().map(|c| c.game_name))).unwrap_or_default();
        let u = g.resolve(game, game.and_then(|x| x.active_preset.as_deref()), &name);
        profiles::finish(app, apply(app, u)).await?;
    }
    Ok(changed(app))
}

// ---------- Commands ----------

#[tauri::command]
pub fn get_games(app: AppHandle) -> GamesView {
    view(&app)
}

/// Scans every game folder (only those) and updates the list.
#[tauri::command]
pub async fn rescan_games(app: AppHandle) -> Result<GamesView, String> {
    let folders = super::autoprofile::game_config(&app).folders;
    let found: Vec<(String, Vec<Found>)> = tauri::async_runtime::spawn_blocking(move || {
        folders
            .into_iter()
            .map(|f| {
                let r = scan_folder(Path::new(&f));
                (f, r)
            })
            .collect()
    })
    .await
    .map_err(|e| e.to_string())?;
    let g = app.state::<Games>();
    let folders = super::autoprofile::game_config(&app).folders;
    g.lib.update(|l| {
        for (f, r) in found {
            l.merge(&f, r);
        }
        // A folder the user removed: its games go (unless they have presets).
        l.games.retain(|x| x.folder.is_empty() || !x.presets.is_empty() || folders.iter().any(|f| same_path(f, &x.folder)));
    });
    Ok(changed(&app))
}

/// Adds a game by hand (its exe), or chooses which exe a game is (`id`).
#[tauri::command]
pub fn set_game_exe(app: AppHandle, id: Option<String>, exe: String) -> Result<GamesView, String> {
    let exe = exe.trim().trim_matches('"').to_owned();
    if !Path::new(&exe).is_file() || !is_program(Path::new(&exe).file_name().map(|n| n.to_string_lossy()).unwrap_or_default().as_ref(), Path::new(&exe)) {
        return Err(if cfg!(windows) { "pick a program (.exe)" } else { "pick a program" }.into());
    }
    let g = app.state::<Games>();
    let mut lib = g.lib.get();
    match id {
        Some(id) => {
            let x = lib.game_mut(&id)?;
            x.exe = exe;
            x.exe_picked = true;
            let _ = std::fs::remove_file(g.icon_path(&id)); // the new exe's icon is read next time
        }
        None => {
            if lib.game_for(&exe).is_some() {
                return Err("that program is already in your games".into());
            }
            let name = win::product_name(&exe).unwrap_or_else(|| exe_stem(&exe));
            lib.games.push(Game { id: game_id(&exe), name, exe, exe_picked: true, ..Default::default() });
            lib.games.sort_by_key(|x| x.name.to_lowercase());
        }
    }
    g.lib.update(|l| *l = lib);
    Ok(changed(&app))
}

#[tauri::command]
pub fn set_game_hidden(app: AppHandle, id: String, hidden: bool) -> Result<GamesView, String> {
    let g = app.state::<Games>();
    let mut lib = g.lib.get();
    lib.game_mut(&id)?.hidden = hidden;
    g.lib.update(|l| *l = lib);
    Ok(changed(&app))
}

/// Who handles a game that forces Steam Input on. Applies now if that game is on.
#[tauri::command]
pub async fn set_steam_input_choice(app: AppHandle, id: String, choice: SteamInputChoice) -> Result<GamesView, String> {
    let g = app.state::<Games>();
    let mut lib = g.lib.get();
    lib.game_mut(&id)?.steam_input = choice;
    g.lib.update(|l| *l = lib);
    refreshed(&app, Some(&id)).await
}

/// Removes a game added by hand (and its presets).
#[tauri::command]
pub fn remove_game(app: AppHandle, id: String) -> Result<GamesView, String> {
    let g = app.state::<Games>();
    g.lib.update(|l| l.games.retain(|x| x.id != id));
    let _ = std::fs::remove_dir_all(g.dir.join(&id));
    let _ = std::fs::remove_file(g.icon_path(&id));
    Ok(changed(&app))
}

/// What Automatic finds for a game in the list, for its page: the engine and version, the file
/// that told, how it reads controllers and the controller it then gets. Looks at the game's
/// engine files ([`engine::identify`]) only when its page asks; None = nothing recognised.
#[derive(Debug, Clone, Serialize)]
pub struct Detected {
    pub engine: String,
    /// "" when no version is known.
    pub version: String,
    /// The engine file or folder that told (e.g. "UnityPlayer.dll").
    pub file: String,
    pub reads: &'static str,
    /// "steam" or "xbox".
    pub controller: &'static str,
}

#[tauri::command]
pub async fn game_detected(app: AppHandle, id: String) -> Option<Detected> {
    let exe = app.state::<Games>().lib.get().game(&id)?.exe.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let f = engine::identify(&exe)?;
        Some(Detected {
            engine: f.engine.into(),
            version: f.version,
            file: f.file.into(),
            reads: f.reads,
            controller: if f.api == engine::PadApi::Wgi { "steam" } else { "xbox" },
        })
    })
    .await
    .ok()?
}

/// The game's icon as a PNG data URL (extracted from its exe once, then cached).
#[tauri::command]
pub async fn game_icon(app: AppHandle, id: String) -> Option<String> {
    let g = app.state::<Games>();
    let path = g.icon_path(&id);
    let exe = g.lib.get().game(&id)?.exe.clone();
    if exe.is_empty() {
        return None;
    }
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(_) => {
            let png = tauri::async_runtime::spawn_blocking(move || win::icon_rgba(&exe, 64).map(|(w, h, px)| png_rgba(w, h, &px))).await.ok()??;
            let _ = std::fs::create_dir_all(path.parent()?);
            let _ = std::fs::write(&path, &png);
            png
        }
    };
    Some(format!("data:image/png;base64,{}", base64(&bytes)))
}

/// The game changes: app-wide (`game`/`preset` None) or an overlay preset's.
#[tauri::command]
pub fn get_overrides(app: AppHandle, game: Option<String>, preset: Option<String>) -> GameOverrides {
    app.state::<Games>().overrides_of(game.as_deref(), preset.as_deref())
}

/// Saves game changes (app-wide, or an overlay preset's) and re-applies them if in use.
#[tauri::command]
pub async fn set_overrides(app: AppHandle, game: Option<String>, preset: Option<String>, overrides: GameOverrides) -> Result<GamesView, String> {
    let mut o = overrides.clean();
    let g = app.state::<Games>();
    // The button remaps are changed only by their own commands (`buttons.rs`): a page holding
    // an older copy of the game changes can't undo them.
    match (&game, &preset) {
        (Some(gid), Some(pid)) => {
            let lib = g.lib.get();
            let m = lib.game(gid).and_then(|x| x.presets.iter().find(|p| &p.id == pid)).ok_or("that preset is gone")?;
            if m.kind != PresetKind::Overlay {
                return Err("that preset is a full copy; edit it with Edit".into());
            }
            o.bindings = g.overrides_of(Some(gid), Some(pid)).bindings;
            o.follow = false; // the game's own settings from now on
            g.write_overrides(gid, pid, &o)?;
        }
        _ => g.overrides.update(|v| {
            o.follow = false;
            o.bindings = std::mem::take(&mut v.bindings);
            *v = o;
        }),
    }
    refreshed(&app, None).await
}

/// Back to the standard game changes (app-wide; button remaps in them stay).
#[tauri::command]
pub async fn reset_overrides(app: AppHandle) -> Result<GamesView, String> {
    set_overrides(app, None, None, GameOverrides::default()).await
}

/// `from`: "profile" (a new preset: the app-wide game changes, to change for this game) or
/// "<game-id>/<preset-id>" (a copy of another preset, either kind).
#[tauri::command]
pub async fn create_preset(app: AppHandle, game: String, name: String, from: String) -> Result<GamesView, String> {
    let name = clean_name(&name)?;
    let names = setting_names(&app);
    let g = app.state::<Games>();
    let mut lib = g.lib.get();
    let (src, kind, color) = match from.split_once('/') {
        Some((gid, pid)) => {
            let m = lib.game(gid).and_then(|x| x.presets.iter().find(|p| p.id == pid)).ok_or("that preset is gone")?;
            (Some(g.preset_dir(gid, pid)), m.kind, m.color)
        }
        None => (None, PresetKind::Overlay, None),
    };
    let entry = lib.game_mut(&game)?;
    if entry.presets.len() >= MAX_PRESETS {
        return Err(format!("at most {MAX_PRESETS} presets per game"));
    }
    let id = new_preset_id(entry);
    let dir = g.preset_dir(&game, &id);
    match (&src, kind) {
        (Some(s), PresetKind::Full) => copy_settings(s, &dir, &names).map_err(|e| e.to_string())?,
        (Some(s), PresetKind::Overlay) => copy_settings(s, &dir, &[OVERRIDES]).map_err(|e| e.to_string())?,
        (None, _) => {
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            std::fs::write(dir.join(format!("{OVERRIDES}.json")), serde_json::to_string_pretty(&g.overrides.get()).unwrap_or_default()).map_err(|e| e.to_string())?;
        }
    }
    entry.presets.push(PresetMeta { id: id.clone(), name, color, kind });
    entry.active_preset = Some(id);
    g.lib.update(|l| *l = lib);
    refreshed(&app, Some(&game)).await
}

#[tauri::command]
pub async fn rename_preset(app: AppHandle, game: String, preset: String, name: String) -> Result<GamesView, String> {
    let name = clean_name(&name)?;
    let g = app.state::<Games>();
    let mut lib = g.lib.get();
    lib.game_mut(&game)?.presets.iter_mut().find(|p| p.id == preset).ok_or("that preset is gone")?.name = name;
    g.lib.update(|l| *l = lib);
    refreshed(&app, Some(&game)).await
}

#[tauri::command]
pub async fn delete_preset(app: AppHandle, game: String, preset: String) -> Result<GamesView, String> {
    let g = app.state::<Games>();
    let mut lib = g.lib.get();
    let entry = lib.game_mut(&game)?;
    entry.presets.retain(|p| p.id != preset);
    if entry.active_preset.as_deref() == Some(preset.as_str()) {
        entry.active_preset = None;
    }
    g.lib.update(|l| *l = lib);
    let view = refreshed(&app, Some(&game)).await?; // in use: back to profile + game changes
    let _ = std::fs::remove_dir_all(g.preset_dir(&game, &preset));
    Ok(view)
}

/// Picks the preset a game uses (None = profile + game changes). Applies now if that game is on.
#[tauri::command]
pub async fn set_active_preset(app: AppHandle, game: String, preset: Option<String>) -> Result<GamesView, String> {
    let g = app.state::<Games>();
    let mut lib = g.lib.get();
    let entry = lib.game_mut(&game)?;
    if preset.as_ref().is_some_and(|p| !entry.presets.iter().any(|m| &m.id == p)) {
        return Err("that preset is gone".into());
    }
    entry.active_preset = preset;
    g.lib.update(|l| *l = lib);
    refreshed(&app, Some(&game)).await
}

/// Light colour of a full preset (overlay presets keep the profile's light).
#[tauri::command]
pub async fn set_preset_color(app: AppHandle, game: String, preset: String, color: Option<Rgbw>) -> Result<GamesView, String> {
    let m = triton_hid::commands::LED_CHANNEL_MAX;
    let color = color.map(|c| Rgbw { r: c.r.min(m), g: c.g.min(m), b: c.b.min(m), w: c.w.min(m) });
    let g = app.state::<Games>();
    let mut lib = g.lib.get();
    lib.game_mut(&game)?.presets.iter_mut().find(|x| x.id == preset).ok_or("that preset is gone")?.color = color;
    g.lib.update(|l| *l = lib);
    refreshed(&app, Some(&game)).await
}

/// Opens a full preset for editing: the Controller, Trackpads, Sticks, Gyro and Haptics pages
/// (and the controller) use it until another profile or game takes over.
#[tauri::command]
pub async fn edit_preset(app: AppHandle, game: String, preset: String) -> Result<GamesView, String> {
    let g = app.state::<Games>();
    let lib = g.lib.get();
    let entry = lib.game(&game).ok_or("that game isn't in the list")?;
    match g.resolve(Some(entry), Some(&preset), "") {
        Use::Folder(c) => profiles::finish(&app, profiles::enter_context(&app, c)).await?,
        Use::Overlay(_) => return Err("this preset only holds game changes; change them on the Games page".into()),
    };
    Ok(changed(&app))
}

/// Saves a preset as a .json file the user picks.
#[tauri::command]
pub async fn export_preset(app: AppHandle, game: String, preset: String) -> Result<Option<String>, String> {
    let names = setting_names(&app);
    let g = app.state::<Games>();
    let lib = g.lib.get();
    let x = lib.game(&game).ok_or("that game isn't in the list")?;
    let m = x.presets.iter().find(|m| m.id == preset).ok_or("that preset is gone")?;
    let title = format!("{} - {}", x.name, m.name);
    let keys: Vec<&str> = if m.kind == PresetKind::Overlay { vec![OVERRIDES] } else { names };
    let doc = pack(&g.preset_dir(&game, &preset), &title, m.color, &keys);
    let file: String = title.chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { '_' }).collect();
    let Some(path) = pick_blocking(&app, Pick::SaveJson(format!("{file}.json"))).await else {
        return Ok(None);
    };
    std::fs::write(&path, serde_json::to_string_pretty(&doc).unwrap_or_default()).map_err(|e| e.to_string())?;
    Ok(Some(path))
}

/// What [`import_preset`] did: imported it (`view`), or found program / website launches or macros in it
/// and is waiting for [`finish_preset_import`] (`view` None, `launches` listed, `macros` counted).
#[derive(Serialize)]
pub struct PresetImport {
    pub view: Option<GamesView>,
    pub launches: Vec<crate::features::launches::Launch>,
    pub macros: usize,
}

/// A picked preset with launches or macros in it, waiting for the user: (game id, file text).
static PENDING_IMPORT: std::sync::Mutex<Option<(String, String)>> = std::sync::Mutex::new(None);

/// Adds a preset from a .json file the user picks (made by Export). A preset whose remaps or
/// radial menu start programs or open websites, or that has macros, isn't added yet: both are returned for
/// the user to see, and [`finish_preset_import`] adds it (with or without them).
#[tauri::command]
pub async fn import_preset(app: AppHandle, game: String) -> Result<Option<PresetImport>, String> {
    let Some(path) = pick_blocking(&app, Pick::OpenJson).await else {
        return Ok(None);
    };
    let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let launches = preset_launches(&text, &setting_names(&app)).map_err(|e| format!("{e:#}"))?;
    let macros = preset_macros(&text, &setting_names(&app)).map_err(|e| format!("{e:#}"))?;
    if !launches.is_empty() || macros > 0 {
        *PENDING_IMPORT.lock().unwrap_or_else(|e| e.into_inner()) = Some((game, text));
        return Ok(Some(PresetImport { view: None, launches, macros }));
    }
    Ok(Some(PresetImport { view: Some(add_imported(&app, &game, &text, false)?), launches, macros }))
}

/// The answer to a preset [`import_preset`] held back: `import` false drops it; true adds it,
/// with its program / website launches only if `keep_launches`.
#[tauri::command]
pub async fn finish_preset_import(app: AppHandle, import: bool, keep_launches: bool) -> Result<Option<GamesView>, String> {
    let pending = PENDING_IMPORT.lock().unwrap_or_else(|e| e.into_inner()).take();
    if !import {
        return Ok(None);
    }
    let (game, text) = pending.ok_or("pick the preset file again")?;
    add_imported(&app, &game, &text, keep_launches).map(Some)
}

fn add_imported(app: &AppHandle, game: &str, text: &str, keep_launches: bool) -> Result<GamesView, String> {
    let names = setting_names(app);
    let g = app.state::<Games>();
    let mut lib = g.lib.get();
    let entry = lib.game_mut(game)?;
    if entry.presets.len() >= MAX_PRESETS {
        return Err(format!("at most {MAX_PRESETS} presets per game"));
    }
    let id = new_preset_id(entry);
    let dir = g.preset_dir(game, &id);
    let (name, color, kind) = unpack(text, &dir, &names, keep_launches).map_err(|e| {
        let _ = std::fs::remove_dir_all(&dir);
        format!("{e:#}")
    })?;
    entry.presets.push(PresetMeta { id, name, color, kind });
    g.lib.update(|l| *l = lib);
    Ok(changed(app))
}

#[cfg(test)]
mod tests;
