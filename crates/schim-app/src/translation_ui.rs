use crate::translate::{self, LANG};
use schim_core::{
    PointF, RectF, SchimDocument,
    i18n::{self, Strings},
    translation::Block,
};
use schim_render::{
    Scene, TextEngine,
    kurbo::Affine,
    toolbar::{bar_background, draw_action_label, draw_text_action_background},
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use winit::window::Window;

const LABEL_FONT: f32 = 13.0;
const LABEL_MIN_FONT: f32 = 9.0;
const LABEL_PAD_X: f32 = 16.0;
const LABEL_PAD_Y: f32 = 12.0;
const LABEL_MIN_WIDTH: f32 = 36.0;
const LABEL_MIN_HEIGHT: f32 = 32.0;
const BAR_GAP: f32 = 3.0;
const BAR_MARGIN: f32 = 6.0;
#[cfg(test)]
use schim_core::ColorRgba;

fn item_width(te: &mut TextEngine, text: &str, font: f32) -> f32 {
    (te.measure_text(text, font, None).0 + LABEL_PAD_X)
        .ceil()
        .max(LABEL_MIN_WIDTH)
}

fn item_height(te: &mut TextEngine, text: &str, font: f32, width: f32) -> f32 {
    let max_width = (width - LABEL_PAD_X).max(1.);
    (te.measure_text(text, font, Some(max_width)).1 + LABEL_PAD_Y)
        .ceil()
        .max(LABEL_MIN_HEIGHT)
}

#[derive(Debug, Clone)]
pub(super) struct OverlayBarLayout {
    pub(super) rects: Vec<RectF>,
    pub(super) font: f32,
}

pub(super) fn layout_overlay_bar(
    te: &mut TextEngine,
    items: &[&str],
    crop: RectF,
    toolbar: RectF,
    viewport: (f32, f32),
) -> OverlayBarLayout {
    if items.is_empty() {
        return OverlayBarLayout {
            rects: Vec::new(),
            font: LABEL_FONT,
        };
    }
    let available = (viewport.0 - 2. * BAR_MARGIN).max(0.);
    let gap = BAR_GAP;
    let mut font = LABEL_FONT;
    let mut single_row = None;
    while font >= LABEL_MIN_FONT {
        let widths: Vec<f32> = items.iter().map(|s| item_width(te, s, font)).collect();
        let total = widths.iter().sum::<f32>() + gap * ((items.len() - 1) as f32);
        if total <= available {
            single_row = Some(widths);
            break;
        }
        if font - 1. < LABEL_MIN_FONT {
            break;
        }
        font -= 1.;
    }
    let mut rows: Vec<Vec<(f32, f32)>> = Vec::new();
    if let Some(widths) = single_row {
        rows.push(widths.into_iter().map(|w| (w, LABEL_MIN_HEIGHT)).collect());
    } else {
        font = LABEL_MIN_FONT;
        let widths: Vec<f32> = items
            .iter()
            .map(|s| item_width(te, s, font).min(available))
            .collect();
        let mut row: Vec<(f32, f32)> = Vec::new();
        let mut row_width = 0.;
        for (text, width) in items.iter().zip(widths) {
            let needed = if row.is_empty() {
                width
            } else {
                row_width + gap + width
            };
            if !row.is_empty() && needed > available {
                rows.push(std::mem::take(&mut row));
                row_width = 0.;
            }
            row_width = if row.is_empty() {
                width
            } else {
                row_width + gap + width
            };
            row.push((width, item_height(te, text, font, width)));
        }
        if !row.is_empty() {
            rows.push(row);
        }
    }
    let mut total_height = 0.;
    for row in &mut rows {
        let row_height = row.iter().map(|(_, h)| *h).fold(LABEL_MIN_HEIGHT, f32::max);
        for (_, h) in row.iter_mut() {
            *h = row_height;
        }
        total_height += row_height;
    }
    total_height += gap * (rows.len().saturating_sub(1)) as f32;
    let y = bar_y(crop, toolbar, viewport.1, total_height);
    let mut rects = Vec::with_capacity(items.len());
    let mut row_y = y;
    for row in &rows {
        let row_width =
            row.iter().map(|(w, _)| *w).sum::<f32>() + gap * ((row.len().saturating_sub(1)) as f32);
        let row_height = row.first().map(|(_, h)| *h).unwrap_or(LABEL_MIN_HEIGHT);
        let max_x = (viewport.0 - BAR_MARGIN - row_width).max(0.);
        let min_x = BAR_MARGIN.min(max_x);
        let row_x = ((crop.x + crop.right() - row_width) / 2.).clamp(min_x, max_x);
        let mut x = row_x;
        for &(width, _) in row {
            rects.push(RectF::new(x, row_y, width, row_height));
            x += width + gap;
        }
        row_y += row_height + gap;
    }
    OverlayBarLayout { rects, font }
}

/// Outside the command list so that the notice can neither shift action
/// indices nor become a clipboard target. Keep the crop dimensions visible.
fn place_notice(
    te: &mut TextEngine,
    text: &str,
    bar: RectF,
    crop: RectF,
    toolbar: RectF,
    viewport: (f32, f32),
) -> Option<RectF> {
    let width = (te.measure_text(text, 11., None).0.ceil() + LABEL_PAD_X + 2.)
        .min(viewport.0 - 2. * BAR_MARGIN);
    if width < 100. {
        return None;
    }
    let height = te
        .measure_text(text, 11., Some(width - LABEL_PAD_X))
        .1
        .ceil()
        + 10.;
    let x = (bar.center().x - width * 0.5).clamp(
        BAR_MARGIN,
        (viewport.0 - BAR_MARGIN - width).max(BAR_MARGIN),
    );
    let badge_y = if crop.y > 30. {
        crop.y - 28.
    } else {
        crop.y + 8.
    };
    [
        bar.y - height - 5.,
        bar.bottom() + 5.,
        badge_y - height - 6.,
        badge_y + 28.,
        toolbar.y - height - 6.,
        toolbar.bottom() + 6.,
        BAR_MARGIN,
        viewport.1 - height - BAR_MARGIN,
    ]
    .into_iter()
    .find(|&y| {
        y >= BAR_MARGIN
            && y + height <= viewport.1 - BAR_MARGIN
            && (y + height <= bar.y - 4. || y >= bar.bottom() + 4.)
            && (y + height <= badge_y - 4. || y >= badge_y + 26.)
            && (toolbar.height <= 0. || y + height <= toolbar.y - 4. || y >= toolbar.bottom() + 4.)
    })
    .map(|y| RectF::new(x, y, width, height))
}

fn place_compare_card(
    te: &mut TextEngine,
    text: &str,
    viewport: (f32, f32),
    toolbar: RectF,
    bar_rects: &[RectF],
) -> Option<RectF> {
    if viewport.0 <= 0. || viewport.1 <= 0. {
        return None;
    }
    let bar_top = bar_rects.iter().map(|r| r.y).reduce(f32::min);
    let bar_bottom = bar_rects.iter().map(|r| r.bottom()).reduce(f32::max);
    let mut blocked: Vec<(f32, f32)> = Vec::new();
    if let (Some(top), Some(bottom)) = (bar_top, bar_bottom)
        && bottom > top
    {
        blocked.push((
            (top - 10.).clamp(0., viewport.1),
            (bottom + 10.).clamp(0., viewport.1),
        ));
    }
    if toolbar.height > 0. && toolbar.bottom() > toolbar.y {
        let top = toolbar.y.clamp(0., viewport.1);
        let bottom = toolbar.bottom().clamp(0., viewport.1);
        if bottom > top {
            blocked.push((top, bottom));
        }
    }
    blocked.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut merged: Vec<(f32, f32)> = Vec::new();
    for (start, end) in blocked {
        if let Some(last) = merged.last_mut()
            && start <= last.1
        {
            last.1 = last.1.max(end);
        } else {
            merged.push((start, end));
        }
    }
    let mut free: Vec<(f32, f32)> = Vec::new();
    let mut cursor = 0.;
    for (start, end) in merged {
        if start > cursor {
            free.push((cursor, start));
        }
        cursor = cursor.max(end);
    }
    if cursor < viewport.1 {
        free.push((cursor, viewport.1));
    }
    let &(start, end) = free
        .iter()
        .max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)))?;
    let available = end - start;
    if available <= 0. {
        return None;
    }
    let width = (viewport.0 - 2. * BAR_MARGIN).clamp(1., 484.);
    let max_text = (width - LABEL_PAD_X).max(1.);
    let max_height = available.min(viewport.1 * 0.45).max(0.);
    let desired = te.measure_text(text, LABEL_FONT, Some(max_text)).1 + 20.;
    let h = desired.min(max_height);
    if h <= 0. {
        return None;
    }
    let bar_bottom = bar_bottom.unwrap_or(f32::NEG_INFINITY);
    let top = if start >= bar_bottom { start } else { end - h };
    let max_x = (viewport.0 - BAR_MARGIN - width).max(0.);
    let x = bar_rects
        .first()
        .map(|r| r.x)
        .unwrap_or(BAR_MARGIN)
        .clamp(0., max_x);
    Some(RectF::new(x, top, width, h))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayStatus {
    Recognizing,
    NoText,
    Translating,
    Error(translate::TranslateError),
}

impl OverlayStatus {
    pub fn text(self, t: &Strings) -> &'static str {
        match self {
            Self::Recognizing => t.tr_recognizing,
            Self::NoText => t.tr_no_text,
            Self::Translating => t.tr_translating,
            Self::Error(error) => error.text(t),
        }
    }
}

fn lang_name(t: &Strings, index: usize) -> &'static str {
    match index {
        0 => t.tr_lang_zh,
        1 => t.tr_lang_en,
        2 => t.tr_lang_ja,
        3 => t.tr_lang_ko,
        _ => t.tr_lang_fr,
    }
}

#[derive(Default)]
pub struct Overlay {
    crop: Option<schim_core::PhysicalRect>,
    pub recognizing: bool,
    status: Option<OverlayStatus>,
    cancel: Arc<AtomicBool>,
    rx: Option<mpsc::Receiver<Result<Vec<Block>, translate::TranslateError>>>,
    blocks: Vec<Block>,
    lang: usize,
    choosing: bool,
    compare: bool,
    hits: Vec<RectF>,
    bar: Option<RectF>,
    notice: Option<RectF>,
    card: Option<RectF>,
    copy_result: Option<(usize, bool)>,
}
impl Drop for Overlay {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed)
    }
}
fn bar_y(crop: RectF, toolbar: RectF, viewport_height: f32, bar_height: f32) -> f32 {
    let max = (viewport_height - bar_height - 6.).max(6.);
    let preferred = if crop.y > bar_height + 64. {
        crop.y - bar_height - 56.
    } else {
        crop.bottom() + bar_height + 48.
    }
    .clamp(6., max);
    if toolbar.height <= 0.
        || preferred + bar_height + 6. <= toolbar.y
        || preferred >= toolbar.bottom() + 6.
    {
        return preferred;
    }
    if toolbar.y >= bar_height + 12. {
        toolbar.y - bar_height - 6.
    } else {
        (toolbar.bottom() + 6.).min(max)
    }
}

#[test]
fn full_screen_and_bottom_toolbar_do_not_overlap() {
    for crop in [
        RectF::new(0., 0., 900., 600.),
        RectF::new(0., 50., 900., 550.),
    ] {
        let bar = RectF::new(30., 510., 800., 84.);
        assert!(bar_y(crop, bar, 600., LABEL_MIN_HEIGHT) + LABEL_MIN_HEIGHT < bar.y);
    }
}
impl Overlay {
    pub fn begin(&mut self, doc: &mut SchimDocument) {
        doc.translation.clear();
        *self = Self::default();
        self.lang = translate::default_target();
        self.crop = Some(doc.crop_rect);
        self.recognizing = true;
        self.status = Some(OverlayStatus::Recognizing);
    }
    pub fn invalidate(
        &mut self,
        doc: &mut SchimDocument,
        pending: &mut crate::ocr_job::OcrPending,
        dismiss: bool,
    ) {
        if dismiss || self.crop.is_some_and(|crop| crop != doc.crop_rect) {
            *self = Self::default();
            doc.translation.clear();
            pending.cancel();
        }
    }
    pub fn fail(&mut self) {
        self.recognizing = false;
        self.status = Some(OverlayStatus::NoText);
    }
    pub fn send(&mut self, blocks: Vec<Block>, window: &Arc<Window>) {
        self.recognizing = false;
        if blocks.is_empty() {
            self.fail();
            return;
        }
        self.copy_result = None;
        self.status = Some(OverlayStatus::Translating);
        self.blocks = blocks.clone();
        let lang = LANG[self.lang];
        let cancel = self.cancel.clone();
        let win = Arc::downgrade(window);
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        std::thread::spawn(move || {
            let result = translate::run(blocks, lang, &cancel);
            if tx.send(result).is_ok()
                && let Some(w) = win.upgrade()
            {
                w.request_redraw()
            }
        });
    }
    pub fn poll(&mut self, doc: &mut SchimDocument) {
        if let Some(rx) = &self.rx {
            let result = match rx.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => Err(translate::TranslateError::Failed),
            };
            self.rx = None;
            match result {
                Ok(blocks) => {
                    self.status = None;
                    self.blocks = blocks.clone();
                    doc.translation = blocks
                }
                Err(e) => self.status = Some(OverlayStatus::Error(e)),
            }
        }
    }
    fn choose_language(&mut self, index: usize) -> bool {
        self.choosing = false;
        if index != self.lang || self.status.is_some() {
            self.lang = index;
            true
        } else {
            false
        }
    }
    pub fn contains(&self, p: PointF) -> bool {
        [self.bar, self.card, self.notice]
            .into_iter()
            .flatten()
            .any(|r| r.contains(p))
    }

    pub fn back(&mut self) -> bool {
        if self.choosing {
            self.choosing = false
        } else if self.compare {
            self.compare = false
        } else {
            return false;
        }
        self.hits.clear();
        true
    }

    fn hit_at(&self, p: PointF) -> Option<usize> {
        self.hits.iter().position(|r| r.contains(p))
    }
    fn overlay_items(&self, t: &Strings, translation_empty: bool) -> Vec<&'static str> {
        if self.choosing {
            vec![
                t.tr_lang_zh,
                t.tr_lang_en,
                t.tr_lang_ja,
                t.tr_lang_ko,
                t.tr_lang_fr,
                t.tr_back,
            ]
        } else if self.status.is_none() {
            vec![
                if translation_empty {
                    t.tr_show_translation
                } else {
                    t.tr_show_source
                },
                t.tr_compare,
                t.tr_copy_source,
                t.tr_copy_translation,
                lang_name(t, self.lang),
                t.tr_close,
            ]
        } else if self.rx.is_none() && !self.blocks.is_empty() {
            vec![
                self.status.map(|s| s.text(t)).unwrap_or(""),
                t.tr_target,
                t.tr_retry,
                t.tr_close,
            ]
        } else {
            vec![self.status.map(|s| s.text(t)).unwrap_or(""), t.tr_close]
        }
    }
    pub fn click(
        &mut self,
        p: PointF,
        doc: &mut SchimDocument,
        window: &Arc<Window>,
    ) -> Option<bool> {
        let Some(i) = self.hit_at(p) else {
            if self.choosing {
                self.back();
                return Some(false);
            }
            return self.contains(p).then_some(false);
        };
        self.copy_result = None;
        if i == self.hits.len() - 1 {
            if self.choosing {
                self.back();
                return Some(false);
            }
            doc.translation.clear();
            *self = Self::default();
            return Some(true);
        }
        if self.choosing {
            if self.choose_language(i) {
                doc.translation.clear();
                self.send(self.blocks.clone(), window)
            }
            self.hits.clear();
            return Some(false);
        }
        match i {
            0 if self.status.is_none() => {
                if doc.translation.is_empty() {
                    doc.translation = self.blocks.clone()
                } else {
                    doc.translation.clear()
                }
            }
            1 if self.status.is_some() => {
                self.choosing = true;
                self.hits.clear();
            }
            2 if self.status.is_some() => {
                self.hits.clear();
                self.send(self.blocks.clone(), window);
            }
            1 => self.compare = !self.compare,
            2 | 3 => {
                let text = self
                    .blocks
                    .iter()
                    .map(|b| {
                        if i == 2 {
                            b.source.as_str()
                        } else {
                            b.text.as_str()
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                self.copy_result = Some((
                    i,
                    schim_pal::platform::default_clipboard()
                        .copy_text(&text)
                        .is_ok(),
                ));
            }
            4 => {
                self.choosing = true;
                self.hits.clear();
            }
            _ => {}
        }
        Some(false)
    }
    pub fn draw(
        &mut self,
        scene: &mut Scene,
        te: &mut TextEngine,
        s: f32,
        viewport: (f32, f32),
        toolbar: RectF,
        doc: &SchimDocument,
        p: PointF,
        dark: bool,
    ) {
        if self
            .copy_result
            .is_some_and(|(i, _)| self.hit_at(p) != Some(i))
        {
            self.copy_result = None
        }
        self.bar = None;
        self.notice = None;
        self.card = None;
        self.hits.clear();
        if self.status.is_none() && self.blocks.is_empty() {
            return;
        }
        let t = i18n::t();
        let crop = doc.crop_logical_rect();
        let items = self.overlay_items(t, doc.translation.is_empty());
        let layout = layout_overlay_bar(te, &items, crop, toolbar, viewport);
        let tr = Affine::scale(s.into());
        if let (Some(first), Some(last)) = (layout.rects.first(), layout.rects.last()) {
            let left = layout.rects.iter().map(|r| r.x).fold(first.x, f32::min);
            let right = layout
                .rects
                .iter()
                .map(|r| r.right())
                .fold(first.right(), f32::max);
            let bounds = RectF::new(
                left - 4.,
                first.y - 4.,
                right - left + 8.,
                last.bottom() - first.y + 8.,
            );
            bar_background(scene, bounds, dark, tr);
            self.bar = Some(bounds);
            self.notice = place_notice(te, t.tr_original_notice, bounds, crop, toolbar, viewport);
            if let Some(rect) = self.notice {
                let fg = bar_background(scene, rect, dark, tr);
                draw_action_label(scene, te, tr, rect, t.tr_original_notice, 11., fg);
            }
        }
        for (i, r) in layout.rects.iter().enumerate() {
            let active = if self.choosing {
                i == self.lang
            } else {
                self.status.is_none() && i == 1 && self.compare
            };
            let hover = r.contains(p) && (self.status.is_none() || self.choosing || i != 0);
            let fg = draw_text_action_background(
                scene,
                *r,
                active,
                hover,
                !self.choosing && i + 1 == items.len(),
                dark,
                tr,
            );
            let label = match self.copy_result {
                Some((index, ok)) if index == i => {
                    if ok {
                        t.tr_copied
                    } else {
                        t.tr_copy_error
                    }
                }
                _ => items[i],
            };
            draw_action_label(scene, te, tr, *r, label, layout.font, fg);
            self.hits.push(*r);
        }
        if !self.choosing && self.compare && self.status.is_none() {
            let b = self
                .blocks
                .iter()
                .find(|b| b.rect.contains(p))
                .unwrap_or(&self.blocks[0]);
            let text = format!("{}\n\n{}", b.source, b.text);
            let mut occupied = layout.rects;
            occupied.extend(self.notice);
            if let Some(card) = place_compare_card(te, &text, viewport, toolbar, &occupied) {
                self.card = Some(card);
                let fg = bar_background(scene, card, dark, tr);
                draw_action_label(scene, te, tr, card, &text, LABEL_FONT, fg);
            }
        }
    }
}

#[test]
fn dismissal_and_crop_history_cancel_translation() {
    use schim_core::{PhysicalRect, RgbaFrame};
    let mut doc = SchimDocument::new(
        1,
        Arc::new(RgbaFrame::new(8, 8, 1., vec![0; 256]).unwrap()),
        PhysicalRect::new(0, 0, 8, 8),
    );
    let mut overlay = Overlay::default();
    let mut pending = crate::ocr_job::OcrPending::default();
    for action in 0..3 {
        overlay.begin(&mut doc);
        pending.begin();
        let cancel = overlay.cancel.clone();
        overlay.invalidate(&mut doc, &mut pending, false);
        assert!(pending.is_waiting());
        match action {
            0 => doc.set_crop_rect_recorded(PhysicalRect::new(1, 1, 4, 4)),
            1 => assert!(doc.undo()),
            _ => assert!(doc.redo()),
        }
        overlay.invalidate(&mut doc, &mut pending, action == 0);
        assert!(!pending.is_waiting() && cancel.load(Ordering::Relaxed) && !overlay.recognizing);
    }
}

#[cfg(test)]
mod i18n_layout_tests {
    use super::*;
    use crate::translate::TranslateError;
    use schim_core::i18n::Locale;
    use schim_core::{PhysicalRect, RgbaFrame};
    use std::collections::BTreeSet;

    fn sample_block() -> Block {
        Block {
            rect: RectF::new(1., 1., 4., 4.),
            source: "Hello".into(),
            text: "你好".into(),
            bg: ColorRgba::BLACK,
            fg: ColorRgba::WHITE,
            height: 12.,
        }
    }

    fn rects_overlap(a: &RectF, b: &RectF) -> bool {
        a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
    }

    #[test]
    fn overlay_status_messages_follow_catalog() {
        let zh = Locale::ZhHans.strings();
        let en = Locale::En.strings();
        for (status, zh_text, en_text) in [
            (OverlayStatus::Recognizing, "识别中…", "Recognizing…"),
            (
                OverlayStatus::NoText,
                "未识别到文字，请重新框选",
                "No text found. Select again.",
            ),
            (OverlayStatus::Translating, "翻译中…", "Translating…"),
            (
                OverlayStatus::Error(TranslateError::Network),
                "网络或代理错误，请检查连接",
                "Network or proxy error. Check your connection.",
            ),
            (
                OverlayStatus::Error(TranslateError::Offline),
                "需 macOS 26+ 和已下载语言包，请切换 Azure / OpenAI",
                "Requires macOS 26+ and downloaded language packs. Switch to Azure or OpenAI.",
            ),
        ] {
            assert_eq!(status.text(zh), zh_text);
            assert_eq!(status.text(en), en_text);
        }
    }

    #[test]
    fn overlay_english_bar_measures_dynamically_and_fits_viewport() {
        let mut te = TextEngine::new();
        let en = Locale::En.strings();
        let items = [
            en.tr_show_translation,
            en.tr_compare,
            en.tr_copy_source,
            en.tr_copy_translation,
            en.tr_lang_zh,
            en.tr_close,
        ];
        let crop = RectF::new(100., 100., 300., 200.);
        let viewport = (900., 600.);
        let layout = layout_overlay_bar(
            &mut te,
            &items,
            crop,
            RectF::new(30., 510., 800., 60.),
            viewport,
        );
        assert_eq!(layout.rects.len(), items.len());
        for (rect, item) in layout.rects.iter().zip(items.iter()) {
            let (text_width, _) = te.measure_text(item, layout.font, None);
            assert!(
                rect.width >= text_width + LABEL_PAD_X - 0.01,
                "button clipped for {item}: {rect:?}"
            );
            assert!(rect.x >= BAR_MARGIN - 0.01);
            assert!(rect.right() <= viewport.0 - BAR_MARGIN + 0.01);
            assert!(rect.bottom() <= viewport.1 - BAR_MARGIN + 0.01);
        }
        assert!(layout.rects[0].width > 78., "English label should grow");

        let narrow = (260., 400.);
        let narrow_layout =
            layout_overlay_bar(&mut te, &items, crop, RectF::new(0., 0., 0., 0.), narrow);
        assert_eq!(narrow_layout.rects.len(), items.len());
        let mut rows = BTreeSet::new();
        for rect in &narrow_layout.rects {
            assert!(rect.x >= BAR_MARGIN - 0.01);
            assert!(rect.right() <= narrow.0 - BAR_MARGIN + 0.01, "{rect:?}");
            assert!(rect.bottom() <= narrow.1 - 0.01, "{rect:?}");
            assert!(rect.width <= narrow.0 - 2. * BAR_MARGIN + 0.01);
            rows.insert(rect.y.to_bits());
        }
        assert!(rows.len() > 1, "narrow bar should wrap into multiple rows");

        let tiny = (40., 300.);
        let tiny_layout =
            layout_overlay_bar(&mut te, &items, crop, RectF::new(0., 0., 0., 0.), tiny);
        for rect in &tiny_layout.rects {
            assert!(rect.x >= 0. && rect.right() <= tiny.0 + 0.01, "{rect:?}");
            assert!(rect.width <= (tiny.0 - 2. * BAR_MARGIN).max(0.) + 0.01);
        }
    }

    #[test]
    fn overlay_draw_hits_match_layout_and_preserve_indices() {
        let mut te = TextEngine::new();
        let doc = SchimDocument::new(
            1,
            Arc::new(RgbaFrame::new(8, 8, 1., vec![0; 256]).unwrap()),
            PhysicalRect::new(0, 0, 8, 8),
        );
        let mut overlay = Overlay::default();
        overlay.blocks = vec![sample_block()];
        overlay.lang = 2;
        let viewport = (900., 600.);
        let toolbar = RectF::new(30., 510., 800., 60.);
        let mut scene = Scene::new();
        overlay.draw(
            &mut scene,
            &mut te,
            1.,
            viewport,
            toolbar,
            &doc,
            PointF::new(1., 1.),
            false,
        );
        let t = i18n::t();
        let items = overlay.overlay_items(t, doc.translation.is_empty());
        let expected =
            layout_overlay_bar(&mut te, &items, doc.crop_logical_rect(), toolbar, viewport);
        assert_eq!(overlay.hits.len(), items.len());
        for (hit, rect) in overlay.hits.iter().zip(&expected.rects) {
            assert_eq!(hit.x, rect.x);
            assert_eq!(hit.y, rect.y);
            assert_eq!(hit.width, rect.width);
            assert_eq!(hit.height, rect.height);
        }
        for (index, hit) in overlay.hits.iter().enumerate() {
            assert_eq!(overlay.hit_at(hit.center()), Some(index));
        }
        assert_eq!(
            overlay.hit_at(overlay.hits.last().unwrap().center()),
            Some(items.len() - 1)
        );
        let name_width = te
            .measure_text(lang_name(t, overlay.lang), expected.font, None)
            .0;
        assert!(overlay.hits[4].width >= name_width + LABEL_PAD_X - 0.01);
    }

    #[test]
    fn back_preserves_translated_blocks_and_returns_to_comparison() {
        let mut overlay = Overlay::default();
        overlay.blocks.push(sample_block());
        overlay.choosing = true;
        overlay.compare = true;
        assert!(overlay.back());
        assert!(!overlay.choosing && overlay.compare);
        assert!(overlay.back());
        assert!(!overlay.compare);
        assert!(!overlay.back());
        assert_eq!(overlay.blocks[0].text, "你好");
    }

    #[test]
    fn target_languages_keep_order_and_selection_semantics() {
        let zh = Locale::ZhHans.strings();
        let en = Locale::En.strings();
        assert_eq!(LANG, ["zh-Hans", "en", "ja", "ko", "fr"]);
        let zh_names: Vec<_> = (0..5).map(|i| lang_name(zh, i)).collect();
        let en_names: Vec<_> = (0..5).map(|i| lang_name(en, i)).collect();
        assert_eq!(zh_names, ["简体中文", "英语", "日语", "韩语", "法语"]);
        assert_eq!(
            en_names,
            [
                "Simplified Chinese",
                "English",
                "Japanese",
                "Korean",
                "French"
            ]
        );

        let mut overlay = Overlay::default();
        overlay.choosing = true;
        let mut expected = en_names.clone();
        expected.push(en.tr_back);
        assert_eq!(overlay.overlay_items(en, false), expected);

        for index in 0..5 {
            overlay.choosing = true;
            overlay.status = None;
            overlay.lang = 0;
            assert_eq!(overlay.choose_language(index), index != 0);
            assert_eq!(overlay.lang, index);
            assert!(!overlay.choosing);
            overlay.choosing = true;
            assert!(!overlay.choose_language(index));
        }
        overlay.choosing = true;
        overlay.lang = 2;
        overlay.status = Some(OverlayStatus::Error(TranslateError::Network));
        assert!(overlay.choose_language(2));

        overlay.choosing = false;
        overlay.status = None;
        overlay.lang = 3;
        let items = overlay.overlay_items(zh, true);
        assert_eq!(
            items,
            [
                zh.tr_show_translation,
                zh.tr_compare,
                zh.tr_copy_source,
                zh.tr_copy_translation,
                zh.tr_lang_ko,
                zh.tr_close
            ]
        );
        assert_eq!(overlay.overlay_items(zh, false)[0], zh.tr_show_source);

        overlay.blocks = vec![sample_block()];
        overlay.status = Some(OverlayStatus::Error(TranslateError::Auth));
        assert_eq!(
            overlay.overlay_items(zh, false),
            [zh.tr_auth, zh.tr_target, zh.tr_retry, zh.tr_close]
        );
        let (_tx, rx) = mpsc::channel::<Result<Vec<Block>, TranslateError>>();
        overlay.rx = Some(rx);
        assert_eq!(overlay.overlay_items(zh, false), [zh.tr_auth, zh.tr_close]);
    }

    #[test]
    fn translation_notice_has_no_action_index_and_avoids_controls() {
        let mut te = TextEngine::new();
        for locale in Locale::ALL {
            let t = locale.strings();
            let labels = [
                t.tr_show_source,
                t.tr_compare,
                t.tr_copy_source,
                t.tr_copy_translation,
                t.tr_target,
                t.tr_close,
            ];
            for (vw, vh) in [(320., 400.), (680., 480.), (900., 584.)] {
                for crop in [
                    RectF::new(0., 0., vw, vh),
                    RectF::new(60., 145., vw - 120., vh - 260.),
                ] {
                    let toolbar = RectF::new(6., vh - 96., vw - 12., 83.);
                    let layout = layout_overlay_bar(&mut te, &labels, crop, toolbar, (vw, vh));
                    let bar = layout
                        .rects
                        .iter()
                        .copied()
                        .reduce(RectF::union)
                        .unwrap()
                        .expanded(4.);
                    let notice =
                        place_notice(&mut te, t.tr_original_notice, bar, crop, toolbar, (vw, vh))
                            .unwrap();
                    assert_eq!(layout.rects.len(), labels.len());
                    assert!(!rects_overlap(&notice, &bar) && !rects_overlap(&notice, &toolbar));
                    assert!(notice.x >= 0. && notice.right() <= vw && notice.bottom() <= vh);
                }
            }
        }
    }

    #[test]
    fn compare_card_never_overlaps_multirow_bar_or_toolbar() {
        let mut te = TextEngine::new();
        let en = Locale::En.strings();
        let items = [
            en.tr_show_translation,
            en.tr_compare,
            en.tr_copy_source,
            en.tr_copy_translation,
            en.tr_lang_zh,
            en.tr_close,
        ];
        let viewport = (320., 400.);
        let crop = RectF::new(0., 0., 320., 400.);
        let toolbar = RectF::new(0., 254., 320., 134.);
        let layout = layout_overlay_bar(&mut te, &items, crop, toolbar, viewport);
        let rows: BTreeSet<_> = layout.rects.iter().map(|r| r.y.to_bits()).collect();
        assert!(
            rows.len() >= 2,
            "expected multi-row bar: {:?}",
            layout.rects
        );
        let long_text = (0..60)
            .map(|i| {
                format!(
                    "line {i:02} long bilingual comparison text {}",
                    "x".repeat(24)
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        let card = place_compare_card(&mut te, &long_text, viewport, toolbar, &layout.rects)
            .expect("compare card fits");
        for rect in &layout.rects {
            assert!(
                !rects_overlap(&card, rect),
                "card {card:?} overlaps bar {rect:?}"
            );
        }
        assert!(
            !rects_overlap(&card, &toolbar),
            "card {card:?} overlaps toolbar {toolbar:?}"
        );
        assert!(card.x >= 0. && card.right() <= viewport.0 + 0.01);
        assert!(card.y >= 0. && card.bottom() <= viewport.1 + 0.01);
        assert!(card.height <= viewport.1 * 0.45 + 0.01);
    }
}
