use super::{theme, visualizer, Picker};
use crate::app::{spectrum_sink, AppState};
use crate::config::{parse_cc_key, Config};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState, NumberInput};
use gpui_kit::component::select::Select;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, WindowExt};
use gpui_kit::prelude::*;
use gpui_kit::{
    div, img, px, AnyElement, App, Context, Div, Entity, FontWeight, Image, ImageFormat,
    IntoElement, Render, SharedString, Subscription, Window,
};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq)]
pub enum Section {
    Mappings,
    Presets,
    Display,
    Audio,
    System,
}

impl Section {
    pub const ALL: [(Self, &'static str); 5] = [
        (Self::Mappings, "Mappings"),
        (Self::Presets, "Presets"),
        (Self::Display, "Display"),
        (Self::Audio, "Audio"),
        (Self::System, "System"),
    ];
}

/// Which of the config's two CC → name tables a mapping card edits.
#[derive(Clone, Copy, PartialEq)]
enum Target {
    Sink,
    App,
}

impl Target {
    fn table(self, config: &mut Config) -> &mut HashMap<String, String> {
        match self {
            Self::Sink => &mut config.midi_controls.sinks,
            Self::App => &mut config.midi_controls.applications,
        }
    }
    fn key(self) -> &'static str {
        match self {
            Self::Sink => "sink",
            Self::App => "app",
        }
    }
}

pub struct SettingsView {
    state: Entity<AppState>,
    pub section: Section,
    /// Text fields by key, created when first shown.
    inputs: HashMap<String, (Entity<InputState>, Subscription)>,
    pickers: HashMap<&'static str, Picker>,
    /// Problems with an "add" row, by the row's key.
    errors: HashMap<&'static str, String>,
    _observe: Subscription,
}

fn parse_cc(text: &str) -> Result<u8, String> {
    text.trim()
        .parse()
        .ok()
        .filter(|cc| *cc <= 127)
        .ok_or_else(|| "CC must be a number from 0 to 127".to_string())
}

fn card(title: &str, hint: &str, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap_3()
        .p_4()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .bg(theme.group_box)
        .child(
            div()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title.to_string()),
                )
                .when(!hint.is_empty(), |this| {
                    this.child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme.muted_foreground)
                            .child(hint.to_string()),
                    )
                }),
        )
}

/// A labelled setting with its control on the right.
fn row(label: &str, hint: &str, control: impl IntoElement, cx: &App) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .min_h(px(32.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(label.to_string())
                .when(!hint.is_empty(), |this| {
                    this.child(
                        div()
                            .text_size(px(12.))
                            .text_color(cx.theme().muted_foreground)
                            .child(hint.to_string()),
                    )
                }),
        )
        .child(control)
}

fn cc_label(cc: u8, cx: &App) -> Div {
    div()
        .w(px(56.))
        .flex_none()
        .text_color(cx.theme().muted_foreground)
        .child(format!("CC {cc}"))
}

fn icon_button(id: impl Into<SharedString>, icon: IconName, label: String) -> Button {
    Button::new(id.into())
        .ghost()
        .small()
        .icon(icon)
        .tooltip(label.clone())
        .accessibility_label(label)
}

impl SettingsView {
    pub fn new(state: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        Self {
            _observe: cx.observe(&state, |_, _, cx| cx.notify()),
            state,
            section: Section::Mappings,
            inputs: HashMap::new(),
            pickers: HashMap::new(),
            errors: HashMap::new(),
        }
    }

    fn edit(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Config)) {
        self.state.update(cx, |state, cx| state.edit(cx, change));
    }

    // ---- controls ----

    fn input(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        build: impl FnOnce(InputState) -> InputState,
        on_event: impl Fn(&mut Self, &InputEvent, &str, &mut Context<Self>) + 'static,
    ) -> Entity<InputState> {
        if let Some((input, _)) = self.inputs.get(key) {
            return input.clone();
        }
        let input = cx.new(|cx| build(InputState::new(window, cx)));
        let subscription = cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
            let value = input.read(cx).value();
            on_event(this, event, &value, cx);
        });
        self.inputs
            .insert(key.to_string(), (input.clone(), subscription));
        input
    }

    /// A field in an "add" row, read when the row's button is pressed.
    fn blank(
        &mut self,
        key: &'static str,
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Input {
        let state = self.input(
            key,
            window,
            cx,
            |i| i.placeholder(placeholder),
            |_, _, _, _| {},
        );
        Input::new(&state).small()
    }

    fn text(&self, key: &str, cx: &App) -> String {
        self.inputs
            .get(key)
            .map(|(input, _)| input.read(cx).value().trim().to_string())
            .unwrap_or_default()
    }

    fn set_text(&mut self, key: &str, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((input, _)) = self.inputs.get(key) {
            let text = text.to_string();
            input.update(cx, |input, cx| input.set_value(text, window, cx));
        }
    }

    #[cfg(test)]
    pub fn fill_new_app(
        &mut self,
        cc: &str,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_text("new-app-cc", cc, window, cx);
        self.set_text("new-app-name", name, window, cx);
    }

    /// Records the outcome of an "add" row, clearing its fields on success.
    fn finish_add(
        &mut self,
        row: &'static str,
        fields: &[&str],
        result: Result<(), String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(()) => {
                self.errors.remove(row);
                for field in fields {
                    self.set_text(field, "", window, cx);
                }
            }
            Err(message) => {
                self.errors.insert(row, message);
            }
        }
        cx.notify();
    }

    fn error(&self, row: &str, cx: &App) -> Option<Div> {
        self.errors.get(row).map(|message| {
            div()
                .text_size(px(12.))
                .text_color(cx.theme().red)
                .child(message.clone())
        })
    }

    fn switch(
        &self,
        label: &'static str,
        hint: &'static str,
        on: bool,
        cx: &mut Context<Self>,
        set: impl Fn(&mut Config, bool) + 'static,
    ) -> Div {
        let control = Switch::new(label)
            .checked(on)
            .accessibility_label(label)
            .on_change(cx.listener(move |this, on: &bool, _, cx| {
                let on = *on;
                this.edit(cx, |config| set(config, on));
            }));
        row(label, hint, control, cx)
    }

    #[allow(clippy::too_many_arguments)]
    fn number(
        &mut self,
        label: &'static str,
        hint: &'static str,
        value: f64,
        (min, max): (f64, f64),
        window: &mut Window,
        cx: &mut Context<Self>,
        set: impl Fn(&mut Config, f64) + 'static,
    ) -> Div {
        let input = self.input(
            label,
            window,
            cx,
            |input| {
                input
                    .default_value(value.to_string())
                    .min(min)
                    .max(max)
                    .step(1.0)
            },
            move |this, event, text, cx| {
                // Skip half-typed and out-of-range values rather than clamping: "12" on
                // the way to "1200" must not shrink the window.
                if let (InputEvent::Change, Ok(value)) = (event, text.parse::<f64>()) {
                    if (min..=max).contains(&value) {
                        this.edit(cx, |config| set(config, value));
                    }
                }
            },
        );
        let control = div()
            .w(px(140.))
            .child(NumberInput::new(&input).small().accessibility_label(label));
        row(label, hint, control, cx)
    }

    #[allow(clippy::too_many_arguments)]
    fn select(
        &mut self,
        label: &'static str,
        hint: &'static str,
        mut options: Vec<String>,
        selected: String,
        window: &mut Window,
        cx: &mut Context<Self>,
        set: impl Fn(&mut Self, String, &mut Context<Self>) + 'static,
    ) -> Div {
        // Keep showing a configured value that isn't available right now.
        if !selected.is_empty() && !options.contains(&selected) {
            options.insert(0, selected.clone());
        }
        let picker = self.pickers.entry(label).or_insert_with(|| {
            Picker::new(window, cx, move |this: &mut Self, value, _, cx| {
                set(this, value.to_string(), cx)
            })
        });
        let options = options.into_iter().map(Into::into).collect();
        picker.sync(options, Some(&selected), window, cx);
        let control = div().w(px(280.)).child(
            Select::new(&picker.state)
                .small()
                .accessibility_label(label),
        );
        row(label, hint, control, cx)
    }

    // ---- sections ----

    fn mapping_card(
        &mut self,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (title, hint, cc_field, name_field, name_hint) = match target {
            Target::Sink => (
                "Audio sinks",
                "Faders that set a sink's volume",
                "new-sink-cc",
                "new-sink-name",
                "Sink name",
            ),
            Target::App => (
                "Applications",
                "Faders that set one app's volume",
                "new-app-cc",
                "new-app-name",
                "App name",
            ),
        };
        let config = &self.state.read(cx).config;
        let entries = match target {
            Target::Sink => config.get_sink_labels(),
            Target::App => config.get_app_labels(),
        };
        let suggestions: Vec<String> = match target {
            Target::Sink => self
                .state
                .read(cx)
                .graph
                .sink_names
                .iter()
                .filter(|name| !entries.iter().any(|(_, mapped)| mapped == *name))
                .cloned()
                .collect(),
            Target::App => Vec::new(),
        };

        let mut card = card(title, hint, cx);
        for (cc, name) in entries {
            let key = format!("{}:{cc}", target.key());
            let input = self.input(
                &key,
                window,
                cx,
                |input| input.default_value(name.clone()),
                move |this, event, text, cx| match event {
                    InputEvent::Change => {
                        let text = text.to_string();
                        this.edit(cx, |config| {
                            target.table(config).insert(format!("cc_{cc}"), text);
                        });
                    }
                    // Route audio only once the name is complete.
                    InputEvent::Blur | InputEvent::PressEnter { .. } => {
                        this.state.update(cx, |state, cx| state.remap(cx));
                    }
                    InputEvent::Focus => {}
                },
            );
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(cc_label(cc, cx))
                    .child(div().flex_1().child(Input::new(&input).small()))
                    .child(
                        icon_button(
                            format!("remove-{key}"),
                            IconName::Trash,
                            format!("Remove CC {cc}"),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.inputs.remove(&key);
                            this.edit(cx, |config| {
                                target.table(config).remove(&format!("cc_{cc}"));
                            });
                            this.state.update(cx, |state, cx| state.remap(cx));
                        })),
                    ),
            );
        }

        card.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .w(px(56.))
                        .child(self.blank(cc_field, "CC", window, cx)),
                )
                .child(
                    div()
                        .flex_1()
                        .child(self.blank(name_field, name_hint, window, cx)),
                )
                .child(
                    Button::new(target.key())
                        .small()
                        .icon(IconName::Plus)
                        .label("Add")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let result = this.add_mapping(target, cc_field, name_field, cx);
                            let fields = [cc_field, name_field];
                            this.finish_add(target.key(), &fields, result, window, cx);
                        })),
                ),
        )
        .children(self.error(target.key(), cx))
        .when(!suggestions.is_empty(), |this| {
            this.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .text_size(px(12.))
                    .text_color(cx.theme().muted_foreground)
                    .child("Available:")
                    .children(suggestions.into_iter().map(|name| {
                        Button::new(SharedString::from(format!("use-{name}")))
                            .ghost()
                            .xsmall()
                            .label(name.clone())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.set_text(name_field, &name, window, cx)
                            }))
                    })),
            )
        })
        .when(target == Target::App, |this| {
            this.child(row(
                "Map playing apps",
                "Gives every app now playing audio a free CC",
                Button::new("auto-assign")
                    .small()
                    .outline()
                    .label("Auto-assign")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.state.update(cx, |state, cx| state.auto_assign(cx))
                    })),
                cx,
            ))
        })
        .into_any_element()
    }

    fn free_cc(&self, field: &str, cx: &App) -> Result<u8, String> {
        let cc = parse_cc(&self.text(field, cx))?;
        if self.state.read(cx).config.used_ccs().contains(&cc) {
            return Err(format!("CC {cc} is already assigned"));
        }
        Ok(cc)
    }

    fn add_mapping(
        &mut self,
        target: Target,
        cc_field: &str,
        name_field: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let cc = self.free_cc(cc_field, cx)?;
        let name = self.text(name_field, cx);
        if name.is_empty() {
            return Err("Enter a name".to_string());
        }
        self.edit(cx, |config| {
            target.table(config).insert(format!("cc_{cc}"), name);
        });
        self.state.update(cx, |state, cx| state.remap(cx));
        Ok(())
    }

    fn add_mute(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        let button = self.free_cc("new-mute-button", cx)?;
        let fader = parse_cc(&self.text("new-mute-fader", cx))?;
        let config = &self.state.read(cx).config;
        if !config.get_cc_mapping().contains_key(&fader) {
            return Err(format!("CC {fader} isn't mapped to a sink or app"));
        }
        self.edit(cx, |config| {
            let buttons = &mut config.midi_controls.mute_buttons;
            buttons.insert(format!("cc_{button}"), fader);
        });
        self.state.update(cx, |state, cx| state.remap(cx));
        Ok(())
    }

    fn mappings(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let config = &self.state.read(cx).config;
        let names = config.get_cc_mapping();
        let mut mutes: Vec<(u8, u8)> = config
            .midi_controls
            .mute_buttons
            .iter()
            .filter_map(|(key, fader)| Some((parse_cc_key(key)?, *fader)))
            .collect();
        mutes.sort();

        let mut mute_card = card("Mute buttons", "Controller buttons that mute a fader", cx);
        for (button, fader) in mutes {
            let name = names.get(&fader).cloned();
            mute_card = mute_card.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(cc_label(button, cx))
                    .child(div().flex_1().child(match name {
                        Some(name) => format!("mutes {name} (CC {fader})"),
                        None => format!("mutes CC {fader}, which isn't mapped"),
                    }))
                    .child(
                        icon_button(
                            format!("remove-mute-{button}"),
                            IconName::Trash,
                            format!("Remove mute button CC {button}"),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.edit(cx, |config| {
                                let buttons = &mut config.midi_controls.mute_buttons;
                                buttons.remove(&format!("cc_{button}"));
                            });
                            this.state.update(cx, |state, cx| state.remap(cx));
                        })),
                    ),
            );
        }
        let mute_card = mute_card
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().w(px(110.)).child(self.blank(
                        "new-mute-button",
                        "Button CC",
                        window,
                        cx,
                    )))
                    .child(div().w(px(110.)).child(self.blank(
                        "new-mute-fader",
                        "Fader CC",
                        window,
                        cx,
                    )))
                    .child(
                        Button::new("add-mute")
                            .small()
                            .icon(IconName::Plus)
                            .label("Add")
                            .on_click(cx.listener(|this, _, window, cx| {
                                let result = this.add_mute(cx);
                                let fields = ["new-mute-button", "new-mute-fader"];
                                this.finish_add("mute", &fields, result, window, cx);
                            })),
                    ),
            )
            .children(self.error("mute", cx));

        let layout = card("Controller layout", "", cx).child(row(
            "Which control sends which CC",
            "",
            Button::new("show-layout")
                .small()
                .outline()
                .label("Show layout")
                .on_click(|_, window, cx| show_controller_layout(window, cx)),
            cx,
        ));

        vec![
            self.mapping_card(Target::Sink, window, cx),
            self.mapping_card(Target::App, window, cx),
            mute_card.into_any_element(),
            layout.into_any_element(),
        ]
    }

    fn presets(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let config = &self.state.read(cx).config;
        let active = config.active_preset.clone();
        let names: Vec<String> = config.presets.iter().map(|p| p.name.clone()).collect();

        let mut card = card(
            "Volume presets",
            "Saved fader levels. Mutes are not part of a preset.",
            cx,
        );
        for (i, name) in names.into_iter().enumerate() {
            let is_active = active.as_deref() == Some(name.as_str());
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                    .when(is_active, |this| {
                        this.child(
                            div()
                                .text_size(px(12.))
                                .text_color(cx.theme().green)
                                .child("Active"),
                        )
                    })
                    .child(
                        Button::new(("apply-preset", i))
                            .small()
                            .outline()
                            .label("Apply")
                            .on_click(cx.listener({
                                let name = name.clone();
                                move |this, _, _, cx| {
                                    this.state
                                        .update(cx, |state, cx| state.apply_preset(&name, cx))
                                }
                            })),
                    )
                    .child(
                        icon_button(
                            format!("remove-preset-{i}"),
                            IconName::Trash,
                            format!("Delete preset {name}"),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.edit(cx, |config| config.presets.retain(|p| p.name != name))
                        })),
                    ),
            );
        }
        let card = card
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().child(self.blank(
                        "new-preset",
                        "Name for the current levels",
                        window,
                        cx,
                    )))
                    .child(
                        Button::new("add-preset")
                            .small()
                            .icon(IconName::Plus)
                            .label("Add preset")
                            .on_click(cx.listener(|this, _, window, cx| {
                                let name = this.text("new-preset", cx);
                                let result = this
                                    .state
                                    .update(cx, |state, cx| state.save_preset(&name, cx));
                                this.finish_add("preset", &["new-preset"], result, window, cx);
                            })),
                    ),
            )
            .children(self.error("preset", cx));
        vec![card.into_any_element()]
    }

    fn fader_rows(&self, is_sink: bool, cx: &mut Context<Self>) -> Vec<Div> {
        let state = self.state.read(cx);
        let faders: Vec<(u8, String, bool)> = state
            .ordered(is_sink)
            .into_iter()
            .map(|c| (c.cc, c.name.clone(), state.is_hidden(c.cc)))
            .collect();
        let last = faders.len().saturating_sub(1);
        faders
            .into_iter()
            .enumerate()
            .map(|(i, (cc, name, hidden))| {
                let mover = |later: bool, enabled: bool, cx: &mut Context<Self>| {
                    let (icon, word) = if later {
                        (IconName::ChevronDown, "later")
                    } else {
                        (IconName::ChevronUp, "earlier")
                    };
                    icon_button(
                        format!("move-{word}-{cc}"),
                        icon,
                        format!("Move {name} {word}"),
                    )
                    .disabled(!enabled)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state
                            .update(cx, |state, cx| state.move_channel(is_sink, cc, later, cx))
                    }))
                };
                let (up, down) = (mover(false, i > 0, cx), mover(true, i < last, cx));
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(cc_label(cc, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .when(hidden, |this| this.text_color(cx.theme().muted_foreground))
                            .child(name.clone()),
                    )
                    .child(up)
                    .child(down)
                    .child(
                        Switch::new(SharedString::from(format!("show-{cc}")))
                            .checked(!hidden)
                            .accessibility_label(format!("Show {name}"))
                            .on_change(cx.listener(move |this, show: &bool, _, cx| {
                                let show = *show;
                                this.edit(cx, |config| {
                                    config.ui.hidden_faders.retain(|hidden| *hidden != cc);
                                    if !show {
                                        config.ui.hidden_faders.push(cc);
                                    }
                                })
                            })),
                    )
            })
            .collect()
    }

    fn display(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let ui = self.state.read(cx).config.ui.clone();
        let strings = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let sinks = self
            .state
            .read(cx)
            .config
            .get_sink_labels()
            .into_iter()
            .map(|(_, name)| name)
            .collect();
        let monitored = spectrum_sink(&self.state.read(cx).config);
        let theme_name = ui.theme.clone().unwrap_or_default().to_lowercase();
        let theme_name = if theme::NAMES.contains(&theme_name.as_str()) {
            theme_name
        } else {
            theme::NAMES[0].to_string()
        };

        let appearance = card("Appearance", "", cx)
            .child(self.select(
                "Theme",
                "",
                strings(&theme::NAMES),
                theme_name,
                window,
                cx,
                |this, name, cx| this.edit(cx, |c| c.ui.theme = Some(name)),
            ))
            .child(self.number(
                "Window width",
                "",
                ui.window_width.unwrap_or(1000) as f64,
                (400., 3000.),
                window,
                cx,
                |c, v| c.ui.window_width = Some(v as u32),
            ))
            .child(self.number(
                "Window height",
                "",
                ui.window_height.unwrap_or(800) as f64,
                (300., 2000.),
                window,
                cx,
                |c, v| c.ui.window_height = Some(v as u32),
            ))
            .child(self.switch(
                "Routing page",
                "",
                ui.show_graph.unwrap_or(true),
                cx,
                |c, on| c.ui.show_graph = Some(on),
            ))
            .child(self.switch(
                "Status bar",
                "Controller and audio health at the bottom of the window",
                ui.show_device_health.unwrap_or(true),
                cx,
                |c, on| c.ui.show_device_health = Some(on),
            ));

        let faders = card("Faders", "Order and visibility in the Mixer", cx)
            .children(self.fader_rows(true, cx))
            .children(self.fader_rows(false, cx));

        let shown = ui.show_spectrum.unwrap_or(true);
        let mut spectrum =
            card("Spectrum", "", cx).child(self.switch("Show spectrum", "", shown, cx, |c, on| {
                c.ui.show_spectrum = Some(on)
            }));
        if shown {
            spectrum = spectrum
                .child(self.select(
                    "Monitored sink",
                    "",
                    sinks,
                    monitored,
                    window,
                    cx,
                    |this, name, cx| this.edit(cx, |c| c.ui.spectrum_sink_name = Some(name)),
                ))
                .child(
                    self.select(
                        "Colours",
                        "",
                        strings(&visualizer::PALETTES),
                        ui.spectrum_color_palette
                            .clone()
                            .unwrap_or_else(|| "neon".to_string()),
                        window,
                        cx,
                        |this, name, cx| {
                            this.edit(cx, |c| c.ui.spectrum_color_palette = Some(name))
                        },
                    ),
                )
                .child(self.switch(
                    "Stereo",
                    "Split each band into left and right",
                    ui.spectrum_stereo_mode.unwrap_or(false),
                    cx,
                    |c, on| c.ui.spectrum_stereo_mode = Some(on),
                ))
                .child(self.switch(
                    "Waterfall",
                    "Recent history under the bars",
                    ui.spectrum_show_waterfall.unwrap_or(false),
                    cx,
                    |c, on| c.ui.spectrum_show_waterfall = Some(on),
                ))
                .child(self.switch(
                    "Note labels",
                    "",
                    ui.spectrum_show_labels.unwrap_or(true),
                    cx,
                    |c, on| c.ui.spectrum_show_labels = Some(on),
                ))
                .child(self.number(
                    "Attack",
                    "How fast bars rise (4–64)",
                    ui.spectrum_attack.unwrap_or(visualizer::DEFAULT_ATTACK) as f64,
                    (4., 64.),
                    window,
                    cx,
                    |c, v| c.ui.spectrum_attack = Some(v as f32),
                ))
                .child(self.number(
                    "Release",
                    "How fast bars fall (1–36)",
                    ui.spectrum_release.unwrap_or(visualizer::DEFAULT_RELEASE) as f64,
                    (1., 36.),
                    window,
                    cx,
                    |c, v| c.ui.spectrum_release = Some(v as f32),
                ));
        }

        vec![
            appearance.into_any_element(),
            faders.into_any_element(),
            spectrum.into_any_element(),
        ]
    }

    fn audio(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let audio = self.state.read(cx).config.audio.clone();
        let curves = ["linear", "logarithmic", "soft-takeover", "inertia"];
        let card = card("Audio", "", cx)
            .child(self.select(
                "Volume response",
                "How fader travel maps to volume",
                curves.map(String::from).to_vec(),
                audio.volume_curve.unwrap_or_else(|| "linear".to_string()),
                window,
                cx,
                |this, name, cx| this.edit(cx, |c| c.audio.volume_curve = Some(name)),
            ))
            .child(self.number(
                "Debounce (ms)",
                "Ignores tiny fader changes closer together than this",
                audio.debounce_ms.unwrap_or(0) as f64,
                (0., 1000.),
                window,
                cx,
                |c, v| c.audio.debounce_ms = Some(v as u32),
            ))
            .child(self.number(
                "App search interval (s)",
                "",
                audio.applications_sink_search.unwrap_or(10) as f64,
                (1., 120.),
                window,
                cx,
                |c, v| c.audio.applications_sink_search = Some(v as u64),
            ));
        vec![card.into_any_element()]
    }

    fn system(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let config = self.state.read(cx).config.clone();
        let path = self.state.read(cx).config_path().to_string();

        let tray_on = config.ui.enable_tray.unwrap_or(false);
        let mut tray = card("System tray", "", cx).child(self.switch(
            "Tray icon",
            "Takes effect after a restart",
            tray_on,
            cx,
            |c, on| c.ui.enable_tray = Some(on),
        ));
        if tray_on {
            tray = tray
                .child(self.switch(
                    "Close to tray",
                    "Closing or minimising the window keeps the controller working",
                    config.ui.close_to_tray.unwrap_or(false),
                    cx,
                    |c, on| c.ui.close_to_tray = Some(on),
                ))
                .child(self.switch(
                    "Start in tray",
                    "",
                    config.ui.start_minimized.unwrap_or(false),
                    cx,
                    |c, on| c.ui.start_minimized = Some(on),
                ));
        }

        let logging_on = config.logging.enabled.unwrap_or(true);
        let mut logging =
            card("Logging", "", cx).child(self.switch("Logging", "", logging_on, cx, |c, on| {
                c.logging.enabled = Some(on);
                if !on {
                    c.ui.show_console = Some(false);
                }
            }));
        if logging_on {
            let levels = ["error", "warn", "info", "debug", "trace"];
            logging = logging
                .child(self.switch(
                    "Console page",
                    "",
                    config.ui.show_console.unwrap_or(false),
                    cx,
                    |c, on| c.ui.show_console = Some(on),
                ))
                .child(self.switch(
                    "Timestamps",
                    "",
                    config.logging.timestamps.unwrap_or(true),
                    cx,
                    |c, on| c.logging.timestamps = Some(on),
                ))
                .child(self.switch(
                    "Log fader moves",
                    "",
                    config.logging.log_fader_events.unwrap_or(true),
                    cx,
                    |c, on| c.logging.log_fader_events = Some(on),
                ))
                .child(self.select(
                    "Terminal log level",
                    "",
                    levels.map(String::from).to_vec(),
                    config.logging.log_level.unwrap_or_else(|| "info".into()),
                    window,
                    cx,
                    |this, name, cx| this.edit(cx, |c| c.logging.log_level = Some(name)),
                ))
                .child(self.number(
                    "Console lines kept",
                    "",
                    config.ui.max_console_lines.unwrap_or(1000) as f64,
                    (10., 10000.),
                    window,
                    cx,
                    |c, v| c.ui.max_console_lines = Some(v as usize),
                ));
        }

        let muted = cx.theme().muted_foreground;
        let about = card("About", "", cx)
            .child(format!(
                "nanoKontrol2 Volume Controller {}",
                env!("CARGO_PKG_VERSION")
            ))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(muted)
                    .child(format!("Config file: {path}")),
            );
        vec![
            tray.into_any_element(),
            logging.into_any_element(),
            about.into_any_element(),
        ]
    }
}

fn show_controller_layout(window: &mut Window, cx: &mut App) {
    let bytes = include_bytes!("../../assets/korg_detailed.png");
    let image = Arc::new(Image::from_bytes(ImageFormat::Png, bytes.to_vec()));
    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .title("nanoKontrol2 layout")
            .w(px(640.))
            .child(img(image.clone()).w(px(576.)).h(px(161.)))
    });
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cards = match self.section {
            Section::Mappings => self.mappings(window, cx),
            Section::Presets => self.presets(window, cx),
            Section::Display => self.display(window, cx),
            Section::Audio => self.audio(window, cx),
            Section::System => self.system(window, cx),
        };
        let dirty = self.state.read(cx).dirty;
        let selected = Section::ALL
            .iter()
            .position(|(section, _)| *section == self.section)
            .unwrap_or(0);

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div().flex_none().px_4().pt_4().child(
                    TabBar::new("settings-sections")
                        .underline()
                        .selected_index(selected)
                        .on_click(cx.listener(|this, index: &usize, _, cx| {
                            this.section = Section::ALL[*index].0;
                            cx.notify();
                        }))
                        .children(Section::ALL.map(|(_, label)| Tab::new().label(label))),
                ),
            )
            .child(
                div()
                    // Each section keeps its own scroll position.
                    .id(Section::ALL[selected].1)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_4()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_4()
                            .w_full()
                            .max_w(px(760.))
                            .children(cards),
                    ),
            )
            .when(dirty, |this| {
                let theme = cx.theme();
                this.child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_between()
                        .px_4()
                        .py_2()
                        .border_t_1()
                        .border_color(theme.border)
                        .bg(theme.group_box)
                        .child("Unsaved changes")
                        .child(
                            Button::new("save")
                                .primary()
                                .small()
                                .label("Save")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.state.update(cx, |state, cx| {
                                        state.remap(cx);
                                        state.save(cx);
                                    });
                                })),
                        ),
                )
            })
    }
}
