//! A game's own button remaps: the "Game buttons" page, opened from a game with Steam + Y
//! (`features::ingame`) or from the Games page.
//!
//! They live in the game changes (`GameOverrides::bindings`) of the game's own overlay preset,
//! which is made (and picked) the first time a button is changed for that game: a copy of the
//! app-wide game changes named [`BUTTONS_PRESET`]. While the game is on they are laid over the
//! profile's bindings (`profiles::Profiles::lay`); buttons without one keep the profile's. The
//! profile itself is never changed here. A game set to an older full-copy preset has its own
//! complete bindings already, edited on the Controller page while it is in use, so it is
//! refused here with a message saying so.

use super::*;
use crate::features::actions::{ActionSet, ButtonBinding};
use crate::features::remap::BindingStore;

/// Name of the preset made the first time a game's buttons are changed.
pub const BUTTONS_PRESET: &str = "This game's buttons";
const FULL_PRESET: &str = "This game uses a full copy of a profile. Change its buttons on the Controller page while it is on.";

/// What the Game buttons page shows.
#[derive(Debug, Clone, Serialize)]
pub struct GameButtons {
    pub game_id: String,
    pub game_name: String,
    /// The game's preset holding its changes; None = none yet (made on the first change).
    pub preset_id: Option<String>,
    pub preset_name: Option<String>,
    /// The game uses an older full-copy preset (its buttons are that preset's own).
    pub full: bool,
    /// Game mode is on for this game now.
    pub playing: bool,
    /// The desktop profile's name and its bindings: what the game builds on.
    pub profile: String,
    pub profile_actions: ActionSet,
    /// This game's own remaps.
    pub bindings: Vec<ButtonBinding>,
}

impl Games {
    fn overrides_path(&self, game: &str, preset: &str) -> PathBuf {
        self.preset_dir(game, preset).join(format!("{OVERRIDES}.json"))
    }

    /// Saves an overlay preset's game changes.
    pub(super) fn write_overrides(&self, game: &str, preset: &str, o: &GameOverrides) -> Result<(), String> {
        let path = self.overrides_path(game, preset);
        std::fs::create_dir_all(path.parent().unwrap_or(&self.dir)).map_err(|e| e.to_string())?;
        crate::features::backup::write_atomic(&path, &serde_json::to_string_pretty(o).unwrap_or_default()).map_err(|e| e.to_string())
    }

    /// The preset a game's buttons are saved in now: its active overlay preset (None = profile
    /// + app-wide game changes, no preset yet). A full preset is refused.
    fn buttons_preset(game: &Game) -> Result<Option<&PresetMeta>, String> {
        match game.active_preset.as_deref().and_then(|a| game.presets.iter().find(|p| p.id == a)) {
            Some(m) if m.kind == PresetKind::Full => Err(FULL_PRESET.into()),
            m => Ok(m),
        }
    }

    /// The game's own overlay preset for button changes, made and picked the first time (a copy
    /// of the app-wide game changes, so nothing else about the game changes). Returns its id.
    pub fn ensure_buttons_preset(&self, game_id: &str) -> Result<String, String> {
        let mut lib = self.lib.get();
        let entry = lib.game_mut(game_id)?;
        if let Some(m) = Self::buttons_preset(entry)? {
            return Ok(m.id.clone());
        }
        if entry.presets.len() >= MAX_PRESETS {
            return Err(format!("{} has {MAX_PRESETS} presets already; delete one on the Games page first", entry.name));
        }
        let id = new_preset_id(entry);
        self.write_overrides(game_id, &id, &self.overrides.get())?;
        entry.presets.push(PresetMeta { id: id.clone(), name: BUTTONS_PRESET.into(), color: None, kind: PresetKind::Overlay });
        entry.active_preset = Some(id.clone());
        self.lib.update(|l| *l = lib);
        Ok(id)
    }

    /// Changes a game's own button remaps (in its own preset, made if needed) and saves them.
    pub fn edit_buttons(&self, game_id: &str, edit: impl FnOnce(&mut GameOverrides) -> anyhow::Result<()>) -> Result<(), String> {
        let preset = self.ensure_buttons_preset(game_id)?;
        let mut o = self.overrides_of(Some(game_id), Some(&preset));
        edit(&mut o).map_err(|e| format!("{e:#}"))?;
        self.write_overrides(game_id, &preset, &o.clean())
    }

    /// A game's own remaps and where they are kept (nothing is made).
    pub fn buttons_of(&self, game_id: &str) -> Result<(Game, Option<PresetMeta>, Vec<ButtonBinding>), String> {
        let lib = self.lib.get();
        let game = lib.game(game_id).ok_or("that game isn't in your games list")?;
        let (meta, full) = match Self::buttons_preset(game) {
            Ok(m) => (m.cloned(), false),
            Err(_) => (None, true),
        };
        let bindings = match (&meta, full) {
            (Some(m), _) => self.overrides_of(Some(game_id), Some(&m.id)).bindings,
            (None, false) => self.overrides.get().bindings,
            (None, true) => Vec::new(),
        };
        Ok((game.clone(), meta, bindings))
    }
}

fn buttons_view(app: &AppHandle, game_id: &str) -> Result<GameButtons, String> {
    let g = app.state::<Games>();
    let (game, meta, bindings) = g.buttons_of(game_id)?;
    let full = Games::buttons_preset(&game).is_err();
    // The desktop profile's own bindings (also while a full preset is open for editing).
    let (profile, profile_actions) = match app.try_state::<Profiles>() {
        Some(p) => {
            let i = p.active();
            let name = p.get().profiles.get(i).map(|x| x.name.clone()).unwrap_or_default();
            (name, BindingStore::load(p.bindings_path(i)).map(|s| s.actions().clone()).unwrap_or_default())
        }
        None => (String::new(), ActionSet::default()),
    };
    Ok(GameButtons {
        playing: playing(app).is_some_and(|(id, _)| id == game_id),
        game_id: game.id,
        game_name: game.name,
        preset_id: meta.as_ref().map(|m| m.id.clone()),
        preset_name: meta.map(|m| m.name),
        full,
        profile,
        profile_actions,
        bindings,
    })
}

/// After an edit: the game is put in use again if it is on (so the engine gets the new layer),
/// the Games page hears of it, and the page gets its new view.
async fn edited(app: &AppHandle, game: &str, r: Result<(), String>) -> Result<GameButtons, String> {
    r?;
    refreshed(app, Some(game)).await?;
    buttons_view(app, game)
}

// ---------- Commands ----------

#[tauri::command]
pub fn get_game_buttons(app: AppHandle, game: String) -> Result<GameButtons, String> {
    buttons_view(&app, &game)
}

/// Sets what one button does in this game only (empty activators = back to the profile's).
#[tauri::command]
pub async fn set_game_button(app: AppHandle, game: String, binding: ButtonBinding) -> Result<GameButtons, String> {
    let r = app.state::<Games>().edit_buttons(&game, |o| o.set_binding(binding));
    edited(&app, &game, r).await
}

/// True when a game has nothing to reset (no preset made yet and no app-wide remaps), so a
/// reset doesn't make one.
fn nothing_to_reset(app: &AppHandle, game: &str) -> bool {
    app.state::<Games>().buttons_of(game).is_ok_and(|(_, meta, b)| meta.is_none() && b.is_empty())
}

/// One button back to what the profile does.
#[tauri::command]
pub async fn reset_game_button(app: AppHandle, game: String, from: String, layer: u8) -> Result<GameButtons, String> {
    if nothing_to_reset(&app, &game) {
        return buttons_view(&app, &game);
    }
    let r = app.state::<Games>().edit_buttons(&game, |o| {
        o.reset_binding(&from, layer);
        Ok(())
    });
    edited(&app, &game, r).await
}

/// Every button back to what the profile does (the game's other changes stay).
#[tauri::command]
pub async fn reset_game_buttons(app: AppHandle, game: String) -> Result<GameButtons, String> {
    if nothing_to_reset(&app, &game) {
        return buttons_view(&app, &game);
    }
    let r = app.state::<Games>().edit_buttons(&game, |o| {
        o.bindings.clear();
        Ok(())
    });
    edited(&app, &game, r).await
}
