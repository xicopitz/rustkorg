use crate::config::{parse_cc_key, Config, PresetConfig};
use crate::control::{self, ControlHandle, ControlMapping, SharedFaderState};
use crate::pipewire_control::PipeWireController;
use crate::tray::{AppTray, TrayCommand};
use gpui_kit::{Context, EventEmitter};
use log::{info, warn};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::Ordering;
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};

const DEFAULT_SINK: &str = "master_sink";
/// How often to ask whether PipeWire reported a change. The full query only runs on a
/// change, or when the configured search interval has passed.
const POLL_INTERVAL: Duration = Duration::from_millis(300);

fn control_mapping(config: &Config) -> ControlMapping {
    ControlMapping {
        // Drops mute buttons whose fader isn't mapped.
        mute_button_mapping: config.get_mute_button_mappings(&config.get_cc_mapping()),
        ..control::control_mapping_from_lists(&config.get_sink_labels(), &config.get_app_labels())
    }
}

fn default_sink(config: &Config) -> String {
    config
        .audio
        .default_sink
        .clone()
        .unwrap_or_else(|| DEFAULT_SINK.to_string())
}

pub fn spectrum_sink(config: &Config) -> String {
    config
        .ui
        .spectrum_sink_name
        .clone()
        .unwrap_or_else(|| DEFAULT_SINK.to_string())
}

/// The settings the control thread needs, compared to avoid resending unchanged ones.
#[derive(Clone, PartialEq)]
struct ControlSettings {
    debounce_ms: u32,
    logging: bool,
    fader_events: bool,
    curve: String,
}

impl ControlSettings {
    fn from(config: &Config) -> Self {
        Self {
            debounce_ms: config.audio.debounce_ms.unwrap_or(0),
            logging: config.logging.enabled.unwrap_or(true),
            fader_events: config.logging.log_fader_events.unwrap_or(true),
            curve: config
                .audio
                .volume_curve
                .clone()
                .unwrap_or_else(|| "linear".to_string()),
        }
    }
}

/// Starts MIDI/audio processing. It runs for the life of the process, whether or not a
/// window is open.
pub fn start_backend(config: &Config) -> ControlHandle {
    let settings = ControlSettings::from(config);
    let sinks = config.get_sink_labels();
    let apps = config.get_app_labels();
    if settings.logging {
        info!("Loaded {} MIDI controls", sinks.len() + apps.len());
        for warning in config.collect_validation_warnings(&config.get_cc_mapping()) {
            warn!("{}", warning);
        }
    }

    let default_sink = default_sink(config);
    let probe = PipeWireController::new(&default_sink);
    let level = |volume: Option<u8>| control::percent_to_fader_value(volume.unwrap_or(50));
    let system_fader_values: Vec<u8> = sinks
        .iter()
        .map(|(_, name)| level(probe.get_volume_for_sink(name)))
        .collect();
    let app_fader_values: Vec<u8> = apps
        .iter()
        .map(|(_, name)| level(probe.get_volume_for_app(name)))
        .collect();

    control::start(
        control_mapping(config),
        settings.debounce_ms,
        settings.logging,
        settings.fader_events,
        settings.curve,
        SharedFaderState {
            system_muted: vec![false; sinks.len()],
            system_muted_volume: vec![0; sinks.len()],
            system_fader_values,
            app_muted: vec![false; apps.len()],
            app_muted_volume: vec![0; apps.len()],
            app_fader_values,
        },
        &default_sink,
    )
}

/// Holds, then fades, the highest recent fader position.
#[derive(Clone)]
pub struct Peak {
    value: u8,
    at: Instant,
}

impl Peak {
    const HOLD: f32 = 1.5;
    const DECAY: f32 = 1.0;

    fn new(value: u8) -> Self {
        Self {
            value,
            at: Instant::now(),
        }
    }

    fn update(&mut self, value: u8) {
        if value > self.value || self.at.elapsed().as_secs_f32() > Self::HOLD + Self::DECAY {
            *self = Self::new(value);
        }
    }

    /// Marker position (0-1) and opacity, while it stands above `value`.
    pub fn marker(&self, value: u8) -> Option<(f32, f32)> {
        if self.value <= value {
            return None;
        }
        let fade = ((self.at.elapsed().as_secs_f32() - Self::HOLD) / Self::DECAY).clamp(0.0, 1.0);
        let (peak, current) = (self.value as f32 / 127.0, value as f32 / 127.0);
        Some((peak - (peak - current) * fade, 1.0 - fade))
    }
}

/// One mixer strip: a sink or application driven by one fader CC.
#[derive(Clone)]
pub struct Channel {
    pub is_sink: bool,
    pub cc: u8,
    pub name: String,
    pub value: u8,
    pub muted: bool,
    /// Level to restore on unmute.
    saved: u8,
    pub available: bool,
    pub streams: usize,
    /// False for a mapping added this session until PipeWire tells us its real volume.
    known: bool,
    pub peak: Peak,
}

#[derive(Default)]
pub struct AudioGraph {
    pub sink_names: Vec<String>,
    pub sinks: Vec<(u32, String)>,
    /// (input index, app name, sink index)
    pub streams: Vec<(u32, String, Option<u32>)>,
    /// (software sink, hardware sink)
    pub routes: Vec<(String, String)>,
}

struct Snapshot {
    graph: AudioGraph,
    /// (is_sink, cc, available, streams, volume percent)
    channels: Vec<(bool, u8, bool, usize, Option<u8>)>,
}

/// Runs `pactl` queries, so call it off the UI thread. Takes the lock per query rather than
/// once, so fader moves are not held up behind the whole batch.
fn query_pipewire(
    pipewire: &Mutex<PipeWireController>,
    targets: Vec<(bool, u8, String, bool)>,
    force: bool,
) -> Option<Snapshot> {
    if !pipewire.lock().ok()?.take_availability_changed() && !force {
        return None;
    }
    // One statement each: inside a single struct literal every guard would live to the end
    // of the statement, and the second `lock()` would deadlock.
    let sink_names = pipewire.lock().ok()?.list_sink_names();
    let sinks = pipewire.lock().ok()?.list_sinks_indexed();
    let streams = pipewire.lock().ok()?.list_all_sink_inputs();
    let routes = pipewire.lock().ok()?.list_loopback_routes();
    let graph = AudioGraph {
        sink_names,
        sinks,
        streams,
        routes,
    };
    let mut channels = Vec::new();
    for (is_sink, cc, name, known) in targets {
        let pw = pipewire.lock().ok()?;
        channels.push(if is_sink {
            let volume = pw.get_volume_for_sink(&name);
            (true, cc, volume.is_some(), 0, volume)
        } else {
            let (available, streams) = pw.get_app_availability_and_count(&name);
            let volume = (available && !known)
                .then(|| pw.get_volume_for_app(&name))
                .flatten();
            (false, cc, available, streams, volume)
        });
    }
    Some(Snapshot { graph, channels })
}

#[derive(Default, Clone, PartialEq)]
pub struct Health {
    pub midi_in: bool,
    pub midi_out: bool,
    pub midi_reconnects: u32,
    pub audio_failures: u64,
    pub last_error: Option<String>,
}

/// A result to show the user as a notification.
pub enum Notice {
    Success(String),
    Info(String),
    Error(String),
}

/// Everything the UI shows and edits. Lives as long as the process, so closing the window
/// to the tray loses nothing.
pub struct AppState {
    pub control: ControlHandle,
    pub tray: Option<ksni::Handle<AppTray>>,
    /// The live configuration. Edits take effect at once; `dirty` means not yet on disk.
    pub config: Config,
    config_path: String,
    pub dirty: bool,
    pub channels: Vec<Channel>,
    pub graph: AudioGraph,
    pub health: Health,
    pub console: VecDeque<(chrono::DateTime<chrono::Local>, String)>,
    sent: ControlSettings,
    theme: String,
    polling: bool,
    last_poll: Instant,
    last_query: Option<Instant>,
    preset_applied: Instant,
}

impl EventEmitter<Notice> for AppState {}

impl AppState {
    pub fn new(
        control: ControlHandle,
        tray: Option<ksni::Handle<AppTray>>,
        config: Config,
        config_path: String,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            sent: ControlSettings::from(&config),
            theme: String::new(),
            control,
            tray,
            config,
            config_path,
            dirty: false,
            channels: Vec::new(),
            graph: AudioGraph::default(),
            health: Health::default(),
            console: VecDeque::new(),
            polling: false,
            last_poll: Instant::now(),
            last_query: None,
            preset_applied: Instant::now(),
        };
        this.rebuild_channels();
        this.apply_config(cx);
        this.log(format!("Loaded {} CC mappings", this.channels.len()));
        this
    }

    pub fn log(&mut self, message: String) {
        if !self.config.logging.enabled.unwrap_or(true) {
            return;
        }
        self.console.push_back((chrono::Local::now(), message));
        let max = self.config.ui.max_console_lines.unwrap_or(1000);
        while self.console.len() > max {
            self.console.pop_front();
        }
    }

    pub fn close_to_tray(&self) -> bool {
        self.tray.is_some() && self.config.ui.close_to_tray.unwrap_or(false)
    }

    // ---- channels ----

    /// Rebuilds the strips from the config, keeping each existing fader's level by CC.
    fn rebuild_channels(&mut self) {
        let old: HashMap<(bool, u8), Channel> = self
            .channels
            .drain(..)
            .map(|channel| ((channel.is_sink, channel.cc), channel))
            .collect();
        let first_build = old.is_empty();
        let shared = self.control.shared_fader.lock().ok().map(|s| s.clone());

        for (is_sink, labels) in [
            (true, self.config.get_sink_labels()),
            (false, self.config.get_app_labels()),
        ] {
            for (idx, (cc, name)) in labels.into_iter().enumerate() {
                let channel = match old.get(&(is_sink, cc)) {
                    Some(channel) if channel.name == name => channel.clone(),
                    _ => {
                        let at_start = shared.as_ref().filter(|_| first_build).and_then(|s| {
                            let (values, muted, saved) = if is_sink {
                                (
                                    &s.system_fader_values,
                                    &s.system_muted,
                                    &s.system_muted_volume,
                                )
                            } else {
                                (&s.app_fader_values, &s.app_muted, &s.app_muted_volume)
                            };
                            Some((*values.get(idx)?, *muted.get(idx)?, *saved.get(idx)?))
                        });
                        let (value, muted, saved) = at_start.unwrap_or_default();
                        Channel {
                            is_sink,
                            cc,
                            name,
                            value,
                            muted,
                            saved,
                            available: true,
                            streams: 0,
                            known: at_start.is_some(),
                            peak: Peak::new(value),
                        }
                    }
                };
                self.channels.push(channel);
            }
        }
    }

    /// Writes the strips' levels to the state shared with the control thread.
    fn share_channels(&self) {
        let Ok(mut shared) = self.control.shared_fader.lock() else {
            return;
        };
        let (sinks, apps): (Vec<_>, Vec<_>) = self.channels.iter().partition(|c| c.is_sink);
        shared.system_fader_values = sinks.iter().map(|c| c.value).collect();
        shared.system_muted = sinks.iter().map(|c| c.muted).collect();
        shared.system_muted_volume = sinks.iter().map(|c| c.saved).collect();
        shared.app_fader_values = apps.iter().map(|c| c.value).collect();
        shared.app_muted = apps.iter().map(|c| c.muted).collect();
        shared.app_muted_volume = apps.iter().map(|c| c.saved).collect();
    }

    /// Applies edits to the CC mappings.
    pub fn remap(&mut self, cx: &mut Context<Self>) {
        self.rebuild_channels();
        self.share_channels();
        self.control
            .send_update_mapping(control_mapping(&self.config));
        self.last_query = None;
        cx.notify();
    }

    /// Strips of one kind in display order, hidden ones included.
    pub fn ordered(&self, is_sink: bool) -> Vec<&Channel> {
        let order = &self.config.ui.fader_order;
        let mut channels: Vec<_> = self
            .channels
            .iter()
            .filter(|c| c.is_sink == is_sink)
            .collect();
        channels.sort_by_key(|c| {
            order
                .iter()
                .position(|cc| *cc == c.cc)
                .unwrap_or(usize::MAX)
        });
        channels
    }

    pub fn is_hidden(&self, cc: u8) -> bool {
        self.config.ui.hidden_faders.contains(&cc)
    }

    /// Moves a strip one place earlier or later among those of its kind.
    pub fn move_channel(&mut self, is_sink: bool, cc: u8, later: bool, cx: &mut Context<Self>) {
        let ccs = |kind| -> Vec<u8> { self.ordered(kind).iter().map(|c| c.cc).collect() };
        let (mut group, others) = (ccs(is_sink), ccs(!is_sink));
        let Some(from) = group.iter().position(|c| *c == cc) else {
            return;
        };
        let to = if later {
            from + 1
        } else {
            from.wrapping_sub(1)
        };
        if to >= group.len() {
            return;
        }
        group.swap(from, to);
        group.extend(others);
        self.edit(cx, |config| config.ui.fader_order = group);
    }

    pub fn set_level(&mut self, cc: u8, value: u8) {
        if let Some(channel) = self.channels.iter_mut().find(|c| c.cc == cc) {
            channel.value = value;
            self.control.send_slider_changed(channel.is_sink, cc, value);
        }
    }

    // ---- config ----

    /// Changes the config, applies it to the running app and marks it unsaved.
    pub fn edit(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Config)) {
        change(&mut self.config);
        self.dirty = true;
        self.apply_config(cx);
        cx.notify();
    }

    fn apply_config(&mut self, cx: &mut Context<Self>) {
        let settings = ControlSettings::from(&self.config);
        if settings != self.sent {
            self.control.send_update_settings(
                settings.debounce_ms,
                settings.logging,
                settings.fader_events,
                settings.curve.clone(),
            );
            self.sent = settings;
        }

        let level = self.config.logging.log_level.as_deref().unwrap_or("info");
        log::set_max_level(if self.config.logging.enabled.unwrap_or(true) {
            level.parse().unwrap_or(log::LevelFilter::Info)
        } else {
            log::LevelFilter::Off
        });

        let theme = self.config.ui.theme.clone().unwrap_or_default();
        if theme != self.theme || self.theme.is_empty() {
            crate::panels::theme::apply(&theme, cx);
            self.theme = theme;
        }
    }

    pub fn save(&mut self, cx: &mut Context<Self>) -> bool {
        let notice = match self.config.save_to_file(&self.config_path) {
            Ok(()) => {
                self.dirty = false;
                self.log("Settings saved".to_string());
                let warnings = self
                    .config
                    .collect_validation_warnings(&self.config.get_cc_mapping());
                for warning in warnings {
                    self.log(format!("Warning: {warning}"));
                }
                Notice::Success("Settings saved".to_string())
            }
            Err(e) => {
                warn!("Failed to save settings: {e:#}");
                self.log(format!("Error saving settings: {e:#}"));
                Notice::Error(format!("Couldn't save settings: {e:#}"))
            }
        };
        cx.emit(notice);
        cx.notify();
        !self.dirty
    }

    pub fn config_path(&self) -> &str {
        &self.config_path
    }

    // ---- presets ----

    pub fn save_preset(&mut self, name: &str, cx: &mut Context<Self>) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Enter a name".to_string());
        }
        if self.config.presets.iter().any(|p| p.name == name) {
            return Err(format!("A preset named '{name}' already exists"));
        }
        if self.channels.is_empty() {
            return Err("No mapped faders to save".to_string());
        }
        let values = self
            .channels
            .iter()
            .map(|c| (format!("cc_{}", c.cc), c.value))
            .collect();
        let name = name.to_string();
        self.edit(cx, |config| {
            config.presets.push(PresetConfig { name, values })
        });
        Ok(())
    }

    /// Recalls a preset's levels, leaving mutes alone, and saves it as the active one.
    pub fn apply_preset(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(preset) = self.config.presets.iter().find(|p| p.name == name) else {
            return;
        };
        let values = preset
            .values
            .iter()
            .filter_map(|(key, value)| Some((parse_cc_key(key)?, *value)))
            .collect();
        self.control.send_apply_preset(values);
        self.config.active_preset = Some(name.to_string());
        self.preset_applied = Instant::now();
        self.save(cx);
    }

    /// Clears the active preset once a fader no longer matches it.
    fn check_active_preset(&mut self) -> bool {
        // Give the control thread time to move the faders first.
        if self.preset_applied.elapsed() < Duration::from_millis(300) {
            return false;
        }
        let Some(active) = &self.config.active_preset else {
            return false;
        };
        let matches = self
            .config
            .presets
            .iter()
            .find(|p| &p.name == active)
            .is_some_and(|preset| {
                preset.values.iter().all(|(key, value)| {
                    self.channels
                        .iter()
                        .any(|c| Some(c.cc) == parse_cc_key(key) && c.value == *value)
                })
            });
        if !matches {
            self.config.active_preset = None;
        }
        !matches
    }

    // ---- auto-assign ----

    /// Maps every app currently playing audio to a free CC.
    pub fn auto_assign(&mut self, cx: &mut Context<Self>) {
        let pipewire = self.control.pipewire.clone();
        let names = cx.background_executor().spawn(async move {
            pipewire
                .lock()
                .map(|pw| pw.list_active_application_names())
                .unwrap_or_default()
        });
        cx.spawn(async move |this, cx| {
            let names = names.await;
            this.update(cx, |this, cx| this.assign_apps(names, cx)).ok();
        })
        .detach();
    }

    fn assign_apps(&mut self, names: Vec<String>, cx: &mut Context<Self>) {
        if names.is_empty() {
            cx.emit(Notice::Info("No apps are playing audio".to_string()));
            return;
        }
        let used = self.config.used_ccs();
        let mapped = self.config.get_app_labels();
        let added: Vec<(u8, String)> = (16u8..=63)
            .filter(|cc| !used.contains(cc))
            .zip(names.into_iter().filter(|name| {
                !mapped
                    .iter()
                    .any(|(_, known)| known.eq_ignore_ascii_case(name))
            }))
            .collect();
        if added.is_empty() {
            cx.emit(Notice::Info(
                "Every playing app is already mapped, or no CC is free".to_string(),
            ));
            return;
        }
        for (cc, name) in &added {
            self.log(format!("Mapped '{name}' to CC{cc}"));
        }
        cx.emit(Notice::Success(format!("Mapped {} app(s)", added.len())));
        self.edit(cx, |config| {
            for (cc, name) in added {
                config
                    .midi_controls
                    .applications
                    .insert(format!("cc_{cc}"), name);
            }
        });
        self.remap(cx);
    }

    // ---- refresh ----

    /// Pulls the latest state from the control thread. Called regularly while a window is
    /// open; notifies only if something visible changed.
    pub fn tick(&mut self, cx: &mut Context<Self>) {
        let mut changed = false;

        if let Ok(shared) = self.control.shared_fader.lock() {
            let sinks = self.channels.iter().filter(|c| c.is_sink).count();
            // Lengths differ only while a mapping change is on its way.
            if shared.system_fader_values.len() == sinks
                && shared.app_fader_values.len() == self.channels.len() - sinks
            {
                let values = shared
                    .system_fader_values
                    .iter()
                    .chain(&shared.app_fader_values);
                let muted = shared.system_muted.iter().chain(&shared.app_muted);
                let saved = shared
                    .system_muted_volume
                    .iter()
                    .chain(&shared.app_muted_volume);
                for (channel, ((&value, &muted), &saved)) in
                    self.channels.iter_mut().zip(values.zip(muted).zip(saved))
                {
                    changed |= channel.value != value || channel.muted != muted;
                    (channel.value, channel.muted, channel.saved) = (value, muted, saved);
                }
            }
        }
        for channel in &mut self.channels {
            // Fading peak markers need redrawing, including the frame that removes them.
            changed |= channel.peak.marker(channel.value).is_some();
            channel.peak.update(channel.value);
        }
        changed |= self.check_active_preset();

        for message in self.control.drain_console_log() {
            self.log(message);
            changed = true;
        }

        let health = Health {
            midi_in: self.control.midi_connected.load(Ordering::Relaxed),
            midi_out: self.control.midi_output_connected.load(Ordering::Relaxed),
            midi_reconnects: self.control.midi_reconnect_count.load(Ordering::Relaxed),
            audio_failures: self.control.audio_failure_count.load(Ordering::Relaxed),
            last_error: self
                .control
                .last_runtime_error
                .lock()
                .ok()
                .and_then(|error| error.clone()),
        };
        if health != self.health {
            self.health = health;
            changed = true;
        }

        self.poll_pipewire(cx);
        if changed {
            cx.notify();
        }
    }

    fn poll_pipewire(&mut self, cx: &mut Context<Self>) {
        if self.polling || (self.last_query.is_some() && self.last_poll.elapsed() < POLL_INTERVAL) {
            return;
        }
        let interval =
            Duration::from_secs(self.config.audio.applications_sink_search.unwrap_or(10));
        let force = self.last_query.is_none_or(|at| at.elapsed() >= interval);
        if force {
            self.last_query = Some(Instant::now());
        }
        self.polling = true;

        let pipewire = self.control.pipewire.clone();
        let targets = self
            .channels
            .iter()
            .map(|c| (c.is_sink, c.cc, c.name.clone(), c.known))
            .collect();
        let query = cx
            .background_executor()
            .spawn(async move { query_pipewire(&pipewire, targets, force) });
        cx.spawn(async move |this, cx| {
            let snapshot = query.await;
            this.update(cx, |this, cx| {
                this.polling = false;
                this.last_poll = Instant::now();
                if let Some(snapshot) = snapshot {
                    this.apply_snapshot(snapshot);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn apply_snapshot(&mut self, snapshot: Snapshot) {
        self.graph = snapshot.graph;
        let mut learned = false;
        for (is_sink, cc, available, streams, volume) in snapshot.channels {
            let Some(channel) = self
                .channels
                .iter_mut()
                .find(|c| c.is_sink == is_sink && c.cc == cc)
            else {
                continue;
            };
            channel.available = available;
            channel.streams = streams;
            if let (false, Some(volume)) = (channel.known, volume) {
                channel.value = control::percent_to_fader_value(volume);
                channel.known = true;
                learned = true;
            }
        }
        if learned {
            self.share_channels();
        }
    }
}

pub type TrayReceiver = mpsc::Receiver<TrayCommand>;

pub fn start_tray(config: &Config) -> Option<(ksni::Handle<AppTray>, TrayReceiver)> {
    if !config.ui.enable_tray.unwrap_or(false) {
        return None;
    }
    let tray = crate::tray::init_tray(false);
    if tray.is_none() {
        warn!("System tray unavailable");
    }
    tray
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{mpsc, Arc};

    #[test]
    fn pipewire_query_finishes_and_releases_the_lock() {
        let pipewire = Arc::new(Mutex::new(PipeWireController::new("no_such_sink")));
        let (done, finished) = mpsc::channel();
        let shared = pipewire.clone();
        std::thread::spawn(move || {
            let targets = vec![(true, 0, "no_such_sink".to_string(), false)];
            let _ = done.send(query_pipewire(&shared, targets, true).is_some());
        });
        // Works without pactl too: every query then just comes back empty.
        assert_eq!(finished.recv_timeout(Duration::from_secs(20)), Ok(true));
        assert!(pipewire.try_lock().is_ok());
    }
}
