//! Build script for Sweepline-Setup.exe.
//!
//! - Embeds the already-built Sweepline.exe as the install payload. Its path
//!   comes from the SWEEPLINE_PAYLOAD environment variable (build-setup.ps1
//!   sets it after building the app).
//! - Embeds the icon, version info and an `asInvoker` manifest: the installer
//!   is per-user, and without the manifest Windows would ask for admin rights
//!   just because the file name contains "Setup".

use std::path::PathBuf;

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
</assembly>
"#;

fn main() {
    println!("cargo:rerun-if-env-changed=SWEEPLINE_PAYLOAD");
    let payload = std::env::var("SWEEPLINE_PAYLOAD").map(PathBuf::from).unwrap_or_else(|_| {
        panic!("SWEEPLINE_PAYLOAD is not set. Build the installer with .\\build-setup.ps1, which builds Sweepline.exe first.")
    });
    let payload = payload.canonicalize().unwrap_or_else(|e| panic!("payload {} not found: {e}", payload.display()));
    println!("cargo:rerun-if-changed={}", payload.display());
    println!("cargo:rustc-env=SWEEPLINE_PAYLOAD_PATH={}", payload.display());

    println!("cargo:rerun-if-changed=../assets/sweepline.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../assets/sweepline.ico")
            .set_manifest(MANIFEST)
            .set("ProductName", "Sweepline")
            .set("FileDescription", "Sweepline Setup")
            .set("CompanyName", "Abiraj Vijayanathan")
            .set("LegalCopyright", "© Abiraj Vijayanathan · github.com/ABIRAJ-JUNIOR");
        res.compile().expect("embed Windows resources");
    }
}
