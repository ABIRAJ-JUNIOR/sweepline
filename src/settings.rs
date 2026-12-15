//! User settings that survive restarts, kept in
//! `%LOCALAPPDATA%\Sweepline\settings.json` next to the history.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// false = Recycle Bin (default), true = delete permanently.
    pub delete_permanently: bool,
    /// Files changed more recently than this are skipped by the scan.
    pub min_age_hours: u32,
    /// Category name -> ticked. Categories not listed use their default.
    pub categories: BTreeMap<String, bool>,
    /// Folders the user never wants scanned or cleaned.
    pub excluded_folders: Vec<String>,
    /// Look for a newer release on GitHub when Sweepline starts.
    pub check_for_updates: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            delete_permanently: false,
            min_age_hours: 24,
            categories: BTreeMap::new(),
            excluded_folders: Vec::new(),
            check_for_updates: true,
        }
    }
}

pub struct SettingsStore {
    path: PathBuf,
}

impl SettingsStore {
    /// `%LOCALAPPDATA%\Sweepline\settings.json`
    pub fn default_location() -> Self {
        let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        Self::at(base.join("Sweepline").join("settings.json"))
    }

    pub fn at(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Missing file -> defaults. An unreadable file is moved aside to
    /// settings.corrupt.json and defaults are used.
    pub fn load(&self) -> Result<Settings, String> {
        let text = match fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Settings::default()),
            Err(e) => return Err(format!("Could not read {}: {e}", self.path.display())),
        };
        match serde_json::from_str::<Settings>(&text) {
            Ok(mut s) => {
                s.min_age_hours = s.min_age_hours.min(168);
                Ok(s)
            }
            Err(e) => {
                let aside = self.path.with_file_name("settings.corrupt.json");
                let _ = fs::rename(&self.path, &aside);
                Err(format!("Settings file was unreadable ({e}); defaults are used and it was moved to {}", aside.display()))
            }
        }
    }

    /// Written to a temp file and renamed, so a crash cannot leave half a file.
    pub fn save(&self, settings: &Settings) -> Result<(), String> {
        let err = |e: io::Error| format!("Could not save settings to {}: {e}", self.path.display());
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir).map_err(err)?;
        }
        let json = serde_json::to_string_pretty(settings).map_err(|e| format!("Could not encode settings: {e}"))?;
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, json).map_err(err)?;
        fs::rename(&tmp, &self.path).map_err(err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store(name: &str) -> SettingsStore {
        let dir = std::env::temp_dir().join(format!("sweepline-settings-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        SettingsStore::at(dir.join("settings.json"))
    }

    #[test]
    fn missing_file_gives_defaults() {
        assert_eq!(temp_store("missing").load().unwrap(), Settings::default());
    }

    #[test]
    fn save_then_load_round_trips() {
        let store = temp_store("roundtrip");
        let mut s = Settings { delete_permanently: true, min_age_hours: 72, check_for_updates: false, ..Default::default() };
        s.categories.insert("Discord cache".into(), false);
        s.excluded_folders.push(r"C:\Users\me\AppData\Local\Temp\keep".into());
        store.save(&s).unwrap();
        assert_eq!(store.load().unwrap(), s);
        let _ = fs::remove_dir_all(store.path().parent().unwrap());
    }

    #[test]
    fn missing_fields_use_defaults_and_age_is_clamped() {
        let store = temp_store("partial");
        fs::create_dir_all(store.path().parent().unwrap()).unwrap();
        fs::write(store.path(), r#"{"min_age_hours":9999,"new_field":1}"#).unwrap();
        let s = store.load().unwrap();
        assert_eq!(s.min_age_hours, 168);
        assert!(s.check_for_updates);
        assert!(!s.delete_permanently);
        let _ = fs::remove_dir_all(store.path().parent().unwrap());
    }

    #[test]
    fn corrupt_file_is_moved_aside() {
        let store = temp_store("corrupt");
        fs::create_dir_all(store.path().parent().unwrap()).unwrap();
        fs::write(store.path(), "not json").unwrap();
        assert!(store.load().is_err());
        assert!(store.path().with_file_name("settings.corrupt.json").exists());
        let _ = fs::remove_dir_all(store.path().parent().unwrap());
    }
}
