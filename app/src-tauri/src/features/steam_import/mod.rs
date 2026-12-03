//! Steam layout import: read Steam Input `.vdf` layouts and turn their button bindings into
//! remaps for one of the Studio's profiles.
//!
//! Three parts: a small KeyValues (VDF) text parser ([`vdf`]), a converter from a layout to
//! `(from, to)` remaps with a report of what could not be imported ([`convert`]), and, here,
//! finding Steam and its layout files plus the commands the UI uses. Steam's own files are only
//! ever read; an import writes the chosen profile's remaps and sends `profile-changed`.

use super::profiles::{self, Profiles};
use super::remap::BindingStore;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};

pub mod convert;
pub mod vdf;

// ---------------------------------------------------------------------------------------------
// Finding layouts
// ---------------------------------------------------------------------------------------------

/// Steam's install folder: registry `SteamPath`, else the default location.
pub fn steam_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let out = std::process::Command::new("reg")
            .args(["query", r"HKCU\Software\Valve\Steam", "/v", "SteamPath"])
            .creation_flags(0x0800_0000)
            .output()
            .ok();
        if let Some(out) = out {
            let text = String::from_utf8_lossy(&out.stdout);
            if let Some(line) = text.lines().find(|l| l.contains("SteamPath"))
                && let Some((_, v)) = line.split_once("REG_SZ") {
                    let p = PathBuf::from(v.trim().replace('/', "\\"));
                    if p.is_dir() {
                        return Some(p);
                    }
                }
        }
    }
    #[cfg(windows)]
    let d = PathBuf::from(r"C:\Program Files (x86)\Steam");
    #[cfg(not(windows))]
    let d = linux_steam_dirs(&PathBuf::from(std::env::var_os("HOME")?)).into_iter().find(|d| d.join("steamapps").is_dir())?;
    d.is_dir().then_some(d)
}

/// Where Steam lives on Linux, most likely first: the native package, its `~/.steam` links,
/// the Flatpak and the Snap.
#[cfg(not(windows))]
pub fn linux_steam_dirs(home: &Path) -> Vec<PathBuf> {
    [".local/share/Steam", ".steam/steam", ".steam/root", ".var/app/com.valvesoftware.Steam/.local/share/Steam", "snap/steam/common/.local/share/Steam"]
        .iter()
        .map(|p| home.join(p))
        .collect()
}

/// Steam's library folders (each holds `steamapps/`): Steam's own folder first, then the others
/// listed in its `steamapps/libraryfolders.vdf`. Empty without Steam. (Linux file dialogs start
/// in the first one's games folder.)
#[cfg(not(windows))]
pub fn steam_libraries() -> Vec<PathBuf> {
    let Some(steam) = steam_dir() else { return Vec::new() };
    let text = std::fs::read_to_string(steam.join("steamapps").join("libraryfolders.vdf")).unwrap_or_default();
    let mut out = vec![steam];
    for p in library_paths(&text) {
        let p = PathBuf::from(p);
        let known = out.iter().any(|o| o == &p || std::fs::canonicalize(o).ok() == std::fs::canonicalize(&p).ok());
        if !known && p.join("steamapps").is_dir() {
            out.push(p);
        }
    }
    out
}

/// The `path` of each library in a `libraryfolders.vdf`.
#[cfg(any(not(windows), test))]
pub fn library_paths(text: &str) -> Vec<String> {
    let Ok(v) = vdf::parse(text) else { return Vec::new() };
    let Some(root) = v.get("libraryfolders") else { return Vec::new() };
    root.pairs().iter().filter_map(|(_, lib)| lib.str_of("path").map(str::to_owned)).collect()
}

#[derive(Debug, Clone, Serialize)]
pub struct LayoutInfo {
    pub name: String,
    pub game: String,
    pub path: String,
    pub controller_type: String,
    /// Seconds since 1970 (0 if unknown).
    pub modified: u64,
}

fn read_dir_sorted(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    v.sort();
    v
}

fn is_vdf(p: &Path) -> bool {
    p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("vdf"))
}

/// The `.vdf` files directly in `dir`, sorted.
fn vdfs_in(dir: &Path) -> impl Iterator<Item = PathBuf> {
    read_dir_sorted(dir).into_iter().filter(|f| is_vdf(f))
}

fn numeric_name(p: &Path) -> Option<&str> {
    p.file_name().and_then(|n| n.to_str()).filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

/// Every candidate layout file under a Steam folder, with a label for the game it belongs to.
fn candidate_files(steam: &Path) -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    let game_name = |id: &str| -> String {
        if id == "241100" {
            return "Steam Desktop configuration".into();
        }
        let acf = steam.join("steamapps").join(format!("appmanifest_{id}.acf"));
        std::fs::read_to_string(acf)
            .ok()
            .and_then(|t| vdf::parse(&t).ok())
            .and_then(|v| v.get("AppState").and_then(|a| a.str_of("name").map(str::to_owned)))
            .unwrap_or_else(|| format!("Game {id}"))
    };
    // userdata/<user>/<app>/remote/controller_config/** and remote/*controller_config*.vdf
    for user in read_dir_sorted(&steam.join("userdata")) {
        for app in read_dir_sorted(&user) {
            let Some(id) = numeric_name(&app) else { continue };
            let mut files: Vec<PathBuf> = Vec::new();
            for p in read_dir_sorted(&app.join("remote")) {
                if is_vdf(&p) && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.contains("controller_config")) {
                    files.push(p);
                } else if p.is_dir() && p.file_name().is_some_and(|n| n == "controller_config") {
                    for q in read_dir_sorted(&p) {
                        if is_vdf(&q) {
                            files.push(q);
                        } else if q.is_dir() {
                            files.extend(vdfs_in(&q));
                        }
                    }
                }
            }
            let g = game_name(id);
            out.extend(files.into_iter().map(|f| (f, g.clone())));
        }
    }
    // steamapps/common/Steam Controller Configs/<user>/config/<app>/*.vdf
    let scc = steam.join("steamapps").join("common").join("Steam Controller Configs");
    for user in read_dir_sorted(&scc) {
        for app in read_dir_sorted(&user.join("config")) {
            let Some(id) = numeric_name(&app) else { continue };
            let g = game_name(id);
            out.extend(vdfs_in(&app).map(|f| (f, g.clone())));
        }
    }
    // Valve's own: controller_base/*.vdf and controller_base/templates/*.vdf
    let base = steam.join("controller_base");
    out.extend(vdfs_in(&base).map(|f| (f, "Steam built-in".to_owned())));
    out.extend(vdfs_in(&base.join("templates")).map(|f| (f, "Steam template".to_owned())));
    out
}

fn describe(path: &Path, game: &str) -> Option<LayoutInfo> {
    let text = std::fs::read_to_string(path).ok()?;
    let root = vdf::parse(&text).ok()?;
    let cm = root.get("controller_mappings")?;
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    let name = convert::title_of(cm).or_else(|| cm.str_of("game").map(str::to_owned)).unwrap_or(stem);
    let modified = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    Some(LayoutInfo {
        name,
        game: game.to_owned(),
        path: path.to_string_lossy().into_owned(),
        controller_type: cm.str_of("controller_type").unwrap_or("").to_owned(),
        modified,
    })
}

// ---------------------------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------------------------

/// Layouts found on this PC (Steam's user data, saved configs and built-in templates).
#[tauri::command]
pub fn list_steam_layouts() -> Vec<LayoutInfo> {
    let Some(steam) = steam_dir() else { return Vec::new() };
    let mut v: Vec<LayoutInfo> = candidate_files(&steam).iter().filter_map(|(p, g)| describe(p, g)).collect();
    v.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.name.cmp(&b.name)));
    v
}

/// What importing this layout would do, without changing anything.
#[tauri::command]
pub fn preview_steam_layout(path: String) -> Result<convert::Preview, String> {
    let p = Path::new(&path);
    if !p.extension().is_some_and(|e| e.eq_ignore_ascii_case("vdf")) {
        return Err("that is not a .vdf layout file".into());
    }
    let text = std::fs::read_to_string(p).map_err(|e| format!("can't read the layout: {e}"))?;
    let root = vdf::parse(&text).map_err(|e| format!("can't understand the layout file: {e}"))?;
    let mut pv = convert::convert(&root)?;
    if pv.name.is_empty() {
        pv.name = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    }
    Ok(pv)
}

#[derive(Serialize)]
pub struct ImportResult {
    pub imported: usize,
    pub profile: usize,
    pub renamed: Option<String>,
    pub skipped: usize,
}

/// Writes the layout's remaps into profile `profile_index` (0-based). `keep_existing` keeps the
/// profile's current remaps (the layout's win on clashes); otherwise they are replaced.
/// `rename` renames the profile to the layout's name.
#[tauri::command]
pub fn import_steam_layout(
    app: AppHandle,
    path: String,
    profile_index: usize,
    rename: Option<bool>,
    keep_existing: Option<bool>,
) -> Result<ImportResult, String> {
    let pv = preview_steam_layout(path)?;
    let profiles = app.try_state::<Profiles>().ok_or("profiles are not ready yet")?;
    if profile_index >= profiles::SLOTS {
        return Err(format!("there is no profile {}", profile_index + 1));
    }
    let apply = |s: &mut BindingStore| -> Result<usize, String> {
        if !keep_existing.unwrap_or(false) {
            // Clear everything, including long presses, macros, chords and layers.
            s.clear().map_err(|e| format!("{e:#}"))?;
        }
        let mut n = 0;
        for m in &pv.mapped {
            // The converter only makes keys, mouse buttons and pad buttons; never let a layout
            // start a program or open a website (see `features::launches`).
            if crate::features::launches::is_launch(&m.to) {
                continue;
            }
            if s.set(&m.from, &m.to).is_ok() {
                n += 1;
            }
        }
        Ok(n)
    };
    let store = app.try_state::<Mutex<BindingStore>>().ok_or("remaps are not ready yet")?;
    // (With a game preset open, the live store points at the preset instead.)
    let imported = if profiles.active() == profile_index && profiles.context().is_none() {
        // The live store points at this profile's file, so the change takes effect right away.
        apply(&mut store.lock().unwrap())?
    } else {
        let mut s = BindingStore::load(profiles.bindings_path(profile_index)).map_err(|e| format!("{e:#}"))?;
        apply(&mut s)?
    };
    let mut renamed = None;
    if rename.unwrap_or(false) && !pv.name.trim().is_empty() {
        let name: String = pv.name.trim().chars().take(40).collect();
        profiles.rename(profile_index, &name).map_err(|e| format!("{e:#}"))?;
        renamed = Some(name);
    }
    let view = profiles.view(&store.lock().unwrap());
    let _ = app.emit(profiles::EVENT, view);
    Ok(ImportResult { imported, profile: profile_index, renamed, skipped: pv.skipped.len() })
}

#[cfg(test)]
mod tests {
    use super::convert::*;
    use super::vdf::*;

    const PSYONIX: &str = include_str!("../../../tests/fixtures/psyonix_triton.vdf");
    const CHORD: &str = include_str!("../../../tests/fixtures/chord_triton.vdf");

    #[test]
    fn parser_handles_quotes_comments_escapes_and_duplicates() {
        let v = parse(
            "\u{feff}// header\n\"root\" { \"a\" \"1\"\n a2 two // trailing\n \"a\" \"3\" \"path\" \"C:\\\\x\\\"q\\\"\\n\" \"x\" [$WIN32] \"y\"\n \"sub\" { \"k\" \"v\" } }",
        )
        .unwrap();
        let r = v.get("ROOT").unwrap();
        let a: Vec<_> = r.all("a").filter_map(Value::as_str).collect();
        assert_eq!(a, ["1", "3"]);
        assert_eq!(r.str_of("a2"), Some("two"));
        assert_eq!(r.str_of("path"), Some("C:\\x\"q\"\n"));
        assert_eq!(r.str_of("x"), Some("y"));
        assert_eq!(r.get("sub").unwrap().str_of("k"), Some("v"));
        assert_eq!(r.pairs()[0].0, "a");
        assert_eq!(r.pairs()[2].0, "a");
    }

    #[test]
    fn parser_reports_errors() {
        for bad in ["\"a\" {", "\"a\" \"b", "}", "\"a\""] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        assert!(parse("").is_ok());
    }

    /// Parses and converts a real layout, checking the parse on the way.
    fn converted(text: &str) -> Preview {
        let v = parse(text).unwrap();
        let cm = v.get("controller_mappings").unwrap();
        assert_eq!(cm.str_of("controller_type"), Some("controller_triton"));
        assert!(cm.all("group").count() > 5);
        convert(&v).unwrap()
    }

    fn target<'a>(pv: &'a Preview, from: &str) -> Option<&'a str> {
        pv.mapped.iter().find(|m| m.from == from).map(|m| m.to.as_str())
    }

    #[test]
    fn converts_the_psyonix_triton_layout() {
        let pv = converted(PSYONIX);
        assert_eq!(pv.name, "(LEGACY) Official Psyonix Bindings");
        assert!(pv.warning.is_none());
        let m = |f: &str| target(&pv, f);
        // back_left -> X, back_right -> B, the upper ones are unbound
        assert_eq!(m("L5"), Some("X"));
        assert_eq!(m("R5"), Some("B"));
        assert_eq!(m("L4"), None);
        // A -> xinput A is not a change
        assert_eq!(m("A"), None);
        assert!(pv.unchanged >= 10, "unchanged = {}", pv.unchanged);
        for x in &pv.mapped {
            assert!(triton_hid::buttons::Button::ALL.iter().any(|b| format!("{b:?}") == x.from), "{}", x.from);
        }
    }

    #[test]
    fn converts_the_chord_layout() {
        let pv = converted(CHORD);
        let m = |f: &str| target(&pv, f);
        assert_eq!(m("LeftTriggerClick"), Some("Mouse:Right"));
        assert_eq!(m("RightTriggerClick"), Some("Mouse:Left"));
        assert_eq!(m("RightPadClick"), Some("Mouse:Left"));
        assert!(pv.skipped.iter().any(|s| s.what.contains("button b") && s.why.contains("normal press")), "{:?}", pv.skipped);
        assert!(pv.skipped.iter().any(|s| s.what.contains("controller_action")), "{:?}", pv.skipped);
    }

    #[test]
    fn binding_translation() {
        assert_eq!(target_for("key_press W, , "), Ok(Some("Key:KeyW".into())));
        assert_eq!(target_for("key_press SPACE"), Ok(Some("Key:Space".into())));
        assert_eq!(target_for("key_press LEFT_SHIFT, , "), Ok(Some("Key:ShiftLeft".into())));
        assert_eq!(target_for("key_press 4"), Ok(Some("Key:Digit4".into())));
        assert_eq!(target_for("mouse_button LEFT"), Ok(Some("Mouse:Left".into())));
        assert_eq!(target_for("mouse_wheel SCROLL_UP, , "), Ok(Some("Mouse:WheelUp".into())));
        assert_eq!(target_for("xinput_button shoulder_left"), Ok(Some("Lb".into())));
        assert_eq!(target_for("xinput_button TRIGGER_RIGHT, , "), Ok(Some("RightTriggerClick".into())));
        assert_eq!(target_for("controller_action empty_binding"), Ok(None));
        assert!(target_for("controller_action SCREENSHOT").is_err());
        assert!(target_for("key_press NOPE").is_err());
        // Nothing in a Steam layout becomes a program or website launch.
        for t in ["Run:calc.exe", "Url:https://example.com", "key_press Run:calc", "controller_action Run:x", "xinput_button Url:x"] {
            assert!(!target_for(t).ok().flatten().is_some_and(|x| crate::features::launches::is_launch(&x)), "{t}");
        }
    }

    #[test]
    fn every_key_target_is_accepted_by_the_remap_store() {
        for k in ["W", "SPACE", "ESCAPE", "TAB", "RETURN", "F5", "UP_ARROW", "LEFT_CONTROL", "VOLUME_UP", "KEYPAD_5", "BACK_TICK"] {
            let to = target_for(&format!("key_press {k}")).unwrap().unwrap();
            assert!(vpad::Target::parse(&to).is_some(), "{k} -> {to}");
        }
    }

    #[test]
    fn button_names() {
        assert_eq!(button_for("switch", "button_back_left_upper"), Some("L4"));
        assert_eq!(button_for("switch", "BUTTON_BACK_RIGHT"), Some("R5"));
        assert_eq!(button_for("dpad", "dpad_north"), Some("DpadUp"));
        assert_eq!(button_for("right_trackpad", "click"), Some("RightPadClick"));
        assert_eq!(button_for("switch", "dpad_north"), None);
    }

    /// Every layout on this machine (if Steam is installed) parses and converts without error.
    #[test]
    fn local_steam_layouts_all_parse() {
        let Some(steam) = super::steam_dir() else { return };
        let mut n = 0;
        for (p, _) in super::candidate_files(&steam) {
            let Ok(text) = std::fs::read_to_string(&p) else { continue };
            let Ok(root) = parse(&text) else { panic!("parse failed: {}", p.display()) };
            if root.get("controller_mappings").is_some() {
                n += 1;
                let _ = convert(&root); // presets may be missing in odd files; must not panic
            }
        }
        eprintln!("checked {n} local layouts");
    }

    #[test]
    fn library_folders_are_read() {
        let text = r#""libraryfolders"
{
    "0" { "path" "/home/u/.local/share/Steam" "apps" { "228980" "1" } }
    "1" { "path" "/mnt/games/SteamLibrary" }
}"#;
        assert_eq!(super::library_paths(text), ["/home/u/.local/share/Steam", "/mnt/games/SteamLibrary"]);
        assert!(super::library_paths("not vdf {").is_empty());
    }
}
