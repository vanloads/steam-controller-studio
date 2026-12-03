//! The 3D view's controller skin, saved as one JSON file in the app's config folder:
//! `<config dir>/skin.json`, and the Skin Maker's export of print files to Documents.
//!
//! The UI owns the skin format (`app/ui/view3d/controller3d.js` saveSkin/loadSkin: version 2 =
//! design id or per-part colours, button labels, and decals; it also migrates version 1 files).
//! Decal pictures are inline PNG data URLs, so a skin can reach a few MB, too much for
//! localStorage. The Rust side only checks that it is JSON and not too large, and writes it
//! atomically, so a crash mid-save never leaves a half-written skin.

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

/// Largest skin accepted (a skin with photos on every big part stays well under this).
pub const MAX_BYTES: usize = 20 * 1024 * 1024;

fn skin_path(app: &AppHandle) -> Result<PathBuf, String> {
    app.path().app_config_dir().map(|d| d.join("skin.json")).map_err(|e| e.to_string())
}

/// The saved skin JSON, or `None` when there is none (or it is unreadable / too large).
#[tauri::command]
pub async fn load_skin(app: AppHandle) -> Option<String> {
    read(&skin_path(&app).ok()?)
}

/// Saves the skin JSON (must be valid JSON, at most [`MAX_BYTES`]).
#[tauri::command]
pub async fn save_skin(app: AppHandle, json: String) -> Result<(), String> {
    write(&skin_path(&app)?, &json).map_err(|e| format!("{e:#}"))
}

pub fn read(path: &Path) -> Option<String> {
    let len = std::fs::metadata(path).ok()?.len();
    if len as usize > MAX_BYTES {
        return None;
    }
    std::fs::read_to_string(path).ok().filter(|t| !t.trim().is_empty())
}

pub fn write(path: &Path, json: &str) -> Result<()> {
    if json.len() > MAX_BYTES {
        bail!("the skin is too large ({} MB, the limit is {} MB)", json.len() / (1024 * 1024), MAX_BYTES / (1024 * 1024));
    }
    serde_json::from_str::<serde_json::Value>(json).context("the skin is not valid JSON")?;
    super::backup::write_atomic(path, json)
}

// ---------------------------------------------------------------- Skin Maker export

/// One exported file: either `text` (SVG, JSON) or `base64` (PNG).
#[derive(Debug, serde::Deserialize)]
pub struct ExportFile {
    pub name: String,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub base64: Option<String>,
}

/// Writes the Skin Maker's print files into `Documents\Steam Controller Studio\Skin exports\<name>`
/// and opens that folder. Returns the folder path.
#[tauri::command]
pub async fn export_skin_files(app: AppHandle, folder: String, files: Vec<ExportFile>) -> Result<String, String> {
    export(&app, &folder, &files).map_err(|e| format!("{e:#}"))
}

fn safe_name(s: &str) -> String {
    let t: String = s.chars().map(|c| if c.is_ascii_alphanumeric() || "-_. ".contains(c) { c } else { '_' }).collect();
    let t = t.trim().trim_matches('.').to_string();
    if t.is_empty() { "skin".into() } else { t.chars().take(80).collect() }
}

fn export(app: &AppHandle, folder: &str, files: &[ExportFile]) -> Result<String> {
    let docs = app.path().document_dir().or_else(|_| app.path().home_dir().map(|h| h.join("Documents")));
    let base = docs.context("no Documents folder")?.join("Steam Controller Studio").join("Skin exports");
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let dir = base.join(format!("{} {stamp}", safe_name(folder)));
    std::fs::create_dir_all(&dir).with_context(|| format!("couldn't create {}", dir.display()))?;
    for f in files {
        let bytes = match (&f.text, &f.base64) {
            (Some(t), _) => t.clone().into_bytes(),
            (None, Some(b)) => decode_base64(b).context("bad base64")?,
            _ => bail!("{}: no content", f.name),
        };
        std::fs::write(dir.join(safe_name(&f.name)), bytes).with_context(|| format!("couldn't write {}", f.name))?;
    }
    let _ = std::process::Command::new(if cfg!(windows) { "explorer" } else { "xdg-open" }).arg(&dir).spawn();
    Ok(dir.display().to_string())
}

/// Standard base64 (with or without padding, whitespace ignored, an optional data-URL prefix).
pub fn decode_base64(s: &str) -> Result<Vec<u8>> {
    let s = s.rsplit_once(";base64,").map_or(s, |(_, b)| b);
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        } as u32)
    };
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut n) = (0u32, 0);
    for c in s.bytes() {
        if c == b'=' { break; }
        if c.is_ascii_whitespace() { continue; }
        acc = (acc << 6) | val(c).with_context(|| format!("invalid character {:?}", c as char))?;
        n += 1;
        if n == 4 {
            out.extend_from_slice(&[(acc >> 16) as u8, (acc >> 8) as u8, acc as u8]);
            acc = 0; n = 0;
        }
    }
    match n {
        2 => out.push((acc >> 4) as u8),
        3 => out.extend_from_slice(&[(acc >> 10) as u8, (acc >> 2) as u8]),
        0 => {}
        _ => bail!("truncated base64"),
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_overwrite() {
        let p = crate::store::test_dir("skin-rt").join("new/skin.json"); // the folder is made on save
        assert_eq!(read(&p), None);
        write(&p, r#"{"format":"steam-controller-skin","parts":{}}"#).unwrap();
        write(&p, r##"{"format":"steam-controller-skin","version":2,"design":null,"parts":{"A":{"color":"#ff0000","finish":"gloss"}},"labels":{"extended":false},"decals":[]}"##).unwrap();
        assert!(read(&p).unwrap().contains("#ff0000"));
        assert!(!p.with_extension("json.tmp").exists());
        let _ = std::fs::remove_dir_all(p.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn rejects_bad_or_huge_json() {
        let d = crate::store::test_dir("skin-bad");
        let p = d.join("skin.json");
        assert!(write(&p, "{not json").is_err());
        let big = format!("\"{}\"", "a".repeat(MAX_BYTES));
        assert!(write(&p, &big).is_err());
        assert_eq!(read(&p), None);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn base64_round_trip() {
        assert_eq!(decode_base64("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(decode_base64("aGVsbG8").unwrap(), b"hello");
        assert_eq!(decode_base64("data:image/png;base64,aGk=").unwrap(), b"hi");
        assert_eq!(decode_base64("").unwrap(), b"");
        assert_eq!(safe_name("../evil/name.png"), "_evil_name.png");
    }
}
