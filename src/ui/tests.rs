//! Drives the real window offscreen. Needs a GPU (or Mesa's software Vulkan), so these are
//! ignored by default: `cargo test -- --ignored --test-threads=1`. Set `SCREENSHOT_DIR` to
//! keep an image of every page.

use super::*;
use crate::config::{Config, PresetConfig};
use crate::control::{ControlHandle, SharedFaderState};
use crate::panels::settings::Section;
use crate::panels::theme;
use gpui_kit::test::TestWindowExt;
use gpui_kit::HeadlessAppContext;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

const HARDWARE: &str = "alsa_output.pci-0000_25_00.0.analog-stereo";

struct Harness {
    cx: HeadlessAppContext,
    window: AnyWindowHandle,
    shell: Entity<Shell>,
    state: Entity<AppState>,
}

fn table(entries: &[(&str, &str)]) -> std::collections::HashMap<String, String> {
    let owned = |(cc, name): &(&str, &str)| (cc.to_string(), name.to_string());
    entries.iter().map(owned).collect()
}

impl Harness {
    fn new(theme: &str, width: f32, height: f32) -> Self {
        let mut config = Config::default();
        let midi = &mut config.midi_controls;
        midi.sinks = table(&[("cc_0", "master_sink"), ("cc_1", "comms_sink")]);
        midi.applications = table(&[
            ("cc_16", "Firefox"),
            ("cc_17", "Spotify"),
            ("cc_18", "Telegram Desktop"),
        ]);
        midi.mute_buttons = [("cc_48".to_string(), 0)].into();
        config.ui.theme = Some(theme.to_string());
        config.ui.show_console = Some(true);
        config.ui.spectrum_show_waterfall = Some(true);
        config.ui.spectrum_stereo_mode = Some(true);
        config.presets = vec![PresetConfig {
            name: "Work".to_string(),
            values: [("cc_0".to_string(), 90)].into(),
        }];
        config.active_preset = Some("Work".to_string());

        let control = ControlHandle::detached(SharedFaderState {
            system_fader_values: vec![90, 0],
            system_muted: vec![false, true],
            system_muted_volume: vec![0, 64],
            app_fader_values: vec![76, 50, 127],
            app_muted: vec![false; 3],
            app_muted_volume: vec![0; 3],
        });

        let mut cx = HeadlessAppContext::with_platform(
            gpui_kit::platform::current_platform(true).text_system(),
            Arc::new(AppAssets),
            gpui_kit::platform::current_headless_renderer,
        );
        let opened = Rc::new(RefCell::new(None));
        let state = cx.update(|cx| {
            gpui_kit::init(cx);
            theme::init(cx);
            let path = "/nonexistent/config.toml".to_string();
            let state = cx.new(|cx| AppState::new(control, None, config, path, cx));
            state.update(cx, |state, _| {
                state.channels[2].streams = 2;
                state.channels[3].available = false;
                state.health.midi_in = true;
                state.health.midi_out = true;
                state.graph.sinks = vec![
                    (1, "master_sink".into()),
                    (2, "comms_sink".into()),
                    (3, HARDWARE.into()),
                ];
                state.graph.sink_names = vec!["master_sink".into(), "music_sink".into()];
                state.graph.streams = vec![
                    (7, "Firefox".into(), Some(1)),
                    (8, "Discord".into(), Some(2)),
                ];
                state.graph.routes = vec![
                    ("master_sink".into(), HARDWARE.into()),
                    ("comms_sink".into(), HARDWARE.into()),
                ];
            });
            let bounds = Bounds::new(Default::default(), size(px(width), px(height)));
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..TitleBar::window_options()
            };
            let (view_state, slot) = (state.clone(), opened.clone());
            gpui_kit::open_window(options, cx, move |window, cx| {
                let shell = cx.new(|cx| {
                    let mut shell = Shell::new(view_state, window, cx);
                    // No timer, PipeWire polling or audio capture in tests.
                    shell._refresh = Task::ready(());
                    shell
                });
                *slot.borrow_mut() = Some((window.window_handle(), shell.clone()));
                shell
            })
            .detach();
            state
        });
        cx.run_until_parked();
        let (window, shell) = opened.borrow_mut().take().expect("window opened");
        cx.update(|cx| {
            let spectrum = shell.read(cx).spectrum.clone();
            spectrum.update(cx, |spectrum, _| spectrum.show_sample());
        });
        Self {
            cx,
            window,
            shell,
            state,
        }
    }

    fn with<R>(&mut self, f: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        let result = self
            .cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let result = f(window, cx);
                window.render_frame(cx);
                result
            })
            .unwrap();
        self.cx.run_until_parked();
        result
    }

    fn click(&mut self, id: impl Into<gpui_kit::ElementId>) {
        self.with(|window, cx| window.click(id, cx));
    }

    fn capture(&mut self, name: &str) {
        // Let transitions (tab underline, switches) finish.
        for _ in 0..3 {
            self.with(|_, _| ());
            self.cx.advance_clock(Duration::from_secs(1));
        }
        let image = self.cx.capture_screenshot(self.window).expect("render");
        assert!(image.width() > 0);
        if let Ok(dir) = std::env::var("SCREENSHOT_DIR") {
            image.save(format!("{dir}/{name}.png")).expect("save");
        }
    }
}

#[test]
#[ignore = "needs a GPU"]
fn every_page_renders() {
    let mut app = Harness::new("default", 1000., 760.);
    app.capture("mixer");
    app.click("Routing");
    app.capture("routing");
    app.click("Console");
    app.capture("console");
    app.click("Settings");
    for (section, name) in Section::ALL {
        let settings = app.cx.update(|cx| app.shell.read(cx).settings.clone());
        app.cx
            .update(|cx| settings.update(cx, |settings, _| settings.section = section));
        app.capture(&format!("settings-{}", name.to_lowercase()));
    }
}

#[test]
#[ignore = "needs a GPU"]
fn every_theme_loads_and_is_distinct() {
    let mut seen = Vec::new();
    for name in theme::NAMES {
        let mut app = Harness::new(name, 1000., 760.);
        app.capture(&format!("theme-{name}"));
        let (active, background) = app
            .cx
            .update(|cx| (cx.theme().theme_name().to_string(), cx.theme().background));
        assert_eq!(active, name);
        assert!(!seen.contains(&background), "{name} repeats a background");
        seen.push(background);
    }
}

#[test]
#[ignore = "needs a GPU"]
fn faders_can_be_hidden_and_reordered() {
    let mut app = Harness::new("default", 1000., 760.);
    let order = |app: &mut Harness| -> Vec<u8> {
        app.cx.update(|cx| {
            let state = app.state.read(cx);
            state.ordered(false).iter().map(|c| c.cc).collect()
        })
    };
    assert_eq!(order(&mut app), [16, 17, 18]);
    let settings = app.cx.update(|cx| app.shell.read(cx).settings.clone());
    app.cx
        .update(|cx| settings.update(cx, |s, _| s.section = Section::Display));
    app.click("Settings");
    app.click("move-later-16");
    assert_eq!(order(&mut app), [17, 16, 18]);
    app.click("show-17");
    app.cx.update(|cx| {
        let state = app.state.read(cx);
        assert!(state.is_hidden(17) && state.dirty);
    });
    app.click("Mixer");
    app.with(|window, _| {
        assert!(window.try_find(("mute", 16usize)).is_some());
        assert!(window.try_find(("mute", 17usize)).is_none());
    });
    app.capture("mixer-hidden");
}

#[test]
#[ignore = "needs a GPU"]
fn mappings_are_validated_when_added() {
    let mut app = Harness::new("default", 1000., 1400.);
    app.click("Settings");
    app.click("app");
    app.capture("mapping-error");
    let count = |app: &mut Harness| app.cx.update(|cx| app.state.read(cx).channels.len());
    assert_eq!(count(&mut app), 5, "an empty row adds nothing");

    let settings = app.cx.update(|cx| app.shell.read(cx).settings.clone());
    for (cc, expected) in [("48", 5), ("200", 5), ("20", 6)] {
        app.with(|window, cx| {
            settings.update(cx, |settings, cx| {
                settings.fill_new_app(cc, "mpv", window, cx);
            })
        });
        app.click("app");
        assert_eq!(count(&mut app), expected, "adding CC {cc}");
    }
}

#[test]
#[ignore = "needs a GPU"]
fn small_window_renders() {
    let mut app = Harness::new("default", 480., 420.);
    app.capture("mixer-small");
}
