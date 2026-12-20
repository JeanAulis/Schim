use super::{recording_data::Timeline, recording_frame::area, recording_mp4::Mp4};
use crate::{MediaRecorder, PalError, RecordingConfig, RecordingFormat, RecordingSummary};
use schim_gif::{GifConfig, GifEncoder};
use std::{
    ptr::null_mut,
    sync::mpsc::*,
    thread::{self, JoinHandle},
    time::Duration,
};
use windows::Win32::{Media::MediaFoundation::*, System::Com::*};
use windows_sys::Win32::{Foundation::RECT, Graphics::Gdi::*};

type Outcome = Result<RecordingSummary, PalError>;
fn error(e: impl std::fmt::Display) -> PalError {
    PalError::RecordingFailed(e.to_string())
}
#[derive(Default)]
pub struct WindowsMediaRecorder {
    control: Option<Sender<bool>>,
    worker: Option<JoinHandle<Outcome>>,
}
impl WindowsMediaRecorder {
    pub fn new() -> Self {
        Self::default()
    }
    fn finish(&mut self) -> Outcome {
        super::recording_data::shutdown(&mut self.control, &mut self.worker)
            .ok_or_else(|| error("not recording"))?
            .map_err(|_| error("recording worker panicked"))?
    }
    fn set(&self, p: bool) -> Result<(), PalError> {
        self.control
            .as_ref()
            .ok_or_else(|| error("not recording"))?
            .send(p)
            .map_err(error)
    }
}
impl Drop for WindowsMediaRecorder {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}
impl MediaRecorder for WindowsMediaRecorder {
    fn start(&mut self, c: RecordingConfig) -> Result<(), PalError> {
        if self.worker.is_some() || !(1..=240).contains(&c.fps) {
            return Err(error("invalid recorder state or fps"));
        }
        let (tx, rx) = channel();
        let (ready, start) = channel();
        self.worker = Some(
            thread::Builder::new()
                .spawn(move || run(c, rx, ready))
                .map_err(error)?,
        );
        self.control = Some(tx);
        if start.recv().is_err() {
            return self.finish().map(|_| ());
        }
        Ok(())
    }
    fn pause(&mut self) -> Result<(), PalError> {
        self.set(true)
    }
    fn resume(&mut self) -> Result<(), PalError> {
        self.set(false)
    }
    fn stop(mut self: Box<Self>) -> Outcome {
        self.finish()
    }
}

struct Desktop {
    screen: HDC,
    mem: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    w: i32,
    h: i32,
}
impl Drop for Desktop {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.mem, self.old);
            DeleteObject(self.bitmap);
            DeleteDC(self.mem);
            ReleaseDC(null_mut(), self.screen);
        }
    }
}
impl Desktop {
    fn new((w, h): (u32, u32)) -> Result<Self, PalError> {
        unsafe {
            let screen = GetDC(null_mut());
            let mem = CreateCompatibleDC(screen);
            let mut info = BITMAPINFO::default();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = w as i32;
            info.bmiHeader.biHeight = -(h as i32);
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(screen, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            let old = SelectObject(mem, bitmap);
            let d = Self {
                screen,
                mem,
                bitmap,
                old,
                bits: bits.cast(),
                w: w as i32,
                h: h as i32,
            };
            if screen.is_null() || old.is_null() || bits.is_null() {
                return Err(error("GDI capture initialization failed"));
            }
            SetStretchBltMode(mem, HALFTONE);
            SetBrushOrgEx(mem, 0, 0, std::ptr::null_mut());
            Ok(d)
        }
    }
    fn grab(&mut self, b: RECT) -> Result<&mut [u8], PalError> {
        unsafe {
            if StretchBlt(
                self.mem,
                0,
                0,
                self.w,
                self.h,
                self.screen,
                b.left,
                b.top,
                b.right - b.left,
                b.bottom - b.top,
                SRCCOPY | CAPTUREBLT,
            ) == 0
                || GdiFlush() == 0
            {
                return Err(error("desktop capture failed"));
            }
            Ok(std::slice::from_raw_parts_mut(
                self.bits,
                self.w as usize * self.h as usize * 4,
            ))
        }
    }
}
struct Runtime;
impl Drop for Runtime {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}
fn run(mut c: RecordingConfig, rx: Receiver<bool>, ready: Sender<()>) -> Outcome {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let target = c.output_path.clone();
    let dir = target.with_file_name(format!(
        ".schim-record-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::create_dir(&dir).map_err(error)?;
    let temp = dir.join(if c.format == RecordingFormat::Mp4 {
        "capture.mp4"
    } else {
        "capture.gif"
    });
    c.output_path = temp.clone();
    // Return from encode first so every encoder and file handle has been dropped.
    let result = encode(c, rx, ready).and_then(|mut summary| {
        std::fs::rename(&temp, &target).map_err(error)?;
        summary.output_path = target;
        Ok(summary)
    });
    let _ = std::fs::remove_file(temp);
    let _ = std::fs::remove_dir(dir);
    result
}
fn encode(c: RecordingConfig, rx: Receiver<bool>, ready: Sender<()>) -> Outcome {
    let b = area(c.display_id, c.region_logical)?;
    let size = ((b.right - b.left) as u32, (b.bottom - b.top) as u32);
    let (w, h) = if c.format == RecordingFormat::Mp4 {
        c.mp4.resolution.size(size)
    } else {
        size
    };
    let mut desktop = Desktop::new((w, h))?;
    let _runtime;
    let mut video = None;
    let mut gif = None;
    if c.format == RecordingFormat::Mp4 {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED)
                .ok()
                .map_err(error)?;
            if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_FULL) {
                CoUninitialize();
                return Err(error(e));
            }
        }
        _runtime = Runtime;
        video = Some(Mp4::new(&c, (w, h)).map_err(error)?);
    } else {
        gif = Some(
            GifEncoder::new(
                std::fs::File::create(&c.output_path).map_err(error)?,
                GifConfig {
                    width: w.try_into().map_err(error)?,
                    height: h.try_into().map_err(error)?,
                    ..Default::default()
                },
            )
            .map_err(error)?,
        );
    }
    let mut clock = Timeline::default();
    // WASAPI reports QPC in 100 ns units.
    use windows_sys::Win32::System::Performance::{
        QueryPerformanceCounter, QueryPerformanceFrequency,
    };
    let mut freq = 0;
    unsafe {
        QueryPerformanceFrequency(&mut freq);
    }
    let qpc = || {
        let mut ticks = 0;
        unsafe {
            QueryPerformanceCounter(&mut ticks);
        }
        (i128::from(ticks) * 10_000_000 / i128::from(freq)) as i64
    };
    let start = qpc();
    if let Some(v) = &mut video {
        v.origin = start;
    }
    let now = || qpc() - start;
    let period = 10_000_000 / c.fps as i64;
    let mut paused = false;
    let mut count = 0;
    let mut pts = 0;
    let mut pixels = desktop.grab(b)?;
    ready.send(()).map_err(error)?;
    loop {
        let wait = if paused {
            Duration::from_secs(60)
        } else {
            Duration::from_nanos((pts + period - clock.at(now())).max(0) as u64 * 100)
        };
        let stop = match rx.recv_timeout(wait) {
            Ok(p) => {
                if paused != p {
                    let stamp = qpc();
                    clock.set(stamp - start, p);
                    if let Some(v) = &mut video {
                        v.pause(p, clock.at(stamp - start), stamp).map_err(error)?
                    }
                    paused = p;
                }
                continue;
            }
            Err(RecvTimeoutError::Timeout) if paused => continue,
            Err(RecvTimeoutError::Timeout) => false,
            Err(RecvTimeoutError::Disconnected) => true,
        };
        let end = clock.at(now()).max(pts + 10_000);
        if let Some(v) = &mut video {
            v.frame(pixels, pts, end - pts).map_err(error)?;
        }
        if let Some(g) = &mut gif {
            for px in pixels.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
                px[3] = 255;
            }
            let delay = ((end + 50000) / 100000 - (pts + 50000) / 100000).clamp(1, 65535);
            g.write_rgba_frame(pixels, Some(delay as u16))
                .map_err(error)?;
        }
        count += 1;
        pts = end;
        if stop {
            break;
        }
        pixels = desktop.grab(b)?;
    }
    if let Some(v) = video {
        v.finish().map_err(error)?;
    }
    if let Some(g) = gif {
        g.finish().map_err(error)?;
    }
    Ok(RecordingSummary {
        output_path: c.output_path,
        duration_ms: pts as u64 / 10000,
        frame_count: count,
    })
}
