//! A game's own button remaps: the Controller page in *game scope*, opened from a game with
//! Steam + Y (`features::ingame`) or from the game's card on the Games page.
//!
//! The page's remap commands (`remap::set_action`, `remap::remove_action`) take an optional
//! game; [`Games::apply_edit`] sends the edit to that game's remaps when it is given, else to the
//! profile's bindings as always.
//!
//! They live in the game changes (`GameOverrides::bindings`) of the game's own overlay preset,
//! which is made (and picked) the first time a button is changed for that game, named
//! [`BUTTONS_PRESET`]; its other settings keep following the app-wide game changes. While the game is on they are laid over the
//! profile's bindings (`profiles::Profiles::lay`); buttons without one keep the profile's. The
//! profile itself is never changed here. A game set to an older full-copy preset has its own
//! complete bindings already, edited on the Controller page while it is in use, so it is
//! refused here with a message saying so.

use super::*;
use crate::features::actions::{ActionSet, ButtonBinding};
use crate::features::remap::BindingStore;
use std::sync::Mutex;

/// Name of the preset made the first time a game's buttons are changed.
pub const BUTTONS_PRESET: &str = "This game's buttons";
const FULL_PRESET: &str = "This game uses a full copy of a profile. Change its buttons on the Controller page while it is on.";

/// What the Controller page shows in game scope.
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
    /// What the buttons do in this game: the profile's bindings with the game's on top.
    pub merged: ActionSet,
}

/// One button edit from the Controller page.
#[derive(Debug, Clone)]
pub enum ButtonEdit {
    /// Saves a button's activators on one layer (empty = remove / back to the profile's).
    Set(ButtonBinding),
    /// Removes a button's binding on one layer (in a game: back to the profile's).
    Remove { from: String, layer: u8 },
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

    /// The game's own overlay preset for button changes, made and picked the first time. Its
    /// other settings keep following the app-wide game changes (`follow`), so nothing else
    /// about the game changes. Returns its id.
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
        self.write_overrides(game_id, &id, &GameOverrides { follow: true, ..self.overrides.get() })?;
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

    /// True when a game has nothing to reset (no preset made yet and no app-wide remaps), so a
    /// reset doesn't make one.
    fn nothing_to_reset(&self, game: &str) -> bool {
        self.buttons_of(game).is_ok_and(|(_, meta, b)| meta.is_none() && b.is_empty())
    }

    /// Where an edit from the Controller page goes: with `game` (the page is scoped to that game)
    /// into the game's own remaps, else into the profile's bindings in `store`. The other one is
    /// never touched. Returns true when the game's remaps changed.
    pub fn apply_edit(&self, store: &Mutex<BindingStore>, game: Option<&str>, edit: ButtonEdit) -> Result<bool, String> {
        let Some(game) = game else {
            let mut s = store.lock().unwrap();
            let r = match edit {
                ButtonEdit::Set(b) => s.set_button(b),
                ButtonEdit::Remove { from, layer } => s.remove_button(&from, layer),
            };
            return r.map(|()| false).map_err(|e| format!("{e:#}"));
        };
        match edit {
            ButtonEdit::Set(b) => self.edit_buttons(game, |o| o.set_binding(b))?,
            ButtonEdit::Remove { .. } if self.nothing_to_reset(game) => return Ok(false),
            ButtonEdit::Remove { from, layer } => self.edit_buttons(game, |o| {
                o.reset_binding(&from, layer);
                Ok(())
            })?,
        }
        Ok(true)
    }

    /// Every button of a game back to what the profile does (the game's other changes stay).
    pub fn reset_buttons(&self, game: &str) -> Result<bool, String> {
        if self.nothing_to_reset(game) {
            return Ok(false);
        }
        self.edit_buttons(game, |o| {
            o.bindings.clear();
            Ok(())
        })?;
        Ok(true)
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
        merged: profile_actions.layered(&bindings),
        profile,
        profile_actions,
        bindings,
    })
}

/// An edit from the Controller page (see [`Games::apply_edit`]). Answers with what the page
/// shows next: the profile's bindings, or in a game the merged set. A changed game is put in use
/// again if it is on (so the engine gets the new layer) and the Games page hears of it.
pub async fn edit_from_page(app: &AppHandle, game: Option<String>, edit: ButtonEdit) -> Result<ActionSet, String> {
    let store = app.state::<Mutex<BindingStore>>();
    let changed = app.state::<Games>().apply_edit(&store, game.as_deref(), edit)?;
    let Some(game) = game else { return Ok(store.lock().unwrap().actions().clone()) };
    if changed {
        refreshed(app, Some(&game)).await?;
    }
    Ok(buttons_view(app, &game)?.merged)
}

// ---------- Commands ----------

#[tauri::command]
pub fn get_game_buttons(app: AppHandle, game: String) -> Result<GameButtons, String> {
    buttons_view(&app, &game)
}

/// "Reset all for this game": every button back to what the profile does.
#[tauri::command]
pub async fn reset_game_buttons(app: AppHandle, game: String) -> Result<GameButtons, String> {
    if app.state::<Games>().reset_buttons(&game)? {
        refreshed(&app, Some(&game)).await?;
    }
    buttons_view(&app, &game)
}
