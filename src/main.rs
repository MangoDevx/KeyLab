// Hide the console window in release builds on Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod assets;
mod profiles;
mod ui;
mod via;

use std::rc::Rc;

use gpui_kit::component::{Theme, ThemeMode, ThemeSet};
use gpui_kit::*;

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();

    gpui_kit::application()
        .with_assets(assets::AppAssets)
        .run(|cx| {
            gpui_kit::init(cx);
            ui::init(cx);
            let themes: ThemeSet = serde_json::from_str(include_str!("../assets/theme.json"))
                .expect("bundled theme is valid");
            // Dark only: the bundled theme set has no light variant.
            Theme::update(cx, |theme| {
                for config in themes.themes {
                    theme.apply_config(&Rc::new(config));
                }
            });
            Theme::change(ThemeMode::Dark, None, cx);
            let bounds = Bounds::centered(None, size(px(1440.), px(940.)), cx);
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("KeyLab".into()),
                        ..Default::default()
                    }),
                    window_min_size: Some(size(px(1080.), px(680.))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| ui::KeyLab::new(window, cx)),
            )
            .detach_and_log_err(cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
        });
}
