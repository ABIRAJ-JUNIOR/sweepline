//! Update check against this app's own GitHub releases.
//!
//! Uses Windows' built-in curl.exe (from System32, never from PATH), so no
//! network library is linked in. Nothing about the user or the PC is sent:
//! it is one anonymous GET of the public "latest release" API.
//!
//! The installer download is only accepted when it comes from this repo's
//! release download URL, is named Sweepline-Setup-v*.exe, and its size and
//! (when GitHub provides one) SHA-256 digest match the release metadata.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver};
use std::thread;

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::scanner::Notify;

const REPO: &str = "ABIRAJ-JUNIOR/sweepline";

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    /// e.g. "0.1.7" (no leading v)
    pub version: String,
    pub page_url: String,
    pub setup_name: String,
    pub setup_url: String,
    pub setup_size: u64,
    /// Lower-case hex SHA-256, when GitHub published one.
    pub setup_sha256: Option<String>,
}

#[derive(Deserialize)]
struct ApiRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<ApiAsset>,
}

#[derive(Deserialize)]
struct ApiAsset {
    name: String,
    browser_download_url: String,
    size: u64,
    #[serde(default)]
    digest: Option<String>,
}

fn download_prefix() -> String {
    format!("https://github.com/{REPO}/releases/download/")
}

/// Parse the GitHub "latest release" JSON.
pub fn parse_release(json: &str) -> Result<Release, String> {
    let r: ApiRelease = serde_json::from_str(json).map_err(|e| format!("unexpected reply from GitHub ({e})"))?;
    if r.draft || r.prerelease {
        return Err("latest release is not a final release".into());
    }
    let version = r.tag_name.trim().trim_start_matches(['v', 'V']).to_string();
    if parse_version(&version).is_none() {
        return Err(format!("release tag {} is not a version", r.tag_name));
    }
    let asset = r
        .assets
        .into_iter()
        .find(|a| a.name.starts_with("Sweepline-Setup-v") && a.name.ends_with(".exe"))
        .ok_or("the latest release has no Sweepline-Setup installer")?;
    if !asset.browser_download_url.starts_with(&download_prefix()) || asset.name.contains(['/', '\\']) {
        return Err("installer link does not point at this app's GitHub releases".into());
    }
    let setup_sha256 = asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .map(|h| h.to_ascii_lowercase())
        .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()));
    Ok(Release {
        version,
        page_url: r.html_url,
        setup_name: asset.name,
        setup_url: asset.browser_download_url,
        setup_size: asset.size,
        setup_sha256,
    })
}

/// "0.1.7" -> [0, 1, 7]. Anything after '-' or '+' is ignored.
fn parse_version(v: &str) -> Option<Vec<u64>> {
    let core = v.split(['-', '+']).next()?;
    let parts: Option<Vec<u64>> = core.split('.').map(|p| p.parse().ok()).collect();
    parts.filter(|p| !p.is_empty())
}

/// Is `latest` a newer version than `current`?
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(mut a), Some(mut b)) => {
            let n = a.len().max(b.len());
            a.resize(n, 0);
            b.resize(n, 0);
            a > b
        }
        _ => false,
    }
}

fn curl() -> Command {
    let system = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    #[allow(unused_mut)]
    let mut cmd = Command::new(system.join("System32").join("curl.exe"));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.args(["--silent", "--show-error", "--fail", "--location", "--proto", "=https", "--user-agent", "Sweepline-update-check"]);
    cmd
}

fn run(mut cmd: Command) -> Result<Vec<u8>, String> {
    let out = cmd.output().map_err(|e| format!("could not run curl.exe ({e})"))?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() { "no internet connection or GitHub did not answer".into() } else { err })
    }
}

fn fetch_latest() -> Result<Release, String> {
    let mut cmd = curl();
    cmd.args(["--max-time", "15", "--header", "Accept: application/vnd.github+json"]);
    cmd.arg(format!("https://api.github.com/repos/{REPO}/releases/latest"));
    let body = run(cmd)?;
    parse_release(&String::from_utf8_lossy(&body))
}

/// Check in the background. Ok(Some) = newer release, Ok(None) = up to date.
pub fn spawn_check(current: &'static str, notify: Notify) -> Receiver<Result<Option<Release>, String>> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let result = fetch_latest().map(|r| is_newer(&r.version, current).then_some(r));
        let _ = tx.send(result);
        notify();
    });
    rx
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| format!("could not read the download ({e})"))?;
    Ok(Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect())
}

/// Check a downloaded installer against the release metadata.
pub fn verify_download(path: &Path, release: &Release) -> Result<(), String> {
    let size = fs::metadata(path).map_err(|e| format!("download missing ({e})"))?.len();
    if size != release.setup_size {
        return Err(format!("download is {size} bytes, expected {}", release.setup_size));
    }
    if let Some(expected) = &release.setup_sha256 {
        let actual = sha256_file(path)?;
        if &actual != expected {
            return Err("download is damaged (SHA-256 does not match the release)".into());
        }
    }
    Ok(())
}

fn download(release: &Release) -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join("Sweepline-update");
    fs::create_dir_all(&dir).map_err(|e| format!("could not create {} ({e})", dir.display()))?;
    let target = dir.join(&release.setup_name);
    let _ = fs::remove_file(&target);
    let mut cmd = curl();
    cmd.args(["--max-time", "900", "--output"]).arg(&target).arg(&release.setup_url);
    run(cmd)?;
    if let Err(e) = verify_download(&target, release) {
        let _ = fs::remove_file(&target);
        return Err(e);
    }
    Ok(target)
}

/// Download and verify the installer in the background.
pub fn spawn_download(release: Release, notify: Notify) -> Receiver<Result<PathBuf, String>> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(download(&release));
        notify();
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    fn api_json(tag: &str, url: &str, digest: &str) -> String {
        format!(
            r#"{{"tag_name":"{tag}","html_url":"https://github.com/{REPO}/releases/tag/{tag}","draft":false,"prerelease":false,
               "assets":[{{"name":"install.ps1","browser_download_url":"x","size":1}},
                         {{"name":"Sweepline-Setup-v0.1.7.exe","browser_download_url":"{url}","size":11,"digest":"{digest}"}}]}}"#
        )
    }

    #[test]
    fn versions_compare_numerically() {
        assert!(is_newer("0.1.10", "0.1.9"));
        assert!(is_newer("0.2", "0.1.9"));
        assert!(is_newer("1.0.0", "0.99.99"));
        assert!(!is_newer("0.1.6", "0.1.6"));
        assert!(!is_newer("0.1.5", "0.1.6"));
        assert!(!is_newer("0.1.6-beta", "0.1.6"));
        assert!(!is_newer("garbage", "0.1.6"));
    }

    #[test]
    fn parses_release_and_picks_the_setup() {
        let url = format!("{}v0.1.7/Sweepline-Setup-v0.1.7.exe", download_prefix());
        let digest = format!("sha256:{}", "AB".repeat(32));
        let r = parse_release(&api_json("v0.1.7", &url, &digest)).unwrap();
        assert_eq!(r.version, "0.1.7");
        assert_eq!(r.setup_name, "Sweepline-Setup-v0.1.7.exe");
        assert_eq!(r.setup_url, url);
        assert_eq!(r.setup_size, 11);
        assert_eq!(r.setup_sha256.as_deref(), Some("ab".repeat(32).as_str()));
    }

    #[test]
    fn rejects_installers_hosted_elsewhere() {
        let bad = "https://example.com/Sweepline-Setup-v0.1.7.exe";
        assert!(parse_release(&api_json("v0.1.7", bad, "")).is_err());
        let other_repo = "https://github.com/someone/else/releases/download/v0.1.7/Sweepline-Setup-v0.1.7.exe";
        assert!(parse_release(&api_json("v0.1.7", other_repo, "")).is_err());
    }

    #[test]
    fn download_must_match_size_and_digest() {
        let dir = std::env::temp_dir().join(format!("sweepline-update-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("Sweepline-Setup-v0.1.7.exe");
        fs::write(&file, b"hello world").unwrap();
        let good = sha256_file(&file).unwrap();
        let mut r = Release {
            version: "0.1.7".into(),
            page_url: String::new(),
            setup_name: "Sweepline-Setup-v0.1.7.exe".into(),
            setup_url: String::new(),
            setup_size: 11,
            setup_sha256: Some(good),
        };
        assert!(verify_download(&file, &r).is_ok());
        r.setup_sha256 = Some("0".repeat(64));
        assert!(verify_download(&file, &r).is_err());
        r.setup_sha256 = None;
        r.setup_size = 12;
        assert!(verify_download(&file, &r).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    /// Network test: `cargo test --release -- --ignored`. Downloads the real
    /// latest installer and checks it (it is never run).
    #[test]
    #[ignore]
    fn downloads_and_verifies_the_real_latest_installer() {
        let release = fetch_latest().expect("GitHub latest release");
        assert!(release.setup_sha256.is_some(), "GitHub should publish a digest");
        let path = download(&release).expect("download + verify");
        assert_eq!(fs::metadata(&path).unwrap().len(), release.setup_size);
        let _ = fs::remove_file(path);
    }
}
