# Sweepline — PC Cleanup (Rust)

A personal Windows cleanup utility written in Rust with an egui/eframe UI laid
out like a modern API client: icon rail, collapsible category sidebar, tabbed
workspace with a "request bar", bottom console and status bar.

## Download

**[⬇ Download Sweepline for Windows (64-bit)](https://github.com/ABIRAJ-JUNIOR/sweepline/releases/latest)**
— open the latest release and download `Sweepline-v…-windows-x64.exe`.
No installation needed: double-click the `.exe` to run it (Windows 10/11).

> Windows SmartScreen may say "Windows protected your PC" because the app is
> not code-signed. Click **More info → Run anyway**. You can compare the
> file's SHA-256 with the one listed in the release notes.

## Install (Start menu + Windows search)

To have Sweepline show up when you search for it, install it with
`install.ps1` (attached to every release, also in this repo). It needs no admin
rights and installs for the current user only:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\install.ps1
```

This downloads the latest release to `%LOCALAPPDATA%\Programs\Sweepline`, adds a
Start menu shortcut and lists Sweepline under **Settings → Apps → Installed
apps**, where you can uninstall it. Options:

- `-Source .\Sweepline.exe` install an exe you already have instead of downloading
- `-DesktopShortcut` also add a desktop shortcut
- `-Uninstall` remove the app, its shortcuts and its Installed apps entry

Run the same command again to update to the newest release.

## Build & run

```powershell
cargo run --release
```

The executable ends up in `target\release\sweepline.exe` (no console window in
release builds). Run it as administrator to include the Windows Update and
Delivery Optimization caches.

Options:
- `--scan` start a scan right after launch
- `--results` (with `--scan`) open the file list instead of the overview
- `--settings` open the Settings tab (version, developer and GitHub links are at the top)

> If the project lives in a very deep folder and linking fails with
> `LNK1104`, the path is too long for the MSVC linker. Build with a short
> target folder: `$env:CARGO_TARGET_DIR = "C:\build\sweepline"`.

## What it cleans

Windows: user/system Temp, thumbnail cache, WinINet cache, DirectX/NVIDIA/AMD
shader caches, crash dumps, error reports, Windows Update downloads*,
Delivery Optimization cache*.
Browsers: Chrome, Edge, Brave (all profiles, cache folders only), Firefox cache2.
Apps: VS Code, Discord, Slack, Teams (classic) caches.
Developer (off by default): npm, pip, Yarn, NuGet, Cargo registry caches.

\* needs administrator rights; off by default.

## Safety

- Only known cache/temp folders are scanned; nothing is deleted during a scan.
- Files modified within the last N hours (default 24) are skipped.
- A cleanup location may never be a drive root, the Windows folder, a user
  profile, AppData itself, Program Files, etc.
- Protected folders (System32, WinSxS, Installer, Program Files, Documents,
  Desktop, Downloads, Pictures, OneDrive, ...) can never be deleted from.
- Symlinks and junctions are never followed or deleted.
- Right before removal each file is re-checked: still inside its location
  (also after resolving the real path), unchanged size and date, regular file.
- Default mode moves files to the Recycle Bin; permanent deletion is opt-in
  in Settings, and every cleanup needs an explicit confirmation.

## Tests

```powershell
cargo test
```

Covers the path rules, protected-folder blocking, "changed since scan"
skipping and empty-folder pruning (on real temporary files).
