//! Window host: event loop, surface, clipboard, input method and the bridge
//! to screen readers. Draws only when something changes; an idle window uses
//! no CPU or GPU time.

use std::collections::VecDeque;
use std::io::Write as _;
use std::sync::Arc;
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key as WKey, KeyCode, NamedKey, PhysicalKey};
use winit::window::Theme as WinitTheme;
use winit::window::{CursorIcon, Window, WindowId};

use crate::clipboard::Clipboard;
use crate::color::Color;
use crate::context::{Context, Cursor, HostCommand, Waker};
use crate::geometry::{Rect, vec2};
pub use crate::gpu::{FrameStats, Quality};
use crate::gpu::{Gpu, Renderer};
use crate::input::{Event, Key, Modifiers};

/// Timings of recent frames, passed to [`App::update`].
///
/// `ui_ms`, `encode_ms`, `interval_ms` and `gpu.gpu_ms` are smoothed over
/// many frames, which suits a readout. To find a hitch, look at [`Self::last`]
/// and [`Self::peak`], or set the environment variable `RUST_GLASS_TRACE` to a
/// file name to have every frame written there.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameInfo {
    /// Time spent in UI code and building the draw list, in milliseconds.
    pub ui_ms: f32,
    /// Time spent sending the frame to the GPU, in milliseconds.
    pub encode_ms: f32,
    /// What the renderer did.
    pub gpu: FrameStats,
    /// Time between frames while animating, in milliseconds.
    pub interval_ms: f32,
    /// The last frame, not smoothed.
    pub last: FrameTimes,
    /// The slowest values of the frames in the last two seconds.
    pub peak: FrameTimes,
}

/// Timings of one frame, or the largest of several. See [`FrameInfo`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameTimes {
    /// Time in UI code and building the draw list, in milliseconds.
    pub ui_ms: f32,
    /// Time sending the frame to the GPU, in milliseconds.
    pub encode_ms: f32,
    /// GPU time in milliseconds, where the GPU can measure it. The GPU
    /// reports it a frame or two late.
    pub gpu_ms: Option<f32>,
    /// Time since the frame before, in milliseconds. 0 after an idle gap.
    pub interval_ms: f32,
}

impl FrameTimes {
    fn max(self, o: FrameTimes) -> FrameTimes {
        FrameTimes {
            ui_ms: self.ui_ms.max(o.ui_ms),
            encode_ms: self.encode_ms.max(o.encode_ms),
            gpu_ms: match (self.gpu_ms, o.gpu_ms) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            },
            interval_ms: self.interval_ms.max(o.interval_ms),
        }
    }
}

/// The largest timings of the last two seconds.
#[derive(Default)]
pub(crate) struct Peaks(VecDeque<(f64, FrameTimes)>);

impl Peaks {
    pub(crate) fn add(&mut self, time: f64, t: FrameTimes) -> FrameTimes {
        self.0.push_back((time, t));
        while self.0.front().is_some_and(|(at, _)| time - at > 2.0) {
            self.0.pop_front();
        }
        self.0.iter().fold(FrameTimes::default(), |m, (_, t)| m.max(*t))
    }
}

/// Your application. [`run`] calls it to draw each frame.
pub trait App {
    /// Use native window frames unless the application draws its own.
    fn decorations(&self) -> bool { true }
    /// Corner radius of the window in points, for an application that draws its
    /// own frame. Corners stay square when maximized, in full screen and where
    /// the surface cannot be transparent. Read when the window is created.
    fn corner_radius(&self) -> f32 { 0.0 }
    /// Minimum time between scheduled frames. None allows display refresh rate.
    fn frame_limit(&self) -> Option<Duration> { None }
    /// How much larger than usual the interface is drawn. It stops where the window
    /// would have less room than [`Options::min_size`].
    fn zoom(&self) -> f32 { 1.0 }
    /// Opt in to servicing background work without drawing a minimized window.
    fn minimized_interval(&self) -> Option<Duration> { None }
    /// The interface shows what is behind the window, so frames must not wait in a queue
    /// while it moves. During a drag Windows runs a loop of its own that leaves no room for
    /// scheduled frames; then a [`Waker`] draws at once.
    fn follows_window(&self) -> bool { false }
    /// Service non-visual work at the interval requested above.
    fn minimized_update(&mut self) {}
    /// Retain the host window when native integration needs a live window handle.
    /// Called again when a window that Wayland had to destroy to hide it is back.
    fn host_window(&mut self, window: Arc<Window>) { self.window_created(&window); }
    /// The window is about to be destroyed, because Wayland cannot hide one or the app
    /// ends there. Drop every handle from [`Self::host_window`], or it stays open.
    fn window_dropped(&mut self) {}
    /// A [`Waker`] was used. Runs at once, also while the window is hidden or gets no frames.
    fn woken(&mut self, _ctx: &mut Context) {}
    /// Called last, when the window is gone. Slow goodbyes belong here.
    fn closed(&mut self) {}
    /// Called once, before the first frame. Load images here.
    fn setup(&mut self, _ctx: &mut Context) {}
    /// Describes the whole interface for this frame. Runs only when something
    /// changed or an animation is running.
    fn update(&mut self, ctx: &mut Context, info: &FrameInfo);
    /// Called when a file is dropped on the window.
    fn file_dropped(&mut self, _ctx: &mut Context, _path: &std::path::Path) {}
    /// Called when the user closes the window. Return `false` to keep the
    /// app running, for example after hiding the window with
    /// [`Context::hide_window`] to keep it in the tray.
    fn close_requested(&mut self, _ctx: &mut Context) -> bool {
        true
    }
    /// Called once with the window, after it is created and before it is
    /// shown. It gives the platform handle for calls rust-glass does not make
    /// itself, through `winit::raw_window_handle::HasWindowHandle`.
    fn window_created(&mut self, _window: &winit::window::Window) {}
}

/// An image for the window and the task bar, in RGBA order with 8 bits per
/// channel.
#[derive(Clone, Debug)]
pub struct WindowIcon {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// The pixels, row by row.
    pub rgba: Vec<u8>,
}

/// Settings of the window opened by [`run`].
#[derive(Clone, Debug)]
pub struct Options {
    /// Window title.
    pub title: String,
    /// Wayland app id and X11 window class: the name of the `.desktop` file.
    pub app_id: String,
    /// Initial size in points. The window is made smaller if the screen is.
    pub size: (f32, f32),
    /// Smallest size in points.
    pub min_size: (f32, f32),
    /// Wait for the display refresh before showing a frame.
    pub vsync: bool,
    /// Prefer the integrated GPU on machines with two. With `false` the system
    /// chooses. That is the default on Windows, where the first GPU is usually
    /// the one driving the main display and Settings > Display > Graphics can
    /// change it per app.
    pub low_power: bool,
    /// Show the window once the first frame is ready. With `false` the app
    /// starts hidden and shows it with [`Context::show_window`].
    pub visible: bool,
    /// Icon of the window and the task bar. Windows and X11 only.
    pub icon: Option<WindowIcon>,
    /// The title bar follows [`Theme::dark`](crate::Theme::dark): a dark
    /// title bar on a dark theme.
    pub title_bar_follows_theme: bool,
    /// Title bar background for the light and the dark theme. Windows 11
    /// only; elsewhere the system draws the title bar.
    pub title_bar_colors: Option<[Color; 2]>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            title: "rust-glass".into(),
            app_id: String::new(),
            size: (1180.0, 780.0),
            min_size: (480.0, 360.0),
            vsync: true,
            low_power: !cfg!(windows),
            visible: true,
            icon: None,
            title_bar_follows_theme: true,
            title_bar_colors: None,
        }
    }
}

/// Events sent to the event loop from other threads.
#[derive(Debug)]
pub(crate) enum HostEvent {
    Access(accesskit_winit::Event),
    Wake,
}

impl From<accesskit_winit::Event> for HostEvent {
    fn from(e: accesskit_winit::Event) -> Self {
        HostEvent::Access(e)
    }
}

/// Writes frames to the file named by `RUST_GLASS_TRACE`.
struct Trace {
    out: std::io::BufWriter<std::fs::File>,
    /// First input since the last frame, and what it was.
    input: Option<(Instant, &'static str)>,
}

impl Trace {
    fn open() -> Option<Self> {
        let path = std::env::var_os("RUST_GLASS_TRACE")?;
        match std::fs::File::create(&path) {
            Ok(f) => Some(Trace { out: std::io::BufWriter::new(f), input: None }),
            Err(e) => {
                log::warn!("cannot write the trace to {}: {e}", path.to_string_lossy());
                None
            }
        }
    }
}

/// Runs one frame of UI code, again when sizes were guessed.
pub(crate) fn run_ui(
    ctx: &mut Context,
    app: &mut dyn App,
    info: &FrameInfo,
    size: crate::geometry::Vec2,
    ppp: f32,
    time: f64,
    events: &[Event],
) {
    ctx.begin_frame(size, ppp, time, events);
    app.update(ctx, info);
    ctx.end_frame();
    let mut tries = 0;
    while ctx.wants_relayout() && tries < 3 {
        tries += 1;
        ctx.begin_frame(size, ppp, time, &[]);
        app.update(ctx, info);
        ctx.end_frame();
    }
    if ctx.wants_relayout() {
        ctx.request_repaint();
    }
}

struct Live {
    window: Arc<Window>,
    gpu: Gpu,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    renderer: Option<Renderer>,
    raster: Option<crate::raster::Raster>,
    /// Radius of the window corners in points, 0 for a surface without alpha.
    corner: f32,
    /// Whether a new frame can replace the one that waits for the display.
    mailbox: bool,
    cursor: Cursor,
    cursor_hidden: bool,
    access: accesskit_winit::Adapter,
    /// Caret rectangle given to the input method, `None` while no field has focus.
    ime: Option<Rect>,
    /// Last settled DPI scale factor (before any in-flight monitor transition).
    settled_scale: f64,
    /// Last settled monitor (position + physical size).
    settled_monitor: Option<(PhysicalPosition<i32>, PhysicalSize<u32>)>,
    /// Last settled non-maximized inner size on `settled_monitor`.
    settled_size: PhysicalSize<u32>,
    /// Destination monitor detected while a drag is still in progress.
    pending_monitor: Option<(PhysicalPosition<i32>, PhysicalSize<u32>)>,
}

/// What outlives a destroyed window, so that images and glyphs are still there in the next one.
struct Parked {
    gpu: Gpu,
    config: wgpu::SurfaceConfiguration,
    renderer: Option<Renderer>,
}

fn present_mode(vsync: bool) -> wgpu::PresentMode {
    if vsync { wgpu::PresentMode::AutoVsync } else { wgpu::PresentMode::AutoNoVsync }
}

fn round_corners(window: &Window, caps: &wgpu::SurfaceCapabilities, config: &mut wgpu::SurfaceConfiguration, radius: f32) -> f32 {
    if radius <= 0.0 {
        return 0.0;
    }
    if caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::PreMultiplied) {
        config.alpha_mode = wgpu::CompositeAlphaMode::PreMultiplied;
        return radius;
    }
    config.alpha_mode = wgpu::CompositeAlphaMode::Auto;
    window.set_transparent(false);
    0.0
}

/// Wayland has no way to hide a window.
fn hides_by_closing(_el: &ActiveEventLoop) -> bool {
    #[cfg(target_os = "linux")]
    return winit::platform::wayland::ActiveEventLoopExtWayland::is_wayland(_el);
    #[cfg(not(target_os = "linux"))]
    false
}

/// Ends what a destroyed window was in the middle of, so that it does not go on in the next one.
fn abandoned_input() -> Vec<Event> {
    vec![Event::Focus(false), Event::PointerLeft, Event::Modifiers(Modifiers::default()), Event::Preedit(String::new(), None)]
}

#[test]
fn a_press_does_not_outlive_its_window() {
    let mut input = crate::input::Input::new();
    let ctrl = Modifiers { ctrl: true, command: true, ..Default::default() };
    input.begin(&[Event::PointerMoved(vec2(9.0, 9.0)), Event::PointerDown, Event::Modifiers(ctrl)], 0.0);
    assert!(input.down);
    input.begin(&abandoned_input(), 1.0);
    assert!(!input.down && input.pointer.is_none(), "the release must not click what was under the pointer");
    assert_eq!(input.modifiers, Modifiers::default());
}

/// A window shows the same frame at most this long, should the system have lost it unnoticed.
const SHOWN_FOR: Duration = Duration::from_secs(5);
/// Frames that may wait for the display.
const FRAME_QUEUE: u32 = 2;
/// Shortest time between frames that nothing paces, neither the GPU surface nor a known display.
const UNPACED_INTERVAL: Duration = Duration::from_micros(16666);

/// Minimum time between frames. A frame that never reached the GPU surface
/// (software rendering, a frame like the last one, or a surface with nothing
/// to present to) returns at once, so an uncapped frame rate would spin the
/// event loop. It waits for one `refresh` of the display, so that motion which
/// goes on after a frame was left out keeps the full rate. Explicit limits
/// (60/90 fps or Energy saver) are honored even when the surface is unpaced.
fn frame_interval(limit: Option<Duration>, paced: bool, refresh: Option<Duration>) -> Option<Duration> {
    if paced { limit } else { limit.or(refresh).or(Some(UNPACED_INTERVAL)) }
}

/// Time between two refreshes of the display that `window` is on.
fn refresh_interval(window: &Window) -> Option<Duration> {
    let millihertz = window.current_monitor()?.refresh_rate_millihertz()?;
    (millihertz >= 1000).then(|| Duration::from_secs_f64(1000.0 / f64::from(millihertz)))
}

#[test]
fn frames_the_surface_does_not_pace_are_limited() {
    let eco = Duration::from_micros(33333);
    let fps90 = Duration::from_micros(11111);
    let hz144 = Some(Duration::from_micros(6944));
    assert_eq!(frame_interval(None, true, hz144), None);
    assert_eq!(frame_interval(Some(eco), true, hz144), Some(eco));
    assert_eq!(frame_interval(None, false, hz144), hz144, "a frame that was left out does not slow the next one");
    assert_eq!(frame_interval(None, false, None), Some(UNPACED_INTERVAL));
    assert_eq!(frame_interval(Some(eco), false, hz144), Some(eco));
    assert_eq!(frame_interval(Some(fps90), false, None), Some(fps90));
}

/// Pixels per point of a window of `size` pixels, with the zoom of the app as far as it leaves
/// the window `min` points. A tiled window can be smaller than allowed, and shrinks what it shows.
fn pixels_per_point(size: PhysicalSize<u32>, scale: f64, zoom: f32, min: (f32, f32)) -> f32 {
    let scale = scale as f32;
    let room = (size.width as f32 / min.0).min(size.height as f32 / min.1) / scale;
    scale * zoom.min(room.max(0.5))
}

#[test]
fn zoom_leaves_room_for_the_smallest_window() {
    let ppp = |w, h, scale, zoom| pixels_per_point(PhysicalSize::new(w, h), scale, zoom, (760.0, 540.0));
    assert_eq!(ppp(1520, 1080, 1.0, 1.5), 1.5);
    assert_eq!(ppp(1520, 1080, 1.0, 3.0), 2.0);
    assert_eq!(ppp(1520, 1080, 2.0, 1.5), 2.0, "no room, and the scale of the display stays");
    assert_eq!(ppp(608, 432, 1.0, 1.0), 0.8, "a tiled window can be smaller than allowed");
    assert_eq!(ppp(100, 100, 1.0, 1.0), 0.5, "but it stays readable");
    assert_eq!(ppp(400, 300, 1.0, 0.5), 0.5);
}

fn numpad_digit(physical: PhysicalKey) -> Option<char> {
    match physical {
        PhysicalKey::Code(KeyCode::Numpad0) => Some('0'),
        PhysicalKey::Code(KeyCode::Numpad1) => Some('1'),
        PhysicalKey::Code(KeyCode::Numpad2) => Some('2'),
        PhysicalKey::Code(KeyCode::Numpad3) => Some('3'),
        PhysicalKey::Code(KeyCode::Numpad4) => Some('4'),
        PhysicalKey::Code(KeyCode::Numpad5) => Some('5'),
        PhysicalKey::Code(KeyCode::Numpad6) => Some('6'),
        PhysicalKey::Code(KeyCode::Numpad7) => Some('7'),
        PhysicalKey::Code(KeyCode::Numpad8) => Some('8'),
        PhysicalKey::Code(KeyCode::Numpad9) => Some('9'),
        _ => None,
    }
}

/// Decodes Windows Alt+Numpad codes: leading `0` uses ANSI CP1252, otherwise OEM CP850.
fn decode_alt_code(digits: &str) -> Option<char> {
    const CP1252_80_9F: [char; 32] = [
        '\u{20AC}', '\0', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
        '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\0', '\u{017D}', '\0',
        '\0', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
        '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\0', '\u{017E}', '\u{0178}',
    ];
    const CP850_80_FF: [char; 128] = [
        '\u{00C7}', '\u{00FC}', '\u{00E9}', '\u{00E2}', '\u{00E4}', '\u{00E0}', '\u{00E5}', '\u{00E7}',
        '\u{00EA}', '\u{00EB}', '\u{00E8}', '\u{00EF}', '\u{00EE}', '\u{00EC}', '\u{00C4}', '\u{00C5}',
        '\u{00C9}', '\u{00E6}', '\u{00C6}', '\u{00F4}', '\u{00F6}', '\u{00F2}', '\u{00FB}', '\u{00F9}',
        '\u{00FF}', '\u{00D6}', '\u{00DC}', '\u{00F8}', '\u{00A3}', '\u{00D8}', '\u{00D7}', '\u{0192}',
        '\u{00E1}', '\u{00ED}', '\u{00F3}', '\u{00FA}', '\u{00F1}', '\u{00D1}', '\u{00AA}', '\u{00BA}',
        '\u{00BF}', '\u{00AE}', '\u{00AC}', '\u{00BD}', '\u{00BC}', '\u{00A1}', '\u{00AB}', '\u{00BB}',
        '\u{2591}', '\u{2592}', '\u{2593}', '\u{2502}', '\u{2524}', '\u{00C1}', '\u{00C2}', '\u{00C0}',
        '\u{00A9}', '\u{2563}', '\u{2551}', '\u{2557}', '\u{255D}', '\u{00A2}', '\u{00A5}', '\u{2510}',
        '\u{2514}', '\u{2534}', '\u{252C}', '\u{251C}', '\u{2500}', '\u{253C}', '\u{00E3}', '\u{00C3}',
        '\u{255A}', '\u{2554}', '\u{2569}', '\u{2566}', '\u{2560}', '\u{2550}', '\u{256C}', '\u{00A4}',
        '\u{00F0}', '\u{00D0}', '\u{00CA}', '\u{00CB}', '\u{00C8}', '\u{0131}', '\u{00CD}', '\u{00CE}',
        '\u{00CF}', '\u{2518}', '\u{250C}', '\u{2588}', '\u{2584}', '\u{00A6}', '\u{00CC}', '\u{2580}',
        '\u{00D3}', '\u{00DF}', '\u{00D4}', '\u{00D2}', '\u{00F5}', '\u{00D5}', '\u{00B5}', '\u{00FE}',
        '\u{00DE}', '\u{00DA}', '\u{00DB}', '\u{00D9}', '\u{00FD}', '\u{00DD}', '\u{00AF}', '\u{00B4}',
        '\u{00AD}', '\u{00B1}', '\u{2017}', '\u{00BE}', '\u{00B6}', '\u{00A7}', '\u{00F7}', '\u{00B8}',
        '\u{00B0}', '\u{00A8}', '\u{00B7}', '\u{00B9}', '\u{00B3}', '\u{00B2}', '\u{25A0}', '\u{00A0}',
    ];
    let n: u32 = digits.parse().ok()?;
    if digits.is_empty() || n == 0 {
        return None;
    }
    if digits.starts_with('0') {
        match n {
            32..=126 | 160..=255 => char::from_u32(n),
            128..=159 => {
                let c = CP1252_80_9F[(n - 128) as usize];
                (c != '\0').then_some(c)
            }
            n if n > 255 => char::from_u32(n).filter(|c| !c.is_control()),
            _ => None,
        }
    } else {
        match n {
            32..=126 => char::from_u32(n),
            128..=255 => Some(CP850_80_FF[(n - 128) as usize]),
            n if n > 255 => char::from_u32(n).filter(|c| !c.is_control()),
            _ => None,
        }
    }
}

#[test]
fn decodes_windows_alt_codes() {
    assert_eq!(decode_alt_code("164"), Some('ñ'));
    assert_eq!(decode_alt_code("165"), Some('Ñ'));
    assert_eq!(decode_alt_code("160"), Some('á'));
    assert_eq!(decode_alt_code("130"), Some('é'));
    assert_eq!(decode_alt_code("161"), Some('í'));
    assert_eq!(decode_alt_code("162"), Some('ó'));
    assert_eq!(decode_alt_code("163"), Some('ú'));
    assert_eq!(decode_alt_code("168"), Some('¿'));
    assert_eq!(decode_alt_code("173"), Some('¡'));
    assert_eq!(decode_alt_code("64"), Some('@'));
    assert_eq!(decode_alt_code("0241"), Some('ñ'));
    assert_eq!(decode_alt_code("0209"), Some('Ñ'));
    assert_eq!(decode_alt_code("0128"), Some('€'));
    assert_eq!(decode_alt_code(""), None);
    assert_eq!(decode_alt_code("0"), None);
    assert_eq!(numpad_digit(PhysicalKey::Code(KeyCode::Numpad1)), Some('1'));
    assert_eq!(numpad_digit(PhysicalKey::Code(KeyCode::Digit1)), None);
}

struct Host<A: App> {
    app: A,
    ctx: Context,
    options: Options,
    live: Option<Live>,
    /// Set instead of `live` while the window is hidden on Wayland.
    parked: Option<Parked>,
    proxy: EventLoopProxy<HostEvent>,
    events: Vec<Event>,
    start: Instant,
    last: Instant,
    info: FrameInfo,
    clipboard: Option<Clipboard>,
    redraw: bool,
    /// We asked for the frame, not the system, which does so when the window lost what it showed.
    asked: bool,
    /// The next frame reaches the window even when it is the same.
    present: bool,
    /// What the last frame was made of.
    last_data: (u64, u32),
    shown: Instant,
    was_animating: bool,
    /// The last frame reached the GPU surface, whose present mode paces the next.
    paced: bool,
    error: Option<String>,
    /// Digits typed while holding Alt on Windows (e.g. Alt+164 -> `ñ`).
    alt_code: String,
    /// When the app asked for a frame with `request_repaint_after`.
    wake_at: Option<Instant>,
    peaks: Peaks,
    trace: Option<Trace>,
    window_dark: Option<bool>,
}

/// Opens a window and runs `app` until the window closes.
///
/// # Errors
///
/// Returns an error when the window or the GPU cannot be set up.
pub fn run(options: Options, app: impl App + 'static) -> Result<(), String> {
    let start = Instant::now();
    let el = EventLoop::<HostEvent>::with_user_event().build().map_err(|e| e.to_string())?;
    let proxy = el.create_proxy();
    let wake_proxy = proxy.clone();
    let ctx = Context::new_with_text(crate::text::TextEngine::new_deferred(move || {
        let _ = wake_proxy.send_event(HostEvent::Wake);
    }));
    let mut host = Host {
        app,
        ctx,
        options,
        live: None,
        parked: None,
        proxy,
        events: Vec::new(),
        start,
        last: Instant::now(),
        info: FrameInfo::default(),
        clipboard: None,
        redraw: true,
        asked: false,
        present: true,
        last_data: (0, 0),
        shown: Instant::now(),
        was_animating: false,
        paced: false,
        error: None,
        alt_code: String::new(),
        wake_at: None,
        peaks: Peaks::default(),
        trace: Trace::open(),
        window_dark: None,
    };
    let ran = el.run_app(&mut host).map_err(|e| e.to_string());
    host.app.closed();
    ran?;
    match host.error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

impl<A: App> Host<A> {
    fn open_window(&mut self, el: &ActiveEventLoop) -> Result<(Arc<Window>, accesskit_winit::Adapter), String> {
        let o = &self.options;
        let attrs = Window::default_attributes()
            .with_decorations(self.app.decorations())
            .with_transparent(self.app.corner_radius() > 0.0)
            .with_title(&o.title)
            .with_inner_size(LogicalSize::new(o.size.0, o.size.1))
            .with_min_inner_size(LogicalSize::new(o.min_size.0, o.min_size.1))
            // Shown after the first frame, so there is no flash.
            .with_visible(false);
        #[cfg(target_os = "linux")]
        let attrs = winit::platform::wayland::WindowAttributesExtWayland::with_name(attrs, &o.app_id, &o.app_id);
        let attrs = match &o.icon {
            Some(i) => match winit::window::Icon::from_rgba(i.rgba.clone(), i.width, i.height) {
                Ok(icon) => {
                    #[cfg(windows)]
                    let attrs = {
                        use winit::platform::windows::WindowAttributesExtWindows;
                        // winit sets only ICON_SMALL from with_window_icon; the
                        // taskbar button uses ICON_BIG and needs this as well.
                        attrs
                            .with_window_icon(Some(icon.clone()))
                            .with_taskbar_icon(Some(icon))
                    };
                    #[cfg(not(windows))]
                    let attrs = attrs.with_window_icon(Some(icon));
                    attrs
                }
                Err(e) => {
                    log::warn!("window icon: {e}");
                    attrs
                }
            },
            None => attrs,
        };
        let window = Arc::new(el.create_window(attrs).map_err(|e| e.to_string())?);
        // Must exist before the window is shown.
        let access = accesskit_winit::Adapter::with_event_loop_proxy(el, &window, self.proxy.clone());
        fit_on_screen(&window);
        Ok((window, access))
    }

    fn create(&mut self, el: &ActiveEventLoop) -> Result<Live, String> {
        let (window, access) = self.open_window(el)?;
        let o = &self.options;
        let proxy = self.proxy.clone();
        self.ctx.set_waker(Waker(Arc::new(move || {
            let _ = proxy.send_event(HostEvent::Wake);
        })));
        let open = |instance: wgpu::Instance, software: bool| {
            let surface = instance.create_surface(window.clone()).map_err(|e| e.to_string())?;
            let gpu = if software {
                Gpu::new_software(instance, Some(&surface), o.low_power)?
            } else {
                Gpu::new(instance, Some(&surface), o.low_power)?
            };
            Ok::<_, String>((gpu, surface))
        };
        // Prefer the native DX12 stack on Windows, then Vulkan, then WARP.
        // Some third-party Vulkan drivers crash while creating the device even
        // though DX12 works, so DX12 is the safer default.
        let (gpu, surface) = if cfg!(windows) && std::env::var_os("WGPU_BACKEND").is_none() {
            let dx = open(Gpu::instance_for(wgpu::Backends::DX12), false);
            match dx {
                Ok((gpu, surface)) if gpu.adapter.get_info().device_type != wgpu::DeviceType::Cpu => {
                    (gpu, surface)
                }
                dx_soft => {
                    let vk = open(Gpu::instance_for(wgpu::Backends::VULKAN), false);
                    match vk {
                        Ok((gpu, surface))
                            if gpu.adapter.get_info().device_type != wgpu::DeviceType::Cpu =>
                        {
                            (gpu, surface)
                        }
                        vk_soft => dx_soft
                            .ok()
                            .or(vk_soft.ok())
                            .or_else(|| open(Gpu::instance_for(wgpu::Backends::DX12), true).ok())
                            .or_else(|| open(Gpu::instance_for(wgpu::Backends::VULKAN), true).ok())
                            .ok_or_else(|| {
                                "no usable Windows graphics adapter (DX12/Vulkan/WARP failed)"
                                    .to_string()
                            })?,
                    }
                }
            }
        } else {
            match open(Gpu::instance(), false) {
                Ok(gpu) => gpu,
                Err(_) => open(Gpu::instance(), true)?,
            }
        };
        let info = gpu.adapter.get_info();
        self.ctx.paint.software = info.device_type == wgpu::DeviceType::Cpu
            || info.name.contains("Microsoft Basic Render");
        let caps = surface.get_capabilities(&gpu.adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| matches!(f, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm))
            .unwrap_or(caps.formats[0]);
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&gpu.adapter, size.width.max(1), size.height.max(1))
            .ok_or("the surface is not supported by the adapter")?;
        config.format = format;
        let cpu = cfg!(windows) && self.ctx.paint.software;
        config.present_mode = present_mode(o.vsync);
        // With one frame, the processor and the graphics card take turns, and both have to be done
        // within a single refresh. That is 8 ms at 120 Hz, and a miss halves the rate.
        config.desired_maximum_frame_latency = FRAME_QUEUE;
        let corner = round_corners(&window, &caps, &mut config, self.app.corner_radius());
        if !cpu { surface.configure(&gpu.device, &config); }
        let renderer = (!cpu).then(|| Renderer::new(&gpu, format));
        let raster = cpu.then(crate::raster::Raster::default);
        log::info!("rendering on {}", gpu.describe());
        self.ctx.graphics = format!("{}, {:?}, {:?}, driver {} {}", info.name, info.device_type, info.backend, info.driver, info.driver_info).trim_end().trim_end_matches(", driver").into();
        let settled_scale = window.scale_factor().max(0.25);
        let settled_monitor = monitor_key(&window);
        let settled_size = window.inner_size();
        let mailbox = caps.present_modes.contains(&wgpu::PresentMode::Mailbox);
        Ok(Live { window, gpu, surface, config, renderer, raster, corner, mailbox, cursor: Cursor::Default, cursor_hidden: false, access, ime: None, settled_scale, settled_monitor, settled_size, pending_monitor: None })
    }

    fn hide(&mut self, el: &ActiveEventLoop) {
        if !hides_by_closing(el) {
            if let Some(l) = &self.live {
                l.window.set_visible(false);
            }
            return;
        }
        let Some(Live { window, gpu, config, renderer, .. }) = self.live.take() else { return };
        if window.fullscreen().is_none() {
            let size = window.inner_size().to_logical(window.scale_factor());
            self.options.size = (size.width, size.height);
        }
        self.app.window_dropped();
        self.parked = Some(Parked { gpu, config, renderer });
        self.events = abandoned_input();
        self.ctx.set_accessibility(false);
        self.window_dark = None;
        self.was_animating = false;
    }

    /// Opens the window again after [`Self::hide`] destroyed it.
    fn reopen(&mut self, el: &ActiveEventLoop) {
        let Some(mut p) = self.parked.take() else { return };
        let opened = self.open_window(el).and_then(|(window, access)| {
            let surface = p.gpu.instance.create_surface(window.clone()).map_err(|e| e.to_string())?;
            let caps = surface.get_capabilities(&p.gpu.adapter);
            if !caps.formats.contains(&p.config.format) {
                return Err("the surface has another format than the one before".into());
            }
            let corner = round_corners(&window, &caps, &mut p.config, self.app.corner_radius());
            Ok((window, access, surface, corner))
        });
        match opened {
            Ok((window, access, surface, corner)) => {
                // Makes the first frame configure the surface.
                p.config.width = 0;
                self.app.host_window(window.clone());
                let Parked { gpu, config, renderer } = p;
                let settled_scale = window.scale_factor().max(0.25);
                let settled_monitor = monitor_key(&window);
                let settled_size = window.inner_size();
                let mailbox = surface.get_capabilities(&gpu.adapter).present_modes.contains(&wgpu::PresentMode::Mailbox);
                self.live = Some(Live { window, gpu, surface, config, renderer, raster: None, corner, mailbox, cursor: Cursor::Default, cursor_hidden: false, access, ime: None, settled_scale, settled_monitor, settled_size, pending_monitor: None });
            }
            Err(e) => {
                log::error!("the window stays hidden: {e}");
                self.parked = Some(p);
            }
        }
    }

    fn frame(&mut self) {
        let Some(live) = &mut self.live else { return };
        let PhysicalSize { width, height } = live.window.inner_size();
        if width == 0 || height == 0 {
            return;
        }
        // A window that waits for the display with every step of a move lags behind the pointer.
        // A new frame takes the place of the one that waits instead.
        let (mode, queue) = if self.app.follows_window() && live.mailbox {
            (wgpu::PresentMode::Mailbox, FRAME_QUEUE + 1)
        } else {
            (present_mode(self.options.vsync), FRAME_QUEUE)
        };
        if (width, height) != (live.config.width, live.config.height) || live.config.present_mode != mode {
            live.config.present_mode = mode;
            live.config.desired_maximum_frame_latency = queue;
            live.config.width = width;
            live.config.height = height;
            self.present = true;
            if live.raster.is_none() { live.surface.configure(&live.gpu.device, &live.config); }
        }
        let now = Instant::now();
        let mut interval = 0.0;
        if self.was_animating {
            interval = (now - self.last).as_secs_f32() * 1000.0;
            self.info.interval_ms = if self.info.interval_ms == 0.0 {
                interval
            } else {
                self.info.interval_ms * 0.9 + interval * 0.1
            };
        }
        self.last = now;
        self.wake_at = None;
        self.paced = false;

        if let Some(renderer) = &mut live.renderer { self.ctx.apply_stats(renderer.poll_stats()); }
        let scale = live.window.scale_factor();
        let ppp = pixels_per_point(PhysicalSize { width, height }, scale, self.app.zoom(), self.options.min_size);
        self.ctx.zoom = ppp / scale as f32;
        let size = vec2(width as f32, height as f32) / ppp;
        let mut events = std::mem::take(&mut self.events);
        // Track cursor position globally on Windows while MMB autoscroll is active so
        // moving over the titlebar (HTCAPTION) or taskbar keeps scrolling smoothly.
        #[cfg(windows)]
        if self.ctx.autoscrolling()
            && let Some(p) = win32_cursor_in_client(&live.window, ppp)
        {
            events.push(Event::PointerMoved(p));
        }
        // A new scale moves everything under a pointer that rests.
        let old = self.ctx.pixels_per_point;
        if old != ppp
            && let Some(p) = self.ctx.input.pointer
        {
            events.insert(0, Event::PointerMoved(p * (old / ppp)));
        }
        if self.ctx.text.poll_system_fonts() {
            self.present = true;
        }
        let time = (now - self.start).as_secs_f64();
        run_ui(&mut self.ctx, &mut self.app, &self.info, size, ppp, time, &events);
        if self.ctx.accessibility() {
            let (ctx, title) = (&self.ctx, &self.options.title);
            live.access.update_if_active(|| ctx.access_update(title));
        }
        if live.ime != self.ctx.ime_area {
            match self.ctx.ime_area {
                Some(r) => {
                    if live.ime.is_none() {
                        live.window.set_ime_allowed(true);
                    }
                    live.window.set_ime_cursor_area(
                        PhysicalPosition::new(r.min.x * ppp, r.min.y * ppp),
                        PhysicalSize::new(r.width().max(1.0) * ppp, r.height().max(1.0) * ppp),
                    );
                }
                None => live.window.set_ime_allowed(false),
            }
            live.ime = self.ctx.ime_area;
        }
        let ui_done = Instant::now();
        let smooth = |old: f32, new: f32| if old == 0.0 { new } else { old * 0.9 + new * 0.1 };
        let ui_ms = (ui_done - now).as_secs_f32() * 1000.0;
        self.info.ui_ms = smooth(self.info.ui_ms, ui_ms);

        // Presenting costs more than the interface does, so a frame like the last one is left out.
        let news = !self.ctx.uploads.is_empty() || self.ctx.text.has_news();
        let mut same = false;
        if let Some(renderer) = &mut live.renderer {
            let data = self.ctx.paint.data.hash(if live.corner <= 0.0 { 0.0 } else { live.corner * ppp });
            same = std::mem::replace(&mut self.last_data, (data, renderer.quality_step())) == (data, renderer.quality_step())
                && !news
                && !self.present
                && !renderer.stats_pending()
                && now - self.shown < SHOWN_FOR;
            for u in self.ctx.uploads.drain(..) {
                renderer.upload_image(u);
            }
            for id in self.ctx.removed_images.drain(..) {
                renderer.remove_image(id);
            }
            renderer.upload_atlas(&mut self.ctx.text);
        } else if let Some(raster)=&mut live.raster {raster.upload(&mut self.ctx); }

        let enc;
        if same {
            enc = Instant::now();
        } else if let Some(renderer) = &mut live.renderer {
            use wgpu::CurrentSurfaceTexture as C;
            // Until it is shown, also when the surface has none to draw on now.
            self.present = true;
            let frame = match live.surface.get_current_texture() {
                C::Success(t) => t,
                C::Suboptimal(t) => {
                    // Use it now, reconfigure on the next frame.
                    live.config.width = 0;
                    t
                }
                C::Outdated | C::Lost => {
                    live.surface.configure(&live.gpu.device, &live.config);
                    self.redraw = true;
                    return;
                }
                _ => {
                    self.redraw = !live.window.is_minimized().unwrap_or(false);
                    return;
                }
            };
            enc = Instant::now();
            let view = frame.texture.create_view(&Default::default());
            let square = live.corner <= 0.0
                || live.window.is_maximized()
                || live.window.fullscreen().is_some();
            renderer.corner = if square { 0.0 } else { live.corner * ppp };
            renderer.render(&self.ctx.paint.data, &view, width, height);
            self.info.gpu = renderer.frame_stats;
            live.window.pre_present_notify();
            live.gpu.queue.present(frame);
            self.paced = live.config.present_mode != wgpu::PresentMode::Mailbox;
            self.present = false;
            self.shown = now;
        } else {
            enc = Instant::now();
            #[cfg(windows)]
            if let Some(raster) = &mut live.raster {
                let pixels = raster.draw(&self.ctx, width as usize, height as usize);
                live.window.pre_present_notify();
                crate::raster::present(&live.window, pixels, width, height);
            }
        }
        let encode_ms = enc.elapsed().as_secs_f32() * 1000.0;
        self.info.encode_ms = smooth(self.info.encode_ms, encode_ms);

        let last = FrameTimes { ui_ms, encode_ms, gpu_ms: self.info.gpu.gpu_ms_last, interval_ms: interval };
        self.info.last = last;
        self.info.peak = self.peaks.add(time, last);
        if let Some(t) = &mut self.trace {
            let g = &self.info.gpu;
            let gpu = g.gpu_ms_last.map_or("-".into(), |ms| format!("{ms:.2}"));
            let _ = write!(
                t.out,
                "t={time:.3} frame ui {ui_ms:.2} encode {encode_ms:.2} gpu {gpu} interval {interval:.1} ms, \
                 {} passes, {} kpx redrawn, {} kpx captured",
                g.passes,
                g.redrawn_px / 1000,
                g.captured_px / 1000,
            );
            if let Some((at, what)) = t.input.take() {
                let _ = write!(t.out, ", {what} to present {:.1} ms", at.elapsed().as_secs_f32() * 1000.0);
            }
            let _ = writeln!(t.out);
            let _ = t.out.flush();
        }

        let pointer_inside = self.ctx.input.pointer.is_some_and(|p| self.ctx.screen.contains(p));
        let want_hidden = self.ctx.cursor == Cursor::AllScroll && pointer_inside;
        if live.cursor_hidden != want_hidden {
            live.cursor_hidden = want_hidden;
            live.window.set_cursor_visible(!want_hidden);
        }
        if live.cursor != self.ctx.cursor {
            live.cursor = self.ctx.cursor;
            if self.ctx.cursor != Cursor::AllScroll {
                live.window.set_cursor(match live.cursor {
                    Cursor::Default => CursorIcon::Default,
                    Cursor::Pointer => CursorIcon::Pointer,
                    Cursor::Text => CursorIcon::Text,
                    Cursor::Grab => CursorIcon::Default,
                    Cursor::AllScroll => CursorIcon::AllScroll,
                    Cursor::ResizeHorizontal => CursorIcon::EwResize,
                    Cursor::ResizeVertical => CursorIcon::NsResize,
                    Cursor::ResizeNwSe => CursorIcon::NwseResize,
                    Cursor::ResizeNeSw => CursorIcon::NeswResize,
                    Cursor::NotAllowed => CursorIcon::NotAllowed,
                });
            }
        }
        self.was_animating = self.ctx.wants_repaint();
        self.redraw |= self.was_animating;
        self.wake_at =
            self.ctx.repaint_deadline().map(|at| self.start + Duration::from_secs_f64(at.max(0.0)));
        self.sync_window_theme();
    }

    /// A dark title bar on a dark theme, and the title bar colors of the
    /// options.
    fn sync_window_theme(&mut self) {
        let Some(live) = &self.live else { return };
        let dark = self.ctx.theme.dark;
        if !self.options.title_bar_follows_theme || self.window_dark == Some(dark) {
            return;
        }
        self.window_dark = Some(dark);
        live.window.set_theme(Some(if dark { WinitTheme::Dark } else { WinitTheme::Light }));
        #[cfg(target_os = "windows")]
        if let Some(colors) = self.options.title_bar_colors {
            use winit::platform::windows::{Color as WinColor, WindowExtWindows};
            let c = colors[dark as usize].to_array();
            let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            let background = WinColor::from_rgb(byte(c[0]), byte(c[1]), byte(c[2]));
            live.window.set_title_background_color(Some(background));
            let text = if dark { WinColor::from_rgb(255, 255, 255) } else { WinColor::from_rgb(0, 0, 0) };
            live.window.set_title_text_color(text);
        }
    }

    fn run_commands(&mut self, el: &ActiveEventLoop) {
        for c in std::mem::take(&mut self.ctx.host_commands) {
            match c {
                HostCommand::Copy(s) => {
                    if self.clipboard.is_none() {
                        self.clipboard = Clipboard::new(el);
                    }
                    if let Some(cb) = &mut self.clipboard {
                        cb.set_text(s);
                    }
                }
                HostCommand::OpenUrl(u) => open_url(&u),
                HostCommand::Close => if self.app.close_requested(&mut self.ctx) {
                    self.hide(el);
                    el.exit();
                },
                HostCommand::Hide => self.hide(el),
                HostCommand::Show => {
                    self.reopen(el);
                    if let Some(l) = &self.live {
                        self.present = true;
                        l.window.set_visible(true);
                        l.window.set_minimized(false);
                        l.window.focus_window();
                        self.redraw = true;
                    }
                }
            }
        }
    }

    fn key(&mut self, k: &WKey, physical: PhysicalKey) -> Option<Key> {
        Some(match k {
            WKey::Named(n) => match n {
                NamedKey::Enter => Key::Enter,
                NamedKey::Escape => Key::Escape,
                NamedKey::Tab => Key::Tab,
                NamedKey::Space => Key::Space,
                NamedKey::Backspace => Key::Backspace,
                NamedKey::Delete => Key::Delete,
                NamedKey::ArrowLeft => Key::Left,
                NamedKey::ArrowRight => Key::Right,
                NamedKey::ArrowUp => Key::Up,
                NamedKey::ArrowDown => Key::Down,
                NamedKey::Home => Key::Home,
                NamedKey::End => Key::End,
                NamedKey::PageUp => Key::PageUp,
                NamedKey::PageDown => Key::PageDown,
                NamedKey::F11 => Key::F11,
                _ => return None,
            },
            WKey::Character(s) => Key::Char(shortcut_letter(s.chars().next()?, physical)),
            _ => return None,
        })
    }
}

// Preserve logical Latin shortcuts (e.g. AZERTY). With a non-Latin layout
// use the physical letter key for commands only. Text stays in event.text.
fn shortcut_letter(logical: char, physical: PhysicalKey) -> char {
    use KeyCode::*;
    if logical.is_ascii_alphabetic() {
        return logical.to_ascii_lowercase();
    }
    let PhysicalKey::Code(code) = physical else {
        return logical;
    };
    match code {
        KeyA => 'a',
        KeyB => 'b',
        KeyC => 'c',
        KeyD => 'd',
        KeyE => 'e',
        KeyF => 'f',
        KeyG => 'g',
        KeyH => 'h',
        KeyI => 'i',
        KeyJ => 'j',
        KeyK => 'k',
        KeyL => 'l',
        KeyM => 'm',
        KeyN => 'n',
        KeyO => 'o',
        KeyP => 'p',
        KeyQ => 'q',
        KeyR => 'r',
        KeyS => 's',
        KeyT => 't',
        KeyU => 'u',
        KeyV => 'v',
        KeyW => 'w',
        KeyX => 'x',
        KeyY => 'y',
        KeyZ => 'z',
        _ => logical,
    }
}

#[test]
fn shortcut_letters_follow_non_latin_key_positions() {
    assert_eq!(shortcut_letter('ь', KeyCode::KeyM.into()), 'm');
    assert_eq!(shortcut_letter('А', KeyCode::KeyF.into()), 'f');
    assert_eq!(shortcut_letter('М', KeyCode::KeyV.into()), 'v');
    assert_eq!(shortcut_letter('Q', KeyCode::KeyA.into()), 'q');
}

impl<A: App> ApplicationHandler<HostEvent> for Host<A> {
    fn user_event(&mut self, el: &ActiveEventLoop, ev: HostEvent) {
        use accesskit_winit::WindowEvent as W;
        let ev = match ev {
            HostEvent::Access(ev) => ev,
            HostEvent::Wake => {
                self.redraw = true;
                self.app.woken(&mut self.ctx);
                // Steps of the move itself draw their own frames.
                if self.app.follows_window() && pointer_drag_active() && self.last.elapsed() > UNPACED_INTERVAL {
                    self.frame();
                }
                self.run_commands(el);
                return;
            }
        };
        match ev.window_event {
            W::InitialTreeRequested => self.ctx.set_accessibility(true),
            W::ActionRequested(req) => {
                if let Some((id, a)) = crate::accessibility::from_accesskit(&req) {
                    self.events.push(Event::Access(id, a));
                }
            }
            W::AccessibilityDeactivated => self.ctx.set_accessibility(false),
        }
        self.redraw = true;
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.clipboard = None;
    }

    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.live.is_some() || self.parked.is_some() {
            return;
        }
        match self.create(el) {
            Ok(l) => {
                self.app.host_window(l.window.clone());
                self.live = Some(l);
                self.app.setup(&mut self.ctx);
                self.frame();
                if let Some(l) = &self.live
                    && self.options.visible
                {
                    l.window.set_visible(true);
                }
                self.redraw = true;
                self.run_commands(el);
            }
            Err(e) => {
                self.error = Some(e);
                el.exit();
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, ev: WindowEvent) {
        // The app has shut down, or this is the rest of a window that was destroyed to hide it.
        if el.exiting() || self.live.as_ref().is_none_or(|l| l.window.id() != id) {
            return;
        }
        if let Some(l) = &mut self.live {
            l.access.process_event(&l.window, &ev);
        }
        let ppp = self.live.as_ref().map_or(1.0, |l| {
            let (size, scale) = (l.window.inner_size(), l.window.scale_factor());
            pixels_per_point(size, scale, self.app.zoom(), self.options.min_size).into()
        });
        self.present |= matches!(
            &ev,
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } | WindowEvent::Occluded(_) | WindowEvent::Focused(_)
        );
        let mut dirty = true;
        let label = match &ev {
            WindowEvent::MouseInput { state: ElementState::Pressed, .. } => "press",
            WindowEvent::MouseInput { .. } => "release",
            WindowEvent::KeyboardInput { .. } => "key",
            WindowEvent::MouseWheel { .. } => "scroll",
            WindowEvent::CursorMoved { .. } => "move",
            WindowEvent::Touch(_) => "touch",
            _ => "input",
        };
        match ev {
            WindowEvent::CloseRequested => {
                if self.app.close_requested(&mut self.ctx) {
                    self.hide(el);
                    el.exit();
                    return;
                }
            }
            WindowEvent::RedrawRequested => {
                self.redraw = false;
                self.present |= !std::mem::take(&mut self.asked);
                self.frame();
                dirty = false;
            }
            WindowEvent::CursorMoved { position, .. } => {
                let p = position.to_logical::<f32>(ppp);
                self.events.push(Event::PointerMoved(vec2(p.x, p.y)));
            }
            WindowEvent::CursorLeft { .. } => {
                if let Some(live) = &mut self.live {
                    live.cursor_hidden = false;
                    live.window.set_cursor_visible(true);
                }
                self.events.push(Event::PointerLeft);
            }
            WindowEvent::MouseInput { state, button, .. } => match (state, button) {
                (ElementState::Pressed, MouseButton::Left) => self.events.push(Event::PointerDown),
                (ElementState::Released, MouseButton::Left) => self.events.push(Event::PointerUp),
                (ElementState::Pressed, MouseButton::Right) => self.events.push(Event::SecondaryDown),
                (ElementState::Pressed, MouseButton::Middle) => self.events.push(Event::MiddleDown),
                (ElementState::Released, MouseButton::Middle) => self.events.push(Event::MiddleUp),
                (ElementState::Pressed, MouseButton::Back) => self.events.push(Event::Back),
                (ElementState::Pressed, MouseButton::Forward) => self.events.push(Event::Forward),
                _ => dirty = false,
            },
            WindowEvent::Touch(t) => {
                let p = t.location.to_logical::<f32>(ppp);
                let pos = vec2(p.x, p.y);
                match t.phase {
                    winit::event::TouchPhase::Started => self.events.push(Event::TouchStart(t.id, pos)),
                    winit::event::TouchPhase::Moved => self.events.push(Event::TouchMove(t.id, pos)),
                    winit::event::TouchPhase::Ended => self.events.push(Event::TouchEnd(t.id, pos)),
                    winit::event::TouchPhase::Cancelled => self.events.push(Event::TouchCancel(t.id)),
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let d = match delta {
                    MouseScrollDelta::LineDelta(x, y) => vec2(x, y) * 56.0,
                    MouseScrollDelta::PixelDelta(p) => {
                        let p = p.to_logical::<f32>(ppp);
                        vec2(p.x, p.y)
                    }
                };
                self.events.push(Event::Scroll(d));
            }
            WindowEvent::ModifiersChanged(m) => {
                let s = m.state();
                if cfg!(target_os = "windows") {
                    if s.control_key() || s.super_key() {
                        self.alt_code.clear();
                    } else if !s.alt_key() && !self.alt_code.is_empty() {
                        let digits = std::mem::take(&mut self.alt_code);
                        if let Some(ch) = decode_alt_code(&digits) {
                            self.events.push(Event::Text(ch.to_string()));
                        }
                    }
                }
                self.events.push(Event::Modifiers(Modifiers {
                    shift: s.shift_key(),
                    ctrl: s.control_key(),
                    alt: s.alt_key(),
                    command: if cfg!(target_os = "macos") { s.super_key() } else { s.control_key() },
                }));
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                // A whole chord may arrive between redraws. Use the most
                // recent queued modifiers, not just the previous frame.
                let m = self.events.iter().rev().find_map(|e| match e {
                    Event::Modifiers(m) => Some(*m),
                    _ => None,
                }).unwrap_or(self.ctx.input.modifiers);
                if cfg!(target_os = "windows") && m.alt && !m.ctrl && !m.command {
                    if let Some(d) = numpad_digit(event.physical_key) {
                        if self.alt_code.len() < 8 {
                            self.alt_code.push(d);
                        }
                        return;
                    } else if !matches!(event.physical_key, PhysicalKey::Code(KeyCode::AltLeft | KeyCode::AltRight)) {
                        self.alt_code.clear();
                    }
                }
                if let Some(k) = self.key(&event.logical_key, event.physical_key) {
                    if k == Key::Char('v') && m.command {
                        if self.clipboard.is_none() {
                            self.clipboard = Clipboard::new(el);
                        }
                        if let Some(t) = self.clipboard.as_mut().and_then(Clipboard::text) {
                            self.events.push(Event::Paste(t));
                        }
                    } else {
                        self.events.push(Event::Key(k));
                    }
                }
                if !m.command
                    && let Some(t) = &event.text
                    && !t.chars().all(char::is_control)
                {
                    self.events.push(Event::Text(t.to_string()));
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Released => {
                if cfg!(target_os = "windows")
                    && matches!(event.physical_key, PhysicalKey::Code(KeyCode::AltLeft | KeyCode::AltRight))
                    && !self.alt_code.is_empty()
                {
                    let digits = std::mem::take(&mut self.alt_code);
                    if let Some(ch) = decode_alt_code(&digits) {
                        self.events.push(Event::Text(ch.to_string()));
                    }
                }
            }
            WindowEvent::Ime(Ime::Commit(t)) => {
                self.events.push(Event::Preedit(String::new(), None));
                self.events.push(Event::Text(t));
            }
            WindowEvent::Ime(Ime::Preedit(t, c)) => self.events.push(Event::Preedit(t, c)),
            WindowEvent::Ime(Ime::Disabled) => self.events.push(Event::Preedit(String::new(), None)),
            WindowEvent::Focused(f) => {
                if !f {
                    self.alt_code.clear();
                    if let Some(live) = &mut self.live {
                        live.cursor_hidden = false;
                        live.window.set_cursor_visible(true);
                    }
                }
                self.events.push(Event::Focus(f));
            }
            WindowEvent::DroppedFile(p) => self.app.file_dropped(&mut self.ctx, &p),
            WindowEvent::Resized(new_size) => {
                if let Some(live) = &mut self.live
                    && live.pending_monitor.is_none()
                    && !live.window.is_maximized()
                    && live.window.fullscreen().is_none()
                    && new_size.width > 0
                    && new_size.height > 0
                {
                    live.settled_size = new_size;
                    if live.settled_monitor.is_none() {
                        live.settled_monitor = monitor_key(&live.window);
                    }
                }
            }
            WindowEvent::ScaleFactorChanged { scale_factor, mut inner_size_writer } => {
                if let Some(live) = &mut self.live {
                    let old_scale = live.settled_scale.max(0.25);
                    let new_scale = scale_factor.max(0.25);
                    let old_mon_size = live.settled_monitor.map(|(_, s)| s);
                    let mon = monitor_key(&live.window);
                    let min_size = self.options.min_size;
                    live.window.set_min_inner_size(Some(LogicalSize::new(min_size.0, min_size.1)));
                    if !live.window.is_maximized() && live.window.fullscreen().is_none() {
                        let cur = live.window.inner_size();
                        if cur.width > 0 && cur.height > 0 {
                            let target = fit_size_for_monitor(
                                cur,
                                old_scale,
                                new_scale,
                                old_mon_size,
                                mon.map(|(_, s)| s),
                                min_size,
                            );
                            let _ = inner_size_writer.request_inner_size(target);
                            live.settled_size = target;
                        }
                    }
                    live.settled_scale = new_scale;
                    live.settled_monitor = mon;
                    live.pending_monitor = None;
                }
            }
            WindowEvent::Moved(_) => {
                dirty = false;
                if let Some(live) = &mut self.live {
                    let mon = monitor_key(&live.window);
                    if mon != live.settled_monitor {
                        dirty = true;
                        self.present = true;
                        if live.window.is_maximized() || live.window.fullscreen().is_some() {
                            live.settled_monitor = mon;
                            live.settled_scale = live.window.scale_factor().max(0.25);
                            live.pending_monitor = None;
                        } else if pointer_drag_active() {
                            // Wait until the drag finishes (or WM_DPICHANGED handles it natively)
                            // so we never fight the OS drag loop or ping-pong across the bezel.
                            live.pending_monitor = mon;
                        } else {
                            apply_monitor_transition(live, mon, self.options.min_size);
                        }
                    } else {
                        live.pending_monitor = None;
                    }
                }
            }
            WindowEvent::Occluded(false) | WindowEvent::ThemeChanged(_) => {}
            _ => dirty = false,
        }
        self.redraw |= dirty;
        if dirty
            && let Some(t) = &mut self.trace
            && t.input.is_none()
        {
            t.input = Some((Instant::now(), label));
        }
        self.run_commands(el);
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        self.run_commands(el);
        if el.exiting() {
            return;
        }
        let now = Instant::now();
        let hidden = match &self.live {
            Some(l) => l.window.is_minimized() == Some(true) || l.window.is_visible() == Some(false),
            None => self.parked.is_some(),
        };
        if let Some(dt) = self.app.minimized_interval()
            && hidden
        {
            if now.duration_since(self.last) >= dt {
                self.last = now;
                self.app.minimized_update();
            }
            self.was_animating = false;
            self.redraw = true;
            el.set_control_flow(ControlFlow::WaitUntil(self.last + dt));
            return;
        }
        let Some(live) = &mut self.live else { return el.set_control_flow(ControlFlow::Wait) };
        let mut monitor_poll = false;
        if live.pending_monitor.is_some() {
            if pointer_drag_active() {
                monitor_poll = true;
            } else {
                let mon = monitor_key(&live.window);
                live.pending_monitor = None;
                if mon != live.settled_monitor {
                    apply_monitor_transition(live, mon, self.options.min_size);
                    self.present = true;
                    self.redraw = true;
                }
            }
        }
        if self.wake_at.is_some_and(|at| at <= now) {
            self.wake_at = None;
            self.redraw = true;
        }
        if self.redraw {
            // The software renderer is too slow for more than its fixed rate.
            let refresh = (!self.paced && live.renderer.is_some()).then(|| refresh_interval(&live.window)).flatten();
            if let Some(dt) = frame_interval(self.app.frame_limit(), self.paced, refresh) {
                let ready = self.last + dt;
                if now < ready {
                    el.set_control_flow(ControlFlow::WaitUntil(ready));
                    return;
                }
            }
            self.asked = true;
            live.window.request_redraw();
            el.set_control_flow(ControlFlow::Wait);
            return;
        }
        // Nothing to draw, but measurements may still be on their way.
        let mut until = self.wake_at;
        if monitor_poll {
            let soon = now + Duration::from_millis(32);
            until = Some(until.map_or(soon, |at| at.min(soon)));
        }
        if let Some(renderer)=&mut live.renderer && renderer.stats_pending() {
            let stats = renderer.poll_stats();
            if self.ctx.apply_stats(stats) {
                self.asked = true;
                live.window.request_redraw();
            }
            let soon = now + Duration::from_millis(8);
            until = Some(until.map_or(soon, |at| at.min(soon)));
        }
        el.set_control_flow(match until {
            Some(at) => ControlFlow::WaitUntil(at),
            None => ControlFlow::Wait,
        });
    }
}

/// Stable identifier for the monitor currently holding `window`.
/// Physical cursor position converted into logical coordinates relative to the window client area.
#[cfg(windows)]
fn win32_cursor_in_client(window: &Window, ppp: f32) -> Option<crate::geometry::Vec2> {
    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetCursorPos(point: *mut Point) -> i32;
    }
    let origin = window.inner_position().ok()?;
    let mut pt = Point { x: 0, y: 0 };
    if unsafe { GetCursorPos(&mut pt) } == 0 {
        return None;
    }
    let scale = ppp.max(0.25);
    Some(vec2((pt.x - origin.x) as f32 / scale, (pt.y - origin.y) as f32 / scale))
}

fn monitor_key(window: &Window) -> Option<(PhysicalPosition<i32>, PhysicalSize<u32>)> {
    let m = window.current_monitor()?;
    // On Windows winit can panic when reading geometry of a monitor that was just unplugged.
    if cfg!(windows) && m.refresh_rate_millihertz().is_none() {
        return None;
    }
    Some((m.position(), m.size()))
}

/// Whether a mouse button is currently held down (used to defer cross-monitor resizing until
/// a title-bar drag completes when the OS does not emit `WM_DPICHANGED`).
#[cfg(windows)]
fn pointer_drag_active() -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetAsyncKeyState(vkey: i32) -> i16;
    }
    const VK_LBUTTON: i32 = 0x01;
    const VK_RBUTTON: i32 = 0x02;
    unsafe { GetAsyncKeyState(VK_LBUTTON) < 0 || GetAsyncKeyState(VK_RBUTTON) < 0 }
}

#[cfg(not(windows))]
fn pointer_drag_active() -> bool {
    false
}

/// Applies proportional resizing and bounds clamping after a window settles on a different monitor.
fn apply_monitor_transition(
    live: &mut Live,
    new_mon: Option<(PhysicalPosition<i32>, PhysicalSize<u32>)>,
    min_logical: (f32, f32),
) {
    let old_mon = live.settled_monitor;
    let old_scale = live.settled_scale.max(0.25);
    let new_scale = live.window.scale_factor().max(0.25);
    live.settled_monitor = new_mon;
    live.settled_scale = new_scale;
    if live.window.is_maximized() || live.window.fullscreen().is_some() {
        return;
    }
    let Some((mon_pos, mon_size)) = new_mon else { return };
    let cur = live.window.inner_size();
    if cur.width == 0 || cur.height == 0 {
        return;
    }
    // If Windows Aero Snap or a manual resize already changed the size during the move,
    // keep that size and only clamp it inside the destination monitor.
    let already_resized = live.settled_size.width > 0
        && live.settled_size.height > 0
        && ((cur.width as i64 - live.settled_size.width as i64).abs() > 4
            || (cur.height as i64 - live.settled_size.height as i64).abs() > 4);
    let target = if already_resized {
        fit_size_for_monitor(cur, new_scale, new_scale, None, Some(mon_size), min_logical)
    } else {
        fit_size_for_monitor(
            cur,
            old_scale,
            new_scale,
            old_mon.map(|(_, s)| s),
            Some(mon_size),
            min_logical,
        )
    };
    if target != cur {
        let _ = live.window.request_inner_size(target);
        if let Ok(pos) = live.window.outer_position() {
            let new_pos = position_after_resize(pos, cur, target, mon_pos, mon_size, new_scale);
            if new_pos != pos {
                live.window.set_outer_position(new_pos);
            }
        }
    }
    live.settled_size = target;
}

/// Keeps a resized window anchored around its previous horizontal center and inside `mon_pos..mon_size`.
fn position_after_resize(
    pos: PhysicalPosition<i32>,
    old_size: PhysicalSize<u32>,
    new_size: PhysicalSize<u32>,
    mon_pos: PhysicalPosition<i32>,
    mon_size: PhysicalSize<u32>,
    scale: f64,
) -> PhysicalPosition<i32> {
    let reserve = (48.0 * scale.max(0.25)).round() as i32;
    let cx = pos.x as i64 + old_size.width as i64 / 2;
    let desired_x = (cx - new_size.width as i64 / 2) as i32;
    let min_x = mon_pos.x;
    let max_x = mon_pos.x + mon_size.width.saturating_sub(new_size.width) as i32;
    let x = desired_x.clamp(min_x, max_x.max(min_x));

    let min_y = mon_pos.y;
    let max_y = mon_pos.y + (mon_size.height as i32 - reserve - new_size.height as i32).max(0);
    let y = pos.y.clamp(min_y, max_y.max(min_y));
    PhysicalPosition::new(x, y)
}

/// Computes the physical window size when moving across DPI scales or monitors of different
/// resolutions. Scales proportionally by the monitors' short-side resolution so dragging between
/// 4K DSR, 2K, and 1080p monitors preserves screen proportion and never explodes or fills the screen.
fn fit_size_for_monitor(
    size: PhysicalSize<u32>,
    old_scale: f64,
    new_scale: f64,
    old_monitor_size: Option<PhysicalSize<u32>>,
    new_monitor_size: Option<PhysicalSize<u32>>,
    min_logical: (f32, f32),
) -> PhysicalSize<u32> {
    let old_scale = old_scale.max(0.25);
    let new_scale = new_scale.max(0.25);
    let ratio = match (old_monitor_size, new_monitor_size) {
        (Some(old_m), Some(new_m))
            if old_m.width > 0 && old_m.height > 0 && new_m.width > 0 && new_m.height > 0 =>
        {
            let old_short = old_m.width.min(old_m.height) as f64;
            let new_short = new_m.width.min(new_m.height) as f64;
            new_short / old_short
        }
        _ => new_scale / old_scale,
    };
    let mut w = (size.width as f64 * ratio).round().max(1.0) as u32;
    let mut h = (size.height as f64 * ratio).round().max(1.0) as u32;
    let min_w = (min_logical.0 as f64 * new_scale).round().max(1.0) as u32;
    let min_h = (min_logical.1 as f64 * new_scale).round().max(1.0) as u32;
    w = w.max(min_w);
    h = h.max(min_h);
    if let Some(area) = new_monitor_size
        && area.width > 0
        && area.height > 0
    {
        let reserve = (96.0 * new_scale).round() as u32;
        let max_w = area.width.saturating_sub(reserve / 4).max(1);
        let max_h = area.height.saturating_sub(reserve).max(1);
        w = w.min(max_w);
        h = h.min(max_h);
    }
    PhysicalSize::new(w, h)
}

#[test]
fn monitor_transition_preserves_screen_proportion_and_clamps_to_destination() {
    let min = (760.0, 540.0);
    let mon_4k = PhysicalSize::new(3840, 2160);
    let mon_2k = PhysicalSize::new(2560, 1440);
    let mon_1080 = PhysicalSize::new(1920, 1080);

    // 2K (100% scale, 1867x1050 = 73% of 2K) -> 1080p (100% scale):
    // Proportionally scales by 1080/1440 = 0.75 -> 1400x788 instead of staying huge at 1867x984.
    let to_1080 = fit_size_for_monitor(
        PhysicalSize::new(1867, 1050),
        1.0,
        1.0,
        Some(mon_2k),
        Some(mon_1080),
        min,
    );
    assert_eq!(to_1080, PhysicalSize::new(1400, 788));

    // Dragging back from 1080p -> 2K restores the original proportional size on 2K.
    let back_to_2k = fit_size_for_monitor(
        to_1080,
        1.0,
        1.0,
        Some(mon_1080),
        Some(mon_2k),
        min,
    );
    assert_eq!(back_to_2k, PhysicalSize::new(1867, 1051));

    // 4K DSR (200% or 100% scale, 2700x1600 = 70% of 4K) -> 2K native (100% or 125% scale):
    // Always scales cleanly by 1440/2160 = 2/3 -> 1800x1067 instead of exploding.
    for (old_dpi, new_dpi) in [(2.0, 1.0), (1.5, 1.0), (1.0, 1.0), (1.0, 1.25)] {
        let to_2k = fit_size_for_monitor(
            PhysicalSize::new(2700, 1600),
            old_dpi,
            new_dpi,
            Some(mon_4k),
            Some(mon_2k),
            min,
        );
        assert_eq!(to_2k, PhysicalSize::new(1800, 1067), "dpi {old_dpi} -> {new_dpi}");
    }

    // Fallback when only DPI scale is known (no source monitor geometry): preserves logical size.
    let dpi_only = fit_size_for_monitor(
        PhysicalSize::new(2680, 1688),
        2.0,
        1.0,
        None,
        Some(mon_2k),
        min,
    );
    assert_eq!(dpi_only, PhysicalSize::new(1340, 844));

    // Position after shrinking from 1867x1050 -> 1400x788 on 1080p at x=2560 keeps window inside 1080p.
    let pos = position_after_resize(
        PhysicalPosition::new(2480, 30),
        PhysicalSize::new(1867, 1050),
        PhysicalSize::new(1400, 788),
        PhysicalPosition::new(2560, 0),
        mon_1080,
        1.0,
    );
    assert!(pos.x >= 2560 && pos.x + 1400 <= 2560 + 1920, "{pos:?}");
    assert_eq!(pos.y, 30);
}

/// Center the window on its monitor, smaller if it would not fit.
fn fit_on_screen(window: &Window) {
    let Some(m) = window.current_monitor().or_else(|| window.primary_monitor()) else { return };
    let (area, at) = (m.size(), m.position());
    // Room for a taskbar or dock and the title bar.
    let reserve = (96.0 * m.scale_factor()) as u32;
    let size = window.inner_size();
    let w = size.width.min(area.width.saturating_sub(reserve / 4));
    let h = size.height.min(area.height.saturating_sub(reserve));
    if (w, h) != (size.width, size.height) {
        let _ = window.request_inner_size(PhysicalSize::new(w, h));
    }
    let x = at.x + (area.width.saturating_sub(w) / 2) as i32;
    let y = at.y + (area.height.saturating_sub(h + reserve / 2) / 3) as i32;
    window.set_outer_position(PhysicalPosition::new(x, y));
}

#[cfg(target_os = "windows")]
fn open_url_windows(u: &str) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            hwnd: *mut std::ffi::c_void,
            operation: *const u16,
            file: *const u16,
            parameters: *const u16,
            directory: *const u16,
            show: i32,
        ) -> isize;
    }
    let operation: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
    let file: Vec<u16> = std::ffi::OsStr::new(u)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            operation.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        )
    };
    if result > 32 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

fn open_url(u: &str) {
    if !(u.starts_with("https://") || u.starts_with("http://")) {
        return;
    }
    #[cfg(target_os = "windows")]
    let r = open_url_windows(u);
    #[cfg(target_os = "macos")]
    let r = std::process::Command::new("open")
        .arg(u)
        .spawn()
        .map(|_| ());
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let r = std::process::Command::new("xdg-open")
        .arg(u)
        .spawn()
        .map(|_| ());
    if let Err(e) = r {
        log::warn!("could not open {u}: {e}");
    }
}
