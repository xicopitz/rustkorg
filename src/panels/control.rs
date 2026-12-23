use super::visualizer::SpectrumView;
use super::Picker;
use crate::app::{AppState, Channel};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::select::Select;
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Selectable, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::{
    div, px, relative, AnyElement, Context, Entity, FontWeight, IntoElement, Render, SharedString,
    Subscription, Window,
};
use std::collections::HashMap;

pub struct MixerView {
    state: Entity<AppState>,
    spectrum: Entity<SpectrumView>,
    sliders: HashMap<u8, (Entity<SliderState>, Subscription)>,
    /// The fader being dragged; it leads, so stale values must not pull it back.
    dragging: Option<u8>,
    presets: Picker,
    _observe: Subscription,
}

impl MixerView {
    pub fn new(
        state: Entity<AppState>,
        spectrum: Entity<SpectrumView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            _observe: cx.observe(&state, |_, _, cx| cx.notify()),
            presets: Picker::new(window, cx, |this: &mut Self, name, _, cx| {
                this.state
                    .update(cx, |state, cx| state.apply_preset(&name, cx));
            }),
            state,
            spectrum,
            sliders: HashMap::new(),
            dragging: None,
        }
    }

    fn slider(
        &mut self,
        channel: &Channel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<SliderState> {
        let cc = channel.cc;
        let value = channel.value as f32;
        let (slider, _) = self.sliders.entry(cc).or_insert_with(|| {
            let slider = cx.new(|_| {
                SliderState::new()
                    .min(0.)
                    .max(127.)
                    .step(1.)
                    .default_value(value)
            });
            let subscription =
                cx.subscribe(&slider, move |this: &mut Self, _, event, cx| match event {
                    SliderEvent::Change(value) => {
                        this.dragging = Some(cc);
                        let value = value.end().round() as u8;
                        this.state.update(cx, |state, cx| {
                            state.set_level(cc, value);
                            cx.notify();
                        });
                    }
                    SliderEvent::Release(_) => this.dragging = None,
                });
            (slider, subscription)
        });
        let slider = slider.clone();
        if self.dragging != Some(cc) && slider.read(cx).value().end() != value {
            slider.update(cx, |slider, cx| slider.set_value(value, window, cx));
        }
        slider
    }

    fn strip(
        &mut self,
        channel: Channel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let slider = self.slider(&channel, window, cx);
        let theme = cx.theme();
        let live = channel.available && !channel.muted;
        let accent = match (live, channel.is_sink) {
            (false, _) => theme.muted_foreground,
            (true, true) => theme.blue,
            (true, false) => theme.yellow,
        };
        let cc = channel.cc;
        let name: SharedString = channel.name.clone().into();
        let status = if !channel.available {
            format!("CC{cc} · offline")
        } else if channel.streams > 1 {
            format!("CC{cc} · {}×", channel.streams)
        } else {
            format!("CC{cc}")
        };

        div()
            .id(("strip", cc as usize))
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .gap_2()
            .w(px(104.))
            .h_full()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.group_box)
            .child(
                div()
                    .id(("name", cc as usize))
                    .w_full()
                    .text_center()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .when(!live, |this| this.text_color(theme.muted_foreground))
                    .tooltip({
                        let name = name.clone();
                        move |window, cx| Tooltip::new(name.clone()).build(window, cx)
                    })
                    .child(name.clone()),
            )
            .child(div().text_size(px(20.)).text_color(accent).child(format!(
                "{}%",
                (channel.value as f32 / 127. * 100.).round() as u8
            )))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h(px(120.))
                    .my_2()
                    .w(px(32.))
                    .flex()
                    .justify_center()
                    .child(
                        Slider::new(&slider)
                            .vertical()
                            .h_full()
                            .bg(accent)
                            .disabled(channel.muted)
                            .accessibility_label(name.clone()),
                    )
                    .children(channel.peak.marker(channel.value).map(|(at, opacity)| {
                        div()
                            .absolute()
                            .bottom(relative(at))
                            .left_0()
                            .right_0()
                            .h(px(2.))
                            .bg(theme.foreground.opacity(opacity * 0.8))
                    })),
            )
            .child(
                Button::new(("mute", cc as usize))
                    .small()
                    .w_full()
                    .icon(if channel.muted {
                        IconName::VolumeX
                    } else {
                        IconName::Volume2
                    })
                    .label(if channel.muted { "Muted" } else { "Mute" })
                    .map(|this| {
                        if channel.muted {
                            this.danger()
                        } else {
                            this.outline()
                        }
                    })
                    .selected(channel.muted)
                    .accessibility_label(format!("Mute {name}"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state.read(cx).control.send_toggle_mute(cc);
                    })),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(theme.muted_foreground)
                    .child(status),
            )
            .into_any_element()
    }

    fn group(
        &mut self,
        title: &'static str,
        is_sink: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let state = self.state.read(cx);
        let channels: Vec<Channel> = state
            .ordered(is_sink)
            .into_iter()
            .filter(|c| !state.is_hidden(c.cc))
            .cloned()
            .collect();
        if channels.is_empty() {
            return None;
        }
        let strips: Vec<_> = channels
            .into_iter()
            .map(|channel| self.strip(channel, window, cx))
            .collect();
        Some(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .gap_2()
                .h_full()
                .child(
                    div()
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(cx.theme().muted_foreground)
                        .child(title),
                )
                .child(div().flex().flex_1().min_h_0().gap_3().children(strips))
                .into_any_element(),
        )
    }
}

impl Render for MixerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let config = &self.state.read(cx).config;
        let spectrum_on = config.ui.show_spectrum.unwrap_or(true);
        let active = config.active_preset.clone();
        let names: Vec<SharedString> = config
            .presets
            .iter()
            .map(|preset| preset.name.clone().into())
            .collect();
        let has_presets = !names.is_empty();
        self.presets.sync(names, active.as_deref(), window, cx);

        let groups: Vec<_> = [("SINKS", true), ("APPS", false)]
            .into_iter()
            .filter_map(|(title, is_sink)| self.group(title, is_sink, window, cx))
            .collect();
        let empty = groups.is_empty();

        div()
            .id("mixer")
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_4()
            .p_4()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Mixer"),
                    )
                    .child(
                        Button::new("toggle-spectrum")
                            .ghost()
                            .icon(IconName::AudioLines)
                            .selected(spectrum_on)
                            .tooltip("Show or hide the spectrum")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.state.update(cx, |state, cx| {
                                    state.edit(cx, |c| c.ui.show_spectrum = Some(!spectrum_on))
                                });
                            })),
                    )
                    .when(has_presets, |this| {
                        this.child(
                            div().w(px(200.)).child(
                                Select::new(&self.presets.state)
                                    .placeholder("Preset")
                                    .accessibility_label("Preset"),
                            ),
                        )
                    }),
            )
            .when(spectrum_on, |this| this.child(self.spectrum.clone()))
            .when(empty, |this| {
                this.child(
                    div()
                        .text_color(cx.theme().muted_foreground)
                        .child("No faders to show. Map one under Settings › Mappings, or unhide one under Display."),
                )
            })
            .child(
                div()
                    .id("strips")
                    .flex_1()
                    .min_h(px(320.))
                    .overflow_x_scroll()
                    .flex()
                    .gap_6()
                    .children(groups),
            )
    }
}
