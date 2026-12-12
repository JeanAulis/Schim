//! Native macOS ScreenCaptureKit hardware-accelerated MP4 (H.264/HEVC) and GIF screen recording.

use std::fs::{self, File};
use std::io::BufWriter;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{AnyThread, DefinedClass, define_class, msg_send};
use objc2_core_foundation::{CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_graphics::CGImage;
use objc2_foundation::{NSError, NSObject, NSObjectProtocol, NSString, NSURL};
use objc2_screen_capture_kit::{
    SCContentFilter, SCDisplay, SCRecordingOutput, SCRecordingOutputConfiguration,
    SCRecordingOutputDelegate, SCScreenshotManager, SCStream, SCStreamConfiguration, SCWindow,
};
use schim_gif::{GifConfig, GifEncoder};

use crate::macos::capture::{
    cg_image_to_rgba_frame, enumerate_cg_displays, fetch_shareable_content,
};
use crate::macos::permissions;
use crate::{MediaRecorder, PalError, RecordingConfig, RecordingFormat, RecordingSummary};

#[derive(Debug)]
enum RecEvent {
    Started,
    Finished,
    Failed(String),
}

struct RecordingDelegateIvars {
    tx: mpsc::Sender<RecEvent>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[ivars = RecordingDelegateIvars]
    struct SchimRecordingDelegate;

    unsafe impl NSObjectProtocol for SchimRecordingDelegate {}

    unsafe impl SCRecordingOutputDelegate for SchimRecordingDelegate {
        #[unsafe(method(recordingOutputDidStartRecording:))]
        fn recording_did_start(&self, _output: &SCRecordingOutput) {
            let _ = self.ivars().tx.send(RecEvent::Started);
        }

        #[unsafe(method(recordingOutput:didFailWithError:))]
        fn recording_did_fail(&self, _output: &SCRecordingOutput, error: &NSError) {
            let _ = self
                .ivars()
                .tx
                .send(RecEvent::Failed(error.localizedDescription().to_string()));
        }

        #[unsafe(method(recordingOutputDidFinishRecording:))]
        fn recording_did_finish(&self, _output: &SCRecordingOutput) {
            let _ = self.ivars().tx.send(RecEvent::Finished);
        }
    }
);

impl SchimRecordingDelegate {
    fn new(tx: mpsc::Sender<RecEvent>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(RecordingDelegateIvars { tx });
        unsafe { msg_send![super(this), init] }
    }
}

// Native glue uses CoreMedia types unavailable in the current objc2 features.
// All arguments are borrowed except the +1 object returned by schim_attach_writer.
unsafe extern "C" {
    fn schim_configure_mp4(
        cfg: *const SCStreamConfiguration,
        fps: i32,
        output: *const SCRecordingOutputConfiguration,
        hevc: bool,
    ) -> bool;
    fn schim_attach_writer(
        stream: *const SCStream,
        cfg: *const SCStreamConfiguration,
        output: *const SCRecordingOutputConfiguration,
        bitrate: u32,
    ) -> *mut NSObject;
    fn schim_finish_writer(writer: *const NSObject) -> bool;
}

enum Mp4Output {
    System {
        _recording_output: Retained<SCRecordingOutput>,
        _delegate: Retained<SchimRecordingDelegate>,
        events_rx: mpsc::Receiver<RecEvent>,
    },
    Manual(Retained<NSObject>),
}

struct SendMp4Handles {
    stream: Retained<SCStream>,
    output: Mp4Output,
    started_at: Instant,
    output_path: std::path::PathBuf,
}

// ScreenCaptureKit stream and recording output instances are thread-safe Objective-C capture objects.
unsafe impl Send for SendMp4Handles {}

struct GifWorkerHandles {
    stop_flag: Arc<AtomicBool>,
    paused_flag: Arc<AtomicBool>,
    frame_count: Arc<AtomicU64>,
    worker: Option<JoinHandle<Result<(), PalError>>>,
    started_at: Instant,
    output_path: std::path::PathBuf,
}

enum ActiveSession {
    Mp4(SendMp4Handles),
    Gif(GifWorkerHandles),
}

#[derive(Default)]
pub struct MacMediaRecorder {
    active: Option<ActiveSession>,
}

impl MacMediaRecorder {
    pub fn new() -> Self {
        Self { active: None }
    }
}

impl MediaRecorder for MacMediaRecorder {
    fn start(&mut self, config: RecordingConfig) -> Result<(), PalError> {
        if self.active.is_some() {
            return Err(PalError::RecordingFailed(
                "recording session already in progress".into(),
            ));
        }

        if !permissions::has_screen_capture_permission() {
            let _ = permissions::request_screen_capture_permission();
            if !permissions::has_screen_capture_permission() {
                return Err(PalError::PermissionDenied("Screen Recording"));
            }
        }

        if let Some(parent) = config.output_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| PalError::RecordingFailed(format!("mkdir failed: {e}")))?;
        }

        match config.format {
            RecordingFormat::Mp4 => self.start_mp4(config),
            RecordingFormat::Gif => self.start_gif(config),
        }
    }

    fn pause(&mut self) -> Result<(), PalError> {
        match &self.active {
            Some(ActiveSession::Gif(gif)) => {
                gif.paused_flag.store(true, Ordering::SeqCst);
                Ok(())
            }
            Some(ActiveSession::Mp4(_)) => Err(PalError::RecordingFailed(
                "pause is currently supported for GIF recordings".into(),
            )),
            None => Err(PalError::RecordingFailed("no active recording".into())),
        }
    }

    fn resume(&mut self) -> Result<(), PalError> {
        match &self.active {
            Some(ActiveSession::Gif(gif)) => {
                gif.paused_flag.store(false, Ordering::SeqCst);
                Ok(())
            }
            Some(ActiveSession::Mp4(_)) => Ok(()),
            None => Err(PalError::RecordingFailed("no active recording".into())),
        }
    }

    fn stop(mut self: Box<Self>) -> Result<RecordingSummary, PalError> {
        let Some(session) = self.active.take() else {
            return Err(PalError::RecordingFailed("no active recording".into()));
        };
        match session {
            ActiveSession::Mp4(mp4) => stop_mp4(mp4),
            ActiveSession::Gif(mut gif) => {
                gif.stop_flag.store(true, Ordering::SeqCst);
                if let Some(handle) = gif.worker.take() {
                    handle
                        .join()
                        .map_err(|_| PalError::RecordingFailed("GIF worker panicked".into()))??;
                }
                Ok(RecordingSummary {
                    output_path: gif.output_path,
                    duration_ms: gif.started_at.elapsed().as_millis() as u64,
                    frame_count: gif.frame_count.load(Ordering::SeqCst),
                })
            }
        }
    }
}

impl MacMediaRecorder {
    fn start_mp4(&mut self, config: RecordingConfig) -> Result<(), PalError> {
        let (_, filter, stream_cfg) = build_filter_and_config(&config, false)?;

        let rec_cfg = unsafe { SCRecordingOutputConfiguration::new() };
        let path_str = config
            .output_path
            .to_str()
            .ok_or_else(|| PalError::RecordingFailed("non-UTF-8 output path".into()))?;
        let url = NSURL::fileURLWithPath(&NSString::from_str(path_str));
        unsafe { rec_cfg.setOutputURL(&url) };

        let fps = config.fps.clamp(1, 120);
        let hevc = config.mp4.codec == schim_core::recording::Codec::Hevc;
        if !unsafe { schim_configure_mp4(&*stream_cfg, fps as i32, &*rec_cfg, hevc) } {
            return Err(PalError::RecordingFailed(
                "MP4 codec unavailable on this Mac".into(),
            ));
        }
        let size = unsafe { (stream_cfg.width() as u32, stream_cfg.height() as u32) };
        let bitrate = config.mp4.quality.bitrate(size, fps);
        let stream = unsafe {
            SCStream::initWithFilter_configuration_delegate(
                SCStream::alloc(),
                &filter,
                &stream_cfg,
                None,
            )
        };

        let output = if bitrate == 0 {
            let (tx, rx) = mpsc::channel();
            let delegate = SchimRecordingDelegate::new(tx);
            let rec_output = unsafe {
                SCRecordingOutput::initWithConfiguration_delegate(
                    SCRecordingOutput::alloc(),
                    &rec_cfg,
                    ProtocolObject::from_ref(&*delegate),
                )
            };

            unsafe { stream.addRecordingOutput_error(&rec_output) }
                .map_err(|e| PalError::RecordingFailed(e.localizedDescription().to_string()))?;

            Mp4Output::System {
                _recording_output: rec_output,
                _delegate: delegate,
                events_rx: rx,
            }
        } else {
            let writer = unsafe {
                Retained::from_raw(schim_attach_writer(
                    &*stream,
                    &*stream_cfg,
                    &*rec_cfg,
                    bitrate,
                ))
            }
            .ok_or_else(|| {
                PalError::RecordingFailed("Cannot create MP4 writer for selected settings".into())
            })?;
            Mp4Output::Manual(writer)
        };
        let (start_tx, start_rx) = mpsc::channel::<Result<(), String>>();
        let start_block = RcBlock::new(move |err: *mut NSError| {
            if !err.is_null() {
                let msg = unsafe { &*err }.localizedDescription().to_string();
                let _ = start_tx.send(Err(msg));
            } else {
                let _ = start_tx.send(Ok(()));
            }
        });
        unsafe { stream.startCaptureWithCompletionHandler(Some(&start_block)) };

        start_rx
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| PalError::RecordingFailed("timed out starting SCStream capture".into()))?
            .map_err(PalError::RecordingFailed)?;

        self.active = Some(ActiveSession::Mp4(SendMp4Handles {
            stream,
            output,
            started_at: Instant::now(),
            output_path: config.output_path,
        }));
        Ok(())
    }

    fn start_gif(&mut self, config: RecordingConfig) -> Result<(), PalError> {
        let (_disp, filter, stream_cfg) = build_filter_and_config(&config, true)?;
        let out_w = unsafe { stream_cfg.width() } as u16;
        let out_h = unsafe { stream_cfg.height() } as u16;
        let fps = config.fps.clamp(2, 20);
        let delay_cs = (100u32 / fps).max(4) as u16;

        let file = File::create(&config.output_path)
            .map_err(|e| PalError::RecordingFailed(format!("failed to create GIF file: {e}")))?;
        let writer = BufWriter::new(file);
        let mut encoder = GifEncoder::new(
            writer,
            GifConfig {
                width: out_w,
                height: out_h,
                default_delay_cs: delay_cs,
                quant_sample_factor: 10,
                repeat_count: 0,
            },
        )
        .map_err(|e| PalError::RecordingFailed(e.to_string()))?;

        struct SendGifArgs {
            filter: Retained<SCContentFilter>,
            cfg: Retained<SCStreamConfiguration>,
        }
        unsafe impl Send for SendGifArgs {}

        let args = SendGifArgs {
            filter,
            cfg: stream_cfg,
        };
        let stop_flag = Arc::new(AtomicBool::new(false));
        let paused_flag = Arc::new(AtomicBool::new(false));
        let frame_count = Arc::new(AtomicU64::new(0));

        let stop_c = Arc::clone(&stop_flag);
        let pause_c = Arc::clone(&paused_flag);
        let count_c = Arc::clone(&frame_count);
        let interval = Duration::from_millis((1000 / fps) as u64);

        let worker = thread::spawn(move || -> Result<(), PalError> {
            let args = args;
            while !stop_c.load(Ordering::SeqCst) {
                let tick = Instant::now();
                if !pause_c.load(Ordering::SeqCst)
                    && let Ok(cg_img) = capture_single_cg_image(&args.filter, &args.cfg)
                    && let Ok(frame) = cg_image_to_rgba_frame(&cg_img, 1.0)
                    && frame.width == u32::from(out_w)
                    && frame.height == u32::from(out_h)
                {
                    let _ = encoder.write_rgba_frame(&frame.data, Some(delay_cs));
                    count_c.fetch_add(1, Ordering::SeqCst);
                }
                let elapsed = tick.elapsed();
                if elapsed < interval {
                    thread::sleep(interval - elapsed);
                }
            }
            encoder
                .finish()
                .map_err(|e| PalError::RecordingFailed(e.to_string()))?;
            Ok(())
        });

        self.active = Some(ActiveSession::Gif(GifWorkerHandles {
            stop_flag,
            paused_flag,
            frame_count,
            worker: Some(worker),
            started_at: Instant::now(),
            output_path: config.output_path,
        }));
        Ok(())
    }
}

fn stop_mp4(mp4: SendMp4Handles) -> Result<RecordingSummary, PalError> {
    let (stop_tx, stop_rx) = mpsc::channel::<Result<(), String>>();
    let stop_block = RcBlock::new(move |err: *mut NSError| {
        if !err.is_null() {
            let msg = unsafe { &*err }.localizedDescription().to_string();
            let _ = stop_tx.send(Err(msg));
        } else {
            let _ = stop_tx.send(Ok(()));
        }
    });
    unsafe {
        mp4.stream
            .stopCaptureWithCompletionHandler(Some(&stop_block))
    };

    stop_rx
        .recv_timeout(Duration::from_secs(5))
        .map_err(|_| PalError::RecordingFailed("timed out stopping SCStream".into()))?
        .map_err(PalError::RecordingFailed)?;

    match mp4.output {
        Mp4Output::Manual(writer) => {
            if !unsafe { schim_finish_writer(&*writer) } {
                return Err(PalError::RecordingFailed(
                    "MP4 writer failed or timed out".into(),
                ));
            }
        }
        Mp4Output::System { events_rx, .. } => {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let remaining = deadline.saturating_duration_since(Instant::now());
                match events_rx.recv_timeout(remaining) {
                    Ok(RecEvent::Finished) => break,
                    Ok(RecEvent::Failed(e)) => return Err(PalError::RecordingFailed(e)),
                    Ok(RecEvent::Started) => continue,
                    Err(e) => {
                        return Err(PalError::RecordingFailed(format!("MP4 finalization: {e}")));
                    }
                }
            }
        }
    }
    Ok(RecordingSummary {
        output_path: mp4.output_path,
        duration_ms: mp4.started_at.elapsed().as_millis() as u64,
        frame_count: 0,
    })
}

fn build_filter_and_config(
    config: &RecordingConfig,
    cap_gif_width: bool,
) -> Result<
    (
        Retained<SCDisplay>,
        Retained<SCContentFilter>,
        Retained<SCStreamConfiguration>,
    ),
    PalError,
> {
    let topology = enumerate_cg_displays()?;
    let monitor = topology
        .monitor_by_id(config.display_id)
        .or_else(|| topology.primary_monitor())
        .ok_or_else(|| PalError::RecordingFailed("no display available for recording".into()))?;

    let content = fetch_shareable_content()?;
    let displays = unsafe { content.displays() };
    let mut target_display: Option<Retained<SCDisplay>> = None;
    for i in 0..displays.count() {
        let d = displays.objectAtIndex(i);
        if unsafe { d.displayID() } == monitor.id.0 {
            target_display = Some(d);
            break;
        }
    }
    let sc_display = target_display.ok_or_else(|| {
        PalError::RecordingFailed("target display not found in SCShareableContent".into())
    })?;

    // SharingType::None alone cannot keep the visible recording frame and HUD
    // out of ScreenCaptureKit. Exclude Schim itself for both MP4 and GIF so
    // even helper windows opened after this snapshot stay out of the output.
    let self_pid = std::process::id() as i32;
    let filter = if config.excluded_window_ids.is_empty() {
        let apps = unsafe { content.applications() };
        let app = (0..apps.count())
            .map(|i| apps.objectAtIndex(i))
            .find(|app| unsafe { app.processID() } == self_pid)
            .ok_or_else(|| {
                PalError::RecordingFailed("cannot exclude Schim from recording".into())
            })?;
        unsafe {
            SCContentFilter::initWithDisplay_excludingApplications_exceptingWindows(
                SCContentFilter::alloc(),
                &sc_display,
                &objc2_foundation::NSArray::from_retained_slice(&[app]),
                &objc2_foundation::NSArray::new(),
            )
        }
    } else {
        // Explicit window exclusions require the window-based initializer.
        let all_windows = unsafe { content.windows() };
        let mut excluded: Vec<Retained<SCWindow>> = Vec::new();
        for i in 0..all_windows.count() {
            let w = all_windows.objectAtIndex(i);
            let wid = unsafe { w.windowID() };
            let is_own_pid = unsafe { w.owningApplication() }
                .map(|app| unsafe { app.processID() } == self_pid)
                .unwrap_or(false);
            if is_own_pid || config.excluded_window_ids.contains(&wid) {
                excluded.push(w);
            }
        }
        let excluded_arr = objc2_foundation::NSArray::from_retained_slice(&excluded);

        unsafe {
            SCContentFilter::initWithDisplay_excludingWindows(
                SCContentFilter::alloc(),
                &sc_display,
                &excluded_arr,
            )
        }
    };

    let stream_cfg = unsafe { SCStreamConfiguration::new() };
    let scale = f64::from(monitor.scale_factor.max(1.0));
    let (mut out_w, mut out_h) = if let Some(region) = config.region_logical {
        let clamped_w = region.width.max(16.0);
        let clamped_h = region.height.max(16.0);
        unsafe {
            stream_cfg.setSourceRect(CGRect::new(
                CGPoint::new(region.x.max(0.0), region.y.max(0.0)),
                CGSize::new(clamped_w, clamped_h),
            ));
        }
        (
            ((clamped_w * scale).round() as u32 & !1).max(2),
            ((clamped_h * scale).round() as u32 & !1).max(2),
        )
    } else {
        (
            (monitor.physical_size.width & !1).max(2),
            (monitor.physical_size.height & !1).max(2),
        )
    };

    if !cap_gif_width {
        (out_w, out_h) = config.mp4.resolution.size((out_w, out_h));
        unsafe {
            stream_cfg.setQueueDepth(
                schim_core::recording::queue_depth(config.fps.clamp(1, 120)) as isize
            );
        }
    } else if out_w > 720 {
        let ratio = 720.0 / f64::from(out_w);
        out_w = 720;
        out_h = (((f64::from(out_h) * ratio).round() as u32) & !1).max(2);
    }

    unsafe {
        stream_cfg.setWidth(out_w as usize);
        stream_cfg.setHeight(out_h as usize);
        stream_cfg.setShowsCursor(true);
        stream_cfg.setScalesToFit(true);
        if !cap_gif_width {
            stream_cfg.setCapturesAudio(config.capture_system_audio);
            stream_cfg.setCaptureMicrophone(config.capture_microphone);
        }
    }

    Ok((sc_display, filter, stream_cfg))
}

fn capture_single_cg_image(
    filter: &SCContentFilter,
    config: &SCStreamConfiguration,
) -> Result<CFRetained<CGImage>, PalError> {
    let (tx, rx) = mpsc::channel::<Result<CFRetained<CGImage>, String>>();
    let block = RcBlock::new(move |img: *mut CGImage, err: *mut NSError| {
        if !err.is_null() {
            let msg = unsafe { &*err }.localizedDescription().to_string();
            let _ = tx.send(Err(msg));
            return;
        }
        let Some(nn) = NonNull::new(img) else {
            let _ = tx.send(Err("null CGImage".into()));
            return;
        };
        let retained = unsafe { CFRetained::retain(nn) };
        let _ = tx.send(Ok(retained));
    });
    unsafe {
        SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(
            filter,
            config,
            Some(&block),
        );
    }
    rx.recv_timeout(Duration::from_secs(2))
        .map_err(|_| PalError::RecordingFailed("GIF frame capture timed out".into()))?
        .map_err(PalError::RecordingFailed)
}
