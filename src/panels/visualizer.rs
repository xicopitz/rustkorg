use crate::app::AppState;
use crate::spectrum::{
    frequency_to_note, get_band_frequency, SpectrumAnalyzer, SpectrumData, NUM_BANDS,
};
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::*;
use gpui_kit::{
    canvas, div, fill, point, px, size, Bounds, Context, Entity, Hsla, IntoElement, Pixels, Render,
    Rgba, Window,
};
use std::time::Instant;

pub const DEFAULT_ATTACK: f32 = 26.0;
pub const DEFAULT_RELEASE: f32 = 9.0;

/// Maximum waterfall history (rows)
pub const WATERFALL_HISTORY: usize = 128;

/// Smooth display state for the visualizer (stored in UI to persist between frames)
#[derive(Clone)]
pub struct VisualizerState {
    pub display_bands: [f32; NUM_BANDS],
    pub display_peaks: [f32; NUM_BANDS],
    pub display_bands_right: [f32; NUM_BANDS],
    pub display_peaks_right: [f32; NUM_BANDS],
    /// Waterfall history (circular buffer): each row contains band magnitudes
    pub waterfall_history: Vec<[f32; NUM_BANDS]>,
    pub waterfall_pos: usize,
}

impl Default for VisualizerState {
    fn default() -> Self {
        Self {
            display_bands: [0.0; NUM_BANDS],
            display_peaks: [0.0; NUM_BANDS],
            display_bands_right: [0.0; NUM_BANDS],
            display_peaks_right: [0.0; NUM_BANDS],
            waterfall_history: vec![[0.0; NUM_BANDS]; WATERFALL_HISTORY],
            waterfall_pos: 0,
        }
    }
}

impl VisualizerState {
    /// Smoothly interpolate towards target values
    pub fn update(
        &mut self,
        target: &SpectrumData,
        dt: f32,
        attack_speed: f32,
        release_speed: f32,
    ) {
        // Exponential mapping makes control changes more perceptible across the range.
        let attack = (1.0 - (-attack_speed * dt).exp()).clamp(0.0, 1.0);
        let release = (1.0 - (-release_speed * dt).exp()).clamp(0.0, 1.0);
        let peak_release = (1.0 - (-(release_speed * 0.35) * dt).exp()).clamp(0.0, 1.0);

        for i in 0..NUM_BANDS {
            self.display_bands[i] = if target.bands[i] > self.display_bands[i] {
                lerp(self.display_bands[i], target.bands[i], attack)
            } else {
                lerp(self.display_bands[i], target.bands[i], release)
            };
            self.display_bands_right[i] = if target.bands_right[i] > self.display_bands_right[i] {
                lerp(self.display_bands_right[i], target.bands_right[i], attack)
            } else {
                lerp(self.display_bands_right[i], target.bands_right[i], release)
            };

            // Peaks: instant attack, slow decay
            if target.peaks[i] > self.display_peaks[i] {
                self.display_peaks[i] = target.peaks[i];
            } else {
                self.display_peaks[i] = lerp(self.display_peaks[i], target.peaks[i], peak_release);
            }

            if target.peaks_right[i] > self.display_peaks_right[i] {
                self.display_peaks_right[i] = target.peaks_right[i];
            } else {
                self.display_peaks_right[i] = lerp(
                    self.display_peaks_right[i],
                    target.peaks_right[i],
                    peak_release,
                );
            }
        }

        // Update waterfall history with combined stereo data (average both channels)
        let mut combined = [0.0f32; NUM_BANDS];
        for i in 0..NUM_BANDS {
            combined[i] = (target.bands[i] + target.bands_right[i]) * 0.5;
        }

        self.waterfall_history[self.waterfall_pos] = combined;
        self.waterfall_pos = (self.waterfall_pos + 1) % WATERFALL_HISTORY;
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

/// Colour stops (position across the bands, RGB) and the brightness of a silent bar.
type Gradient = (f32, &'static [(f32, [f32; 3])]);

pub const PALETTES: [&str; 7] = [
    "classic", "neon", "ocean", "fire", "sunset", "forest", "mono",
];

fn gradient(palette: &str) -> Gradient {
    match palette {
        "classic" => (
            0.5,
            &[
                (0.0, [60., 120., 220.]),
                (0.33, [80., 200., 220.]),
                (0.66, [100., 220., 150.]),
                (1.0, [220., 180., 80.]),
            ],
        ),
        "ocean" => (
            0.45,
            &[
                (0.0, [30., 90., 165.]),
                (0.5, [40., 175., 225.]),
                (1.0, [120., 210., 200.]),
            ],
        ),
        "fire" => (
            0.5,
            &[
                (0.0, [210., 40., 25.]),
                (0.4, [240., 95., 30.]),
                (0.75, [255., 165., 45.]),
                (1.0, [255., 220., 120.]),
            ],
        ),
        "sunset" => (
            0.45,
            &[
                (0.0, [105., 65., 180.]),
                (0.5, [215., 95., 140.]),
                (1.0, [255., 190., 95.]),
            ],
        ),
        "forest" => (
            0.45,
            &[
                (0.0, [35., 120., 70.]),
                (0.5, [55., 180., 95.]),
                (1.0, [185., 230., 120.]),
            ],
        ),
        "mono" => (
            0.35,
            &[(0.0, [255., 255., 255.]), (1.0, [255., 255., 255.])],
        ),
        // "neon", and the fallback for unknown names.
        _ => (
            0.42,
            &[
                (0.0, [125., 80., 235.]),
                (0.34, [235., 85., 185.]),
                (0.68, [255., 175., 70.]),
                (1.0, [175., 235., 90.]),
            ],
        ),
    }
}

fn bar_color((floor, stops): Gradient, band: usize, value: f32) -> Rgba {
    let t = band as f32 / NUM_BANDS as f32;
    let next = stops
        .iter()
        .position(|(at, _)| *at > t)
        .unwrap_or(stops.len() - 1);
    let ((t0, from), (t1, to)) = (stops[next - 1], stops[next]);
    let mix = (t - t0) / (t1 - t0);
    let brightness = (floor + (1.0 - floor) * value.clamp(0.0, 1.0)) / 255.0;
    let channel = |i: usize| lerp(from[i], to[i], mix) * brightness;
    Rgba {
        r: channel(0),
        g: channel(1),
        b: channel(2),
        a: 1.0,
    }
}

pub struct SpectrumView {
    app: Entity<AppState>,
    analyzer: SpectrumAnalyzer,
    /// The sink being captured, while capture runs.
    capturing: Option<String>,
    display: VisualizerState,
    last_frame: Instant,
}

impl SpectrumView {
    pub fn new(app: Entity<AppState>) -> Self {
        Self {
            app,
            analyzer: SpectrumAnalyzer::new(),
            capturing: None,
            display: VisualizerState::default(),
            last_frame: Instant::now(),
        }
    }

    /// Advances the animation. Capture follows the settings; it stops with this view.
    pub fn tick(&mut self, cx: &mut Context<Self>) {
        let config = &self.app.read(cx).config;
        let shown = config.ui.show_spectrum.unwrap_or(true);
        let wanted = shown.then(|| crate::app::spectrum_sink(config));
        let attack = config.ui.spectrum_attack.unwrap_or(DEFAULT_ATTACK);
        let release = config.ui.spectrum_release.unwrap_or(DEFAULT_RELEASE);
        if wanted != self.capturing {
            match &wanted {
                Some(sink) => self.analyzer.start(sink),
                None => self.analyzer.stop(),
            }
            self.capturing = wanted;
        }
        if shown {
            // Capped so returning from another page doesn't jump.
            let dt = self.last_frame.elapsed().as_secs_f32().min(0.1);
            self.last_frame = Instant::now();
            self.display
                .update(&self.analyzer.get_data(), dt, attack, release);
            cx.notify();
        }
    }

    /// A made-up but music-like signal: a beat in the bass, wandering mids, fading highs.
    #[cfg(test)]
    pub fn show_sample(&mut self) {
        for row in 0..WATERFALL_HISTORY {
            let t = row as f32;
            let beat = (-(t % 16.0) / 6.0).exp();
            let mut data = SpectrumData::default();
            for i in 0..NUM_BANDS {
                let x = i as f32;
                let bass = beat * (-(x - 3.0).powi(2) / 14.0).exp() * 0.5;
                let ripple = |pan: f32| 0.17 * (x * 1.3 + t * 0.11 + pan).sin() * (x * 0.37).cos();
                let level = 0.62 - x / NUM_BANDS as f32 * 0.42 + bass;
                let (left, right) = (level + ripple(0.0), level * 0.94 + ripple(0.7));
                (data.bands[i], data.peaks[i]) = (left, left + 0.05);
                (data.bands_right[i], data.peaks_right[i]) = (right, right + 0.05);
            }
            self.display.update(&data, 0.03, 20.0, 9.0);
        }
    }
}

impl Render for SpectrumView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = &self.app.read(cx).config.ui;
        let stereo = ui.spectrum_stereo_mode.unwrap_or(false);
        let waterfall = ui.spectrum_show_waterfall.unwrap_or(false);
        let labels = ui.spectrum_show_labels.unwrap_or(true);
        let colors = gradient(ui.spectrum_color_palette.as_deref().unwrap_or("neon"));
        let display = self.display.clone();
        let theme = cx.theme();
        let (grid, peak) = (theme.border.opacity(0.5), theme.foreground.opacity(0.7));

        div()
            .flex_none()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.group_box)
            .flex()
            .flex_col()
            .gap_1()
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        paint_bars(bounds, &display, stereo, colors, grid, peak, window)
                    },
                )
                .w_full()
                .h(px(110.)),
            )
            .when(labels, |this| {
                this.child(
                    div()
                        .flex()
                        .text_size(px(10.))
                        .text_color(theme.muted_foreground)
                        .children(
                            (0..NUM_BANDS)
                                .step_by(4)
                                // One equal cell per four bands keeps each label under its bar.
                                .map(|band| {
                                    div()
                                        .flex_1()
                                        .child(frequency_to_note(get_band_frequency(band)))
                                }),
                        ),
                )
            })
            .when(waterfall, |this| {
                let display = self.display.clone();
                this.child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            paint_waterfall(bounds, &display, colors, window)
                        },
                    )
                    .w_full()
                    .h(px(48.)),
                )
            })
    }
}

fn paint_bars(
    bounds: Bounds<Pixels>,
    display: &VisualizerState,
    stereo: bool,
    colors: Gradient,
    grid: Hsla,
    peak: Hsla,
    window: &mut Window,
) {
    for i in 1..4 {
        let y = bounds.top() + bounds.size.height * (i as f32 / 4.0);
        let line = Bounds::new(point(bounds.left(), y), size(bounds.size.width, px(1.)));
        window.paint_quad(fill(line, grid));
    }

    let band_width = bounds.size.width / NUM_BANDS as f32;
    let left = (&display.display_bands, &display.display_peaks);
    let right = (&display.display_bands_right, &display.display_peaks_right);
    let sides: &[_] = if stereo { &[left, right] } else { &[left] };
    let width = (band_width - px(2.)) / sides.len() as f32;
    for band in 0..NUM_BANDS {
        for (side, (values, peaks)) in sides.iter().enumerate() {
            let x = bounds.left() + band_width * band as f32 + width * side as f32;
            let value = values[band].clamp(0.0, 1.0);
            let height = bounds.size.height * value;
            let bar = Bounds::new(point(x, bounds.bottom() - height), size(width, height));
            window.paint_quad(fill(bar, bar_color(colors, band, value)).corner_radii(px(2.)));
            if peaks[band] > 0.01 {
                let y = bounds.bottom() - bounds.size.height * peaks[band].clamp(0.0, 1.0);
                window.paint_quad(fill(Bounds::new(point(x, y), size(width, px(2.))), peak));
            }
        }
    }
}

fn paint_waterfall(
    bounds: Bounds<Pixels>,
    display: &VisualizerState,
    colors: Gradient,
    window: &mut Window,
) {
    let band_width = bounds.size.width / NUM_BANDS as f32;
    let row_height = bounds.size.height / WATERFALL_HISTORY as f32;
    for row in 0..WATERFALL_HISTORY {
        // Newest at the top, just under the bars.
        let history = (display.waterfall_pos + WATERFALL_HISTORY - 1 - row) % WATERFALL_HISTORY;
        for band in 0..NUM_BANDS {
            let cell = Bounds::new(
                point(
                    bounds.left() + band_width * band as f32,
                    bounds.top() + row_height * row as f32,
                ),
                size(band_width - px(2.), row_height),
            );
            let value = display.waterfall_history[history][band];
            window.paint_quad(fill(cell, bar_color(colors, band, value)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_palette_colours_every_band() {
        for palette in PALETTES {
            for band in 0..NUM_BANDS {
                let quiet = bar_color(gradient(palette), band, 0.0);
                let loud = bar_color(gradient(palette), band, 1.0);
                assert!(loud.r + loud.g + loud.b > quiet.r + quiet.g + quiet.b);
                assert!(loud.r <= 1.0 && loud.g <= 1.0 && loud.b <= 1.0);
            }
        }
    }
}
