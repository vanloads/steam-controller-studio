//! A game's setup: one complete settings folder per game (`games/<game-id>/setup/`), the same kind
//! of folder a desktop profile is (`profiles/<n>/`: bindings, trackpads, sticks, gyro, haptics,
//! radial menu, virtual controller and the controller games see). Put in use with
//! `profiles::enter_context`; nothing from a desktop profile is ever laid under or over it.
//!
//! The **built-in game layout** ([`builtin_files`]) is fixed in code: buttons are their own
//! gamepad buttons (no remaps), left pad = left stick (absolute, press = L3), right pad = right
//! stick (camera, press = left mouse click), virtual controller on, controller Automatic, gyro off,
//! the features' own defaults for the rest. It has no file of its own, so it can't drift. A
//! game's folder is written from it the first time the game needs one ([`Games::ensure_setup`]),
//! and again on "Reset to the game layout". From then on the folder *is* the game's setup.
//!
//! "Standard game layout" on the Games page ([`is_standard`]) = no folder yet, or a folder that
//! still holds exactly the built-in layout.
//!
//! Also here: the one-time move of the older layered game files out of the way ([`migrate_old`]).

use super::*;
use crate::features::pad::{PROFILE_FILE as PAD_FILE, PadChoice, PadProfile};
use crate::features::trackpad::{PadSettings, TrackpadSettings};

/// A game's own setup folder, under `games/<game-id>/`.
pub const SETUP_DIR: &str = "setup";
/// Name shown for a game's own setup (next to its presets).
pub const SETUP_NAME: &str = "Game setup";

/// The built-in layout's trackpads.
pub fn builtin_trackpad() -> TrackpadSettings {
    TrackpadSettings {
        left: PadSettings { mode: Mode::Joystick, stick: StickSide::Left, stick_style: StickStyle::Absolute, stick_press: "L3".into(), ..Default::default() },
        right: PadSettings { mode: Mode::Joystick, stick: StickSide::Right, stick_style: StickStyle::Camera, stick_press: "Mouse:Left".into(), ..Default::default() },
    }
}

/// The built-in layout's virtual controller: on, Automatic.
pub fn builtin_pad() -> PadProfile {
    PadProfile { enabled: Some(true), controller: Some(PadChoice::Auto) }
}

/// The files the built-in layout writes: (setting name, its JSON). Settings not listed are left
/// out, so they are the features' own defaults (no remaps, gyro off, standard sticks, haptics and
/// radial menu).
pub fn builtin_files() -> Vec<(&'static str, serde_json::Value)> {
    vec![
        ("trackpad", serde_json::to_value(builtin_trackpad()).unwrap_or_default()),
        (PAD_FILE, serde_json::to_value(builtin_pad()).unwrap_or_default()),
    ]
}

/// Replaces `dir` with a fresh copy of the built-in layout.
pub fn write_builtin(dir: &Path) -> std::io::Result<()> {
    if dir.exists() {
        std::fs::remove_dir_all(dir)?;
    }
    std::fs::create_dir_all(dir)?;
    for (name, v) in builtin_files() {
        std::fs::write(dir.join(format!("{name}.json")), serde_json::to_string_pretty(&v).unwrap_or_default())?;
    }
    Ok(())
}

/// A setting file read the way its feature reads it, written back as JSON (so layout and
/// field order don't matter). None for settings the built-in layout doesn't write.
fn normalized(name: &str, path: &Path) -> Option<serde_json::Value> {
    match name {
        "trackpad" => serde_json::to_value(JsonStore::<TrackpadSettings>::read(path)).ok(),
        PAD_FILE => serde_json::to_value(JsonStore::<PadProfile>::read(path)).ok(),
        _ => None,
    }
}

/// True when `dir` is missing or still holds exactly the built-in layout (an empty bindings
/// file counts as none; left-over `.bad` / `.tmp` files are ignored).
pub fn is_standard(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else { return true };
    let builtin = builtin_files();
    let mut found = 0;
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(stem) = name.strip_suffix(".json") else { continue };
        if stem == "bindings" {
            if !crate::features::remap::BindingStore::load(e.path()).is_ok_and(|s| s.len() == 0) {
                return false;
            }
            continue;
        }
        match builtin.iter().find(|(n, _)| *n == stem) {
            Some((_, v)) if normalized(stem, &e.path()).as_ref() == Some(v) => found += 1,
            _ => return false,
        }
    }
    found == builtin.len()
}

/// Copies the settings `names` of another setup (a desktop profile's or a game's folder) into
/// `dir`, replacing what was there. The virtual controller's on/off is written out (a desktop
/// profile may leave it to the old app-wide switch, `global_pad`), and the controller choice
/// too (Automatic when the source has none), so the copy never depends on anything else.
pub fn copy_setup(from: &Path, dir: &Path, names: &[&str], global_pad: bool) -> std::io::Result<()> {
    if dir.exists() {
        std::fs::remove_dir_all(dir)?;
    }
    copy_settings(from, dir, names)?;
    let path = dir.join(format!("{PAD_FILE}.json"));
    let mut pad: PadProfile = JsonStore::read(&path);
    pad.enabled = Some(pad.enabled.unwrap_or(global_pad));
    pad.controller = Some(pad.controller.unwrap_or_default());
    std::fs::write(path, serde_json::to_string_pretty(&pad).unwrap_or_default())
}

/// The controller choice saved in a setup folder (Automatic when there is none yet).
pub fn controller_of(dir: &Path) -> PadChoice {
    JsonStore::<PadProfile>::read(&dir.join(format!("{PAD_FILE}.json"))).controller.unwrap_or_default()
}

impl Games {
    /// `games/<game>/setup/`.
    pub fn setup_dir(&self, game: &str) -> PathBuf {
        self.dir.join(game).join(SETUP_DIR)
    }

    /// The game's own setup folder, written from the built-in layout if it has none yet.
    pub fn ensure_setup(&self, game: &str) -> Result<PathBuf, String> {
        let dir = self.setup_dir(game);
        if !dir.exists() {
            write_builtin(&dir).map_err(|e| e.to_string())?;
        }
        if self.lib.with(|l| l.game(game).is_some_and(|g| !g.has_setup)) {
            self.lib.update(|l| {
                if let Ok(g) = l.game_mut(game) {
                    g.has_setup = true;
                }
            });
        }
        Ok(dir)
    }

    /// The settings folder `game` uses with `preset` (None or a deleted preset = its own setup,
    /// made if needed), as a context to put in use.
    pub fn context_for(&self, game: &Game, preset: Option<&str>) -> Result<Context, String> {
        let base = Context {
            dir: PathBuf::new(),
            game_id: game.id.clone(),
            game_name: game.name.clone(),
            exe: game.exe.clone(),
            preset_id: None,
            preset_name: SETUP_NAME.into(),
            color: None,
        };
        match preset.and_then(|p| game.presets.iter().find(|m| m.id == p)) {
            Some(m) => Ok(Context { dir: self.preset_dir(&game.id, &m.id), preset_id: Some(m.id.clone()), preset_name: m.name.clone(), color: m.color, ..base }),
            None => Ok(Context { dir: self.ensure_setup(&game.id)?, ..base }),
        }
    }
}

/// The one-time move away from the layered game model (first start of game setups). Moves the
/// app-wide game changes (`overrides.json` and their radial wheel), the old default layout
/// (`default/`) and every preset that held only game changes (`library_text` = the library file
/// as it was) into `games/old-<date>/`, kept but unused, and takes those presets out of `lib`.
/// Full presets, the library's games and the desktop profiles are left as they are. Returns true
/// when it changed anything (save `lib` then).
pub fn migrate_old(dir: &Path, lib: &mut Library, library_text: &str, date: &str) -> std::io::Result<bool> {
    let Some(gone) = lib.migrate(&overlay_presets(library_text)) else { return Ok(false) };
    let old = dir.join(format!("old-{date}"));
    let wheel = format!("{}.json", crate::features::overlay::WHEEL_FILE);
    let mut moves: Vec<(PathBuf, PathBuf)> = ["overrides.json", wheel.as_str(), "default"].iter().map(|n| (dir.join(n), old.join(n))).collect();
    for (gid, p) in &gone {
        let rel = Path::new(gid).join("presets").join(&p.id);
        moves.push((dir.join(&rel), old.join(rel)));
    }
    for (from, to) in moves.into_iter().filter(|(f, _)| f.exists()) {
        std::fs::create_dir_all(to.parent().unwrap_or(&old))?;
        std::fs::rename(&from, &to)?;
    }
    if !gone.is_empty() {
        // Their names, so the folders in old-<date> can still be told apart.
        let list: Vec<serde_json::Value> = gone.iter().map(|(g, p)| serde_json::json!({ "game": g, "preset": p.id, "name": p.name })).collect();
        std::fs::create_dir_all(&old)?;
        std::fs::write(old.join("presets.json"), serde_json::to_string_pretty(&list).unwrap_or_default())?;
    }
    Ok(true)
}

/// Today's date as `2026-12-04` (UTC).
pub fn today() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    crate::features::backup::utc_stamp(now)[..10].to_owned()
}
