//! GodCode: desktop entry point.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agents;
mod app;
mod assistant;
mod branding;
mod editor;
mod explorer;
mod field;
mod icon;
mod lite;
mod live;
mod mcp;
mod platform;
mod plugins;
mod postgres;
mod preview;
mod servers;
mod storage;
mod terminal;
mod theme;
mod toasts;
mod tools;
mod ui;
mod updates;
mod websocket;
mod webview;
mod window;

use gpui_kit::*;

pub const APP_NAME: &str = "GodCode";
const MIN_SIZE: (f32, f32) = (760.0, 480.0);

/// Writes the warnings and errors of GPUI and the other crates to stderr.
struct StderrLog;

impl log::Log for StderrLog {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Warn
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            eprintln!("[{} {}] {}", record.level(), record.target(), record.args());
        }
    }

    fn flush(&self) {}
}

fn main() {
    if log::set_logger(&StderrLog).is_ok() {
        log::set_max_level(log::LevelFilter::Warn);
    }
    let paths: Vec<std::path::PathBuf> = std::env::args_os().skip(1).map(Into::into).collect();
    let remembered = window::load(lite::vec2(MIN_SIZE.0, MIN_SIZE.1));
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            ui::register_fonts(cx);
            // The window closed is the app closed.
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let (width, height) = remembered
                .size
                .map_or((1280.0, 860.0), |size| (size.x, size.y));
            let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
            let options = WindowOptions {
                window_bounds: Some(if remembered.maximized {
                    WindowBounds::Maximized(bounds)
                } else {
                    WindowBounds::Windowed(bounds)
                }),
                // The app draws its own title bar.
                titlebar: Some(TitlebarOptions {
                    title: Some(APP_NAME.into()),
                    appears_transparent: true,
                    traffic_light_position: Some(point(px(14.0), px(12.0))),
                }),
                window_min_size: Some(size(px(MIN_SIZE.0), px(MIN_SIZE.1))),
                app_id: Some("godcode".into()),
                // Opaque windows are cleared to white before each frame: a white flash
                // whenever a frame is late or the window grows. This clears to nothing.
                window_background: WindowBackgroundAppearance::Transparent,
                ..Default::default()
            };
            let paths = paths.clone();
            let opened = gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| app::GodApp::open(paths, window, cx))
            });
            if let Err(err) = opened {
                eprintln!("{APP_NAME}: cannot open the window: {err}");
                cx.quit();
            }
        });
}
