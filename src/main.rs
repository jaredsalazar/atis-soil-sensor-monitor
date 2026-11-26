#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod app;
mod csv;
mod ui;
mod worker;

use eframe::egui;
use std::{
    sync::{atomic::AtomicBool, mpsc, Arc},
    thread,
};

use app::App;
use worker::worker;

fn main() -> eframe::Result<()> {
    let app_icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/atis-app-icon.png"))
        .expect("ATIS app icon should be a valid PNG");
    let (tx, rx) = mpsc::channel();
    let (events_tx, events_rx) = mpsc::channel();
    let scan_cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&scan_cancel);
    thread::spawn(move || worker(rx, events_tx, worker_cancel));
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1080.0, 760.0])
            .with_min_inner_size([800.0, 600.0])
            .with_icon(app_icon),
        ..Default::default()
    };
    eframe::run_native(
        "ATIS Soil Sensor Monitor",
        options,
        Box::new(move |_cc| Ok(Box::new(App::new(tx, events_rx, scan_cancel)))),
    )
}
