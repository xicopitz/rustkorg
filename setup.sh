#!/bin/bash
set -e
cd "$(dirname "$(readlink -f "$0")")"

PACKAGES="pkg-config libpulse-dev libudev-dev libasound2-dev libdbus-1-dev
    libfontconfig-dev libwayland-dev libxkbcommon-x11-dev libx11-xcb-dev"

build() {
    if ! command -v apt-get >/dev/null; then
        echo "Not a Debian/Ubuntu system; make sure you have the equivalents of:" $PACKAGES
    elif ! dpkg -s $PACKAGES >/dev/null 2>&1; then
        sudo apt-get install -y $PACKAGES
    fi
    cargo build --release
}

case "${1:-install}" in
    install)
        build
        # `install` replaces the file, so this works while the app is running (`cp` fails)
        sudo install -m 755 target/release/korg-midi-volume /usr/local/bin/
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

        if pgrep -r R,S,D -x korg-midi-volum >/dev/null; then # 15-character name limit; skips zombies
            echo "The app is still running the old version: quit it from the tray and start it again."
        fi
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
        build # first, so a failed build leaves the installed app alone
        ./setup.sh uninstall
        ./setup.sh install
        ;;
    *)
        echo "Usage: $0 [install|uninstall|reinstall]"
        ;;
esac
