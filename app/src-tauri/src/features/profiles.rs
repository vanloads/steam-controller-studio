//! Profiles: named sets of remaps, an LED colour and free-form per-profile options (`extras`,
//! kept for old files; nothing uses them now). Switch from the Profiles page or with
//! Steam + D-pad (Up/Right/Down/Left = profile 1/2/3/4).
//!
//! Where things live (all in the app config folder):
//! - `profiles.json`: names, colours, extras and which profile is active ([`ProfilesFile`]),
//! - `profiles/<n>/bindings.json`: the remaps of profile `n` (1-based),
//! - `profiles/<n>/<feature>.json`: settings of features that follow the profile (gyro,
//!   trackpad, tuning, haptics, virtual pad, radial menu). Those features register a [`Follower`] with [`follow`]; on a switch
//!   each one's `reload` hook points its store at the new profile's file and re-applies it.
//!
//! The rest of the app keeps using the one managed `Mutex<remap::BindingStore>`; switching a
//! profile points that store at the profile's bindings file and reloads it, so the reader and
//! the Remap tab automatically use (and save into) the active profile.
//!
//! On first run the old single `bindings.json` is copied into profile 1, and each follower's
//! old global `<feature>.json` is copied into every profile that has no copy yet (the global
//! files are left as a backup).
//!
//! **Games.** While a game is in front the active profile normally stays in use and a small
//! set of game changes ([`Overlay`], `features::games::GameOverrides`: virtual pad on,
//! trackpads as sticks) is laid on top; [`set_overlay`] re-applies every follower so they can
//! read it ([`overlay`]); the game's own button remaps, if it has any, are laid on the bindings
//! store's game layer (`BindingStore::set_game_layer`). An older kind of per-game preset is a full *settings folder* used
//! instead of the profile ([`Context`], [`enter_context`]: bindings and every follower point at
//! that folder). Activating any profile leaves both. `active` always names the desktop profile,
//! and [`ProfilesView::game`] says which game is on.

use crate::features::remap::BindingStore;
use crate::settings::SettingsFile;
use crate::store::JsonStore;
use anyhow::{Result, bail};
use hidapi::HidDevice;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};
use triton_hid::buttons::Button;
use triton_hid::commands::{self, LED_CHANNEL_MAX, Rgbw};

/// How many profiles there are (one per D-pad direction).
pub const SLOTS: usize = 4;
/// Event sent to the UI whenever the profile list or the active profile changes
/// (payload: [`ProfilesView`]).
pub const EVENT: &str = "profile-changed";
const MAX_NAME: usize = 40;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Profile {
    pub name: String,
    /// LED colour shown while this profile is active. None = use the Lighting tab's colour.
    pub color: Option<Rgbw>,
    /// Free-form per-profile options for other features (a JSON object, keyed by feature).
    pub extras: serde_json::Value,
}

/// As read from the file it may be incomplete; [`Profiles::open`] normalizes it before any use.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ProfilesFile {
    /// 0-based index of the active profile.
    pub active: usize,
    pub profiles: Vec<Profile>,
}

impl ProfilesFile {
    /// Makes sure there are exactly [`SLOTS`] profiles with names and object `extras`, and
    /// `active` is valid.
    fn normalize(&mut self) {
        self.profiles.truncate(SLOTS);
        while self.profiles.len() < SLOTS {
            self.profiles.push(Profile::default());
        }
        for (i, p) in self.profiles.iter_mut().enumerate() {
            if p.name.trim().is_empty() {
                p.name = format!("Profile {}", i + 1);
            }
            if !p.extras.is_object() {
                p.extras = serde_json::Value::Object(Default::default());
            }
        }
        if self.active >= SLOTS {
            self.active = 0;
        }
    }
}

/// A feature whose settings file lives in each profile's folder (`profiles/<n>/<name>.json`).
#[derive(Clone, Copy)]
pub struct Follower {
    /// File stem, e.g. "gyro".
    pub name: &'static str,
    /// Called after the active profile changed (from a command or the reader thread): point the
    /// feature's store at [`settings_path`] and re-apply its runtime state. Keep it short.
    pub reload: fn(&AppHandle),
    /// Short plain-English lines describing one profile's file, for the Profiles tab
    /// (e.g. "Gyro on"). Gets the file path; the file may not exist (= defaults).
    pub summary: fn(&Path) -> Vec<String>,
}

/// A settings folder used instead of a profile slot (a game preset or the default game layout).
#[derive(Debug, Clone, PartialEq)]
pub struct Context {
    /// Holds `bindings.json` and the followers' `<name>.json`, like `profiles/<n>/`.
    pub dir: PathBuf,
    pub game_id: String,
    pub game_name: String,
    /// None = the default game layout.
    pub preset_id: Option<String>,
    pub preset_name: String,
    pub color: Option<Rgbw>,
}

/// Game changes laid on top of the active profile while a game is in front.
#[derive(Debug, Clone, PartialEq)]
pub struct Overlay {
    pub game_id: String,
    pub game_name: String,
    /// None = the app-wide game changes; Some = this game's own preset (overlay kind).
    pub preset_id: Option<String>,
    pub preset_name: String,
    pub overrides: crate::features::games::GameOverrides,
}

/// What the UI shows while a game is on.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ContextView {
    pub game_id: String,
    pub game_name: String,
    pub preset_id: Option<String>,
    pub preset_name: String,
    /// True: the profile is in use with game changes on top (edits save to the profile).
    /// False: a game's full preset folder is in use (edits save to that preset).
    pub overlay: bool,
}

/// Managed state: the profiles file plus the folder the per-profile files live in.
pub struct Profiles {
    dir: PathBuf,
    file: JsonStore<ProfilesFile>,
    followers: Mutex<Vec<Follower>>,
    context: Mutex<Option<Context>>,
    overlay: Mutex<Option<Overlay>>,
}

impl Profiles {
    /// Opens `<dir>/profiles.json`, migrating `<dir>/bindings.json` into profile 1 on first run.
    pub fn open(dir: &Path) -> Result<Self> {
        let path = dir.join("profiles.json");
        let first_run = !path.exists();
        let p = Self { dir: dir.to_owned(), file: JsonStore::at(path), followers: Mutex::new(Vec::new()), context: Mutex::new(None), overlay: Mutex::new(None) };
        if first_run {
            let old = dir.join("bindings.json");
            let new = p.bindings_path(0);
            if old.exists() && !new.exists() {
                if let Some(parent) = new.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::copy(&old, &new)?;
            }
        }
        // Writes the file (also on first run) with any fixes applied.
        p.file.update(ProfilesFile::normalize);
        Ok(p)
    }

    /// `profiles/<n>/bindings.json` for 0-based `index` (n = index + 1).
    pub fn bindings_path(&self, index: usize) -> PathBuf {
        self.settings_path(index, "bindings")
    }

    /// `profiles/<n>/<name>.json` for 0-based `index` (n = index + 1).
    pub fn settings_path(&self, index: usize, name: &str) -> PathBuf {
        self.dir.join("profiles").join((index + 1).to_string()).join(format!("{name}.json"))
    }

    /// The `<name>.json` in use: the game context's folder, else the active profile's.
    pub fn active_settings_path(&self, name: &str) -> PathBuf {
        match &*self.context.lock().unwrap() {
            Some(c) => c.dir.join(format!("{name}.json")),
            None => self.settings_path(self.active(), name),
        }
    }

    pub fn context(&self) -> Option<Context> {
        self.context.lock().unwrap().clone()
    }

    /// Uses `ctx`'s folder: points `store` at its bindings (followers are reloaded by the caller).
    pub fn enter(&self, ctx: Context, store: &mut BindingStore) -> Result<()> {
        store.switch_to(ctx.dir.join("bindings.json"))?;
        *self.overlay.lock().unwrap() = None;
        *self.context.lock().unwrap() = Some(ctx);
        Ok(())
    }

    /// Game changes on top of the active profile (None = off). Leaves a full-preset context
    /// first, pointing `store` back at the profile (followers are reloaded by the caller). The
    /// game's own button remaps go on the store's game layer (the profile's file is untouched).
    pub fn lay(&self, overlay: Option<Overlay>, store: &mut BindingStore) -> Result<()> {
        if self.context.lock().unwrap().is_some() {
            store.switch_to(self.bindings_path(self.active()))?;
            *self.context.lock().unwrap() = None;
        }
        store.set_game_layer(overlay.as_ref().map(|o| o.overrides.bindings.clone()).unwrap_or_default());
        *self.overlay.lock().unwrap() = overlay;
        Ok(())
    }

    /// The game changes on top of the profile, if a game is on.
    pub fn current_overlay(&self) -> Option<Overlay> {
        self.overlay.lock().unwrap().clone()
    }

    /// File names (stems) of every per-folder setting: bindings plus each follower.
    pub fn setting_names(&self) -> Vec<&'static str> {
        let mut v = vec!["bindings"];
        v.extend(self.followers().iter().map(|f| f.name));
        v
    }

    /// Copies the old global `<dir>/<name>.json` into every profile that has no `<name>.json`
    /// yet. The global file is kept (as a backup) and never written again. Returns how many
    /// copies were made. Safe to run on every start: profiles that have the file are skipped.
    pub fn migrate_settings(&self, name: &str) -> Result<usize> {
        let old = self.dir.join(format!("{name}.json"));
        if !old.exists() {
            return Ok(0);
        }
        let mut n = 0;
        for i in 0..SLOTS {
            let new = self.settings_path(i, name);
            if new.exists() {
                continue;
            }
            if let Some(parent) = new.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::copy(&old, &new)?;
            n += 1;
        }
        Ok(n)
    }

    /// Adds a follower (migrating its old global file first). Returns the active profile's
    /// path for it, to open its store at.
    pub fn add_follower(&self, f: Follower) -> Result<PathBuf> {
        self.migrate_settings(f.name)?;
        let mut list = self.followers.lock().unwrap();
        list.retain(|x| x.name != f.name);
        list.push(f);
        Ok(self.active_settings_path(f.name))
    }

    fn followers(&self) -> Vec<Follower> {
        self.followers.lock().unwrap().clone()
    }

    /// What the followers say about profile `index`'s settings (by feature name, so the order
    /// doesn't depend on setup order: gyro, trackpad, tuning).
    pub fn summary(&self, index: usize) -> Vec<String> {
        let mut list = self.followers();
        list.sort_by_key(|f| f.name);
        list.iter().flat_map(|f| (f.summary)(&self.settings_path(index, f.name))).collect()
    }

    pub fn get(&self) -> ProfilesFile {
        self.file.get()
    }

    pub fn active(&self) -> usize {
        self.file.with(|f| f.active)
    }

    fn check(index: usize) -> Result<()> {
        if index >= SLOTS {
            bail!("there is no profile {}", index + 1);
        }
        Ok(())
    }

    /// Makes `index` active: loads its remaps into `store` and saves the choice.
    pub fn activate(&self, index: usize, store: &mut BindingStore) -> Result<()> {
        Self::check(index)?;
        store.switch_to(self.bindings_path(index))?;
        *self.context.lock().unwrap() = None; // a profile means the desktop: leave any game
        *self.overlay.lock().unwrap() = None;
        self.file.update(|f| f.active = index);
        Ok(())
    }

    /// Points `store` at the active profile (start-up).
    pub fn attach(&self, store: &mut BindingStore) -> Result<()> {
        let path = self.bindings_path(self.active());
        if store.path() != path {
            store.switch_to(path)?;
        }
        Ok(())
    }

    pub fn rename(&self, index: usize, name: &str) -> Result<()> {
        Self::check(index)?;
        let Some(name) = crate::names::clean_name(name, MAX_NAME, false) else {
            bail!("a profile needs a name");
        };
        self.file.update(|f| f.profiles[index].name = name);
        Ok(())
    }

    pub fn set_color(&self, index: usize, color: Option<Rgbw>) -> Result<()> {
        Self::check(index)?;
        let m = LED_CHANNEL_MAX;
        let color = color.map(|c| Rgbw { r: c.r.min(m), g: c.g.min(m), b: c.b.min(m), w: c.w.min(m) });
        self.file.update(|f| f.profiles[index].color = color);
        Ok(())
    }

    /// What the UI shows. `store` is the live store (for the active profile's count).
    pub fn view(&self, store: &BindingStore) -> ProfilesView {
        let f = self.get();
        let ctx = self.context();
        let profiles = f
            .profiles
            .into_iter()
            .enumerate()
            .map(|(i, p)| ProfileInfo {
                index: i,
                remaps: if i == f.active && ctx.is_none() {
                    store.len()
                } else {
                    BindingStore::load(self.bindings_path(i)).map(|s| s.len()).unwrap_or(0)
                },
                summary: self.summary(i),
                name: p.name,
                color: p.color,
                extras: p.extras,
            })
            .collect();
        let game = match (ctx, self.current_overlay()) {
            (Some(c), _) => Some(ContextView { game_id: c.game_id, game_name: c.game_name, preset_id: c.preset_id, preset_name: c.preset_name, overlay: false }),
            (None, Some(o)) => Some(ContextView { game_id: o.game_id, game_name: o.game_name, preset_id: o.preset_id, preset_name: o.preset_name, overlay: true }),
            (None, None) => None,
        };
        ProfilesView { active: f.active, profiles, channel_max: LED_CHANNEL_MAX, game }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ProfileInfo {
    pub index: usize,
    pub name: String,
    pub color: Option<Rgbw>,
    pub remaps: usize,
    pub extras: serde_json::Value,
    /// One short line per setting worth knowing, from the followers (e.g. "Gyro on").
    pub summary: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProfilesView {
    /// The desktop profile in use (or last in use, while a game context is).
    pub active: usize,
    pub profiles: Vec<ProfileInfo>,
    pub channel_max: u8,
    /// A game preset / the default game layout is in use instead of `active`.
    pub game: Option<ContextView>,
}

// ---------- Hooks ----------

pub fn setup(app: &AppHandle) -> Result<()> {
    let dir = app.path().app_config_dir()?;
    let profiles = Profiles::open(&dir)?;
    // remap::setup has already managed the store (main.rs runs it before setup_all).
    if let Some(store) = app.try_state::<Mutex<BindingStore>>() {
        profiles.attach(&mut store.lock().unwrap())?;
    }
    app.manage(profiles);
    Ok(())
}

/// Steam + D-pad Up/Right/Down/Left switches to profile 1/2/3/4.
pub fn on_frame(app: &AppHandle, f: &super::Frame) {
    if !f.held(Button::Steam) {
        return;
    }
    const COMBOS: [Button; SLOTS] = [Button::DpadUp, Button::DpadRight, Button::DpadDown, Button::DpadLeft];
    let Some(index) = COMBOS.iter().position(|&b| f.pressed(b)) else { return };
    if let Err(e) = switch(app, index).map(|c| confirm(f.dev, c)) {
        eprintln!("profiles: switching to {} failed: {e:#}", index + 1);
    }
}

/// Re-applies the active profile's colour (runs after lighting::on_connect, so it wins).
pub fn on_connect(app: &AppHandle, dev: &HidDevice) {
    if let Some(c) = own_color(app) {
        let _ = commands::show_led_color(dev, c);
    }
}

/// True while a game is on (game changes on the profile, or a game's full preset).
pub fn in_game(app: &AppHandle) -> bool {
    app.try_state::<Profiles>().is_some_and(|p| p.context.lock().unwrap().is_some() || p.overlay.lock().unwrap().is_some())
}

/// The id of the game on now (game changes or a full preset), if any.
pub fn game_id(app: &AppHandle) -> Option<String> {
    let p = app.try_state::<Profiles>()?;
    p.context().map(|c| c.game_id).or_else(|| p.current_overlay().map(|o| o.game_id))
}

/// The game changes on top of the active profile, if a game is on that way.
pub fn overlay(app: &AppHandle) -> Option<Overlay> {
    app.try_state::<Profiles>().and_then(|p| p.current_overlay())
}

/// Runs one change of what is in use (`change` gets the profiles and the locked bindings
/// store), then reloads every follower, emits [`EVENT`] and returns the colour the LED should
/// show (None = hand the LED back to the controller). Works from a command or the reader thread.
fn change(app: &AppHandle, change: impl FnOnce(&Profiles, &mut BindingStore) -> Result<()>) -> Result<Option<Rgbw>> {
    let profiles = app.state::<Profiles>();
    let store = app.state::<Mutex<BindingStore>>();
    change(&profiles, &mut store.lock().unwrap())?;
    // A game left to Steam Input: no keys or mouse from the Studio while it is on (the virtual
    // pad follower checks the same).
    if let Some(pc) = app.try_state::<crate::reader::PcOutput>() {
        pc.game_off.store(crate::features::games::steam_handles(app), std::sync::atomic::Ordering::Relaxed);
    }
    // No locks held here: the hooks take their own feature's locks.
    for f in profiles.followers() {
        (f.reload)(app);
    }
    // Build the view first so the store's lock is released before the emit: listeners run
    // inside `emit`, and the tray's (`system::refresh_profiles`) locks the store too.
    let view = profiles.view(&store.lock().unwrap());
    let _ = app.emit(EVENT, &view);
    Ok(effective_color(app, &profiles))
}

/// Makes profile `index` active. Like every change below it returns the LED colour to show:
/// hand it to [`confirm`] on the reader thread, or to [`finish`] in a command.
pub fn switch(app: &AppHandle, index: usize) -> Result<Option<Rgbw>> {
    change(app, |p, store| p.activate(index, store))
}

/// Lays game changes on the active profile (None = take them off).
pub fn set_overlay(app: &AppHandle, overlay: Option<Overlay>) -> Result<Option<Rgbw>> {
    change(app, |p, store| p.lay(overlay, store))
}

/// Uses a game context: bindings and every follower switch to its folder.
pub fn enter_context(app: &AppHandle, ctx: Context) -> Result<Option<Rgbw>> {
    std::fs::create_dir_all(&ctx.dir)?;
    change(app, |p, store| p.enter(ctx, store))
}

/// One short click on both sides. Write errors are ignored (always `Ok`), so it can be a
/// `Link::run` job as it is.
pub fn click_both(dev: &HidDevice) -> Result<()> {
    for side in [0u8, 1] {
        let _ = dev.write(&triton_hid::haptics::click(side, 0));
    }
    Ok(())
}

/// A change asked for on the controller (reader thread): shows the LED colour and gives a
/// short confirmation click on both sides.
pub fn confirm(dev: &HidDevice, color: Option<Rgbw>) {
    apply_color(dev, color);
    let _ = click_both(dev);
}

/// A change asked for by a command or a background thread: the LED colour goes out through
/// the link.
pub async fn finish(app: &AppHandle, color: Result<Option<Rgbw>>) -> Result<ProfilesView, String> {
    apply_color_via_link(app, color.map_err(|e| format!("{e:#}"))?).await;
    Ok(current_view(app))
}

/// Registers a feature whose settings follow the active profile (call from its `setup`, which
/// runs after `profiles::setup`). Migrates its old global file into the profiles and returns
/// the file to open now. Without profiles (shouldn't happen) it's the old global file.
pub fn follow(app: &AppHandle, f: Follower) -> Result<PathBuf> {
    match app.try_state::<Profiles>() {
        Some(p) => p.add_follower(f),
        None => Ok(app.path().app_config_dir()?.join(format!("{}.json", f.name))),
    }
}

/// Where a follower's settings for the active profile live (for its `reload` hook).
pub fn settings_path(app: &AppHandle, name: &str) -> PathBuf {
    match app.try_state::<Profiles>() {
        Some(p) => p.active_settings_path(name),
        None => app.path().app_config_dir().unwrap_or_default().join(format!("{name}.json")),
    }
}

// ---------- Helpers ----------

/// The active profile's (or game's) own colour, if it has one: it wins over the Light page's
/// default colour. None without profiles.
pub fn own_color(app: &AppHandle) -> Option<Rgbw> {
    app.try_state::<Profiles>().and_then(|p| own_color_of(&p))
}

fn own_color_of(profiles: &Profiles) -> Option<Rgbw> {
    match profiles.context() {
        Some(c) => c.color,
        None => profiles.file.with(|f| f.profiles[f.active].color),
    }
}

/// The colour the LED should show now (None = the controller's own), for the lighting keep-alive.
pub fn led_color(app: &AppHandle) -> Option<Rgbw> {
    app.try_state::<Profiles>().and_then(|p| effective_color(app, &p))
}

/// The active profile's colour, or else the Lighting tab's saved colour.
fn effective_color(app: &AppHandle, profiles: &Profiles) -> Option<Rgbw> {
    own_color_of(profiles).or_else(|| app.try_state::<SettingsFile>().and_then(|s| s.with(|s| s.lighting.color)))
}

fn apply_color(dev: &HidDevice, color: Option<Rgbw>) {
    let _ = match color {
        Some(c) => commands::show_led_color(dev, c),
        None => commands::release_led_color(dev),
    };
}

/// Shows `color` on the controller if one is connected (errors ignored: it's re-applied on connect).
async fn apply_color_via_link(app: &AppHandle, color: Option<Rgbw>) {
    let _ = crate::link::on_controller(app, move |dev| {
        apply_color(dev, color);
        Ok(())
    })
    .await;
}

fn current_view(app: &AppHandle) -> ProfilesView {
    let store = app.state::<Mutex<BindingStore>>();
    let s = store.lock().unwrap();
    app.state::<Profiles>().view(&s)
}

fn changed(app: &AppHandle) -> ProfilesView {
    let view = current_view(app);
    let _ = app.emit(EVENT, &view);
    view
}

// ---------- Commands ----------

#[tauri::command]
pub fn list_profiles(app: AppHandle) -> ProfilesView {
    current_view(&app)
}

/// Makes profile `index` (0-based) active and shows its colour.
#[tauri::command]
pub async fn activate_profile(app: AppHandle, index: usize) -> Result<ProfilesView, String> {
    finish(&app, switch(&app, index)).await
}

#[tauri::command]
pub fn rename_profile(app: AppHandle, index: usize, name: String) -> Result<ProfilesView, String> {
    app.state::<Profiles>().rename(index, &name).map_err(|e| format!("{e:#}"))?;
    Ok(changed(&app))
}

/// Sets (or with `null`, clears) a profile's LED colour; shows it now if that profile is active.
#[tauri::command]
pub async fn set_profile_color(app: AppHandle, index: usize, color: Option<Rgbw>) -> Result<ProfilesView, String> {
    let profiles = app.state::<Profiles>();
    profiles.set_color(index, color).map_err(|e| format!("{e:#}"))?;
    if profiles.active() == index && profiles.context().is_none() {
        let c = effective_color(&app, &profiles);
        apply_color_via_link(&app, c).await;
    }
    Ok(changed(&app))
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::store::test_dir;

    /// A fresh config folder, its profiles, and a bindings store attached to the active profile.
    fn opened(name: &str) -> (PathBuf, Profiles, BindingStore) {
        let d = test_dir(name);
        let p = Profiles::open(&d).unwrap();
        let mut store = BindingStore::load(d.join("bindings.json")).unwrap();
        p.attach(&mut store).unwrap();
        (d, p, store)
    }

    #[test]
    fn a_missing_or_broken_file_becomes_four_named_slots() {
        let d = test_dir("profiles-defaults");
        for broken in [None, Some(r#"{"active": 7, "profiles": [{"name": "", "extras": 5}]}"#)] {
            if let Some(text) = broken {
                std::fs::write(d.join("profiles.json"), text).unwrap();
            }
            let f = Profiles::open(&d).unwrap().get();
            assert_eq!(f.active, 0);
            assert_eq!(f.profiles.len(), SLOTS);
            assert_eq!((f.profiles[0].name.as_str(), f.profiles[3].name.as_str()), ("Profile 1", "Profile 4"));
            assert!(f.profiles.iter().all(|p| p.extras.is_object()));
            let saved: ProfilesFile = serde_json::from_str(&std::fs::read_to_string(d.join("profiles.json")).unwrap()).unwrap();
            assert_eq!(saved, f, "the fixed file is written back");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn migrates_old_bindings_into_profile_one() {
        let d = test_dir("profiles-migrate");
        let mut old = BindingStore::load(d.join("bindings.json")).unwrap();
        old.set("L4", "X").unwrap();
        let p = Profiles::open(&d).unwrap();
        let mut store = BindingStore::load(d.join("bindings.json")).unwrap();
        p.attach(&mut store).unwrap();
        assert_eq!(store.path(), p.bindings_path(0));
        assert_eq!(store.all(), [("L4", "X")]);

        // Second run: no re-migration, even if the old file changes.
        old.set("R4", "A").unwrap();
        let p2 = Profiles::open(&d).unwrap();
        let s2 = BindingStore::load(p2.bindings_path(0)).unwrap();
        assert_eq!(s2.len(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn switching_swaps_remaps_and_edits_go_to_active_profile() {
        let (d, p, mut store) = opened("profiles-switch");
        store.set("L4", "X").unwrap(); // profile 1

        p.activate(2, &mut store).unwrap();
        assert_eq!(store.len(), 0);
        store.set("R5", "Key:Space").unwrap(); // profile 3
        assert_eq!(p.active(), 2);

        let v = p.view(&store);
        assert_eq!(v.active, 2);
        assert_eq!(v.profiles.iter().map(|i| i.remaps).collect::<Vec<_>>(), vec![1, 0, 1, 0]);

        p.activate(0, &mut store).unwrap();
        assert_eq!(store.all(), [("L4", "X")]);
        assert!(p.activate(SLOTS, &mut store).is_err());
        assert_eq!(p.active(), 0);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn names_colours_extras_and_active_persist() {
        let d = {
            let (d, p, mut store) = opened("profiles-persist");
            p.rename(1, "  Racing  ").unwrap();
            assert!(p.rename(1, "   ").is_err());
            assert!(p.rename(9, "x").is_err());
            p.set_color(1, Some(Rgbw { r: 255, g: 10, b: 0, w: 0 })).unwrap();
            p.activate(1, &mut store).unwrap();
            // Nothing writes extras any more, but ones already in a file must survive.
            p.file.update(|f| f.profiles[1].extras = serde_json::json!({ "gyro": { "on": true } }));
            d
        };
        let p = Profiles::open(&d).unwrap();
        let f = p.get();
        assert_eq!(f.active, 1);
        assert_eq!(f.profiles[1].name, "Racing");
        assert_eq!(f.profiles[1].color, Some(Rgbw { r: 200, g: 10, b: 0, w: 0 }));
        assert_eq!(f.profiles[1].extras, serde_json::json!({ "gyro": { "on": true } }));
        let mut store = BindingStore::load(d.join("bindings.json")).unwrap();
        p.attach(&mut store).unwrap();
        assert_eq!(store.path(), p.bindings_path(1));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn global_settings_are_copied_into_every_profile_once() {
        let d = test_dir("profiles-migrate-settings");
        std::fs::write(d.join("gyro.json"), r#"{"enabled":true}"#).unwrap();
        // Profile 3 already has its own file (e.g. from an earlier run): left alone.
        let p = Profiles::open(&d).unwrap();
        std::fs::create_dir_all(p.settings_path(2, "gyro").parent().unwrap()).unwrap();
        std::fs::write(p.settings_path(2, "gyro"), r#"{"enabled":false}"#).unwrap();

        assert_eq!(p.migrate_settings("gyro").unwrap(), 3);
        for i in [0, 1, 3] {
            assert_eq!(std::fs::read_to_string(p.settings_path(i, "gyro")).unwrap(), r#"{"enabled":true}"#);
        }
        assert_eq!(std::fs::read_to_string(p.settings_path(2, "gyro")).unwrap(), r#"{"enabled":false}"#);
        assert!(d.join("gyro.json").exists(), "the global file stays as a backup");

        // Second run: nothing to do, even if the backup changes.
        std::fs::write(d.join("gyro.json"), r#"{"enabled":"changed"}"#).unwrap();
        assert_eq!(p.migrate_settings("gyro").unwrap(), 0);
        assert_eq!(std::fs::read_to_string(p.settings_path(0, "gyro")).unwrap(), r#"{"enabled":true}"#);
        // No global file: nothing happens.
        assert_eq!(p.migrate_settings("trackpad").unwrap(), 0);
        assert!(!p.settings_path(0, "trackpad").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn followers_get_the_active_profile_file_and_summaries() {
        fn reload(_: &AppHandle) {}
        fn summary(path: &Path) -> Vec<String> {
            std::fs::read_to_string(path).map(|t| vec![t]).unwrap_or_default()
        }
        let (d, p, mut store) = opened("profiles-followers");
        std::fs::write(d.join("demo.json"), "old").unwrap();
        p.activate(1, &mut store).unwrap();

        let path = p.add_follower(Follower { name: "demo", reload, summary }).unwrap();
        assert_eq!(path, d.join("profiles").join("2").join("demo.json"));
        assert_eq!(path, p.active_settings_path("demo"));
        // Registering twice keeps one entry.
        p.add_follower(Follower { name: "demo", reload, summary }).unwrap();
        assert_eq!(p.followers().len(), 1);

        std::fs::write(p.settings_path(3, "demo"), "mine").unwrap();
        let v = p.view(&store);
        assert_eq!(v.profiles[0].summary, vec!["old".to_string()]);
        assert_eq!(v.profiles[3].summary, vec!["mine".to_string()]);
        p.activate(3, &mut store).unwrap();
        assert_eq!(p.active_settings_path("demo"), p.settings_path(3, "demo"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_game_context_redirects_settings_and_a_profile_leaves_it() {
        let (d, p, mut store) = opened("profiles-context");
        store.set("L4", "X").unwrap(); // profile 1
        let dir = d.join("games").join("abc").join("presets").join("p1");
        let ctx = Context { dir: dir.clone(), game_id: "abc".into(), game_name: "Toy Shire".into(), preset_id: Some("p1".into()), preset_name: "Camera fast".into(), color: None };
        p.enter(ctx.clone(), &mut store).unwrap();
        assert_eq!(p.active_settings_path("trackpad"), dir.join("trackpad.json"));
        assert_eq!(store.len(), 0, "the preset's own bindings");
        store.set("R4", "A").unwrap();
        assert!(dir.join("bindings.json").exists());
        let v = p.view(&store);
        assert_eq!(v.game.as_ref().map(|g| g.preset_name.as_str()), Some("Camera fast"));
        assert_eq!(v.profiles[0].remaps, 1, "profile 1 still counts its own remaps");
        // Game changes on the profile instead: back to the profile's own files, context gone.
        let ov = Overlay { game_id: "abc".into(), game_name: "Toy Shire".into(), preset_id: None, preset_name: "Game changes".into(), overrides: Default::default() };
        p.lay(Some(ov.clone()), &mut store).unwrap();
        assert!(p.context().is_none() && p.current_overlay().is_some());
        assert_eq!(store.all(), [("L4", "X")], "the profile's own remaps");
        assert_eq!(p.active_settings_path("trackpad"), p.settings_path(0, "trackpad"));
        assert!(p.view(&store).game.is_some_and(|g| g.overlay));
        // The game's own button remaps go on top of the profile's while it is on, and off again.
        let mut with_buttons = Overlay { game_id: "abc".into(), game_name: "Toy Shire".into(), preset_id: Some("b".into()), preset_name: "This game's buttons".into(), overrides: Default::default() };
        with_buttons.overrides.bindings = vec![crate::features::actions::ButtonBinding { from: "L4".into(), layer: 0, activators: vec![crate::features::actions::Activator::press(vec!["Y".into()])] }];
        p.lay(Some(with_buttons), &mut store).unwrap();
        assert_eq!(store.effective().binding("L4", 0).unwrap().activators[0].outputs, vec!["Y".to_string()]);
        assert_eq!(store.all(), [("L4", "X")], "the profile's own file is unchanged");
        p.lay(None, &mut store).unwrap();
        assert!(store.game_layer().is_empty());
        p.lay(Some(ov.clone()), &mut store).unwrap();
        p.enter(ctx, &mut store).unwrap();
        assert!(p.current_overlay().is_none(), "a full preset replaces the game changes");
        // Using a profile leaves the game context; the profile's files are untouched.
        p.activate(0, &mut store).unwrap();
        assert!(p.context().is_none() && p.current_overlay().is_none());
        assert_eq!(store.all(), [("L4", "X")]);
        assert_eq!(p.active_settings_path("trackpad"), p.settings_path(0, "trackpad"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
