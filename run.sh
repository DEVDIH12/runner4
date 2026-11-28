#!/usr/bin/env bash
# Author: DEVUV
# Runner 4.0 for Linux: builds the program, then runs it.

# "--snapshot video.mp4": remember the full path before changing the folder
if [ "$1" = "--snapshot" ] && [ -e "$2" ]; then
    set -- "$1" "$(readlink -f "$2")" "${@:3}"
fi
cd "$(dirname "$(readlink -f "$0")")" || exit 1
BIN="target/release/runner4"

help_packages() {
    echo
    echo "Install the dependencies:"
    echo "  Ubuntu/Debian/Mint: sudo apt install ffmpeg build-essential pkg-config libasound2-dev zenity curl"
    echo "  Fedora:             sudo dnf install ffmpeg-free gcc pkgconf-pkg-config alsa-lib-devel zenity"
    echo "  Arch/Manjaro:       sudo pacman -S ffmpeg base-devel alsa-lib pipewire-alsa zenity"
    echo "Rust 1.78 or newer: https://rustup.rs"
}

if ! command -v ffmpeg >/dev/null 2>&1 && ! { [ -f ./ffmpeg ] && [ -x ./ffmpeg ]; }; then
    echo "ffmpeg not found."
    help_packages
    exit 1
fi

[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
if command -v cargo >/dev/null 2>&1; then
    version="$(cargo --version | awk '{print $2}')"
    major="${version%%.*}"
    minor="${version#*.}"
    minor="${minor%%.*}"
    if [ "$major" -eq 1 ] && [ "$minor" -lt 78 ]; then
        echo "Your Rust is too old ($version). Version 1.78 or newer is needed."
        echo "Install the current one from https://rustup.rs"
        exit 1
    fi
    [ -x "$BIN" ] || echo "Building Runner 4.0, the first time takes a couple of minutes..."
    # does nothing when the program is already up to date
    if ! cargo build --release --target-dir target; then
        help_packages
        exit 1
    fi
elif [ ! -x "$BIN" ]; then
    echo "Rust (cargo) not found."
    help_packages
    exit 1
fi

if [ "$1" = "--snapshot" ]; then
    exec "./$BIN" "$@"
fi

# sound library messages would spoil the picture, so they go into a log file
"./$BIN" "$@" 2>runner4.log
status=$?
if [ "$status" -ne 0 ]; then
    echo "Runner 4.0 stopped with an error (see runner4.log):"
    tail -n 20 runner4.log
fi
exit "$status"
