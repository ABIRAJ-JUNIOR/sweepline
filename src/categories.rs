//! Cleanup categories and the folders they cover on this PC.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    System,
    Browsers,
    Applications,
    Developer,
}

impl Group {
    pub const ALL: [Group; 4] = [
        Group::System,
        Group::Browsers,
        Group::Applications,
        Group::Developer,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Group::System => "Windows",
            Group::Browsers => "Browsers",
            Group::Applications => "Applications",
            Group::Developer => "Developer tools",
        }
    }
}

#[derive(Clone, Debug)]
pub enum FileFilter {
    All,
    NamePrefix(&'static str),
}

impl FileFilter {
    pub fn matches(&self, file_name: &str) -> bool {
        match self {
            FileFilter::All => true,
            FileFilter::NamePrefix(p) => file_name.to_lowercase().starts_with(p),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ScanRoot {
    pub path: PathBuf,
    pub filter: FileFilter,
    pub recursive: bool,
}

#[derive(Clone, Debug)]
pub struct Category {
    pub name: &'static str,
    pub group: Group,
    pub description: &'static str,
    pub default_enabled: bool,
    pub needs_admin: bool,
    pub roots: Vec<ScanRoot>,
}

impl Category {
    pub fn available(&self) -> bool {
        !self.roots.is_empty()
    }
}

fn env_path(key: &str) -> Option<PathBuf> {
    env::var_os(key)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// Keep only existing directories, de-duplicated (case-insensitive).
fn dirs(paths: impl IntoIterator<Item = Option<PathBuf>>) -> Vec<ScanRoot> {
    let mut seen = std::collections::HashSet::new();
    paths
        .into_iter()
        .flatten()
        .filter(|p| p.is_dir())
        .filter(|p| seen.insert(p.to_string_lossy().to_lowercase()))
        .map(|path| ScanRoot {
            path,
            filter: FileFilter::All,
            recursive: true,
        })
        .collect()
}

fn join(base: &Option<PathBuf>, rel: &str) -> Option<PathBuf> {
    base.as_ref().map(|b| b.join(rel))
}

/// Cache folders of every profile of a Chromium-based browser.
fn chromium_caches(user_data: Option<PathBuf>) -> Vec<Option<PathBuf>> {
    let mut out = Vec::new();
    let Some(ud) = user_data else { return out };
    if let Ok(read) = fs::read_dir(&ud) {
        for entry in read.flatten() {
            let profile = entry.path();
            if !profile.is_dir() {
                continue;
            }
            for sub in ["Cache", "Code Cache", "GPUCache", "DawnGraphiteCache", "DawnWebGPUCache"] {
                out.push(Some(profile.join(sub)));
            }
        }
    }
    for sub in ["ShaderCache", "GrShaderCache", "GraphiteDawnCache"] {
        out.push(Some(ud.join(sub)));
    }
    out
}

fn firefox_caches(profiles: Option<PathBuf>) -> Vec<Option<PathBuf>> {
    let Some(dir) = profiles else { return Vec::new() };
    fs::read_dir(&dir)
        .map(|read| {
            read.flatten()
                .map(|e| Some(e.path().join("cache2")))
                .collect()
        })
        .unwrap_or_default()
}

fn electron_caches(app_dir: Option<PathBuf>) -> Vec<Option<PathBuf>> {
    let Some(d) = app_dir else { return Vec::new() };
    ["Cache", "Code Cache", "GPUCache", "CachedData", "DawnGraphiteCache", "DawnWebGPUCache"]
        .iter()
        .map(|s| Some(d.join(s)))
        .collect()
}

fn single(path: Option<PathBuf>) -> Vec<Option<PathBuf>> {
    vec![path]
}

/// Discover all categories. Categories whose folders do not exist on this PC
/// are still returned (with no roots) so the UI can show them as unavailable.
pub fn discover() -> Vec<Category> {
    let local = env_path("LOCALAPPDATA");
    let roaming = env_path("APPDATA");
    let temp = env_path("TEMP").or_else(|| env_path("TMP"));
    let windir = env_path("WINDIR").or_else(|| env_path("SystemRoot"));
    let progdata = env_path("ProgramData");
    let profile = env_path("USERPROFILE");

    let cat = |name, group, description, default_enabled, needs_admin, roots| Category {
        name,
        group,
        description,
        default_enabled,
        needs_admin,
        roots,
    };

    let thumbnail_roots: Vec<ScanRoot> = join(&local, r"Microsoft\Windows\Explorer")
        .filter(|p| p.is_dir())
        .map(|path| ScanRoot {
            path,
            filter: FileFilter::NamePrefix("thumbcache_"),
            recursive: false,
        })
        .into_iter()
        .collect();

    vec![
        // ---------------------------------------------------------------- Windows
        cat(
            "User temporary files",
            Group::System,
            "Files that programs and installers left behind in your personal Temp folder.",
            true,
            false,
            dirs(single(temp.clone())),
        ),
        cat(
            "Windows temporary files",
            Group::System,
            "System-wide Temp folder. Some files need administrator rights and will be skipped otherwise.",
            true,
            false,
            dirs(single(join(&windir, "Temp"))),
        ),
        cat(
            "Thumbnail cache",
            Group::System,
            "Explorer picture thumbnails. Windows rebuilds them when needed.",
            true,
            false,
            thumbnail_roots,
        ),
        cat(
            "Internet cache (WinINet)",
            Group::System,
            "Temporary internet files used by Windows components and legacy apps.",
            true,
            false,
            dirs(single(join(&local, r"Microsoft\Windows\INetCache"))),
        ),
        cat(
            "Graphics shader caches",
            Group::System,
            "DirectX, NVIDIA and AMD shader caches. Rebuilt automatically by games and apps.",
            true,
            false,
            dirs([
                join(&local, "D3DSCache"),
                join(&local, r"NVIDIA\DXCache"),
                join(&local, r"NVIDIA\GLCache"),
                join(&local, r"AMD\DxCache"),
                join(&local, r"AMD\GLCache"),
            ]),
        ),
        cat(
            "Crash dumps",
            Group::System,
            "Memory dumps written when applications crash.",
            true,
            false,
            dirs(single(join(&local, "CrashDumps"))),
        ),
        cat(
            "Error reports",
            Group::System,
            "Windows Error Reporting archives and queued reports.",
            true,
            false,
            dirs([
                join(&local, r"Microsoft\Windows\WER\ReportArchive"),
                join(&local, r"Microsoft\Windows\WER\ReportQueue"),
                join(&progdata, r"Microsoft\Windows\WER\ReportArchive"),
                join(&progdata, r"Microsoft\Windows\WER\ReportQueue"),
            ]),
        ),
        cat(
            "Windows Update downloads",
            Group::System,
            "Already-installed update packages. Requires running as administrator.",
            false,
            true,
            dirs(single(join(&windir, r"SoftwareDistribution\Download"))),
        ),
        cat(
            "Delivery Optimization cache",
            Group::System,
            "Update files cached for sharing with other PCs. Requires administrator rights.",
            false,
            true,
            dirs(single(join(
                &windir,
                r"ServiceProfiles\NetworkService\AppData\Local\Microsoft\Windows\DeliveryOptimization\Cache",
            ))),
        ),
        // --------------------------------------------------------------- Browsers
        cat(
            "Google Chrome cache",
            Group::Browsers,
            "Cached web content for all Chrome profiles. Bookmarks, passwords and history are not touched.",
            true,
            false,
            dirs(chromium_caches(join(&local, r"Google\Chrome\User Data"))),
        ),
        cat(
            "Microsoft Edge cache",
            Group::Browsers,
            "Cached web content for all Edge profiles. Bookmarks, passwords and history are not touched.",
            true,
            false,
            dirs(chromium_caches(join(&local, r"Microsoft\Edge\User Data"))),
        ),
        cat(
            "Brave cache",
            Group::Browsers,
            "Cached web content for all Brave profiles.",
            true,
            false,
            dirs(chromium_caches(join(&local, r"BraveSoftware\Brave-Browser\User Data"))),
        ),
        cat(
            "Mozilla Firefox cache",
            Group::Browsers,
            "Firefox cache2 folders for every profile.",
            true,
            false,
            dirs(firefox_caches(join(&local, r"Mozilla\Firefox\Profiles"))),
        ),
        // ----------------------------------------------------------- Applications
        cat(
            "Visual Studio Code cache",
            Group::Applications,
            "Editor caches. Settings and extensions are not touched.",
            true,
            false,
            dirs(electron_caches(join(&roaming, "Code"))),
        ),
        cat(
            "Discord cache",
            Group::Applications,
            "Cached images and code for the Discord desktop app.",
            true,
            false,
            dirs(electron_caches(join(&roaming, "discord"))),
        ),
        cat(
            "Slack cache",
            Group::Applications,
            "Cached content for the Slack desktop app.",
            true,
            false,
            dirs(electron_caches(join(&roaming, "Slack"))),
        ),
        cat(
            "Microsoft Teams (classic) cache",
            Group::Applications,
            "Cached content for classic Teams.",
            true,
            false,
            dirs(electron_caches(join(&roaming, r"Microsoft\Teams"))),
        ),
        // -------------------------------------------------------------- Developer
        cat(
            "npm cache",
            Group::Developer,
            "Downloaded npm packages. Will be re-downloaded on next install.",
            false,
            false,
            dirs(single(join(&local, "npm-cache"))),
        ),
        cat(
            "pip cache",
            Group::Developer,
            "Downloaded Python wheels and packages.",
            false,
            false,
            dirs(single(join(&local, r"pip\Cache"))),
        ),
        cat(
            "Yarn cache",
            Group::Developer,
            "Downloaded Yarn packages.",
            false,
            false,
            dirs(single(join(&local, r"Yarn\Cache"))),
        ),
        cat(
            "NuGet HTTP cache",
            Group::Developer,
            "Cached NuGet feed responses and packages.",
            false,
            false,
            dirs(single(join(&local, r"NuGet\v3-cache"))),
        ),
        cat(
            "Cargo registry cache",
            Group::Developer,
            "Downloaded .crate archives. Rust builds will download them again if needed.",
            false,
            false,
            dirs(single(join(&profile, r".cargo\registry\cache"))),
        ),
    ]
}

/// All root folders of a category, for display.
pub fn root_list(cat: &Category) -> Vec<&Path> {
    cat.roots.iter().map(|r| r.path.as_path()).collect()
}
