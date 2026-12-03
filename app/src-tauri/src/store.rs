//! Per-feature settings files: `<app config dir>/<name>.json`, loaded with defaults when
//! missing or unreadable. Each feature owns its own file, so features never edit each other's.
//!
//! A store can be pointed at another file with [`JsonStore::switch_to`] (used for settings that
//! follow the active profile, see `features::profiles::follow`).

use serde::{Serialize, de::DeserializeOwned};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Manager};

/// Copies a file that couldn't be read to `<name>.bad` next to it, so the next save doesn't lose it.
pub fn keep_bad(path: &Path) {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".bad");
    let _ = std::fs::copy(path, path.with_file_name(name));
}

struct Inner<T> {
    path: PathBuf,
    value: T,
}

pub struct JsonStore<T> {
    inner: Mutex<Inner<T>>,
}

impl<T: Serialize + DeserializeOwned + Default + Clone> JsonStore<T> {
    /// Opens `<config dir>/<name>.json`.
    pub fn open(app: &AppHandle, name: &str) -> anyhow::Result<Self> {
        let path = app.path().app_config_dir()?.join(format!("{name}.json"));
        Ok(Self::at(path))
    }

    pub fn at(path: PathBuf) -> Self {
        let value = Self::read(&path);
        Self { inner: Mutex::new(Inner { path, value }) }
    }

    /// Reads a file of this type without keeping it open (defaults when missing or broken).
    pub fn read(path: &Path) -> T {
        let Ok(bytes) = std::fs::read(path) else { return T::default() };
        serde_json::from_slice(&bytes).unwrap_or_else(|e| {
            eprintln!("settings: {} is damaged, using defaults: {e}", path.display());
            keep_bad(path);
            T::default()
        })
    }

    pub fn get(&self) -> T {
        self.inner.lock().unwrap().value.clone()
    }

    /// The file this store loads from and saves to.
    #[cfg(test)]
    pub fn path(&self) -> PathBuf {
        self.inner.lock().unwrap().path.clone()
    }

    /// Changes the value and writes the file.
    pub fn update<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        let mut g = self.inner.lock().unwrap();
        let r = f(&mut g.value);
        let saved = serde_json::to_string_pretty(&g.value).map_err(Into::into).and_then(|t| crate::features::backup::write_atomic(&g.path, &t));
        if let Err(e) = saved {
            eprintln!("settings: couldn't save: {e:#}");
        }
        r
    }

    /// Points the store at another file and loads it (defaults when missing). Nothing is
    /// written; later [`update`](Self::update)s save to the new file. Returns the new value.
    pub fn switch_to(&self, path: PathBuf) -> T {
        let value = Self::read(&path);
        let mut g = self.inner.lock().unwrap();
        g.path = path;
        g.value = value.clone();
        value
    }

    /// Reads without cloning (for hot paths like `on_frame`).
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        f(&self.inner.lock().unwrap().value)
    }
}

/// Opens a shared calibration store `<dir>/<name>`. The first time (no file yet), `convert`
/// may take its value from the old combined settings file `<dir>/<old_name>` (which is left
/// as it was); `None` keeps the default.
pub fn open_with_import<T, O>(dir: &Path, name: &str, old_name: &str, convert: impl FnOnce(O) -> Option<T>) -> JsonStore<T>
where
    T: Serialize + DeserializeOwned + Default + Clone,
    O: Serialize + DeserializeOwned + Default + Clone,
{
    let path = dir.join(name);
    let first = !path.exists();
    let store = JsonStore::at(path);
    let old = dir.join(old_name);
    if first && old.exists()
        && let Some(v) = convert(JsonStore::<O>::read(&old)) {
            store.update(|c| *c = v);
        }
    store
}

/// Declares a settings struct with every field's default written next to it
/// (`pub field: Type = default,`) and builds its `Default` from those.
macro_rules! with_defaults {
    ($(#[$meta:meta])* pub struct $name:ident { $($(#[$fmeta:meta])* pub $field:ident: $ty:ty = $default:expr),* $(,)? }) => {
        $(#[$meta])*
        pub struct $name {
            $($(#[$fmeta])* pub $field: $ty,)*
        }
        impl Default for $name {
            fn default() -> Self {
                Self { $($field: $default,)* }
            }
        }
    };
}
pub(crate) use with_defaults;

/// A fresh, empty temp folder for a test (`name` must be unique per test).
#[cfg(test)]
pub fn test_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("scs-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switch_to_loads_and_redirects_saves() {
        let d = test_dir("store");
        let (a, b) = (d.join("a/x.json"), d.join("b/x.json"));
        let s: JsonStore<Vec<u32>> = JsonStore::at(a.clone());
        s.update(|v| v.push(1));
        assert_eq!(s.switch_to(b.clone()), Vec::<u32>::new());
        assert!(!b.exists(), "switching alone writes nothing");
        s.update(|v| v.push(2));
        assert_eq!(JsonStore::<Vec<u32>>::read(&a), vec![1]);
        assert_eq!(JsonStore::<Vec<u32>>::read(&b), vec![2]);
        assert_eq!(s.switch_to(a.clone()), vec![1]);
        assert_eq!(s.path(), a);
        let _ = std::fs::remove_dir_all(&d);
    }
}
