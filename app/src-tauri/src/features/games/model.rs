//! The Games data model as saved: the library ([`Library`], [`Game`], presets; `library.json`),
//! with its migration from older files.

use super::*;

// ---------- Data ----------

/// One of a game's extra setups: a whole settings folder (`games/<game-id>/presets/<id>/`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PresetMeta {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub color: Option<Rgbw>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Game {
    pub id: String,
    pub name: String,
    /// Main exe (full path); "" = not chosen yet (the page asks the user to choose).
    pub exe: String,
    /// The user picked the exe: rescans leave it alone.
    pub exe_picked: bool,
    /// The game's own folder (top-level folder under a game folder); None = a single exe.
    pub root: Option<String>,
    /// The game folder it was found in ("" = added by hand).
    pub folder: String,
    pub hidden: bool,
    /// Not found by the last scan of its folder.
    pub missing: bool,
    pub presets: Vec<PresetMeta>,
    /// Which setup the game uses: None = its own setup (`games/<id>/setup/`), else a preset.
    pub active_preset: Option<String>,
    /// The game has its own setup folder (made the first time it was needed): rescans keep it.
    pub has_setup: bool,
    /// For a game that forces Steam Input on: who handles the controller in it.
    pub steam_input: SteamInputChoice,
}

/// The user's answer for a game that forces Steam Input on (see `features::steam_input`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SteamInputChoice {
    /// Not asked yet: the Games page shows both options.
    #[default]
    Unset,
    /// Steam Input handles it: while it is on, the Studio sends no keys or mouse and the
    /// virtual pad is unplugged, so input isn't doubled.
    Steam,
    /// The Studio handles it: the user turns Steam Input off in the game's Steam properties.
    Studio,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Library {
    pub version: u32,
    pub games: Vec<Game>,
    /// Light colour of the earlier default game layout (kept for old files; unused).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_color: Option<Rgbw>,
}

/// Stable id for a game: FNV-1a 64 of the normalised exe path, as 16 hex digits.
pub fn game_id(exe: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in normalize_path(exe).bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

impl Library {
    pub fn game(&self, id: &str) -> Option<&Game> {
        self.games.iter().find(|g| g.id == id)
    }

    pub(super) fn game_mut(&mut self, id: &str) -> Result<&mut Game, String> {
        self.games.iter_mut().find(|g| g.id == id).ok_or_else(|| "that game isn't in the list".to_string())
    }

    /// The game an exe belongs to: same main exe, else inside the game's own folder.
    pub fn game_for(&self, exe: &str) -> Option<&Game> {
        // Paths may be written through a link (D:\Games -> H:\Games-Cold\Games), so resolve.
        use crate::features::autoprofile::{in_folder_resolved, same_path};
        self.games
            .iter()
            .find(|g| !g.exe.is_empty() && same_path(&g.exe, exe))
            .or_else(|| self.games.iter().find(|g| g.root.as_deref().is_some_and(|r| in_folder_resolved(r, exe))))
    }

    /// One-time move to game setups: the presets that held only game changes laid over a
    /// profile (`overlay`, listed by [`overlay_presets`] from the file as it was) leave the list;
    /// a game that used one goes back to its own setup. Full presets stay as they are. Returns
    /// the presets taken out (game id, preset), or None when the library is already current.
    pub fn migrate(&mut self, overlay: &[(String, String)]) -> Option<Vec<(String, PresetMeta)>> {
        if self.version >= LIBRARY_VERSION {
            return None;
        }
        let mut gone = Vec::new();
        for g in &mut self.games {
            let (out, keep): (Vec<PresetMeta>, Vec<PresetMeta>) =
                std::mem::take(&mut g.presets).into_iter().partition(|p| overlay.iter().any(|(gid, pid)| *gid == g.id && *pid == p.id));
            g.presets = keep;
            if g.active_preset.as_ref().is_some_and(|a| !g.presets.iter().any(|p| &p.id == a)) {
                g.active_preset = None;
            }
            gone.extend(out.into_iter().map(|p| (g.id.clone(), p)));
        }
        self.version = LIBRARY_VERSION;
        Some(gone)
    }

    /// Adds what a scan of `folder` found. Known games keep their id, name, presets and flags;
    /// their exe is updated only if the user never picked one. Games of this folder that the
    /// scan no longer finds are dropped when they hold nothing of the user's (no setup or
    /// presets, not hidden, exe not picked), else marked missing.
    pub fn merge(&mut self, folder: &str, found: Vec<Found>) {
        // Paths are compared with links resolved too (`same_path`): D:\Games may be a junction to
        // another drive. Ids stay the hash of the path as found, so they never change.
        let this_folder = |g: &Game| !g.folder.is_empty() && same_path(&g.folder, folder);
        for g in self.games.iter_mut().filter(|g| this_folder(g)) {
            g.missing = true;
        }
        for f in found {
            let same = |g: &Game| match (&g.root, &f.root) {
                (Some(a), Some(b)) => same_path(a, b),
                _ => !g.exe.is_empty() && !f.exe.is_empty() && same_path(&g.exe, &f.exe),
            };
            if let Some(g) = self.games.iter_mut().find(|g| same(g)) {
                g.missing = false;
                if !g.exe_picked {
                    g.exe = f.exe;
                }
                continue;
            }
            let id = game_id(if f.exe.is_empty() { f.root.as_deref().unwrap_or(&f.name) } else { &f.exe });
            self.games.push(Game { id, name: f.name, exe: f.exe, root: f.root, folder: folder.to_owned(), ..Default::default() });
        }
        self.games.retain(|g| !(g.missing && this_folder(g) && g.presets.is_empty() && !g.has_setup && !g.hidden && !g.exe_picked));
        self.games.sort_by_key(|g| g.name.to_lowercase());
    }
}

/// The presets an older library file marks as `"kind": "overlay"` (game changes laid over a
/// profile): (game id, preset id). Read from the file's text, since the model no longer has kinds.
pub fn overlay_presets(library_text: &str) -> Vec<(String, String)> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(library_text) else { return Vec::new() };
    let games = v.get("games").and_then(|g| g.as_array()).cloned().unwrap_or_default();
    games
        .iter()
        .flat_map(|g| {
            let gid = g.get("id").and_then(|x| x.as_str()).unwrap_or_default().to_owned();
            let presets = g.get("presets").and_then(|p| p.as_array()).cloned().unwrap_or_default();
            presets
                .into_iter()
                .filter(|p| p.get("kind").and_then(|k| k.as_str()) == Some("overlay"))
                .filter_map(|p| p.get("id").and_then(|x| x.as_str()).map(str::to_owned))
                .map(move |pid| (gid.clone(), pid))
                .collect::<Vec<_>>()
        })
        .collect()
}
