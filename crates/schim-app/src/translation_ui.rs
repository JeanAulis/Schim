use crate::translate::{self, LANG};
use schim_core::{
    ColorRgba, PointF, RectF, SchimDocument,
    i18n::{self, Strings},
    translation::Block,
};
use schim_render::{
    Scene, TextEngine,
    kurbo::{Affine, RoundedRect},
    peniko::{Color, Fill},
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
const PREF_PANEL_X: f32 = 184.0;
const PREF_PANEL_Y: f32 = 20.0;
const PREF_PANEL_WIDTH: f32 = 500.0;
const PREF_PANEL_MIN_HEIGHT: f32 = 400.0;
const PREF_PANEL_MAX_BOTTOM: f32 = 460.0;
const PREF_ROW_X: f32 = 193.0;
const PREF_ROW_WIDTH: f32 = 482.0;
const PREF_ROW_TOP: f32 = 30.0;
const PREF_ROW_PITCH: f32 = 36.0;

pub fn label(scene: &mut Scene, te: &mut TextEngine, s: f32, r: RectF, text: &str, active: bool) {
    draw_themed_label(scene, te, s, r, text, active, true, LABEL_FONT)
}

fn draw_themed_label(
    scene: &mut Scene,
    te: &mut TextEngine,
    s: f32,
    r: RectF,
    text: &str,
    active: bool,
    dark: bool,
    font: f32,
) {
    let tr = Affine::scale(s.into());
    let bg = if active {
        Color::from_rgb8(29, 97, 180)
    } else if !dark {
        Color::from_rgb8(236, 238, 243)
    } else {
        Color::from_rgb8(36, 40, 50)
    };
    let card = RoundedRect::new(
        r.x.into(),
        r.y.into(),
        r.right().into(),
        r.bottom().into(),
        6.,
    );
    scene.fill(Fill::NonZero, tr, bg, None, &card);
    scene.push_clip_layer(Fill::NonZero, tr, &card);
    te.draw_text(
        scene,
        text,
        PointF::new(r.x + 9., r.y + 6.),
        font,
        if dark || active {
            ColorRgba::WHITE
        } else {
            ColorRgba::BLACK
        },
        Some((r.width - LABEL_PAD_X).max(1.)),
        tr,
    );
    scene.pop_layer();
}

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
struct OverlayBarLayout {
    rects: Vec<RectF>,
    font: f32,
}

fn layout_overlay_bar(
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
        blocked.push((top.clamp(0., viewport.1), bottom.clamp(0., viewport.1)));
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
        if let Some(rx) = &self.rx
            && let Ok(result) = rx.try_recv()
        {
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
                t.tr_close,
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
        let i = self.hit_at(p)?;
        if i == self.hits.len() - 1 {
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
                let _ = schim_pal::platform::default_clipboard().copy_text(&text);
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
    ) {
        self.hits.clear();
        if self.status.is_none() && self.blocks.is_empty() {
            return;
        }
        let t = i18n::t();
        let crop = doc.crop_logical_rect();
        let items = self.overlay_items(t, doc.translation.is_empty());
        let layout = layout_overlay_bar(te, &items, crop, toolbar, viewport);
        for (i, r) in layout.rects.iter().enumerate() {
            draw_themed_label(
                scene,
                te,
                s,
                *r,
                items[i],
                if self.choosing {
                    i == self.lang
                } else {
                    i == 0 || i == 1 && self.compare
                },
                true,
                layout.font,
            );
            self.hits.push(*r);
        }
        if !self.choosing && self.compare && self.status.is_none() {
            let b = self
                .blocks
                .iter()
                .find(|b| b.rect.contains(p))
                .unwrap_or(&self.blocks[0]);
            let text = format!("{}\n\n{}", b.source, b.text);
            if let Some(card) = place_compare_card(te, &text, viewport, toolbar, &layout.rects) {
                label(scene, te, s, card, &text, false);
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrefMessage {
    Saved,
    Cleared,
    ClearFailed,
    WriteFailed,
    SaveFailed,
    Error(translate::TranslateError),
}

impl PrefMessage {
    pub fn text(self, t: &Strings) -> &'static str {
        match self {
            Self::Saved => t.tr_saved,
            Self::Cleared => t.tr_cleared,
            Self::ClearFailed => t.tr_clear_failed,
            Self::WriteFailed => t.tr_write_failed,
            Self::SaveFailed => t.tr_save_failed,
            Self::Error(error) => error.text(t),
        }
    }
}

#[derive(Debug, Clone)]
struct PrefLayout {
    toggle: RectF,
    panel: RectF,
    rows: Vec<RectF>,
    row_fonts: Vec<f32>,
    hint: RectF,
    hint_font: f32,
}

fn display_single_line(te: &mut TextEngine, text: &str, max_width: f32) -> String {
    let flat: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if te.measure_text(&flat, LABEL_MIN_FONT, None).0 <= max_width {
        return flat;
    }
    let chars: Vec<char> = flat.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        let mut candidate: String = chars[..mid].iter().collect();
        candidate.push('…');
        if te.measure_text(&candidate, LABEL_MIN_FONT, None).0 <= max_width {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let mut out: String = chars[..lo].iter().collect();
    out.push('…');
    out
}

fn preference_rows(
    te: &mut TextEngine,
    c: &translate::Config,
    secret: &str,
    t: &Strings,
) -> Vec<String> {
    let provider = [t.tr_apple, t.tr_azure, t.tr_openai][c.engine.min(2)];
    let mask = "•".repeat(secret.len().min(12));
    let max_width = (PREF_ROW_WIDTH - LABEL_PAD_X).max(1.);
    [
        i18n::fill(t.tr_engine, &[&provider]),
        i18n::fill(t.tr_region, &[&c.region]),
        i18n::fill(t.tr_base_url, &[&c.url]),
        i18n::fill(t.tr_model, &[&c.model]),
        t.tr_clear.to_owned(),
        i18n::fill(t.tr_key, &[&mask]),
        t.tr_save.to_owned(),
        t.tr_cancel.to_owned(),
    ]
    .into_iter()
    .map(|row| display_single_line(te, &row, max_width))
    .collect()
}

fn preference_hint_text(
    c: &translate::Config,
    message: Option<PrefMessage>,
    t: &Strings,
) -> String {
    format!(
        "{}\n{}\n{}",
        t.tr_privacy,
        if c.engine == 0 {
            t.tr_offline
        } else {
            t.tr_hint
        },
        message.map(|m| m.text(t)).unwrap_or("")
    )
}

fn layout_preferences(
    te: &mut TextEngine,
    title: &str,
    rows_text: &[String],
    hint_text: &str,
) -> PrefLayout {
    let title_width = (te.measure_text(title, LABEL_FONT, None).0 + LABEL_PAD_X + 16.)
        .ceil()
        .clamp(120., 180.);
    let toggle = RectF::new(10., 270., title_width, LABEL_MIN_HEIGHT);
    let mut rows = Vec::with_capacity(rows_text.len());
    let mut row_fonts = Vec::with_capacity(rows_text.len());
    let mut y = PREF_ROW_TOP;
    let max_width = (PREF_ROW_WIDTH - LABEL_PAD_X).max(1.);
    for text in rows_text {
        let mut font = LABEL_FONT;
        while font > LABEL_MIN_FONT && te.measure_text(text, font, None).0 > max_width {
            font -= 1.;
        }
        rows.push(RectF::new(PREF_ROW_X, y, PREF_ROW_WIDTH, LABEL_MIN_HEIGHT));
        row_fonts.push(font);
        y += PREF_ROW_PITCH;
    }
    let hint_top = y + 2.;
    let max_hint_height = (PREF_PANEL_MAX_BOTTOM - 8. - hint_top).max(LABEL_MIN_HEIGHT);
    let mut hint_font = LABEL_FONT;
    let mut hint_height = (te.measure_text(hint_text, hint_font, Some(max_width)).1 + LABEL_PAD_Y)
        .ceil()
        .max(LABEL_MIN_HEIGHT);
    while hint_height > max_hint_height && hint_font > LABEL_MIN_FONT {
        hint_font -= 1.;
        hint_height = (te.measure_text(hint_text, hint_font, Some(max_width)).1 + LABEL_PAD_Y)
            .ceil()
            .max(LABEL_MIN_HEIGHT);
    }
    let hint_height = hint_height.min(max_hint_height);
    let hint = RectF::new(PREF_ROW_X, hint_top, PREF_ROW_WIDTH, hint_height);
    let panel_height = (hint.bottom() + 8. - PREF_PANEL_Y)
        .clamp(PREF_PANEL_MIN_HEIGHT, PREF_PANEL_MAX_BOTTOM - PREF_PANEL_Y);
    let panel = RectF::new(PREF_PANEL_X, PREF_PANEL_Y, PREF_PANEL_WIDTH, panel_height);
    PrefLayout {
        toggle,
        panel,
        rows,
        row_fonts,
        hint,
        hint_font,
    }
}

#[derive(Default)]
pub struct Preferences {
    pub open: bool,
    config: translate::Config,
    secret: String,
    field: usize,
    message: Option<PrefMessage>,
    pending: Option<(usize, std::sync::mpsc::Receiver<Option<String>>)>,
    layout: Option<PrefLayout>,
}

fn spawn_paste(
    field: usize,
    window: Option<std::sync::Weak<Window>>,
    read: impl FnOnce() -> Option<String> + Send + 'static,
) -> (usize, mpsc::Receiver<Option<String>>) {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let pasted = read();
        if tx.send(pasted).is_ok()
            && let Some(w) = window.as_ref().and_then(|w| w.upgrade())
        {
            w.request_redraw();
        }
    });
    (field, rx)
}

impl Preferences {
    fn field_value_mut(&mut self, field: usize) -> Option<&mut String> {
        match field {
            1 => Some(&mut self.config.region),
            2 => Some(&mut self.config.url),
            3 => Some(&mut self.config.model),
            5 => Some(&mut self.secret),
            _ => None,
        }
    }

    /// Applies a completed background clipboard read (or drops it if the field/window changed).
    pub fn poll_pending(&mut self) {
        let Some((field, rx)) = self.pending.as_ref() else {
            return;
        };
        let field = *field;
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.pending = None;
                return;
            }
        };
        self.pending = None;
        if !self.open || self.field != field {
            return;
        }
        if let Some(text) = result
            && let Some(value) = self.field_value_mut(field)
        {
            *value = text;
            self.message = None;
        }
    }

    pub fn draw(&mut self, scene: &mut Scene, te: &mut TextEngine, s: f32, dark: bool) {
        let t = i18n::t();
        let title = t.tr_title;
        let rows = preference_rows(te, &self.config, &self.secret, t);
        let hint_text = preference_hint_text(&self.config, self.message, t);
        let layout = layout_preferences(te, title, &rows, &hint_text);
        let toggle = layout.toggle;
        let panel = layout.panel;
        let row_rects = layout.rows.clone();
        let row_fonts = layout.row_fonts.clone();
        let hint_rect = layout.hint;
        let hint_font = layout.hint_font;
        self.layout = Some(layout);
        draw_themed_label(scene, te, s, toggle, title, self.open, dark, LABEL_FONT);
        if !self.open {
            return;
        }
        draw_themed_label(scene, te, s, panel, "", false, dark, LABEL_FONT);
        for (i, row) in rows.iter().enumerate() {
            draw_themed_label(
                scene,
                te,
                s,
                row_rects[i],
                row,
                i == self.field || i == 6,
                dark,
                row_fonts[i],
            )
        }
        draw_themed_label(scene, te, s, hint_rect, &hint_text, false, dark, hint_font);
    }
    pub fn click(&mut self, p: PointF) -> bool {
        self.click_with_clear(p, |config| {
            let entry = config.entry().map_err(|_| PrefMessage::ClearFailed)?;
            match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(_) => Err(PrefMessage::ClearFailed),
            }
        })
    }
    fn click_with_clear(
        &mut self,
        p: PointF,
        clear_key: impl FnOnce(&translate::Config) -> Result<(), PrefMessage>,
    ) -> bool {
        let toggle = self
            .layout
            .as_ref()
            .map(|l| l.toggle)
            .unwrap_or(RectF::new(10., 270., 160., 32.));
        if toggle.contains(p) {
            *self = Self {
                open: !self.open,
                config: translate::Config::load(),
                ..Default::default()
            };
            return true;
        }
        if !self.open {
            return false;
        }
        let had_layout = self.layout.is_some();
        let (panel, row) = match self.layout.as_ref() {
            Some(layout) => (layout.panel, layout.rows.iter().position(|r| r.contains(p))),
            None => (RectF::new(184., 20., 500., 400.), None),
        };
        if !panel.contains(p) {
            *self = Self::default();
            return false;
        }
        if !had_layout {
            return true;
        }
        if let Some(field) = row {
            self.pending = None;
            self.field = field;
            self.message = None;
            match self.field {
                0 => {
                    self.config.engine = (self.config.engine + 1) % 3;
                    self.secret.clear()
                }
                4 if self.config.engine != 0 => {
                    self.secret.clear();
                    let result = clear_key(&self.config);
                    self.message = Some(match result {
                        Ok(()) => PrefMessage::Cleared,
                        Err(e) => e,
                    });
                }
                6 => {
                    let result = self.save();
                    self.message = Some(match result {
                        Ok(()) => {
                            self.secret.clear();
                            PrefMessage::Saved
                        }
                        Err(e) => e,
                    });
                }
                7 => *self = Self::default(),
                _ => {}
            }
        }
        true
    }
    fn save(&self) -> Result<(), PrefMessage> {
        let c = &self.config;
        c.validate(&self.secret).map_err(PrefMessage::Error)?;
        if c.engine != 0 && !self.secret.is_empty() {
            c.entry()
                .map_err(PrefMessage::Error)?
                .set_password(&self.secret)
                .map_err(|_| PrefMessage::WriteFailed)?;
        }
        let path = translate::Config::path();
        let body = toml::to_string(c).map_err(|_| PrefMessage::SaveFailed)?;
        std::fs::create_dir_all(path.parent().unwrap())
            .and_then(|_| std::fs::write(path, body))
            .map_err(|_| PrefMessage::SaveFailed)
    }
    pub fn key(&mut self, e: &winit::event::KeyEvent, primary: bool, window: &Arc<Window>) {
        self.handle_key(&e.logical_key, primary, e.repeat, Some(window));
    }

    fn handle_key(
        &mut self,
        logical_key: &winit::keyboard::Key,
        primary: bool,
        repeat: bool,
        window: Option<&Arc<Window>>,
    ) {
        self.handle_key_with_reader(logical_key, primary, repeat, window, || {
            schim_pal::platform::default_clipboard().read_text()
        });
    }

    fn handle_key_with_reader(
        &mut self,
        logical_key: &winit::keyboard::Key,
        primary: bool,
        repeat: bool,
        window: Option<&Arc<Window>>,
        reader: impl FnOnce() -> Option<String> + Send + 'static,
    ) {
        use winit::keyboard::{Key, NamedKey};
        if matches!(logical_key, Key::Named(NamedKey::Escape)) {
            *self = Self::default();
            return;
        }
        if !matches!(self.field, 1 | 2 | 3 | 5) {
            self.pending = None;
            return;
        }
        let paste =
            primary && matches!(logical_key, Key::Character(k) if k.eq_ignore_ascii_case("v"));
        if paste {
            if repeat {
                return;
            }
            self.pending = None;
            let field = self.field;
            let weak = window.map(Arc::downgrade);
            self.pending = Some(spawn_paste(field, weak, reader));
            self.message = None;
            return;
        }
        self.pending = None;
        let Some(value) = self.field_value_mut(self.field) else {
            return;
        };
        match logical_key {
            Key::Named(NamedKey::Backspace) => {
                value.pop();
            }
            Key::Character(k) if !primary => value.push_str(k),
            _ => {}
        }
        self.message = None;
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

#[test]
fn preferences_release_outside_clicks() {
    let mut p = Preferences {
        open: true,
        ..Default::default()
    };
    assert!(p.click(PointF::new(225., 350.)));
    assert!(!p.click(PointF::new(30., 90.)));
    assert!(!p.open);
}

#[cfg(test)]
mod pending_tests {
    use super::*;
    use schim_core::PointF;
    use std::{
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
            mpsc,
        },
        time::{Duration, Instant},
    };
    use winit::keyboard::Key;

    fn pending_pref(field: usize, rx: mpsc::Receiver<Option<String>>) -> Preferences {
        Preferences {
            open: true,
            field,
            pending: Some((field, rx)),
            ..Default::default()
        }
    }

    fn draw_pref(p: &mut Preferences) {
        let mut scene = Scene::new();
        let mut te = TextEngine::new();
        p.draw(&mut scene, &mut te, 1., true);
    }

    #[test]
    fn slow_clipboard_read_does_not_block_and_applies_unicode_and_empty() {
        let (gate_tx, gate_rx) = mpsc::channel::<()>();
        let started = Instant::now();
        let (field, rx) = spawn_paste(2, None, move || {
            gate_rx.recv().unwrap();
            Some("https://例子.org/v1".into())
        });
        assert!(started.elapsed() < Duration::from_millis(100));
        assert_eq!(field, 2);
        let mut p = pending_pref(field, rx);
        p.config.url = "old".into();
        p.poll_pending();
        assert!(p.pending.is_some());
        assert_eq!(p.config.url, "old");
        gate_tx.send(()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while p.pending.is_some() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
            p.poll_pending();
        }
        assert!(p.pending.is_none());
        assert_eq!(p.config.url, "https://例子.org/v1");

        let (tx, rx) = mpsc::channel();
        let mut p = pending_pref(1, rx);
        p.config.region = "old".into();
        tx.send(Some(String::new())).unwrap();
        p.poll_pending();
        assert_eq!(p.config.region, "");
    }

    #[test]
    fn none_and_disconnected_clipboard_keep_original_values() {
        let (tx, rx) = mpsc::channel();
        let mut p = pending_pref(3, rx);
        p.config.model = "model".into();
        tx.send(None).unwrap();
        p.poll_pending();
        assert!(p.pending.is_none());
        assert_eq!(p.config.model, "model");

        let (tx, rx) = mpsc::channel::<Option<String>>();
        let mut p = pending_pref(5, rx);
        p.secret = "secret".into();
        drop(tx);
        p.poll_pending();
        assert!(p.pending.is_none());
        assert_eq!(p.secret, "secret");
    }

    #[test]
    fn switching_field_or_engine_drops_pending_result() {
        let (tx, rx) = mpsc::channel();
        let mut p = pending_pref(1, rx);
        p.config.region = "old".into();
        p.config.url = "url".into();
        draw_pref(&mut p);
        assert!(p.click(PointF::new(200., 30. + 2. * 36. + 5.)));
        assert!(p.pending.is_none());
        assert_eq!(p.field, 2);
        let _ = tx.send(Some("late".into()));
        p.poll_pending();
        assert_eq!(p.config.region, "old");
        assert_eq!(p.config.url, "url");

        let (tx, rx) = mpsc::channel();
        let mut p = pending_pref(1, rx);
        p.config.region = "keep".into();
        draw_pref(&mut p);
        assert!(p.click(PointF::new(200., 35.)));
        assert!(p.pending.is_none());
        let _ = tx.send(Some("late".into()));
        p.poll_pending();
        assert_eq!(p.config.region, "keep");
    }

    #[test]
    fn save_and_close_drop_pending_without_applying_late_results() {
        let (tx, rx) = mpsc::channel();
        let mut p = pending_pref(1, rx);
        p.config.region = "bad\ncontrol".into();
        draw_pref(&mut p);
        assert!(p.click(PointF::new(200., 30. + 6. * 36. + 5.)));
        assert!(p.pending.is_none());
        let _ = tx.send(Some("late".into()));
        p.poll_pending();
        assert_eq!(p.config.region, "bad\ncontrol");

        let (tx, rx) = mpsc::channel();
        let mut p = pending_pref(1, rx);
        p.config.region = "keep".into();
        p.open = false;
        let _ = tx.send(Some("late".into()));
        p.poll_pending();
        assert!(p.pending.is_none());
        assert_eq!(p.config.region, "keep");

        let (tx, rx) = mpsc::channel();
        let mut p = pending_pref(1, rx);
        p.config.region = "keep".into();
        assert!(p.click(PointF::new(20., 280.)));
        assert!(p.pending.is_none());
        assert!(!p.open);
        assert!(p.click(PointF::new(20., 280.)));
        assert!(p.open && p.pending.is_none());
        let _ = tx.send(Some("late".into()));
        p.poll_pending();
        assert!(p.pending.is_none());
    }

    #[test]
    fn manual_edit_drops_pending_and_ignores_late_clipboard_result() {
        let (tx, rx) = mpsc::channel();
        let mut p = pending_pref(1, rx);
        p.config.region = "ab".into();
        p.handle_key(&Key::Character("c".into()), false, false, None);
        assert!(p.pending.is_none());
        assert_eq!(p.config.region, "abc");
        let _ = tx.send(Some("late".into()));
        p.poll_pending();
        assert_eq!(p.config.region, "abc");

        let mut p = Preferences {
            open: true,
            field: 1,
            ..Default::default()
        };
        p.config.region = "keep".into();
        p.handle_key(&Key::Character("v".into()), true, true, None);
        assert!(p.pending.is_none());
        assert_eq!(p.config.region, "keep");
    }

    #[test]
    fn paste_shortcut_only_spawns_background_read_for_editable_fields() {
        let calls = Arc::new(AtomicUsize::new(0));
        let mut p = Preferences {
            open: true,
            field: 0,
            ..Default::default()
        };
        let calls_in_non_editable = Arc::clone(&calls);
        p.handle_key_with_reader(&Key::Character("v".into()), true, false, None, move || {
            calls_in_non_editable.fetch_add(1, Ordering::Relaxed);
            None
        });
        assert!(p.pending.is_none());
        assert_eq!(calls.load(Ordering::Relaxed), 0);

        let calls_on_repeat = Arc::clone(&calls);
        let mut p = Preferences {
            open: true,
            field: 1,
            ..Default::default()
        };
        p.handle_key_with_reader(&Key::Character("v".into()), true, true, None, move || {
            calls_on_repeat.fetch_add(1, Ordering::Relaxed);
            None
        });
        assert!(p.pending.is_none());
        assert_eq!(calls.load(Ordering::Relaxed), 0);

        let (old_tx, old_rx) = mpsc::channel();
        let mut p = pending_pref(1, old_rx);
        let (gate_tx, gate_rx) = mpsc::channel::<()>();
        let calls_in_thread = Arc::clone(&calls);
        p.handle_key_with_reader(&Key::Character("v".into()), true, false, None, move || {
            gate_rx.recv().unwrap();
            calls_in_thread.fetch_add(1, Ordering::Relaxed);
            Some("注入文本".into())
        });
        assert!(p.pending.is_some());
        assert!(old_tx.send(Some("old".into())).is_err());
        p.poll_pending();
        assert!(p.pending.is_some());
        assert_eq!(calls.load(Ordering::Relaxed), 0);
        gate_tx.send(()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while p.pending.is_some() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
            p.poll_pending();
        }
        assert!(p.pending.is_none());
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert_eq!(p.config.region, "注入文本");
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
    fn overlay_status_and_pref_messages_follow_catalog() {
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
        for (message, zh_text, en_text) in [
            (PrefMessage::Saved, "已保存", "Saved"),
            (PrefMessage::Cleared, "已清除密钥", "Key cleared"),
            (
                PrefMessage::ClearFailed,
                "无法清除系统密钥",
                "Could not clear the stored key",
            ),
            (
                PrefMessage::WriteFailed,
                "无法写入系统凭据库",
                "Could not write to the system credential store",
            ),
            (
                PrefMessage::SaveFailed,
                "配置保存失败",
                "Could not save settings",
            ),
            (
                PrefMessage::Error(TranslateError::Controls),
                "配置包含控制字符",
                "Settings contain control characters",
            ),
            (
                PrefMessage::Error(TranslateError::Rate),
                "额度不足或请求过快",
                "Quota exceeded or too many requests",
            ),
        ] {
            assert_eq!(message.text(zh), zh_text);
            assert_eq!(message.text(en), en_text);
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
        expected.push(en.tr_close);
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
            [zh.tr_auth, zh.tr_target, zh.tr_close]
        );
        let (_tx, rx) = mpsc::channel::<Result<Vec<Block>, TranslateError>>();
        overlay.rx = Some(rx);
        assert_eq!(overlay.overlay_items(zh, false), [zh.tr_auth, zh.tr_close]);
    }

    #[test]
    fn preferences_layout_adapts_to_long_english_and_hides_secrets() {
        let mut te = TextEngine::new();
        let en = Locale::En.strings();
        let zh = Locale::ZhHans.strings();
        let mut config = translate::Config::default();
        config.engine = 2;
        config.region = "eastus".into();
        config.url = "https://translation.example.com/v1".into();
        config.model = "gpt-4o-mini".into();
        let secret = "super-secret-translation-key";
        for t in [zh, en] {
            let rows = preference_rows(&mut te, &config, secret, t);
            let hint = preference_hint_text(
                &config,
                Some(PrefMessage::Error(TranslateError::Network)),
                t,
            );
            assert!(!rows.iter().any(|row| row.contains(secret)));
            assert!(rows[5].contains('•'));
            assert!(hint.contains(t.tr_privacy));
            assert!(hint.contains(t.tr_hint));
            assert!(hint.contains(t.tr_network));
            let layout = layout_preferences(&mut te, t.tr_title, &rows, &hint);
            assert_eq!(layout.rows.len(), 8);
            assert_eq!(layout.row_fonts.len(), 8);
            for rect in &layout.rows {
                assert!(rect.x >= layout.panel.x && rect.right() <= layout.panel.right());
                assert!(rect.y >= layout.panel.y && rect.bottom() <= layout.panel.bottom());
            }
            for pair in layout.rows.windows(2) {
                assert!(pair[0].bottom() <= pair[1].y);
            }
            for ((row, font), rect) in rows.iter().zip(&layout.row_fonts).zip(&layout.rows) {
                let (_, text_height) = te.measure_text(row, *font, Some(482. - LABEL_PAD_X));
                assert!(rect.height >= text_height + LABEL_PAD_Y - 1.);
            }
            assert!(layout.hint.y >= layout.rows.last().unwrap().bottom());
            assert!(layout.hint.bottom() <= layout.panel.bottom());
            assert!(layout.panel.bottom() <= 468.01);
            let (_, measured_h) =
                te.measure_text(&hint, layout.hint_font, Some(482. - LABEL_PAD_X));
            assert!(layout.hint.height >= measured_h + LABEL_PAD_Y - 1.);
            assert!((LABEL_MIN_FONT..=LABEL_FONT).contains(&layout.hint_font));
        }
        let offline = translate::Config::default();
        assert!(preference_hint_text(&offline, None, en).contains(en.tr_offline));
    }

    #[test]
    fn preferences_click_uses_dynamic_layout_and_typed_messages() {
        let mut te = TextEngine::new();
        let mut p = Preferences {
            open: true,
            ..Default::default()
        };
        p.config.region = "bad\ncontrol".into();
        p.secret = "secret".into();
        let mut scene = Scene::new();
        p.draw(&mut scene, &mut te, 1., true);
        let layout = p.layout.clone().expect("preferences layout cached");
        assert!(p.click(layout.rows[2].center()));
        assert_eq!(p.field, 2);
        assert_eq!(p.message, None);

        p.field = 1;
        p.config.region = "bad\ncontrol".into();
        assert!(p.click(layout.rows[6].center()));
        assert_eq!(
            p.message,
            Some(PrefMessage::Error(TranslateError::Controls))
        );
        assert!(p.click(layout.rows[7].center()));
        assert!(!p.open);
    }

    #[test]
    fn preferences_long_and_multiline_values_keep_actions_inside_viewport() {
        let mut te = TextEngine::new();
        let en = Locale::En.strings();
        let long_url = format!("https://translation.example.com/{}", "a".repeat(600));
        let mut lines: Vec<String> = (0..30)
            .map(|i| format!("line {i:02} {}", "b".repeat(40)))
            .collect();
        lines.insert(0, format!("你好😀{}", "c".repeat(300)));
        let long_model = lines.join("\n");
        let mut p = Preferences {
            open: true,
            ..Default::default()
        };
        p.config.engine = 2;
        p.config.region = "eastus".into();
        p.config.url = long_url.clone();
        p.config.model = long_model.clone();
        p.secret = "super-secret-value".into();
        let mut scene = Scene::new();
        p.draw(&mut scene, &mut te, 1., true);
        let layout = p.layout.clone().expect("layout after draw");
        assert_eq!(layout.rows.len(), 8);
        for (i, rect) in layout.rows.iter().enumerate() {
            assert!(
                rect.height <= LABEL_MIN_HEIGHT + 0.01,
                "row {i} too tall: {rect:?}"
            );
            assert!(rect.bottom() <= 480., "row {i} out of viewport: {rect:?}");
            assert!(rect.x >= layout.panel.x && rect.right() <= layout.panel.right());
        }
        for pair in layout.rows.windows(2) {
            assert!(!rects_overlap(&pair[0], &pair[1]), "rows overlap: {pair:?}");
            assert!(pair[0].bottom() <= pair[1].y);
        }
        assert!(layout.rows[6].bottom() <= 480.);
        assert!(layout.rows[7].bottom() <= 480.);
        assert!(!rects_overlap(&layout.hint, &layout.rows[7]));
        assert!(layout.hint.y >= layout.rows[7].bottom());
        assert!(layout.hint.bottom() <= 480.);
        assert!(layout.hint.bottom() <= 460. + 0.01);
        assert!(layout.panel.bottom() <= 460. + 0.01);
        assert_eq!(p.config.url, long_url);
        assert_eq!(p.config.model, long_model);

        let rows = preference_rows(&mut te, &p.config, &p.secret, en);
        assert_eq!(rows.len(), 8);
        for row in &rows {
            assert!(
                !row.contains('\n') && !row.contains('\r'),
                "multiline row: {row:?}"
            );
            assert!(
                te.measure_text(row, LABEL_MIN_FONT, None).0 <= PREF_ROW_WIDTH - LABEL_PAD_X + 0.01,
                "row too wide: {row:?}"
            );
        }
        assert!(rows[2].contains("Base URL ") && rows[2].ends_with('…'));
        assert!(rows[3].contains("Model ") && rows[3].ends_with('…'));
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

    #[test]
    fn preferences_click_before_first_draw_does_not_trigger_destructive_row() {
        let mut te = TextEngine::new();
        let mut scene = Scene::new();
        let mut p = Preferences {
            open: true,
            ..Default::default()
        };
        p.config.engine = 2;
        p.config.url = "https://test.invalid/v1".into();
        p.secret = "keep-this-secret".into();
        let mut clear_calls = 0usize;
        assert!(p.layout.is_none());
        assert!(p.click_with_clear(PointF::new(200., 190.), |_| {
            clear_calls += 1;
            Ok(())
        }));
        assert!(p.click_with_clear(PointF::new(200., 262.), |_| {
            clear_calls += 1;
            Ok(())
        }));
        assert_eq!(clear_calls, 0);
        assert_eq!(p.secret, "keep-this-secret");
        assert_eq!(p.message, None);
        assert_eq!(p.config.engine, 2);
        assert_eq!(p.field, 0);

        p.draw(&mut scene, &mut te, 1., true);
        let layout = p.layout.clone().expect("layout after first draw");
        assert_eq!(layout.rows.len(), 8);
        let row4 = layout.rows[4].center();
        assert!(p.click_with_clear(row4, |config| {
            assert_eq!(config.engine, 2);
            clear_calls += 1;
            Ok(())
        }));
        assert_eq!(clear_calls, 1);
        assert!(p.secret.is_empty());
        assert_eq!(p.message, Some(PrefMessage::Cleared));
    }
}
