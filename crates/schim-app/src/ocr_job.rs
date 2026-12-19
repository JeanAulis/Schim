//! Runs OCR on a background thread and hands the result back to the event loop.
//!
//! The first accurate Vision OCR for an executable path has the Apple Neural Engine
//! daemon (`aned`) compile the text-recognition model, which takes 30-70 s; later runs
//! hit its cache and take ~0.1 s. On the main thread that first run froze every Schim
//! window, and quitting the frozen app threw the half-finished compile away, so the next
//! run froze again. Here the UI stays live: the window keeps an [`OcrPending`] ticket,
//! the app spawns the [`OcrRequest`], and the [`OcrDone`] comes back as a user event.

use std::thread::JoinHandle;

use schim_core::{OcrDocument, PhysicalRect, PointF, RgbaFrame, SchimDocument};
use schim_pal::{OcrHints, OcrProvider};
use winit::window::WindowId;

/// Where a finished recognition goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OcrTarget {
    /// Copy the text and nothing else (quick OCR: the overlay is already closed).
    Clipboard,
    /// Hand the result to the capture session or pin that owns this window.
    Window(WindowId),
}

/// One recognition, cut out of the document on the main thread.
pub struct OcrRequest {
    pub target: OcrTarget,
    pub ticket: u64,
    /// The document crop the frame was cut from; a result for another crop is stale.
    crop: PhysicalRect,
    frame: RgbaFrame,
    /// Logical position of `frame` in the document, added to every result quad.
    offset: PointF,
    accurate: bool,
}

/// A finished recognition on its way back to the event loop.
#[derive(Debug, Clone)]
pub struct OcrDone {
    pub target: OcrTarget,
    pub ticket: u64,
    pub crop: PhysicalRect,
    #[cfg(windows)]
    pub missing_language: bool,
    pub result: Result<OcrDocument, String>,
}

impl OcrRequest {
    /// Copies `doc`'s cropped region so the worker owns its pixels.
    pub fn from_doc(
        doc: &mut SchimDocument,
        accurate: bool,
        target: OcrTarget,
        ticket: u64,
    ) -> Result<Self, String> {
        let frame = doc.ensure_base_frame().map_err(|e| e.to_string())?;
        let frame = frame.crop(doc.crop_rect).map_err(|e| e.to_string())?;
        let crop = doc.crop_logical_rect();
        Ok(Self {
            target,
            ticket,
            crop: doc.crop_rect,
            frame,
            offset: PointF::new(crop.x, crop.y),
            accurate,
        })
    }

    fn run(self, provider: &dyn OcrProvider) -> OcrDone {
        let hints = OcrHints {
            accurate: self.accurate,
            ..Default::default()
        };
        let result = provider.recognize(&self.frame, &hints);
        #[cfg(windows)]
        let missing_language = matches!(&result,Err(schim_pal::PalError::OcrFailed(reason)) if reason==schim_pal::windows::MISSING_PACK);
        let result = result
            .map(|mut doc| {
                doc.translate(self.offset.x, self.offset.y);
                doc
            })
            .map_err(|e| e.to_string());
        OcrDone {
            target: self.target,
            ticket: self.ticket,
            crop: self.crop,
            #[cfg(windows)]
            missing_language,
            result,
        }
    }
}

/// Runs `request` on a new thread and passes the result to `deliver` from that thread.
pub fn spawn(
    request: OcrRequest,
    provider: &'static dyn OcrProvider,
    deliver: impl FnOnce(OcrDone) + Send + 'static,
) -> std::io::Result<JoinHandle<()>> {
    std::thread::Builder::new()
        .name("schim-ocr".into())
        .spawn(move || deliver(request.run(provider)))
}

/// The one recognition a window is waiting for. Results for any other ticket are stale:
/// the user cancelled, moved the selection, or asked again.
#[derive(Debug, Default)]
pub struct OcrPending {
    last_ticket: u64,
    waiting: Option<u64>,
}

impl OcrPending {
    /// Starts waiting for a new recognition and returns its ticket.
    pub fn begin(&mut self) -> u64 {
        self.last_ticket += 1;
        self.waiting = Some(self.last_ticket);
        self.last_ticket
    }

    pub fn is_waiting(&self) -> bool {
        self.waiting.is_some()
    }

    pub fn cancel(&mut self) {
        self.waiting = None;
    }

    /// Whether `ticket` is the awaited recognition; stops waiting if it is.
    pub fn finish(&mut self, ticket: u64) -> bool {
        if self.waiting == Some(ticket) {
            self.waiting = None;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use schim_core::{OcrLine, OcrQuad, RectF};
    use schim_pal::PalError;

    use super::*;

    /// Blocks inside `recognize` until the test lets it go, like a cold Vision model compile.
    struct GatedOcr {
        started: mpsc::Sender<(u32, u32, bool)>,
        release: Mutex<mpsc::Receiver<()>>,
    }

    impl OcrProvider for GatedOcr {
        fn recognize(&self, frame: &RgbaFrame, hints: &OcrHints) -> Result<OcrDocument, PalError> {
            self.started
                .send((frame.width, frame.height, hints.accurate))
                .unwrap();
            self.release.lock().unwrap().recv().unwrap();
            Ok(OcrDocument {
                lines: vec![OcrLine {
                    text: "Schim".into(),
                    quad: OcrQuad::from_rect(RectF::new(1.0, 2.0, 30.0, 10.0)),
                    confidence: 1.0,
                    words: Vec::new(),
                }],
                language_tags: Vec::new(),
            })
        }
    }

    fn doc_with_crop() -> SchimDocument {
        // 200x100 physical at 2x; crop the 100x40 physical region at (40, 20) => logical (20, 10).
        let frame = RgbaFrame::new(200, 100, 2.0, vec![255; 200 * 100 * 4]).unwrap();
        SchimDocument::new(1, Arc::new(frame), PhysicalRect::new(40, 20, 100, 40))
    }

    #[test]
    fn spawn_returns_while_recognition_is_still_running() {
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let provider = GatedOcr {
            started: started_tx,
            release: Mutex::new(release_rx),
        };

        let mut doc = doc_with_crop();
        let request = OcrRequest::from_doc(&mut doc, true, OcrTarget::Clipboard, 7).unwrap();
        let handle = spawn(request, Box::leak(Box::new(provider)), move |done| {
            done_tx.send(done).unwrap();
        })
        .unwrap();

        // The caller got control back while the provider is still blocked.
        let started = started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(started, (100, 40, true), "worker gets the cropped frame");
        assert!(done_rx.try_recv().is_err());

        release_tx.send(()).unwrap();
        let done = done_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        handle.join().unwrap();

        assert_eq!(done.target, OcrTarget::Clipboard);
        assert_eq!(done.ticket, 7);
        assert_eq!(done.crop, PhysicalRect::new(40, 20, 100, 40));
        let ocr = done.result.unwrap();
        let rect = ocr.lines[0].quad.bounding_rect();
        assert_eq!(
            (rect.x, rect.y),
            (21.0, 12.0),
            "quads move into document space"
        );
    }

    #[test]
    fn pending_accepts_only_the_awaited_ticket() {
        let mut pending = OcrPending::default();
        assert!(!pending.is_waiting());

        let first = pending.begin();
        let second = pending.begin();
        assert!(pending.is_waiting());
        assert!(!pending.finish(first), "superseded request is stale");
        assert!(pending.finish(second));
        assert!(!pending.is_waiting());
        assert!(!pending.finish(second), "a ticket is accepted once");

        let third = pending.begin();
        pending.cancel();
        assert!(!pending.finish(third), "cancelled request is stale");
    }
}
