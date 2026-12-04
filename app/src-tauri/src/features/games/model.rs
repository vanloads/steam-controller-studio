//! The Games data model as saved: the game changes ([`GameOverrides`], `overrides.json`) and the
//! library ([`Library`], [`Game`], presets; `library.json`), with their migrations from older files.

use super::*;
use crate::features::actions::{self, ButtonBinding};

// ---------- Game changes ----------

crate::store::with_defaults! {
/// What changes while a game is in front, on top of the active profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameOverrides {
    /// Virtual controller on / off while the game is in front; None = the profile's setting.
    pub virtual_pad: Option<bool> = Some(true),
    /// Which controller games see ([`PadChoice`]). None = a file from before the choice: its
    /// `xinput` decides (on = Xbox, off = Automatic). Saved files always have it.
    pub controller: Option<PadChoice> = None,
    /// Saved: on when the choice is Xbox (kept for older versions of the app). In the game
    /// changes in use (`profiles::Overlay`): the controller decided for the game in front (Xbox
    /// = XInput; Windows only, needs the scpad driver's XInput mode).
    pub xinput: bool = false,
    pub left: PadOverride = PadOverride { mode: Some(Mode::Joystick), stick: StickSide::Left, stick_style: StickStyle::Absolute, press: "L3".into(), ..Default::default() },
    pub right: PadOverride = PadOverride { mode: Some(Mode::Joystick), stick: StickSide::Right, stick_style: StickStyle::Camera, press: "Mouse:Left".into(), ..Default::default() },
    /// Button remaps for this game only, laid over the profile's while it is on
    /// (`ActionSet::layered`): one per button and layer, in the profile's binding format.
    /// Buttons without one keep the profile's remap. Files from before have none (left out
    /// when empty, so they are written back as they were).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bindings: Vec<ButtonBinding> = Vec::new(),
    /// A game's preset made only for its button remaps: everything but `bindings` follows the
    /// app-wide game changes ("In games") as they are now. Changing the game's own settings on
    /// the Games page turns it off (they become the game's own).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub follow: bool = false,
}
}

/// Most per-game button remaps kept (one per button and layer is far fewer).
const MAX_GAME_BINDINGS: usize = 128;

/// Which controller games see while they are in front.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PadChoice {
    /// Told from the engine files next to the game when it can be (see `engine.rs`), else the Steam one.
    /// The only choice that reads anything from the game's folder.
    Auto,
    /// The Steam controller (SInput): most games, through SDL or Windows.Gaming.Input.
    Steam,
    /// The Xbox (XInput) controller: games that read only XInput.
    Xbox,
}

impl GameOverrides {
    pub fn choice(&self) -> PadChoice {
        self.controller.unwrap_or(if self.xinput { PadChoice::Xbox } else { PadChoice::Auto })
    }

    /// Sets this game's remap of one button on one layer (replacing the one it had there). No
    /// activators = back to the profile's for that button. Checked like a profile edit.
    pub fn set_binding(&mut self, b: ButtonBinding) -> anyhow::Result<()> {
        actions::check_binding(&b)?;
        self.bindings.retain(|x| !(x.from == b.from && x.layer == b.layer));
        if !b.activators.is_empty() {
            anyhow::ensure!(self.bindings.len() < MAX_GAME_BINDINGS, "at most {MAX_GAME_BINDINGS} button changes per game");
            self.bindings.push(b);
        }
        self.tidy_bindings();
        Ok(())
    }

    /// Back to the profile's remap for one button on one layer.
    pub fn reset_binding(&mut self, from: &str, layer: u8) {
        self.bindings.retain(|x| !(x.from == from && x.layer == layer));
    }

    /// Sorted, one per (button, layer), none empty or broken (a hand-edited file).
    fn tidy_bindings(&mut self) {
        let mut set = actions::ActionSet { bindings: std::mem::take(&mut self.bindings), ..Default::default() };
        set.bindings.retain(|b| actions::check_binding(b).is_ok());
        set.normalize();
        set.bindings.truncate(MAX_GAME_BINDINGS);
        self.bindings = set.bindings;
    }

    pub(super) fn clean(mut self) -> Self {
        self.tidy_bindings();
        let choice = self.choice();
        self.controller = Some(choice);
        self.xinput = choice == PadChoice::Xbox;
        for p in [&mut self.left, &mut self.right] {
            p.press = p.press.trim().chars().take(64).collect();
            let fix = |v: &mut Option<f32>, lo: f32, hi: f32| *v = v.filter(|x| x.is_finite()).map(|x| x.clamp(lo, hi));
            fix(&mut p.stick_inner, 0.0, 0.5);
            fix(&mut p.stick_outer, 0.4, 1.0);
            fix(&mut p.camera_speed, 0.1, 5.0);
            fix(&mut p.camera_glide, 0.0, 1.0);
            fix(&mut p.camera_min, 0.0, 0.5);
            fix(&mut p.edge_spin, 0.0, 1.0);
            fix(&mut p.sensitivity, 0.1, 5.0);
            fix(&mut p.acceleration, 0.0, 1.0);
            fix(&mut p.friction, 0.0, 1.0);
            fix(&mut p.scroll_speed, 0.25, 4.0);
        }
        self
    }

    /// First run of the overlay model: the defaults, with the joystick tuning of the earlier
    /// default game layout (`games/default/trackpad.json`) carried over when it had any.
    pub fn migrated_from(old_default: &Path) -> Self {
        let mut o = Self::default();
        let tp: crate::features::trackpad::TrackpadSettings = JsonStore::read(&old_default.join("trackpad.json"));
        for (dst, src) in [(&mut o.left, &tp.left), (&mut o.right, &tp.right)] {
            if src.mode == Mode::Joystick {
                dst.stick = src.stick;
                dst.stick_style = src.stick_style;
                dst.stick_inner = Some(src.stick_inner);
                dst.stick_outer = Some(src.stick_outer);
                dst.camera_speed = Some(src.camera_speed);
                dst.camera_glide = Some(src.camera_glide);
                dst.camera_min = Some(src.camera_min);
            }
        }
        let pad: crate::features::pad::PadProfile = JsonStore::read(&old_default.join(format!("{}.json", crate::features::pad::PROFILE_FILE)));
        if pad.enabled.is_some() {
            o.virtual_pad = pad.enabled;
        }
        o
    }
}

// ---------- Data ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PresetKind {
    /// A whole settings folder used instead of the profile (the earlier kind).
    #[default]
    Full,
    /// This game's own game changes, on top of the profile.
    Overlay,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PresetMeta {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub color: Option<Rgbw>,
    #[serde(default)]
    pub kind: PresetKind,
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
    /// None = the profile with the app-wide game changes.
    pub active_preset: Option<String>,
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

    /// One-time move to the overlay model: games that were set to an old full preset go back
    /// to "profile + game changes" (the preset and its files stay, the user can pick it again).
    pub fn migrate(&mut self) -> bool {
        if self.version >= LIBRARY_VERSION {
            return false;
        }
        for g in &mut self.games {
            let full = g.active_preset.as_ref().is_some_and(|a| g.presets.iter().any(|p| &p.id == a && p.kind == PresetKind::Full));
            if full {
                g.active_preset = None;
            }
        }
        self.version = LIBRARY_VERSION;
        true
    }

    /// Adds what a scan of `folder` found. Known games keep their id, name, presets and flags;
    /// their exe is updated only if the user never picked one. Games of this folder that the
    /// scan no longer finds are dropped when they hold nothing of the user's (no presets, not
    /// hidden, exe not picked), else marked missing.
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
        self.games.retain(|g| !(g.missing && this_folder(g) && g.presets.is_empty() && !g.hidden && !g.exe_picked));
        self.games.sort_by_key(|g| g.name.to_lowercase());
    }
}
