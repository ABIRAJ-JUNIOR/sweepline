//! Background, read-only scan of the enabled categories.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use walkdir::WalkDir;

use crate::categories::Category;
use crate::logbook::Level;
use crate::safety::{is_reparse_meta, is_reparse_point, SafetyPolicy};

pub type Notify = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone, Debug)]
pub struct FileEntry {
    pub path: PathBuf,
    pub display: String,
    pub size: u64,
    pub modified: Option<SystemTime>,
    /// Index into `CategoryScan::roots`.
    pub root: u16,
    pub selected: bool,
}

impl FileEntry {
    pub fn file_name(&self) -> &str {
        self.display
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or(&self.display)
    }

    pub fn folder(&self) -> &str {
        match self.display.rfind(['\\', '/']) {
            Some(i) => &self.display[..i],
            None => "",
        }
    }
}

#[derive(Debug, Default)]
pub struct CategoryScan {
    pub entries: Vec<FileEntry>,
    pub roots: Vec<PathBuf>,
    pub skipped_recent: u64,
    pub skipped_errors: u64,
    pub skipped_protected: u64,
}

impl CategoryScan {
    pub fn total_bytes(&self) -> u64 {
        self.entries.iter().map(|e| e.size).sum()
    }

    pub fn selected(&self) -> (usize, u64) {
        self.entries
            .iter()
            .filter(|e| e.selected)
            .fold((0, 0), |(n, b), e| (n + 1, b + e.size))
    }
}

pub enum ScanMsg {
    Progress {
        cat: usize,
        files: u64,
        bytes: u64,
        current: String,
    },
    CategoryDone {
        cat: usize,
        scan: CategoryScan,
    },
    Log(Level, String),
    Finished {
        elapsed: Duration,
        cancelled: bool,
    },
}

pub fn spawn_scan(
    jobs: Vec<(usize, Category)>,
    policy: Arc<SafetyPolicy>,
    min_age: Duration,
    cancel: Arc<AtomicBool>,
    notify: Notify,
) -> Receiver<ScanMsg> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let start = Instant::now();
        let cutoff = SystemTime::now().checked_sub(min_age);
        // A file is only ever listed once, even if two locations overlap.
        let mut seen: HashSet<String> = HashSet::new();
        for (cat, category) in jobs {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let scan = scan_category(cat, &category, &policy, cutoff, &cancel, &mut seen, &tx, &notify);
            let _ = tx.send(ScanMsg::CategoryDone { cat, scan });
            notify();
        }
        let _ = tx.send(ScanMsg::Finished {
            elapsed: start.elapsed(),
            cancelled: cancel.load(Ordering::Relaxed),
        });
        notify();
    });
    rx
}

#[allow(clippy::too_many_arguments)]
fn scan_category(
    cat: usize,
    category: &Category,
    policy: &SafetyPolicy,
    cutoff: Option<SystemTime>,
    cancel: &AtomicBool,
    seen: &mut HashSet<String>,
    tx: &Sender<ScanMsg>,
    notify: &Notify,
) -> CategoryScan {
    let mut out = CategoryScan::default();
    let mut files = 0u64;
    let mut bytes = 0u64;
    let mut last_report = Instant::now();

    for root in &category.roots {
        if let Err(reason) = policy.check_root(&root.path) {
            let _ = tx.send(ScanMsg::Log(
                Level::Warn,
                format!("Refused location {}: {reason}", root.path.display()),
            ));
            continue;
        }
        if is_reparse_point(&root.path) {
            let _ = tx.send(ScanMsg::Log(
                Level::Warn,
                format!("Skipped {} (symbolic link or junction)", root.path.display()),
            ));
            continue;
        }
        let root_idx = out.roots.len() as u16;
        out.roots.push(root.path.clone());

        let mut walker = WalkDir::new(&root.path).follow_links(false);
        if !root.recursive {
            walker = walker.max_depth(1);
        }
        let iter = walker.into_iter().filter_entry(|e| {
            // Never descend into or list symlinks / junctions.
            e.depth() == 0
                || !(e.path_is_symlink() || e.metadata().map(|m| is_reparse_meta(&m)).unwrap_or(true))
        });

        for item in iter {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let entry = match item {
                Ok(e) => e,
                Err(_) => {
                    out.skipped_errors += 1;
                    continue;
                }
            };
            if !entry.file_type().is_file() {
                continue;
            }
            if !root.filter.matches(&entry.file_name().to_string_lossy()) {
                continue;
            }
            let meta = match entry.metadata() {
                Ok(m) => m,
                Err(_) => {
                    out.skipped_errors += 1;
                    continue;
                }
            };
            let modified = meta.modified().ok();
            if let (Some(cutoff), Some(m)) = (cutoff, modified) {
                if m > cutoff {
                    // Recently used: likely still in use by a running program.
                    out.skipped_recent += 1;
                    continue;
                }
            }
            let path = entry.into_path();
            if policy.check_file(&path, &root.path).is_err() {
                out.skipped_protected += 1;
                continue;
            }
            let display = path.to_string_lossy().into_owned();
            if !seen.insert(display.to_lowercase()) {
                continue;
            }
            files += 1;
            bytes += meta.len();
            out.entries.push(FileEntry {
                path,
                display,
                size: meta.len(),
                modified,
                root: root_idx,
                selected: true,
            });

            if last_report.elapsed() > Duration::from_millis(80) {
                let current = out.entries.last().map(|e| e.display.clone()).unwrap_or_default();
                let _ = tx.send(ScanMsg::Progress { cat, files, bytes, current });
                notify();
                last_report = Instant::now();
            }
        }
    }
    let _ = tx.send(ScanMsg::Progress {
        cat,
        files,
        bytes,
        current: String::new(),
    });
    out
}
