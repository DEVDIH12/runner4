// Author: DEVUV
// Runner 4.0 (Rust) - ASCII Art video player: color + sound from ONE mp4 file.
// Decoding is done by ffmpeg (ffmpeg.exe next to the program or in PATH).

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use crossterm::{cursor, execute, terminal};
use rodio::{OutputStream, Sink, Source};

// 70-character ramp, same as in the Python version
const RAMP: &[u8] = b" .'`^\",:;Il!i><~+_-?][}{1)(|\\/tfjrxnuvczXYUJCLQ0OZmwqpdbkhao*#MW&8%B@$";
const FPS_LIMIT: f64 = 144.0;
const AUTHOR: &str = "DEVUV";

const ART_RUNNER: [&str; 6] = [
    "██████╗ ██╗   ██╗███╗   ██╗███╗   ██╗███████╗██████╗ ",
    "██╔══██╗██║   ██║████╗  ██║████╗  ██║██╔════╝██╔══██╗",
    "██████╔╝██║   ██║██╔██╗ ██║██╔██╗ ██║█████╗  ██████╔╝",
    "██╔══██╗██║   ██║██║╚██╗██║██║╚██╗██║██╔══╝  ██╔══██╗",
    "██║  ██║╚██████╔╝██║ ╚████║██║ ╚████║███████╗██║  ██║",
    "╚═╝  ╚═╝ ╚═════╝ ╚═╝  ╚═══╝╚═╝  ╚═══╝╚══════╝╚═╝  ╚═╝",
];
const ART_VER: [&str; 6] = [
    "  ██╗  ██╗    ██████╗  ",
    "  ██║  ██║    ██╔═████╗",
    "  ███████║    ██║██╔██║",
    "  ╚════██║    ████╔╝██║",
    "       ██║ ██╗╚██████╔╝",
    "       ╚═╝ ╚═╝ ╚═════╝ ",
];

#[derive(Clone)]
struct Settings {
    res: usize,
    fps: usize, // 0 native, 1 = 60, 2 = 120
    boost: bool,
    smooth: bool,
    detail: bool, // full detail: 2 colored pixels per character
    speed: usize, // index into SPEED_NAMES
    render: usize, // index into RENDER_NAMES
    pixel: usize,  // index into PIXEL_HEIGHTS (4K mode)
}
const RES_NAMES: [&str; 9] = ["Auto (fit window)", "360p   (up to 120 chars)", "480p   (up to 160 chars)", "720p   (up to 240 chars)", "1080p  (up to 480 chars)", "MAX    (up to 1000 chars)", "EXTREME (up to 10000 chars)", "4K ULTRA (tiny font)", "ORIGINAL (separate window, best quality)"];
const RES_4K: usize = 7;
const RES_ORIGINAL: usize = 8;
const RES_W: [usize; 9] = [10000, 120, 160, 240, 480, 1000, 10000, 3840, 3840];
const FPS_NAMES: [&str; 3] = ["Native (up to 144)", "60 FPS", "120 FPS"];

struct Info {
    w: u32,
    h: u32,
    fps: f64,
}

// ---------- utilities ----------

fn find_ffmpeg() -> PathBuf {
    let mut dirs: Vec<PathBuf> = vec![];
    if let Ok(p) = std::env::current_exe() {
        if let Some(d) = p.parent() {
            dirs.push(d.to_path_buf());
            if let Some(dd) = d.parent().and_then(|x| x.parent()) {
                dirs.push(dd.to_path_buf());
            }
        }
    }
    if let Ok(d) = std::env::current_dir() {
        dirs.push(d);
    }
    for d in dirs {
        let c = d.join(format!("ffmpeg{}", std::env::consts::EXE_SUFFIX));
        if c.is_file() {
            return c;
        }
    }
    PathBuf::from("ffmpeg")
}

fn cmd(ff: &Path) -> Command {
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut c = Command::new(ff);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // no window
    }
    c
}

fn ffmpeg_ok(ff: &Path) -> bool {
    cmd(ff)
        .arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn probe(ff: &Path, file: &Path) -> Option<Info> {
    let out = cmd(ff)
        .args(["-hide_banner", "-i"])
        .arg(file)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stderr).to_string();
    let line = text.lines().find(|l| l.contains("Video:"))?;
    let toks: Vec<&str> = line
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .collect();
    let mut dim = None;
    for t in &toks {
        if let Some((a, b)) = t.split_once('x') {
            if let (Ok(a), Ok(b)) = (a.parse::<u32>(), b.parse::<u32>()) {
                if a >= 16 && a <= 10000 && b >= 16 && b <= 10000 {
                    dim = Some((a, b));
                    break;
                }
            }
        }
    }
    let (w, h) = dim?;
    let mut fps = 30.0;
    for (i, t) in toks.iter().enumerate() {
        if (*t == "fps" || *t == "tbr") && i > 0 {
            if let Ok(v) = toks[i - 1].parse::<f64>() {
                fps = v;
                if *t == "fps" {
                    break;
                }
            }
        }
    }
    if fps <= 2.0 {
        fps = 30.0;
    }
    Some(Info { w, h, fps })
}

fn scan_videos() -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if depth < 3 && p.file_name().map(|n| n != "target" && n != "src").unwrap_or(true) {
                    walk(&p, depth + 1, out);
                }
            } else if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
                if matches!(ext.to_lowercase().as_str(), "mp4" | "mkv" | "avi" | "webm" | "mov") {
                    out.push(p);
                }
            }
        }
    }
    let mut v = vec![];
    if let Ok(d) = std::env::current_dir() {
        walk(&d, 0, &mut v);
    }
    v.sort();
    v
}

fn hsv(h: f32, s: f32, v: f32) -> (u8, u8, u8) {
    let h = h.rem_euclid(360.0) / 60.0;
    let c = v * s;
    let x = c * (1.0 - ((h % 2.0) - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    (((r + m) * 255.0) as u8, ((g + m) * 255.0) as u8, ((b + m) * 255.0) as u8)
}

// ---------- fullscreen (F11) ----------

/// F11: send Alt+Enter to the console, which is its own fullscreen mode.
#[cfg(windows)]
fn toggle_fullscreen() {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetConsoleWindow() -> isize;
    }
    #[link(name = "user32")]
    extern "system" {
        fn IsWindowVisible(w: isize) -> i32;
        fn PostMessageW(w: isize, msg: u32, wparam: usize, lparam: isize) -> i32;
    }
    const WM_SYSKEYDOWN: u32 = 0x104;
    const WM_SYSKEYUP: u32 = 0x105;
    const VK_RETURN: usize = 0x0D;
    unsafe {
        let w = GetConsoleWindow();
        // Windows Terminal hides the console window and handles F11 itself
        if w == 0 || IsWindowVisible(w) == 0 {
            return;
        }
        PostMessageW(w, WM_SYSKEYDOWN, VK_RETURN, 0x201C_0001);
        PostMessageW(w, WM_SYSKEYUP, VK_RETURN, 0xE01C_0001_u32 as i32 as isize);
    }
}
#[cfg(not(windows))]
fn toggle_fullscreen() {}

// ---------- 4K: tiny console font ----------

/// Character height in 4K mode (screen pixels). Smaller = more detail, but slower.
const PIXEL_HEIGHTS: [i16; 3] = [8, 6, 4];
const PIXEL_NAMES: [&str; 3] = ["Small", "Very small", "Micro (slowest)"];

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy)]
struct FontInfo {
    size: u32,
    index: u32,
    glyph: [i16; 2],
    family: u32,
    weight: u32,
    face: [u16; 32],
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn GetStdHandle(n: u32) -> isize;
    fn GetCurrentConsoleFontEx(h: isize, max: i32, info: *mut FontInfo) -> i32;
    fn SetCurrentConsoleFontEx(h: isize, max: i32, info: *const FontInfo) -> i32;
}

/// While this value lives the font is tiny and the window fullscreen; then all is restored.
struct SmallFont {
    #[cfg(windows)]
    old: FontInfo,
    #[cfg(windows)]
    was_fullscreen: bool,
}

#[cfg(windows)]
fn window_has_frame() -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetConsoleWindow() -> isize;
    }
    #[link(name = "user32")]
    extern "system" {
        fn IsWindowVisible(w: isize) -> i32;
        fn GetWindowLongW(w: isize, index: i32) -> i32;
    }
    unsafe {
        let w = GetConsoleWindow();
        // -16 = window style, 0x00C00000 = title bar (absent in fullscreen)
        w != 0 && IsWindowVisible(w) != 0 && GetWindowLongW(w, -16) & 0x00C0_0000 == 0x00C0_0000
    }
}

/// Switches the window to the wanted state and waits for the console to rebuild.
#[cfg(windows)]
fn set_fullscreen(full: bool) {
    if window_has_frame() == full {
        toggle_fullscreen();
        thread::sleep(Duration::from_millis(600));
    }
}

impl SmallFont {
    /// None: the console does not allow changing the font (Windows Terminal, Linux).
    #[cfg(windows)]
    fn apply(height: i16) -> Option<SmallFont> {
        unsafe {
            // Windows Terminal does not let a program change the font
            if std::env::var_os("WT_SESSION").is_some() {
                return None;
            }
            let h = GetStdHandle(-11i32 as u32);
            let mut old: FontInfo = std::mem::zeroed();
            old.size = std::mem::size_of::<FontInfo>() as u32;
            if GetCurrentConsoleFontEx(h, 0, &mut old) == 0 {
                return None;
            }
            let mut new = old;
            new.index = 0;
            new.glyph = [0, height];
            new.family = 54;
            new.weight = 400;
            new.face = [0; 32];
            for (d, s) in new.face.iter_mut().zip("Consolas".encode_utf16()) {
                *d = s;
            }
            // Change the font in a normal window: in fullscreen the console keeps the old
            // number of characters and the picture only fills a corner.
            let was_fullscreen = !window_has_frame();
            set_fullscreen(false);
            if SetCurrentConsoleFontEx(h, 0, &new) == 0 {
                set_fullscreen(was_fullscreen);
                return None;
            }
            thread::sleep(Duration::from_millis(200));
            set_fullscreen(true);
            Some(SmallFont { old, was_fullscreen })
        }
    }
    #[cfg(not(windows))]
    fn apply(_height: i16) -> Option<SmallFont> {
        None
    }
}

impl Drop for SmallFont {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            set_fullscreen(false);
            unsafe { SetCurrentConsoleFontEx(GetStdHandle(-11i32 as u32), 0, &self.old) };
            thread::sleep(Duration::from_millis(200));
            set_fullscreen(self.was_fullscreen);
        }
    }
}

// ---------- audio ----------

struct PcmSource {
    rx: Receiver<Vec<i16>>,
    buf: Vec<i16>,
    pos: usize,
}
impl Iterator for PcmSource {
    type Item = i16;
    fn next(&mut self) -> Option<i16> {
        while self.pos >= self.buf.len() {
            // never block the sound thread; silence goes in whole left+right pairs
            match self.rx.try_recv() {
                Ok(b) => self.buf = b,
                Err(mpsc::TryRecvError::Empty) => {
                    self.buf.clear();
                    self.buf.extend_from_slice(&[0, 0]);
                }
                Err(_) => return None,
            }
            self.pos = 0;
        }
        let s = self.buf[self.pos];
        self.pos += 1;
        Some(s)
    }
}
impl Source for PcmSource {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        2
    }
    fn sample_rate(&self) -> u32 {
        44100
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

struct Audio {
    _stream: OutputStream,
    sink: Sink,
    child: Child,
}

fn start_audio(ff: &Path, file: &Path) -> Option<Audio> {
    let (stream, handle) = OutputStream::try_default().ok()?;
    let sink = Sink::try_new(&handle).ok()?;
    let mut child = cmd(ff)
        .args(["-v", "quiet", "-i"])
        .arg(file)
        .args(["-vn", "-sn", "-f", "s16le", "-ac", "2", "-ar", "44100", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut out = child.stdout.take()?;
    let (tx, rx) = mpsc::sync_channel::<Vec<i16>>(256);
    thread::spawn(move || {
        let mut raw = vec![0u8; 16384];
        loop {
            if out.read_exact(&mut raw).is_err() {
                break;
            }
            let v: Vec<i16> = raw.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
            if tx.send(v).is_err() {
                break;
            }
        }
    });
    sink.append(PcmSource { rx, buf: vec![], pos: 0 });
    Some(Audio { _stream: stream, sink, child })
}

// ---------- video ----------

const RENDER_NAMES: [&str; 3] = ["Processor (CPU)", "Graphics card (GPU)", "Both (CPU + GPU)"];

/// Who prepares the frames. Drawing text in the console is always done by the CPU.
#[derive(Clone, Copy, PartialEq)]
enum Engine {
    Cpu,     // decoding and scaling on the processor
    Gpu,     // decoding and scaling on an NVIDIA card (CUDA)
    Both,    // decoding on NVIDIA, scaling on the processor
    AnyGpu,  // decoding on any suitable card, the rest on the processor
}

/// Starts ffmpeg in the given way and waits for the first frame: no frame = not suitable.
fn try_video(ff: &Path, file: &Path, t: f64, w: usize, h: usize, fps: f64, detail: bool, engine: Engine) -> Option<(Child, Receiver<Vec<u8>>)> {
    let h = if detail { h * 2 } else { h };
    let sharpen = if detail { ",unsharp=3:3:0.7" } else { "" };
    let filter = if engine == Engine::Gpu {
        format!("fps={fps:.3},scale_cuda={w}:{h}:interp_algo=lanczos:format=nv12,hwdownload,format=nv12{sharpen}")
    } else {
        let flags = if detail { "lanczos" } else { "area" };
        format!("fps={fps:.3},scale={w}:{h}:flags={flags}{sharpen}")
    };
    let mut c = cmd(ff);
    c.args(["-v", "quiet"]);
    c.args(match engine {
        Engine::Cpu => &[][..],
        Engine::Gpu => &["-hwaccel", "cuda", "-hwaccel_output_format", "cuda"][..],
        Engine::Both => &["-hwaccel", "cuda"][..],
        Engine::AnyGpu => &["-hwaccel", "auto"][..],
    });
    if t > 0.01 {
        c.args(["-ss", &format!("{t:.3}")]);
    }
    let mut child = c
        .arg("-i")
        .arg(file)
        .args(["-an", "-sn", "-vf", &filter, "-pix_fmt", "rgb24", "-f", "rawvideo", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut out = child.stdout.take()?;
    let mut first = vec![0u8; w * h * 3];
    if out.read_exact(&mut first).is_err() {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    }
    let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(12);
    thread::spawn(move || {
        let mut buf = first;
        while tx.send(buf).is_ok() {
            buf = vec![0u8; w * h * 3];
            if out.read_exact(&mut buf).is_err() {
                break;
            }
        }
    });
    Some((child, rx))
}

/// Tries the options in order; the processor always comes last.
fn spawn_video(ff: &Path, file: &Path, t: f64, w: usize, h: usize, fps: f64, st: &Settings) -> Option<(Child, Receiver<Vec<u8>>, Engine)> {
    let order: &[Engine] = match st.render {
        0 => &[Engine::Cpu],
        1 => &[Engine::Gpu, Engine::Both, Engine::AnyGpu, Engine::Cpu],
        _ => &[Engine::Both, Engine::AnyGpu, Engine::Cpu],
    };
    order.iter().find_map(|&e| try_video(ff, file, t, w, h, fps, st.detail, e).map(|(c, r)| (c, r, e)))
}
fn fit(info: &Info, tw: u16, th: u16, st: &Settings) -> (usize, usize) {
    let aspect = info.h as f64 / info.w as f64;
    let maxw = if st.detail { SNAP_W } else { RES_W[st.res] };
    let mut w = (tw as usize).saturating_sub(1).min(maxw).max(20);
    let mut h = (aspect * w as f64 * 0.5).round() as usize;
    let avail = (th as usize).saturating_sub(1).max(5);
    if h > avail {
        h = avail;
        w = (h as f64 / (aspect * 0.5)) as usize;
    }
    w = w.clamp(10, (tw as usize).max(10));
    (w, h.max(2))
}

fn luma(d: &[f32; 3]) -> f32 {
    0.299 * d[0] + 0.587 * d[1] + 0.114 * d[2]
}

/// Brighter and more saturated.
fn boost_color(d: &mut [f32; 3], gamma: &[u8; 256]) {
    let l = luma(d);
    for v in d.iter_mut() {
        let s = (l + (*v - l) * 1.55) * 1.12;
        *v = gamma[s.clamp(0.0, 255.0) as usize] as f32;
    }
}

/// Converts a piece of a frame to UTF-16 for the Windows console (each core converts its own).
#[cfg(windows)]
fn to_wide(frame: &[u8], wide: &mut Vec<u16>) {
    wide.clear();
    // a frame contains only ASCII and the "▀" character
    let mut i = 0;
    while i < frame.len() {
        if frame[i] < 0x80 {
            wide.push(frame[i] as u16);
            i += 1;
        } else {
            wide.push(0x2580);
            i += 3;
        }
    }
}
/// Linux terminals take the bytes as they are.
#[cfg(not(windows))]
fn to_wide(_frame: &[u8], _wide: &mut Vec<u16>) {}

/// Writes a finished frame. On the Windows console with a single WriteConsoleW call:
/// the standard stdout splits a frame into small pieces, causing lag and tearing.
fn emit(frame: &[u8], wide: &[u16], out: &mut impl Write) -> io::Result<()> {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn WriteConsoleW(h: isize, text: *const u16, len: u32, written: *mut u32, reserved: *const u8) -> i32;
        }
        out.flush()?;
        let handle = unsafe { GetStdHandle(-11i32 as u32) };
        let mut done = 0usize;
        while done < wide.len() {
            let rest = &wide[done..];
            let mut n = 0u32;
            let ok = unsafe { WriteConsoleW(handle, rest.as_ptr(), rest.len() as u32, &mut n, std::ptr::null()) };
            if ok == 0 || n == 0 {
                break; // not a console: write the usual way
            }
            done += n as usize;
        }
        if done == wide.len() {
            return Ok(());
        }
        if done > 0 {
            return Err(io::Error::last_os_error());
        }
    }
    #[cfg(not(windows))]
    let _ = wide; // only the Windows console needs UTF-16
    out.write_all(frame)?;
    out.flush()
}

const SPEED_NAMES: [&str; 3] = ["Quality", "Balanced", "Max FPS"];
/// How much a color must change for the cell to be redrawn (sum over R, G, B).
const REDRAW_TOL: [u32; 3] = [14, 30, 64];
/// How close a neighbor color may be to skip switching it again.
const REUSE_TOL: [u32; 3] = [0, 14, 36];

fn close(a: u32, b: u32, tol: u32) -> bool {
    let d = |s: u32| ((a >> s) & 255).abs_diff((b >> s) & 255);
    d(16) + d(8) + d(0) <= tol
}

struct Renderer {
    w: usize,
    h: usize,
    smooth: Vec<[f32; 3]>,
    prev: Vec<u32>,
    prev_detail: Vec<u64>,
    valid: bool,
    gamma: [u8; 256],
    buf: Vec<u8>,
    wide: Vec<u16>,
    parts: Vec<(Vec<u8>, Vec<u16>)>, // text buffers, one pair per CPU core
}

/// Number of threads for drawing: all logical cores.
fn cores() -> usize {
    thread::available_parallelism().map(|n| n.get()).unwrap_or(1)
}

/// What every band of a frame needs to know.
#[derive(Clone, Copy)]
struct Frame<'a> {
    rgb: &'a [u8],
    w: usize,
    x0: usize,
    y0: usize,
    had: bool, // the previous frame is still on screen
    st: &'a Settings,
    gamma: &'a [u8; 256],
}

/// Full detail: draws the rows starting at `first`. `prev` holds only these rows.
fn detail_band(f: Frame, first: usize, prev: &mut [u64], buf: &mut Vec<u8>) {
    let Frame { rgb, w, x0, y0, had, st, gamma } = f;
    buf.clear();
    let (mut cx, mut cy) = (usize::MAX, usize::MAX);
    let (mut cur_fg, mut cur_bg) = (u32::MAX, u32::MAX);
    let pixel = |i: usize| {
        let mut d = [rgb[i * 3] as f32, rgb[i * 3 + 1] as f32, rgb[i * 3 + 2] as f32];
        if st.boost {
            boost_color(&mut d, gamma);
        }
        ((d[0] as u32 & 0xFC) << 16) | ((d[1] as u32 & 0xFC) << 8) | (d[2] as u32 & 0xFC)
    };
    for (row, cells) in prev.chunks_mut(w).enumerate() {
        let y = first + row;
        for (x, cell) in cells.iter_mut().enumerate() {
            let top = pixel(2 * y * w + x);
            let bottom = pixel((2 * y + 1) * w + x);
            let old = *cell;
            let tol = REDRAW_TOL[st.speed];
            if had && close((old >> 32) as u32, top, tol) && close(old as u32, bottom, tol) {
                continue;
            }
            // writing into a Vec cannot fail
            if cy != y || cx != x {
                let _ = write!(buf, "\x1b[{};{}H", y0 + y + 1, x0 + x + 1);
            }
            if cur_fg == u32::MAX || !close(cur_fg, top, REUSE_TOL[st.speed]) {
                let _ = write!(buf, "\x1b[38;2;{};{};{}m", top >> 16, (top >> 8) & 255, top & 255);
                cur_fg = top;
            }
            if cur_bg == u32::MAX || !close(cur_bg, bottom, REUSE_TOL[st.speed]) {
                let _ = write!(buf, "\x1b[48;2;{};{};{}m", bottom >> 16, (bottom >> 8) & 255, bottom & 255);
                cur_bg = bottom;
            }
            *cell = ((cur_fg as u64) << 32) | cur_bg as u64;
            buf.extend_from_slice("▀".as_bytes());
            cx = x + 1;
            cy = y;
        }
    }
}

/// Characters mode: draws the rows starting at `first`. `smooth` and `prev` hold only these rows.
fn ascii_band(f: Frame, first: usize, smooth: &mut [[f32; 3]], prev: &mut [u32], buf: &mut Vec<u8>) {
    let Frame { rgb, w, x0, y0, had, st, gamma } = f;
    buf.clear();
    let (mut cx, mut cy) = (usize::MAX, usize::MAX);
    let mut cur = u32::MAX;
    let n = RAMP.len();
    for (j, (soft, cell)) in smooth.iter_mut().zip(prev.iter_mut()).enumerate() {
        let (x, y) = (j % w, first + j / w);
        let i = y * w + x;
        let p = &rgb[i * 3..i * 3 + 3];
        let mut c = [p[0] as f32, p[1] as f32, p[2] as f32];
        if st.smooth && had {
            for k in 0..3 {
                c[k] = soft[k] * 0.3 + c[k] * 0.7;
            }
        }
        *soft = c;
        let mut d = c;
        if st.boost {
            boost_color(&mut d, gamma);
        }
        let idx = ((luma(&d) / 256.0 * n as f32) as usize).min(n - 1);
        let ch = RAMP[idx];
        let color = if ch == b' ' {
            0
        } else {
            ((d[0] as u32 & 0xFC) << 16) | ((d[1] as u32 & 0xFC) << 8) | (d[2] as u32 & 0xFC)
        };
        let key = ((idx as u32) << 24) | color;
        let old = *cell;
        if had && old >> 24 == key >> 24 && close(old, key, REDRAW_TOL[st.speed]) {
            continue;
        }
        if cy != y || cx != x {
            let _ = write!(buf, "\x1b[{};{}H", y0 + y + 1, x0 + x + 1);
        }
        if ch != b' ' && (cur == u32::MAX || !close(cur, color, REUSE_TOL[st.speed])) {
            let _ = write!(buf, "\x1b[38;2;{};{};{}m", color >> 16, (color >> 8) & 255, color & 255);
            cur = color;
        }
        // remember the color that is actually on screen
        *cell = ((idx as u32) << 24) | if ch == b' ' { 0 } else { cur };
        buf.push(ch);
        cx = x + 1;
        cy = y;
    }
}

impl Renderer {
    fn new() -> Self {
        let mut gamma = [0u8; 256];
        for (i, g) in gamma.iter_mut().enumerate() {
            *g = (255.0 * (i as f32 / 255.0).powf(0.82)).round() as u8;
        }
        Renderer { w: 0, h: 0, smooth: vec![], prev: vec![], prev_detail: vec![], valid: false, gamma, buf: Vec::with_capacity(1 << 20), wide: Vec::new(), parts: vec![Default::default(); cores()] }
    }

    fn reset(&mut self) {
        self.valid = false;
        self.w = 0;
    }

    /// Full detail: the "▀" character = top pixel (text color) + bottom pixel (background color).
    /// rgb has the size w x (h * 2).
    fn draw_detail(&mut self, rgb: &[u8], w: usize, h: usize, x0: usize, y0: usize, st: &Settings, out: &mut impl Write) -> io::Result<()> {
        if self.w != w || self.h != h || self.prev_detail.len() != w * h {
            self.w = w;
            self.h = h;
            self.prev_detail = vec![0; w * h];
            self.valid = false;
        }
        // split the frame into horizontal bands, one per core
        let rows = h.div_ceil(self.parts.len()).max(1);
        let frame = Frame { rgb, w, x0, y0, had: self.valid, st, gamma: &self.gamma };
        thread::scope(|s| {
            for (i, (prev, part)) in self.prev_detail.chunks_mut(rows * w).zip(self.parts.iter_mut()).enumerate() {
                s.spawn(move || {
                    detail_band(frame, i * rows, prev, &mut part.0);
                    to_wide(&part.0, &mut part.1);
                });
            }
        });
        self.finish(h.div_ceil(rows), out)
    }

    fn draw(&mut self, rgb: &[u8], w: usize, h: usize, x0: usize, y0: usize, st: &Settings, out: &mut impl Write) -> io::Result<()> {
        if self.w != w || self.h != h {
            self.w = w;
            self.h = h;
            self.smooth = vec![[0.0; 3]; w * h];
            self.prev = vec![0; w * h];
            self.valid = false;
        }
        let rows = h.div_ceil(self.parts.len()).max(1);
        let frame = Frame { rgb, w, x0, y0, had: self.valid, st, gamma: &self.gamma };
        thread::scope(|s| {
            let bands = self.smooth.chunks_mut(rows * w).zip(self.prev.chunks_mut(rows * w));
            for (i, ((smooth, prev), part)) in bands.zip(self.parts.iter_mut()).enumerate() {
                s.spawn(move || {
                    ascii_band(frame, i * rows, smooth, prev, &mut part.0);
                    to_wide(&part.0, &mut part.1);
                });
            }
        });
        self.finish(h.div_ceil(rows), out)
    }

    /// Joins the bands in order and writes the whole frame at once.
    fn finish(&mut self, bands: usize, out: &mut impl Write) -> io::Result<()> {
        self.valid = true;
        self.buf.clear();
        self.wide.clear();
        for (text, wide) in &self.parts[..bands] {
            self.buf.extend_from_slice(text);
            self.wide.extend_from_slice(wide);
        }
        const END: &str = "\x1b[0m";
        self.buf.extend_from_slice(END.as_bytes());
        self.wide.extend(END.encode_utf16());
        emit(&self.buf, &self.wide, out)
    }
}

// ---------- 10000-character frame ----------

const SNAP_W: usize = 10000;

/// Saves a frame to a text file exactly SNAP_W characters wide.
fn snapshot(ff: &Path, file: &Path, t: f64, boost: bool) -> Result<(PathBuf, usize), String> {
    let info = probe(ff, file).ok_or("cannot open the video")?;
    let w = SNAP_W;
    let h = ((info.h as f64 / info.w as f64 * w as f64 * 0.5).round() as usize).max(1);
    let o = cmd(ff)
        .args(["-v", "error", "-ss", &format!("{t:.3}"), "-i"])
        .arg(file)
        .args(["-an", "-sn", "-frames:v", "1", "-vf", &format!("scale={w}:{h}:flags=lanczos"), "-pix_fmt", "rgb24", "-f", "rawvideo", "-"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if o.stdout.len() < w * h * 3 {
        return Err("ffmpeg returned no frame".into());
    }
    let gamma = Renderer::new().gamma;
    let n = RAMP.len();
    let line = w + 2; // characters plus "\r\n"
    let mut text = vec![0u8; line * h];
    let rows = h.div_ceil(cores());
    thread::scope(|s| {
        for (pixels, chars) in o.stdout[..w * h * 3].chunks(rows * w * 3).zip(text.chunks_mut(rows * line)) {
            let gamma = &gamma;
            s.spawn(move || {
                for (row, out) in pixels.chunks_exact(w * 3).zip(chars.chunks_exact_mut(line)) {
                    for (p, ch) in row.chunks_exact(3).zip(out.iter_mut()) {
                        let mut d = [p[0] as f32, p[1] as f32, p[2] as f32];
                        if boost {
                            boost_color(&mut d, gamma);
                        }
                        let idx = ((luma(&d) / 256.0 * n as f32) as usize).min(n - 1);
                        *ch = RAMP[idx];
                    }
                    out[w..].copy_from_slice(b"\r\n");
                }
            });
        }
    });
    let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("frame");
    let path = std::env::current_dir()
        .map_err(|e| e.to_string())?
        .join(format!("{stem}_{}ms_{w}x{h}.txt", (t * 1000.0) as u64));
    std::fs::write(&path, text).map_err(|e| e.to_string())?;
    Ok((path, h))
}

// ---------- player ----------

/// In raw mode Ctrl+C arrives as an ordinary key.
fn is_ctrl_c(k: &event::KeyEvent) -> bool {
    k.modifiers.contains(event::KeyModifiers::CONTROL) && matches!(k.code, KeyCode::Char('c') | KeyCode::Char('C'))
}

fn play(out: &mut io::Stdout, ff: &Path, file: &Path, st: &mut Settings) -> io::Result<Option<String>> {
    let Some(info) = probe(ff, file) else {
        return Ok(Some("Cannot open the video.".into()));
    };
    let fps = match st.fps { 1 => 60.0, 2 => 120.0, _ => info.fps.min(FPS_LIMIT) };
    let fd = 1.0 / fps;
    let (mut tw, mut th) = terminal::size()?;
    let mut dims = fit(&info, tw, th, st);
    let Some((mut vchild, mut rx, mut engine)) = spawn_video(ff, file, 0.0, dims.0, dims.1, fps, st) else {
        return Ok(Some("Cannot start ffmpeg.".into()));
    };
    out.write_all(b"\x1b[0m\x1b[2J")?;
    let mut audio = start_audio(ff, file);

    let clock = Instant::now();
    let mut paused = Duration::ZERO;
    let media = |paused: Duration| (clock.elapsed().saturating_sub(paused)).as_secs_f64();
    let (mut base, mut n) = (0.0f64, 0u64);
    let mut rend = Renderer::new();
    let mut restart = false; // restart the decoder after a mode change
    let (mut seen, mut since) = ((tw, th), Instant::now()); // last window size and when it appeared

    'main: loop {
        while event::poll(Duration::ZERO)? {
            if let Event::Key(k) = event::read()? {
                if k.kind != KeyEventKind::Press {
                    continue;
                }
                if is_ctrl_c(&k) {
                    break 'main;
                }
                match k.code {
                    KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('Q') | KeyCode::Char('\u{439}') | KeyCode::Char('\u{419}') => break 'main,
                    KeyCode::Char(' ') => {
                        let t = Instant::now();
                        if let Some(a) = &audio {
                            a.sink.pause();
                        }
                        loop {
                            if let Event::Key(k) = event::read()? {
                                if k.kind == KeyEventKind::Press {
                                    if is_ctrl_c(&k) {
                                        break 'main;
                                    }
                                    match k.code {
                                        KeyCode::Char(' ') => break,
                                        KeyCode::F(11) => toggle_fullscreen(),
                                        KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('Q') | KeyCode::Char('\u{439}') | KeyCode::Char('\u{419}') => break 'main,
                                        _ => {}
                                    }
                                }
                            }
                        }
                        paused += t.elapsed();
                        if let Some(a) = &audio {
                            a.sink.play();
                        }
                    }
                    KeyCode::F(11) => toggle_fullscreen(),
                    KeyCode::Char('d') | KeyCode::Char('D') | KeyCode::Char('\u{432}') | KeyCode::Char('\u{412}') => {
                        st.detail = !st.detail;
                        restart = true;
                    }
                    KeyCode::Char('s') | KeyCode::Char('S') | KeyCode::Char('\u{44B}') | KeyCode::Char('\u{42B}') => {
                        let at = media(paused);
                        let t = Instant::now();
                        if let Some(a) = &audio {
                            a.sink.pause();
                        }
                        write!(out, "\x1b[0m\x1b[1;1H Saving a {SNAP_W}-character frame... ")?;
                        out.flush()?;
                        let text = match snapshot(ff, file, at, st.boost) {
                            Ok((p, h)) => format!("Saved {SNAP_W}x{h}: {}", p.display()),
                            Err(e) => format!("Error: {e}"),
                        };
                        write!(out, "\x1b[1;1H\x1b[2K {text} ")?;
                        out.flush()?;
                        thread::sleep(Duration::from_millis(2000));
                        paused += t.elapsed();
                        if let Some(a) = &audio {
                            a.sink.play();
                        }
                        out.write_all(b"\x1b[0m\x1b[2J")?;
                        rend.reset();
                    }
                    _ => {}
                }
            }
        }

        let (nw, nh) = terminal::size()?;
        if (nw, nh) != seen {
            seen = (nw, nh);
            since = Instant::now();
        }
        // dragging a window gives many sizes in a row: react once it stops changing
        if ((nw, nh) != (tw, th) && since.elapsed() >= Duration::from_millis(200)) || restart {
            tw = nw;
            th = nh;
            out.write_all(b"\x1b[0m\x1b[2J")?;
            rend.reset();
            let nd = fit(&info, tw, th, st);
            if nd != dims || restart {
                restart = false;
                let _ = vchild.kill();
                let _ = vchild.wait();
                let t = media(paused);
                match spawn_video(ff, file, t, nd.0, nd.1, fps, st) {
                    Some((c, r, e)) => {
                        vchild = c;
                        rx = r;
                        engine = e;
                    }
                    None => break,
                }
                dims = nd;
                base = t;
                n = 0;
            }
        }

        let Ok(frame) = rx.recv() else { break };
        let pts = base + n as f64 * fd;
        n += 1;
        let mt = media(paused);
        if mt > pts + fd {
            continue; // running late: skip the frame
        }
        let left = pts - media(paused);
        if left > 0.0 {
            thread::sleep(Duration::from_secs_f64(left));
        }
        let x0 = (tw as usize).saturating_sub(dims.0) / 2;
        let y0 = (th as usize).saturating_sub(dims.1) / 2;
        if st.detail {
            rend.draw_detail(&frame, dims.0, dims.1, x0, y0, st, out)?;
        } else {
            rend.draw(&frame, dims.0, dims.1, x0, y0, st, out)?;
        }
    }

    let _ = vchild.kill();
    let _ = vchild.wait();
    if let Some(a) = audio.as_mut() {
        a.sink.stop();
        let _ = a.child.kill();
        let _ = a.child.wait();
    }
    out.write_all(b"\x1b[0m\x1b[2J")?;
    // tell the menu if the chosen option did not work
    let note = match (st.render, engine) {
        (1, Engine::Both | Engine::AnyGpu) => Some("GPU mode did not fully work for this video: the CPU did part of the job."),
        (1 | 2, Engine::Cpu) => Some("The graphics card cannot handle this video: the CPU was used."),
        _ => None,
    };
    Ok(note.map(String::from))
}

// ---------- original in a separate window ----------

/// The real picture without characters: ffplay (ships with ffmpeg) in fullscreen.
fn play_original(ff: &Path, file: &Path) -> Option<String> {
    let name = format!("ffplay{}", std::env::consts::EXE_SUFFIX);
    let near = ff.with_file_name(&name);
    let ffplay = if near.is_file() { near } else { PathBuf::from("ffplay") };
    let status = cmd(&ffplay)
        .args(["-v", "quiet", "-autoexit", "-fs", "-window_title", "Runner 4.0", "-sws_flags", "lanczos", "-i"])
        .arg(file)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    match status {
        Ok(s) if s.success() => None,
        Ok(_) => Some("ffplay could not open this video.".into()),
        Err(_) => Some("ffplay not found (it ships with ffmpeg).".into()),
    }
}

// ---------- file selection ----------

#[cfg(windows)]
const FFMPEG_HELP: &str = "ffmpeg not found! Put ffmpeg.exe next to the program or run: winget install Gyan.FFmpeg";
#[cfg(not(windows))]
const FFMPEG_HELP: &str = "ffmpeg not found! Install the ffmpeg package (apt, dnf or pacman)";

const VIDEO_EXT: [&str; 5] = ["mp4", "mkv", "avi", "webm", "mov"];

#[cfg(windows)]
fn pick_video() -> Result<Option<PathBuf>, String> {
    Ok(rfd::FileDialog::new().add_filter("Video", &VIDEO_EXT).pick_file())
}

/// On Linux the system dialog is used: zenity (GNOME) or kdialog (KDE).
#[cfg(not(windows))]
fn pick_video() -> Result<Option<PathBuf>, String> {
    use std::os::unix::ffi::OsStringExt;
    // file masks are case-sensitive here, so list both spellings
    let masks: Vec<String> = VIDEO_EXT.iter().flat_map(|e| [format!("*.{e}"), format!("*.{}", e.to_uppercase())]).collect();
    let masks = masks.join(" ");
    let dialogs = [
        ("zenity", vec!["--file-selection".to_string(), format!("--file-filter=Video | {masks}")]),
        ("kdialog", vec!["--getopenfilename".to_string(), ".".to_string(), masks.clone()]),
    ];
    let screen = std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some();
    for (program, args) in dialogs {
        let Ok(o) = Command::new(program).args(&args).stdin(Stdio::null()).stderr(Stdio::null()).output() else {
            continue; // not installed
        };
        let mut path = o.stdout;
        if path.last() == Some(&b'\n') {
            path.pop();
        }
        if o.status.success() && !path.is_empty() {
            return Ok(Some(PathBuf::from(std::ffi::OsString::from_vec(path))));
        }
        if screen && o.status.code() == Some(1) {
            return Ok(None); // Cancel
        }
    }
    Err("No file dialog: install zenity or kdialog, or put the video into the program folder.".into())
}

// ---------- menu ----------

enum Item {
    File(usize),
    Browse,
    Res,
    Pixel,
    Detail,
    Speed,
    Render,
    Fps,
    Boost,
    Smooth,
    Quit,
}

fn put(buf: &mut Vec<u8>, row: usize, col: usize, s: &str) {
    let _ = write!(buf, "\x1b[{};{}H{}", row + 1, col + 1, s);
}

fn menu(out: &mut io::Stdout, ff: &Path, ffmpeg_present: bool) -> io::Result<()> {
    let mut files = scan_videos();
    let mut st = Settings { res: 3, fps: 0, boost: true, smooth: true, detail: false, speed: 1, render: 2, pixel: 1 };
    let mut sel = 0usize;
    let mut msg: Option<String> = if ffmpeg_present {
        None
    } else {
        Some(FFMPEG_HELP.into())
    };
    let cwd = std::env::current_dir().unwrap_or_default();
    let t0 = Instant::now();
    let mut last_size = (0, 0);
    let art: Vec<String> = (0..6).map(|i| format!("{}{}", ART_RUNNER[i], ART_VER[i])).collect();
    let art_w = art[0].chars().count();

    loop {
        let (tw, th) = terminal::size()?;
        let (tw, th) = (tw as usize, th as usize);
        let mut items: Vec<Item> = (0..files.len()).map(Item::File).collect();
        items.extend([Item::Browse, Item::Res, Item::Pixel, Item::Detail, Item::Speed, Item::Render, Item::Fps, Item::Boost, Item::Smooth, Item::Quit]);
        sel = sel.min(items.len() - 1);

        let mut b: Vec<u8> = Vec::new();
        if last_size != (tw, th) {
            b.extend_from_slice(b"\x1b[2J");
            last_size = (tw, th);
        }
        let t = t0.elapsed().as_secs_f32();
        // rainbow art title
        if tw >= art_w {
            let c0 = (tw - art_w) / 2;
            for (r, line) in art.iter().enumerate() {
                let mut s = String::new();
                for (x, ch) in line.chars().enumerate() {
                    if ch == ' ' {
                        s.push(' ');
                    } else {
                        let (rr, gg, bb) = hsv(x as f32 * 3.5 + r as f32 * 12.0 + t * 90.0, 0.85, 1.0);
                        s.push_str(&format!("\x1b[38;2;{rr};{gg};{bb}m{ch}"));
                    }
                }
                s.push_str("\x1b[0m");
                put(&mut b, 1 + r, c0, &s);
            }
        } else {
            put(&mut b, 1, tw.saturating_sub(12) / 2, "\x1b[1;96mRUNNER 4.0\x1b[0m");
        }
        let author = format!("Author: {AUTHOR}");
        put(&mut b, 7, tw.saturating_sub(author.chars().count()) / 2, &format!("\x1b[1;38;2;255;215;80m{author}\x1b[0m"));
        let sub = "ASCII Art video player  •  color  •  sound  •  one mp4";
        put(&mut b, 8, tw.saturating_sub(sub.chars().count()) / 2, &format!("\x1b[38;2;150;150;190m{sub}\x1b[0m"));

        let mut row = 10;
        let max_rows = th.saturating_sub(row + 5).max(3);
        let start = if sel >= max_rows { sel + 1 - max_rows } else { 0 };
        for (i, it) in items.iter().enumerate().skip(start).take(max_rows) {
            let label = match it {
                Item::File(k) => {
                    let p = &files[*k];
                    let rel = p.strip_prefix(&cwd).unwrap_or(p);
                    format!("►  {}", rel.display())
                }
                Item::Browse => "»  Choose another file...".to_string(),
                Item::Res => format!("•  Resolution: {}", RES_NAMES[st.res]),
                Item::Pixel => format!("•  4K pixel size: {}", PIXEL_NAMES[st.pixel]),
                Item::Detail => format!("•  FULL DETAIL: {}", if st.detail { "ON (whole window)" } else { "OFF" }),
                Item::Speed => format!("•  Optimization: {}", SPEED_NAMES[st.speed]),
                Item::Render => format!("•  Render: {}", RENDER_NAMES[st.render]),
                Item::Fps => format!("•  Frame rate: {}", FPS_NAMES[st.fps]),
                Item::Boost => format!("•  Bright colors: {}", if st.boost { "ON" } else { "OFF" }),
                Item::Smooth => format!("•  Smoothing: {}", if st.smooth { "ON" } else { "OFF" }),
                Item::Quit => "×  Exit".to_string(),
            };
            let label: String = label.chars().take(tw.saturating_sub(8)).collect();
            let w = 64.min(tw.saturating_sub(4)).max(label.chars().count() + 4);
            let pad = w.saturating_sub(label.chars().count() + 2);
            let col = tw.saturating_sub(w) / 2;
            let line = if i == sel {
                let (r, g, bl) = hsv(t * 90.0, 0.7, 0.55);
                format!("\x1b[1;97;48;2;{r};{g};{bl}m  {label}{}\x1b[0m", " ".repeat(pad))
            } else {
                format!("\x1b[38;2;200;200;220m  {label}\x1b[0m{}", " ".repeat(pad))
            };
            put(&mut b, row, col, &line);
            row += 1;
        }
        if files.is_empty() {
            put(&mut b, row, 4, "\x1b[38;2;255;200;80mNo video files in the folder: use \"Choose another file\"\x1b[0m");
        }
        let hint = "↑↓ select   Enter/←→ ok   F11 fullscreen   Esc exit   |   player: Space pause, D detail, S 10000 frame, Q menu";
        put(&mut b, th.saturating_sub(2), tw.saturating_sub(hint.chars().count()) / 2, &format!("\x1b[38;2;110;110;140m{hint}\x1b[0m"));
        put(&mut b, th.saturating_sub(3), 0, "\x1b[2K");
        if let Some(m) = &msg {
            put(&mut b, th.saturating_sub(3), 2, &format!("\x1b[1;91m{m}\x1b[0m"));
        }
        out.write_all(&b)?;
        out.flush()?;

        if !event::poll(Duration::from_millis(50))? {
            continue;
        }
        let Event::Key(k) = event::read()? else { continue };
        if k.kind != KeyEventKind::Press {
            continue;
        }
        let activate = |code: KeyCode| matches!(code, KeyCode::Enter | KeyCode::Right | KeyCode::Left | KeyCode::Char(' '));
        if is_ctrl_c(&k) {
            return Ok(());
        }
        match k.code {
            KeyCode::Up => sel = if sel == 0 { items.len() - 1 } else { sel - 1 },
            KeyCode::Down => sel = (sel + 1) % items.len(),
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('Q') | KeyCode::Char('\u{439}') | KeyCode::Char('\u{419}') => return Ok(()),
            KeyCode::F(11) => toggle_fullscreen(),
            c if activate(c) => match items[sel] {
                Item::File(i) => {
                    if !ffmpeg_present && !ffmpeg_ok(ff) {
                        continue;
                    }
                    let path = files[i].clone();
                    msg = if st.res == RES_ORIGINAL {
                        play_original(ff, &path)
                    } else if st.res == RES_4K {
                        // 4K: tiny font while the video plays; characters or pixels follow the detail setting
                        let font = SmallFont::apply(PIXEL_HEIGHTS[st.pixel]);
                        let mut note = play(out, ff, &path, &mut st)?;
                        if font.is_none() && note.is_none() {
                            note = Some("This console does not allow changing the font: shrink it by hand (Ctrl and minus).".into());
                        }
                        drop(font);
                        execute!(out, terminal::LeaveAlternateScreen, terminal::EnterAlternateScreen, cursor::Hide)?;
                        note
                    } else {
                        play(out, ff, &path, &mut st)?
                    };
                    // drop key presses collected during playback
                    while event::poll(Duration::ZERO)? {
                        let _ = event::read()?;
                    }
                    out.write_all(b"\x1b[2J")?;
                    last_size = (0, 0);
                }
                Item::Browse => {
                    match pick_video() {
                        Ok(Some(p)) => {
                            if !files.contains(&p) {
                                files.push(p.clone());
                            }
                            sel = files.iter().position(|f| *f == p).unwrap_or(0);
                        }
                        Ok(None) => {}
                        Err(e) => msg = Some(e),
                    }
                    last_size = (0, 0);
                }
                Item::Res => st.res = if k.code == KeyCode::Left { (st.res + RES_NAMES.len() - 1) % RES_NAMES.len() } else { (st.res + 1) % RES_NAMES.len() },
                Item::Pixel => st.pixel = if k.code == KeyCode::Left { (st.pixel + 2) % 3 } else { (st.pixel + 1) % 3 },
                Item::Detail => st.detail = !st.detail,
                Item::Speed => st.speed = if k.code == KeyCode::Left { (st.speed + 2) % 3 } else { (st.speed + 1) % 3 },
                Item::Render => st.render = if k.code == KeyCode::Left { (st.render + 2) % 3 } else { (st.render + 1) % 3 },
                Item::Fps => st.fps = if k.code == KeyCode::Left { (st.fps + 2) % 3 } else { (st.fps + 1) % 3 },
                Item::Boost => st.boost = !st.boost,
                Item::Smooth => st.smooth = !st.smooth,
                Item::Quit => return Ok(()),
            },
            _ => {}
        }
    }
}

fn main() -> io::Result<()> {
    // enables ANSI sequences on Windows; Linux terminals support them already
    #[cfg(windows)]
    let _ = crossterm::ansi_support::supports_ansi();
    let ff = find_ffmpeg();
    // runner4.exe --snapshot <video> [second]
    let args: Vec<String> = std::env::args().collect();
    if args.len() >= 3 && args[1] == "--snapshot" {
        let t = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(0.0);
        match snapshot(&ff, Path::new(&args[2]), t, true) {
            Ok((p, h)) => println!("{SNAP_W}x{h}: {}", p.display()),
            Err(e) => eprintln!("Error: {e}"),
        }
        return Ok(());
    }
    #[cfg(windows)]
    {
        #[link(name = "winmm")]
        extern "system" {
            fn timeBeginPeriod(ms: u32) -> u32;
        }
        // 1 ms timer precision (active while the program runs)
        unsafe { timeBeginPeriod(1) };
    }
    let present = ffmpeg_ok(&ff);
    let mut out = io::stdout();
    #[cfg(windows)]
    if let Ok((c, r)) = terminal::size() {
        if c < 214 || r < 61 {
            let _ = execute!(out, terminal::SetSize(c.max(214), r.max(61)));
        }
    }
    // if the program crashes, give the terminal back in a usable state
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = execute!(io::stdout(), cursor::Show, terminal::LeaveAlternateScreen);
        let _ = terminal::disable_raw_mode();
        hook(info);
    }));
    terminal::enable_raw_mode()?;
    execute!(out, terminal::EnterAlternateScreen, cursor::Hide, terminal::SetTitle("Runner 4.0 — ASCII Player"))?;
    let res = menu(&mut out, &ff, present);
    let _ = execute!(out, cursor::Show, terminal::LeaveAlternateScreen);
    let _ = terminal::disable_raw_mode();
    let _ = out.write_all(b"\x1b[0m");
    res
}

