//! On-demand, local decoding. Dropping the panel disconnects its result channel.
use crate::translation_ui::layout_overlay_bar;
use schim_core::{PhysicalRect, PointF, RectF, RgbaFrame, i18n};
use schim_render::{
    Scene, TextEngine,
    kurbo::Affine,
    toolbar::{bar_background, draw_action_label, draw_text_action_background},
};
use std::sync::{Arc, Mutex, mpsc};
use winit::window::Window;

#[derive(Debug, PartialEq)]
enum Failure {
    Busy,
    Missing,
    Invalid,
    TooLarge,
    Unavailable,
}
#[derive(Debug)]
struct Code {
    preview: String,
    text: String,
}
type ResultCode = Result<Code, Failure>;

fn decode(frame: &RgbaFrame, crop: PhysicalRect) -> ResultCode {
    use rxing::Exceptions;
    let crop = crop.clamp_to_bounds(frame.width, frame.height);
    if crop.width < 16 || crop.height < 8 {
        return Err(Failure::Missing);
    }
    if u64::from(crop.width) * u64::from(crop.height) > 20_000_000 {
        return Err(Failure::TooLarge);
    }
    let mut luma = Vec::with_capacity(crop.width as usize * crop.height as usize);
    for y in crop.y as usize..crop.y as usize + crop.height as usize {
        let start = (y * frame.width as usize + crop.x as usize) * 4;
        let row = &frame.data[start..start + crop.width as usize * 4];
        luma.extend(row.as_chunks::<4>().0.iter().map(|p| {
            ((77 * u32::from(p[0]) + 150 * u32::from(p[1]) + 29 * u32::from(p[2])) >> 8) as u8
        }));
    }
    let result = rxing::helpers::detect_in_luma(luma, crop.width, crop.height, None).map_err(
        |err| match err {
            Exceptions::NotFoundException(_) => Failure::Missing,
            Exceptions::ChecksumException(_) | Exceptions::FormatException(_) => Failure::Invalid,
            _ => Failure::Unavailable,
        },
    )?;
    let text = result.getText().to_owned();
    if text.trim().is_empty() || text.contains('\0') {
        return Err(Failure::Invalid);
    }
    let mut preview = format!("{:?}  ·  ", result.getBarcodeFormat()).replace('_', " ");
    let mut chars = text.chars().map(|c| if c.is_control() { ' ' } else { c });
    preview.extend(chars.by_ref().take(56));
    if chars.next().is_some() {
        preview.push('…');
    }
    Ok(Code { preview, text })
}

pub enum Action {
    Close,
    Retry,
    Stay,
}
enum State {
    Waiting(mpsc::Receiver<ResultCode>),
    Ready(ResultCode),
}
pub struct Scan {
    state: State,
    hits: Vec<RectF>,
    bounds: Option<RectF>,
    copied: Option<bool>,
}

impl Scan {
    pub fn start(window: &Arc<Window>, frame: Arc<RgbaFrame>, crop: PhysicalRect) -> Self {
        let (tx, rx) = mpsc::channel();
        let window = Arc::downgrade(window);
        let worker = std::thread::Builder::new()
            .name("schim-scan".into())
            .spawn(move || {
                // A superseded request may still be decoding a large crop. Bound peak memory.
                static DECODER: Mutex<()> = Mutex::new(());
                let result = match DECODER.try_lock() {
                    Ok(_guard) => decode(&frame, crop),
                    Err(_) => Err(Failure::Busy),
                };
                if tx.send(result).is_ok()
                    && let Some(window) = window.upgrade()
                {
                    window.request_redraw();
                }
            });
        Self {
            state: if worker.is_ok() {
                State::Waiting(rx)
            } else {
                State::Ready(Err(Failure::Unavailable))
            },
            hits: Vec::new(),
            bounds: None,
            copied: None,
        }
    }
    pub fn contains(&self, p: PointF) -> bool {
        self.bounds.is_some_and(|r| r.contains(p))
    }
    pub fn click(&mut self, p: PointF) -> Action {
        let Some(i) = self.hits.iter().position(|r| r.contains(p)) else {
            return Action::Stay;
        };
        if i + 1 == self.hits.len() {
            return Action::Close;
        }
        if i == 1 {
            match &self.state {
                State::Ready(Ok(code)) => {
                    self.copied = Some(
                        schim_pal::platform::default_clipboard()
                            .copy_text(&code.text)
                            .is_ok(),
                    )
                }
                State::Ready(Err(_)) => return Action::Retry,
                State::Waiting(_) => {}
            }
        }
        Action::Stay
    }
    pub fn draw(
        &mut self,
        scene: &mut Scene,
        te: &mut TextEngine,
        scale: f32,
        viewport: (f32, f32),
        toolbar: RectF,
        crop: RectF,
        p: PointF,
        dark: bool,
    ) {
        if let State::Waiting(rx) = &self.state {
            match rx.try_recv() {
                Ok(code) => self.state = State::Ready(code),
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.state = State::Ready(Err(Failure::Unavailable))
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        let t = i18n::t();
        let items = match &self.state {
            State::Waiting(_) => vec![t.scan_busy, t.tr_close],
            State::Ready(Ok(code)) => vec![
                code.preview.as_str(),
                match self.copied {
                    None => t.scan_copy,
                    Some(true) => t.tr_copied,
                    Some(false) => t.tr_copy_error,
                },
                t.tr_close,
            ],
            State::Ready(Err(reason)) => vec![
                match reason {
                    Failure::Busy => t.scan_wait,
                    Failure::Missing => t.scan_empty,
                    Failure::Invalid => t.scan_invalid,
                    Failure::TooLarge => t.scan_size,
                    Failure::Unavailable => t.scan_error,
                },
                t.tr_retry,
                t.tr_close,
            ],
        };
        let bar = layout_overlay_bar(te, &items, crop, toolbar, viewport);
        let tr = Affine::scale(scale.into());
        self.hits = bar.rects;
        self.bounds = self
            .hits
            .iter()
            .copied()
            .reduce(RectF::union)
            .map(|r| r.expanded(4.));
        if let Some(bounds) = self.bounds {
            bar_background(scene, bounds, dark, tr);
        }
        for (i, (&rect, label)) in self.hits.iter().zip(items).enumerate() {
            let fg = draw_text_action_background(
                scene,
                rect,
                false,
                i > 0 && rect.contains(p),
                i + 1 == self.hits.len(),
                dark,
                tr,
            );
            draw_action_label(scene, te, tr, rect, label, bar.font, fg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rxing::{BarcodeFormat, MultiFormatWriter, Writer};
    #[test]
    fn reads_qr_and_barcode_from_offset_selection() {
        for (format, expected) in [
            (BarcodeFormat::QR_CODE, "https://example.org/preview"),
            (BarcodeFormat::CODE_128, "Schim-123456"),
        ] {
            let matrix = MultiFormatWriter
                .encode(expected, &format, 420, 160)
                .unwrap();
            let (w, h) = (matrix.width(), matrix.height());
            let mut pixels = vec![255; ((w + 12) * (h + 16) * 4) as usize];
            for y in 0..h {
                for x in 0..w {
                    if matrix.get(x, y) {
                        let offset = (((y + 8) * (w + 12) + x + 6) * 4) as usize;
                        pixels[offset..offset + 3].fill(0);
                    }
                }
            }
            let frame = RgbaFrame::new(w + 12, h + 16, 2., pixels).unwrap();
            assert_eq!(
                decode(&frame, PhysicalRect::new(6, 8, w, h)).unwrap().text,
                expected
            );
        }
    }
    #[test]
    fn failure_keeps_retry_and_dismiss_reachable() {
        let mut scan = Scan {
            state: State::Ready(Err(Failure::Missing)),
            hits: vec![],
            bounds: None,
            copied: None,
        };
        let mut scene = Scene::new();
        let mut te = TextEngine::new();
        for width in [320., 720., 1280.] {
            let toolbar = RectF::new(0., 392., width, 82.);
            scan.draw(
                &mut scene,
                &mut te,
                1.,
                (width, 480.),
                toolbar,
                RectF::new(0., 0., width, 480.),
                PointF::new(0., 0.),
                width == 720.,
            );
            let bar = scan.bounds.unwrap();
            assert!(bar.x >= 0. && bar.right() <= width && bar.bottom() <= toolbar.y);
            assert!(matches!(scan.click(scan.hits[1].center()), Action::Retry));
            assert!(matches!(scan.click(scan.hits[2].center()), Action::Close));
        }
    }

    #[test]
    fn empty_or_tiny_area_reports_missing() {
        let frame = RgbaFrame::new(100, 100, 1., vec![255; 40000]).unwrap();
        for size in [0, 3, 100] {
            assert_eq!(
                decode(&frame, PhysicalRect::new(0, 0, size, size)).unwrap_err(),
                Failure::Missing
            );
        }
    }
}
