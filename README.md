<div align="center">

<img src="assets/logo.png" width="96" alt="">

# nanoKontrol2 Volume Controller

**Physical faders for your Linux desktop.**
Control PipeWire sinks and individual apps from a Korg nanoKONTROL2.

[![CI](https://github.com/xicopitz/rustkorg/actions/workflows/ci.yml/badge.svg)](https://github.com/xicopitz/rustkorg/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

<img src="images/mixer.png" width="820" alt="Mixer page: a stereo spectrum above channel strips for two sinks and three apps">

</div>

## Features

- **One fader per sink or app.** An app's fader moves all its streams together, such as every Firefox tab.
- **Mute from either side.** Use the controller's buttons or the screen; the button LEDs follow.
- **Volume presets.** Save the current levels and recall them later.
- **Live spectrum.** Stereo bars with peak hold, plus an optional waterfall.
- **Routing view.** See which app plays into which sink and output.
- **Runs in the tray.** The controller keeps working with the window closed.

## Install

You need Linux with PipeWire and its PulseAudio service (`pactl`), and [Rust](https://rustup.rs) 1.100 or later.

### Just the app

On Debian or Ubuntu:

```bash
sudo apt install pkg-config libpulse-dev libudev-dev libasound2-dev libdbus-1-dev \
  libfontconfig-dev libwayland-dev libxkbcommon-x11-dev libx11-xcb-dev
git clone https://github.com/xicopitz/rustkorg.git
cd rustkorg
cargo run --release
```

### Full setup

```bash
./setup.sh             # install or update
./setup.sh uninstall
```

This installs missing build packages, the app and its launcher. It also sets up services that create the virtual sinks at login and restart PipeWire after sleep.

> [!WARNING]
> The full setup is written for one machine. [`sinks.sh`](sinks.sh) names a specific Sound Blaster Z card, changes its mixer settings and sets the default output and microphone. [`custom-audio.service`](systemd/custom-audio.service) expects the repository at `~/personal/rustkorg`. Edit both before running it.

## Getting started

1. Plug in the nanoKONTROL2 and start the app. The status bar shows **Controller connected**.
2. Open **Settings › Mappings** and give each fader a sink or app name. **Auto-assign** gives every app that is playing a free control.
3. Changes work right away. Press **Save** to keep them.

**App fader says "offline"?** No stream that is playing matches its name. Start playback, then compare the name with the one on the Routing page, or use **Auto-assign**. Part of the name is enough, and upper or lower case doesn't matter.

### Controller numbers

Each control sends a CC number, which is what you map. **Settings › Mappings › Show layout** opens this picture in the app.

<img src="assets/korg_detailed.png" width="576" alt="nanoKONTROL2 with the CC number of every control">

| Control | CC, left to right |
|---|---|
| Faders | 0–7 |
| Knobs | 16–23 |
| S buttons | 32–39 |
| M buttons | 48–55 |
| R buttons | 64–71 |

## Screenshots

| Routing | Settings |
|---|---|
| ![Routing page: apps linked to sinks and hardware](images/routing.png) | ![Settings page: fader mappings](images/settings.png) |

Five themes are included: the default above and these four.

| Midnight | Ocean |
|---|---|
| ![Midnight theme](images/theme-midnight.png) | ![Ocean theme](images/theme-ocean.png) |
| **Sunset** | **Light** |
| ![Sunset theme](images/theme-sunset.png) | ![Light theme](images/theme-light.png) |

## Configuration

Everything can be changed in Settings. The file behind it is `~/.bin/audio/nanokontrol2/config.toml`:

```toml
[midi_controls.sinks]
cc_0 = "master_sink"
cc_1 = "comms_sink"

[midi_controls.applications]
cc_16 = "firefox"

[midi_controls.mute_buttons]
cc_48 = 0                    # button CC 48 mutes fader CC 0

[audio]
volume_curve = "linear"
debounce_ms = 10
```

| `volume_curve` | Behaviour |
|---|---|
| `linear` | Volume matches the fader position |
| `logarithmic` | Finer control at low volume |
| `soft-takeover` | The fader takes effect once it reaches the current volume, so there are no jumps |
| `inertia` | Smooths out fast moves |

## Development

```bash
cargo test
# Also render every page offscreen; needs a GPU or Mesa's software Vulkan
SCREENSHOT_DIR=/tmp cargo test -- --ignored --test-threads=1
```

The images above come from that second command and use sample data. [`architecture.md`](architecture.md) explains how the code fits together.

Built with [GPUI Kit](https://crates.io/crates/gpui-kit), [midir](https://crates.io/crates/midir) and [RustFFT](https://crates.io/crates/rustfft).

## License

[MIT](LICENSE)
