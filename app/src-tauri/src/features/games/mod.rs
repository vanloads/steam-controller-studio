//! Games page: the games found in the user's game folders, and each game's own **setup**.
//!
//! The model: Game mode never builds on a desktop profile. Each game has one complete settings
//! folder of its own, the same kind of folder a desktop profile is, made from the fixed
//! **built-in game layout** the first time it is needed (`setup.rs`). While Game mode is on for a
//! game (or its setup is open for editing), that folder is in use (`profiles::enter_context`):
//! the Controller page and the other pages show and edit it, with a "Game: <name>" banner. A
//! desktop profile change never reaches a game, and a game's change never reaches a profile.
//! A game may also have **presets**: more complete folders, picked on the Games page or cycled
//! with Steam + RB / LB.
//!
//! Where things live (app config folder):
//! - `games/library.json`: the games ([`Library`]): id, name, main exe (or none yet), the folder
//!   it came from, hidden flag, its presets and which setup it uses (None = its own setup).
//! - `games/<game-id>/setup/`: the game's own setup (like `profiles/<n>/`).
//! - `games/<game-id>/presets/<preset-id>/`: one preset (a whole folder like the setup).
//! - `games/icons/<game-id>.png`: the exe's icon, extracted once.
//! - `games/old-<date>/`: files of the older layered model, moved aside once and not used
//!   ([`setup::migrate_old`]).
//!
//! A game's id is a stable hash of its first main exe's normalised path ([`game_id`]); changing
//! which exe is the game keeps the id (and the setup and presets).
//!
//! Privacy: games are found only by [`scan_folder`] over the folders the user chose (4 folder
//! levels deep, enough for Unreal's Binaries\Win64), and only when the user adds a folder or
//! presses Rescan. Icons and version info are read only from exes in that list (or one the user
//! picked). With "Controller games see: Automatic" (the default), Studio also checks which engine
//! files with fixed names sit next to a listed game's exe (or in Unreal's standard layout above
//! it), such as `UnityPlayer.dll`, `data.win`, `nw.dll` or `SDL3.dll`, and reads the version
//! number of three of them (`UnityPlayer.dll`, `SDL3.dll`, `nw.dll`); no file contents, when its
//! setup is put in use and when its page is open ([`engine`]). Choosing Steam or Xbox reads
//! nothing. All of it stays on this PC. "Running now" means the game's setup is in use; nothing
//! else is watched.

use super::autoprofile::{Pick, exe_stem, normalize_path, path_forms, pick_blocking, same_path};
use super::pad::PadChoice;
use super::profiles::{self, Context, Profiles};
use super::trackpad::{Mode, StickSide, StickStyle};
use crate::store::JsonStore;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter, Manager};
use triton_hid::commands::Rgbw;

/// Event: the library changed (payload: [`GamesView`]).
pub const EVENT: &str = "games-changed";
/// Folder levels searched below a game folder.
pub const SCAN_DEPTH: usize = 4;
/// Most files and folders looked at in one scan (keeps a huge drive from stalling).
const SCAN_LIMIT: usize = 50_000;
const MAX_PRESETS: usize = 32;
use crate::names::{MAX_NAME, clean_name as clean};
/// Library format: 3 = game setups (older overlay presets moved aside).
const LIBRARY_VERSION: u32 = 3;

pub mod engine;
mod icon;
mod model;
mod presets;
mod scan;
pub mod setup;
pub use icon::*;
pub use model::*;
pub use presets::*;
pub use scan::*;
pub use setup::{SETUP_NAME, is_standard};

/// Exe icons and product names (Win32; only for exes in the library).
#[cfg_attr(not(windows), path = "win_linux.rs")]
pub mod win;

pub struct Games {
    dir: PathBuf,
    lib: JsonStore<Library>,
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

    /// The folder `game` uses now (its active preset's, else its own setup's; may not exist yet).
    fn dir_in_use(&self, game: &Game) -> PathBuf {
        match game.active_preset.as_deref().filter(|p| game.presets.iter().any(|m| m.id == *p)) {
            Some(p) => self.preset_dir(&game.id, p),
            None => self.setup_dir(&game.id),
        }
    }

    /// The game an exe belongs to; a program that isn't in the list yet is added (by hand, as
    /// "Add a game" does), so it gets a setup like any other game.
    fn game_for_exe(&self, exe: &str) -> Game {
        if let Some(g) = self.lib.with(|l| l.game_for(exe).cloned()) {
            return g;
        }
        let name = win::product_name(exe).unwrap_or_else(|| exe_stem(exe));
        let g = Game { id: game_id(exe), name, exe: exe.to_owned(), ..Default::default() };
        self.lib.update(|l| {
            if l.game(&g.id).is_none() {
                l.games.push(g.clone());
                l.games.sort_by_key(|x| x.name.to_lowercase());
            }
        });
        g
    }
}

/// Puts a game's setup in use. Returns the LED colour to show: hand it to `profiles::confirm`
/// on the reader thread (with a click), or to `profiles::finish` anywhere else (through the link).
pub fn apply(app: &AppHandle, c: Context) -> anyhow::Result<Option<Rgbw>> {
    profiles::enter_context(app, c)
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
    /// Its own setup is still the built-in game layout (or not made yet).
    pub standard: bool,
    /// Which controller the setup it uses gives games.
    pub controller: PadChoice,
}

#[derive(Debug, Clone, Serialize)]
pub struct GamesView {
    pub games: Vec<GameView>,
    pub folders: Vec<String>,
    /// The game whose setup is in use and its preset: (game id, preset id).
    pub playing: Option<(String, Option<String>)>,
}

fn view(app: &AppHandle) -> GamesView {
    let g = app.state::<Games>();
    let lib = g.lib.get();
    let cfg = super::autoprofile::game_config(app);
    // The paths are resolved once here, not once per game (resolving touches the disk).
    let admin = super::autoprofile::admin_game(app);
    let admin = admin.as_deref().and_then(|p| lib.game_for(p)).map(|g| g.id.as_str());
    let never: Vec<String> = cfg.never.iter().flat_map(|n| path_forms(n)).collect();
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
                standard: !x.has_setup || is_standard(&g.setup_dir(&x.id)),
                controller: setup::controller_of(&g.dir_in_use(x)),
                game: x.clone(),
            })
            .collect(),
        folders: cfg.folders,
        playing,
    }
}

fn changed(app: &AppHandle) -> GamesView {
    let v = view(app);
    let _ = app.emit(EVENT, &v);
    v
}

pub fn setup(app: &AppHandle) -> anyhow::Result<()> {
    let dir = app.path().app_config_dir()?.join("games");
    let lib_path = dir.join("library.json");
    let text = std::fs::read_to_string(&lib_path).unwrap_or_default();
    let lib = JsonStore::<Library>::at(lib_path);
    let mut l = lib.get();
    match setup::migrate_old(&dir, &mut l, &text, &setup::today()) {
        Ok(true) => lib.update(|v| *v = l),
        Ok(false) => {}
        Err(e) => eprintln!("games: moving the old game files aside failed: {e:#}"),
    }
    app.manage(Games { dir, lib });
    Ok(())
}

/// What a game in front uses (from Game mode): its active preset, else its own setup (made
/// from the built-in layout the first time). A program not in the list yet is added to it.
pub fn use_for_exe(app: &AppHandle, exe: Option<&str>) -> anyhow::Result<Context> {
    let g = app.try_state::<Games>().ok_or_else(|| anyhow::anyhow!("games aren't ready"))?;
    let exe = exe.filter(|e| !e.is_empty()).ok_or_else(|| anyhow::anyhow!("no program in front"))?;
    let game = g.game_for_exe(exe);
    let c = g.context_for(&game, game.active_preset.as_deref()).map_err(anyhow::Error::msg)?;
    let _ = app.emit(EVENT, view(app));
    Ok(c)
}

/// True while the game on now is one the user left to Steam Input. Read when what is in use
/// changes (never per frame).
pub fn steam_handles(app: &AppHandle) -> bool {
    let Some(id) = profiles::game_id(app) else { return false };
    app.try_state::<Games>().is_some_and(|g| g.lib.with(|l| l.game(&id).is_some_and(|x| x.steam_input == SteamInputChoice::Steam)))
}

/// The game whose setup is in use: (game id, its preset id).
fn playing(app: &AppHandle) -> Option<(String, Option<String>)> {
    profiles::game_context(app).map(|c| (c.game_id, c.preset_id))
}

/// Steam + RB / LB: the running game's next / previous setup (its own setup counts as one).
/// Returns what to use, the game's name and the setup's name, or a reason it can't.
pub fn cycle_running(app: &AppHandle, dir: i32) -> Result<(Context, String, String), String> {
    let (game_id, preset) = playing(app).ok_or("Not in Game mode")?;
    let g = app.state::<Games>();
    let mut lib = g.lib.get();
    let game = lib.game_mut(&game_id).map_err(|_| "This game isn't in your games list yet".to_string())?;
    if game.presets.is_empty() {
        return Err(format!("{} has no presets yet", game.name));
    }
    let ids: Vec<String> = game.presets.iter().map(|p| p.id.clone()).collect();
    game.active_preset = cycle(&ids, preset.as_deref(), dir);
    let game = game.clone();
    g.lib.update(|l| *l = lib);
    let c = g.context_for(&game, game.active_preset.as_deref())?;
    let preset_name = c.preset_name.clone();
    changed(app);
    Ok((c, game.name, preset_name))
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

/// The end of every command that changes a game's setups: if the game in use (`only_game`, or
/// any) changed on disk (setup reset or copied, preset edited, renamed, deleted, picked) it is
/// put in use again; then the new view is sent ([`EVENT`]) and returned.
async fn refreshed(app: &AppHandle, only_game: Option<&str>) -> Result<GamesView, String> {
    if let Some((game_id, _)) = playing(app).filter(|(id, _)| only_game.is_none_or(|g| g == id.as_str())) {
        let g = app.state::<Games>();
        let game = g.lib.get().game(&game_id).cloned();
        if let Some(game) = game {
            let c = g.context_for(&game, game.active_preset.as_deref())?;
            profiles::finish(app, apply(app, c)).await?;
        }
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
        // A folder the user removed: its games go (unless they have a setup or presets).
        l.games.retain(|x| x.folder.is_empty() || x.has_setup || !x.presets.is_empty() || folders.iter().any(|f| same_path(f, &x.folder)));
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

/// Removes a game added by hand (and its setup and presets).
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

/// Opens a game's setup (`preset` None = its own, made from the built-in layout if needed; or
/// one of its presets) so the Controller page and the other pages show and edit it. The game's
/// pick of setup becomes that one. It stays in use until a desktop profile is chosen.
#[tauri::command]
pub async fn open_game_setup(app: AppHandle, game: String, preset: Option<String>) -> Result<GamesView, String> {
    let g = app.state::<Games>();
    let mut lib = g.lib.get();
    let entry = lib.game_mut(&game)?;
    if preset.as_ref().is_some_and(|p| !entry.presets.iter().any(|m| &m.id == p)) {
        return Err("that preset is gone".into());
    }
    entry.active_preset = preset;
    let entry = entry.clone();
    g.lib.update(|l| *l = lib);
    let c = g.context_for(&entry, entry.active_preset.as_deref())?;
    profiles::finish(&app, apply(&app, c)).await?;
    Ok(changed(&app))
}

/// "Reset to the game layout": the game's own setup becomes the built-in layout again.
#[tauri::command]
pub async fn reset_game_setup(app: AppHandle, game: String) -> Result<GamesView, String> {
    let g = app.state::<Games>();
    if g.lib.get().game(&game).is_none() {
        return Err("that game isn't in the list".into());
    }
    setup::write_builtin(&g.setup_dir(&game)).map_err(|e| e.to_string())?;
    g.lib.update(|l| {
        if let Ok(x) = l.game_mut(&game) {
            x.has_setup = true;
        }
    });
    refreshed(&app, Some(&game)).await
}

/// "Copy setup from...": a one-time copy into the game's own setup, replacing it. `from` is
/// "game:<id>" (that game's own setup; the built-in layout if it has none yet) or
/// "profile:<n>" (desktop profile n, 0-based). Nothing stays linked afterwards.
#[tauri::command]
pub async fn copy_game_setup(app: AppHandle, game: String, from: String) -> Result<GamesView, String> {
    let names = setting_names(&app);
    let g = app.state::<Games>();
    if g.lib.get().game(&game).is_none() {
        return Err("that game isn't in the list".into());
    }
    let src = match from.split_once(':') {
        Some(("game", id)) if id == game => return Err("pick another game".into()),
        Some(("game", id)) => g.lib.get().game(id).map(|_| g.setup_dir(id)).ok_or("that game isn't in the list")?,
        Some(("profile", n)) => {
            let i: usize = n.parse().map_err(|_| "unknown profile".to_string())?;
            let p = app.try_state::<Profiles>().ok_or("profiles aren't ready")?;
            if i >= profiles::SLOTS {
                return Err("unknown profile".into());
            }
            p.bindings_path(i).parent().map(Path::to_path_buf).ok_or("unknown profile")?
        }
        _ => return Err("pick a game or a profile to copy from".into()),
    };
    let dst = g.setup_dir(&game);
    if src.exists() {
        let global_pad = app.try_state::<crate::settings::SettingsFile>().is_some_and(|f| f.with(|s| s.virtual_pad));
        setup::copy_setup(&src, &dst, &names, global_pad).map_err(|e| e.to_string())?;
    } else {
        setup::write_builtin(&dst).map_err(|e| e.to_string())?;
    }
    g.lib.update(|l| {
        if let Ok(x) = l.game_mut(&game) {
            x.has_setup = true;
        }
    });
    refreshed(&app, Some(&game)).await
}

/// A new preset for a game, picked at once. `from`: "setup" (a copy of the game's own setup)
/// or "<game-id>/<preset-id>" (a copy of a preset, of this game or another).
#[tauri::command]
pub async fn create_preset(app: AppHandle, game: String, name: String, from: String) -> Result<GamesView, String> {
    let name = clean_name(&name)?;
    let names = setting_names(&app);
    let g = app.state::<Games>();
    let (src, color) = match from.split_once('/') {
        Some((gid, pid)) => {
            let lib = g.lib.get();
            let m = lib.game(gid).and_then(|x| x.presets.iter().find(|p| p.id == pid)).ok_or("that preset is gone")?;
            (g.preset_dir(gid, pid), m.color)
        }
        None => (g.ensure_setup(&game)?, None),
    };
    let mut lib = g.lib.get();
    let entry = lib.game_mut(&game)?;
    if entry.presets.len() >= MAX_PRESETS {
        return Err(format!("at most {MAX_PRESETS} presets per game"));
    }
    let id = new_preset_id(entry);
    copy_settings(&src, &g.preset_dir(&game, &id), &names).map_err(|e| e.to_string())?;
    entry.presets.push(PresetMeta { id: id.clone(), name, color });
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
    let view = refreshed(&app, Some(&game)).await?; // in use: back to the game's own setup
    let _ = std::fs::remove_dir_all(g.preset_dir(&game, &preset));
    Ok(view)
}

/// Picks the setup a game uses (None = its own setup). Applies now if that game is on.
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

/// Light colour of a preset (None = the Light page's colour).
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

/// Saves a preset (None: the game's own setup) as a .json file the user picks.
#[tauri::command]
pub async fn export_preset(app: AppHandle, game: String, preset: Option<String>) -> Result<Option<String>, String> {
    let names = setting_names(&app);
    let g = app.state::<Games>();
    let lib = g.lib.get();
    let x = lib.game(&game).ok_or("that game isn't in the list")?;
    let (dir, name, color) = match &preset {
        Some(p) => {
            let m = x.presets.iter().find(|m| &m.id == p).ok_or("that preset is gone")?;
            (g.preset_dir(&game, p), m.name.clone(), m.color)
        }
        None => (g.ensure_setup(&game)?, SETUP_NAME.to_string(), None),
    };
    let title = format!("{} - {}", x.name, name);
    let doc = pack(&dir, &title, color, &names);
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
    let (name, color) = unpack(text, &dir, &names, keep_launches).map_err(|e| {
        let _ = std::fs::remove_dir_all(&dir);
        format!("{e:#}")
    })?;
    entry.presets.push(PresetMeta { id, name, color });
    g.lib.update(|l| *l = lib);
    Ok(changed(app))
}

#[cfg(test)]
mod tests;
