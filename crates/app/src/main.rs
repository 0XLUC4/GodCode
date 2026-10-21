//! GodCode: desktop entry point.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agents;
mod app;
mod assistant;
mod branding;
mod editor;
mod explorer;
mod field;
mod live;
mod mcp;
mod platform;
mod plugins;
mod postgres;
mod preview;
mod servers;
mod terminal;
mod theme;
mod toasts;
mod tools;
mod updates;
mod websocket;
mod webview;
mod widgets;
mod window;

pub const APP_NAME: &str = "GodCode";

fn main() -> eframe::Result {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(APP_NAME)
        .with_app_id("godcode")
        .with_inner_size([1280.0, 860.0])
        .with_min_inner_size([760.0, 480.0])
        .with_drag_and_drop(true);
    if let Some(icon) = branding::icon_data() {
        viewport = viewport.with_icon(icon);
    }
    let paths = std::env::args_os().skip(1).map(Into::into).collect();
    let remembered = window::load(egui::vec2(760.0, 480.0));
    if let Some(size) = remembered.size {
        viewport = viewport.with_inner_size(size);
    }
    viewport = viewport.with_maximized(remembered.maximized);
    let options = eframe::NativeOptions {
        viewport,
        // Kept by `window`, which never brings back the size of a minimized window.
        persist_window: false,
        ..Default::default()
    };
    eframe::run_native(
        APP_NAME,
        options,
        Box::new(|cc| Ok(Box::new(app::GodApp::new(cc, paths)))),
    )
}
