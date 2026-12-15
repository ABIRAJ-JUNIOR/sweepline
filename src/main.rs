// Hide the console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod categories;
mod cleaner;
mod history;
mod logbook;
mod logo;
mod safety;
mod scanner;
mod settings;
mod theme;
mod updater;
mod util;
mod widgets;

use eframe::egui;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Sweepline")
            .with_icon(logo::icon_data())
            // The app draws its own title bar (logo, search, window buttons)
            // instead of the plain Windows one.
            .with_decorations(false)
            .with_inner_size([1320.0, 820.0])
            .with_min_inner_size([1000.0, 620.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Sweepline",
        options,
        Box::new(|cc| Ok(Box::new(app::CleanerApp::new(cc)))),
    )
}
