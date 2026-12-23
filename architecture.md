# Architecture

nanoKontrol2 Volume Controller maps the faders and buttons of a Korg nanoKONTROL2 to PipeWire volumes. This document is for people changing the code; the [README](README.md) covers installing and using it.

Two ideas shape the design:

1. **The hardware must work without a window.** MIDI and audio run on their own threads. The window can close to the tray and reopen without touching them.
2. **The UI thread never waits for `pactl`.** Every audio command and query runs somewhere else.

## Overview

```mermaid
flowchart TB
    device(["nanoKONTROL2"])
    pw(["PipeWire, through pactl"])

    subgraph ui["Main thread, GPUI"]
        views["Shell and pages<br/>ui.rs, panels/"]
        state["AppState<br/>app.rs"]
        views -- edits --> state
        state -- renders --> views
    end

    subgraph backend["Background threads"]
        midi["MIDI listener<br/>midi.rs"]
        control["Control thread<br/>control.rs"]
        worker["Audio worker<br/>control.rs"]
        spectrum["Spectrum analyser<br/>spectrum.rs"]
    end

    device -- CC messages --> midi --> control
    control -- button LEDs --> device
    state -- UiInputEvent --> control
    control -- SharedFaderState --> state
    control -- volume changes --> worker --> pw
    pw -- streams and sinks --> state
    pw -- monitor audio --> spectrum --> views
```

## Where things live

| File | Responsibility |
|---|---|
| `main.rs` | Start-up order: config, logging, control thread, tray, then the GPUI app |
| `app.rs` | `AppState`: live config, channels, health, log, presets and PipeWire queries |
| `control.rs` | Control thread and audio worker: debounce, volume curves, mute, CC mapping |
| `midi.rs` | MIDI input with reconnect, and LED output |
| `pipewire_control.rs` | Every volume, stream and sink call to `pactl`, and parsing its output |
| `spectrum.rs` | Audio capture and FFT |
| `config.rs` | Config types, validation, reading and writing TOML |
| `tray.rs` | Tray icon and menu |
| `ui.rs` | Opening and closing the window; `Shell` with title bar, page icons and status bar |
| `ui/tests.rs` | Offscreen tests that click through and render the real window |
| `panels/control.rs` | Mixer page: channel strips and preset picker |
| `panels/visualizer.rs` | Spectrum bars, peak markers, waterfall and colour palettes |
| `panels/graph.rs` | Routing page: apps → sinks → hardware |
| `panels/console.rs` | Console page |
| `panels/settings.rs` | Settings page: Mappings, Presets, Display, Audio, System |
| `panels/theme.rs`, `panels/themes.json` | The five themes; views take colours from `cx.theme()` |

## Threads

| Thread | Lifetime | Job |
|---|---|---|
| Main | Process | GPUI: state, views and tray commands |
| MIDI listener | Process | Reads the controller; looks for it again every 3 s when it is missing |
| MIDI bridge | Process | Forwards MIDI into the control thread's channel, so that thread waits on one channel |
| Control | Process | Handles MIDI and UI events in order |
| Audio worker | Process | Runs the volume commands |
| `pactl subscribe` readers | Process | Note that sinks or streams have changed |
| Tray | Process, if enabled | Serves the tray icon over D-Bus |
| Spectrum analyser | While the window is open and the spectrum is on | Captures audio and runs the FFT |

PipeWire queries for the UI are short tasks on GPUI's background executor.

## How a volume change travels

A hardware fader and an on-screen slider meet in the control thread:

1. The event arrives as a MIDI CC message or a `UiInputEvent`.
2. **MIDI only:** the volume curve is applied, then debounce drops 1% changes that come too soon after the last one. Changes of 2% or more always pass. On-screen sliders skip both.
3. The new level is written to `SharedFaderState`, which the UI reads.
4. The audio worker gets the command. It keeps only the newest value per target, so a fast sweep doesn't queue up dozens of `pactl` calls.

**App faders** set every matching stream, on any sink. A stream matches when its `application.name` or `application.process.binary` contains the configured name, ignoring case, spaces, `-`, `_` and a "Google" prefix.

**Mute** sets the volume to 0 and remembers the previous level; it doesn't use PipeWire's own mute flag. `toggle_mute` serves both the hardware button and the on-screen one, so the LED follows either way.

**Levels are read from PipeWire once,** at start-up or when a target first appears. After that the app's own state counts, so volume changes made in other programs don't move the faders.

## How the UI stays current

`AppState` belongs to the process, not to the window. `Shell` belongs to the window and owns the refresh task, so closing the window stops all UI work.

Each refresh calls `AppState::tick()`, which copies `SharedFaderState` and the health counters and redraws only if something changed. It runs every 16 ms while the spectrum or Routing page is showing, otherwise every 50 ms.

At most every 300 ms, `tick()` also starts a PipeWire query in the background. The query does nothing unless `pactl subscribe` reported a change or `applications_sink_search` seconds (10 by default) have passed.

> [!CAUTION]
> `PipeWireController` sits behind a `Mutex`. Take the lock in a separate statement for each query. Guards created inside one expression, such as a struct literal, all live until the statement ends, so a second `lock()` deadlocks and freezes every volume change. `pipewire_query_finishes_and_releases_the_lock` guards against this.

## Closing, hiding and quitting

GPUI runs with `QuitMode::Explicit`, so closing the last window doesn't end the process. `close()` in `ui.rs` decides:

- **Close to tray on:** remove the window and keep running.
- **Otherwise:** remove the window and quit.

Both paths, and Quit in the tray menu, save unsaved settings first. The app ID must stay `korg-midi-volume`, because it links the window to the icon in the `.desktop` file.

## Configuration

The file is `~/.bin/audio/nanokontrol2/config.toml`:

| Section | Holds |
|---|---|
| `[midi_controls.sinks]` | Fader CC → sink name |
| `[midi_controls.applications]` | Fader CC → app name |
| `[midi_controls.mute_buttons]` | Button CC → fader CC |
| `[audio]` | Volume curve, debounce, search interval |
| `[ui]` | Window, theme, spectrum, tray, fader order and visibility |
| `[logging]` | Log level and what gets logged |
| `[[presets]]` | Named fader levels |

- `AppState.config` is the live copy. `edit()` changes it and marks it unsaved.
- Changes apply at once; **Save** writes them to the file. A renamed mapping waits until you leave the field, so audio isn't routed to a half-typed name. The tray icon setting needs a restart.
- `to_toml_string()` writes the file by hand, with its own comments. Comments you add are lost on the next save, and **a new setting must be added there** or it won't be saved.
- If the file is missing or can't be parsed, the app starts with defaults, and the next save replaces the file.
- `use_pipewire`, `default_sink` and `log_device_info` are still read and written, but don't change what the app does.

## Spectrum

```
Sink monitor → stereo f32 at 44.1 kHz → 512-sample ring buffer, 128-sample hop
  → Hann window → FFT → 32 logarithmic bands, 20 Hz–20 kHz → peak hold
  → SpectrumData → smoothing in VisualizerState → canvas
```

Capture uses the PulseAudio Simple API. Choosing `master_sink` captures the system's default sink, whichever that is.

## Audio setup outside the app

These files are installed by `setup.sh` and are specific to one machine (see the README's warning):

- **`sinks.sh`** creates `master_sink` and `comms_sink`, loops both into the sound card, and sets card levels and defaults.
- **`systemd/custom-audio.service`** runs it at login. The PipeWire drop-ins start it again whenever PipeWire restarts.
- **A sleep hook** restarts PipeWire after the computer wakes.

## Testing

```bash
cargo test                                      # logic
cargo test -- --ignored --test-threads=1        # every page, offscreen; needs a GPU
cargo run --features driver                     # drive the real app; debug builds only
```

With the `driver` feature and `GPUI_KIT_DRIVER=stdin`, the app reads commands such as `click label:"Settings"` from standard input. The offscreen tests don't touch PipeWire or MIDI, so check volume changes in the real app too.

## Main dependencies

| Crate | Used for |
|---|---|
| `gpui-kit` | GPUI and its component library |
| `midir` | MIDI input and output |
| `ksni` | Tray icon |
| `rustfft` | Spectrum FFT |
| `libpulse-binding`, `libpulse-simple-binding` | Audio capture |
| `serde`, `toml` | Reading the config |

At run time the app also needs `pactl`, and `setpriv` (util-linux), which makes sure `pactl subscribe` ends with the app.
