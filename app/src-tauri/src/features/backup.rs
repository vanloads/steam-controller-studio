//! Settings backup: every JSON file in the app's config folder in one file, and back.
//!
//! A backup is one JSON document ([`Bundle`]):
//!
//! ```json
//! { "format": "steam-controller-studio-backup", "version": 1, "app_version": "0.1.0",
//!   "created": "2026-11-22T03:04:05Z",
//!   "files": { "settings.json": { ... }, "profiles/1/bindings.json": { ... } } }
//! ```
//!
//! Only files with a known shape of path are saved and restored: `<name>.json` at the top of the
//! config folder and `profiles/<n>/<name>.json` (see [`is_known_path`]). Restoring checks the
//! whole bundle first (format tag, paths, sizes, every entry is JSON), then saves the current
//! settings as an automatic backup, then writes each file atomically (temp file + rename) and
//! removes known files the backup doesn't have (so the result matches the backup exactly).
//! Features keep their settings in memory, so the app restarts afterwards (the UI asks).
//! Program and website launches (`Run:` / `Url:` bindings) in a backup are listed before
//! restoring and left out unless the user keeps them (see [`super::launches`]).
//!
//! Backups go to `Documents\Steam Controller Studio\Backups`. The 3D view's look (skin.json) is
//! included; things the web page keeps in its own storage (app colours, stick motion) are not.

use super::launches::{self, Launch};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

pub const FORMAT: &str = "steam-controller-studio-backup";
pub const VERSION: u32 = 1;
/// Largest single file (a skin with pictures can be a few MB; skins.rs allows 20 MB).
pub const MAX_FILE_BYTES: usize = 20 * 1024 * 1024;
pub const MAX_BUNDLE_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_FILES: usize = 256;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Bundle {
    pub format: String,
    pub version: u32,
    #[serde(default)]
    pub app_version: String,
    #[serde(default)]
    pub created: String,
    /// Relative path (forward slashes) -> file content.
    pub files: BTreeMap<String, serde_json::Value>,
}

/// What the UI shows before restoring.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Summary {
    pub app_version: String,
    pub created: String,
    pub files: Vec<String>,
    /// Programs and websites the backup's remaps and radial menus would open.
    pub launches: Vec<Launch>,
    /// How many macros it has (they can type anything).
    pub macros: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct RestoreReport {
    pub written: usize,
    pub removed: usize,
    /// Where the settings from before the restore were saved.
    pub safety_backup: String,
}

/// `name.json` or `profiles/<n>/name.json`, where name is 1-64 of `A-Z a-z 0-9 _ -`.
pub fn is_known_path(rel: &str) -> bool {
    let file_ok = |f: &str| {
        f.strip_suffix(".json").is_some_and(|stem| {
            !stem.is_empty() && stem.len() <= 64 && stem.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        })
    };
    let parts: Vec<&str> = rel.split('/').collect();
    match parts.as_slice() {
        [f] => file_ok(f),
        ["profiles", n, f] => {
            !n.is_empty() && n.len() <= 2 && n.bytes().all(|b| b.is_ascii_digit()) && !n.starts_with('0') && file_ok(f)
        }
        _ => false,
    }
}

/// Every known JSON file under `dir`, as relative paths.
pub fn known_files(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let list = |d: &Path, prefix: &str, out: &mut Vec<String>| {
        let Ok(rd) = std::fs::read_dir(d) else { return };
        for e in rd.flatten() {
            if !e.file_type().is_ok_and(|t| t.is_file()) {
                continue;
            }
            let name = e.file_name().to_string_lossy().to_string();
            let rel = format!("{prefix}{name}");
            if is_known_path(&rel) {
                out.push(rel);
            }
        }
    };
    list(dir, "", &mut out);
    if let Ok(rd) = std::fs::read_dir(dir.join("profiles")) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                list(&e.path(), &format!("profiles/{n}/"), &mut out);
            }
        }
    }
    out.sort();
    out
}

/// Reads the config folder into a bundle. Files that are unreadable, too large or not JSON are
/// skipped (and listed in the second value).
pub fn collect(dir: &Path, app_version: &str, created: &str) -> (Bundle, Vec<String>) {
    let mut files = BTreeMap::new();
    let mut skipped = Vec::new();
    for rel in known_files(dir) {
        let p = dir.join(&rel);
        let value = std::fs::metadata(&p)
            .ok()
            .filter(|m| (m.len() as usize) <= MAX_FILE_BYTES)
            .and_then(|_| std::fs::read_to_string(&p).ok())
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
        match value {
            Some(v) => {
                files.insert(rel, v);
            }
            None => skipped.push(rel),
        }
    }
    let bundle = Bundle { format: FORMAT.into(), version: VERSION, app_version: app_version.into(), created: created.into(), files };
    (bundle, skipped)
}

/// Parses and checks a backup file's text. Nothing is written.
pub fn parse(text: &str) -> Result<Bundle> {
    if text.len() > MAX_BUNDLE_BYTES {
        bail!("this file is too large to be a backup ({} MB, the limit is {} MB)", text.len() >> 20, MAX_BUNDLE_BYTES >> 20);
    }
    let v: serde_json::Value = serde_json::from_str(text).context("this file isn't valid JSON")?;
    if v.get("format").and_then(|f| f.as_str()) != Some(FORMAT) {
        bail!("this isn't a Steam Controller Studio backup");
    }
    let b: Bundle = serde_json::from_value(v).context("this backup is damaged")?;
    if b.version > VERSION {
        bail!("this backup was made by a newer version of the Studio (backup version {})", b.version);
    }
    if b.files.is_empty() {
        bail!("this backup has no settings in it");
    }
    if b.files.len() > MAX_FILES {
        bail!("this backup has too many files ({})", b.files.len());
    }
    for (rel, value) in &b.files {
        if !is_known_path(rel) {
            bail!("this backup has a file the Studio doesn't use: {rel:?}");
        }
        let size = serde_json::to_string(value).map(|s| s.len()).unwrap_or(usize::MAX);
        if size > MAX_FILE_BYTES {
            bail!("{rel} in this backup is too large");
        }
        if rel.rsplit('/').next() == Some("bindings.json") {
            super::actions::ActionSet::parse(&value.to_string()).with_context(|| format!("{rel} in this backup is damaged"))?;
        }
    }
    Ok(b)
}

pub fn summary(b: &Bundle) -> Summary {
    Summary { app_version: b.app_version.clone(), created: b.created.clone(), files: b.files.keys().cloned().collect(), launches: find_launches(b), macros: b.files.values().map(launches::macros).sum() }
}

/// Every program / website launch in the backup's files.
pub fn find_launches(b: &Bundle) -> Vec<Launch> {
    b.files.iter().flat_map(|(rel, v)| launches::scan(rel, v)).collect()
}

/// Takes every program / website launch out of the backup's files; returns how many.
pub fn strip_launches(b: &mut Bundle) -> usize {
    b.files.values_mut().map(launches::strip).sum()
}

/// Writes a checked bundle into `dir`: each file atomically, then removes known files the bundle
/// doesn't have. Returns (written, removed).
pub fn apply(dir: &Path, b: &Bundle) -> Result<(usize, usize)> {
    // Paths were checked by `parse`; check again so `apply` is safe on its own.
    for rel in b.files.keys() {
        if !is_known_path(rel) {
            bail!("refusing to write {rel:?}");
        }
    }
    for (rel, value) in &b.files {
        write_atomic(&dir.join(rel), &serde_json::to_string_pretty(value)?)?;
    }
    let mut removed = 0;
    for rel in known_files(dir) {
        if !b.files.contains_key(&rel) && std::fs::remove_file(dir.join(&rel)).is_ok() {
            removed += 1;
        }
    }
    Ok((b.files.len(), removed))
}

/// Writes a `.json` file through a temp file next to it, making the folder if needed. The
/// rename replaces the old file atomically (MoveFileEx with REPLACE_EXISTING on Windows).
pub fn write_atomic(path: &Path, text: &str) -> Result<()> {
    let parent = path.parent().context("no folder")?;
    std::fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text).with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("replacing {}", path.display()))?;
    Ok(())
}

/// UTC time as `2026-11-22T03:04:05Z` (no date crate needed).
pub fn utc_stamp(unix: u64) -> String {
    let (days, secs) = ((unix / 86_400) as i64, unix % 86_400);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", secs / 3600, secs / 60 % 60, secs % 60)
}

fn now_unix() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Saves `bundle` as `<dir>/<prefix> <date> <time>.json` (never overwrites). Returns the path.
pub fn save_bundle(dir: &Path, prefix: &str, bundle: &Bundle) -> Result<PathBuf> {
    std::fs::create_dir_all(dir).with_context(|| format!("couldn't create {}", dir.display()))?;
    // "2026-11-22T03:04:05Z" -> "2026-11-22 030405" (no colons in Windows file names).
    let stamp = bundle.created.replace('T', " ").replace([':', 'Z'], "");
    let mut path = dir.join(format!("{prefix} {stamp}.json"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{prefix} {stamp} ({n}).json"));
        n += 1;
    }
    let text = serde_json::to_string_pretty(bundle)?;
    write_atomic(&path, &text)?;
    Ok(path)
}

// ---------- Tauri side ----------

fn config_dir(app: &AppHandle) -> Result<PathBuf> {
    app.path().app_config_dir().context("no app config folder")
}

pub fn backups_dir(app: &AppHandle) -> Result<PathBuf> {
    // Linux without XDG user folders set up: ~/Documents, as the desktop would use.
    #[cfg(not(windows))]
    let docs = app.path().document_dir().or_else(|_| app.path().home_dir().map(|h| h.join("Documents")));
    #[cfg(windows)]
    let docs = app.path().document_dir();
    Ok(docs.context("no Documents folder")?.join("Steam Controller Studio").join("Backups"))
}

fn make_backup(app: &AppHandle, prefix: &str) -> Result<PathBuf> {
    let (bundle, skipped) = collect(&config_dir(app)?, &app.package_info().version.to_string(), &utc_stamp(now_unix()));
    if !skipped.is_empty() {
        eprintln!("backup: skipped unreadable files: {skipped:?}");
    }
    save_bundle(&backups_dir(app)?, prefix, &bundle)
}

/// "Back up settings": writes a backup into the Backups folder and shows it in Explorer.
#[tauri::command]
pub async fn backup_settings(app: AppHandle) -> Result<String, String> {
    let path = make_backup(&app, "Studio backup").map_err(|e| format!("{e:#}"))?;
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer").arg(format!("/select,{}", path.display())).spawn();
    #[cfg(not(windows))]
    let _ = std::process::Command::new("xdg-open").arg(path.parent().unwrap_or(&path)).spawn();
    Ok(path.display().to_string())
}

/// Checks a backup file's text and says what's in it (nothing is written).
#[tauri::command]
pub async fn inspect_backup(text: String) -> Result<Summary, String> {
    parse(&text).map(|b| summary(&b)).map_err(|e| format!("{e:#}"))
}

/// Restores a backup: checks it, saves the current settings as a "Before restore" backup,
/// then writes the files. The app should restart afterwards ([`super::system::restart_studio`]).
/// Program and website launches are left out unless `keep_launches` is true.
#[tauri::command]
pub async fn restore_settings_backup(app: AppHandle, text: String, keep_launches: Option<bool>) -> Result<RestoreReport, String> {
    let run = || -> Result<RestoreReport> {
        let mut bundle = parse(&text)?;
        if !keep_launches.unwrap_or(false) {
            strip_launches(&mut bundle);
        }
        let safety = make_backup(&app, "Before restore").context("couldn't back up the current settings first, so nothing was restored")?;
        let (written, removed) = apply(&config_dir(&app)?, &bundle)?;
        Ok(RestoreReport { written, removed, safety_backup: safety.display().to_string() })
    };
    run().map_err(|e| format!("{e:#}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::store::test_dir;

    fn bundle_text(files: &str) -> String {
        format!(r#"{{"format":"{FORMAT}","version":1,"app_version":"0.1.0","created":"2026-11-22T00:00:00Z","files":{files}}}"#)
    }

    #[test]
    fn known_paths() {
        for ok in ["settings.json", "skin.json", "haptics_device.json", "profiles/1/bindings.json", "profiles/4/gyro.json", "profiles/12/x-y.json"] {
            assert!(is_known_path(ok), "{ok}");
        }
        for bad in [
            "../settings.json",
            "profiles/../../x.json",
            "profiles/1/../../evil.json",
            "..\\settings.json",
            "C:/Windows/x.json",
            "/etc/x.json",
            "profiles/0/x.json",
            "profiles/a/x.json",
            "profiles/1/sub/x.json",
            "other/x.json",
            "settings.txt",
            ".json",
            "a.b.json",
            "skin.json.tmp",
            "",
        ] {
            assert!(!is_known_path(bad), "{bad}");
        }
    }

    #[test]
    fn rejects_path_traversal() {
        let e = parse(&bundle_text(r#"{"../../evil.json": {}}"#)).unwrap_err();
        assert!(format!("{e:#}").contains("doesn't use"), "{e:#}");
        assert!(parse(&bundle_text(r#"{"profiles/1/../../../x.json": {}}"#)).is_err());
        assert!(parse(&bundle_text(r#"{"C:\\Windows\\x.json": {}}"#)).is_err());
        // apply() checks again on its own.
        let d = test_dir("backup-trav");
        let mut b = parse(&bundle_text(r#"{"settings.json": {}}"#)).unwrap();
        b.files.insert("../escape.json".into(), serde_json::json!({}));
        assert!(apply(&d.join("cfg"), &b).is_err());
        assert!(!d.join("escape.json").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn rejects_bad_json_and_wrong_format() {
        assert!(parse("{not json").is_err());
        assert!(parse(r#"{"format":"something-else","version":1,"files":{"a.json":{}}}"#).is_err());
        assert!(parse(r#"{"files":{"a.json":{}}}"#).is_err());
        assert!(parse(&bundle_text("{}")).is_err(), "empty backup");
        assert!(parse(&bundle_text(r#"{"a.json": 1, }"#)).is_err(), "trailing comma");
        assert!(parse(&bundle_text(r#"["a.json"]"#)).is_err(), "files must be an object");
        let newer = bundle_text(r#"{"a.json":{}}"#).replace(r#""version":1"#, r#""version":99"#);
        assert!(parse(&newer).is_err());
        let huge = bundle_text(&format!(r#"{{"skin.json": "{}"}}"#, "a".repeat(MAX_FILE_BYTES)));
        assert!(parse(&huge).is_err());
    }

    #[test]
    fn round_trip() {
        let src = test_dir("backup-src");
        std::fs::write(src.join("settings.json"), r#"{"pc_output": false}"#).unwrap();
        std::fs::write(src.join("skin.json"), r#"{"version":2,"design":"stock"}"#).unwrap();
        std::fs::create_dir_all(src.join("profiles/2")).unwrap();
        std::fs::write(src.join("profiles/2/bindings.json"), r#"{"version":2,"actions":{}}"#).unwrap();
        std::fs::write(src.join("broken.json"), "{oops").unwrap();
        std::fs::write(src.join("notes.txt"), "not ours").unwrap();
        std::fs::write(src.join("skin.json.tmp"), "{}").unwrap();

        let (b, skipped) = collect(&src, "0.1.0", "2026-11-22T01:02:03Z");
        assert_eq!(skipped, vec!["broken.json".to_string()]);
        assert_eq!(b.files.keys().collect::<Vec<_>>(), ["profiles/2/bindings.json", "settings.json", "skin.json"]);

        let out = test_dir("backup-out");
        let saved = save_bundle(&out, "Studio backup", &b).unwrap();
        assert!(saved.file_name().unwrap().to_string_lossy().starts_with("Studio backup 2026-11-22 010203"));
        let again = save_bundle(&out, "Studio backup", &b).unwrap();
        assert_ne!(saved, again, "never overwrites");

        let parsed = parse(&std::fs::read_to_string(&saved).unwrap()).unwrap();
        assert_eq!(parsed, b);
        assert_eq!(summary(&parsed).files.len(), 3);

        // Restore into a folder holding other settings: matches the backup afterwards.
        let dst = test_dir("backup-dst");
        std::fs::write(dst.join("settings.json"), r#"{"pc_output": true}"#).unwrap();
        std::fs::create_dir_all(dst.join("profiles/3")).unwrap();
        std::fs::write(dst.join("profiles/3/gyro.json"), "{}").unwrap();
        std::fs::write(dst.join("keep.txt"), "x").unwrap();
        let (written, removed) = apply(&dst, &parsed).unwrap();
        assert_eq!((written, removed), (3, 1));
        assert_eq!(known_files(&dst), known_files(&src).into_iter().filter(|f| f != "broken.json").collect::<Vec<_>>());
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dst.join("settings.json")).unwrap()).unwrap();
        assert_eq!(v["pc_output"], false);
        assert!(dst.join("keep.txt").exists(), "unknown files are left alone");
        assert!(!dst.join("settings.json.tmp").exists());
        for d in [src, out, dst] {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn launches_are_listed_and_left_out_unless_kept() {
        let text = bundle_text(
            r#"{"settings.json": {"pc_output": true},
                "overlay.json": {"slices": [{"label": "Shell", "action": "Run:[\"powershell.exe\",\"-c\",\"x\"]"}]},
                "profiles/1/bindings.json": {"version": 2, "bindings": [{"from": "R4", "activators": [{"outputs": ["Url:https://example.com"]}]},
                                                                      {"from": "A", "activators": [{"outputs": ["Key:Space"]}]}]}}"#,
        );
        let b = parse(&text).unwrap();
        let s = summary(&b);
        assert_eq!(s.launches.len(), 2);
        assert_eq!(s.launches[0].place, "Radial menu, choice \"Shell\"");
        assert_eq!(s.launches[0].target, "powershell.exe -c x");
        assert_eq!((s.launches[1].kind, s.launches[1].place.as_str()), ("website", "Profile 1 remaps, R4"));

        // Kept: written as they are.
        let kept = test_dir("backup-keep");
        apply(&kept, &b).unwrap();
        assert!(std::fs::read_to_string(kept.join("overlay.json")).unwrap().contains("powershell"));

        // Left out (the default): the choice and R4 do nothing, the rest is restored.
        let mut stripped = b.clone();
        assert_eq!(strip_launches(&mut stripped), 2);
        assert!(find_launches(&stripped).is_empty());
        let d = test_dir("backup-strip");
        apply(&d, &stripped).unwrap();
        let ov = std::fs::read_to_string(d.join("overlay.json")).unwrap();
        assert!(!ov.contains("powershell") && ov.contains("Shell"), "{ov}");
        let set = crate::features::actions::ActionSet::parse(&std::fs::read_to_string(d.join("profiles/1/bindings.json")).unwrap()).unwrap();
        assert!(set.binding("R4", 0).is_none());
        assert!(set.binding("A", 0).is_some());
        for x in [kept, d] {
            let _ = std::fs::remove_dir_all(x);
        }
    }

    #[test]
    fn stamps() {
        assert_eq!(utc_stamp(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc_stamp(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(utc_stamp(1_795_316_645), "2026-11-22T03:04:05Z");
    }
}
