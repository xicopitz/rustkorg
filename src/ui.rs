use egui::*;

pub use crate::panels::theme;
use crate::panels::VisualizerState;
pub use crate::panels::{render_console_tab, render_faders_tab, render_graph_tab, render_settings_tab};
use crate::spectrum::SpectrumData;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Control,
    Graph,
    Console,
    Settings,
}

pub struct UiState {
    pub selected_tab: Tab,
    pub system_fader_values: Vec<u8>,
    pub system_fader_labels: Vec<(u8, String)>, // (CC number, label)
    pub system_muted: Vec<bool>,                // Track mute state for each system fader
    pub system_muted_volume: Vec<u8>,           // Store previous volume when muted
    pub system_available: Vec<bool>,            // Track if sink is currently available
    pub app_fader_values: Vec<u8>,
    pub app_fader_labels: Vec<(u8, String)>, // (CC number, app name)
    pub app_muted: Vec<bool>,                // Track mute state for each app fader
    pub app_muted_volume: Vec<u8>,           // Store previous volume when muted
    pub app_available: Vec<bool>,            // Track if app is currently available
    pub app_input_count: Vec<usize>,         // Number of matching sink inputs per app fader
    pub available_sinks: Vec<String>, // Live sink names from PipeWire, for Settings pickers
    pub graph_sinks: Vec<(u32, String)>, // (sink index, name) — Graph tab nodes
    pub graph_streams: Vec<(u32, String, Option<u32>)>, // (input index, app name, sink index) — Graph tab nodes
    pub graph_loopback_routes: Vec<(String, String)>, // (software sink name, hardware sink name) — Graph tab
    pub graph_node_positions: std::collections::HashMap<String, egui::Pos2>, // user-dragged Graph tab node positions, by stable node key
    pub console_output: Vec<(String, chrono::DateTime<chrono::Local>)>,
    pub max_console_lines: usize, // Max number of console messages to keep
    // Tray settings
    pub enable_tray: bool,
    pub close_to_tray: bool,
    pub start_minimized: bool,
    pub config_path: String,

    // Editable config fields - Audio
    pub cfg_use_pipewire: bool,
    pub cfg_default_sink: String,
    pub cfg_volume_curve: String,
    pub cfg_debounce_ms: u32,
    pub cfg_applications_sink_search: u64,

    // Editable config fields - UI
    pub cfg_window_width: u32,
    pub cfg_window_height: u32,
    pub cfg_theme: String,
    pub cfg_show_console: bool,
    pub cfg_max_console_lines: usize,

    // Editable config fields - Logging
    pub cfg_logging_enabled: bool,
    pub cfg_log_level: String,
    pub cfg_timestamps: bool,
    pub cfg_log_fader_events: bool,
    pub cfg_log_device_info: bool,

    // Editable config fields - MIDI Controls (as strings for editing)
    pub cfg_sinks: Vec<(u8, String)>, // (CC number, sink name)
    pub cfg_applications: Vec<(u8, String)>, // (CC number, app name)
    pub cfg_mute_buttons: Vec<(u8, u8)>, // (button CC, fader CC)
    pub cfg_presets: Vec<(String, Vec<(u8, u8)>)>, // (preset name, [(CC, fader value)])
    /// Name of the preset currently in effect, shown on the Control tab. Cleared
    /// automatically once a fader no longer matches that preset's saved values.
    pub active_preset: Option<String>,

    // Settings UI state
    pub settings_dirty: bool,
    pub save_button_clicked: bool,
    pub auto_assign_apps_clicked: bool,
    pub settings_save_message: Option<(String, std::time::Instant)>,
    pub new_sink_cc: String,
    pub new_sink_name: String,
    pub new_app_cc: String,
    pub new_app_name: String,
    pub new_mute_button_cc: String,
    pub new_mute_fader_cc: String,
    pub new_preset_name: String,
    pub preset_to_apply: Option<usize>,
    pub sink_add_error: Option<String>,
    pub app_add_error: Option<String>,
    pub mute_add_error: Option<String>,
    pub preset_add_error: Option<String>,
    pub window_width_str: String,
    pub window_height_str: String,

    // Settings UI category selection
    pub settings_category: u32, // 0=MIDI, 1=Audio, 2=UI, 3=Logging, 4=Fader Display

    // MIDI UI modal state
    pub show_midi_ui_modal: bool,
    pub midi_ui_texture: Option<egui::TextureHandle>,
    pub midi_ui_dimensions: Option<[f32; 2]>, // Width and height of the image

    // Fader visibility and ordering
    pub sink_visibility: Vec<bool>, // Track which sinks are visible
    pub sink_display_order: Vec<usize>, // Track sink display order (indices into system_fader_labels)
    pub app_visibility: Vec<bool>,      // Track which apps are visible
    pub app_display_order: Vec<usize>,  // Track app display order (indices into app_fader_labels)
    pub show_cc_assignments: bool,
    pub cc_assignments_expanded: bool,
    pub show_device_health: bool,
    pub cfg_show_graph: bool,

    // Spectrum analyzer state
    pub spectrum_data: SpectrumData,
    pub visualizer_state: VisualizerState,
    pub spectrum_attack_speed: f32,
    pub spectrum_release_speed: f32,

    // UI config for spectrum visibility
    pub cfg_show_spectrum: bool,
    pub cfg_spectrum_stereo_mode: bool, // true = stereo separate, false = combined
    pub cfg_spectrum_show_waterfall: bool,
    pub cfg_spectrum_show_labels: bool,
    pub cfg_spectrum_color_palette: String,
    pub cfg_spectrum_sink_name: String, // Name of the sink to monitor

    // Peak meter state — per-fader peak hold & decay
    pub system_peak_values: Vec<u8>,
    pub system_peak_times: Vec<std::time::Instant>,
    pub app_peak_values: Vec<u8>,
    pub app_peak_times: Vec<std::time::Instant>,

    // Runtime device health metrics
    pub health_midi_input_connected: bool,
    pub health_midi_output_connected: bool,
    pub health_pipewire_default_sink: String,
    pub health_audio_failure_count: u64,
    pub health_midi_retry_count: u32,
    pub health_last_error: Option<String>,
}

impl UiState {
    pub fn new(
        system_labels: Vec<(u8, String)>,
        app_labels: Vec<(u8, String)>,
        _show_console: bool,
        max_console_lines: usize,
        enable_tray: bool,
        close_to_tray: bool,
        start_minimized: bool,
        config_path: String,
        config: &crate::config::Config,
    ) -> Self {
        let system_count = system_labels.len();
        let app_count = app_labels.len();

        Self {
            selected_tab: Tab::Control,
            system_fader_values: vec![0; system_count],
            system_fader_labels: system_labels,
            system_muted: vec![false; system_count],
            system_muted_volume: vec![0; system_count],
            system_available: vec![true; system_count],
            app_fader_values: vec![0; app_count],
            app_fader_labels: app_labels,
            app_muted: vec![false; app_count],
            app_muted_volume: vec![0; app_count],
            app_available: vec![true; app_count],
            app_input_count: vec![0; app_count],
            available_sinks: Vec::new(),
            graph_sinks: Vec::new(),
            graph_streams: Vec::new(),
            graph_loopback_routes: Vec::new(),
            graph_node_positions: std::collections::HashMap::new(),
            console_output: Vec::new(),
            max_console_lines,
            enable_tray,
            close_to_tray,
            start_minimized,
            config_path,
            cfg_use_pipewire: config.audio.use_pipewire.unwrap_or(true),
            cfg_default_sink: config.audio.default_sink.clone().unwrap_or_default(),
            cfg_volume_curve: config
                .audio
                .volume_curve
                .clone()
                .unwrap_or_else(|| "linear".to_string()),
            cfg_debounce_ms: config.audio.debounce_ms.unwrap_or(100),
            cfg_applications_sink_search: config.audio.applications_sink_search.unwrap_or(10),
            cfg_window_width: config.ui.window_width.unwrap_or(1200),
            cfg_window_height: config.ui.window_height.unwrap_or(1000),
            window_width_str: config.ui.window_width.unwrap_or(1200).to_string(),
            window_height_str: config.ui.window_height.unwrap_or(1000).to_string(),
            cfg_theme: config
                .ui
                .theme
                .clone()
                .unwrap_or_else(|| "default".to_string()),
            cfg_show_console: config.ui.show_console.unwrap_or(false)
                && config.logging.enabled.unwrap_or(true),
            cfg_max_console_lines: config.ui.max_console_lines.unwrap_or(1000),
            cfg_logging_enabled: config.logging.enabled.unwrap_or(true),
            cfg_log_level: config
                .logging
                .log_level
                .clone()
                .unwrap_or_else(|| "info".to_string()),
            cfg_timestamps: config.logging.timestamps.unwrap_or(true),
            cfg_log_fader_events: config.logging.log_fader_events.unwrap_or(false),
            cfg_log_device_info: config.logging.log_device_info.unwrap_or(false),
            cfg_sinks: convert_hashmap_to_cc_vec(&config.midi_controls.sinks),
            cfg_applications: convert_hashmap_to_cc_vec(&config.midi_controls.applications),
            cfg_mute_buttons: convert_mute_buttons_hashmap(&config.midi_controls.mute_buttons),
            cfg_presets: convert_presets(&config.presets),
            active_preset: config.active_preset.clone(),
            settings_dirty: false,
            save_button_clicked: false,
            auto_assign_apps_clicked: false,
            settings_save_message: None,
            new_sink_cc: String::new(),
            new_sink_name: String::new(),
            new_app_cc: String::new(),
            new_app_name: String::new(),
            new_mute_button_cc: String::new(),
            new_mute_fader_cc: String::new(),
            new_preset_name: String::new(),
            preset_to_apply: None,
            sink_add_error: None,
            app_add_error: None,
            mute_add_error: None,
            preset_add_error: None,
            settings_category: 0,
            show_midi_ui_modal: false,
            midi_ui_texture: None,
            midi_ui_dimensions: None,
            sink_visibility: vec![true; system_count],
            sink_display_order: (0..system_count).collect(),
            app_visibility: vec![true; app_count],
            app_display_order: (0..app_count).collect(),
            show_cc_assignments: config.ui.show_cc_assignments.unwrap_or(true),
            cc_assignments_expanded: true,
            show_device_health: config.ui.show_device_health.unwrap_or(true),
            cfg_show_graph: config.ui.show_graph.unwrap_or(true),
            spectrum_data: SpectrumData::default(),
            visualizer_state: VisualizerState::default(),
            spectrum_attack_speed: 26.0,
            spectrum_release_speed: 9.0,
            cfg_show_spectrum: config.ui.show_spectrum.unwrap_or(true),
            cfg_spectrum_stereo_mode: config.ui.spectrum_stereo_mode.unwrap_or(false),
            cfg_spectrum_show_waterfall: config.ui.spectrum_show_waterfall.unwrap_or(false),
            cfg_spectrum_show_labels: config.ui.spectrum_show_labels.unwrap_or(true),
            cfg_spectrum_color_palette: config
                .ui
                .spectrum_color_palette
                .clone()
                .unwrap_or_else(|| "neon".to_string()),
            cfg_spectrum_sink_name: config
                .ui
                .spectrum_sink_name
                .clone()
                .unwrap_or_else(|| "master_sink".to_string()),
            system_peak_values: vec![0u8; system_count],
            system_peak_times: vec![std::time::Instant::now(); system_count],
            app_peak_values: vec![0u8; app_count],
            app_peak_times: vec![std::time::Instant::now(); app_count],
            health_midi_input_connected: true,
            health_midi_output_connected: true,
            health_pipewire_default_sink: config
                .audio
                .default_sink
                .clone()
                .unwrap_or_else(|| "master_sink".to_string()),
            health_audio_failure_count: 0,
            health_midi_retry_count: 0,
            health_last_error: None,
        }
    }

    pub fn add_console_message(&mut self, msg: String) {
        if self.console_output.len() >= self.max_console_lines {
            self.console_output.remove(0);
        }
        self.console_output.push((msg, chrono::Local::now()));
    }

    pub fn apply_theme(ctx: &Context, theme_name: &str) {
        let palette = theme::palette_for_name(theme_name);
        let mut visuals = if theme_name.eq_ignore_ascii_case("light") {
            Visuals::light()
        } else {
            Visuals::dark()
        };
        visuals.override_text_color = Some(palette.text_primary);

        // Panel backgrounds
        visuals.panel_fill = palette.bg_primary;
        visuals.window_fill = palette.bg_primary;

        // Button styling
        visuals.widgets.inactive.bg_fill = palette.bg_secondary;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, palette.border);
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, palette.text_secondary);

        visuals.widgets.hovered.bg_fill = palette.bg_tertiary;
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, palette.accent_blue);

        visuals.widgets.active.bg_fill = palette.accent_blue;
        visuals.widgets.active.fg_stroke = Stroke::new(1.5_f32, Color32::WHITE);

        // Selection
        visuals.selection.bg_fill = palette.accent_blue;
        visuals.selection.stroke = Stroke::new(1.0_f32, palette.accent_blue);

        // Borders
        visuals.window_stroke = Stroke::new(1.0_f32, palette.border);

        ctx.set_visuals(visuals);
    }

    pub fn render_tabs(&mut self, ctx: &Context) {
        Self::apply_theme(ctx, &self.cfg_theme);

        // Auto-switch from Console tab if it is no longer available.
        if (!self.cfg_logging_enabled || !self.cfg_show_console)
            && self.selected_tab == Tab::Console
        {
            self.selected_tab = Tab::Control;
        }
        // Auto-switch from Graph tab if it was just disabled in Settings.
        if !self.cfg_show_graph && self.selected_tab == Tab::Graph {
            self.selected_tab = Tab::Control;
        }

        TopBottomPanel::top("tab_panel")
            .frame(
                Frame::default()
                    .fill(theme::BG_SECONDARY)
                    .stroke(Stroke::new(1.0_f32, theme::BORDER)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.style_mut().spacing.item_spacing = vec2(12.0, 0.0);
                    ui.add_space(8.0);

                    // Control tab
                    if ui
                        .selectable_label(
                            self.selected_tab == Tab::Control,
                            RichText::new("🔈 Control").size(14.0),
                        )
                        .clicked()
                    {
                        self.selected_tab = Tab::Control;
                    }

                    // Graph tab
                    if self.cfg_show_graph
                        && ui
                            .selectable_label(
                                self.selected_tab == Tab::Graph,
                                RichText::new("🔀 Graph").size(14.0),
                            )
                            .clicked()
                    {
                        self.selected_tab = Tab::Graph;
                    }

                    // Console tab (only show when explicitly enabled and logging is on)
                    if self.cfg_logging_enabled
                        && self.cfg_show_console
                        && ui
                            .selectable_label(
                                self.selected_tab == Tab::Console,
                                RichText::new("📋 Console").size(14.0),
                            )
                            .clicked()
                    {
                        self.selected_tab = Tab::Console;
                    }

                    // Settings tab
                    if ui
                        .selectable_label(
                            self.selected_tab == Tab::Settings,
                            RichText::new("⚙ Settings").size(14.0),
                        )
                        .clicked()
                    {
                        self.selected_tab = Tab::Settings;
                    }

                    ui.add_space(8.0);
                });
            });
    }

    pub fn render_faders_tab(&mut self, ctx: &Context) -> Vec<(bool, usize, u8)> {
        render_faders_tab(self, ctx)
    }

    pub fn render_graph_tab(&mut self, ctx: &Context) {
        render_graph_tab(self, ctx)
    }

    pub fn render_console_tab(&mut self, ctx: &Context) {
        render_console_tab(&self.console_output, ctx);
    }

    pub fn render_settings_tab(&mut self, ctx: &Context, _tray_functional: bool) -> bool {
        render_settings_tab(self, ctx, false)
    }
}

// Helper function to convert HashMap<String, String> (with CC keys like "cc_0") to Vec<(u8, String)>
fn convert_hashmap_to_cc_vec(map: &std::collections::HashMap<String, String>) -> Vec<(u8, String)> {
    let mut result: Vec<(u8, String)> = map
        .iter()
        .filter_map(|(k, v)| {
            if let Some(cc_str) = k.strip_prefix("cc_") {
                if let Ok(cc) = cc_str.parse::<u8>() {
                    return Some((cc, v.clone()));
                }
            }
            None
        })
        .collect();
    result.sort_by_key(|(cc, _)| *cc);
    result
}

// Helper function to convert mute buttons HashMap
fn convert_mute_buttons_hashmap(map: &std::collections::HashMap<String, u8>) -> Vec<(u8, u8)> {
    let mut result: Vec<(u8, u8)> = map
        .iter()
        .filter_map(|(k, v)| {
            if let Some(cc_str) = k.strip_prefix("cc_") {
                if let Ok(cc) = cc_str.parse::<u8>() {
                    return Some((cc, *v));
                }
            }
            None
        })
        .collect();
    result.sort_by_key(|(cc, _)| *cc);
    result
}

fn convert_presets(presets: &[crate::config::PresetConfig]) -> Vec<(String, Vec<(u8, u8)>)> {
    presets
        .iter()
        .map(|preset| (preset.name.clone(), convert_mute_buttons_hashmap(&preset.values)))
        .collect()
}
