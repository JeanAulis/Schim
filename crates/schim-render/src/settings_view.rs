//! Pure-GPU (`vello` + `parley`) macOS-style sidebar Settings panel renderer.

use schim_core::i18n;
use schim_core::{
    COLOR_FORMAT_PRESETS, COLOR_PRESETS, ColorFormat, ColorRgba, GIF_FPS_PRESETS,
    GpuPowerPreference, LOG_MAX_KB_PRESETS, Language, LogEntry, LogLevel, MP4_FPS_PRESETS,
    OcrAccuracy, PointF, RecordingFormatPref, RectF, STROKE_WIDTH_PRESETS, SettingsCategory,
    ShortcutConfig, ShortcutSlot,
};
use vello::Scene;
use vello::kurbo::{Affine, Circle, Rect, RoundedRect, Stroke};
use vello::peniko::{Color, Fill};

use crate::canvas::{to_kurbo_rect, to_peniko};
use crate::icons::{Icon, draw_icon};
use crate::text::TextEngine;

pub const SETTINGS_WINDOW_WIDTH: f32 = 760.0;
pub const SETTINGS_WINDOW_HEIGHT: f32 = 560.0;
pub const SETTINGS_WINDOW_MIN_WIDTH: f32 = 680.0;
pub const SETTINGS_WINDOW_MIN_HEIGHT: f32 = 480.0;

const SIDEBAR_W: f32 = 192.0;
const HEADER_H: f32 = 58.0;
const FOOTER_H: f32 = 44.0;
const BANNER_H: f32 = 38.0;
const ROW_H: f32 = 44.0;
const DROPDOWN_ITEM_H: f32 = 28.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropdownId {
    Language,
    DockVisibility,
    GpuPower,
    DefaultColor,
    StrokeWidth,
    ColorFormat,
    OcrAccuracy,
    DefaultRecordingFormat,
    Mp4Fps,
    GifFps,
    SystemAudio,
    Microphone,
    LogLevel,
    LogToFile,
    LogMaxFileSize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirectoryTarget {
    SaveScreenshot,
    SaveRecording,
    LogDir,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsButtonKind {
    SidebarCategory(SettingsCategory),
    DropdownTrigger(DropdownId),
    DropdownOption(DropdownId, usize),
    ChooseDirectory(DirectoryTarget),
    OpenDirectory(DirectoryTarget),
    SlotPill(ShortcutSlot),
    ResetShortcuts,
    ResetAllDefaults,
    OpenConfigFile,
    ReloadFromDisk,
    OpenLogFile,
    CopyLogs,
    ClearLogs,
    RestartApp,
    Close,
}

#[derive(Debug, Clone, Default)]
pub struct SettingsLayout {
    pub buttons: Vec<(SettingsButtonKind, RectF)>,
    pub dropdown_items: Vec<(SettingsButtonKind, RectF)>,
    pub dropdown_menu_rect: Option<RectF>,
    pub body_rect: RectF,
    pub body_max_scroll: f32,
    pub log_box_rect: Option<RectF>,
    pub log_max_scroll: f32,
}

impl SettingsLayout {
    pub fn hit_test(&self, pt: PointF) -> Option<SettingsButtonKind> {
        if let Some(hit) = self
            .dropdown_items
            .iter()
            .rev()
            .find(|(_, r)| r.contains(pt))
            .map(|(k, _)| *k)
        {
            return Some(hit);
        }
        self.buttons
            .iter()
            .rev()
            .find(|(_, r)| r.contains(pt))
            .map(|(k, _)| *k)
    }
}

pub struct SettingsValuesView<'a> {
    pub language: Language,
    pub show_in_dock: bool,
    pub gpu_power_preference: GpuPowerPreference,
    pub default_color: ColorRgba,
    pub stroke_width: f32,
    pub color_format: ColorFormat,
    pub ocr_accuracy: OcrAccuracy,
    pub save_dir_display: &'a str,
    pub recording_dir_display: &'a str,
    pub default_recording_format: RecordingFormatPref,
    pub mp4_fps: u32,
    pub gif_fps: u32,
    pub capture_system_audio: bool,
    pub capture_microphone: bool,
    pub shortcuts: &'a ShortcutConfig,
    pub log_level: LogLevel,
    pub log_file_enabled: bool,
    pub log_max_file_size_kb: u32,
    pub log_dir_display: &'a str,
}

pub struct SettingsPanelView<'a> {
    pub viewport_logical: (f32, f32),
    pub scale_factor: f32,
    pub active_category: SettingsCategory,
    pub values: SettingsValuesView<'a>,
    pub restart_needed: bool,
    pub dock_restart_pending: bool,
    pub gpu_restart_pending: bool,
    pub open_dropdown: Option<DropdownId>,
    pub recording_slot: Option<ShortcutSlot>,
    pub hovered_button: Option<SettingsButtonKind>,
    pub os_conflict_slots: &'a [ShortcutSlot],
    pub logs: &'a [LogEntry],
    pub body_scroll_y: f32,
    pub log_scroll_y: f32,
    pub status_message: &'a str,
    pub status_is_error: bool,
}

#[derive(Clone)]
struct DropdownOption {
    label: String,
    swatch: Option<ColorRgba>,
    selected: bool,
}

struct RowText<'a> {
    title: &'a str,
    desc: &'a str,
    restart_badge: bool,
    restart_pending: bool,
}

/// Renders the dark macOS-style sidebar Settings panel using `vello + parley`.
pub fn draw_settings_panel(
    scene: &mut Scene,
    view: &SettingsPanelView<'_>,
    text_engine: &mut TextEngine,
) -> SettingsLayout {
    scene.reset();
    let (vw, vh) = view.viewport_logical;
    let ui_to_phys = Affine::scale(f64::from(view.scale_factor.max(0.1)));

    // Main background
    let bg = Rect::new(0.0, 0.0, f64::from(vw), f64::from(vh));
    scene.fill(
        Fill::NonZero,
        ui_to_phys,
        Color::from_rgba8(24, 24, 27, 255),
        None,
        &bg,
    );

    let mut layout = SettingsLayout::default();

    draw_sidebar(scene, text_engine, view, &mut layout, ui_to_phys, vh);

    let main_x = SIDEBAR_W;
    let main_w = (vw - main_x).max(260.0);
    draw_content_header(scene, text_engine, view, ui_to_phys, main_x, main_w);

    let mut body_top = HEADER_H + 12.0;
    if view.restart_needed {
        let banner_rect = RectF::new(main_x + 20.0, body_top, main_w - 40.0, BANNER_H);
        draw_restart_banner(
            scene,
            text_engine,
            view,
            &mut layout,
            ui_to_phys,
            banner_rect,
        );
        body_top += BANNER_H + 12.0;
    }

    let footer_y = vh - FOOTER_H;
    let body_rect = RectF::new(
        main_x,
        body_top,
        main_w,
        (footer_y - body_top - 4.0).max(80.0),
    );
    layout.body_rect = body_rect;

    let pad_x = main_x + 20.0;
    let content_w = (main_w - 40.0).max(220.0);
    let scroll_y = view.body_scroll_y.max(0.0);
    let mut trigger_rects: Vec<(DropdownId, RectF)> = Vec::new();

    // Clip scrollable main body without allocating an offscreen GPU layer.
    scene.push_clip_layer(Fill::NonZero, ui_to_phys, &to_kurbo_rect(body_rect));

    let content_start_y = body_rect.y + 4.0 - scroll_y;
    let content_end_y = match view.active_category {
        SettingsCategory::General => draw_general_tab(
            scene,
            text_engine,
            view,
            &mut layout,
            &mut trigger_rects,
            ui_to_phys,
            pad_x,
            content_start_y,
            content_w,
        ),
        SettingsCategory::Capture => draw_capture_tab(
            scene,
            text_engine,
            view,
            &mut layout,
            &mut trigger_rects,
            ui_to_phys,
            pad_x,
            content_start_y,
            content_w,
        ),
        SettingsCategory::Recording => draw_recording_tab(
            scene,
            text_engine,
            view,
            &mut layout,
            &mut trigger_rects,
            ui_to_phys,
            pad_x,
            content_start_y,
            content_w,
        ),
        SettingsCategory::Shortcuts => draw_shortcuts_tab(
            scene,
            text_engine,
            view,
            &mut layout,
            ui_to_phys,
            pad_x,
            content_start_y,
            content_w,
        ),
        SettingsCategory::Logs => draw_logs_tab(
            scene,
            text_engine,
            view,
            &mut layout,
            &mut trigger_rects,
            ui_to_phys,
            pad_x,
            content_start_y,
            content_w,
            body_rect.bottom(),
        ),
    };

    scene.pop_layer();

    let total_content_h = (content_end_y - content_start_y) + 16.0;
    layout.body_max_scroll = (total_content_h - body_rect.height).max(0.0);
    if layout.body_max_scroll > 0.5 {
        draw_scrollbar_thumb(
            scene,
            ui_to_phys,
            RectF::new(
                body_rect.right() - 7.0,
                body_rect.y + 4.0,
                4.0,
                body_rect.height - 8.0,
            ),
            scroll_y,
            layout.body_max_scroll,
            body_rect.height / total_content_h.max(1.0),
        );
    }

    draw_footer(
        scene,
        text_engine,
        view,
        &mut layout,
        ui_to_phys,
        main_x,
        main_w,
        footer_y,
    );

    // Floating dropdown menu painted last so it overlays cards, headers, and footer.
    if let Some(dd_id) = view.open_dropdown
        && let Some((_, trigger_rect)) = trigger_rects.iter().find(|(id, _)| *id == dd_id)
    {
        draw_open_dropdown_menu(
            scene,
            text_engine,
            view,
            &mut layout,
            ui_to_phys,
            dd_id,
            *trigger_rect,
            vw,
            vh,
        );
    }

    layout
}

fn draw_sidebar(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    layout: &mut SettingsLayout,
    ui_to_phys: Affine,
    vh: f32,
) {
    let sidebar_bg = Rect::new(0.0, 0.0, f64::from(SIDEBAR_W), f64::from(vh));
    scene.fill(
        Fill::NonZero,
        ui_to_phys,
        Color::from_rgba8(20, 20, 24, 255),
        None,
        &sidebar_bg,
    );
    let divider = Rect::new(
        f64::from(SIDEBAR_W - 1.0),
        0.0,
        f64::from(SIDEBAR_W),
        f64::from(vh),
    );
    scene.fill(
        Fill::NonZero,
        ui_to_phys,
        Color::from_rgba8(46, 46, 52, 255),
        None,
        &divider,
    );

    // Brand header
    text_engine.draw_text(
        scene,
        "Schim",
        PointF::new(18.0, 18.0),
        16.0,
        ColorRgba::WHITE,
        None,
        ui_to_phys,
    );
    text_engine.draw_text(
        scene,
        concat!("macOS · v", env!("CARGO_PKG_VERSION")),
        PointF::new(18.0, 39.0),
        10.5,
        ColorRgba::new(113, 113, 122, 255),
        None,
        ui_to_phys,
    );

    let t = i18n::t();
    let cats: [(SettingsCategory, Icon, &str); 5] = [
        (SettingsCategory::General, Icon::Sliders, t.cat_general),
        (SettingsCategory::Capture, Icon::Pen, t.cat_capture),
        (SettingsCategory::Recording, Icon::Video, t.cat_recording),
        (SettingsCategory::Shortcuts, Icon::Keyboard, t.cat_shortcuts),
        (SettingsCategory::Logs, Icon::LogDoc, t.cat_logs),
    ];

    let mut y = 68.0f32;
    let item_h = 34.0f32;
    let item_w = SIDEBAR_W - 24.0;
    for (cat, icon, label) in cats {
        let rect = RectF::new(12.0, y, item_w, item_h);
        let kind = SettingsButtonKind::SidebarCategory(cat);
        let is_active = view.active_category == cat;
        let is_hovered = view.hovered_button == Some(kind);

        if is_active || is_hovered {
            let fill = if is_active {
                Color::from_rgba8(37, 99, 235, 58)
            } else {
                Color::from_rgba8(39, 39, 45, 220)
            };
            let rr = RoundedRect::from_rect(to_kurbo_rect(rect), 7.0);
            scene.fill(Fill::NonZero, ui_to_phys, fill, None, &rr);
            if is_active {
                scene.stroke(
                    &Stroke::new(1.0),
                    ui_to_phys,
                    Color::from_rgba8(59, 130, 246, 130),
                    None,
                    &rr,
                );
            }
        }

        let icon_color = if is_active {
            Color::from_rgba8(96, 165, 250, 255)
        } else {
            Color::from_rgba8(161, 161, 170, 255)
        };
        draw_icon(
            scene,
            icon,
            PointF::new(rect.x + 16.0, rect.y + item_h * 0.5),
            15.5,
            icon_color,
            ui_to_phys,
        );

        let text_color = if is_active {
            ColorRgba::WHITE
        } else {
            ColorRgba::new(212, 212, 216, 255)
        };
        text_engine.draw_text(
            scene,
            label,
            PointF::new(rect.x + 32.0, rect.y + 9.0),
            12.5,
            text_color,
            None,
            ui_to_phys,
        );

        if cat == SettingsCategory::General && view.restart_needed {
            let dot = Circle::new(
                (
                    f64::from(rect.right() - 12.0),
                    f64::from(rect.y + item_h * 0.5),
                ),
                3.5,
            );
            scene.fill(
                Fill::NonZero,
                ui_to_phys,
                Color::from_rgba8(245, 158, 11, 255),
                None,
                &dot,
            );
        }

        layout.buttons.push((kind, rect));
        y += item_h + 4.0;
    }

    // Config quick path hint at bottom of sidebar
    let cfg_label = "config.toml";
    let cfg_rect = RectF::new(12.0, vh - 36.0, item_w, 24.0);
    let kind = SettingsButtonKind::OpenConfigFile;
    let hovered = view.hovered_button == Some(kind);
    let rr = RoundedRect::from_rect(to_kurbo_rect(cfg_rect), 6.0);
    scene.fill(
        Fill::NonZero,
        ui_to_phys,
        if hovered {
            Color::from_rgba8(46, 46, 52, 255)
        } else {
            Color::from_rgba8(30, 30, 35, 255)
        },
        None,
        &rr,
    );
    draw_icon(
        scene,
        Icon::Folder,
        PointF::new(cfg_rect.x + 14.0, cfg_rect.y + 12.0),
        13.0,
        Color::from_rgba8(161, 161, 170, 255),
        ui_to_phys,
    );
    text_engine.draw_text(
        scene,
        cfg_label,
        PointF::new(cfg_rect.x + 26.0, cfg_rect.y + 5.5),
        11.0,
        ColorRgba::new(161, 161, 170, 255),
        None,
        ui_to_phys,
    );
    layout.buttons.push((kind, cfg_rect));
}

fn draw_content_header(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    ui_to_phys: Affine,
    main_x: f32,
    main_w: f32,
) {
    let t = i18n::t();
    let (title, subtitle) = match view.active_category {
        SettingsCategory::General => (t.cat_general, t.cat_general_sub),
        SettingsCategory::Capture => (t.cat_capture, t.cat_capture_sub),
        SettingsCategory::Recording => (t.cat_recording, t.cat_recording_sub),
        SettingsCategory::Shortcuts => (t.cat_shortcuts, t.cat_shortcuts_sub),
        SettingsCategory::Logs => (t.cat_logs, t.cat_logs_sub),
    };

    text_engine.draw_text(
        scene,
        title,
        PointF::new(main_x + 20.0, 12.0),
        16.0,
        ColorRgba::WHITE,
        None,
        ui_to_phys,
    );
    text_engine.draw_text(
        scene,
        subtitle,
        PointF::new(main_x + 20.0, 34.5),
        11.0,
        ColorRgba::new(161, 161, 170, 255),
        Some((main_w - 40.0).max(160.0)),
        ui_to_phys,
    );

    let sep = Rect::new(
        f64::from(main_x),
        f64::from(HEADER_H - 1.0),
        f64::from(main_x + main_w),
        f64::from(HEADER_H),
    );
    scene.fill(
        Fill::NonZero,
        ui_to_phys,
        Color::from_rgba8(46, 46, 52, 255),
        None,
        &sep,
    );
}

fn draw_restart_banner(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    layout: &mut SettingsLayout,
    ui_to_phys: Affine,
    rect: RectF,
) {
    let t = i18n::t();
    let rr = RoundedRect::from_rect(to_kurbo_rect(rect), 8.0);
    scene.fill(
        Fill::NonZero,
        ui_to_phys,
        Color::from_rgba8(120, 53, 15, 170),
        None,
        &rr,
    );
    scene.stroke(
        &Stroke::new(1.0),
        ui_to_phys,
        Color::from_rgba8(245, 158, 11, 220),
        None,
        &rr,
    );

    let btn_label = t.btn_restart_now;
    let (tw, _) = text_engine.measure_text(btn_label, 11.5, None);
    let btn_w = (tw + 20.0).max(74.0);
    let btn_rect = RectF::new(
        rect.right() - btn_w - 8.0,
        rect.y + 6.0,
        btn_w,
        rect.height - 12.0,
    );

    text_engine.draw_text(
        scene,
        t.banner_restart_prompt,
        PointF::new(rect.x + 12.0, rect.y + 11.5),
        11.5,
        ColorRgba::new(254, 243, 199, 255),
        Some((btn_rect.x - rect.x - 18.0).max(80.0)),
        ui_to_phys,
    );

    draw_compact_button(
        scene,
        text_engine,
        layout,
        ui_to_phys,
        btn_rect,
        SettingsButtonKind::RestartApp,
        btn_label,
        true,
        view.hovered_button,
        None,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_general_tab(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    layout: &mut SettingsLayout,
    triggers: &mut Vec<(DropdownId, RectF)>,
    ui_to_phys: Affine,
    x: f32,
    mut y: f32,
    width: f32,
) -> f32 {
    let t = i18n::t();
    let card_end = draw_card_frame(
        scene,
        text_engine,
        ui_to_phys,
        x,
        y,
        width,
        t.sec_appearance_system,
        3,
        ROW_H,
    );
    let card_y = y + 20.0;

    draw_dropdown_row(
        scene,
        text_engine,
        view,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, card_y, width, ROW_H),
        RowText {
            title: t.pref_language,
            desc: t.pref_language_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::Language,
        &language_label(view.values.language),
        None,
    );
    draw_row_sep(scene, ui_to_phys, x, card_y + ROW_H, width);

    draw_dropdown_row(
        scene,
        text_engine,
        view,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, card_y + ROW_H, width, ROW_H),
        RowText {
            title: t.pref_dock,
            desc: t.pref_dock_desc,
            restart_badge: true,
            restart_pending: view.dock_restart_pending,
        },
        DropdownId::DockVisibility,
        if view.values.show_in_dock {
            t.opt_dock_show
        } else {
            t.opt_dock_menubar_only
        },
        None,
    );
    draw_row_sep(scene, ui_to_phys, x, card_y + ROW_H * 2.0, width);

    draw_dropdown_row(
        scene,
        text_engine,
        view,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, card_y + ROW_H * 2.0, width, ROW_H),
        RowText {
            title: t.pref_gpu,
            desc: t.pref_gpu_desc,
            restart_badge: true,
            restart_pending: view.gpu_restart_pending,
        },
        DropdownId::GpuPower,
        gpu_power_label(view.values.gpu_power_preference),
        None,
    );

    y = card_end + 16.0;
    let card2_end = draw_card_frame(
        scene,
        text_engine,
        ui_to_phys,
        x,
        y,
        width,
        t.sec_config_file,
        1,
        ROW_H,
    );
    let row_rect = RectF::new(x, y + 20.0, width, ROW_H);

    text_engine.draw_text(
        scene,
        t.pref_config_actions,
        PointF::new(row_rect.x + 14.0, row_rect.y + 8.0),
        12.5,
        ColorRgba::new(244, 244, 245, 255),
        None,
        ui_to_phys,
    );
    text_engine.draw_text(
        scene,
        t.pref_config_actions_desc,
        PointF::new(row_rect.x + 14.0, row_rect.y + 25.0),
        10.5,
        ColorRgba::new(161, 161, 170, 255),
        None,
        ui_to_phys,
    );

    let specs = [
        (
            SettingsButtonKind::OpenConfigFile,
            t.settings_btn_open_config,
        ),
        (SettingsButtonKind::ReloadFromDisk, t.settings_btn_reload),
        (
            SettingsButtonKind::ResetAllDefaults,
            t.settings_btn_reset_all,
        ),
    ];
    let mut bx = row_rect.right() - 10.0;
    for (kind, label) in specs.into_iter().rev() {
        let (tw, _) = text_engine.measure_text(label, 11.5, None);
        let bw = (tw + 18.0).max(66.0);
        bx -= bw;
        let brect = RectF::new(bx, row_rect.y + 9.0, bw, 26.0);
        draw_compact_button(
            scene,
            text_engine,
            layout,
            ui_to_phys,
            brect,
            kind,
            label,
            false,
            view.hovered_button,
            Some(layout.body_rect),
        );
        bx -= 6.0;
    }

    card2_end
}

#[allow(clippy::too_many_arguments)]
fn draw_capture_tab(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    layout: &mut SettingsLayout,
    triggers: &mut Vec<(DropdownId, RectF)>,
    ui_to_phys: Affine,
    x: f32,
    mut y: f32,
    width: f32,
) -> f32 {
    let t = i18n::t();
    let card1_end = draw_card_frame(
        scene,
        text_engine,
        ui_to_phys,
        x,
        y,
        width,
        t.sec_annotation_defaults,
        2,
        ROW_H,
    );
    let card1_y = y + 20.0;

    draw_dropdown_row(
        scene,
        text_engine,
        view,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, card1_y, width, ROW_H),
        RowText {
            title: t.pref_default_color,
            desc: t.pref_default_color_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::DefaultColor,
        &color_name(view.values.default_color),
        Some(view.values.default_color),
    );
    draw_row_sep(scene, ui_to_phys, x, card1_y + ROW_H, width);

    draw_dropdown_row(
        scene,
        text_engine,
        view,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, card1_y + ROW_H, width, ROW_H),
        RowText {
            title: t.pref_stroke_width,
            desc: t.pref_stroke_width_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::StrokeWidth,
        &stroke_width_label(view.values.stroke_width),
        None,
    );

    y = card1_end + 16.0;
    let card2_end = draw_card_frame(
        scene,
        text_engine,
        ui_to_phys,
        x,
        y,
        width,
        t.sec_picker_ocr,
        2,
        ROW_H,
    );
    let card2_y = y + 20.0;

    draw_dropdown_row(
        scene,
        text_engine,
        view,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, card2_y, width, ROW_H),
        RowText {
            title: t.pref_color_format,
            desc: t.pref_color_format_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::ColorFormat,
        view.values.color_format.label(),
        None,
    );
    draw_row_sep(scene, ui_to_phys, x, card2_y + ROW_H, width);

    draw_dropdown_row(
        scene,
        text_engine,
        view,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, card2_y + ROW_H, width, ROW_H),
        RowText {
            title: t.pref_ocr_accuracy,
            desc: t.pref_ocr_accuracy_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::OcrAccuracy,
        ocr_accuracy_label(view.values.ocr_accuracy),
        None,
    );

    card2_end
}

#[allow(clippy::too_many_arguments)]
fn draw_recording_tab(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    layout: &mut SettingsLayout,
    triggers: &mut Vec<(DropdownId, RectF)>,
    ui_to_phys: Affine,
    x: f32,
    mut y: f32,
    width: f32,
) -> f32 {
    let t = i18n::t();
    let card1_end = draw_card_frame(
        scene,
        text_engine,
        ui_to_phys,
        x,
        y,
        width,
        t.sec_output_dirs,
        2,
        ROW_H,
    );
    let card1_y = y + 20.0;

    draw_directory_row(
        scene,
        text_engine,
        view,
        layout,
        ui_to_phys,
        RectF::new(x, card1_y, width, ROW_H),
        t.pref_save_dir,
        view.values.save_dir_display,
        DirectoryTarget::SaveScreenshot,
        t.btn_open,
    );
    draw_row_sep(scene, ui_to_phys, x, card1_y + ROW_H, width);

    draw_directory_row(
        scene,
        text_engine,
        view,
        layout,
        ui_to_phys,
        RectF::new(x, card1_y + ROW_H, width, ROW_H),
        t.pref_recording_dir,
        view.values.recording_dir_display,
        DirectoryTarget::SaveRecording,
        t.btn_open,
    );

    y = card1_end + 16.0;
    let card2_end = draw_card_frame(
        scene,
        text_engine,
        ui_to_phys,
        x,
        y,
        width,
        t.sec_recording_params,
        5,
        ROW_H,
    );
    let card2_y = y + 20.0;

    draw_dropdown_row(
        scene,
        text_engine,
        view,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, card2_y, width, ROW_H),
        RowText {
            title: t.pref_rec_format,
            desc: t.pref_rec_format_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::DefaultRecordingFormat,
        recording_format_label(view.values.default_recording_format),
        None,
    );
    draw_row_sep(scene, ui_to_phys, x, card2_y + ROW_H, width);

    draw_dropdown_row(
        scene,
        text_engine,
        view,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, card2_y + ROW_H, width, ROW_H),
        RowText {
            title: t.pref_mp4_fps,
            desc: t.pref_mp4_fps_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::Mp4Fps,
        &format!("{} FPS", view.values.mp4_fps),
        None,
    );
    draw_row_sep(scene, ui_to_phys, x, card2_y + ROW_H * 2.0, width);

    draw_dropdown_row(
        scene,
        text_engine,
        view,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, card2_y + ROW_H * 2.0, width, ROW_H),
        RowText {
            title: t.pref_gif_fps,
            desc: t.pref_gif_fps_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::GifFps,
        &format!("{} FPS", view.values.gif_fps),
        None,
    );
    draw_row_sep(scene, ui_to_phys, x, card2_y + ROW_H * 3.0, width);

    draw_dropdown_row(
        scene,
        text_engine,
        view,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, card2_y + ROW_H * 3.0, width, ROW_H),
        RowText {
            title: t.pref_sys_audio,
            desc: t.pref_sys_audio_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::SystemAudio,
        bool_enabled_label(view.values.capture_system_audio),
        None,
    );
    draw_row_sep(scene, ui_to_phys, x, card2_y + ROW_H * 4.0, width);

    draw_dropdown_row(
        scene,
        text_engine,
        view,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, card2_y + ROW_H * 4.0, width, ROW_H),
        RowText {
            title: t.pref_mic_audio,
            desc: t.pref_mic_audio_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::Microphone,
        bool_enabled_label(view.values.capture_microphone),
        None,
    );

    card2_end
}

#[allow(clippy::too_many_arguments)]
fn draw_shortcuts_tab(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    layout: &mut SettingsLayout,
    ui_to_phys: Affine,
    x: f32,
    mut y: f32,
    width: f32,
) -> f32 {
    let t = i18n::t();
    y = draw_slot_section(
        scene,
        text_engine,
        view,
        layout,
        ui_to_phys,
        x,
        y,
        width,
        t.settings_global_section,
        &ShortcutSlot::GLOBAL_SLOTS,
    );

    y += 14.0;
    y = draw_slot_section(
        scene,
        text_engine,
        view,
        layout,
        ui_to_phys,
        x,
        y,
        width,
        t.settings_capture_section,
        &ShortcutSlot::CAPTURE_ACTION_SLOTS,
    );

    y += 14.0;
    y = draw_slot_section(
        scene,
        text_engine,
        view,
        layout,
        ui_to_phys,
        x,
        y,
        width,
        t.settings_local_section,
        &ShortcutSlot::PIN_AND_PICKER_SLOTS,
    );

    y += 12.0;
    let label = t.settings_btn_reset_shortcuts;
    let (tw, _) = text_engine.measure_text(label, 12.0, None);
    let bw = (tw + 24.0).max(120.0);
    let btn_rect = RectF::new(x + width - bw, y, bw, 28.0);
    draw_compact_button(
        scene,
        text_engine,
        layout,
        ui_to_phys,
        btn_rect,
        SettingsButtonKind::ResetShortcuts,
        label,
        false,
        view.hovered_button,
        Some(layout.body_rect),
    );
    y + 28.0
}

#[allow(clippy::too_many_arguments)]
fn draw_logs_tab(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    layout: &mut SettingsLayout,
    triggers: &mut Vec<(DropdownId, RectF)>,
    ui_to_phys: Affine,
    x: f32,
    mut y: f32,
    width: f32,
    body_bottom: f32,
) -> f32 {
    let t = i18n::t();
    let card1_end = draw_card_frame(
        scene,
        text_engine,
        ui_to_phys,
        x,
        y,
        width,
        t.sec_log_config,
        4,
        ROW_H,
    );
    let card1_y = y + 20.0;

    draw_dropdown_row(
        scene,
        text_engine,
        view,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, card1_y, width, ROW_H),
        RowText {
            title: t.pref_log_level,
            desc: t.pref_log_level_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::LogLevel,
        log_level_label(view.values.log_level),
        None,
    );
    draw_row_sep(scene, ui_to_phys, x, card1_y + ROW_H, width);

    draw_dropdown_row(
        scene,
        text_engine,
        view,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, card1_y + ROW_H, width, ROW_H),
        RowText {
            title: t.pref_log_file,
            desc: t.pref_log_file_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::LogToFile,
        if view.values.log_file_enabled {
            t.opt_log_file_on
        } else {
            t.opt_log_file_off
        },
        None,
    );
    draw_row_sep(scene, ui_to_phys, x, card1_y + ROW_H * 2.0, width);

    draw_dropdown_row(
        scene,
        text_engine,
        view,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, card1_y + ROW_H * 2.0, width, ROW_H),
        RowText {
            title: t.pref_log_max_kb,
            desc: t.pref_log_max_kb_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::LogMaxFileSize,
        &log_size_label(view.values.log_max_file_size_kb),
        None,
    );
    draw_row_sep(scene, ui_to_phys, x, card1_y + ROW_H * 3.0, width);

    draw_directory_row(
        scene,
        text_engine,
        view,
        layout,
        ui_to_phys,
        RectF::new(x, card1_y + ROW_H * 3.0, width, ROW_H),
        t.pref_log_dir,
        view.values.log_dir_display,
        DirectoryTarget::LogDir,
        t.btn_open_log,
    );

    y = card1_end + 14.0;

    // Header row for log viewer
    let header_title = i18n::fill(t.sec_log_viewer, &[&view.logs.len()]);
    text_engine.draw_text(
        scene,
        &header_title,
        PointF::new(x, y + 4.0),
        11.5,
        ColorRgba::new(161, 161, 170, 255),
        None,
        ui_to_phys,
    );

    let mut bx = x + width;
    for (kind, label) in [
        (SettingsButtonKind::ClearLogs, t.btn_clear_logs),
        (SettingsButtonKind::CopyLogs, t.btn_copy_logs),
    ] {
        let (tw, _) = text_engine.measure_text(label, 11.0, None);
        let bw = (tw + 16.0).max(52.0);
        bx -= bw;
        let brect = RectF::new(bx, y - 1.0, bw, 22.0);
        draw_compact_button(
            scene,
            text_engine,
            layout,
            ui_to_phys,
            brect,
            kind,
            label,
            false,
            view.hovered_button,
            Some(layout.body_rect),
        );
        bx -= 6.0;
    }

    let box_y = y + 24.0;
    let avail_h = (body_bottom - box_y - 12.0).max(168.0);
    let box_rect = RectF::new(x, box_y, width, avail_h);
    layout.log_box_rect = Some(box_rect);

    let box_rr = RoundedRect::from_rect(to_kurbo_rect(box_rect), 8.0);
    scene.fill(
        Fill::NonZero,
        ui_to_phys,
        Color::from_rgba8(15, 15, 18, 255),
        None,
        &box_rr,
    );
    scene.stroke(
        &Stroke::new(1.0),
        ui_to_phys,
        Color::from_rgba8(55, 55, 62, 230),
        None,
        &box_rr,
    );

    let row_h = 20.0f32;
    let inner_pad = 8.0f32;
    let total_log_h = if view.logs.is_empty() {
        0.0
    } else {
        view.logs.len() as f32 * row_h + inner_pad * 2.0
    };
    let max_log_scroll = (total_log_h - box_rect.height).max(0.0);
    layout.log_max_scroll = max_log_scroll;
    let log_scroll = view.log_scroll_y.clamp(0.0, max_log_scroll);

    scene.push_clip_layer(Fill::NonZero, ui_to_phys, &to_kurbo_rect(box_rect));
    if view.logs.is_empty() {
        text_engine.draw_text(
            scene,
            t.logs_empty,
            PointF::new(box_rect.x + 14.0, box_rect.y + 16.0),
            11.5,
            ColorRgba::new(113, 113, 122, 255),
            None,
            ui_to_phys,
        );
    } else {
        // Show newest entries first so opening Logs immediately displays recent activity.
        for (idx, entry) in view.logs.iter().rev().enumerate() {
            let ry = box_rect.y + inner_pad + idx as f32 * row_h - log_scroll;
            if ry + row_h < box_rect.y || ry > box_rect.bottom() {
                continue;
            }
            if idx % 2 == 1 {
                let zebra = Rect::new(
                    f64::from(box_rect.x + 2.0),
                    f64::from(ry),
                    f64::from(box_rect.right() - 2.0),
                    f64::from(ry + row_h),
                );
                scene.fill(
                    Fill::NonZero,
                    ui_to_phys,
                    Color::from_rgba8(24, 24, 29, 140),
                    None,
                    &zebra,
                );
            }

            let short_ts = entry
                .timestamp
                .split_whitespace()
                .nth(1)
                .unwrap_or(&entry.timestamp);
            text_engine.draw_text(
                scene,
                short_ts,
                PointF::new(box_rect.x + 10.0, ry + 3.5),
                10.5,
                ColorRgba::new(113, 113, 122, 255),
                None,
                ui_to_phys,
            );

            let lvl_color = match entry.level {
                LogLevel::Error => ColorRgba::new(248, 113, 113, 255),
                LogLevel::Warn => ColorRgba::new(251, 191, 36, 255),
                LogLevel::Info => ColorRgba::new(52, 211, 153, 255),
                LogLevel::Debug => ColorRgba::new(96, 165, 250, 255),
                LogLevel::Off => ColorRgba::new(161, 161, 170, 255),
            };
            text_engine.draw_text(
                scene,
                entry.level.short_badge(),
                PointF::new(box_rect.x + 68.0, ry + 3.5),
                10.5,
                lvl_color,
                None,
                ui_to_phys,
            );

            let msg_x = box_rect.x + 108.0;
            let msg_w = (box_rect.right() - msg_x - 14.0).max(80.0);
            text_engine.draw_text(
                scene,
                &entry.message,
                PointF::new(msg_x, ry + 3.5),
                10.5,
                ColorRgba::new(228, 228, 231, 255),
                Some(msg_w),
                ui_to_phys,
            );
        }
    }
    scene.pop_layer();

    if max_log_scroll > 0.5 {
        draw_scrollbar_thumb(
            scene,
            ui_to_phys,
            RectF::new(
                box_rect.right() - 6.0,
                box_rect.y + 4.0,
                3.5,
                box_rect.height - 8.0,
            ),
            log_scroll,
            max_log_scroll,
            box_rect.height / total_log_h.max(1.0),
        );
    }

    box_rect.bottom()
}

fn draw_card_frame(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    ui_to_phys: Affine,
    x: f32,
    y: f32,
    width: f32,
    title: &str,
    row_count: usize,
    row_h: f32,
) -> f32 {
    text_engine.draw_text(
        scene,
        title,
        PointF::new(x, y),
        11.5,
        ColorRgba::new(161, 161, 170, 255),
        None,
        ui_to_phys,
    );

    let card_y = y + 20.0;
    let card_h = row_count as f32 * row_h;
    let card_rect = RoundedRect::new(
        f64::from(x),
        f64::from(card_y),
        f64::from(x + width),
        f64::from(card_y + card_h),
        8.0,
    );
    scene.fill(
        Fill::NonZero,
        ui_to_phys,
        Color::from_rgba8(39, 39, 42, 235),
        None,
        &card_rect,
    );
    scene.stroke(
        &Stroke::new(1.0),
        ui_to_phys,
        Color::from_rgba8(63, 63, 70, 220),
        None,
        &card_rect,
    );
    card_y + card_h
}

fn draw_row_sep(scene: &mut Scene, ui_to_phys: Affine, x: f32, y: f32, width: f32) {
    let sep = Rect::new(
        f64::from(x + 12.0),
        f64::from(y),
        f64::from(x + width - 12.0),
        f64::from(y + 1.0),
    );
    scene.fill(
        Fill::NonZero,
        ui_to_phys,
        Color::from_rgba8(63, 63, 70, 140),
        None,
        &sep,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_dropdown_row(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    layout: &mut SettingsLayout,
    triggers: &mut Vec<(DropdownId, RectF)>,
    ui_to_phys: Affine,
    row_rect: RectF,
    row_text: RowText<'_>,
    dd_id: DropdownId,
    selected_label: &str,
    swatch: Option<ColorRgba>,
) {
    let title_x = row_rect.x + 14.0;
    let title_y = row_rect.y + 7.5;
    text_engine.draw_text(
        scene,
        row_text.title,
        PointF::new(title_x, title_y),
        12.5,
        ColorRgba::new(244, 244, 245, 255),
        None,
        ui_to_phys,
    );

    if row_text.restart_badge {
        let (tw, _) = text_engine.measure_text(row_text.title, 12.5, None);
        let badge_text = i18n::t().badge_restart_needed;
        let (bw, _) = text_engine.measure_text(badge_text, 9.5, None);
        let badge_rect = RectF::new(title_x + tw + 8.0, title_y + 0.5, bw + 10.0, 16.0);
        let brr = RoundedRect::from_rect(to_kurbo_rect(badge_rect), 4.0);
        let (bg, border, fg) = if row_text.restart_pending {
            (
                Color::from_rgba8(217, 119, 6, 230),
                Color::from_rgba8(251, 191, 36, 255),
                ColorRgba::WHITE,
            )
        } else {
            (
                Color::from_rgba8(120, 53, 15, 130),
                Color::from_rgba8(217, 119, 6, 170),
                ColorRgba::new(253, 230, 138, 255),
            )
        };
        scene.fill(Fill::NonZero, ui_to_phys, bg, None, &brr);
        scene.stroke(&Stroke::new(1.0), ui_to_phys, border, None, &brr);
        text_engine.draw_text(
            scene,
            badge_text,
            PointF::new(badge_rect.x + 5.0, badge_rect.y + 2.0),
            9.5,
            fg,
            None,
            ui_to_phys,
        );
    }

    text_engine.draw_text(
        scene,
        row_text.desc,
        PointF::new(title_x, row_rect.y + 25.0),
        10.5,
        ColorRgba::new(161, 161, 170, 255),
        Some((row_rect.width - 210.0).max(120.0)),
        ui_to_phys,
    );

    let trig_w = 172.0f32;
    let trig_h = 26.0f32;
    let trig_rect = RectF::new(
        row_rect.right() - trig_w - 10.0,
        row_rect.y + (row_rect.height - trig_h) * 0.5,
        trig_w,
        trig_h,
    );
    let kind = SettingsButtonKind::DropdownTrigger(dd_id);
    let is_open = view.open_dropdown == Some(dd_id);
    let is_hovered = view.hovered_button == Some(kind);

    let fill = if is_open || is_hovered {
        Color::from_rgba8(55, 55, 62, 255)
    } else {
        Color::from_rgba8(24, 24, 27, 255)
    };
    let border = if is_open {
        Color::from_rgba8(96, 165, 250, 255)
    } else {
        Color::from_rgba8(82, 82, 91, 230)
    };
    let rr = RoundedRect::from_rect(to_kurbo_rect(trig_rect), 6.0);
    scene.fill(Fill::NonZero, ui_to_phys, fill, None, &rr);
    scene.stroke(&Stroke::new(1.0), ui_to_phys, border, None, &rr);

    let mut label_x = trig_rect.x + 10.0;
    if let Some(c) = swatch {
        let dot = Circle::new(
            (
                f64::from(label_x + 5.0),
                f64::from(trig_rect.y + trig_h * 0.5),
            ),
            5.0,
        );
        scene.fill(Fill::NonZero, ui_to_phys, to_peniko(c), None, &dot);
        scene.stroke(
            &Stroke::new(1.0),
            ui_to_phys,
            Color::from_rgba8(255, 255, 255, 110),
            None,
            &dot,
        );
        label_x += 16.0;
    }

    text_engine.draw_text(
        scene,
        selected_label,
        PointF::new(label_x, trig_rect.y + 6.0),
        11.5,
        ColorRgba::WHITE,
        Some((trig_rect.right() - label_x - 22.0).max(40.0)),
        ui_to_phys,
    );

    draw_icon(
        scene,
        Icon::ChevronDown,
        PointF::new(trig_rect.right() - 12.0, trig_rect.y + trig_h * 0.5),
        12.0,
        Color::from_rgba8(161, 161, 170, 255),
        ui_to_phys,
    );

    triggers.push((dd_id, trig_rect));
    if let Some(clipped) = clip_rect_to_bounds(trig_rect, layout.body_rect) {
        layout.buttons.push((kind, clipped));
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_directory_row(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    layout: &mut SettingsLayout,
    ui_to_phys: Affine,
    row_rect: RectF,
    title: &str,
    path_display: &str,
    target: DirectoryTarget,
    open_label: &str,
) {
    let t = i18n::t();
    text_engine.draw_text(
        scene,
        title,
        PointF::new(row_rect.x + 14.0, row_rect.y + 7.5),
        12.5,
        ColorRgba::new(244, 244, 245, 255),
        None,
        ui_to_phys,
    );

    let choose_label = t.btn_choose;
    let (cw, _) = text_engine.measure_text(choose_label, 11.5, None);
    let (ow, _) = text_engine.measure_text(open_label, 11.5, None);
    let choose_w = (cw + 16.0).max(58.0);
    let open_w = (ow + 16.0).max(54.0);

    let open_rect = RectF::new(
        row_rect.right() - open_w - 10.0,
        row_rect.y + 9.0,
        open_w,
        26.0,
    );
    let choose_rect = RectF::new(
        open_rect.x - choose_w - 6.0,
        row_rect.y + 9.0,
        choose_w,
        26.0,
    );

    let path_max_w = (choose_rect.x - row_rect.x - 24.0).max(90.0);
    text_engine.draw_text(
        scene,
        path_display,
        PointF::new(row_rect.x + 14.0, row_rect.y + 25.0),
        10.5,
        ColorRgba::new(161, 161, 170, 255),
        Some(path_max_w),
        ui_to_phys,
    );

    draw_compact_button(
        scene,
        text_engine,
        layout,
        ui_to_phys,
        choose_rect,
        SettingsButtonKind::ChooseDirectory(target),
        choose_label,
        false,
        view.hovered_button,
        Some(layout.body_rect),
    );
    let open_kind = match target {
        DirectoryTarget::LogDir => SettingsButtonKind::OpenLogFile,
        _ => SettingsButtonKind::OpenDirectory(target),
    };
    draw_compact_button(
        scene,
        text_engine,
        layout,
        ui_to_phys,
        open_rect,
        open_kind,
        open_label,
        false,
        view.hovered_button,
        Some(layout.body_rect),
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_slot_section(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    layout: &mut SettingsLayout,
    ui_to_phys: Affine,
    x: f32,
    y: f32,
    width: f32,
    title: &str,
    slots: &[ShortcutSlot],
) -> f32 {
    let row_h = 36.0f32;
    let card_end = draw_card_frame(
        scene,
        text_engine,
        ui_to_phys,
        x,
        y,
        width,
        title,
        slots.len(),
        row_h,
    );
    let card_y = y + 20.0;
    let pill_w = 152.0f32;
    let pill_h = 26.0f32;

    for (i, &slot) in slots.iter().enumerate() {
        let row_y = card_y + i as f32 * row_h;
        if i > 0 {
            draw_row_sep(scene, ui_to_phys, x, row_y, width);
        }

        text_engine.draw_text(
            scene,
            slot.label(),
            PointF::new(x + 14.0, row_y + 10.0),
            12.5,
            ColorRgba::new(244, 244, 245, 255),
            None,
            ui_to_phys,
        );

        let kind = SettingsButtonKind::SlotPill(slot);
        let is_recording = view.recording_slot == Some(slot);
        let is_hovered = view.hovered_button == Some(kind);
        let has_os_conflict = view.os_conflict_slots.contains(&slot);

        let (fill, border, label) = if is_recording {
            (
                Color::from_rgba8(37, 99, 235, 245),
                Color::from_rgba8(96, 165, 250, 255),
                i18n::t().settings_pill_recording.to_string(),
            )
        } else if has_os_conflict {
            (
                Color::from_rgba8(120, 53, 15, 220),
                Color::from_rgba8(245, 158, 11, 255),
                format!("! {}", view.values.shortcuts.get(slot).display_macos()),
            )
        } else {
            let f = if is_hovered {
                Color::from_rgba8(63, 63, 70, 255)
            } else {
                Color::from_rgba8(24, 24, 27, 255)
            };
            (
                f,
                Color::from_rgba8(82, 82, 91, 230),
                view.values.shortcuts.get(slot).display_macos(),
            )
        };

        // Mouse-gesture labels ("⌘ Double Right Click") run longer than key combos.
        let (label_w, _) = text_engine.measure_text(&label, 12.0, None);
        let pill_w = (label_w + 24.0).clamp(pill_w, (width * 0.5).max(pill_w));
        let pill_rect = RectF::new(
            x + width - pill_w - 10.0,
            row_y + (row_h - pill_h) * 0.5,
            pill_w,
            pill_h,
        );

        let rr = RoundedRect::from_rect(to_kurbo_rect(pill_rect), 6.0);
        scene.fill(Fill::NonZero, ui_to_phys, fill, None, &rr);
        scene.stroke(&Stroke::new(1.0), ui_to_phys, border, None, &rr);

        text_engine.draw_text(
            scene,
            &label,
            PointF::new(
                pill_rect.x + (pill_rect.width - label_w) * 0.5,
                pill_rect.y + 5.5,
            ),
            12.0,
            ColorRgba::WHITE,
            None,
            ui_to_phys,
        );

        if let Some(clipped) = clip_rect_to_bounds(pill_rect, layout.body_rect) {
            layout.buttons.push((kind, clipped));
        }
    }

    card_end
}

#[allow(clippy::too_many_arguments)]
fn draw_footer(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    layout: &mut SettingsLayout,
    ui_to_phys: Affine,
    main_x: f32,
    main_w: f32,
    footer_y: f32,
) {
    let sep = Rect::new(
        f64::from(main_x),
        f64::from(footer_y),
        f64::from(main_x + main_w),
        f64::from(footer_y + 1.0),
    );
    scene.fill(
        Fill::NonZero,
        ui_to_phys,
        Color::from_rgba8(46, 46, 52, 255),
        None,
        &sep,
    );

    let done_label = i18n::t().settings_btn_done;
    let (tw, _) = text_engine.measure_text(done_label, 12.0, None);
    let done_w = (tw + 26.0).max(68.0);
    let done_rect = RectF::new(
        main_x + main_w - 20.0 - done_w,
        footer_y + 8.0,
        done_w,
        28.0,
    );

    if !view.status_message.is_empty() {
        let color = if view.status_is_error {
            ColorRgba::new(248, 113, 113, 255)
        } else {
            ColorRgba::new(52, 211, 153, 255)
        };
        let status_max_w = (done_rect.x - main_x - 32.0).max(120.0);
        text_engine.draw_text(
            scene,
            view.status_message,
            PointF::new(main_x + 20.0, footer_y + 14.0),
            11.5,
            color,
            Some(status_max_w),
            ui_to_phys,
        );
    }

    draw_compact_button(
        scene,
        text_engine,
        layout,
        ui_to_phys,
        done_rect,
        SettingsButtonKind::Close,
        done_label,
        true,
        view.hovered_button,
        None,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_open_dropdown_menu(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    layout: &mut SettingsLayout,
    ui_to_phys: Affine,
    dd_id: DropdownId,
    trigger_rect: RectF,
    vw: f32,
    vh: f32,
) {
    let options = build_dropdown_options(dd_id, &view.values);
    if options.is_empty() {
        return;
    }

    let menu_w = trigger_rect.width.max(182.0);
    let menu_h = options.len() as f32 * DROPDOWN_ITEM_H + 8.0;
    let menu_x = trigger_rect
        .x
        .clamp(SIDEBAR_W + 8.0, (vw - menu_w - 10.0).max(SIDEBAR_W + 8.0));
    let below_y = trigger_rect.bottom() + 4.0;
    let menu_y = if below_y + menu_h <= vh - 8.0 {
        below_y
    } else {
        (trigger_rect.y - 4.0 - menu_h).max(8.0)
    };
    let menu_rect = RectF::new(menu_x, menu_y, menu_w, menu_h);
    layout.dropdown_menu_rect = Some(menu_rect);

    // Subtle elevation shadow
    let shadow_rect = RoundedRect::new(
        f64::from(menu_rect.x - 1.0),
        f64::from(menu_rect.y + 3.0),
        f64::from(menu_rect.right() + 1.0),
        f64::from(menu_rect.bottom() + 5.0),
        9.0,
    );
    scene.fill(
        Fill::NonZero,
        ui_to_phys,
        Color::from_rgba8(0, 0, 0, 125),
        None,
        &shadow_rect,
    );

    let menu_rr = RoundedRect::from_rect(to_kurbo_rect(menu_rect), 8.0);
    scene.fill(
        Fill::NonZero,
        ui_to_phys,
        Color::from_rgba8(39, 39, 44, 252),
        None,
        &menu_rr,
    );
    scene.stroke(
        &Stroke::new(1.0),
        ui_to_phys,
        Color::from_rgba8(82, 82, 91, 240),
        None,
        &menu_rr,
    );

    for (idx, opt) in options.iter().enumerate() {
        let item_rect = RectF::new(
            menu_rect.x + 4.0,
            menu_rect.y + 4.0 + idx as f32 * DROPDOWN_ITEM_H,
            menu_rect.width - 8.0,
            DROPDOWN_ITEM_H,
        );
        let kind = SettingsButtonKind::DropdownOption(dd_id, idx);
        let hovered = view.hovered_button == Some(kind);
        if hovered {
            let irr = RoundedRect::from_rect(to_kurbo_rect(item_rect), 5.0);
            scene.fill(
                Fill::NonZero,
                ui_to_phys,
                Color::from_rgba8(37, 99, 235, 220),
                None,
                &irr,
            );
        }

        if opt.selected {
            draw_icon(
                scene,
                Icon::Check,
                PointF::new(item_rect.x + 13.0, item_rect.y + DROPDOWN_ITEM_H * 0.5),
                12.0,
                Color::WHITE,
                ui_to_phys,
            );
        }

        let mut text_x = item_rect.x + 26.0;
        if let Some(c) = opt.swatch {
            let dot = Circle::new(
                (
                    f64::from(text_x + 5.0),
                    f64::from(item_rect.y + DROPDOWN_ITEM_H * 0.5),
                ),
                5.0,
            );
            scene.fill(Fill::NonZero, ui_to_phys, to_peniko(c), None, &dot);
            scene.stroke(
                &Stroke::new(1.0),
                ui_to_phys,
                Color::from_rgba8(255, 255, 255, 110),
                None,
                &dot,
            );
            text_x += 16.0;
        }

        text_engine.draw_text(
            scene,
            &opt.label,
            PointF::new(text_x, item_rect.y + 7.0),
            11.5,
            ColorRgba::WHITE,
            Some((item_rect.right() - text_x - 8.0).max(40.0)),
            ui_to_phys,
        );
        layout.dropdown_items.push((kind, item_rect));
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_compact_button(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    layout: &mut SettingsLayout,
    ui_to_phys: Affine,
    rect: RectF,
    kind: SettingsButtonKind,
    label: &str,
    primary: bool,
    hovered_button: Option<SettingsButtonKind>,
    clip_bounds: Option<RectF>,
) {
    let hovered = hovered_button == Some(kind);
    let fill = if primary {
        if hovered {
            Color::from_rgba8(59, 130, 246, 255)
        } else {
            Color::from_rgba8(37, 99, 235, 255)
        }
    } else if hovered {
        Color::from_rgba8(63, 63, 70, 255)
    } else {
        Color::from_rgba8(32, 32, 36, 255)
    };
    let border = if primary {
        Color::from_rgba8(96, 165, 250, 220)
    } else {
        Color::from_rgba8(82, 82, 91, 220)
    };

    let rr = RoundedRect::from_rect(to_kurbo_rect(rect), 6.0);
    scene.fill(Fill::NonZero, ui_to_phys, fill, None, &rr);
    scene.stroke(&Stroke::new(1.0), ui_to_phys, border, None, &rr);

    let (tw, _) = text_engine.measure_text(label, 11.5, None);
    text_engine.draw_text(
        scene,
        label,
        PointF::new(
            rect.x + (rect.width - tw) * 0.5,
            rect.y + (rect.height - 14.0) * 0.5,
        ),
        11.5,
        ColorRgba::WHITE,
        None,
        ui_to_phys,
    );

    if let Some(bounds) = clip_bounds {
        if let Some(clipped) = clip_rect_to_bounds(rect, bounds) {
            layout.buttons.push((kind, clipped));
        }
    } else {
        layout.buttons.push((kind, rect));
    }
}

fn draw_scrollbar_thumb(
    scene: &mut Scene,
    ui_to_phys: Affine,
    track: RectF,
    scroll: f32,
    max_scroll: f32,
    visible_ratio: f32,
) {
    let thumb_h = (track.height * visible_ratio.clamp(0.15, 0.9)).max(24.0);
    let progress = if max_scroll > 0.0 {
        (scroll / max_scroll).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let thumb_y = track.y + (track.height - thumb_h) * progress;
    let thumb = RoundedRect::new(
        f64::from(track.x),
        f64::from(thumb_y),
        f64::from(track.right()),
        f64::from(thumb_y + thumb_h),
        2.0,
    );
    scene.fill(
        Fill::NonZero,
        ui_to_phys,
        Color::from_rgba8(113, 113, 122, 160),
        None,
        &thumb,
    );
}

fn clip_rect_to_bounds(rect: RectF, bounds: RectF) -> Option<RectF> {
    let x0 = rect.x.max(bounds.x);
    let y0 = rect.y.max(bounds.y);
    let x1 = rect.right().min(bounds.right());
    let y1 = rect.bottom().min(bounds.bottom());
    if x1 > x0 && y1 > y0 {
        Some(RectF::new(x0, y0, x1 - x0, y1 - y0))
    } else {
        None
    }
}

fn build_dropdown_options(
    dd_id: DropdownId,
    values: &SettingsValuesView<'_>,
) -> Vec<DropdownOption> {
    let t = i18n::t();
    match dd_id {
        DropdownId::Language => Language::ALL
            .into_iter()
            .map(|lang| DropdownOption {
                label: language_label(lang),
                swatch: None,
                selected: values.language == lang,
            })
            .collect(),
        DropdownId::DockVisibility => [false, true]
            .into_iter()
            .map(|show| DropdownOption {
                label: if show {
                    t.opt_dock_show.to_string()
                } else {
                    t.opt_dock_menubar_only.to_string()
                },
                swatch: None,
                selected: values.show_in_dock == show,
            })
            .collect(),
        DropdownId::GpuPower => GpuPowerPreference::ALL
            .into_iter()
            .map(|pref| DropdownOption {
                label: gpu_power_label(pref).to_string(),
                swatch: None,
                selected: values.gpu_power_preference == pref,
            })
            .collect(),
        DropdownId::DefaultColor => COLOR_PRESETS
            .into_iter()
            .map(|c| DropdownOption {
                label: color_name(c),
                swatch: Some(c),
                selected: values.default_color == c,
            })
            .collect(),
        DropdownId::StrokeWidth => STROKE_WIDTH_PRESETS
            .into_iter()
            .map(|w| DropdownOption {
                label: stroke_width_label(w),
                swatch: None,
                selected: (values.stroke_width - w).abs() < 0.05,
            })
            .collect(),
        DropdownId::ColorFormat => COLOR_FORMAT_PRESETS
            .into_iter()
            .map(|fmt| DropdownOption {
                label: fmt.label().to_string(),
                swatch: None,
                selected: values.color_format == fmt,
            })
            .collect(),
        DropdownId::OcrAccuracy => OcrAccuracy::ALL
            .into_iter()
            .map(|acc| DropdownOption {
                label: ocr_accuracy_label(acc).to_string(),
                swatch: None,
                selected: values.ocr_accuracy == acc,
            })
            .collect(),
        DropdownId::DefaultRecordingFormat => RecordingFormatPref::ALL
            .into_iter()
            .map(|fmt| DropdownOption {
                label: recording_format_label(fmt).to_string(),
                swatch: None,
                selected: values.default_recording_format == fmt,
            })
            .collect(),
        DropdownId::Mp4Fps => MP4_FPS_PRESETS
            .into_iter()
            .map(|fps| DropdownOption {
                label: format!("{fps} FPS"),
                swatch: None,
                selected: values.mp4_fps == fps,
            })
            .collect(),
        DropdownId::GifFps => GIF_FPS_PRESETS
            .into_iter()
            .map(|fps| DropdownOption {
                label: format!("{fps} FPS"),
                swatch: None,
                selected: values.gif_fps == fps,
            })
            .collect(),
        DropdownId::SystemAudio => [true, false]
            .into_iter()
            .map(|enabled| DropdownOption {
                label: bool_enabled_label(enabled).to_string(),
                swatch: None,
                selected: values.capture_system_audio == enabled,
            })
            .collect(),
        DropdownId::Microphone => [true, false]
            .into_iter()
            .map(|enabled| DropdownOption {
                label: bool_enabled_label(enabled).to_string(),
                swatch: None,
                selected: values.capture_microphone == enabled,
            })
            .collect(),
        DropdownId::LogLevel => LogLevel::ALL
            .into_iter()
            .map(|lvl| DropdownOption {
                label: log_level_label(lvl).to_string(),
                swatch: None,
                selected: values.log_level == lvl,
            })
            .collect(),
        DropdownId::LogToFile => [true, false]
            .into_iter()
            .map(|enabled| DropdownOption {
                label: if enabled {
                    t.opt_log_file_on.to_string()
                } else {
                    t.opt_log_file_off.to_string()
                },
                swatch: None,
                selected: values.log_file_enabled == enabled,
            })
            .collect(),
        DropdownId::LogMaxFileSize => LOG_MAX_KB_PRESETS
            .into_iter()
            .map(|kb| DropdownOption {
                label: log_size_label(kb),
                swatch: None,
                selected: values.log_max_file_size_kb == kb,
            })
            .collect(),
    }
}

fn language_label(lang: Language) -> String {
    let t = i18n::t();
    match lang {
        Language::Auto => t.opt_lang_auto.to_string(),
        Language::ZhHans => t.opt_lang_zh.to_string(),
        Language::En => t.opt_lang_en.to_string(),
    }
}

fn gpu_power_label(pref: GpuPowerPreference) -> &'static str {
    let t = i18n::t();
    match pref {
        GpuPowerPreference::HighPerformance => t.opt_gpu_high,
        GpuPowerPreference::LowPower => t.opt_gpu_low,
    }
}

fn color_name(color: ColorRgba) -> String {
    let t = i18n::t();
    if color == ColorRgba::RED {
        t.color_red.to_string()
    } else if color == ColorRgba::ORANGE {
        t.color_orange.to_string()
    } else if color == ColorRgba::YELLOW {
        t.color_yellow.to_string()
    } else if color == ColorRgba::GREEN {
        t.color_green.to_string()
    } else if color == ColorRgba::BLUE {
        t.color_blue.to_string()
    } else if color == ColorRgba::PURPLE {
        t.color_purple.to_string()
    } else if color == ColorRgba::WHITE {
        t.color_white.to_string()
    } else if color == ColorRgba::BLACK {
        t.color_black.to_string()
    } else {
        ColorFormat::Hex.format(color)
    }
}

fn stroke_width_label(w: f32) -> String {
    let t = i18n::t();
    if (w - 1.5).abs() < 0.05 {
        t.opt_stroke_1_5.to_string()
    } else if (w - 3.0).abs() < 0.05 {
        t.opt_stroke_3_0.to_string()
    } else if (w - 5.0).abs() < 0.05 {
        t.opt_stroke_5_0.to_string()
    } else if (w - 8.0).abs() < 0.05 {
        t.opt_stroke_8_0.to_string()
    } else {
        format!("{w:.1} px")
    }
}

fn ocr_accuracy_label(acc: OcrAccuracy) -> &'static str {
    let t = i18n::t();
    match acc {
        OcrAccuracy::Accurate => t.opt_ocr_accurate,
        OcrAccuracy::Fast => t.opt_ocr_fast,
    }
}

fn recording_format_label(fmt: RecordingFormatPref) -> &'static str {
    let t = i18n::t();
    match fmt {
        RecordingFormatPref::Mp4 => t.opt_rec_mp4,
        RecordingFormatPref::Gif => t.opt_rec_gif,
    }
}

fn bool_enabled_label(enabled: bool) -> &'static str {
    let t = i18n::t();
    if enabled {
        t.opt_enabled
    } else {
        t.opt_disabled
    }
}

fn log_level_label(level: LogLevel) -> &'static str {
    let t = i18n::t();
    match level {
        LogLevel::Off => t.opt_log_off,
        LogLevel::Error => t.opt_log_error,
        LogLevel::Warn => t.opt_log_warn,
        LogLevel::Info => t.opt_log_info,
        LogLevel::Debug => t.opt_log_debug,
    }
}

fn log_size_label(kb: u32) -> String {
    if kb >= 1024 && kb.is_multiple_of(1024) {
        format!("{} MB", kb / 1024)
    } else {
        format!("{kb} KB")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_values<'a>(shortcuts: &'a ShortcutConfig) -> SettingsValuesView<'a> {
        SettingsValuesView {
            language: Language::Auto,
            show_in_dock: false,
            gpu_power_preference: GpuPowerPreference::HighPerformance,
            default_color: ColorRgba::RED,
            stroke_width: 3.0,
            color_format: ColorFormat::Hex,
            ocr_accuracy: OcrAccuracy::Accurate,
            save_dir_display: "~/Pictures/Schim",
            recording_dir_display: "~/Movies/Schim",
            default_recording_format: RecordingFormatPref::Mp4,
            mp4_fps: 60,
            gif_fps: 10,
            capture_system_audio: true,
            capture_microphone: false,
            shortcuts,
            log_level: LogLevel::Info,
            log_file_enabled: true,
            log_max_file_size_kb: 512,
            log_dir_display: "~/Library/Logs/Schim",
        }
    }

    #[test]
    fn renders_all_categories_and_dropdown_hit_test_priority() {
        let mut scene = Scene::new();
        let mut text_engine = TextEngine::new();
        let shortcuts = ShortcutConfig::default();
        let logs = [LogEntry {
            timestamp: "2026-12-01 14:20:00".into(),
            level: LogLevel::Info,
            target: "schim_app".into(),
            message: "initialized".into(),
        }];

        for cat in SettingsCategory::ALL {
            let view = SettingsPanelView {
                viewport_logical: (SETTINGS_WINDOW_WIDTH, SETTINGS_WINDOW_HEIGHT),
                scale_factor: 2.0,
                active_category: cat,
                values: sample_values(&shortcuts),
                restart_needed: cat == SettingsCategory::General,
                dock_restart_pending: cat == SettingsCategory::General,
                gpu_restart_pending: false,
                open_dropdown: None,
                recording_slot: None,
                hovered_button: None,
                os_conflict_slots: &[],
                logs: &logs,
                body_scroll_y: 0.0,
                log_scroll_y: 0.0,
                status_message: "ready",
                status_is_error: false,
            };
            let layout = draw_settings_panel(&mut scene, &view, &mut text_engine);
            assert!(
                layout
                    .buttons
                    .iter()
                    .any(|(k, _)| *k == SettingsButtonKind::SidebarCategory(cat)),
                "missing sidebar button for {cat:?}"
            );
        }

        // Verify open dropdown items take hit-test precedence over underlying buttons.
        let view = SettingsPanelView {
            viewport_logical: (SETTINGS_WINDOW_WIDTH, SETTINGS_WINDOW_HEIGHT),
            scale_factor: 2.0,
            active_category: SettingsCategory::General,
            values: sample_values(&shortcuts),
            restart_needed: false,
            dock_restart_pending: false,
            gpu_restart_pending: false,
            open_dropdown: Some(DropdownId::Language),
            recording_slot: None,
            hovered_button: None,
            os_conflict_slots: &[],
            logs: &logs,
            body_scroll_y: 0.0,
            log_scroll_y: 0.0,
            status_message: "",
            status_is_error: false,
        };
        let layout = draw_settings_panel(&mut scene, &view, &mut text_engine);
        assert_eq!(layout.dropdown_items.len(), Language::ALL.len());
        let (first_kind, first_rect) = layout.dropdown_items[0];
        let center = PointF::new(
            first_rect.x + first_rect.width * 0.5,
            first_rect.y + first_rect.height * 0.5,
        );
        assert_eq!(layout.hit_test(center), Some(first_kind));
    }
}
