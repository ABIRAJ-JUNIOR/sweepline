//! Safety rules that every scan location and every file must pass.
//!
//! Defence in depth:
//! 1. A cleanup location (root) must be specific: never a drive root, the
//!    Windows folder, a user profile, AppData itself, Program Files, etc.
//! 2. A file must be strictly *inside* its root and outside every protected
//!    folder (System32, WinSxS, Installer, Documents, Desktop, ...).
//! 3. Symlinks / junctions (reparse points) are never followed or deleted.
//! 4. Right before deletion the file is re-checked using canonical paths
//!    (see `cleaner.rs`) so a swapped junction cannot redirect a delete.

use std::env;
use std::fs;
use std::path::Path;

/// Lower-cased, backslash-separated path without a `\\?\` prefix or trailing
/// separator. Windows paths are case-insensitive, so comparisons use this.
pub fn normalize(path: &Path) -> String {
    let mut s = path.to_string_lossy().replace('/', "\\").to_lowercase();
    if let Some(rest) = s.strip_prefix(r"\\?\unc\") {
        s = format!(r"\\{rest}");
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        s = rest.to_string();
    }
    while s.len() > 1 && s.ends_with('\\') {
        s.pop();
    }
    s
}

/// True when `child` equals `parent` or lies below it (component-aware, so
/// `c:\temp2` is *not* within `c:\temp`). Both must be normalized.
pub fn is_within(child: &str, parent: &str) -> bool {
    child == parent
        || (child.len() > parent.len()
            && child.starts_with(parent)
            && child.as_bytes()[parent.len()] == b'\\')
}

pub fn is_reparse_meta(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// True for symlinks/junctions, and (conservatively) for unreadable paths.
pub fn is_reparse_point(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| is_reparse_meta(&m))
        .unwrap_or(true)
}

pub struct SafetyPolicy {
    /// Folders whose contents are never deleted.
    protected: Vec<String>,
    /// Folders that a cleanup location must never equal or contain.
    broad: Vec<String>,
    /// Folders the user excluded: never scanned, never cleaned.
    excluded: Vec<String>,
}

impl SafetyPolicy {
    pub fn new(protected: Vec<String>, broad: Vec<String>) -> Self {
        let clean = |v: Vec<String>| {
            let mut v: Vec<String> = v
                .into_iter()
                .map(|p| normalize(Path::new(&p)))
                .filter(|p| !p.is_empty())
                .collect();
            v.sort();
            v.dedup();
            v
        };
        Self {
            protected: clean(protected),
            broad: clean(broad),
            excluded: Vec::new(),
        }
    }

    /// The same policy, plus folders the user chose to exclude.
    pub fn with_exclusions(mut self, excluded: &[String]) -> Self {
        let mut v: Vec<String> = excluded
            .iter()
            .map(|p| normalize(Path::new(p.trim())))
            .filter(|p| !p.is_empty())
            .collect();
        v.sort();
        v.dedup();
        self.excluded = v;
        self
    }

    /// Build the policy from this machine's well-known folders.
    pub fn from_env() -> Self {
        let var = |k: &str| env::var(k).ok().filter(|v| !v.trim().is_empty());
        let windir = var("WINDIR").or_else(|| var("SystemRoot"));
        let profile = var("USERPROFILE");
        let system_drive = var("SystemDrive").unwrap_or_else(|| "C:".to_string());

        let mut broad: Vec<String> = vec![format!("{system_drive}\\")];
        for k in [
            "USERPROFILE",
            "LOCALAPPDATA",
            "APPDATA",
            "ProgramData",
            "WINDIR",
            "SystemRoot",
            "ProgramFiles",
            "ProgramFiles(x86)",
            "ProgramW6432",
            "PUBLIC",
            "OneDrive",
        ] {
            if let Some(v) = var(k) {
                broad.push(v);
            }
        }
        if let Some(p) = &profile {
            if let Some(parent) = Path::new(p).parent() {
                broad.push(parent.to_string_lossy().into_owned()); // C:\Users
            }
            broad.push(format!("{p}\\AppData"));
        }

        let mut protected = Vec::new();
        if let Some(w) = &windir {
            for sub in [
                "System32",
                "SysWOW64",
                "WinSxS",
                "servicing",
                "Boot",
                "Fonts",
                "Installer",
                "INF",
                "assembly",
                "Microsoft.NET",
                "SystemApps",
                "SystemResources",
                "Resources",
                "PolicyDefinitions",
            ] {
                protected.push(format!("{w}\\{sub}"));
            }
        }
        for k in ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "OneDrive"] {
            if let Some(v) = var(k) {
                protected.push(v);
            }
        }
        if let Some(p) = &profile {
            for sub in [
                "Desktop",
                "Documents",
                "Downloads",
                "Pictures",
                "Music",
                "Videos",
                "OneDrive",
                "Favorites",
                "Contacts",
                "Links",
                "Saved Games",
                "Searches",
                "3D Objects",
                ".ssh",
            ] {
                protected.push(format!("{p}\\{sub}"));
            }
        }
        if let Some(pd) = var("ProgramData") {
            protected.push(format!("{pd}\\Microsoft\\Windows\\Start Menu"));
        }
        Self::new(protected, broad)
    }

    pub fn protected_paths(&self) -> &[String] {
        &self.protected
    }

    /// Is this folder acceptable as a cleanup location?
    pub fn check_root(&self, root: &Path) -> Result<(), String> {
        let r = normalize(root);
        if r.matches('\\').count() < 2 {
            return Err("location is too close to the drive root".into());
        }
        if let Some(x) = self.excluded.iter().find(|x| is_within(&r, x)) {
            return Err(format!("location is inside your excluded folder {x}"));
        }
        if let Some(b) = self.broad.iter().find(|b| is_within(b, &r)) {
            return Err(format!("location would include the whole of {b}"));
        }
        if let Some(p) = self
            .protected
            .iter()
            .find(|p| is_within(&r, p) || is_within(p, &r))
        {
            return Err(format!("location overlaps protected folder {p}"));
        }
        Ok(())
    }

    /// Is this file (or folder) safe to delete as part of `root`?
    pub fn check_file(&self, file: &Path, root: &Path) -> Result<(), String> {
        let f = normalize(file);
        let r = normalize(root);
        if f == r || !is_within(&f, &r) {
            return Err("outside its cleanup location".into());
        }
        if let Some(p) = self.protected.iter().find(|p| is_within(&f, p)) {
            return Err(format!("inside protected folder {p}"));
        }
        if let Some(x) = self.excluded.iter().find(|x| is_within(&f, x)) {
            return Err(format!("inside your excluded folder {x}"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn policy() -> SafetyPolicy {
        SafetyPolicy::new(
            vec![
                r"C:\Windows\System32".into(),
                r"C:\Users\me\Documents".into(),
                r"C:\Program Files".into(),
            ],
            vec![
                r"C:\".into(),
                r"C:\Windows".into(),
                r"C:\Users\me".into(),
                r"C:\Users\me\AppData\Local".into(),
            ],
        )
    }

    #[test]
    fn normalize_strips_prefix_case_and_trailing_slash() {
        assert_eq!(normalize(Path::new(r"\\?\C:\Temp\")), r"c:\temp");
        assert_eq!(normalize(Path::new("C:/Temp/A")), r"c:\temp\a");
        assert_eq!(normalize(Path::new(r"C:\")), "c:");
    }

    #[test]
    fn within_is_component_aware() {
        assert!(is_within(r"c:\temp\a", r"c:\temp"));
        assert!(is_within(r"c:\temp", r"c:\temp"));
        assert!(!is_within(r"c:\temp2\a", r"c:\temp"));
        assert!(is_within(r"c:\x", "c:"));
    }

    #[test]
    fn roots_must_be_specific() {
        let p = policy();
        assert!(p.check_root(Path::new(r"C:\Windows\Temp")).is_ok());
        assert!(p.check_root(Path::new(r"C:\Users\me\AppData\Local\Temp")).is_ok());
        assert!(p.check_root(Path::new(r"C:\")).is_err());
        assert!(p.check_root(Path::new(r"C:\Windows")).is_err());
        assert!(p.check_root(Path::new(r"C:\Users\me")).is_err());
        assert!(p.check_root(Path::new(r"C:\Users\me\AppData\Local")).is_err());
        assert!(p.check_root(Path::new(r"C:\Users")).is_err());
        assert!(p.check_root(Path::new(r"C:\Windows\System32\Temp")).is_err());
        assert!(p.check_root(Path::new(r"C:\Users\me\Documents\cache")).is_err());
    }

    #[test]
    fn files_must_be_inside_root_and_unprotected() {
        let p = policy();
        let root = PathBuf::from(r"C:\Users\me\AppData\Local\Temp");
        assert!(p.check_file(&root.join("a.tmp"), &root).is_ok());
        assert!(p.check_file(&root.join(r"sub\b.log"), &root).is_ok());
        assert!(p.check_file(&root, &root).is_err());
        assert!(p
            .check_file(Path::new(r"C:\Users\me\AppData\Local\Temp2\x"), &root)
            .is_err());
        assert!(p
            .check_file(Path::new(r"C:\Users\me\Documents\x.docx"), &root)
            .is_err());
        let sneaky = PathBuf::from(r"C:\Windows");
        assert!(p
            .check_file(Path::new(r"C:\Windows\System32\kernel32.dll"), &sneaky)
            .is_err());
    }

    #[test]
    fn excluded_folders_are_never_scanned_or_cleaned() {
        let p = policy().with_exclusions(&[r"C:\Users\me\AppData\Local\Temp\Keep\".into(), "  ".into()]);
        let root = PathBuf::from(r"C:\Users\me\AppData\Local\Temp");
        assert!(p.check_root(&root).is_ok(), "excluding a subfolder keeps the rest of the location");
        assert!(p.check_file(&root.join(r"keep\a.tmp"), &root).is_err());
        assert!(p.check_file(&root.join(r"KEEP\sub\b.log"), &root).is_err(), "case-insensitive");
        assert!(p.check_file(&root.join(r"keeper\c.tmp"), &root).is_ok(), "component-aware");
        assert!(p.check_root(&root.join("Keep")).is_err());
        let whole = policy().with_exclusions(&[root.to_string_lossy().into_owned()]);
        assert!(whole.check_root(&root).is_err());
    }
}
