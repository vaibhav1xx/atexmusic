//! Pictures of the desktop behind the window, taken on a thread of their own.
//!
//! DXGI hands over what is on a screen each time it changes. The window itself is left out of that,
//! so it never sees its own glass. Nothing runs through here while the desktop stands still.
use rust_glass::context::Waker;
use std::{
    sync::{
        atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering::Relaxed},
        Arc, Condvar, Mutex,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use windows::{
    core::{Interface, Result},
    Win32::{
        Foundation::{HMODULE, HWND, POINT, RECT},
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_UNKNOWN,
            Direct3D11::*,
            Dxgi::{Common::*, *},
            Dwm::DwmFlush,
            Gdi::{ClientToScreen, RedrawWindow, RDW_INTERNALPAINT, RDW_UPDATENOW},
        },
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    },
};

/// Room around the window in points: what the glass at the edge bends into view, and what a
/// moving window needs until the next picture.
const NEED: i32 = 72;
const ROOM: i32 = 136;
/// How long to wait for a change while nothing happens, and while the window moves.
const IDLE: Duration = Duration::from_millis(50);
const MOVING: Duration = Duration::from_millis(4);
/// How long to wait before trying a screen again that gave no picture.
const RETRY: Duration = Duration::from_millis(100);

/// A part of the desktop. The place is in pixels of the desktop, the size in pixels of the picture.
pub struct Frame {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    /// Pixels of the desktop per pixel of the picture, 1 or 2.
    pub step: u32,
    /// BGRA.
    pub pixels: Arc<Vec<u8>>,
}

/// The window that shows the desktop, or 0.
static ACTIVE: AtomicIsize = AtomicIsize::new(0);
/// Where that window is about to go.
static AIM: Mutex<Option<(i32, i32)>> = Mutex::new(None);

/// Draws the window for the place it is about to move to. A frame drawn after the move would
/// show the desktop of the place before for a moment.
pub fn before_move(hwnd: HWND, to: &WINDOWPOS) {
    if ACTIVE.load(Relaxed) != hwnd.0 as isize || to.flags.contains(SWP_NOMOVE) {
        return;
    }
    let (mut now, inside) = (RECT::default(), client(hwnd.0 as isize));
    if unsafe { GetWindowRect(hwnd, &mut now) }.is_err() || (now.left, now.top) == (to.x, to.y) {
        return;
    }
    // Minimizing parks the window far outside.
    if to.x <= -32_000 {
        return;
    }
    *AIM.lock().unwrap_or_else(|e| e.into_inner()) =
        Some((inside.left + to.x - now.left, inside.top + to.y - now.top));
    unsafe {
        // Right after Windows has put the screen together, frame and move both make it into the
        // next picture. Later, one of them could miss it.
        let _ = DwmFlush();
        let _ = RedrawWindow(Some(hwnd), None, None, RDW_INTERNALPAINT | RDW_UPDATENOW);
    }
    *AIM.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

struct Shared {
    hwnd: isize,
    waker: Waker,
    stop: AtomicBool,
    stop_wait: (Mutex<bool>, Condvar),
    half: AtomicBool,
    pause_us: AtomicU32,
    /// The newest picture, until the window takes it.
    next: Mutex<Option<Frame>>,
}

fn sleep_interruptible(s: &Shared, dur: Duration) {
    let (lock, cv) = &s.stop_wait;
    let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    if !*guard && !s.stop.load(Relaxed) {
        let _ = cv.wait_timeout(guard, dur);
    }
}

pub struct Capture {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Capture {
    /// `None` where Windows cannot leave the window out of the picture, before Windows 10 2004.
    pub fn start(hwnd: isize, waker: Waker) -> Option<Self> {
        unsafe { SetWindowDisplayAffinity(window(hwnd), WDA_EXCLUDEFROMCAPTURE) }.ok()?;
        let shared = Arc::new(Shared {
            hwnd,
            waker,
            stop: AtomicBool::new(false),
            stop_wait: (Mutex::new(false), Condvar::new()),
            half: AtomicBool::new(false),
            pause_us: AtomicU32::new(16_666),
            next: Mutex::new(None),
        });
        let own = shared.clone();
        let thread = std::thread::Builder::new().name("desktop".into()).spawn(move || run(&own)).ok();
        ACTIVE.store(hwnd, Relaxed);
        // Dropping it puts the window back into screenshots, also when there is no thread.
        let capture = Self { shared, thread };
        capture.thread.is_some().then_some(capture)
    }
    /// `half` is enough for glass that blurs. `pause` is the least time between two pictures.
    pub fn set(&self, half: bool, pause: Duration) {
        self.shared.half.store(half, Relaxed);
        self.shared.pause_us.store(pause.as_micros() as u32, Relaxed);
    }
    pub fn take(&self) -> Option<Frame> {
        self.shared.next.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
    /// Where the inside of the window starts on the desktop, in pixels, or is about to.
    pub fn origin(&self) -> (i32, i32) {
        if let Some(aim) = *AIM.lock().unwrap_or_else(|e| e.into_inner()) {
            return aim;
        }
        let r = client(self.shared.hwnd);
        (r.left, r.top)
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        ACTIVE.store(0, Relaxed);
        self.shared.stop.store(true, Relaxed);
        {
            let (lock, cv) = &self.shared.stop_wait;
            let mut stopped = lock.lock().unwrap_or_else(|e| e.into_inner());
            *stopped = true;
            cv.notify_all();
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = unsafe { SetWindowDisplayAffinity(window(self.shared.hwnd), WDA_NONE) };
    }
}

fn window(hwnd: isize) -> HWND {
    HWND(hwnd as _)
}

fn client(hwnd: isize) -> RECT {
    let (mut size, mut at) = (RECT::default(), POINT::default());
    unsafe {
        let _ = GetClientRect(window(hwnd), &mut size);
        let _ = ClientToScreen(window(hwnd), &mut at);
    }
    RECT { left: at.x, top: at.y, right: at.x + size.right, bottom: at.y + size.bottom }
}

fn grow(r: RECT, by: i32) -> RECT {
    RECT { left: r.left - by, top: r.top - by, right: r.right + by, bottom: r.bottom + by }
}

fn overlap(a: RECT, b: RECT) -> Option<RECT> {
    let r = RECT {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    };
    (r.left < r.right && r.top < r.bottom).then_some(r)
}

fn union(a: RECT, b: RECT) -> RECT {
    RECT {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    }
}

fn covers(outer: RECT, inner: RECT) -> bool {
    overlap(outer, inner) == Some(inner)
}

fn run(s: &Shared) {
    let mut screens = Screens::default();
    let mut pool: Vec<Arc<Vec<u8>>> = Vec::new();
    let mut shown: Option<(RECT, u32, Arc<Vec<u8>>)> = None;
    let (mut crop, mut place) = (RECT::default(), RECT::default());
    let mut dirty = false;
    let mut moved: Option<Instant> = None;
    let mut sent: Option<Instant> = None;
    while !s.stop.load(Relaxed) {
        let hidden = unsafe { !IsWindowVisible(window(s.hwnd)).as_bool() || IsIconic(window(s.hwnd)).as_bool() };
        if hidden {
            screens = Screens::default();
            pool.clear();
            shown = None;
            *s.next.lock().unwrap_or_else(|e| e.into_inner()) = None;
            sleep_interruptible(s, Duration::from_millis(100));
            continue;
        }
        let now = client(s.hwnd);
        if now != place {
            place = now;
            moved = Some(Instant::now());
        }
        let points = |n: i32| n * unsafe { GetDpiForWindow(window(s.hwnd)) }.max(96) as i32 / 96;
        // Screens end somewhere, so ask only for what they show.
        let need = screens.clip(grow(place, points(NEED)));
        let loose = crop.right - crop.left > place.right - place.left + points(ROOM) * 3
            || crop.bottom - crop.top > place.bottom - place.top + points(ROOM) * 3;
        if loose || need.is_none_or(|need| !covers(crop, need)) {
            let wide = grow(place, points(ROOM));
            if !screens.show(wide) {
                screens = Screens::open(wide).unwrap_or_default();
            }
            let Some(new) = screens.clip(wide).filter(|_| !screens.open.is_empty()) else {
                // The lock screen and mode changes take the screens away for a while.
                screens = Screens::default();
                sleep_interruptible(s, Duration::from_millis(250));
                continue;
            };
            crop = new;
            dirty = true;
        }
        let pause = Duration::from_micros(s.pause_us.load(Relaxed) as u64);
        let rest = sent.map_or(Duration::ZERO, |at| pause.saturating_sub(at.elapsed()));
        let wait = if dirty {
            rest.max(Duration::from_millis(1))
        } else if moved.is_some_and(|at| at.elapsed() < Duration::from_millis(400)) {
            MOVING
        } else {
            IDLE
        };
        match screens.poll(wait, pause) {
            Ok(new) => dirty |= new,
            Err(_) => {
                screens = Screens::default();
                sleep_interruptible(s, RETRY);
                continue;
            }
        }
        if !dirty
            || sent.is_some_and(|at| at.elapsed() < pause)
            || s.next.lock().unwrap_or_else(|e| e.into_inner()).is_some()
        {
            continue;
        }
        let step = if s.half.load(Relaxed) { 2 } else { 1 };
        let (w, h) = (
            (crop.right - crop.left).max(0) as u32 / step,
            (crop.bottom - crop.top).max(0) as u32 / step,
        );
        if w == 0 || h == 0 {
            dirty = false;
            continue;
        }
        let mut pixels = spare(&mut pool, (w * h * 4) as usize);
        let out = Arc::get_mut(&mut pixels).expect("a buffer of its own");
        if screens.open.iter_mut().any(|s| s.read(crop, step, w, h, out).is_err()) {
            screens = Screens::default();
            sleep_interruptible(s, RETRY);
            continue;
        }
        pool.push(pixels.clone());
        dirty = false;
        sent = Some(Instant::now());
        // A change elsewhere on the screen is none here.
        if shown.as_ref().is_some_and(|(r, n, p)| *r == crop && *n == step && *p == pixels) {
            continue;
        }
        shown = Some((crop, step, pixels.clone()));
        *s.next.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(Frame { x: crop.left, y: crop.top, w, h, step, pixels });
        s.waker.wake();
    }
}

/// A buffer nobody reads any more, or a new one. New ones cost more than the copy into them.
fn spare(pool: &mut Vec<Arc<Vec<u8>>>, len: usize) -> Arc<Vec<u8>> {
    pool.retain(|b| b.len() == len);
    match pool.iter_mut().position(|b| Arc::get_mut(b).is_some()) {
        Some(n) => pool.swap_remove(n),
        None => Arc::new(vec![0; len]),
    }
}

/// The screens under the window, and where all of them are.
#[derive(Default)]
struct Screens {
    open: Vec<Screen>,
    areas: Vec<RECT>,
}

impl Screens {
    fn open(wide: RECT) -> Result<Self> {
        let mut found = Self::default();
        let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }?;
        let mut n = 0;
        while let Ok(adapter) = unsafe { factory.EnumAdapters1(n) } {
            n += 1;
            let mut m = 0;
            while let Ok(output) = unsafe { adapter.EnumOutputs(m) } {
                m += 1;
                let desc = unsafe { output.GetDesc() }?;
                if !desc.AttachedToDesktop.as_bool() {
                    continue;
                }
                found.areas.push(desc.DesktopCoordinates);
                if overlap(desc.DesktopCoordinates, wide).is_some() {
                    found.open.push(Screen::open(&adapter, &output, &desc)?);
                }
            }
        }
        Ok(found)
    }
    /// Whether every screen in `wide` is open.
    fn show(&self, wide: RECT) -> bool {
        !self.open.is_empty()
            && self.areas.iter().filter(|a| overlap(**a, wide).is_some()).all(|a| self.open.iter().any(|s| s.area == *a))
    }
    fn clip(&self, r: RECT) -> Option<RECT> {
        overlap(self.areas.iter().copied().reduce(union)?, r)
    }
    /// Waits for a change. The first screen does the waiting, so with several it is a short one.
    fn poll(&mut self, wait: Duration, pause: Duration) -> Result<bool> {
        let wait = if self.open.len() > 1 { wait.min(pause) } else { wait };
        let mut new = false;
        for (n, screen) in self.open.iter_mut().enumerate() {
            new |= screen.poll(if n == 0 { wait } else { Duration::ZERO })?;
        }
        Ok(new)
    }
}

struct Screen {
    area: RECT,
    turn: DXGI_MODE_ROTATION,
    device: ID3D11Device,
    gpu: ID3D11DeviceContext,
    copies: IDXGIOutputDuplication,
    /// The last picture of the whole screen, and the same at half the size.
    kept: Option<(ID3D11Texture2D, ID3D11ShaderResourceView)>,
    /// Where the CPU reads from, with its size.
    staging: Option<(ID3D11Texture2D, u32, u32)>,
}

impl Screen {
    fn open(adapter: &IDXGIAdapter1, output: &IDXGIOutput, desc: &DXGI_OUTPUT_DESC) -> Result<Self> {
        let (mut device, mut gpu) = (None, None);
        unsafe {
            D3D11CreateDevice(
                adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut gpu),
            )?;
        }
        let (device, gpu) = (device.expect("a device"), gpu.expect("its context"));
        let copies = unsafe { output.cast::<IDXGIOutput1>()?.DuplicateOutput(&device) }?;
        Ok(Self { area: desc.DesktopCoordinates, turn: desc.Rotation, device, gpu, copies, kept: None, staging: None })
    }

    /// Keeps the picture if the screen changed within `wait`.
    fn poll(&mut self, wait: Duration) -> Result<bool> {
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut picture = None;
        match unsafe { self.copies.AcquireNextFrame(wait.as_millis() as u32, &mut info, &mut picture) } {
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(false),
            r => r?,
        }
        // Otherwise only the pointer moved.
        let new = info.LastPresentTime != 0 || self.kept.is_none();
        let kept = match picture {
            Some(picture) if new => self.keep(&picture),
            _ => Ok(()),
        };
        unsafe { self.copies.ReleaseFrame() }?;
        kept.map(|()| new)
    }

    fn keep(&mut self, picture: &IDXGIResource) -> Result<()> {
        let picture: ID3D11Texture2D = picture.cast()?;
        if self.kept.is_none() {
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            unsafe { picture.GetDesc(&mut desc) };
            desc.MipLevels = 2;
            desc.Usage = D3D11_USAGE_DEFAULT;
            desc.BindFlags = (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32;
            desc.CPUAccessFlags = 0;
            desc.MiscFlags = D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32;
            let (mut texture, mut view) = (None, None);
            unsafe {
                self.device.CreateTexture2D(&desc, None, Some(&mut texture))?;
                let texture = texture.as_ref().expect("a texture");
                self.device.CreateShaderResourceView(texture, None, Some(&mut view))?;
            }
            self.kept = texture.zip(view);
        }
        if let Some((kept, _)) = &self.kept {
            unsafe { self.gpu.CopySubresourceRegion(kept, 0, 0, 0, 0, &picture, 0, None) };
        }
        Ok(())
    }

    /// Writes what this screen shows of `crop` into `out`, a picture of `w` by `h` pixels.
    fn read(&mut self, crop: RECT, step: u32, w: u32, h: u32, out: &mut [u8]) -> Result<()> {
        let (Some((kept, view)), Some(part)) = (&self.kept, overlap(self.area, crop)) else {
            return Ok(());
        };
        let s = step as i32;
        // In pixels of the picture: the place in `out`, and the place on the screen.
        let (x, y) = ((part.left - crop.left) / s, (part.top - crop.top) / s);
        let (left, top) = ((part.left - self.area.left) / s, (part.top - self.area.top) / s);
        let screen = ((self.area.right - self.area.left) / s, (self.area.bottom - self.area.top) / s);
        let cols = ((part.right - part.left) / s).min(w as i32 - x).min(screen.0 - left);
        let rows = ((part.bottom - part.top) / s).min(h as i32 - y).min(screen.1 - top);
        if cols <= 0 || rows <= 0 {
            return Ok(());
        }
        // A turned screen is stored the way its panel is built.
        let a = turned(self.turn, screen, (left, top));
        let b = turned(self.turn, screen, (left + cols - 1, top + rows - 1));
        let (from, to) = ((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0) + 1, a.1.max(b.1) + 1));
        let (tw, th) = ((to.0 - from.0) as u32, (to.1 - from.1) as u32);
        if self.staging.as_ref().is_none_or(|(_, w, h)| (*w, *h) != (tw, th)) {
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            unsafe { kept.GetDesc(&mut desc) };
            (desc.Width, desc.Height, desc.MipLevels) = (tw, th, 1);
            desc.Usage = D3D11_USAGE_STAGING;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            (desc.BindFlags, desc.MiscFlags) = (0, 0);
            let mut texture = None;
            unsafe { self.device.CreateTexture2D(&desc, None, Some(&mut texture)) }?;
            self.staging = texture.map(|t| (t, tw, th));
        }
        let (staging, ..) = self.staging.as_ref().expect("made above");
        let area = D3D11_BOX {
            left: from.0 as u32,
            top: from.1 as u32,
            front: 0,
            right: to.0 as u32,
            bottom: to.1 as u32,
            back: 1,
        };
        let mut map = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            if step == 2 {
                self.gpu.GenerateMips(view);
            }
            self.gpu.CopySubresourceRegion(staging, 0, 0, 0, 0, kept, step - 1, Some(&area));
            self.gpu.Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
        }
        let pitch = map.RowPitch as usize;
        let data = unsafe { std::slice::from_raw_parts(map.pData as *const u8, pitch * (th as usize - 1) + tw as usize * 4) };
        let plain = turned(self.turn, screen, (1, 0)) == (1, 0);
        for row in 0..rows {
            let start = ((y + row) as usize * w as usize + x as usize) * 4;
            let line = &mut out[start..start + cols as usize * 4];
            if plain {
                let at = row as usize * pitch;
                line.copy_from_slice(&data[at..at + line.len()]);
            } else {
                for (col, pixel) in line.chunks_exact_mut(4).enumerate() {
                    let p = turned(self.turn, screen, (left + col as i32, top + row));
                    let at = (p.1 - from.1) as usize * pitch + (p.0 - from.0) as usize * 4;
                    pixel.copy_from_slice(&data[at..at + 4]);
                }
            }
            // Windows leaves the fourth byte undefined.
            line.chunks_exact_mut(4).for_each(|p| p[3] = 255);
        }
        unsafe { self.gpu.Unmap(staging, 0) };
        Ok(())
    }
}

/// Where a pixel of a screen of `size` is stored when the screen is turned.
fn turned(turn: DXGI_MODE_ROTATION, size: (i32, i32), (x, y): (i32, i32)) -> (i32, i32) {
    match turn {
        DXGI_MODE_ROTATION_ROTATE90 => (y, size.0 - 1 - x),
        DXGI_MODE_ROTATION_ROTATE180 => (size.0 - 1 - x, size.1 - 1 - y),
        DXGI_MODE_ROTATION_ROTATE270 => (size.1 - 1 - y, x),
        _ => (x, y),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }

    #[test]
    fn areas_overlap_cover_and_stay_on_the_screens() {
        assert_eq!(overlap(r(0, 0, 10, 10), r(5, -5, 20, 5)), Some(r(5, 0, 10, 5)));
        assert_eq!(overlap(r(0, 0, 10, 10), r(10, 0, 20, 10)), None);
        assert!(covers(r(0, 0, 10, 10), r(0, 0, 10, 10)));
        assert!(!covers(r(0, 0, 10, 10), r(1, 1, 11, 5)));
        let two = Screens { open: Vec::new(), areas: vec![r(-100, 0, 0, 80), r(0, 0, 200, 100)] };
        assert_eq!(two.clip(r(-50, -20, 50, 40)), Some(r(-50, 0, 50, 40)));
        assert_eq!(two.clip(r(300, 0, 400, 40)), None);
        assert!(!two.show(r(0, 0, 10, 10)));
    }

    #[test]
    fn turned_screens_map_corners_to_corners() {
        // A panel of 4 by 3 pixels that stands upright shows 3 by 4.
        for (turn, size, first, last) in [
            (DXGI_MODE_ROTATION_IDENTITY, (4, 3), (0, 0), (3, 2)),
            (DXGI_MODE_ROTATION_ROTATE90, (3, 4), (0, 2), (3, 0)),
            (DXGI_MODE_ROTATION_ROTATE180, (4, 3), (3, 2), (0, 0)),
            (DXGI_MODE_ROTATION_ROTATE270, (3, 4), (3, 0), (0, 2)),
        ] {
            assert_eq!(turned(turn, size, (0, 0)), first);
            assert_eq!(turned(turn, size, (size.0 - 1, size.1 - 1)), last);
        }
    }

    #[test]
    fn buffers_are_used_again_once_nobody_reads_them() {
        let mut pool = vec![Arc::new(vec![1; 8]), Arc::new(vec![2; 4])];
        let reader = pool[0].clone();
        assert_eq!(*spare(&mut pool, 8), [0; 8]);
        drop(reader);
        assert_eq!(*spare(&mut pool, 8), [1; 8]);
        assert!(pool.is_empty());
    }
}
