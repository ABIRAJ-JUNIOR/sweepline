// Hide the console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod categories;
mod cleaner;
mod logbook;
mod safety;
mod scanner;
mod theme;
mod util;
mod widgets;

use eframe::egui;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Sweepline - PC Cleanup")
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
