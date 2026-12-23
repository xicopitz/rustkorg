//! The window: title bar, page navigation, status bar, and the pages themselves.

use crate::app::{AppState, Notice};
use crate::panels::console::ConsoleView;
use crate::panels::control::MixerView;
use crate::panels::graph::GraphView;
use crate::panels::settings::SettingsView;
use crate::panels::visualizer::SpectrumView;
use gpui_kit::assets::{icon_assets, Assets, IconName};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Selectable, Sizable, TitleBar, WindowExt};
use gpui_kit::prelude::*;
use gpui_kit::{
    div, px, size, AnyElement, AnyWindowHandle, App, AssetSource, Bounds, Context, Div, Entity,
    Hsla, IntoElement, Render, SharedString, Subscription, Task, Window, WindowBounds,
    WindowOptions,
};
use std::borrow::Cow;
use std::time::Duration;

/// Must match the installed .desktop file: Wayland finds the window's icon through it.
const APP_ID: &str = "korg-midi-volume";
const TITLE: &str = "nanoKontrol2 Volume Controller";

icon_assets!(
    AppIcons,
    [
        AudioLines,
        SlidersVertical,
        SquareTerminal,
        Trash,
        Volume2,
        VolumeX,
        Waypoints
    ]
);

/// The component library's icons plus the ones only this app uses.
pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        match AppIcons.load(path)? {
            Some(icon) => Ok(Some(icon)),
            None => Assets.load(path),
        }
    }
    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        let mut paths = Assets.list(path)?;
        paths.extend(AppIcons.list(path)?);
        Ok(paths)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Mixer,
    Graph,
    Console,
    Settings,
}

pub struct Shell {
    state: Entity<AppState>,
    pub page: Page,
    mixer: Entity<MixerView>,
    pub spectrum: Entity<SpectrumView>,
    graph: Entity<GraphView>,
    console: Entity<ConsoleView>,
    pub settings: Entity<SettingsView>,
    /// The configured size last applied, so only a changed setting resizes the window.
    window_size: (u32, u32),
    _refresh: Task<()>,
    _subscriptions: [Subscription; 2],
}

fn configured_size(state: &AppState) -> (u32, u32) {
    let ui = &state.config.ui;
    (
        ui.window_width.unwrap_or(1000),
        ui.window_height.unwrap_or(800),
    )
}

/// Opens the main window.
pub fn open(state: &Entity<AppState>, cx: &mut App) {
    let (width, height) = configured_size(state.read(cx));
    let bounds = Bounds::centered(None, size(px(width as f32), px(height as f32)), cx);
    let options = WindowOptions {
        app_id: Some(APP_ID.to_string()),
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(480.), px(360.))),
        // The meters should stay smooth while another window has focus.
        inactive_frame_interval: None,
        ..TitleBar::window_options()
    };
    let state = state.clone();
    gpui_kit::open_window(options, cx, move |window, cx| {
        window.set_window_title(TITLE);
        window.on_window_should_close(cx, {
            let state = state.clone();
            move |window, cx| {
                close(&state, window, cx);
                false // `close` removes the window itself.
            }
        });
        set_tray_label(&state, true, cx);
        cx.new(|cx| Shell::new(state, window, cx))
    })
    .detach_and_log_err(cx);
}

fn set_tray_label(state: &Entity<AppState>, visible: bool, cx: &App) {
    if let Some(tray) = &state.read(cx).tray {
        tray.update(|tray| tray.visible = visible);
    }
}

/// Saves unsaved edits and removes the window, leaving the process running.
fn hide(state: &Entity<AppState>, window: &mut Window, cx: &mut App) {
    state.update(cx, |state, cx| {
        if state.dirty {
            state.remap(cx);
            state.save(cx);
        }
    });
    set_tray_label(state, false, cx);
    window.remove_window();
}

/// What the window's close button does: hide to the tray if configured, else quit.
fn close(state: &Entity<AppState>, window: &mut Window, cx: &mut App) {
    let keep_running = state.read(cx).close_to_tray();
    hide(state, window, cx);
    if !keep_running {
        cx.quit();
    }
}

/// Shows the window if there is none, hides it otherwise.
pub fn toggle(state: &Entity<AppState>, cx: &mut App) {
    match cx.windows().first() {
        Some(window) => with_window(*window, state, hide, cx),
        None => open(state, cx),
    }
}

/// Quits, saving unsaved edits first.
pub fn quit(state: &Entity<AppState>, cx: &mut App) {
    if let Some(window) = cx.windows().first() {
        with_window(*window, state, hide, cx);
    }
    cx.quit();
}

fn with_window(
    window: AnyWindowHandle,
    state: &Entity<AppState>,
    action: fn(&Entity<AppState>, &mut Window, &mut App),
    cx: &mut App,
) {
    if let Err(e) = window.update(cx, |_, window, cx| action(state, window, cx)) {
        log::warn!("Window is already gone: {e}");
    }
}

impl Shell {
    pub fn new(state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let spectrum = cx.new(|_| SpectrumView::new(state.clone()));
        let notices = cx.subscribe_in(&state, window, |_, _, notice, window, cx| {
            let notification = match notice {
                Notice::Success(text) => Notification::success(text.clone()),
                Notice::Info(text) => Notification::info(text.clone()),
                Notice::Error(text) => Notification::error(text.clone()),
            };
            window.push_notification(notification, cx);
        });

        Self {
            page: Page::Mixer,
            mixer: cx.new(|cx| MixerView::new(state.clone(), spectrum.clone(), window, cx)),
            spectrum,
            graph: cx.new(|cx| GraphView::new(state.clone(), cx)),
            console: cx.new(|cx| ConsoleView::new(state.clone(), cx)),
            settings: cx.new(|cx| SettingsView::new(state.clone(), cx)),
            window_size: configured_size(state.read(cx)),
            // Dropped with the window, so nothing refreshes while hidden in the tray.
            _refresh: cx.spawn_in(window, async move |this, cx| loop {
                let Ok(interval) = this.update_in(cx, |this, window, cx| this.tick(window, cx))
                else {
                    break;
                };
                cx.background_executor().timer(interval).await;
            }),
            _subscriptions: [notices, cx.observe(&state, |_, _, cx| cx.notify())],
            state,
        }
    }

    /// Refreshes state and returns how long to wait before the next refresh.
    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Duration {
        self.state.update(cx, |state, cx| state.tick(cx));

        let state = self.state.read(cx);
        let size_wanted = configured_size(state);
        let ui = &state.config.ui;
        let spectrum_on = ui.show_spectrum.unwrap_or(true);
        // Leave a page that was just turned off.
        if (self.page == Page::Graph && !ui.show_graph.unwrap_or(true))
            || (self.page == Page::Console && !ui.show_console.unwrap_or(false))
        {
            self.page = Page::Mixer;
            cx.notify();
        }
        if size_wanted != self.window_size {
            self.window_size = size_wanted;
            window.resize(size(px(size_wanted.0 as f32), px(size_wanted.1 as f32)));
        }

        let animated = match self.page {
            Page::Mixer => {
                self.spectrum.update(cx, |spectrum, cx| spectrum.tick(cx));
                spectrum_on
            }
            Page::Graph => {
                self.graph.update(cx, |_, cx| cx.notify());
                true
            }
            _ => false,
        };
        Duration::from_millis(if animated { 16 } else { 50 })
    }

    fn navigation(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = &self.state.read(cx).config.ui;
        let mut pages = vec![(Page::Mixer, IconName::SlidersVertical, "Mixer")];
        if ui.show_graph.unwrap_or(true) {
            pages.push((Page::Graph, IconName::Waypoints, "Routing"));
        }
        if ui.show_console.unwrap_or(false) {
            pages.push((Page::Console, IconName::SquareTerminal, "Console"));
        }
        let mut button = |(page, icon, label): (Page, IconName, &'static str)| {
            Button::new(label)
                .ghost()
                .icon(icon)
                .selected(self.page == page)
                .tooltip(label)
                .accessibility_label(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.page = page;
                    cx.notify();
                }))
        };
        let pages: Vec<_> = pages.into_iter().map(&mut button).collect();
        let settings = button((Page::Settings, IconName::Settings, "Settings"));
        let theme = cx.theme();
        div()
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .gap_2()
            .w(px(52.))
            .py_3()
            .border_r_1()
            .border_color(theme.sidebar_border)
            .bg(theme.sidebar)
            .children(pages)
            .child(div().flex_1())
            .child(settings)
    }

    fn status_bar(&self, cx: &App) -> AnyElement {
        let theme = cx.theme();
        let health = &self.state.read(cx).health;
        let failures = health.audio_failures;
        let status = |color: Hsla, text: String| -> Div {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().size(px(7.)).rounded_full().bg(color))
                .child(text)
        };
        let (midi_color, midi_text) = match (health.midi_in, health.midi_out) {
            (true, true) => (theme.green, "Controller connected"),
            (true, false) => (theme.yellow, "Controller connected, no LED feedback"),
            (false, _) => (theme.red, "Controller disconnected, reconnecting…"),
        };
        let audio = if failures == 0 {
            status(theme.green, "Audio OK".to_string())
        } else {
            let text = format!("{failures} failed volume change(s)");
            status(theme.red, text)
        };
        let error = health.last_error.clone();
        let reconnects = health.midi_reconnects.saturating_sub(1);

        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_5()
            .h(px(28.))
            .px_4()
            .border_t_1()
            .border_color(theme.status_bar_border)
            .bg(theme.status_bar)
            .text_size(px(12.))
            .text_color(theme.muted_foreground)
            .child(status(midi_color, midi_text.to_string()))
            .child(audio.id("audio-status").when_some(error, |this, error| {
                this.tooltip(move |window, cx| {
                    Tooltip::new(format!("Last error: {error}")).build(window, cx)
                })
            }))
            .when(reconnects > 0, |this| {
                this.child(format!("{reconnects} reconnect(s)"))
            })
            .into_any_element()
    }

    /// The library's window buttons always minimise; with close-to-tray on, minimising has
    /// to hide the window instead, so the app draws its own.
    fn window_buttons(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let button = |id: &'static str, icon: IconName| {
            Button::new(id)
                .ghost()
                .small()
                .icon(icon)
                .accessibility_label(id)
        };
        let hide_on_click = |button: Button, cx: &mut Context<Self>| {
            button.on_click(cx.listener(|this, _, window, cx| hide(&this.state, window, cx)))
        };
        div()
            .flex()
            .gap_1()
            .pr_1()
            .child(hide_on_click(
                button("Minimise to tray", IconName::WindowMinimize),
                cx,
            ))
            .child(
                button("Maximise", IconName::WindowMaximize)
                    .on_click(|_, window, _| window.zoom_window()),
            )
            .child(hide_on_click(
                button("Close to tray", IconName::WindowClose),
                cx,
            ))
    }
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.clone();
        let to_tray = state.read(cx).close_to_tray();
        let show_status = state.read(cx).config.ui.show_device_health.unwrap_or(true);
        let page: AnyElement = match self.page {
            Page::Mixer => self.mixer.clone().into_any_element(),
            Page::Graph => self.graph.clone().into_any_element(),
            Page::Console => self.console.clone().into_any_element(),
            Page::Settings => self.settings.clone().into_any_element(),
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                TitleBar::new()
                    .window_controls(!to_tray)
                    .on_close_window(move |_, window, cx| close(&state, window, cx))
                    .child(div().text_size(px(13.)).child(TITLE))
                    .when(to_tray, |this| this.child(self.window_buttons(cx))),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.navigation(cx))
                    .child(div().flex_1().min_w_0().h_full().child(page)),
            )
            .when(show_status, |this| this.child(self.status_bar(cx)))
    }
}

#[cfg(test)]
mod tests;
