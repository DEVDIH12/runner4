# Runner 4.0

**A video player that draws your videos as colored ASCII art right in the console, with sound.**

Written in Rust. Author: **DEVUV**

English | [Русский](README.ru.md)

![Colored ASCII mode](screenshots/ascii.png)

## Screenshots

| Start menu | Full detail mode |
|---|---|
| ![Menu](screenshots/menu.png) | ![Full detail](screenshots/full-detail.png) |

| Test pattern in characters | Test pattern in full detail |
|---|---|
| ![Test pattern, characters](screenshots/ascii-test.png) | ![Test pattern, full detail](screenshots/full-detail-test.png) |

## Features

- Picture and sound from **one video file** (mp4, mkv, avi, webm, mov)
- Truecolor ASCII art with a 70-character ramp
- **Full detail** mode: two colored pixels per character cell
- Resolutions from 360p up to 10000 characters wide, plus **4K ULTRA** with a tiny font
- **Original** mode: the real video in a separate fullscreen window
- Rendering on the **CPU**, the **GPU** (NVIDIA) or **both**
- Native frame rate (up to 144), 60 or 120 FPS
- Three optimization levels: Quality, Balanced, Max FPS
- Save any moment as a text file **10000 characters wide**
- Animated start menu with a file picker

## Quick start (Windows)

1. Download `Runner4-Windows.zip` from [Releases](../../releases/latest) and unpack it.
2. Install **ffmpeg** once:

   ```
   winget install Gyan.FFmpeg
   ```

   Or put `ffmpeg.exe` (and `ffplay.exe` for Original mode) next to the program.
3. Copy your videos into the same folder (subfolders are fine).
4. Run `Run.bat`.

Windows may warn about an unknown program, because the exe is not signed. You can
also build it yourself from the source code (see below).

## Quick start (Linux)

> The Linux version has not been built or tested on a real Linux system yet.

1. Install the dependencies:

   ```bash
   # Ubuntu / Debian / Mint
   sudo apt install ffmpeg build-essential pkg-config libasound2-dev zenity curl
   # Fedora
   sudo dnf install ffmpeg-free gcc pkgconf-pkg-config alsa-lib-devel zenity
   # Arch / Manjaro
   sudo pacman -S ffmpeg base-devel alsa-lib pipewire-alsa zenity
   ```

2. Install Rust **1.78 or newer** from <https://rustup.rs>.

   Fedora: if a video does not start, enable [RPM Fusion](https://rpmfusion.org) and
   run `sudo dnf swap ffmpeg-free ffmpeg --allowerasing`. Arch with PulseAudio:
   install `pulseaudio-alsa` instead of `pipewire-alsa`.
3. Download `Runner4-Linux.tar.gz` from [Releases](../../releases/latest) and unpack
   it, or clone the repository. Copy your videos into that folder and run:

   ```bash
   bash run.sh
   ```

## How to use

1. The menu lists every video found in the program folder. Pick one with **↑ ↓** and press **Enter**.
2. If the video is somewhere else, choose **Choose another file**.
3. Change settings with **Enter** or **← →** before starting the video.
4. During playback press **Q** or **Esc** to return to the menu.

For the sharpest picture, maximize the window or press **F11**, and make the console
font smaller (**Ctrl + mouse wheel**).

## Keys

| Key | Action |
|---|---|
| ↑ ↓ | move in the menu |
| Enter, ← → | open or switch |
| F11 | fullscreen |
| Space | pause |
| D | full detail on/off |
| S | save the frame as a TXT file 10000 characters wide |
| Q, Esc | back to the menu; from the menu, exit |

D, S and Q also work with the Russian keyboard layout. On Linux fullscreen is
handled by the terminal itself. Linux errors are saved to `runner4.log`.

## Settings

| Setting | What it does |
|---|---|
| Resolution | Auto, 360p, 480p, 720p (default), 1080p, MAX (1000), EXTREME (10000), 4K ULTRA, ORIGINAL. The picture never exceeds the console window. |
| 4K pixel size | character size in 4K ULTRA (Windows only) |
| FULL DETAIL | colored pixels instead of characters, using the whole window |
| Optimization | Quality, Balanced (default), Max FPS |
| Render | CPU, GPU or both (default) |
| Frame rate | native, 60 or 120 |
| Bright colors | more vivid picture |
| Smoothing | softer color changes (characters mode only) |

## 4K ULTRA and Original

**4K ULTRA** switches to a tiny font and fullscreen, then restores everything.
With **FULL DETAIL OFF** you see tiny colored characters, with **ON** colored
pixels. It is not real 3840x2160: there are only as many dots as characters fit on
the screen, and the frame rate is low. Windows Terminal does not let a program
change the font.

Measured with full detail, Balanced, on a 1920x1200 screen (i5-8500, GTX 1650):

| 4K pixel size | Characters | Frames per second |
|---|---|---|
| Small | 474 x 133 | about 3.6 |
| Very small (default) | 633 x 178 | about 1.9 |
| Micro | 950 x 267 | about 0.8 |

**ORIGINAL** shows the real video without characters in a separate fullscreen
window (ffplay): best quality and smoothness. There `q` or `Esc` closes it, Space
pauses and `f` toggles fullscreen.

## CPU or GPU

| Option | Video decoding | Scaling |
|---|---|---|
| Processor (CPU) | processor | processor |
| Graphics card (GPU) | graphics card | graphics card (NVIDIA) |
| Both (CPU + GPU) | graphics card | processor |

The processor always draws the characters, so the GPU does not make the console
itself faster. If the card does not support a format (for example AV1 on older
cards), the video still plays on the processor.

## Save a frame as text

Press **S** during playback, or use the command line:

```
Runner4.exe --snapshot video.mp4 12.5
```

This saves the frame at second 12.5 as a text file 10000 characters wide.

## Build from source

You need [Rust](https://rustup.rs) and ffmpeg.

```
cargo build --release
```

The program appears in `target/release/`. On Windows, `Run.bat` builds and starts it.

## How it works

- ffmpeg decodes the video into raw RGB frames and the audio into PCM.
- Each frame is turned into characters and ANSI truecolor codes.
- Only the cells that changed are redrawn, and a frame is written in one call.
- Late frames are skipped so the picture stays in sync with the sound.
- Frames are prepared on all processor cores.

Libraries: [crossterm](https://crates.io/crates/crossterm),
[rodio](https://crates.io/crates/rodio), [rfd](https://crates.io/crates/rfd).

## If it lags

Choose **Max FPS**, lower the resolution or enlarge the console font.

## Author

**DEVUV**
