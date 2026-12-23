mod app;
mod config;
mod control;
mod midi;
mod panels;
mod pipewire_control;
mod spectrum;
mod tray;
mod ui;

use app::AppState;
use config::Config;
use gpui_kit::{AppContext, QuitMode};
use std::time::Duration;
use tray::TrayCommand;

fn main() {
    // Single source of truth for config location
    let config_path = shellexpand::tilde("~/.bin/audio/nanokontrol2/config.toml").to_string();
    let config = Config::load_with_fallback(&config_path, &config_path)
        .unwrap_or_else(|_| Config::default());

    // Quiet the UI framework; the app's own level is set from the config at runtime.
    env_logger::Builder::new()
        .filter_level(log::LevelFilter::Warn)
        .filter_module("korg_midi_volume", log::LevelFilter::Trace)
        .parse_default_env()
        .init();

    // MIDI and audio run here whether or not a window is open, which is what keeps the
    // hardware working while hidden in the tray.
    let control = app::start_backend(&config);
    let (tray, tray_commands) = app::start_tray(&config).unzip();
    let start_hidden = tray.is_some() && config.ui.start_minimized.unwrap_or(false);

    gpui_kit::application()
        .with_assets(ui::AppAssets)
        // Closing the window may only hide it, so the app decides when to quit.
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            gpui_kit::init(cx);
            panels::theme::init(cx);
            let state = cx.new(|cx| AppState::new(control, tray, config, config_path, cx));
            if !start_hidden {
                ui::open(&state, cx);
            }

            let Some(commands) = tray_commands else {
                return;
            };
            cx.spawn(async move |cx| loop {
                while let Ok(command) = commands.try_recv() {
                    cx.update(|cx| match command {
                        TrayCommand::ShowHide => ui::toggle(&state, cx),
                        TrayCommand::Quit => ui::quit(&state, cx),
                    });
                }
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
            })
            .detach();
        });
}
