#!/bin/bash
set -e

case "${1:-install}" in
    install)
        cargo build --release
        sudo cp target/release/korg-midi-volume /usr/local/bin/
        mkdir -p ~/.local/share/applications
        cp korg-midi-volume.desktop ~/.local/share/applications/
        if [ -f assets/logo.png ]; then
            mkdir -p ~/.local/share/icons/hicolor/64x64/apps ~/.local/share/icons/hicolor/scalable/apps
            cp assets/logo.png ~/.local/share/icons/hicolor/64x64/apps/korg-midi-volume.png
            cp assets/logo.png ~/.local/share/icons/hicolor/scalable/apps/korg-midi-volume.png
            gtk-update-icon-cache -f -t ~/.local/share/icons/hicolor 2>/dev/null || true
        fi
        update-desktop-database ~/.local/share/applications/ 2>/dev/null || true

        mkdir -p ~/.config/systemd/user/pipewire.service.d ~/.config/systemd/user/pipewire-pulse.service.d
        ln -sf "$(pwd)/systemd/custom-audio.service" ~/.config/systemd/user/custom-audio.service
        ln -sf "$(pwd)/systemd/pipewire.service.d/custom-audio.conf" ~/.config/systemd/user/pipewire.service.d/custom-audio.conf
        ln -sf "$(pwd)/systemd/pipewire-pulse.service.d/custom-audio.conf" ~/.config/systemd/user/pipewire-pulse.service.d/custom-audio.conf
        systemctl --user daemon-reload
        systemctl --user enable --now custom-audio.service
        # ca0132 DSP reloads on resume and PipeWire keeps the stale device; restart the stack after wake
        printf '#!/bin/sh\n[ "$1" = post ] && systemctl --user -M %s@ --no-block restart pipewire pipewire-pulse wireplumber\n' "$USER" \
            | sudo tee /usr/lib/systemd/system-sleep/korg-audio-resume >/dev/null
        sudo chmod +x /usr/lib/systemd/system-sleep/korg-audio-resume

        echo "Installed! You may need to log out/in for the icon to appear in the drawer."
        ;;
    uninstall)
        sudo rm -f /usr/local/bin/korg-midi-volume
        rm -f ~/.local/share/applications/korg-midi-volume.desktop
        rm -f ~/.local/share/icons/hicolor/*/apps/korg-midi-volume.png

        systemctl --user disable --now custom-audio.service 2>/dev/null || true
        sudo rm -f /usr/lib/systemd/system-sleep/korg-audio-resume
        rm -f ~/.config/systemd/user/custom-audio.service
        rm -f ~/.config/systemd/user/pipewire.service.d/custom-audio.conf
        rm -f ~/.config/systemd/user/pipewire-pulse.service.d/custom-audio.conf
        systemctl --user daemon-reload

        echo "Uninstalled!"
        ;;
    reinstall)
        "$0" uninstall
        "$0" install
        ;;
    *)
        echo "Usage: $0 [install|uninstall|reinstall]"
        ;;
esac
