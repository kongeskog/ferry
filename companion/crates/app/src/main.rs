// A release build is a plain Windows app: no console window behind it.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod add;
mod app;
mod content;
mod dialogs;
mod format;
mod logging;
mod row;
mod settings;
mod sidebar;
mod theme;

use ferry_core::{Engine, Paths};
use gpui_kit::component::TitleBar;
use gpui_kit::*;

use crate::app::Ferry;

fn main() {
    let paths = match Paths::discover() {
        Ok(paths) => paths,
        Err(err) => {
            eprintln!("Ferry could not find a place for its data: {err:#}");
            std::process::exit(1);
        }
    };
    logging::init(&paths.data_dir.join("ferry.log"));
    log::info!("Ferry {} starting", env!("CARGO_PKG_VERSION"));

    let (engine, events) = match Engine::start(paths, true) {
        Ok(started) => started,
        Err(err) => {
            log::error!("could not start: {err:#}");
            std::process::exit(1);
        }
    };

    application().with_assets(assets::AllAssets).run(move |cx| {
        init(cx);
        // Stop downloads and helper programs when the app closes.
        let on_quit = engine.clone();
        cx.on_app_quit(move |_| {
            let engine = on_quit.clone();
            async move { engine.shutdown() }
        })
        .detach();
        theme::install(cx, engine.settings().theme);
        app::bind_keys(cx);

        // Closing the window ends the app.
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(1120.), px(740.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(860.), px(560.))),
            ..TitleBar::window_options()
        };
        // Development aids: FERRY_BACKGROUND opens the window without taking
        // the keyboard focus, FERRY_START picks the first screen
        // (downloads, settings, feed, add or add=<link>).
        let background = std::env::var_os("FERRY_BACKGROUND").is_some();
        let options = WindowOptions {
            focus: !background,
            ..options
        };
        let opened = open_window(options, cx, |window, cx| {
            window.set_window_title("Ferry");
            cx.new(|cx| Ferry::new(engine, events, window, cx))
        });
        let (window, ferry) = match opened {
            Ok(opened) => opened,
            Err(err) => {
                log::error!("could not open the window: {err:#}");
                cx.quit();
                return;
            }
        };
        if let Ok(start) = std::env::var("FERRY_START") {
            let _ = window.update(cx, |_, window, cx| {
                ferry.update(cx, |ferry, cx| ferry.start_at(&start, window, cx));
            });
        }
        if !background {
            cx.activate(true);
        }
    });
}
