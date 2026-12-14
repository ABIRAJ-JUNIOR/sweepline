//! Embeds the app icon and version information in the Windows executable,
//! so Explorer, the Start menu, search and the taskbar show the Sweepline
//! logo even before the window opens.

fn main() {
    println!("cargo:rerun-if-changed=assets/sweepline.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/sweepline.ico")
            .set("ProductName", "Sweepline")
            .set("FileDescription", "Sweepline PC Cleanup")
            .set("CompanyName", "Abiraj Vijayanathan")
            .set("LegalCopyright", "© Abiraj Vijayanathan · github.com/ABIRAJ-JUNIOR");
        res.compile().expect("embed Windows resources (icon, version info)");
    }
}
