//! Preset files: copying settings, and packing / unpacking a preset for export and import
//! (one JSON document, [`EXPORT_VERSION`]). An imported file is checked before anything is
//! written: size, version, only known setting names, only JSON objects.

use super::*;
use crate::features::launches::{self, Launch};

/// Copies the `*.json` setting files `names` from one folder to another (missing ones skipped).
pub(super) fn copy_settings(from: &Path, to: &Path, names: &[&str]) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for n in names {
        let f = from.join(format!("{n}.json"));
        if f.exists() {
            std::fs::copy(&f, to.join(format!("{n}.json")))?;
        }
    }
    Ok(())
}

/// Export format version.
pub const EXPORT_VERSION: u32 = 1;
const MAX_IMPORT: usize = 2 * 1024 * 1024;
/// The file an overlay preset holds.
pub const OVERRIDES: &str = "overrides";

/// A preset as one shareable JSON document: `{ "studio_preset": 1, "name", "color", "files": {
/// "<setting>": <its JSON> } }`. Only the known setting names are written. An overlay preset
/// has just `overrides`.
pub fn pack(dir: &Path, name: &str, color: Option<Rgbw>, names: &[&str]) -> serde_json::Value {
    let mut files = serde_json::Map::new();
    for n in names {
        if let Some(v) = std::fs::read_to_string(dir.join(format!("{n}.json"))).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) {
            files.insert((*n).to_owned(), v);
        }
    }
    serde_json::json!({ "studio_preset": EXPORT_VERSION, "name": name, "color": color, "files": files })
}

/// Reads and checks an exported preset (nothing is written): the whole document.
fn read_preset(text: &str, names: &[&str]) -> anyhow::Result<serde_json::Value> {
    anyhow::ensure!(text.len() <= MAX_IMPORT, "that file is too big to be a preset");
    let v: serde_json::Value = serde_json::from_str(text).map_err(|_| anyhow::anyhow!("that isn't a preset file"))?;
    anyhow::ensure!(
        v.get("studio_preset").and_then(|x| x.as_u64()).is_some_and(|x| x >= 1 && x <= EXPORT_VERSION as u64),
        "that isn't a Steam Controller Studio preset"
    );
    let files = v.get("files").and_then(|f| f.as_object()).ok_or_else(|| anyhow::anyhow!("the preset has no settings"))?;
    anyhow::ensure!(!files.is_empty(), "the preset has no settings");
    for (k, val) in files {
        anyhow::ensure!(names.contains(&k.as_str()) || k == OVERRIDES, "unknown setting \"{k}\" in the preset");
        anyhow::ensure!(val.is_object(), "setting \"{k}\" is broken");
    }
    if let Some(o) = files.get(OVERRIDES) {
        serde_json::from_value::<GameOverrides>(o.clone()).map_err(|_| anyhow::anyhow!("the game changes in the preset are broken"))?;
    }
    Ok(v)
}

/// Checks an exported preset and lists the programs and websites its remaps and radial menu
/// would open (nothing is written).
pub fn preset_launches(text: &str, names: &[&str]) -> anyhow::Result<Vec<Launch>> {
    let v = read_preset(text, names)?;
    let files = v.get("files").and_then(|f| f.as_object()).into_iter().flatten();
    Ok(files.flat_map(|(k, val)| launches::scan(k, val)).collect())
}

/// How many macros an exported preset has (nothing is written).
pub fn preset_macros(text: &str, names: &[&str]) -> anyhow::Result<usize> {
    Ok(read_preset(text, names)?.get("files").map_or(0, launches::macros))
}

/// Reads an exported preset (checks it) and writes its known setting files into `dir`.
/// Returns its name, colour and kind (overlay if it holds `overrides`). Unknown names and
/// non-object values are refused. Program and website launches are left out (the buttons stay
/// unbound) unless `keep_launches`.
pub fn unpack(text: &str, dir: &Path, names: &[&str], keep_launches: bool) -> anyhow::Result<(String, Option<Rgbw>, PresetKind)> {
    let mut v = read_preset(text, names)?;
    if !keep_launches
        && let Some(files) = v.get_mut("files").and_then(|f| f.as_object_mut()) {
            files.values_mut().for_each(|f| {
                launches::strip(f);
            });
        }
    let files = v.get("files").and_then(|f| f.as_object()).ok_or_else(|| anyhow::anyhow!("the preset has no settings"))?;
    std::fs::create_dir_all(dir)?;
    for (k, val) in files {
        std::fs::write(dir.join(format!("{k}.json")), serde_json::to_string_pretty(val)?)?;
    }
    let kind = if files.contains_key(OVERRIDES) { PresetKind::Overlay } else { PresetKind::Full };
    let name = clean(v.get("name").and_then(|n| n.as_str()).unwrap_or("Imported"), MAX_NAME, false).unwrap_or_default();
    let color = v.get("color").and_then(|c| serde_json::from_value::<Rgbw>(c.clone()).ok());
    Ok((if name.is_empty() { "Imported".into() } else { name }, color, kind))
}
