//! Cleanup history that survives restarts.
//!
//! Each finished cleanup is summarised (when, mode, counts, bytes) and kept
//! in `%LOCALAPPDATA%\Sweepline\history.json`, newest first, capped at
//! [`MAX_ENTRIES`]. Only counts are stored, never file paths.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Local, TimeZone};
use serde::{Deserialize, Serialize};

use crate::cleaner::{CleanReport, DeleteMode};

pub const MAX_ENTRIES: usize = 200;
const FORMAT_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HistoryEntry {
    /// Unix time (seconds) when the cleanup finished.
    pub finished_at: i64,
    /// true = deleted permanently, false = moved to the Recycle Bin.
    pub permanent: bool,
    pub requested: usize,
    pub removed: usize,
    pub bytes: u64,
    pub skipped_changed: usize,
    pub skipped_safety: usize,
    pub failed: usize,
    pub dirs_removed: usize,
    pub elapsed_secs: f32,
    pub cancelled: bool,
}

impl Default for HistoryEntry {
    fn default() -> Self {
        Self {
            finished_at: 0,
            permanent: false,
            requested: 0,
            removed: 0,
            bytes: 0,
            skipped_changed: 0,
            skipped_safety: 0,
            failed: 0,
            dirs_removed: 0,
            elapsed_secs: 0.0,
            cancelled: false,
        }
    }
}

impl HistoryEntry {
    pub fn from_report(r: &CleanReport) -> Self {
        Self {
            finished_at: r.finished_at.timestamp(),
            permanent: r.mode == DeleteMode::Permanent,
            requested: r.requested,
            removed: r.removed_files(),
            bytes: r.bytes,
            skipped_changed: r.skipped_changed,
            skipped_safety: r.skipped_safety,
            failed: r.failed,
            dirs_removed: r.dirs_removed,
            elapsed_secs: r.elapsed.as_secs_f32(),
            cancelled: r.cancelled,
        }
    }

    pub fn finished_local(&self) -> DateTime<Local> {
        Local.timestamp_opt(self.finished_at, 0).single().unwrap_or_else(Local::now)
    }

    pub fn mode(&self) -> DeleteMode {
        if self.permanent {
            DeleteMode::Permanent
        } else {
            DeleteMode::RecycleBin
        }
    }
}

#[derive(Serialize, Deserialize)]
struct HistoryFile {
    version: u32,
    entries: Vec<HistoryEntry>,
}

/// Where the history lives on disk.
pub struct HistoryStore {
    path: PathBuf,
}

impl HistoryStore {
    /// `%LOCALAPPDATA%\Sweepline\history.json`
    pub fn default_location() -> Self {
        let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        Self::at(base.join("Sweepline").join("history.json"))
    }

    pub fn at(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Load the saved history. A missing file is an empty history. A file that
    /// cannot be read is moved aside (history.corrupt.json) rather than being
    /// silently overwritten, and an error is returned so it can be logged.
    pub fn load(&self) -> Result<Vec<HistoryEntry>, String> {
        let text = match fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(format!("Could not read {}: {e}", self.path.display())),
        };
        match serde_json::from_str::<HistoryFile>(&text) {
            Ok(mut f) => {
                f.entries.truncate(MAX_ENTRIES);
                Ok(f.entries)
            }
            Err(e) => {
                let aside = self.path.with_file_name("history.corrupt.json");
                let _ = fs::rename(&self.path, &aside);
                Err(format!("History file was unreadable ({e}); it was moved to {}", aside.display()))
            }
        }
    }

    /// Save (newest first, capped). Written to a temp file and renamed, so a
    /// crash mid-write cannot leave a half-written history behind.
    pub fn save(&self, entries: &[HistoryEntry]) -> Result<(), String> {
        let err = |e: io::Error| format!("Could not save history to {}: {e}", self.path.display());
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir).map_err(err)?;
        }
        let file = HistoryFile { version: FORMAT_VERSION, entries: entries.iter().take(MAX_ENTRIES).cloned().collect() };
        let json = serde_json::to_string_pretty(&file).map_err(|e| format!("Could not encode history: {e}"))?;
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, json).map_err(err)?;
        fs::rename(&tmp, &self.path).map_err(err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store(name: &str) -> HistoryStore {
        let dir = std::env::temp_dir().join(format!("sweepline-history-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        HistoryStore::at(dir.join("history.json"))
    }

    fn entry(n: i64) -> HistoryEntry {
        HistoryEntry { finished_at: 1_700_000_000 + n, removed: n as usize, bytes: n as u64 * 1024, ..Default::default() }
    }

    #[test]
    fn missing_file_is_empty_history() {
        let store = temp_store("missing");
        assert_eq!(store.load().unwrap(), Vec::new());
    }

    #[test]
    fn save_then_load_round_trips() {
        let store = temp_store("roundtrip");
        let entries = vec![entry(3), HistoryEntry { permanent: true, cancelled: true, ..entry(2) }, entry(1)];
        store.save(&entries).unwrap();
        assert_eq!(store.load().unwrap(), entries);
        let _ = fs::remove_dir_all(store.path().parent().unwrap());
    }

    #[test]
    fn history_is_capped() {
        let store = temp_store("cap");
        let entries: Vec<_> = (0..MAX_ENTRIES as i64 + 25).map(entry).collect();
        store.save(&entries).unwrap();
        let loaded = store.load().unwrap();
        assert_eq!(loaded.len(), MAX_ENTRIES);
        assert_eq!(loaded[0], entries[0], "newest entries are the ones kept");
        let _ = fs::remove_dir_all(store.path().parent().unwrap());
    }

    #[test]
    fn corrupt_file_is_moved_aside_not_lost() {
        let store = temp_store("corrupt");
        fs::create_dir_all(store.path().parent().unwrap()).unwrap();
        fs::write(store.path(), "{ not json").unwrap();
        assert!(store.load().is_err());
        let aside = store.path().with_file_name("history.corrupt.json");
        assert_eq!(fs::read_to_string(&aside).unwrap(), "{ not json");
        assert!(!store.path().exists());
        let _ = fs::remove_dir_all(store.path().parent().unwrap());
    }

    #[test]
    fn unknown_and_missing_fields_are_tolerated() {
        let store = temp_store("compat");
        fs::create_dir_all(store.path().parent().unwrap()).unwrap();
        fs::write(store.path(), r#"{"version":1,"entries":[{"finished_at":5,"bytes":10,"future_field":true}]}"#).unwrap();
        let loaded = store.load().unwrap();
        assert_eq!(loaded, vec![HistoryEntry { finished_at: 5, bytes: 10, ..Default::default() }]);
        let _ = fs::remove_dir_all(store.path().parent().unwrap());
    }
}
