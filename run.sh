#!/usr/bin/env bash
# Author: DEVUV
# Runner 4.0 for Linux: builds the program on first launch, then runs it.
cd "$(dirname "$(readlink -f "$0")")" || exit 1
BIN="target/release/runner4"

help_packages() {
    echo
    echo "Install the dependencies:"
    echo "  Ubuntu/Debian/Mint: sudo apt install ffmpeg build-essential pkg-config libasound2-dev zenity curl"
    echo "  Fedora:             sudo dnf install ffmpeg-free gcc pkgconf-pkg-config alsa-lib-devel zenity"
    echo "  Arch/Manjaro:       sudo pacman -S ffmpeg base-devel alsa-lib zenity"
    echo "Rust: https://rustup.rs"
}

if ! command -v ffmpeg >/dev/null 2>&1 && [ ! -x ./ffmpeg ]; then
    echo "ffmpeg not found."
    help_packages
    exit 1
fi

if [ ! -x "$BIN" ] || [ src/main.rs -nt "$BIN" ]; then
    [ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
    if ! command -v cargo >/dev/null 2>&1; then
        echo "Rust (cargo) not found."
        help_packages
        exit 1
    fi
    echo "Building Runner 4.0, the first time takes a couple of minutes..."
    if ! cargo build --release; then
        help_packages
        exit 1
    fi
fi

exec "./$BIN" "$@"
