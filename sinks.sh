#!/bin/bash
# Sound Blaster Z (CA0132): master + communications sinks, clean mic.
set -u
HW_SINK=alsa_output.pci-0000_25_00.0.analog-stereo
HW_SOURCE=alsa_input.pci-0000_25_00.0.analog-stereo
CARD=Creative

# Remove only our own modules (loopbacks first: higher IDs), so re-running is safe.
pactl list short modules \
  | grep -E 'sink_name=(master_sink|comms_sink)|source=(master_sink|comms_sink)\.monitor' \
  | cut -f1 | sort -rn | xargs -r -n1 pactl unload-module

add_sink() {
  pactl load-module module-null-sink sink_name="$1" sink_properties=device.description="$2" >/dev/null
  pactl load-module module-loopback source="$1.monitor" sink="$HW_SINK" \
    sink_input_properties=media.name="Loopback_$2" >/dev/null
}
add_sink master_sink Master
add_sink comms_sink Communications

# Pure signal: disable all CA0132 DSP effects on output and mic.
for fx in 'Enable OutFX' 'FX: Crystalizer' 'FX: Dialog Plus' 'FX: Equalizer' 'FX: Smart Volume' 'FX: Surround' 'FX: X-Bass' 'Bass Redirection'; do
  amixer -q -c "$CARD" sset "$fx" off
done
for fx in 'Enable InFX' 'FX: Noise Reduction' 'FX: Voice Focus' 'FX: Mic SVM'; do
  amixer -q -c "$CARD" sset "$fx" nocap
done

pactl set-sink-port "$HW_SINK" 'analog-output-lineout;output-headphones'
# Hardware output at its base volume (0 dB on the card); control loudness via master_sink/comms_sink.
pactl set-sink-volume "$HW_SINK" 46396

# Mic: hw Capture at 0 dB (source base volume = 71%) + 20 dB boost; low levels make apps' AGC amplify hiss.
amixer -q -c "$CARD" sset 'Input Source' 'Microphone'
amixer -q -c "$CARD" sset 'Mic Boost' '20 dB'
pactl set-source-port "$HW_SOURCE" analog-input-mic
pactl set-source-mute "$HW_SOURCE" 0
pactl set-source-volume "$HW_SOURCE" 46396
pactl set-default-sink master_sink
pactl set-default-source "$HW_SOURCE"
