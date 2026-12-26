use crate::translate::{self, LANG};
use schim_core::{ColorRgba, PointF, RectF, SchimDocument, translation::Block};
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

pub fn label(scene: &mut Scene, te: &mut TextEngine, s: f32, r: RectF, text: &str, active: bool) {
    themed_label(scene, te, s, r, text, active, true)
}
fn themed_label(
    scene: &mut Scene,
    te: &mut TextEngine,
    s: f32,
    r: RectF,
    text: &str,
    active: bool,
    dark: bool,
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
        13.,
        if dark || active {
            ColorRgba::WHITE
        } else {
            ColorRgba::BLACK
        },
        Some(r.width - 16.),
        tr,
    );
    scene.pop_layer();
}

#[derive(Default)]
pub struct Overlay {
    crop: Option<schim_core::PhysicalRect>,
    pub recognizing: bool,
    status: &'static str,
    cancel: Arc<AtomicBool>,
    rx: Option<mpsc::Receiver<Result<Vec<Block>, &'static str>>>,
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
fn bar_y(crop: RectF, toolbar: RectF, height: f32) -> f32 {
    let max = (height - 38.).max(6.);
    let preferred = if crop.y > 96. {
        crop.y - 88.
    } else {
        crop.bottom() + 80.
    }
    .clamp(6., max);
    if toolbar.height <= 0. || preferred + 38. <= toolbar.y || preferred >= toolbar.bottom() + 6. {
        return preferred;
    }
    if toolbar.y >= 44. {
        toolbar.y - 38.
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
        assert!(bar_y(crop, bar, 600.) + 32. < bar.y);
    }
}
impl Overlay {
    pub fn begin(&mut self, doc: &mut SchimDocument) {
        doc.translation.clear();
        *self = Self::default();
        self.crop = Some(doc.crop_rect);
        self.recognizing = true;
        self.status = "识别中…";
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
        self.status = "未识别到文字，请重新框选"
    }
    pub fn send(&mut self, blocks: Vec<Block>, window: &Arc<Window>) {
        self.recognizing = false;
        if blocks.is_empty() {
            self.fail();
            return;
        }
        self.status = "翻译中…";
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
                    self.status = "";
                    self.blocks = blocks.clone();
                    doc.translation = blocks
                }
                Err(e) => self.status = e,
            }
        }
    }
    pub fn click(
        &mut self,
        p: PointF,
        doc: &mut SchimDocument,
        window: &Arc<Window>,
    ) -> Option<bool> {
        let i = self.hits.iter().position(|r| r.contains(p))?;
        if i == self.hits.len() - 1 {
            doc.translation.clear();
            *self = Self::default();
            return Some(true);
        }
        if self.choosing {
            self.choosing = false;
            if i != self.lang || !self.status.is_empty() {
                self.lang = i;
                doc.translation.clear();
                self.send(self.blocks.clone(), window)
            }
            self.hits.clear();
            return Some(false);
        }
        match i {
            0 if self.status.is_empty() => {
                if doc.translation.is_empty() {
                    doc.translation = self.blocks.clone()
                } else {
                    doc.translation.clear()
                }
            }
            1 if !self.status.is_empty() => {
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
        if self.status.is_empty() && self.blocks.is_empty() {
            return;
        }
        let crop = doc.crop_logical_rect();
        let x = ((crop.x + crop.right() - 488.) / 2.).clamp(6., (viewport.0 - 500.).max(6.));
        let y = bar_y(crop, toolbar, viewport.1);
        let toggle = if doc.translation.is_empty() {
            "显示译文"
        } else {
            "显示原文"
        };
        let items = if self.choosing {
            vec![
                "简体中文",
                "English",
                "日本語",
                "한국어",
                "Français",
                "关闭 ×",
            ]
        } else if self.status.is_empty() {
            vec![
                toggle,
                "双语对照",
                "复制原文",
                "复制译文",
                LANG[self.lang],
                "关闭 ×",
            ]
        } else {
            if self.rx.is_none() && !self.blocks.is_empty() {
                vec![self.status, "目标语言", "关闭 ×"]
            } else {
                vec![self.status, "关闭 ×"]
            }
        };
        let mut left = x;
        for (i, t) in items.iter().enumerate() {
            let w = if !self.choosing && !self.status.is_empty() && i == 0 {
                if items.len() == 3 { 321. } else { 402. }
            } else {
                78.
            };
            let r = RectF::new(left, y, w, 32.);
            label(
                scene,
                te,
                s,
                r,
                t,
                if self.choosing {
                    i == self.lang
                } else {
                    i == 0 || i == 1 && self.compare
                },
            );
            self.hits.push(r);
            left += w + 3.;
        }
        if !self.choosing && self.compare && self.status.is_empty() {
            let b = self
                .blocks
                .iter()
                .find(|b| b.rect.contains(p))
                .unwrap_or(&self.blocks[0]);
            let text = format!("{}\n\n{}", b.source, b.text);
            let h = (te.measure_text(&text, 13., Some(465.)).1 + 20.).min(viewport.1 * 0.45);
            let top = if y > h + 8. && (toolbar.y >= y || toolbar.bottom() < y - h - 4.) {
                y - h - 4.
            } else {
                (y + 36.)
                    .max(if toolbar.y >= y {
                        toolbar.bottom() + 6.
                    } else {
                        0.
                    })
                    .min(viewport.1 - h)
            };
            label(scene, te, s, RectF::new(x, top, 484., h), &text, false);
        }
    }
}

#[derive(Default)]
pub struct Preferences {
    pub open: bool,
    config: translate::Config,
    secret: String,
    field: usize,
    message: &'static str,
    pending: Option<(usize, std::sync::mpsc::Receiver<Option<String>>)>,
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
            self.message = "";
        }
    }

    pub fn draw(&self, scene: &mut Scene, te: &mut TextEngine, s: f32, dark: bool) {
        let label = |scene: &mut Scene, te: &mut TextEngine, s, r, text: &str, active| {
            themed_label(scene, te, s, r, text, active, dark)
        };
        label(
            scene,
            te,
            s,
            RectF::new(10., 270., 160., 32.),
            "翻译 / Translation",
            self.open,
        );
        if !self.open {
            return;
        }
        let c = &self.config;
        let provider = ["Apple 离线", "Azure", "OpenAI 兼容"][c.engine.min(2)];
        let rows = [
            format!("翻译引擎    {provider}    ›   点击切换"),
            format!("Azure Region     {}", c.region),
            format!("Base URL     {}", c.url),
            format!("Model     {}", c.model),
            "清除已保存密钥".into(),
            format!(
                "API / Subscription Key（留空保留）   {}",
                "•".repeat(self.secret.len().min(12))
            ),
            "保存翻译设置".into(),
            "取消   Esc".into(),
        ];
        label(scene, te, s, RectF::new(184., 20., 500., 400.), "", false);
        for (i, row) in rows.iter().enumerate() {
            label(
                scene,
                te,
                s,
                RectF::new(193., 30. + i as f32 * 36., 482., 32.),
                row,
                i == self.field || i == 6,
            )
        }
        label(
            scene,
            te,
            s,
            RectF::new(193., 320., 482., 94.),
            &format!(
                "云端会将识别文字发送给所选服务商。密钥保存在系统凭据库。\n{}\n{}",
                if c.engine == 0 {
                    translate::OFFLINE
                } else {
                    "点击字段输入，支持粘贴。代理请在通用设置中配置。"
                },
                self.message
            ),
            false,
        );
    }
    pub fn click(&mut self, p: PointF) -> bool {
        if RectF::new(10., 270., 160., 32.).contains(p) {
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
        if !RectF::new(184., 20., 500., 400.).contains(p) {
            *self = Self::default();
            return false;
        }
        if RectF::new(193., 30., 482., 288.).contains(p) && (p.y - 30.) % 36. < 32. {
            self.pending = None;
            self.field = ((p.y - 30.) / 36.) as usize;
            self.message = "";
            match self.field {
                0 => {
                    self.config.engine = (self.config.engine + 1) % 3;
                    self.secret.clear()
                }
                4 if self.config.engine != 0 => {
                    self.secret.clear();
                    self.message =
                        match self
                            .config
                            .entry()
                            .and_then(|e| match e.delete_credential() {
                                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                                Err(_) => Err("无法清除系统密钥"),
                            }) {
                            Ok(()) => "已清除密钥",
                            Err(e) => e,
                        };
                }
                6 => {
                    self.message = match self.save() {
                        Ok(()) => {
                            self.secret.clear();
                            "已保存"
                        }
                        Err(e) => e,
                    }
                }
                7 => *self = Self::default(),
                _ => {}
            }
        }
        true
    }
    fn save(&self) -> Result<(), &'static str> {
        let c = &self.config;
        c.validate(&self.secret)?;
        if c.engine != 0 && !self.secret.is_empty() {
            c.entry()?
                .set_password(&self.secret)
                .map_err(|_| "无法写入系统凭据库")?
        }
        let path = translate::Config::path();
        std::fs::create_dir_all(path.parent().unwrap())
            .and_then(|_| std::fs::write(path, toml::to_string(c).unwrap()))
            .map_err(|_| "配置保存失败")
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
            self.message = "";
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
        self.message = "";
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
