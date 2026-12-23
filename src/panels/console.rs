use crate::app::AppState;
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::*;
use gpui_kit::{
    div, px, uniform_list, Context, Entity, IntoElement, Render, ScrollStrategy, Subscription,
    UniformListScrollHandle, Window,
};

pub struct ConsoleView {
    state: Entity<AppState>,
    scroll: UniformListScrollHandle,
    shown: usize,
    _observe: Subscription,
}

impl ConsoleView {
    pub fn new(state: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        Self {
            _observe: cx.observe(&state, |_, _, cx| cx.notify()),
            state,
            scroll: UniformListScrollHandle::new(),
            shown: 0,
        }
    }
}

impl Render for ConsoleView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.state.read(cx).console.len();
        // Follow new messages unless the user has scrolled back.
        if count > 0 && (self.shown == 0 || self.scroll.is_scrolled_to_end() != Some(false)) {
            self.scroll
                .scroll_to_item(count - 1, ScrollStrategy::Bottom);
        }
        self.shown = count;
        let state = self.state.clone();

        div().size_full().p_4().child(
            div()
                .size_full()
                .p_3()
                .rounded_lg()
                .border_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().group_box)
                .when(count == 0, |this| {
                    this.text_color(cx.theme().muted_foreground)
                        .child("Nothing logged yet. Move a fader on the controller to see it here.")
                })
                .child(
                    uniform_list("console", count, move |range, _, cx| {
                        let theme = cx.theme();
                        let (muted, mono) =
                            (theme.muted_foreground, theme.mono_font_family.clone());
                        let state = state.read(cx);
                        let timestamps = state.config.logging.timestamps.unwrap_or(true);
                        range
                            .filter_map(|i| state.console.get(i))
                            .map(|(time, message)| {
                                div()
                                    .flex()
                                    .gap_3()
                                    .h(px(20.))
                                    .text_size(px(12.))
                                    .font_family(mono.clone())
                                    .whitespace_nowrap()
                                    .when(timestamps, |this| {
                                        this.child(
                                            div()
                                                .text_color(muted)
                                                .child(time.format("%H:%M:%S").to_string()),
                                        )
                                    })
                                    .child(message.clone())
                            })
                            .collect::<Vec<_>>()
                    })
                    .track_scroll(&self.scroll)
                    .size_full(),
                ),
        )
    }
}
