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
}
impl Preferences {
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
    pub fn key(&mut self, e: &winit::event::KeyEvent, primary: bool) {
        use winit::keyboard::{Key, NamedKey};
        if e.logical_key == Key::Named(NamedKey::Escape) {
            *self = Self::default();
            return;
        }
        let value = match self.field {
            1 => &mut self.config.region,
            2 => &mut self.config.url,
            3 => &mut self.config.model,

            5 => &mut self.secret,
            _ => return,
        };
        match &e.logical_key {
            Key::Named(NamedKey::Backspace) => {
                value.pop();
            }
            Key::Character(k) if primary && k.eq_ignore_ascii_case("v") => {
                #[cfg(windows)]
                let pasted = schim_pal::windows::WindowsClipboard::read_unicode_text();
                #[cfg(not(windows))]
                let pasted = std::process::Command::new("/usr/bin/pbpaste")
                    .output()
                    .ok()
                    .and_then(|out| String::from_utf8(out.stdout).ok());
                if let Some(text) = pasted {
                    *value = text
                }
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
