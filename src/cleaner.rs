//! Background deletion of the files the user confirmed.
//!
//! Every file is verified again immediately before it is removed:
//! - still inside its cleanup location and outside protected folders,
//!   checked on both the stored path and the canonical (resolved) path;
//! - still a regular file (not a symlink / junction);
//! - same size and modification time as when it was scanned.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use crate::safety::{is_reparse_meta, is_reparse_point, normalize, SafetyPolicy};
use crate::scanner::Notify;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeleteMode {
    RecycleBin,
    Permanent,
}

impl DeleteMode {
    pub fn label(self) -> &'static str {
        match self {
            DeleteMode::RecycleBin => "Move to Recycle Bin",
            DeleteMode::Permanent => "Delete permanently",
        }
    }
}

pub struct CleanItem {
    pub cat: usize,
    pub idx: usize,
    pub path: PathBuf,
    pub root: PathBuf,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

#[derive(Clone, Debug)]
pub struct CleanReport {
    pub finished_at: chrono::DateTime<chrono::Local>,
    pub mode: DeleteMode,
    pub requested: usize,
    /// (category index, entry index) of every file that is gone now.
    pub removed: Vec<(usize, usize)>,
    pub bytes: u64,
    pub skipped_changed: usize,
    pub skipped_safety: usize,
    pub failed: usize,
    pub failures: Vec<(String, String)>,
    pub dirs_removed: usize,
    pub elapsed: Duration,
    pub cancelled: bool,
}

impl CleanReport {
    pub fn removed_files(&self) -> usize {
        self.removed.len()
    }
}

pub enum CleanMsg {
    Progress { done: usize, total: usize, bytes: u64 },
    Finished(CleanReport),
}

enum Verdict {
    Ok,
    AlreadyGone,
    Changed,
    Unsafe(String),
}

fn verify(item: &CleanItem, policy: &SafetyPolicy) -> Verdict {
    if let Err(e) = policy.check_file(&item.path, &item.root) {
        return Verdict::Unsafe(e);
    }
    let meta = match fs::symlink_metadata(&item.path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Verdict::AlreadyGone,
        Err(_) => return Verdict::Changed,
    };
    if !meta.is_file() || is_reparse_meta(&meta) {
        return Verdict::Unsafe("no longer a regular file".into());
    }
    if meta.len() != item.size || meta.modified().ok() != item.modified {
        return Verdict::Changed;
    }
    // Resolve junctions in parent folders: the real location must still be
    // inside the real cleanup location.
    let (Ok(real_file), Ok(real_root)) = (fs::canonicalize(&item.path), fs::canonicalize(&item.root)) else {
        return Verdict::Changed;
    };
    if let Err(e) = policy.check_file(&real_file, &real_root) {
        return Verdict::Unsafe(format!("resolved path {e}"));
    }
    Verdict::Ok
}

fn remove_permanently(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            // Read-only temp files are common; clear the flag and retry once.
            let mut perms = fs::metadata(path)?.permissions();
            if perms.readonly() {
                #[allow(clippy::permissions_set_readonly_false)]
                perms.set_readonly(false);
                fs::set_permissions(path, perms)?;
                fs::remove_file(path)
            } else {
                Err(e)
            }
        }
        Err(e) => Err(e),
    }
}

/// Remove folders left empty by the cleanup, never the cleanup location
/// itself and never anything outside it.
fn prune_empty_dirs(dirs: HashMap<PathBuf, PathBuf>, policy: &SafetyPolicy) -> usize {
    let mut list: Vec<(PathBuf, PathBuf)> = dirs.into_iter().collect();
    list.sort_by_key(|(d, _)| std::cmp::Reverse(d.components().count()));
    let mut removed = 0;
    for (dir, root) in list {
        let root_norm = normalize(&root);
        let mut current = dir;
        loop {
            if normalize(&current) == root_norm
                || policy.check_file(&current, &root).is_err()
                || is_reparse_point(&current)
            {
                break;
            }
            if fs::remove_dir(&current).is_err() {
                break; // not empty (or in use): stop climbing
            }
            removed += 1;
            match current.parent() {
                Some(p) => current = p.to_path_buf(),
                None => break,
            }
        }
    }
    removed
}

pub fn spawn_clean(
    items: Vec<CleanItem>,
    policy: Arc<SafetyPolicy>,
    mode: DeleteMode,
    cancel: Arc<AtomicBool>,
    notify: Notify,
) -> Receiver<CleanMsg> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let start = Instant::now();
        let total = items.len();
        let mut report = CleanReport {
            finished_at: chrono::Local::now(),
            mode,
            requested: total,
            removed: Vec::new(),
            bytes: 0,
            skipped_changed: 0,
            skipped_safety: 0,
            failed: 0,
            failures: Vec::new(),
            dirs_removed: 0,
            elapsed: Duration::ZERO,
            cancelled: false,
        };
        let mut touched_dirs: HashMap<PathBuf, PathBuf> = HashMap::new();
        let mut done = 0usize;
        let mut last = Instant::now();
        let fail = |report: &mut CleanReport, path: &Path, why: String| {
            report.failed += 1;
            if report.failures.len() < 500 {
                report.failures.push((path.display().to_string(), why));
            }
        };

        const BATCH: usize = 200;
        for chunk in items.chunks(BATCH) {
            if cancel.load(Ordering::Relaxed) {
                report.cancelled = true;
                break;
            }
            // Verify first, then act on the verified files only.
            let mut ok: Vec<&CleanItem> = Vec::with_capacity(chunk.len());
            for item in chunk {
                match verify(item, &policy) {
                    Verdict::Ok => ok.push(item),
                    Verdict::AlreadyGone => report.removed.push((item.cat, item.idx)),
                    Verdict::Changed => report.skipped_changed += 1,
                    Verdict::Unsafe(why) => {
                        report.skipped_safety += 1;
                        if report.failures.len() < 500 {
                            report.failures.push((item.path.display().to_string(), format!("blocked: {why}")));
                        }
                    }
                }
            }

            let mut succeeded: Vec<&CleanItem> = Vec::new();
            match mode {
                DeleteMode::Permanent => {
                    for item in ok {
                        match remove_permanently(&item.path) {
                            Ok(()) => succeeded.push(item),
                            Err(e) => fail(&mut report, &item.path, e.to_string()),
                        }
                    }
                }
                DeleteMode::RecycleBin => {
                    let paths: Vec<&Path> = ok.iter().map(|i| i.path.as_path()).collect();
                    if !paths.is_empty() && trash::delete_all(&paths).is_ok() {
                        succeeded.extend(ok);
                    } else {
                        // Fall back to one by one so a single locked file does
                        // not fail the whole batch.
                        for item in ok {
                            if !item.path.exists() {
                                succeeded.push(item);
                                continue;
                            }
                            match trash::delete(&item.path) {
                                Ok(()) => succeeded.push(item),
                                Err(e) => fail(&mut report, &item.path, e.to_string()),
                            }
                        }
                    }
                }
            }
            for item in succeeded {
                report.removed.push((item.cat, item.idx));
                report.bytes += item.size;
                if let Some(parent) = item.path.parent() {
                    touched_dirs
                        .entry(parent.to_path_buf())
                        .or_insert_with(|| item.root.clone());
                }
            }

            done += chunk.len();
            if last.elapsed() > Duration::from_millis(50) {
                let _ = tx.send(CleanMsg::Progress { done, total, bytes: report.bytes });
                notify();
                last = Instant::now();
            }
        }

        report.dirs_removed = prune_empty_dirs(touched_dirs, &policy);
        report.elapsed = start.elapsed();
        report.finished_at = chrono::Local::now();
        let _ = tx.send(CleanMsg::Finished(report));
        notify();
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn temp_root(name: &str) -> PathBuf {
        let base = std::env::temp_dir()
            .join("sweepline-tests")
            .join(format!("{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        base
    }

    fn make_file(path: &Path, bytes: usize) -> CleanItem {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut f = fs::File::create(path).unwrap();
        f.write_all(&vec![7u8; bytes]).unwrap();
        drop(f);
        let meta = fs::metadata(path).unwrap();
        CleanItem {
            cat: 0,
            idx: 0,
            path: path.to_path_buf(),
            root: PathBuf::new(),
            size: meta.len(),
            modified: meta.modified().ok(),
        }
    }

    fn run(items: Vec<CleanItem>, policy: SafetyPolicy) -> CleanReport {
        let rx = spawn_clean(
            items,
            Arc::new(policy),
            DeleteMode::Permanent,
            Arc::new(AtomicBool::new(false)),
            Arc::new(|| {}),
        );
        loop {
            if let CleanMsg::Finished(r) = rx.recv().unwrap() {
                return r;
            }
        }
    }

    #[test]
    fn deletes_verified_files_and_prunes_empty_dirs() {
        let root = temp_root("delete");
        let mut a = make_file(&root.join("a.tmp"), 10);
        let mut b = make_file(&root.join(r"sub\deep\b.tmp"), 20);
        a.root = root.clone();
        b.root = root.clone();
        b.idx = 1;
        let report = run(vec![a, b], SafetyPolicy::new(vec![], vec![]));
        assert_eq!(report.removed_files(), 2);
        assert_eq!(report.bytes, 30);
        assert!(!root.join("a.tmp").exists());
        assert!(!root.join("sub").exists(), "empty folders are pruned");
        assert!(root.exists(), "the cleanup location itself is kept");
    }

    #[test]
    fn skips_files_changed_since_scan() {
        let root = temp_root("changed");
        let mut a = make_file(&root.join("a.tmp"), 10);
        a.root = root.clone();
        fs::write(&a.path, vec![1u8; 99]).unwrap();
        let report = run(vec![a], SafetyPolicy::new(vec![], vec![]));
        assert_eq!(report.removed_files(), 0);
        assert_eq!(report.skipped_changed, 1);
        assert!(root.join("a.tmp").exists());
    }

    #[test]
    fn blocks_protected_and_outside_files() {
        let root = temp_root("protected");
        let mut keep = make_file(&root.join(r"keep\important.docx"), 5);
        keep.root = root.clone();
        let outside_dir = temp_root("outside");
        let mut outside = make_file(&outside_dir.join("x.tmp"), 5);
        outside.root = root.clone();
        outside.idx = 1;
        let policy = SafetyPolicy::new(vec![root.join("keep").to_string_lossy().into_owned()], vec![]);
        let report = run(vec![keep, outside], policy);
        assert_eq!(report.removed_files(), 0);
        assert_eq!(report.skipped_safety, 2);
        assert!(root.join(r"keep\important.docx").exists());
        assert!(outside_dir.join("x.tmp").exists());
    }
}
