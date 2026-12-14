//! Sweepline-Setup.exe: a small click-through installer.
//!
//! Installs for the current user only (no admin rights):
//! - %LOCALAPPDATA%\Programs\Sweepline\Sweepline.exe (the embedded payload)
//! - %LOCALAPPDATA%\Programs\Sweepline\uninstall.exe (a copy of this setup)
//! - a Start menu shortcut (so Windows search finds it), optionally a desktop one
//! - an entry under Settings > Apps > Installed apps, whose Uninstall button runs
//!   `uninstall.exe --uninstall`
//!
//! Running it again over an existing install updates it in place.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![allow(dead_code)] // the shared UI modules contain helpers the setup doesn't use

#[path = "../../src/logo.rs"]
mod logo;
#[path = "../../src/theme.rs"]
mod theme;
#[path = "../../src/widgets.rs"]
mod widgets;

use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use eframe::egui::{self, Align, Frame, Layout, Margin, RichText, Sense};
use theme::*;
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

static PAYLOAD: &[u8] = include_bytes!(env!("SWEEPLINE_PAYLOAD_PATH"));
const VERSION: &str = env!("CARGO_PKG_VERSION");
const PUBLISHER: &str = "Abiraj Vijayanathan";
const REPO: &str = env!("CARGO_PKG_REPOSITORY");
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Sweepline";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn main() -> eframe::Result {
    let uninstall = std::env::args().any(|a| a == "--uninstall");

    // `--silent`: no window; exit code 0 on success, 1 on failure.
    // Add `--desktop-shortcut` to also create a desktop shortcut.
    if std::env::args().any(|a| a == "--silent") {
        let result = if uninstall {
            uninstall_app().map(|_| remove_install_dir_after_exit())
        } else {
            install(std::env::args().any(|a| a == "--desktop-shortcut"))
        };
        std::process::exit(if result.is_ok() { 0 } else { 1 });
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(if uninstall { "Uninstall Sweepline" } else { "Sweepline Setup" })
            .with_icon(logo::icon_data())
            .with_inner_size([560.0, 430.0])
            .with_resizable(false)
            .with_maximize_button(false),
        ..Default::default()
    };
    eframe::run_native(
        "Sweepline Setup",
        options,
        Box::new(move |cc| {
            theme::apply(&cc.egui_ctx);
            Ok(Box::new(Setup::new(uninstall)))
        }),
    )
}

// ------------------------------------------------------------------ paths

/// With SWEEPLINE_SETUP_TEST set, every install/uninstall step targets a
/// separate folder, registry key and shortcut name, so the installer can be
/// tested end-to-end without touching a real Sweepline install.
fn test_mode() -> bool {
    std::env::var_os("SWEEPLINE_SETUP_TEST").is_some()
}
fn uninstall_key() -> &'static str {
    if test_mode() {
        r"Software\Microsoft\Windows\CurrentVersion\Uninstall\SweeplineSetupTest"
    } else {
        UNINSTALL_KEY
    }
}
fn shortcut_name() -> &'static str {
    if test_mode() {
        "Sweepline Setup Test.lnk"
    } else {
        "Sweepline.lnk"
    }
}

fn install_dir() -> PathBuf {
    if test_mode() {
        return std::env::temp_dir().join("SweeplineSetupTest");
    }
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\"));
    base.join("Programs").join("Sweepline")
}
fn app_exe(dir: &Path) -> PathBuf {
    dir.join("Sweepline.exe")
}
fn uninstaller(dir: &Path) -> PathBuf {
    dir.join("uninstall.exe")
}

fn installed_version() -> Option<String> {
    RegKey::predef(HKEY_CURRENT_USER).open_subkey(uninstall_key()).ok()?.get_value("DisplayVersion").ok()
}

/// Single-quote a string for PowerShell.
fn ps_quote(s: &Path) -> String {
    format!("'{}'", s.display().to_string().replace('\'', "''"))
}

fn run_hidden_powershell(script: &str) -> io::Result<()> {
    let status = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
        .creation_flags(CREATE_NO_WINDOW)
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("PowerShell exited with {status}")))
    }
}

/// Turn "file in use" errors into an actionable message.
fn explain(e: io::Error, what: &str) -> String {
    match e.raw_os_error() {
        Some(5) | Some(32) => format!("Sweepline is running. Close it and try again.\n({what}: {e})"),
        _ => format!("{what}: {e}"),
    }
}

// ---------------------------------------------------------------- actions

fn install(desktop_shortcut: bool) -> Result<(), String> {
    let dir = install_dir();
    std::fs::create_dir_all(&dir).map_err(|e| explain(e, "Creating the install folder"))?;

    let exe = app_exe(&dir);
    std::fs::write(&exe, PAYLOAD).map_err(|e| explain(e, "Copying Sweepline.exe"))?;

    // Keep a copy of this setup as the uninstaller (unless we *are* that copy).
    let me = std::env::current_exe().map_err(|e| explain(e, "Locating the installer"))?;
    let un = uninstaller(&dir);
    let same = match (me.canonicalize(), un.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    if !same {
        std::fs::copy(&me, &un).map_err(|e| explain(e, "Copying the uninstaller"))?;
    }
    // Older installs made by install.ps1 kept the script here; it is no longer needed.
    let _ = std::fs::remove_file(dir.join("install.ps1"));

    // Shortcuts (WScript.Shell is the simplest dependable way to write .lnk files).
    let mut script = format!(
        "$s = New-Object -ComObject WScript.Shell; \
         function L($p) {{ $l = $s.CreateShortcut($p); $l.TargetPath = {exe}; $l.WorkingDirectory = {dir}; \
         $l.IconLocation = {exe} + ',0'; $l.Description = 'Find and remove temp, cache and junk files'; $l.Save() }}; \
         L (Join-Path ([Environment]::GetFolderPath('Programs')) '{lnk}'); ",
        exe = ps_quote(&exe),
        dir = ps_quote(&dir),
        lnk = shortcut_name(),
    );
    if desktop_shortcut {
        script.push_str(&format!("L (Join-Path ([Environment]::GetFolderPath('Desktop')) '{}'); ", shortcut_name()));
    }
    run_hidden_powershell(&script).map_err(|e| format!("Creating shortcuts: {e}"))?;

    // Settings > Apps > Installed apps entry.
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey(uninstall_key())
        .map_err(|e| format!("Registering the app: {e}"))?;
    let size_kb = (PAYLOAD.len() / 1024) as u32;
    let set = |name: &str, value: &str| key.set_value(name, &value.to_string());
    set("DisplayName", if test_mode() { "Sweepline (setup test)" } else { "Sweepline" })
        .and_then(|_| set("DisplayVersion", VERSION))
        .and_then(|_| set("Publisher", PUBLISHER))
        .and_then(|_| set("DisplayIcon", &format!("{},0", exe.display())))
        .and_then(|_| set("InstallLocation", &dir.display().to_string()))
        .and_then(|_| set("UninstallString", &format!("\"{}\" --uninstall", un.display())))
        .and_then(|_| set("URLInfoAbout", REPO))
        .and_then(|_| key.set_value("NoModify", &1u32))
        .and_then(|_| key.set_value("NoRepair", &1u32))
        .and_then(|_| key.set_value("EstimatedSize", &size_kb))
        .map_err(|e| format!("Registering the app: {e}"))?;
    Ok(())
}

fn uninstall_app() -> Result<(), String> {
    let dir = install_dir();
    let exe = app_exe(&dir);
    if exe.exists() {
        std::fs::remove_file(&exe).map_err(|e| explain(e, "Removing Sweepline.exe"))?;
    }
    let _ = std::fs::remove_file(dir.join("install.ps1"));
    let _ = run_hidden_powershell(&format!(
        "foreach ($f in 'Programs','Desktop') {{ \
           $p = Join-Path ([Environment]::GetFolderPath($f)) '{}'; \
           if (Test-Path $p) {{ Remove-Item $p -Force }} }}",
        shortcut_name()
    ));
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if hkcu.open_subkey(uninstall_key()).is_ok() {
        hkcu.delete_subkey_all(uninstall_key()).map_err(|e| format!("Removing the Installed apps entry: {e}"))?;
    }
    Ok(())
}

/// The uninstaller lives inside the folder it removes, so let a hidden cmd
/// delete the folder a moment after we exit.
fn remove_install_dir_after_exit() {
    let dir = install_dir();
    let _ = Command::new("cmd.exe")
        .raw_arg(format!("/c ping 127.0.0.1 -n 3 >nul & rmdir /s /q \"{}\"", dir.display()))
        .current_dir(std::env::temp_dir())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

// --------------------------------------------------------------------- UI

#[derive(PartialEq)]
enum Stage {
    Ready,
    Done,
    Failed(String),
}

struct Setup {
    uninstall: bool,
    stage: Stage,
    existing: Option<String>,
    desktop: bool,
    launch: bool,
}

impl Setup {
    fn new(uninstall: bool) -> Self {
        Self { uninstall, stage: Stage::Ready, existing: installed_version(), desktop: false, launch: true }
    }

    fn header(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(52.0, 52.0), Sense::hover());
            logo::paint(ui.painter(), r);
            ui.add_space(8.0);
            ui.vertical(|ui| {
                ui.add_space(4.0);
                ui.label(RichText::new("Sweepline").size(20.0).strong().color(TEXT));
                ui.label(RichText::new(format!("Version {VERSION} · by {PUBLISHER}")).size(12.5).color(TEXT_DIM));
            });
        });
    }

    fn body(&mut self, ui: &mut egui::Ui) {
        match (&self.stage, self.uninstall) {
            (Stage::Ready, false) => {
                let title = match &self.existing {
                    Some(v) if v == VERSION => "Reinstall Sweepline".to_string(),
                    Some(v) => format!("Update Sweepline {v} → {VERSION}"),
                    None => "Install Sweepline".to_string(),
                };
                ui.label(RichText::new(title).size(16.0).color(TEXT));
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Sweepline finds temporary, cache and junk files on your PC and removes them safely.")
                        .size(13.0)
                        .color(TEXT_DIM),
                );
                ui.add_space(14.0);
                ui.label(RichText::new("Install location").size(12.0).color(TEXT_FAINT));
                ui.label(RichText::new(install_dir().display().to_string()).monospace().size(12.0).color(TEXT_DIM));
                ui.label(RichText::new("Just for you — no administrator rights needed.").size(12.0).color(TEXT_FAINT));
                ui.add_space(14.0);
                ui.checkbox(&mut self.desktop, "Create a desktop shortcut");
                ui.checkbox(&mut self.launch, "Launch Sweepline when setup finishes");
            }
            (Stage::Done, false) => {
                ui.label(RichText::new("✔  Sweepline is installed").size(16.0).color(SUCCESS));
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Find it any time in the Start menu — just search for \"Sweepline\". You can uninstall it from Settings › Apps › Installed apps.")
                        .size(13.0)
                        .color(TEXT_DIM),
                );
            }
            (Stage::Ready, true) => {
                ui.label(RichText::new("Uninstall Sweepline?").size(16.0).color(TEXT));
                ui.add_space(6.0);
                ui.label(
                    RichText::new("This removes Sweepline, its shortcuts and its Installed apps entry. Files you have already cleaned are not affected.")
                        .size(13.0)
                        .color(TEXT_DIM),
                );
            }
            (Stage::Done, true) => {
                ui.label(RichText::new("✔  Sweepline has been uninstalled").size(16.0).color(SUCCESS));
                ui.add_space(6.0);
                ui.label(RichText::new("Thanks for using Sweepline.").size(13.0).color(TEXT_DIM));
            }
            (Stage::Failed(msg), _) => {
                ui.label(RichText::new("Something went wrong").size(16.0).color(DANGER));
                ui.add_space(6.0);
                ui.label(RichText::new(msg.as_str()).size(13.0).color(TEXT_DIM));
            }
        }
    }

    fn buttons(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let close = |ctx: &egui::Context| ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| match (&self.stage, self.uninstall) {
            (Stage::Ready, false) => {
                let label = match self.existing.as_deref() {
                    Some(v) if v == VERSION => "Reinstall",
                    Some(_) => "Update",
                    None => "Install",
                };
                if widgets::primary_button(ui, label, true).clicked() {
                    self.stage = match install(self.desktop) {
                        Ok(()) => Stage::Done,
                        Err(e) => Stage::Failed(e),
                    };
                }
                if widgets::secondary_button(ui, "Cancel", true).clicked() {
                    close(&ctx);
                }
            }
            (Stage::Done, false) => {
                if widgets::primary_button(ui, "Finish", true).clicked() {
                    if self.launch {
                        let dir = install_dir();
                        let _ = Command::new(app_exe(&dir)).current_dir(&dir).spawn();
                    }
                    close(&ctx);
                }
            }
            (Stage::Ready, true) => {
                if widgets::danger_button(ui, "Uninstall", true).clicked() {
                    self.stage = match uninstall_app() {
                        Ok(()) => Stage::Done,
                        Err(e) => Stage::Failed(e),
                    };
                }
                if widgets::secondary_button(ui, "Cancel", true).clicked() {
                    close(&ctx);
                }
            }
            (Stage::Done, true) => {
                if widgets::primary_button(ui, "Close", true).clicked() {
                    remove_install_dir_after_exit();
                    close(&ctx);
                }
            }
            (Stage::Failed(_), _) => {
                if widgets::primary_button(ui, "Try again", true).clicked() {
                    self.stage = Stage::Ready;
                }
                if widgets::secondary_button(ui, "Close", true).clicked() {
                    close(&ctx);
                }
            }
        });
    }
}

impl eframe::App for Setup {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Closing the window after a finished uninstall still cleans up the folder.
        if self.uninstall && self.stage == Stage::Done && ctx.input(|i| i.viewport().close_requested()) {
            remove_install_dir_after_exit();
        }
        egui::TopBottomPanel::bottom("buttons")
            .exact_height(64.0)
            .frame(Frame::new().fill(PANEL).inner_margin(Margin::symmetric(24, 0)))
            .show(ctx, |ui| self.buttons(ui));
        egui::CentralPanel::default()
            .frame(Frame::new().fill(BG).inner_margin(Margin::same(28)))
            .show(ctx, |ui| {
                self.header(ui);
                ui.add_space(22.0);
                self.body(ui);
                ui.add_space(8.0);
                ui.hyperlink_to(RichText::new("github.com/ABIRAJ-JUNIOR/sweepline").size(12.0), REPO);
            });
    }
}
