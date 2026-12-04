//! Button remaps: the commands the Controller page uses and [`BindingStore`], the one managed
//! copy of the active bindings file (`bindings.json`; profiles point it at their own).
//!
//! The file holds an [`ActionSet`] (version 2: activators, chords, layers, macros; see
//! `actions/`). The older `[{from, to}]` list still loads, as
//! plain presses on the base layer, and is rewritten as version 2 on the next edit. Every
//! edit is checked, saved at once and bumps the store's generation, which is how the reader
//! thread knows to hand the engine a new copy. Also owns the key / mouse output switches.
//!
//! While a game is on with its own button remaps (`games::GameOverrides::bindings`), the store
//! also holds them as the *game layer* ([`BindingStore::set_game_layer`]). The engine runs
//! [`BindingStore::effective`] (the file's bindings with the game's on top); the file and every
//! edit here work on the profile's own bindings only. The Controller page in game scope passes
//! a game to `set_action` / `remove_action`, which sends the edit to that game's remaps instead.

use super::actions::{self, ActionSet, Activator, ButtonBinding, Chord};
use crate::reader::PcOutput;
use crate::settings::SettingsFile;
use anyhow::{Context, Result, bail};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::{AppHandle, Manager, State};
use triton_hid::buttons::Button;

pub fn setup(app: &AppHandle, dir: &std::path::Path, prefs: &crate::settings::Settings) -> Result<()> {
    app.manage(Mutex::new(BindingStore::load(dir.join("bindings.json"))?));
    let pc = PcOutput::default();
    pc.enabled.store(prefs.pc_output, Ordering::Relaxed);
    app.manage(pc);
    Ok(())
}

#[derive(Serialize)]
pub struct ButtonInfo {
    id: String,
    label: &'static str,
    touch: bool,
}

#[tauri::command]
pub fn button_catalog() -> Vec<ButtonInfo> {
    Button::ALL
        .iter()
        .map(|b| ButtonInfo { id: format!("{b:?}"), label: b.label(), touch: b.is_touch() })
        .collect()
}

#[tauri::command]
pub fn get_pc_output(pc: State<PcOutput>) -> bool {
    pc.enabled.load(Ordering::Relaxed)
}

/// Key / mouse output can reach the system. Windows: always. Linux: /dev/uinput is usable
/// (needs the udev rule); the Controller page says so when it isn't.
#[tauri::command]
pub fn pc_output_available() -> bool {
    #[cfg(windows)]
    return true;
    #[cfg(not(windows))]
    return vpad::kbm::available();
}

#[tauri::command]
pub fn set_pc_output(pc: State<PcOutput>, file: State<SettingsFile>, enabled: bool) {
    pc.enabled.store(enabled, Ordering::Relaxed);
    file.update(|s| s.pc_output = enabled);
}

/// The UI pauses output while it waits for a remap target to be pressed.
/// `keys_only`: pause only keyboard keys and OS shortcuts (the trackpad mouse and clicks keep
/// working), for pages where the user types keys on the keyboard.
#[tauri::command]
pub fn set_output_paused(pc: State<PcOutput>, paused: bool, keys_only: Option<bool>) {
    if keys_only == Some(true) {
        pc.keys_paused.store(paused, Ordering::Relaxed);
    } else {
        pc.paused.store(paused, Ordering::Relaxed);
    }
}


// ---------- Bindings ----------

type Store<'a> = State<'a, Mutex<BindingStore>>;

/// Runs one edit on the store and returns the whole binding set as it is afterwards.
fn edit(store: Store, f: impl FnOnce(&mut BindingStore) -> Result<()>) -> Result<ActionSet, String> {
    let mut s = store.lock().unwrap();
    f(&mut s).map_err(|e| format!("{e:#}"))?;
    Ok(s.actions().clone())
}

/// The whole binding set: per-button activators on each layer, plus chords.
#[tauri::command]
pub fn get_actions(store: Store) -> ActionSet {
    store.lock().unwrap().actions().clone()
}

/// Saves a button's activators on one layer (replacing what it had there). An empty
/// activator list removes the binding. `game`: the page is scoped to that game, so the change is
/// that game's only (see `games::buttons`); the answer is then what the buttons do in the game.
#[tauri::command]
pub async fn set_action(app: AppHandle, binding: ButtonBinding, game: Option<String>) -> Result<ActionSet, String> {
    super::games::edit_from_page(&app, game, super::games::ButtonEdit::Set(binding)).await
}

/// Removes a button's binding on one layer (with `game`: that game's, back to the profile's).
#[tauri::command]
pub async fn remove_action(app: AppHandle, from: String, layer: u8, game: Option<String>) -> Result<ActionSet, String> {
    super::games::edit_from_page(&app, game, super::games::ButtonEdit::Remove { from, layer }).await
}

/// Saves a chord (replacing one with the same buttons on the same layer).
#[tauri::command]
pub fn set_chord(store: Store, chord: Chord) -> Result<ActionSet, String> {
    edit(store, |s| s.set_chord(chord))
}

#[tauri::command]
pub fn remove_chord(store: Store, buttons: Vec<String>, layer: u8) -> Result<ActionSet, String> {
    edit(store, |s| s.remove_chord(buttons, layer))
}

// ---------- Presets (see `actions::window_preset`) ----------

/// What the UI shows before applying a preset.
#[derive(Serialize)]
pub struct PresetPreview {
    preset: actions::Preset,
    /// Bindings and chords the preset would replace.
    replaces: Vec<ButtonBinding>,
    replaces_chords: Vec<Chord>,
    /// A backup from an earlier preset exists (Undo is possible).
    backup: bool,
}

/// The "Window control" preset for hold button `hold` (L4, R4, L5, R5) on `layer` (1..=3),
/// and what it would replace in the active profile.
#[tauri::command]
pub fn window_preset(store: Store, hold: String, layer: u8) -> Result<PresetPreview, String> {
    let preset = actions::window_preset(&hold, layer).map_err(|e| format!("{e:#}"))?;
    let s = store.lock().unwrap();
    let (replaces, replaces_chords) = s.actions().preset_conflicts(&preset);
    Ok(PresetPreview { preset, replaces, replaces_chords, backup: s.backup_path().exists() })
}

/// Applies the "Window control" preset to the active profile, after saving its bindings to a
/// backup file next to them (overwriting an older backup). [`undo_preset`] puts them back.
#[tauri::command]
pub fn apply_window_preset(store: Store, hold: String, layer: u8) -> Result<ActionSet, String> {
    let preset = actions::window_preset(&hold, layer).map_err(|e| format!("{e:#}"))?;
    edit(store, |s| s.apply_preset(&preset))
}

#[tauri::command]
pub fn has_preset_backup(store: Store) -> bool {
    store.lock().unwrap().backup_path().exists()
}

/// Restores the active profile's bindings from before the last preset and deletes the backup.
#[tauri::command]
pub fn undo_preset(store: Store) -> Result<ActionSet, String> {
    edit(store, BindingStore::restore_backup)
}

/// Bumped on every load and edit, so the reader knows when to hand the engine a new copy.
static GENERATION: AtomicU64 = AtomicU64::new(1);

pub struct BindingStore {
    path: PathBuf,
    set: ActionSet,
    /// The game's own remaps laid on `set` while it is on (never saved here).
    game: Vec<ButtonBinding>,
    generation: u64,
}

/// Writes `set` to `path` (pretty JSON), creating the folder if needed.
fn write(path: &std::path::Path, set: &ActionSet) -> Result<()> {
    super::backup::write_atomic(path, &serde_json::to_string_pretty(set)?)
}

impl BindingStore {
    /// Loads a bindings file (either format); a missing file is an empty set. So is a damaged one,
    /// which is kept as `bindings.json.bad`: one bad file must not stop the app from starting.
    pub fn load(path: PathBuf) -> Result<Self> {
        let set = match std::fs::read(&path) {
            Ok(bytes) => ActionSet::parse(&String::from_utf8_lossy(&bytes)).unwrap_or_else(|e| {
                eprintln!("bindings: {} is damaged, starting empty: {e:#}", path.display());
                crate::store::keep_bad(&path);
                ActionSet::default()
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => ActionSet::default(),
            Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
        };
        Ok(Self { path, set, game: Vec::new(), generation: GENERATION.fetch_add(1, Ordering::Relaxed) })
    }

    /// Points the store at another bindings file (used by profiles) and loads it. The game layer
    /// goes too. On error (unreadable file) nothing changes.
    pub fn switch_to(&mut self, path: PathBuf) -> Result<()> {
        *self = Self::load(path)?;
        Ok(())
    }

    /// The file edits are saved to.
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    /// Number of remaps (button bindings on every layer, plus chords).
    pub fn len(&self) -> usize {
        self.set.bindings.len() + self.set.chords.len()
    }

    /// Changes whenever the bindings change (edit, reload, profile switch).
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The bindings in the file (the profile's own, or a full game preset's).
    pub fn actions(&self) -> &ActionSet {
        &self.set
    }

    /// Lays a game's own button remaps on top (empty = none). Bumps the generation only when
    /// they change, so the engine reloads exactly then.
    pub fn set_game_layer(&mut self, game: Vec<ButtonBinding>) {
        if self.game != game {
            self.game = game;
            self.generation = GENERATION.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// The game's own remaps on top now (empty = none).
    #[cfg(test)]
    pub fn game_layer(&self) -> &[ButtonBinding] {
        &self.game
    }

    /// What the engine runs: the file's bindings with the game layer on top.
    pub fn effective(&self) -> ActionSet {
        if self.game.is_empty() { self.set.clone() } else { self.set.layered(&self.game) }
    }

    /// The simple remaps (base layer, one plain press, one output) as (from, to) pairs.
    /// Advanced bindings are left out; use [`actions`](Self::actions) for everything.
    #[cfg(test)]
    pub fn all(&self) -> Vec<(&str, &str)> {
        self.set
            .bindings
            .iter()
            .filter(|b| b.layer == 0)
            .filter_map(|b| match b.activators.as_slice() {
                [a] if a.outputs.len() == 1 && *a == Activator::press(a.outputs.clone()) => Some((b.from.as_str(), a.outputs[0].as_str())),
                _ => None,
            })
            .collect()
    }

    /// Quick remap: `from` acts as / presses `to` (base layer, plain press). Replaces any
    /// other actions `from` had on the base layer. Binding a button to itself clears it.
    /// Used by the Steam layout import.
    pub fn set(&mut self, from: &str, to: &str) -> Result<()> {
        let is_button = |id| actions::button_by_id(id).is_some();
        if !is_button(from) || !(is_button(to) || vpad::Target::parse(to).is_some()) {
            bail!("unknown button in binding {from} -> {to}");
        }
        let activators = if from == to { Vec::new() } else { vec![Activator::press(vec![to.to_owned()])] };
        self.put(ButtonBinding { from: from.to_owned(), layer: 0, activators })
    }

    /// Saves a button's activators on one layer (empty list = remove).
    pub fn set_button(&mut self, b: ButtonBinding) -> Result<()> {
        actions::check_binding(&b)?;
        self.put(b)
    }

    fn put(&mut self, b: ButtonBinding) -> Result<()> {
        self.set.bindings.retain(|x| !(x.from == b.from && x.layer == b.layer));
        if !b.activators.is_empty() {
            self.set.bindings.push(b);
        }
        self.save()
    }

    pub fn remove_button(&mut self, from: &str, layer: u8) -> Result<()> {
        self.set.bindings.retain(|x| !(x.from == from && x.layer == layer));
        self.save()
    }

    pub fn set_chord(&mut self, mut c: Chord) -> Result<()> {
        actions::check_chord(&c)?;
        c.buttons.sort();
        self.set.chords.retain(|x| !(x.buttons == c.buttons && x.layer == c.layer));
        self.set.chords.push(c);
        self.save()
    }

    /// Removes every binding and chord on every layer (used by "replace" imports).
    pub fn clear(&mut self) -> Result<()> {
        self.set.bindings.clear();
        self.set.chords.clear();
        self.save()
    }

    /// `bindings.before-preset.json` next to the bindings file.
    pub fn backup_path(&self) -> PathBuf {
        self.path.with_file_name("bindings.before-preset.json")
    }

    /// Saves the current bindings to [`backup_path`](Self::backup_path), then applies `preset`.
    pub fn apply_preset(&mut self, preset: &actions::Preset) -> Result<()> {
        for b in &preset.bindings {
            actions::check_binding(b)?;
        }
        write(&self.backup_path(), &self.set)?;
        self.set.apply_preset(preset);
        self.save()
    }

    /// Puts back the bindings saved by [`apply_preset`](Self::apply_preset) and removes the backup.
    pub fn restore_backup(&mut self) -> Result<()> {
        let backup = self.backup_path();
        let text = std::fs::read_to_string(&backup).context("there is nothing to undo")?;
        self.set = ActionSet::parse(&text).with_context(|| format!("reading {}", backup.display()))?;
        self.save()?;
        let _ = std::fs::remove_file(&backup);
        Ok(())
    }

    pub fn remove_chord(&mut self, mut buttons: Vec<String>, layer: u8) -> Result<()> {
        buttons.sort();
        self.set.chords.retain(|x| !(x.buttons == buttons && x.layer == layer));
        self.save()
    }

    fn save(&mut self) -> Result<()> {
        self.set.normalize();
        self.generation = GENERATION.fetch_add(1, Ordering::Relaxed);
        write(&self.path, &self.set)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        crate::store::test_dir(&format!("bindings-{name}")).join("bindings.json")
    }

    #[test]
    fn set_remove_and_reload() {
        let path = temp("basic");
        let mut s = BindingStore::load(path.clone()).unwrap();
        s.set("L4", "X").unwrap();
        s.set("R5", "A").unwrap();
        s.set("R5", "R5").unwrap(); // self-binding clears
        assert_eq!(s.all(), [("L4", "X")]);
        assert!(s.set("L4", "Nope").is_err());
        assert!(s.set("L4", "Key:Nope").is_err());
        let reloaded = BindingStore::load(path.clone()).unwrap();
        assert_eq!(reloaded.all(), s.all());
        s.set("R4", "Key:Space").unwrap();
        s.set("L5", "Mouse:Left").unwrap();
        assert_eq!(s.len(), 3);
        s.remove_button("L4", 0).unwrap();
        s.remove_button("R4", 0).unwrap();
        s.remove_button("L5", 0).unwrap();
        assert!(s.all().is_empty());
    }

    #[test]
    fn old_files_load_and_are_upgraded_on_save() {
        let path = temp("legacy");
        std::fs::write(&path, r#"[{"from":"L4","to":"X"},{"from":"R4","to":"Key:Space"}]"#).unwrap();
        let mut s = BindingStore::load(path.clone()).unwrap();
        assert_eq!(s.len(), 2);
        assert_eq!(s.all()[1], ("R4", "Key:Space"));
        let g = s.generation();
        s.set_button(ButtonBinding {
            from: "R4".into(),
            layer: 0,
            activators: vec![
                Activator::press(vec!["Key:Space".into()]),
                Activator {
                    on: actions::When::Long,
                    outputs: vec!["Key:ControlLeft".into(), "Key:KeyZ".into()],
                    ..Default::default()
                },
            ],
        })
        .unwrap();
        assert_ne!(s.generation(), g);
        // Advanced bindings drop out of the simple view but still count.
        assert_eq!(s.all(), [("L4", "X")]);
        assert_eq!(s.len(), 2);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"version\": 2"), "{text}");
        let reloaded = BindingStore::load(path.clone()).unwrap();
        assert_eq!(reloaded.actions(), s.actions());

        let chord = |b: &[&str], out: &str| Chord {
            buttons: b.iter().map(|x| x.to_string()).collect(),
            layer: 0,
            window_ms: None,
            action: Activator::press(vec![out.into()]),
        };
        s.set_chord(chord(&["R4", "L4"], "Profile:2")).unwrap();
        assert_eq!(s.actions().chords[0].buttons, vec!["L4".to_string(), "R4".to_string()]);
        assert!(s.set_chord(chord(&["R4"], "A")).is_err());
        s.remove_chord(vec!["R4".into(), "L4".into()], 0).unwrap();
        assert!(s.actions().chords.is_empty());
        let bad = ButtonBinding { from: "A".into(), layer: 0, activators: vec![Activator::press(vec!["Key:Nope".into()])] };
        assert!(s.set_button(bad).is_err());
        s.remove_button("R4", 0).unwrap();
        assert_eq!(s.len(), 1);
    }

    #[test]
    fn the_game_layer_changes_what_runs_but_not_the_file() {
        let path = temp("game-layer");
        let mut s = BindingStore::load(path.clone()).unwrap();
        s.set("A", "Key:Space").unwrap();
        let g = s.generation();
        let layer = vec![ButtonBinding { from: "A".into(), layer: 0, activators: vec![Activator::press(vec!["Key:KeyF".into()])] }];
        s.set_game_layer(layer.clone());
        assert_ne!(s.generation(), g, "the engine reloads");
        let g = s.generation();
        s.set_game_layer(layer.clone());
        assert_eq!(s.generation(), g, "the same layer again: no reload");
        assert_eq!(s.effective().binding("A", 0).unwrap().activators[0].outputs, vec!["Key:KeyF".to_string()]);
        assert_eq!(s.all(), [("A", "Key:Space")], "edits and the page see the profile's own");
        // Edits to the profile keep the layer on top; the file never gets it.
        s.set("B", "X").unwrap();
        assert_eq!(s.effective().binding("A", 0).unwrap().activators[0].outputs, vec!["Key:KeyF".to_string()]);
        assert!(!std::fs::read_to_string(&path).unwrap().contains("KeyF"));
        s.set_game_layer(Vec::new());
        assert_eq!(&s.effective(), s.actions());
        // Switching files drops it.
        s.set_game_layer(layer);
        s.switch_to(path.clone()).unwrap();
        assert!(s.game_layer().is_empty());
    }

    #[test]
    fn a_damaged_file_loads_empty_and_is_kept() {
        let path = temp("damaged");
        for bad in ["{\"version\": 2, \"bind", "{\"bindings\": 7}", ""] {
            std::fs::write(&path, bad).unwrap();
            assert_eq!(BindingStore::load(path.clone()).unwrap().len(), 0);
            assert_eq!(std::fs::read_to_string(path.with_file_name("bindings.json.bad")).unwrap(), bad);
        }
    }

    #[test]
    fn preset_backup_and_undo() {
        let path = temp("preset");
        let mut s = BindingStore::load(path.clone()).unwrap();
        s.set("L4", "Key:Space").unwrap();
        s.set("R4", "X").unwrap();
        let before = s.actions().clone();
        assert!(s.restore_backup().is_err(), "no backup yet");
        let preset = actions::window_preset("L4", 1).unwrap();
        s.apply_preset(&preset).unwrap();
        assert!(s.backup_path().exists());
        assert_eq!(s.actions().binding("L4", 0).unwrap().activators[0].outputs, vec!["Layer:1".to_string()]);
        assert!(s.actions().binding("R4", 0).is_some());
        // Survives a reload (the preset was saved to the bindings file).
        assert_eq!(BindingStore::load(path.clone()).unwrap().actions(), s.actions());
        s.restore_backup().unwrap();
        assert_eq!(s.actions(), &before);
        assert!(!s.backup_path().exists());
    }
}
