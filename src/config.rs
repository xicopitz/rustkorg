use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;

fn parse_cc_key(key: &str) -> Option<u8> {
    key.strip_prefix("cc_")?.parse::<u8>().ok()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub midi_controls: MidiControlsConfig,
    pub audio: AudioConfig,
    pub ui: UiConfig,
    pub logging: LoggingConfig,
    #[serde(default)]
    pub presets: Vec<PresetConfig>,
    /// Name of the preset that was active when settings were last saved, so it's still
    /// shown as active after restarting — re-validated at runtime against actual fader
    /// values the same way it is during a session, so a stale name here is harmless.
    #[serde(default)]
    pub active_preset: Option<String>,
}

/// A saved snapshot of fader levels the user can recall from Settings — volume levels
/// only, mute state is intentionally not part of this so presets don't fight with it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PresetConfig {
    pub name: String,
    /// "cc_N" -> fader value (0-127), same key format as `MidiControlsConfig`'s maps.
    #[serde(default)]
    pub values: HashMap<String, u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MidiControlsConfig {
    // Map MIDI CC number to sink targets (sink names)
    // Example: cc_0 = "alsa_output.pci-0000_25_00.0.analog-stereo", cc_1 = "comms_sink"
    #[serde(default)]
    pub sinks: HashMap<String, String>,
    // Map MIDI CC number to application names
    // Example: cc_16 = "Google Chrome"
    #[serde(default)]
    pub applications: HashMap<String, String>,
    // Map mute button CC to target fader CC (e.g., cc_64 = "cc_0" means CC64 mutes CC0)
    // The key is the mute button CC, the value is the target fader CC number
    #[serde(default)]
    pub mute_buttons: HashMap<String, u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioConfig {
    pub use_pipewire: Option<bool>,
    pub default_sink: Option<String>,
    pub volume_curve: Option<String>,
    pub debounce_ms: Option<u32>,
    pub applications_sink_search: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiConfig {
    pub window_width: Option<u32>,
    pub window_height: Option<u32>,
    pub theme: Option<String>,
    pub show_console: Option<bool>,
    pub max_console_lines: Option<usize>,
    pub show_cc_assignments: Option<bool>,
    pub show_device_health: Option<bool>,
    pub show_graph: Option<bool>,
    pub show_spectrum: Option<bool>,
    pub spectrum_stereo_mode: Option<bool>,
    pub spectrum_show_waterfall: Option<bool>,
    pub spectrum_show_labels: Option<bool>,
    pub spectrum_color_palette: Option<String>,
    pub spectrum_sink_name: Option<String>,
    pub enable_tray: Option<bool>,
    pub close_to_tray: Option<bool>,
    pub start_minimized: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoggingConfig {
    pub enabled: Option<bool>,
    pub log_level: Option<String>,
    pub timestamps: Option<bool>,
    pub log_fader_events: Option<bool>,
    pub log_device_info: Option<bool>,
}

impl Config {
    pub fn load_with_fallback(primary: &str, fallback: &str) -> Result<Self> {
        // Try primary path first
        if let Ok(content) = fs::read_to_string(primary) {
            return toml::from_str(&content)
                .with_context(|| format!("Failed to parse config from: {}", primary));
        }

        // If primary fails, try fallback path
        let fallback_expanded = shellexpand::tilde(fallback).to_string();
        let content = fs::read_to_string(&fallback_expanded).with_context(|| {
            format!(
                "Failed to read config from primary ({}) or fallback ({})",
                primary, fallback_expanded
            )
        })?;
        toml::from_str(&content).context("Failed to parse config.toml")
    }

    pub fn get_cc_mapping(&self) -> HashMap<u8, String> {
        // Parse CC controls from both sinks and applications
        let capacity = self.midi_controls.sinks.len() + self.midi_controls.applications.len();
        let mut mapping = HashMap::with_capacity(capacity);

        // Add sink controls
        for (key, target) in &self.midi_controls.sinks {
            if let Some(cc_str) = key.strip_prefix("cc_") {
                if let Ok(cc_num) = cc_str.parse::<u8>() {
                    mapping.insert(cc_num, target.trim().to_string());
                }
            }
        }

        // Add application controls
        for (key, app_name) in &self.midi_controls.applications {
            if let Some(cc_str) = key.strip_prefix("cc_") {
                if let Ok(cc_num) = cc_str.parse::<u8>() {
                    mapping.insert(cc_num, app_name.trim().to_string());
                }
            }
        }

        mapping
    }

    pub fn collect_validation_warnings(&self, cc_mapping: &HashMap<u8, String>) -> Vec<String> {
        let mut warnings = Vec::new();
        let mut sink_ccs = HashSet::new();

        for key in self.midi_controls.sinks.keys() {
            match parse_cc_key(key) {
                Some(cc) => {
                    sink_ccs.insert(cc);
                }
                None => warnings.push(format!(
                    "Invalid sink mapping key '{}'; expected cc_<number>",
                    key
                )),
            }
        }

        for key in self.midi_controls.applications.keys() {
            match parse_cc_key(key) {
                Some(cc) => {
                    if sink_ccs.contains(&cc) {
                        warnings.push(format!(
                            "CC{} is mapped to both a sink and an application; application mapping wins",
                            cc
                        ));
                    }
                }
                None => warnings.push(format!(
                    "Invalid application mapping key '{}'; expected cc_<number>",
                    key
                )),
            }
        }

        for (key, target_cc) in &self.midi_controls.mute_buttons {
            match parse_cc_key(key) {
                Some(button_cc) => {
                    if !cc_mapping.contains_key(target_cc) {
                        warnings.push(format!(
                            "Mute button CC{} targets unmapped CC{}; ignoring",
                            button_cc, target_cc
                        ));
                    }
                }
                None => warnings.push(format!(
                    "Invalid mute button key '{}'; expected cc_<number>",
                    key
                )),
            }
        }

        warnings
    }

    pub fn get_sink_labels(&self) -> Vec<(u8, String)> {
        // Returns sorted list of sink controls
        let mut controls = Vec::with_capacity(self.midi_controls.sinks.len());
        for (key, target) in &self.midi_controls.sinks {
            if let Some(cc_str) = key.strip_prefix("cc_") {
                if let Ok(cc_num) = cc_str.parse::<u8>() {
                    controls.push((cc_num, target.trim().to_string()));
                }
            }
        }
        controls.sort_by_key(|(cc, _)| *cc);
        controls
    }

    pub fn get_app_labels(&self) -> Vec<(u8, String)> {
        // Returns sorted list of application controls
        let mut controls = Vec::with_capacity(self.midi_controls.applications.len());
        for (key, app_name) in &self.midi_controls.applications {
            if let Some(cc_str) = key.strip_prefix("cc_") {
                if let Ok(cc_num) = cc_str.parse::<u8>() {
                    controls.push((cc_num, app_name.trim().to_string()));
                }
            }
        }
        controls.sort_by_key(|(cc, _)| *cc);
        controls
    }

    pub fn get_mute_button_mappings(&self, cc_mapping: &HashMap<u8, String>) -> HashMap<u8, u8> {
        // Returns mapping of mute button CC to target fader CC
        let mut mappings = HashMap::with_capacity(self.midi_controls.mute_buttons.len());
        for (key, &target_cc) in &self.midi_controls.mute_buttons {
            if let Some(cc_num) = parse_cc_key(key) {
                if cc_mapping.contains_key(&target_cc) {
                    mappings.insert(cc_num, target_cc);
                }
            }
        }
        mappings
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation_warns_and_filters_missing_mute_targets() {
        let mut config = Config::default();
        config
            .midi_controls
            .mute_buttons
            .insert("cc_64".to_string(), 99);

        let cc_mapping = config.get_cc_mapping();
        let warnings = config.collect_validation_warnings(&cc_mapping);

        assert!(warnings
            .iter()
            .any(|warning| warning.contains("CC64") && warning.contains("CC99")));

        let mute_buttons = config.get_mute_button_mappings(&cc_mapping);
        assert!(!mute_buttons.contains_key(&64));
    }

    #[test]
    fn validation_reports_duplicate_control_ccs() {
        let mut config = Config::default();
        config
            .midi_controls
            .applications
            .insert("cc_0".to_string(), "chrome".to_string());

        let cc_mapping = config.get_cc_mapping();
        let warnings = config.collect_validation_warnings(&cc_mapping);

        assert!(
            warnings
                .iter()
                .any(|warning| warning.contains("CC0")
                    && warning.contains("application mapping wins"))
        );
    }

    #[test]
    fn presets_round_trip_through_toml() {
        let mut config = Config::default();
        config.presets.push(PresetConfig {
            name: "Gaming".to_string(),
            values: HashMap::from([("cc_0".to_string(), 100u8), ("cc_16".to_string(), 80u8)]),
        });

        let toml_string = config.to_toml_string().expect("serialize");
        let reloaded: Config = toml::from_str(&toml_string).expect("parse");

        assert_eq!(reloaded.presets.len(), 1);
        assert_eq!(reloaded.presets[0].name, "Gaming");
        assert_eq!(reloaded.presets[0].values.get("cc_0"), Some(&100));
        assert_eq!(reloaded.presets[0].values.get("cc_16"), Some(&80));
    }

    #[test]
    fn preset_survives_save_and_load_from_disk() {
        let path = std::env::temp_dir().join(format!(
            "korg_preset_test_{}.toml",
            std::process::id()
        ));
        let path_str = path.to_str().unwrap();

        let config = Config::from_ui_state(
            &[(0, "master_sink".to_string())],
            &[],
            &[],
            true,
            "master_sink",
            "linear",
            10,
            10,
            1000,
            800,
            "default",
            false,
            1000,
            true,
            true,
            true,
            true,
            false,
            false,
            true,
            "neon",
            "master_sink",
            true,
            "info",
            true,
            true,
            true,
            false,
            false,
            false,
            &[("Gaming".to_string(), vec![(0, 127)])],
            Some("Gaming".to_string()),
        );

        config.save_to_file(path_str).expect("save");
        let reloaded = Config::load_with_fallback(path_str, path_str).expect("load");
        let _ = fs::remove_file(&path);

        assert_eq!(reloaded.presets.len(), 1);
        assert_eq!(reloaded.presets[0].name, "Gaming");
        assert_eq!(reloaded.presets[0].values.get("cc_0"), Some(&127));
        assert_eq!(reloaded.active_preset.as_deref(), Some("Gaming"));
    }
}

impl Default for Config {
    fn default() -> Self {
        let mut sinks = HashMap::new();
        sinks.insert(
            "cc_0".to_string(),
            "alsa_output.pci-0000_25_00.0.analog-stereo".to_string(),
        );
        sinks.insert("cc_1".to_string(), "comms_sink".to_string());

        let applications = HashMap::new();
        let mute_buttons = HashMap::new();

        Config {
            midi_controls: MidiControlsConfig {
                sinks,
                applications,
                mute_buttons,
            },
            audio: AudioConfig {
                use_pipewire: Some(true),
                default_sink: Some("alsa_output.pci-0000_25_00.0.analog-stereo".to_string()),
                volume_curve: Some("linear".to_string()),
                debounce_ms: Some(10),
                applications_sink_search: Some(10),
            },
            ui: UiConfig {
                window_width: Some(1000),
                window_height: Some(800),
                theme: Some("default".to_string()),
                show_console: Some(false),
                max_console_lines: Some(1000),
                show_cc_assignments: Some(true),
                show_device_health: Some(true),
                show_graph: Some(true),
                show_spectrum: Some(true),
                spectrum_stereo_mode: Some(false),
                spectrum_show_waterfall: Some(false),
                spectrum_show_labels: Some(true),
                spectrum_color_palette: Some("neon".to_string()),
                spectrum_sink_name: Some("master_sink".to_string()),
                enable_tray: Some(false),
                close_to_tray: Some(false),
                start_minimized: Some(false),
            },
            logging: LoggingConfig {
                enabled: Some(true),
                log_level: Some("info".to_string()),
                timestamps: Some(true),
                log_fader_events: Some(true),
                log_device_info: Some(true),
            },
            presets: Vec::new(),
            active_preset: None,
        }
    }
}

impl Config {
    /// Save the configuration to a TOML file
    pub fn save_to_file(&self, path: &str) -> Result<()> {
        let toml_string = self.to_toml_string()?;

        if let Some(parent) = std::path::Path::new(path).parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).with_context(|| {
                    format!("Failed to create config directory: {}", parent.display())
                })?;
            }
        }

        fs::write(path, toml_string)
            .with_context(|| format!("Failed to write config to: {}", path))?;
        Ok(())
    }

    /// Convert config to a formatted TOML string with comments
    pub fn to_toml_string(&self) -> Result<String> {
        let mut output = String::new();

        // Header comment
        output.push_str("# nanoKontrol2 MIDI Volume Controller Configuration\n");
        output.push_str("# This file allows you to customize MIDI CC to audio target mappings\n\n");

        // Must come before any [section] header below — TOML has no way to return to the
        // top-level document once a table has been opened, so this is the only place a
        // root-level key can go in this hand-written writer.
        if let Some(ref name) = self.active_preset {
            output.push_str("# Name of the preset that was active when settings were last saved\n");
            output.push_str(&format!("active_preset = \"{}\"\n\n", name));
        }

        // MIDI Controls - Sinks
        output.push_str("[midi_controls.sinks]\n");
        output.push_str("# Map MIDI CC numbers to audio sinks (faders)\n");
        output.push_str("# Use CC numbers 0-31 for sink volume controls\n");
        let mut sink_entries: Vec<_> = self.midi_controls.sinks.iter().collect();
        sink_entries.sort_by(|a, b| {
            let a_num =
                a.0.strip_prefix("cc_")
                    .and_then(|s| s.parse::<u8>().ok())
                    .unwrap_or(255);
            let b_num =
                b.0.strip_prefix("cc_")
                    .and_then(|s| s.parse::<u8>().ok())
                    .unwrap_or(255);
            a_num.cmp(&b_num)
        });
        for (key, value) in sink_entries {
            output.push_str(&format!("{} = \"{}\"\n", key, value));
        }
        output.push('\n');

        // MIDI Controls - Applications
        output.push_str("[midi_controls.applications]\n");
        output.push_str("# Map MIDI CC numbers to application names\n");
        output.push_str("# Use CC numbers 32-63 or 16-31 for app volume controls\n");
        let mut app_entries: Vec<_> = self.midi_controls.applications.iter().collect();
        app_entries.sort_by(|a, b| {
            let a_num =
                a.0.strip_prefix("cc_")
                    .and_then(|s| s.parse::<u8>().ok())
                    .unwrap_or(255);
            let b_num =
                b.0.strip_prefix("cc_")
                    .and_then(|s| s.parse::<u8>().ok())
                    .unwrap_or(255);
            a_num.cmp(&b_num)
        });
        for (key, value) in app_entries {
            output.push_str(&format!("{} = \"{}\"\n", key, value));
        }
        output.push('\n');

        // MIDI Controls - Mute Buttons
        output.push_str("[midi_controls.mute_buttons]\n");
        output.push_str(
            "# Map mute button CC numbers to the CC number of the fader they should mute\n",
        );
        output.push_str(
            "# Format: cc_BUTTON_CC = FADER_CC_NUMBER (where FADER_CC_NUMBER is an integer)\n",
        );
        output.push_str("# Example: cc_64 = 0 means CC64 button mutes the CC0 fader\n");
        let mut mute_entries: Vec<_> = self.midi_controls.mute_buttons.iter().collect();
        mute_entries.sort_by(|a, b| {
            let a_num =
                a.0.strip_prefix("cc_")
                    .and_then(|s| s.parse::<u8>().ok())
                    .unwrap_or(255);
            let b_num =
                b.0.strip_prefix("cc_")
                    .and_then(|s| s.parse::<u8>().ok())
                    .unwrap_or(255);
            a_num.cmp(&b_num)
        });
        for (key, value) in mute_entries {
            output.push_str(&format!("{} = {}\n", key, value));
        }
        output.push('\n');

        // Audio section
        output.push_str("[audio]\n");
        output.push_str("# PipeWire settings\n");
        if let Some(use_pipewire) = self.audio.use_pipewire {
            output.push_str(&format!("use_pipewire = {}\n", use_pipewire));
        }
        if let Some(ref default_sink) = self.audio.default_sink {
            output.push_str(&format!("default_sink = \"{}\"\n", default_sink));
        }
        output.push('\n');
        output.push_str("# Volume response mode (linear/logarithmic/soft-takeover/inertia)\n");
        if let Some(ref curve) = self.audio.volume_curve {
            output.push_str(&format!("volume_curve = \"{}\"\n", curve));
        }
        output.push('\n');
        output.push_str(
            "# Debounce MIDI events (ms) to prevent excessive updates and phantom inputs\n",
        );
        if let Some(debounce) = self.audio.debounce_ms {
            output.push_str(&format!("debounce_ms = {}\n", debounce));
        }
        output.push('\n');
        output.push_str("# Interval in seconds to search for application audio sinks\n");
        if let Some(search) = self.audio.applications_sink_search {
            output.push_str(&format!("applications_sink_search = {}\n", search));
        }
        output.push('\n');

        // UI section
        output.push_str("[ui]\n");
        output.push_str("# UI settings\n");
        if let Some(width) = self.ui.window_width {
            output.push_str(&format!("window_width = {}\n", width));
        }
        if let Some(height) = self.ui.window_height {
            output.push_str(&format!("window_height = {}\n", height));
        }
        if let Some(ref theme) = self.ui.theme {
            output.push_str(&format!("theme = \"{}\"  # default, dark, light\n", theme));
        }
        output.push('\n');
        output.push_str("# Show console by default\n");
        if let Some(show) = self.ui.show_console {
            output.push_str(&format!("show_console = {}\n", show));
        }
        output.push('\n');
        output.push_str("# Max console messages to keep\n");
        if let Some(lines) = self.ui.max_console_lines {
            output.push_str(&format!("max_console_lines = {}\n", lines));
        }
        output.push('\n');
        output.push_str("# Show CC assignment strip in Control panel\n");
        if let Some(show) = self.ui.show_cc_assignments {
            output.push_str(&format!("show_cc_assignments = {}\n", show));
        }
        output.push('\n');
        output.push_str("# Show device health in Control panel\n");
        if let Some(show) = self.ui.show_device_health {
            output.push_str(&format!("show_device_health = {}\n", show));
        }
        output.push('\n');
        output.push_str("# Show the audio routing (Graph) tab\n");
        if let Some(show) = self.ui.show_graph {
            output.push_str(&format!("show_graph = {}\n", show));
        }
        output.push('\n');
        output.push_str("# Spectrum analyzer settings\n");
        if let Some(show) = self.ui.show_spectrum {
            output.push_str(&format!("show_spectrum = {}\n", show));
        }
        if let Some(stereo) = self.ui.spectrum_stereo_mode {
            output.push_str(&format!("spectrum_stereo_mode = {}\n", stereo));
        }
        if let Some(waterfall) = self.ui.spectrum_show_waterfall {
            output.push_str(&format!("spectrum_show_waterfall = {}\n", waterfall));
        }
        if let Some(labels) = self.ui.spectrum_show_labels {
            output.push_str(&format!("spectrum_show_labels = {}\n", labels));
        }
        if let Some(ref palette) = self.ui.spectrum_color_palette {
            output.push_str(&format!("spectrum_color_palette = \"{}\"\n", palette));
        }
        if let Some(ref sink_name) = self.ui.spectrum_sink_name {
            output.push_str(&format!("spectrum_sink_name = \"{}\"\n", sink_name));
        }
        output.push('\n');

        // System tray settings
        output.push_str("# System tray icon\n");
        if let Some(tray) = self.ui.enable_tray {
            output.push_str(&format!("enable_tray = {}\n", tray));
        }
        if let Some(close) = self.ui.close_to_tray {
            output.push_str(&format!("close_to_tray = {}\n", close));
        }
        if let Some(start) = self.ui.start_minimized {
            output.push_str(&format!("start_minimized = {}\n", start));
        }
        output.push('\n');

        // Logging section
        output.push_str("[logging]\n");
        output.push_str("# Enable or disable logging globally\n");
        if let Some(enabled) = self.logging.enabled {
            output.push_str(&format!("enabled = {}\n", enabled));
        }
        output.push('\n');
        output.push_str("# Log level: off, error, warn, info, debug, trace\n");
        if let Some(ref level) = self.logging.log_level {
            output.push_str(&format!("log_level = \"{}\"\n", level));
        }
        output.push('\n');
        output.push_str("# Show timestamps in console\n");
        if let Some(timestamps) = self.logging.timestamps {
            output.push_str(&format!("timestamps = {}\n", timestamps));
        }
        output.push('\n');
        output.push_str("# Show fader movements in console\n");
        if let Some(fader) = self.logging.log_fader_events {
            output.push_str(&format!("log_fader_events = {}\n", fader));
        }
        output.push('\n');
        output.push_str("# Show MIDI device info at startup\n");
        if let Some(device) = self.logging.log_device_info {
            output.push_str(&format!("log_device_info = {}\n", device));
        }

        // Volume presets — saved snapshots of fader levels, applied from Settings.
        for preset in &self.presets {
            output.push('\n');
            output.push_str("[[presets]]\n");
            output.push_str(&format!("name = \"{}\"\n", preset.name));
            output.push_str("[presets.values]\n");
            let mut value_entries: Vec<_> = preset.values.iter().collect();
            value_entries.sort_by(|a, b| {
                let a_num = a.0.strip_prefix("cc_").and_then(|s| s.parse::<u8>().ok()).unwrap_or(255);
                let b_num = b.0.strip_prefix("cc_").and_then(|s| s.parse::<u8>().ok()).unwrap_or(255);
                a_num.cmp(&b_num)
            });
            for (key, value) in value_entries {
                output.push_str(&format!("{} = {}\n", key, value));
            }
        }

        Ok(output)
    }

    /// Create a Config from UI state values
    pub fn from_ui_state(
        sinks: &[(u8, String)],
        applications: &[(u8, String)],
        mute_buttons: &[(u8, u8)],
        use_pipewire: bool,
        default_sink: &str,
        volume_curve: &str,
        debounce_ms: u32,
        applications_sink_search: u64,
        window_width: u32,
        window_height: u32,
        theme: &str,
        show_console: bool,
        max_console_lines: usize,
        show_cc_assignments: bool,
        show_device_health: bool,
        show_graph: bool,
        show_spectrum: bool,
        spectrum_stereo_mode: bool,
        spectrum_show_waterfall: bool,
        spectrum_show_labels: bool,
        spectrum_color_palette: &str,
        spectrum_sink_name: &str,
        logging_enabled: bool,
        log_level: &str,
        timestamps: bool,
        log_fader_events: bool,
        log_device_info: bool,
        enable_tray: bool,
        close_to_tray: bool,
        start_minimized: bool,
        presets: &[(String, Vec<(u8, u8)>)],
        active_preset: Option<String>,
    ) -> Self {
        let mut sinks_map = HashMap::new();
        for (cc, name) in sinks {
            sinks_map.insert(format!("cc_{}", cc), name.clone());
        }

        let mut apps_map = HashMap::new();
        for (cc, name) in applications {
            apps_map.insert(format!("cc_{}", cc), name.clone());
        }

        let mut mute_map = HashMap::new();
        for (button_cc, fader_cc) in mute_buttons {
            mute_map.insert(format!("cc_{}", button_cc), *fader_cc);
        }

        Config {
            midi_controls: MidiControlsConfig {
                sinks: sinks_map,
                applications: apps_map,
                mute_buttons: mute_map,
            },
            audio: AudioConfig {
                use_pipewire: Some(use_pipewire),
                default_sink: Some(default_sink.to_string()),
                volume_curve: Some(volume_curve.to_string()),
                debounce_ms: Some(debounce_ms),
                applications_sink_search: Some(applications_sink_search),
            },
            ui: UiConfig {
                window_width: Some(window_width),
                window_height: Some(window_height),
                theme: Some(theme.to_string()),
                show_console: Some(show_console),
                max_console_lines: Some(max_console_lines),
                show_cc_assignments: Some(show_cc_assignments),
                show_device_health: Some(show_device_health),
                show_graph: Some(show_graph),
                show_spectrum: Some(show_spectrum),
                spectrum_stereo_mode: Some(spectrum_stereo_mode),
                spectrum_show_waterfall: Some(spectrum_show_waterfall),
                spectrum_show_labels: Some(spectrum_show_labels),
                spectrum_color_palette: Some(spectrum_color_palette.to_string()),
                spectrum_sink_name: Some(spectrum_sink_name.to_string()),
                enable_tray: Some(enable_tray),
                close_to_tray: Some(close_to_tray),
                start_minimized: Some(start_minimized),
            },
            logging: LoggingConfig {
                enabled: Some(logging_enabled),
                log_level: Some(log_level.to_string()),
                timestamps: Some(timestamps),
                log_fader_events: Some(log_fader_events),
                log_device_info: Some(log_device_info),
            },
            presets: presets
                .iter()
                .map(|(name, values)| PresetConfig {
                    name: name.clone(),
                    values: values
                        .iter()
                        .map(|(cc, value)| (format!("cc_{}", cc), *value))
                        .collect(),
                })
                .collect(),
            active_preset,
        }
    }
}
