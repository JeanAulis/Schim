//! Pure-GPU (`vello` + `parley`) grouped Settings panel for macOS and Windows.

use schim_core::i18n;
mod feedback;
mod navigation;
mod presets;
use presets::{draw_annotation_defaults, draw_destination_link};
mod services;
pub use feedback::{DialogView, FeedbackView, draw_settings_with_feedback};
pub use navigation::{Destination, SettingsNavigation, SettingsSearch};
use schim_core::{
    AutoSaveCleanupMode, AutoSaveDirSummary, AutoSaveRetention, AvailableUpdate,
    COLOR_FORMAT_PRESETS, COLOR_PRESETS, ColorFormat, ColorRgba, ComponentStateView,
    ComponentStatus, DEFAULT_JPEG_QUALITY, GIF_FPS_PRESETS, GpuPowerPreference, HotkeyBinding,
    JPEG_QUALITY_PRESETS, LOG_MAX_KB_PRESETS, Language, LogEntry, LogLevel, MP4_FPS_PRESETS,
    ManualDownload, OcrAccuracy, PointF, RecordingFormatPref, RectF, STROKE_WIDTH_PRESETS,
    ScreenshotFormat, ScrollCaptureQuality, ScrollCaptureRateMode, ScrollCaptureSpeed,
    SettingsCategory, ShortcutConfig, ShortcutKey, ShortcutSlot, ThemeMode, UpdateCheckFrequency,
    UpdateStatus, format_bytes,
};
pub use services::{MODEL_PAGE, PROTOCOLS, ServiceField, ServiceSummary, ServiceView};
use vello::Scene;
use vello::kurbo::{Affine, Circle, Rect, RoundedRect, Stroke};
use vello::peniko::{Color, Fill};

use crate::canvas::{to_kurbo_rect, to_peniko};
use crate::icons::{Icon, draw_icon};
use crate::text::{TextEngine, TextStyle};

// ── Window Geometry ──────────────────────────────────────────────────────────

pub const SETTINGS_WINDOW_WIDTH: f32 = 820.0;
pub const SETTINGS_WINDOW_HEIGHT: f32 = 584.0;
pub const SETTINGS_WINDOW_MIN_WIDTH: f32 = 680.0;
pub const SETTINGS_WINDOW_MIN_HEIGHT: f32 = 480.0;

// ── Shared Layout, Spacing & Radii Tokens ────────────────────────────────────

const SIDEBAR_W: f32 = 176.0;
const SIDEBAR_PAD_X: f32 = 10.0;
const SIDEBAR_ITEM_H: f32 = 32.0;
const SIDEBAR_ITEM_GAP: f32 = 2.0;

const HEADER_H: f32 = 52.0;
const FOOTER_H: f32 = 44.0;
const BANNER_H: f32 = 36.0;

const CONTENT_PAD_X: f32 = 20.0;
const CONTENT_PAD_Y: f32 = 16.0;
const SECTION_GAP: f32 = 16.0;
const SECTION_HEADER_H: f32 = 21.0;

const CARD_PAD_X: f32 = 14.0;
const ROW_H: f32 = 48.0;
const ROW_SHORTCUT_H: f32 = 40.0;
const CONTROL_H: f32 = 28.0;
const PRIMARY_BTN_H: f32 = 28.0;
const SMALL_BTN_H: f32 = 24.0;
const DROPDOWN_MIN_W: f32 = 122.0;
const DROPDOWN_MAX_W: f32 = 206.0;
const DROPDOWN_ITEM_H: f32 = 28.0;

const KEYCAP_H: f32 = 26.0;
const KEYCAP_MIN_W: f32 = 24.0;
const KEYCAP_SINGLE_MIN_W: f32 = 28.0;
const KEYCAP_GAP: f32 = 3.5;

const RADIUS_SIDEBAR_ITEM: f64 = 6.0;
const RADIUS_CARD: f64 = 10.0;
const RADIUS_CONTROL: f64 = 6.0;
const RADIUS_KEYCAP: f64 = 5.0;
const RADIUS_BADGE: f64 = 4.0;
const RADIUS_MENU: f64 = 8.0;
const RADIUS_MENU_ITEM: f64 = 5.0;

// ── Shared Typography Scale ──────────────────────────────────────────────────

const FONT_PAGE_TITLE: f32 = 18.0;
const FONT_BRAND: f32 = 15.0;
const FONT_ROW_TITLE: f32 = 13.0;
const FONT_SIDEBAR: f32 = 13.0;
const FONT_KEYCAP: f32 = 12.0;
const FONT_CONTROL: f32 = 12.0;
const FONT_SECTION: f32 = 12.0;
const FONT_ROW_DESC: f32 = 12.0;
const FONT_LOG: f32 = 11.0;
const FONT_BADGE: f32 = 10.0;

const WEIGHT_REGULAR: u16 = 400;
const WEIGHT_MEDIUM: u16 = 500;
const WEIGHT_SEMIBOLD: u16 = 600;

// ── Theme Palettes (Dark & Light) ────────────────────────────────────────────

#[derive(Clone, Copy)]
struct Palette {
    bg_sidebar: Color,
    bg_window: Color,
    bg_card: Color,
    bg_log_well: Color,
    bg_log_zebra: Color,

    bg_sidebar_active: Color,
    text_active: ColorRgba,
    switch_off: Color,
    bg_sidebar_hover: Color,

    bg_control: Color,
    bg_control_hover: Color,
    border_control: Color,

    bg_keycap: Color,
    bg_keycap_hover: Color,
    bg_keycap_shadow: Color,
    border_keycap: Color,

    bg_menu: Color,
    bg_menu_hover: Color,
    bg_menu_shadow_step: Color,

    border_structural: Color,
    border_card: Color,
    border_divider: Color,
    border_menu: Color,
    swatch_ring: Color,

    accent_fill: Color,
    accent_fill_hover: Color,
    accent_recording_bg: Color,
    accent_recording_fg: ColorRgba,
    accent_focus_border: Color,
    accent_mark: Color,

    badge_bg: Color,
    badge_fg: ColorRgba,
    badge_pending_bg: Color,
    badge_pending_fg: ColorRgba,
    sidebar_pending_dot: Color,

    banner_bg: Color,
    banner_border: Color,
    banner_fg: ColorRgba,

    conflict_bg: Color,
    conflict_border: Color,
    scrollbar_thumb: Color,

    text_heading: ColorRgba,
    text_primary: ColorRgba,
    text_control: ColorRgba,
    text_on_accent: ColorRgba,
    text_sidebar_idle: ColorRgba,
    text_sidebar_hover: ColorRgba,
    text_section: ColorRgba,
    text_muted: ColorRgba,
    text_status_err: ColorRgba,

    log_text_msg: ColorRgba,
    log_lvl_err: ColorRgba,
    log_lvl_warn: ColorRgba,
    log_lvl_info: ColorRgba,
    log_lvl_debug: ColorRgba,

    icon_active: Color,
    icon_idle: Color,
    icon_hover: Color,
}

impl Palette {
    const DARK: Self = Self {
        bg_sidebar: Color::from_rgba8(25, 27, 29, 255),
        bg_window: Color::from_rgba8(32, 33, 35, 255),
        bg_card: Color::from_rgba8(41, 43, 46, 255),
        bg_log_well: Color::from_rgba8(17, 17, 20, 255),
        bg_log_zebra: Color::from_rgba8(255, 255, 255, 9),

        text_active: ColorRgba::new(255, 177, 153, 255),
        switch_off: Color::from_rgba8(152, 158, 164, 255),
        bg_sidebar_active: Color::from_rgba8(81, 51, 46, 255),
        bg_sidebar_hover: Color::from_rgba8(255, 255, 255, 11),

        bg_control: Color::from_rgba8(52, 55, 59, 255),
        bg_control_hover: Color::from_rgba8(64, 68, 73, 255),
        border_control: Color::TRANSPARENT,

        bg_keycap: Color::from_rgba8(52, 55, 59, 255),
        bg_keycap_hover: Color::from_rgba8(57, 57, 65, 255),
        bg_keycap_shadow: Color::from_rgba8(0, 0, 0, 100),
        border_keycap: Color::from_rgba8(255, 255, 255, 16),

        bg_menu: Color::from_rgba8(38, 38, 44, 255),
        bg_menu_hover: Color::from_rgba8(255, 255, 255, 20),
        bg_menu_shadow_step: Color::from_rgba8(0, 0, 0, 44),

        border_structural: Color::from_rgba8(255, 255, 255, 15),
        border_card: Color::from_rgba8(255, 255, 255, 14),
        border_divider: Color::from_rgba8(255, 255, 255, 13),
        border_menu: Color::from_rgba8(255, 255, 255, 28),
        swatch_ring: Color::from_rgba8(255, 255, 255, 48),

        accent_fill: Color::from_rgba8(255, 152, 125, 255),
        accent_fill_hover: Color::from_rgba8(255, 168, 143, 255),
        accent_recording_bg: Color::from_rgba8(81, 51, 46, 255),
        accent_recording_fg: ColorRgba::new(255, 177, 153, 255),
        accent_focus_border: Color::from_rgba8(121, 178, 250, 255),
        accent_mark: Color::from_rgba8(255, 177, 153, 255),

        badge_bg: Color::from_rgba8(255, 255, 255, 15),
        badge_fg: ColorRgba::new(156, 156, 166, 255),
        badge_pending_bg: Color::from_rgba8(196, 150, 82, 34),
        badge_pending_fg: ColorRgba::new(214, 186, 142, 255),
        sidebar_pending_dot: Color::from_rgba8(255, 152, 125, 255),

        banner_bg: Color::from_rgba8(35, 33, 31, 255),
        banner_border: Color::from_rgba8(206, 170, 116, 48),
        banner_fg: ColorRgba::new(222, 214, 200, 255),

        conflict_bg: Color::from_rgba8(185, 72, 72, 34),
        conflict_border: Color::from_rgba8(216, 98, 98, 120),
        scrollbar_thumb: Color::from_rgba8(255, 255, 255, 44),

        text_heading: ColorRgba::new(246, 246, 244, 255),
        text_primary: ColorRgba::new(246, 246, 244, 255),
        text_control: ColorRgba::new(232, 232, 237, 255),
        text_on_accent: ColorRgba::new(50, 21, 12, 255),
        text_sidebar_idle: ColorRgba::new(209, 213, 213, 255),
        text_sidebar_hover: ColorRgba::new(214, 214, 222, 255),
        text_section: ColorRgba::new(179, 185, 191, 255),
        text_muted: ColorRgba::new(179, 185, 191, 255),
        text_status_err: ColorRgba::new(255, 166, 150, 255),

        log_text_msg: ColorRgba::new(208, 208, 216, 255),
        log_lvl_err: ColorRgba::new(255, 166, 150, 255),
        log_lvl_warn: ColorRgba::new(244, 192, 120, 255),
        log_lvl_info: ColorRgba::new(206, 208, 211, 255),
        log_lvl_debug: ColorRgba::new(179, 185, 191, 255),

        icon_active: Color::from_rgba8(255, 177, 153, 255),
        icon_idle: Color::from_rgba8(179, 185, 191, 255),
        icon_hover: Color::from_rgba8(192, 192, 202, 255),
    };

    const LIGHT: Self = Self {
        bg_sidebar: Color::from_rgba8(240, 240, 237, 255),
        bg_window: Color::from_rgba8(248, 248, 246, 255),
        bg_card: Color::from_rgba8(255, 255, 255, 255),
        bg_log_well: Color::from_rgba8(250, 249, 247, 255),
        bg_log_zebra: Color::from_rgba8(0, 0, 0, 9),

        text_active: ColorRgba::new(150, 49, 30, 255),
        switch_off: Color::from_rgba8(131, 136, 138, 255),
        bg_sidebar_active: Color::from_rgba8(250, 227, 218, 255),
        bg_sidebar_hover: Color::from_rgba8(0, 0, 0, 10),

        bg_control: Color::from_rgba8(245, 246, 243, 255),
        bg_control_hover: Color::from_rgba8(231, 233, 228, 255),
        border_control: Color::from_rgba8(212, 214, 209, 255),

        bg_keycap: Color::from_rgba8(245, 246, 243, 255),
        bg_keycap_hover: Color::from_rgba8(234, 233, 229, 255),
        bg_keycap_shadow: Color::from_rgba8(0, 0, 0, 18),
        border_keycap: Color::from_rgba8(0, 0, 0, 24),

        bg_menu: Color::from_rgba8(255, 255, 255, 255),
        bg_menu_hover: Color::from_rgba8(0, 0, 0, 15),
        bg_menu_shadow_step: Color::from_rgba8(0, 0, 0, 11),

        border_structural: Color::from_rgba8(0, 0, 0, 20),
        border_card: Color::from_rgba8(0, 0, 0, 21),
        border_divider: Color::from_rgba8(0, 0, 0, 20),
        border_menu: Color::from_rgba8(0, 0, 0, 30),
        swatch_ring: Color::from_rgba8(0, 0, 0, 36),

        accent_fill: Color::from_rgba8(184, 63, 39, 255),
        accent_fill_hover: Color::from_rgba8(162, 50, 30, 255),
        accent_recording_bg: Color::from_rgba8(250, 227, 218, 255),
        accent_recording_fg: ColorRgba::new(150, 49, 30, 255),
        accent_focus_border: Color::from_rgba8(21, 104, 191, 255),
        accent_mark: Color::from_rgba8(150, 49, 30, 255),

        badge_bg: Color::from_rgba8(0, 0, 0, 14),
        badge_fg: ColorRgba::new(98, 98, 108, 255),
        badge_pending_bg: Color::from_rgba8(184, 126, 36, 26),
        badge_pending_fg: ColorRgba::new(146, 94, 22, 255),
        sidebar_pending_dot: Color::from_rgba8(184, 63, 39, 255),

        banner_bg: Color::from_rgba8(248, 243, 234, 255),
        banner_border: Color::from_rgba8(184, 138, 64, 64),
        banner_fg: ColorRgba::new(72, 58, 38, 255),

        conflict_bg: Color::from_rgba8(204, 58, 58, 22),
        conflict_border: Color::from_rgba8(196, 64, 64, 120),
        scrollbar_thumb: Color::from_rgba8(0, 0, 0, 48),

        text_heading: ColorRgba::new(32, 35, 35, 255),
        text_primary: ColorRgba::new(32, 35, 35, 255),
        text_control: ColorRgba::new(42, 42, 48, 255),
        text_on_accent: ColorRgba::new(255, 255, 255, 255),
        text_sidebar_idle: ColorRgba::new(66, 71, 71, 255),
        text_sidebar_hover: ColorRgba::new(34, 34, 40, 255),
        text_section: ColorRgba::new(92, 98, 100, 255),
        text_muted: ColorRgba::new(92, 98, 100, 255),
        text_status_err: ColorRgba::new(172, 48, 44, 255),

        log_text_msg: ColorRgba::new(48, 48, 56, 255),
        log_lvl_err: ColorRgba::new(172, 48, 44, 255),
        log_lvl_warn: ColorRgba::new(133, 83, 0, 255),
        log_lvl_info: ColorRgba::new(76, 83, 85, 255),
        log_lvl_debug: ColorRgba::new(92, 98, 100, 255),

        icon_active: Color::from_rgba8(150, 49, 30, 255),
        icon_idle: Color::from_rgba8(92, 98, 100, 255),
        icon_hover: Color::from_rgba8(54, 54, 62, 255),
    };

    const fn resolve(dark: bool) -> Self {
        if dark { Self::DARK } else { Self::LIGHT }
    }
}

/// Returns the opaque window background color matching the active Settings theme.
pub const fn settings_window_bg(dark: bool) -> Color {
    Palette::resolve(dark).bg_window
}

// ── Public Model & Hit-Test Layout ───────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropdownId {
    Language,
    Appearance,
    MenuClick,
    DockVisibility,
    GpuPower,
    NetworkProxy,
    ProxyProtocol,
    ServiceProxy,
    TranslationModel,
    TranslationEngine,
    TranslationTarget,
    AutoCheckUpdates,
    UpdateChannel,
    DefaultColor,
    StrokeWidth,
    ColorFormat,
    OcrAccuracy,
    ScrollCaptureRateMode,
    ScrollCaptureSpeed,
    ScrollCaptureQuality,
    ScreenshotFormat,
    JpegQuality,
    CaptureDelay,
    RecordDelay,
    WindowSnap,
    ShowCaptureCursor,
    AutoSaveEnabled,
    AutoSaveRetention,
    AutoSaveCleanupMode,
    DefaultRecordingFormat,
    Mp4Resolution,
    Mp4Quality,
    Mp4Codec,
    Mp4Fps,
    GifFps,
    SystemAudio,
    Microphone,
    CopyRecordingToClipboard,
    LogLevel,
    LogToFile,
    LogMaxFileSize,
    LogRetention,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirectoryTarget {
    SaveScreenshot,
    SaveRecording,
    LogDir,
    AutoSaveDir,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsButtonKind {
    SidebarCategory(SettingsCategory),
    ShowUpdates,
    OpenUpdates,
    ShowFolders,
    FindSettings,
    SearchItem(usize),
    EditField(ServiceField),
    SaveService,
    RevertService,
    ClearCredential,
    ClearProxyCredential,
    FetchModels,
    AddService,
    EditService(u64),
    ActivateService(u64),
    DeleteService(u64),
    TestService,
    DropdownTrigger(DropdownId),
    DropdownOption(DropdownId, usize),
    ChooseDirectory(DirectoryTarget),
    OpenDirectory(DirectoryTarget),
    SlotPill(ShortcutSlot),
    PinMouse(ShortcutSlot, Option<HotkeyBinding>),
    ClearPinMouse(ShortcutSlot, HotkeyBinding),
    ModalPanel,
    CancelModal,
    DialogAction(usize),
    QuitApp,
    ConfirmModal,
    UndoReset,
    BackupConfig,
    ResetPageDefaults,
    ResetAllDefaults,
    OpenConfigFile,
    ReloadFromDisk,
    CheckForUpdates,
    InstallUpdate,
    CancelUpdate,
    OpenFeedback,
    OpenReleasePage,
    OpenWhatsNew,
    InstallComponent(usize),
    CancelComponent(usize),
    OpenLogFile,
    CopyLogs,
    ClearLogs,
    RefreshLogs,
    CleanExpiredAutoSaves,
    CleanAllAutoSaves,
    ConfirmShortenAutoSaveRetention,
    RestartApp,
    Close,
}

#[derive(Debug, Clone, Default)]
pub struct SettingsLayout {
    pub buttons: Vec<(SettingsButtonKind, RectF)>,
    /// Body actions before clipping, in reading order. Never used for pointer hits.
    pub body_actions: Vec<(SettingsButtonKind, RectF)>,
    pub search_caret: Option<RectF>,
    pub dropdown_items: Vec<(SettingsButtonKind, RectF)>,
    pub dropdown_menu_rect: Option<RectF>,
    pub field_positions: Vec<(ServiceField, RectF, Vec<(f32, usize)>)>,
    pub body_rect: RectF,
    pub target_rect: Option<RectF>,
    pub body_max_scroll: f32,
    pub log_box_rect: Option<RectF>,
    pub log_max_scroll: f32,
}

impl SettingsLayout {
    fn body_action(&mut self, kind: SettingsButtonKind, rect: RectF) {
        self.body_actions.push((kind, rect));
        if let Some(hit) = clip_rect_to_bounds(rect, self.body_rect) {
            self.buttons.push((kind, hit));
        }
    }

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
    pub navigation: SettingsNavigation<'a>,
    pub feedback: FeedbackView<'a>,
    pub language: Language,
    pub theme: ThemeMode,
    pub menu_bar_click: schim_core::settings::MenuBarClick,
    pub show_in_dock: bool,
    pub gpu_power_preference: GpuPowerPreference,
    pub service: ServiceView<'a>,
    pub update_check_frequency: UpdateCheckFrequency,
    pub include_prereleases: bool,
    pub default_color: ColorRgba,
    pub stroke_width: f32,
    pub color_format: ColorFormat,
    pub ocr_accuracy: OcrAccuracy,
    pub scroll_capture_rate_mode: ScrollCaptureRateMode,
    pub scroll_capture_speed: ScrollCaptureSpeed,
    pub scroll_capture_quality: ScrollCaptureQuality,
    pub screenshot_format: ScreenshotFormat,
    pub jpeg_quality: u8,
    pub capture_delay: u8,
    pub record_delay: u8,
    pub window_snap: bool,
    pub show_capture_cursor: bool,
    pub auto_save_enabled: bool,
    pub auto_save_dir_display: &'a str,
    pub auto_save_retention: AutoSaveRetention,
    pub auto_save_cleanup_mode: AutoSaveCleanupMode,
    pub auto_save_summary: Option<AutoSaveDirSummary>,
    pub save_dir_display: &'a str,
    pub recording_dir_display: &'a str,
    pub default_recording_format: RecordingFormatPref,
    pub preview_size: (u32, u32),
    pub mp4: schim_core::recording::Mp4Settings,
    pub mp4_fps: u32,
    pub gif_fps: u32,
    pub capture_system_audio: bool,
    pub capture_microphone: bool,
    pub copy_recording_to_clipboard: bool,
    pub shortcuts: &'a ShortcutConfig,
    pub log_bytes: u64,
    pub undo: Option<(Option<SettingsCategory>, bool)>,
    pub pending_confirmation: Option<SettingsButtonKind>,
    pub pending_confirmation_detail: Option<&'a str>,
    pub retention_days: u32,
    pub log_level: LogLevel,
    pub log_file_enabled: bool,
    pub log_max_file_size_kb: u32,
    pub log_dir_display: &'a str,
}

pub struct SettingsPanelView<'a> {
    pub viewport_logical: (f32, f32),
    pub scale_factor: f32,
    pub dark: bool,
    pub active_category: SettingsCategory,
    pub values: SettingsValuesView<'a>,
    pub app_version: &'a str,
    pub update_status: &'a UpdateStatus,
    pub update_notes_range: Option<(&'a str, &'a str)>,
    pub optional_components: &'a [ComponentStateView<'a>],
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
    pub status_saved: bool,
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

enum KeycapGlyph {
    Modifier(Icon),
    Text(String),
}

// ── Entry Point ──────────────────────────────────────────────────────────────

/// Renders the macOS-style sidebar Settings panel using `vello + parley`.
pub fn draw_settings_panel(
    scene: &mut Scene,
    view: &SettingsPanelView<'_>,
    text_engine: &mut TextEngine,
) -> SettingsLayout {
    scene.reset();
    let (vw, vh) = view.viewport_logical;
    let ui_to_phys = Affine::scale(f64::from(view.scale_factor.max(0.1)));
    let pal = Palette::resolve(view.dark);

    let bg = Rect::new(0.0, 0.0, f64::from(vw), f64::from(vh));
    scene.fill(Fill::NonZero, ui_to_phys, pal.bg_window, None, &bg);

    let mut layout = SettingsLayout::default();

    draw_sidebar(scene, text_engine, view, &pal, &mut layout, ui_to_phys, vh);

    let main_x = view.sidebar_width();
    let main_w = (vw - main_x).max(260.0);
    draw_content_header(
        scene,
        text_engine,
        view,
        &pal,
        &mut layout,
        ui_to_phys,
        main_x,
        main_w,
    );

    let mut body_top = view.header_height();
    if view.restart_needed {
        let banner_y = body_top + 12.0;
        let banner_rect = RectF::new(
            main_x + view.pad_x(),
            banner_y,
            main_w - view.pad_x() * 2.0,
            BANNER_H,
        );
        draw_restart_banner(
            scene,
            text_engine,
            view,
            &pal,
            &mut layout,
            ui_to_phys,
            banner_rect,
        );
        body_top = banner_y + BANNER_H + 4.0;
    }

    let footer_y = vh - FOOTER_H;
    let body_rect = RectF::new(main_x, body_top, main_w, (footer_y - body_top).max(80.0));
    layout.body_rect = body_rect;

    let pad_x = main_x + view.pad_x();
    let content_w = (main_w - view.pad_x() * 2.0).max(220.0);
    let scroll_y = view.body_scroll_y.max(0.0);
    let mut trigger_rects: Vec<(DropdownId, RectF)> = Vec::new();

    // Clip scrollable main body without allocating an offscreen GPU layer.
    scene.push_clip_layer(Fill::NonZero, ui_to_phys, &to_kurbo_rect(body_rect));

    let content_start_y = body_rect.y + CONTENT_PAD_Y - scroll_y;
    let content_end_y = match view.active_category {
        SettingsCategory::Translation | SettingsCategory::Proxy => services::draw(
            scene,
            text_engine,
            view,
            &pal,
            &mut layout,
            &mut trigger_rects,
            ui_to_phys,
            pad_x,
            content_start_y,
            content_w,
        ),
        SettingsCategory::General if view.values.navigation.updates => draw_updates_card(
            scene,
            text_engine,
            view,
            &pal,
            &mut layout,
            &mut trigger_rects,
            ui_to_phys,
            pad_x,
            content_start_y,
            content_w,
        ),
        SettingsCategory::General => draw_general_tab(
            scene,
            text_engine,
            view,
            &pal,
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
            &pal,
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
            &pal,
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
            &pal,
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
            &pal,
            &mut layout,
            &mut trigger_rects,
            ui_to_phys,
            pad_x,
            content_start_y,
            content_w,
            body_rect.bottom(),
        ),
    };

    if let Some(target) = layout.target_rect {
        let area = RectF::new(
            target.x + 1.,
            target.y + 1.,
            target.width - 2.,
            target.height - 2.,
        );
        scene.stroke(
            &Stroke::new(2.),
            ui_to_phys,
            pal.accent_focus_border,
            None,
            &RoundedRect::from_rect(to_kurbo_rect(area), RADIUS_CONTROL),
        );
    }
    scene.pop_layer();

    let total_content_h = (content_end_y - content_start_y) + CONTENT_PAD_Y * 2.0;
    layout.body_max_scroll = (total_content_h - body_rect.height).max(0.0);
    if layout.body_max_scroll > 0.5 {
        draw_scrollbar_thumb(
            scene,
            &pal,
            ui_to_phys,
            RectF::new(
                body_rect.right() - 7.0,
                body_rect.y + 6.0,
                3.5,
                body_rect.height - 12.0,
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
        &pal,
        &mut layout,
        ui_to_phys,
        main_x,
        main_w,
        footer_y,
    );

    if let Some(focus) = view.values.navigation.focus
        && view.values.navigation.search.is_none()
        && let Some((_, r)) = layout.buttons.iter().find(|(k, _)| *k == focus)
    {
        let ring = RectF::new(r.x - 2., r.y - 2., r.width + 4., r.height + 4.);
        scene.stroke(
            &Stroke::new(2.),
            ui_to_phys,
            pal.accent_focus_border,
            None,
            &RoundedRect::from_rect(to_kurbo_rect(ring), RADIUS_CONTROL + 2.),
        );
    }

    // Floating dropdown menu painted last so it overlays cards, headers, and footer.
    if let Some(dd_id) = view.open_dropdown
        && view.values.navigation.search.is_none()
        && let Some((_, trigger_rect)) = trigger_rects.iter().find(|(id, _)| *id == dd_id)
    {
        draw_open_dropdown_menu(
            scene,
            text_engine,
            view,
            &pal,
            &mut layout,
            ui_to_phys,
            dd_id,
            *trigger_rect,
            vw,
            vh,
        );
    }

    if let Some(action) = view.values.pending_confirmation {
        use SettingsButtonKind::*;
        let t = i18n::t();
        let (title, detail, confirm_label) = match action {
            ResetPageDefaults => (
                t.settings_confirm_page,
                if view.active_category == SettingsCategory::General {
                    t.settings_reset_general
                } else {
                    t.reset_page_detail
                },
                t.confirm_action,
            ),
            ResetAllDefaults => (t.settings_confirm_all, t.reset_all_detail, t.confirm_action),
            DeleteService(_) => (t.tr_delete_title, t.tr_delete_detail, t.form_remove),
            ClearLogs => (t.btn_clear_logs, t.clear_logs_detail, t.confirm_action),
            CleanExpiredAutoSaves => (
                t.auto_save_confirm_expired_title,
                view.values
                    .pending_confirmation_detail
                    .unwrap_or(t.auto_save_status_no_expired),
                t.btn_confirm_delete,
            ),
            CleanAllAutoSaves => (
                t.auto_save_confirm_all_title,
                view.values
                    .pending_confirmation_detail
                    .unwrap_or(t.auto_save_status_no_files),
                t.btn_confirm_delete,
            ),
            ConfirmShortenAutoSaveRetention => (
                t.auto_save_confirm_shorten_title,
                view.values
                    .pending_confirmation_detail
                    .unwrap_or(t.auto_save_status_no_expired),
                t.btn_confirm_delete,
            ),
            _ => return layout,
        };
        layout.buttons.clear();
        layout.body_actions.clear();
        layout.dropdown_items.clear();
        scene.fill(
            Fill::NonZero,
            ui_to_phys,
            Color::from_rgba8(0, 0, 0, 115),
            None,
            &bg,
        );
        let w = (vw - 48.).min(440.);
        let style = TextStyle::new(14., WEIGHT_REGULAR, pal.text_primary);
        let measured_detail_h = text_engine
            .measure_styled_text(detail, style, Some(w - 48.))
            .1;
        let max_modal_h = (vh - 24.).max(180.);
        let h = (124. + measured_detail_h).min(max_modal_h);
        let x = (vw - w) * 0.5;
        let y = ((vh - h) * 0.5).max(12.);
        let rect = RectF::new(x, y, w, h);
        layout.buttons.push((ModalPanel, rect));
        scene.fill(
            Fill::NonZero,
            ui_to_phys,
            pal.bg_card,
            None,
            &RoundedRect::from_rect(to_kurbo_rect(rect), 14.),
        );
        text_engine.draw_styled_text(
            scene,
            title,
            PointF::new(x + 24., y + 20.),
            TextStyle::new(17., WEIGHT_MEDIUM, pal.text_status_err),
            Some(w - 48.),
            ui_to_phys,
        );
        let detail_top = y + 54.;
        let btn_y = y + h - 52.;
        let detail_clip = RectF::new(
            x + 24.,
            detail_top,
            w - 48.,
            (btn_y - detail_top - 8.).max(24.),
        );
        scene.push_clip_layer(Fill::NonZero, ui_to_phys, &to_kurbo_rect(detail_clip));
        text_engine.draw_styled_text(
            scene,
            detail,
            PointF::new(x + 24., detail_top),
            style,
            Some(w - 48.),
            ui_to_phys,
        );
        scene.pop_layer();
        let danger = Palette {
            text_on_accent: ColorRgba::WHITE,
            accent_fill: Color::from_rgba8(198, 42, 49, 255),
            accent_fill_hover: Color::from_rgba8(175, 30, 39, 255),
            ..pal
        };
        let btn_style = TextStyle::new(FONT_CONTROL, WEIGHT_MEDIUM, pal.text_on_accent);
        let confirm_w = (text_engine
            .measure_styled_text(confirm_label, btn_style, None)
            .0
            + 24.)
            .max(88.);
        let cancel_w = (text_engine
            .measure_styled_text(t.btn_cancel_update, btn_style, None)
            .0
            + 24.)
            .max(88.);
        let confirm_x = x + w - 24. - confirm_w;
        let cancel_x = confirm_x - 12. - cancel_w;
        for (kind, label, bx, bw) in [
            (CancelModal, t.btn_cancel_update, cancel_x, cancel_w),
            (ConfirmModal, confirm_label, confirm_x, confirm_w),
        ] {
            draw_compact_button(
                scene,
                text_engine,
                &danger,
                &mut layout,
                ui_to_phys,
                RectF::new(bx, y + h - 52., bw, CONTROL_H),
                kind,
                label,
                kind == ConfirmModal,
                view.hovered_button,
                None,
            );
        }
    }
    if let Some(search) = view.values.navigation.search
        && view.values.pending_confirmation.is_none()
        && view.values.feedback.dialog.is_none()
    {
        navigation::draw_search(
            scene,
            text_engine,
            view,
            &pal,
            &mut layout,
            ui_to_phys,
            search,
        );
    }
    layout
}

// ── Chrome: Sidebar, Header, Banner, Footer ──────────────────────────────────

impl SettingsPanelView<'_> {
    fn compact(&self) -> bool {
        self.viewport_logical.0 < 760. || self.viewport_logical.1 < 540.
    }
    fn sidebar_width(&self) -> f32 {
        if self.compact() { 156. } else { SIDEBAR_W }
    }
    fn pad_x(&self) -> f32 {
        if self.compact() { 16. } else { CONTENT_PAD_X }
    }
    fn header_height(&self) -> f32 {
        if self.compact() { 46. } else { HEADER_H }
    }
}

fn draw_sidebar(
    scene: &mut Scene,
    te: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    pal: &Palette,
    layout: &mut SettingsLayout,
    tr: Affine,
    vh: f32,
) {
    use SettingsButtonKind::{FindSettings, OpenFeedback, ShowUpdates, SidebarCategory};
    use SettingsCategory::*;
    let t = i18n::t();
    let side = view.sidebar_width();
    let compact = view.compact();
    let h = if compact { 30. } else { SIDEBAR_ITEM_H };
    let w = side - SIDEBAR_PAD_X * 2.;
    scene.fill(
        Fill::NonZero,
        tr,
        pal.bg_sidebar,
        None,
        &Rect::new(0., 0., side.into(), vh.into()),
    );
    scene.fill(
        Fill::NonZero,
        tr,
        pal.border_structural,
        None,
        &Rect::new((side - 1.).into(), 0., side.into(), vh.into()),
    );
    let top = if compact { 21. } else { 24. };
    draw_icon(
        scene,
        Icon::Brand,
        PointF::new(27., top),
        22.,
        pal.icon_active,
        tr,
    );
    let brand = TextStyle::new(FONT_BRAND, WEIGHT_SEMIBOLD, pal.text_heading);
    let brand_h = te.measure_styled_text("Schim", brand, None).1;
    te.draw_styled_text(
        scene,
        "Schim",
        PointF::new(45., top - brand_h / 2.),
        brand,
        None,
        tr,
    );

    let find = RectF::new(SIDEBAR_PAD_X, top * 2., w, CONTROL_H);
    let rr = RoundedRect::from_rect(to_kurbo_rect(find), RADIUS_CONTROL);
    let hover = view.hovered_button == Some(FindSettings);
    scene.fill(
        Fill::NonZero,
        tr,
        if hover {
            pal.bg_control_hover
        } else {
            pal.bg_control
        },
        None,
        &rr,
    );
    scene.stroke(&Stroke::new(1.), tr, pal.border_control, None, &rr);
    draw_icon(
        scene,
        Icon::Search,
        PointF::new(find.x + 14., find.center().y),
        14.,
        pal.icon_idle,
        tr,
    );
    let keys = if cfg!(windows) { "Ctrl+F" } else { "⌘F" };
    let hint = TextStyle::new(11., WEIGHT_MEDIUM, pal.text_muted);
    let (kw, kh) = te.measure_styled_text(keys, hint, None);
    te.draw_styled_text(
        scene,
        keys,
        PointF::new(find.right() - kw - 8., find.center().y - kh / 2.),
        hint,
        None,
        tr,
    );
    let style = TextStyle::new(12., WEIGHT_REGULAR, pal.text_muted);
    let label = services::fit(te, t.settings_find, style, find.width - kw - 38.);
    let th = te.measure_styled_text(&label, style, None).1;
    te.draw_styled_text(
        scene,
        &label,
        PointF::new(find.x + 26., find.center().y - th / 2.),
        style,
        None,
        tr,
    );
    layout.buttons.push((FindSettings, find));

    let mut y = find.bottom() + if compact { 4. } else { 8. };
    let items = [
        (
            Some(t.nav_preferences),
            SidebarCategory(General),
            Icon::Sliders,
            t.cat_general,
        ),
        (
            None,
            SidebarCategory(Capture),
            Icon::Pen,
            if compact {
                t.nav_capture
            } else {
                t.cat_capture
            },
        ),
        (
            None,
            SidebarCategory(Recording),
            Icon::Video,
            t.nav_recording,
        ),
        (
            None,
            SidebarCategory(Shortcuts),
            Icon::Keyboard,
            t.cat_shortcuts,
        ),
        (
            Some(t.nav_services),
            SidebarCategory(Translation),
            Icon::Translate,
            t.nav_translation,
        ),
        (None, SidebarCategory(Proxy), Icon::Globe, t.proxy_title),
        (
            Some(t.nav_maintenance),
            SidebarCategory(Logs),
            Icon::LogDoc,
            t.cat_logs,
        ),
        (None, ShowUpdates, Icon::Update, t.nav_updates),
        (None, OpenFeedback, Icon::Message, t.settings_btn_feedback),
    ];
    let active = if view.values.navigation.updates {
        ShowUpdates
    } else {
        SidebarCategory(view.active_category)
    };
    for (heading, kind, icon, label) in items {
        if let Some(group) = heading {
            let gh = if compact { 24. } else { 32. };
            let style = TextStyle::new(11., WEIGHT_SEMIBOLD, pal.text_muted);
            let th = te.measure_styled_text(group, style, None).1;
            te.draw_styled_text(
                scene,
                group,
                PointF::new(19., y + (gh - th) * 0.5 + 1.),
                style,
                None,
                tr,
            );
            y += gh;
        }
        if kind == OpenFeedback {
            y = vh - h - CONTENT_PAD_Y;
            draw_row_sep(scene, pal, tr, SIDEBAR_PAD_X, y - 8., w);
        }
        let rect = RectF::new(SIDEBAR_PAD_X, y, w, h);
        let selected = kind == active;
        let hover = view.hovered_button == Some(kind);
        if selected || hover {
            scene.fill(
                Fill::NonZero,
                tr,
                if selected {
                    pal.bg_sidebar_active
                } else {
                    pal.bg_sidebar_hover
                },
                None,
                &RoundedRect::from_rect(to_kurbo_rect(rect), RADIUS_SIDEBAR_ITEM),
            );
        }
        let (ink, fg) = if selected {
            (pal.icon_active, pal.text_active)
        } else if hover {
            (pal.icon_hover, pal.text_sidebar_hover)
        } else {
            (pal.icon_idle, pal.text_sidebar_idle)
        };
        draw_icon(
            scene,
            icon,
            PointF::new(rect.x + 17., rect.center().y),
            16.,
            ink,
            tr,
        );
        let drafts = &view.values.service;
        let dirty = (kind == SidebarCategory(Proxy) && drafts.proxy_dirty)
            || (kind == SidebarCategory(Translation) && drafts.translation_dirty);
        let pending = (kind == SidebarCategory(General) && view.restart_needed)
            || (kind == ShowUpdates && view.update_status.available().is_some());
        if dirty || pending {
            let dot = Circle::new(
                (f64::from(rect.right() - 10.), f64::from(rect.center().y)),
                3.25,
            );
            scene.fill(
                Fill::NonZero,
                tr,
                if dirty {
                    to_peniko(pal.text_status_err)
                } else {
                    pal.sidebar_pending_dot
                },
                None,
                &dot,
            );
        }
        let style = TextStyle::new(
            FONT_SIDEBAR,
            if selected {
                WEIGHT_SEMIBOLD
            } else {
                WEIGHT_REGULAR
            },
            fg,
        );
        let label = services::fit(
            te,
            label,
            style,
            w - 32. - if dirty || pending { 18. } else { 5. },
        );
        let th = te.measure_styled_text(&label, style, None).1;
        te.draw_styled_text(
            scene,
            &label,
            PointF::new(rect.x + 32., rect.center().y - th / 2.),
            style,
            None,
            tr,
        );
        layout.buttons.push((kind, rect));
        y += h + SIDEBAR_ITEM_GAP;
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_content_header(
    scene: &mut Scene,
    te: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    pal: &Palette,
    layout: &mut SettingsLayout,
    tr: Affine,
    main_x: f32,
    main_w: f32,
) {
    let t = i18n::t();
    let updates = view.values.navigation.updates;
    let title = if updates {
        t.sec_software_updates
    } else if view.active_category == SettingsCategory::Translation {
        t.tr_title
    } else {
        Destination::Page(view.active_category).label(t)
    };
    let h = view.header_height();
    let y = (h - CONTROL_H) / 2.;
    let mut right = main_x + main_w - view.pad_x();
    if let Some((Some(page), enabled)) = view.values.undo
        && page == view.active_category
    {
        right = draw_undo(scene, te, pal, layout, view, tr, right, y, enabled, None);
    }
    let label = if updates {
        t.settings_reset_owner
    } else {
        t.settings_btn_reset_page
    };
    let style = TextStyle::new(FONT_CONTROL, WEIGHT_MEDIUM, pal.text_control);
    let width = te.measure_styled_text(label, style, None).0 + 20.;
    right -= width;
    draw_compact_button(
        scene,
        te,
        pal,
        layout,
        tr,
        RectF::new(right, y, width, CONTROL_H),
        SettingsButtonKind::ResetPageDefaults,
        label,
        false,
        view.hovered_button,
        None,
    );
    let style = TextStyle::new(FONT_PAGE_TITLE, WEIGHT_SEMIBOLD, pal.text_heading);
    let x = main_x + view.pad_x();
    let label = services::fit(te, title, style, right - x - 12.);
    let th = te.measure_styled_text(&label, style, None).1;
    te.draw_styled_text(
        scene,
        &label,
        PointF::new(x, (h - th) / 2.),
        style,
        None,
        tr,
    );
    scene.fill(
        Fill::NonZero,
        tr,
        pal.border_structural,
        None,
        &Rect::new(
            main_x.into(),
            (h - 1.).into(),
            (main_x + main_w).into(),
            h.into(),
        ),
    );
}

fn draw_restart_banner(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    pal: &Palette,
    layout: &mut SettingsLayout,
    ui_to_phys: Affine,
    rect: RectF,
) {
    let t = i18n::t();
    let rr = RoundedRect::from_rect(to_kurbo_rect(rect), RADIUS_CARD);
    scene.fill(Fill::NonZero, ui_to_phys, pal.banner_bg, None, &rr);
    scene.stroke(&Stroke::new(1.0), ui_to_phys, pal.banner_border, None, &rr);

    let btn_label = t.btn_restart_now;
    let btn_style = TextStyle::new(FONT_CONTROL, WEIGHT_MEDIUM, pal.text_on_accent);
    let (tw, _) = text_engine.measure_styled_text(btn_label, btn_style, None);
    let btn_w = (tw + 20.0).max(74.0);
    let btn_h = rect.height - 10.0;
    let btn_rect = RectF::new(
        rect.right() - btn_w - 6.0,
        rect.y + (rect.height - btn_h) * 0.5,
        btn_w,
        btn_h,
    );

    let prompt_style = TextStyle::new(FONT_CONTROL, WEIGHT_REGULAR, pal.banner_fg);
    let max_prompt_w = (btn_rect.x - rect.x - 20.0).max(80.0);
    let (_, prompt_h) =
        text_engine.measure_styled_text(t.banner_restart_prompt, prompt_style, Some(max_prompt_w));
    text_engine.draw_styled_text(
        scene,
        t.banner_restart_prompt,
        PointF::new(rect.x + 12.0, rect.y + (rect.height - prompt_h) * 0.5),
        prompt_style,
        Some(max_prompt_w),
        ui_to_phys,
    );

    draw_compact_button(
        scene,
        text_engine,
        pal,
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
fn draw_footer(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    pal: &Palette,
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
    scene.fill(Fill::NonZero, ui_to_phys, pal.border_structural, None, &sep);

    let dirty = view.values.service.dirty;
    let done_label = if dirty && view.values.service.creating {
        i18n::t().tr_activate_saved
    } else if dirty {
        i18n::t().form_save
    } else {
        i18n::t().settings_btn_done
    };
    let btn_style = TextStyle::new(FONT_CONTROL, WEIGHT_MEDIUM, pal.text_on_accent);
    let (tw, _) = text_engine.measure_styled_text(done_label, btn_style, None);
    let done_w = (tw + 28.0).max(70.0);
    let done_rect = RectF::new(
        main_x + main_w - view.pad_x() - done_w,
        footer_y + (FOOTER_H - PRIMARY_BTN_H) * 0.5,
        done_w,
        PRIMARY_BTN_H,
    );

    let mut status_right = done_rect.x;
    if dirty {
        let label = i18n::t().form_revert;
        let w = (text_engine.measure_styled_text(label, btn_style, None).0 + 24.).max(70.);
        status_right -= w + 8.;
        draw_compact_button(
            scene,
            text_engine,
            pal,
            layout,
            ui_to_phys,
            RectF::new(status_right, done_rect.y, w, PRIMARY_BTN_H),
            SettingsButtonKind::RevertService,
            label,
            false,
            view.hovered_button,
            None,
        );
    }
    if !view.status_message.is_empty()
        && !matches!(view.values.feedback.dialog, Some(DialogView::Alert(_)))
    {
        let color = if view.status_is_error {
            pal.text_status_err
        } else if view.status_saved {
            if view.dark {
                ColorRgba::new(83, 208, 133, 255)
            } else {
                ColorRgba::new(15, 123, 60, 255)
            }
        } else {
            pal.text_muted
        };
        let status_style = TextStyle::new(FONT_CONTROL, WEIGHT_REGULAR, color);
        let status_max_w = (status_right - main_x - view.pad_x() - 16.0).max(120.0);
        let (_, sh) =
            text_engine.measure_styled_text(view.status_message, status_style, Some(status_max_w));
        // The full diagnostic stays next to its action. Bound the footer at
        // minimum window width so it cannot draw over the content above it.
        let compact;
        let (message, sh) = if sh > FOOTER_H - 4. {
            compact = services::fit(text_engine, view.status_message, status_style, status_max_w);
            let h = text_engine
                .measure_styled_text(&compact, status_style, None)
                .1;
            (compact.as_str(), h)
        } else {
            (view.status_message, sh)
        };
        text_engine.draw_styled_text(
            scene,
            message,
            PointF::new(
                main_x + view.pad_x() + view.values.feedback.shake_x,
                footer_y + (FOOTER_H - sh) * 0.5,
            ),
            status_style,
            Some(status_max_w),
            ui_to_phys,
        );
    }

    draw_compact_button(
        scene,
        text_engine,
        pal,
        layout,
        ui_to_phys,
        done_rect,
        if dirty {
            SettingsButtonKind::SaveService
        } else {
            SettingsButtonKind::Close
        },
        done_label,
        true,
        view.hovered_button,
        None,
    );
}

// ── Category Tabs ────────────────────────────────────────────────────────────

#[allow(clippy::too_many_arguments)]
fn draw_general_tab(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    pal: &Palette,
    layout: &mut SettingsLayout,
    triggers: &mut Vec<(DropdownId, RectF)>,
    ui_to_phys: Affine,
    x: f32,
    mut y: f32,
    width: f32,
) -> f32 {
    let t = i18n::t();

    let lang_label = language_label(view.values.language);
    let theme_label = theme_mode_label(view.values.theme);
    let dock_label = if view.values.show_in_dock {
        t.opt_dock_show
    } else {
        t.opt_dock_menubar_only
    };
    let gpu_label = gpu_power_label(view.values.gpu_power_preference);

    let card1_dd_w = card_dropdown_width(
        text_engine,
        &[
            DropdownId::Language,
            DropdownId::Appearance,
            DropdownId::MenuClick,
            #[cfg(not(windows))]
            DropdownId::DockVisibility,
            DropdownId::GpuPower,
        ],
        &view.values,
    );

    let r1_h = measure_dropdown_row_h(text_engine, t.pref_language_desc, width, card1_dd_w);
    let r2_h = measure_dropdown_row_h(text_engine, t.pref_appearance_desc, width, card1_dd_w);
    let r3_h = if cfg!(windows) {
        0.0
    } else {
        measure_dropdown_row_h(text_engine, t.pref_dock_desc, width, card1_dd_w)
    };
    let click_h = measure_dropdown_row_h(text_engine, t.click_detail, width, card1_dd_w);
    let r4_h = measure_dropdown_row_h(text_engine, t.pref_gpu_desc, width, card1_dd_w);

    let card1_y = draw_section_card(
        scene,
        text_engine,
        pal,
        ui_to_phys,
        x,
        y,
        width,
        t.sec_appearance_system,
        r1_h + r2_h + r3_h + r4_h + click_h,
    );

    let mut ry = card1_y;
    draw_dropdown_row(
        scene,
        text_engine,
        view,
        pal,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, ry, width, r1_h),
        card1_dd_w,
        RowText {
            title: t.pref_language,
            desc: t.pref_language_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::Language,
        &lang_label,
        None,
    );
    ry += r1_h;
    draw_row_sep(scene, pal, ui_to_phys, x, ry, width);

    draw_dropdown_row(
        scene,
        text_engine,
        view,
        pal,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, ry, width, r2_h),
        card1_dd_w,
        RowText {
            title: t.pref_appearance,
            desc: t.pref_appearance_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::Appearance,
        theme_label,
        None,
    );
    ry += r2_h;
    draw_row_sep(scene, pal, ui_to_phys, x, ry, width);

    if !cfg!(windows) {
        draw_dropdown_row(
            scene,
            text_engine,
            view,
            pal,
            layout,
            triggers,
            ui_to_phys,
            RectF::new(x, ry, width, r3_h),
            card1_dd_w,
            RowText {
                title: t.pref_dock,
                desc: t.pref_dock_desc,
                restart_badge: true,
                restart_pending: view.dock_restart_pending,
            },
            DropdownId::DockVisibility,
            dock_label,
            None,
        );
        ry += r3_h;
        draw_row_sep(scene, pal, ui_to_phys, x, ry, width);
    }
    draw_dropdown_row(
        scene,
        text_engine,
        view,
        pal,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, ry, width, r4_h),
        card1_dd_w,
        RowText {
            title: t.pref_gpu,
            desc: t.pref_gpu_desc,
            restart_badge: true,
            restart_pending: view.gpu_restart_pending,
        },
        DropdownId::GpuPower,
        gpu_label,
        None,
    );
    ry += r4_h;
    draw_row_sep(scene, pal, ui_to_phys, x, ry, width);
    draw_dropdown_row(
        scene,
        text_engine,
        view,
        pal,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, ry, width, click_h),
        card1_dd_w,
        RowText {
            title: t.click_pref,
            desc: t.click_detail,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::MenuClick,
        view.values.menu_bar_click.label(),
        None,
    );
    ry += click_h;

    y = ry + SECTION_GAP;

    let version = i18n::fill(t.pref_update_version, &[&view.app_version]);
    y = draw_destination_link(
        scene,
        text_engine,
        view,
        pal,
        layout,
        ui_to_phys,
        x,
        y,
        width,
        t.sec_software_updates,
        &version,
        t.settings_open_update,
        SettingsButtonKind::OpenUpdates,
    ) + SECTION_GAP;

    // ── Optional Components Card ─────────────────────────────────────────────
    y = draw_optional_components_card(
        scene,
        text_engine,
        view,
        pal,
        layout,
        ui_to_phys,
        x,
        y,
        width,
    ) + SECTION_GAP;

    let specs = [
        (
            SettingsButtonKind::OpenConfigFile,
            t.settings_btn_open_config,
        ),
        (SettingsButtonKind::ReloadFromDisk, t.settings_btn_reload),
    ];
    let btn_style = TextStyle::new(FONT_CONTROL, WEIGHT_REGULAR, pal.text_control);
    let mut btn_widths = [0.0f32; 2];
    let mut total_btns_w = 0.0f32;
    for (idx, (_, label)) in specs.iter().enumerate() {
        let (tw, _) = text_engine.measure_styled_text(label, btn_style, None);
        let bw = (tw + 18.0).max(64.0);
        btn_widths[idx] = bw;
        total_btns_w += bw;
    }
    total_btns_w += 5.0 * (specs.len().saturating_sub(1) as f32);

    let desc_max_w = (width - CARD_PAD_X * 2.0 - total_btns_w - 14.0).max(96.0);
    let cfg_row_h = measure_row_text_h(text_engine, t.pref_config_actions_desc, desc_max_w);
    let card2_y = draw_section_card(
        scene,
        text_engine,
        pal,
        ui_to_phys,
        x,
        y,
        width,
        t.sec_config_file,
        cfg_row_h,
    );
    let row_rect = RectF::new(x, card2_y, width, cfg_row_h);
    if view.values.navigation.target == Some(Destination::Config) {
        layout.target_rect = Some(row_rect);
    }

    draw_row_text_block(
        scene,
        text_engine,
        pal,
        ui_to_phys,
        row_rect,
        RowText {
            title: t.pref_config_actions,
            desc: t.pref_config_actions_desc,
            restart_badge: false,
            restart_pending: false,
        },
        desc_max_w,
    );

    let mut bx = row_rect.right() - CARD_PAD_X;
    for (idx, (kind, label)) in specs.into_iter().enumerate().rev() {
        let bw = btn_widths[idx];
        bx -= bw;
        let brect = RectF::new(
            bx,
            row_rect.y + (row_rect.height - CONTROL_H) * 0.5,
            bw,
            CONTROL_H,
        );
        draw_compact_button(
            scene,
            text_engine,
            pal,
            layout,
            ui_to_phys,
            brect,
            kind,
            label,
            false,
            view.hovered_button,
            Some(layout.body_rect),
        );
        bx -= 5.0;
    }

    let top = draw_section_card(
        scene,
        text_engine,
        pal,
        ui_to_phys,
        x,
        row_rect.bottom() + SECTION_GAP,
        width,
        t.maintenance,
        112.,
    );
    draw_row_sep(
        scene,
        pal,
        ui_to_phys,
        x + CARD_PAD_X,
        top + 56.,
        width - 2. * CARD_PAD_X,
    );
    for (offset, kind, label, desc) in [
        (
            0.,
            SettingsButtonKind::BackupConfig,
            t.backup_config,
            t.backup_desc,
        ),
        (
            56.,
            SettingsButtonKind::ResetAllDefaults,
            t.settings_btn_reset_all,
            t.reset_desc,
        ),
    ] {
        let bw = text_engine.measure_styled_text(label, btn_style, None).0 + 24.;
        let rect = RectF::new(
            x + width - CARD_PAD_X - bw,
            top + offset + (56. - CONTROL_H) * 0.5,
            bw,
            CONTROL_H,
        );
        if kind == SettingsButtonKind::ResetAllDefaults
            && let Some((None, enabled)) = view.values.undo
        {
            draw_undo(
                scene,
                text_engine,
                pal,
                layout,
                view,
                ui_to_phys,
                rect.x - 6.,
                rect.y,
                enabled,
                Some(layout.body_rect),
            );
        } else {
            text_engine.draw_styled_text(
                scene,
                desc,
                PointF::new(x + CARD_PAD_X, top + offset + 19.),
                btn_style,
                Some(width - 2. * CARD_PAD_X - bw - 12.),
                ui_to_phys,
            );
        }
        draw_compact_button(
            scene,
            text_engine,
            pal,
            layout,
            ui_to_phys,
            rect,
            kind,
            label,
            false,
            view.hovered_button,
            Some(layout.body_rect),
        );
    }
    top + 112.
}

fn manual_update_description(
    avail: &AvailableUpdate,
    manual: &ManualDownload,
    t: &schim_core::i18n::Strings,
) -> String {
    let mut lines = vec![i18n::fill(t.pref_update_manual_desc, &[&avail.version])];
    match manual.arch {
        Some(arch) => {
            lines.push(i18n::fill(t.pref_update_manual_arch, &[&arch]));
            let mut packages: Vec<&str> = Vec::new();
            if manual.setup {
                packages.push(t.pref_update_manual_pkg_setup);
            }
            if manual.zip {
                packages.push(t.pref_update_manual_pkg_zip);
            }
            if packages.is_empty() {
                lines.push(t.pref_update_manual_no_assets.to_string());
            } else {
                lines.push(i18n::fill(
                    t.pref_update_manual_packages,
                    &[&packages.join(" / ")],
                ));
            }
        }
        None => lines.push(t.pref_update_manual_no_arch.to_string()),
    }
    if manual.sums {
        lines.push(t.pref_update_manual_verify.to_string());
    } else {
        lines.push(t.pref_update_manual_no_sums.to_string());
    }
    lines.join("\n")
}

#[allow(clippy::too_many_arguments)]
fn draw_updates_card(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    pal: &Palette,
    layout: &mut SettingsLayout,
    triggers: &mut Vec<(DropdownId, RectF)>,
    ui_to_phys: Affine,
    x: f32,
    y: f32,
    width: f32,
) -> f32 {
    let t = i18n::t();

    let title = i18n::fill(t.pref_update_version, &[&view.app_version]);
    let mut is_error_desc = false;
    let mut show_prerelease_badge = false;
    let mut progress_fraction: Option<f32> = None;

    // Each button spec is `(clickable_kind, label, is_primary)`.
    let mut action_btns: Vec<(Option<SettingsButtonKind>, &str, bool)> = Vec::new();
    let desc: String = match view.update_status {
        UpdateStatus::Idle => {
            action_btns.push((
                Some(SettingsButtonKind::CheckForUpdates),
                t.btn_check_updates,
                false,
            ));
            t.pref_update_idle_desc.to_string()
        }
        UpdateStatus::Checking => {
            action_btns.push((None, t.btn_checking_updates, false));
            t.pref_update_checking_desc.to_string()
        }
        UpdateStatus::UpToDate { latest_version } => {
            action_btns.push((
                Some(SettingsButtonKind::CheckForUpdates),
                t.btn_check_updates,
                false,
            ));
            match latest_version {
                Some(latest) if latest != view.app_version => {
                    i18n::fill(t.pref_update_uptodate_latest_desc, &[latest])
                }
                _ => t.pref_update_uptodate_desc.to_string(),
            }
        }
        UpdateStatus::Available(avail) => {
            show_prerelease_badge = avail.prerelease;
            if let Some(manual) = &avail.manual {
                action_btns.push((
                    Some(SettingsButtonKind::OpenReleasePage),
                    t.btn_release_notes,
                    true,
                ));
                manual_update_description(avail, manual, t)
            } else if avail.has_downloadable_dmg() {
                action_btns.push((
                    Some(SettingsButtonKind::OpenReleasePage),
                    t.btn_release_notes,
                    false,
                ));
                action_btns.push((
                    Some(SettingsButtonKind::InstallUpdate),
                    t.btn_install_update,
                    true,
                ));
                let size_label = format_bytes(avail.dmg_size);
                i18n::fill(t.pref_update_available_desc, &[&avail.version, &size_label])
            } else {
                action_btns.push((
                    Some(SettingsButtonKind::OpenReleasePage),
                    t.btn_release_notes,
                    true,
                ));
                i18n::fill(t.pref_update_available_nosize_desc, &[&avail.version])
            }
        }
        UpdateStatus::Downloading {
            version,
            downloaded_bytes,
            total_bytes,
        } => {
            action_btns.push((
                Some(SettingsButtonKind::CancelUpdate),
                t.btn_cancel_update,
                false,
            ));
            if *total_bytes > 0 {
                let frac = (*downloaded_bytes as f32 / *total_bytes as f32).clamp(0.0, 1.0);
                let pct = (frac * 100.0).round() as u32;
                progress_fraction = Some(frac);
                let dl = format_bytes(*downloaded_bytes);
                let tot = format_bytes(*total_bytes);
                i18n::fill(t.pref_update_downloading_desc, &[version, &pct, &dl, &tot])
            } else {
                progress_fraction = Some(0.2);
                let dl = format_bytes(*downloaded_bytes);
                i18n::fill(t.pref_update_downloading_unknown_desc, &[version, &dl])
            }
        }
        UpdateStatus::Verifying { version } => {
            action_btns.push((None, t.btn_installing_update, false));
            progress_fraction = Some(1.0);
            i18n::fill(t.pref_update_verifying_desc, &[version])
        }
        UpdateStatus::Installing { version } => {
            action_btns.push((None, t.btn_installing_update, false));
            progress_fraction = Some(1.0);
            i18n::fill(t.pref_update_installing_desc, &[version])
        }
        UpdateStatus::Failed {
            message,
            release_url,
        } => {
            is_error_desc = true;
            if release_url.is_some() {
                action_btns.push((
                    Some(SettingsButtonKind::OpenReleasePage),
                    t.btn_release_notes,
                    false,
                ));
            }
            action_btns.push((
                Some(SettingsButtonKind::CheckForUpdates),
                t.btn_check_updates,
                false,
            ));
            i18n::fill(t.pref_update_failed_desc, &[message])
        }
    };

    let btn_style = TextStyle::new(FONT_CONTROL, WEIGHT_MEDIUM, pal.text_control);
    let mut btn_widths = Vec::with_capacity(action_btns.len());
    let mut total_btns_w = 0.0f32;
    for (_, label, _) in &action_btns {
        let (tw, _) = text_engine.measure_styled_text(label, btn_style, None);
        let bw = (tw + 20.0).max(68.0);
        btn_widths.push(bw);
        total_btns_w += bw;
    }
    total_btns_w += 6.0 * (action_btns.len().saturating_sub(1) as f32);

    let status_desc_max_w = (width - CARD_PAD_X * 2.0 - total_btns_w - 16.0).max(110.0);
    let extra_progress_h = if progress_fraction.is_some() {
        11.0
    } else {
        0.0
    };
    let r1_h = measure_row_text_h(text_engine, &desc, status_desc_max_w) + extra_progress_h;

    let card_dd_w = card_dropdown_width(
        text_engine,
        &[DropdownId::AutoCheckUpdates, DropdownId::UpdateChannel],
        &view.values,
    );
    let r2_h = measure_dropdown_row_h(
        text_engine,
        t.pref_auto_check_updates_desc,
        width,
        card_dd_w,
    );
    let r3_h = measure_dropdown_row_h(text_engine, t.pref_update_channel_desc, width, card_dd_w);

    let whats_new_desc = match view.update_notes_range {
        Some((prev, new)) => i18n::fill(t.pref_whats_new_range_desc, &[&prev, &new]),
        None => t.pref_whats_new_empty_desc.to_string(),
    };
    let (wn_tw, _) = text_engine.measure_styled_text(t.btn_view_whats_new, btn_style, None);
    let wn_btn_w = (wn_tw + 20.0).max(88.0);
    let wn_desc_max_w = (width - CARD_PAD_X * 2.0 - wn_btn_w - 16.0).max(110.0);
    let r4_h = measure_row_text_h(text_engine, &whats_new_desc, wn_desc_max_w);

    let card_y = draw_section_card(
        scene,
        text_engine,
        pal,
        ui_to_phys,
        x,
        y,
        width,
        t.updates_version_channel,
        r1_h + r2_h + r3_h + r4_h,
    );

    // Row 1: version status + progress bar + action buttons.
    let row1_rect = RectF::new(x, card_y, width, r1_h);
    let title_style = TextStyle::new(FONT_ROW_TITLE, WEIGHT_REGULAR, pal.text_primary);
    let desc_color = if is_error_desc {
        pal.text_status_err
    } else {
        pal.text_muted
    };
    let desc_style = TextStyle::new(FONT_ROW_DESC, WEIGHT_REGULAR, desc_color);
    let (tw, title_h) = text_engine.measure_styled_text(&title, title_style, None);
    let (_, desc_h) = text_engine.measure_styled_text(&desc, desc_style, Some(status_desc_max_w));

    let gap = 2.5f32;
    let block_h = title_h + gap + desc_h + extra_progress_h;
    let title_x = row1_rect.x + CARD_PAD_X;
    let title_y = row1_rect.y + (row1_rect.height - block_h) * 0.5;

    text_engine.draw_styled_text(
        scene,
        &title,
        PointF::new(title_x, title_y),
        title_style,
        None,
        ui_to_phys,
    );

    if show_prerelease_badge {
        let badge_text = t.badge_prerelease;
        let badge_style = TextStyle::new(FONT_BADGE, WEIGHT_MEDIUM, pal.badge_pending_fg);
        let (bw, bh) = text_engine.measure_styled_text(badge_text, badge_style, None);
        let badge_h = 16.0f32;
        let badge_w = bw + 10.0;
        let badge_rect = RectF::new(
            title_x + tw + 8.0,
            title_y + (title_h - badge_h) * 0.5,
            badge_w,
            badge_h,
        );
        let brr = RoundedRect::from_rect(to_kurbo_rect(badge_rect), RADIUS_BADGE);
        scene.fill(Fill::NonZero, ui_to_phys, pal.badge_pending_bg, None, &brr);
        text_engine.draw_styled_text(
            scene,
            badge_text,
            PointF::new(badge_rect.x + 5.0, badge_rect.y + (badge_h - bh) * 0.5),
            badge_style,
            None,
            ui_to_phys,
        );
    }

    let desc_y = title_y + title_h + gap;
    text_engine.draw_styled_text(
        scene,
        &desc,
        PointF::new(title_x, desc_y),
        desc_style,
        Some(status_desc_max_w),
        ui_to_phys,
    );

    if let Some(frac) = progress_fraction {
        let bar_y = desc_y + desc_h + 6.0;
        let bar_w = status_desc_max_w.min(280.0);
        let bar_h = 4.0f32;
        let track = RoundedRect::new(
            f64::from(title_x),
            f64::from(bar_y),
            f64::from(title_x + bar_w),
            f64::from(bar_y + bar_h),
            2.0,
        );
        scene.fill(Fill::NonZero, ui_to_phys, pal.bg_control, None, &track);
        let fill_w = (bar_w * frac.clamp(0.0, 1.0)).max(bar_h);
        let fill_rr = RoundedRect::new(
            f64::from(title_x),
            f64::from(bar_y),
            f64::from(title_x + fill_w.min(bar_w)),
            f64::from(bar_y + bar_h),
            2.0,
        );
        scene.fill(Fill::NonZero, ui_to_phys, pal.accent_fill, None, &fill_rr);
    }

    let mut bx = row1_rect.right() - CARD_PAD_X;
    for (idx, (kind_opt, label, primary)) in action_btns.into_iter().enumerate().rev() {
        let bw = btn_widths[idx];
        bx -= bw;
        let brect = RectF::new(
            bx,
            row1_rect.y + (row1_rect.height - CONTROL_H) * 0.5,
            bw,
            CONTROL_H,
        );
        if let Some(kind) = kind_opt {
            draw_compact_button(
                scene,
                text_engine,
                pal,
                layout,
                ui_to_phys,
                brect,
                kind,
                label,
                primary,
                view.hovered_button,
                Some(layout.body_rect),
            );
        } else {
            // Disabled busy pill (not registered in `layout.buttons`).
            let rr = RoundedRect::from_rect(to_kurbo_rect(brect), RADIUS_CONTROL);
            scene.fill(Fill::NonZero, ui_to_phys, pal.bg_control, None, &rr);
            let style = TextStyle::new(FONT_CONTROL, WEIGHT_REGULAR, pal.text_muted);
            let (ltw, lth) = text_engine.measure_styled_text(label, style, None);
            text_engine.draw_styled_text(
                scene,
                label,
                PointF::new(
                    brect.x + (brect.width - ltw) * 0.5,
                    brect.y + (brect.height - lth) * 0.5,
                ),
                style,
                None,
                ui_to_phys,
            );
        }
        bx -= 6.0;
    }

    // Row 2: auto check on launch.
    let mut ry = card_y + r1_h;
    draw_row_sep(scene, pal, ui_to_phys, x, ry, width);
    draw_dropdown_row(
        scene,
        text_engine,
        view,
        pal,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, ry, width, r2_h),
        card_dd_w,
        RowText {
            title: t.pref_auto_check_updates,
            desc: t.pref_auto_check_updates_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::AutoCheckUpdates,
        update_frequency_label(view.values.update_check_frequency),
        None,
    );
    ry += r2_h;

    // Row 3: join beta testing toggle.
    draw_row_sep(scene, pal, ui_to_phys, x, ry, width);
    draw_dropdown_row(
        scene,
        text_engine,
        view,
        pal,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, ry, width, r3_h),
        card_dd_w,
        RowText {
            title: t.pref_update_channel,
            desc: t.pref_update_channel_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::UpdateChannel,
        bool_enabled_label(view.values.include_prereleases),
        None,
    );
    ry += r3_h;

    // Row 4: post-update What's New entry (enabled only when a previous update record exists).
    draw_row_sep(scene, pal, ui_to_phys, x, ry, width);
    let row4_rect = RectF::new(x, ry, width, r4_h);
    draw_row_text_block(
        scene,
        text_engine,
        pal,
        ui_to_phys,
        row4_rect,
        RowText {
            title: t.pref_whats_new,
            desc: &whats_new_desc,
            restart_badge: false,
            restart_pending: false,
        },
        wn_desc_max_w,
    );
    let wn_brect = RectF::new(
        row4_rect.right() - CARD_PAD_X - wn_btn_w,
        row4_rect.y + (row4_rect.height - CONTROL_H) * 0.5,
        wn_btn_w,
        CONTROL_H,
    );
    if view.update_notes_range.is_some() {
        draw_compact_button(
            scene,
            text_engine,
            pal,
            layout,
            ui_to_phys,
            wn_brect,
            SettingsButtonKind::OpenWhatsNew,
            t.btn_view_whats_new,
            false,
            view.hovered_button,
            Some(layout.body_rect),
        );
    } else {
        let rr = RoundedRect::from_rect(to_kurbo_rect(wn_brect), RADIUS_CONTROL);
        scene.fill(Fill::NonZero, ui_to_phys, pal.bg_control, None, &rr);
        let style = TextStyle::new(FONT_CONTROL, WEIGHT_REGULAR, pal.text_muted);
        let (ltw, lth) = text_engine.measure_styled_text(t.btn_view_whats_new, style, None);
        text_engine.draw_styled_text(
            scene,
            t.btn_view_whats_new,
            PointF::new(
                wn_brect.x + (wn_brect.width - ltw) * 0.5,
                wn_brect.y + (wn_brect.height - lth) * 0.5,
            ),
            style,
            None,
            ui_to_phys,
        );
    }
    row4_rect.bottom()
}

#[allow(clippy::too_many_arguments)]
fn draw_optional_components_card(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    pal: &Palette,
    layout: &mut SettingsLayout,
    ui_to_phys: Affine,
    x: f32,
    y: f32,
    width: f32,
) -> f32 {
    let t = i18n::t();

    if view.optional_components.is_empty() {
        let desc_max_w = (width - CARD_PAD_X * 2.0).max(120.0);
        let row_h = measure_row_text_h(text_engine, t.comp_empty_desc, desc_max_w);
        let card_y = draw_section_card(
            scene,
            text_engine,
            pal,
            ui_to_phys,
            x,
            y,
            width,
            t.sec_optional_components,
            row_h,
        );
        draw_row_text_block(
            scene,
            text_engine,
            pal,
            ui_to_phys,
            RectF::new(x, card_y, width, row_h),
            RowText {
                title: t.comp_empty_title,
                desc: t.comp_empty_desc,
                restart_badge: false,
                restart_pending: false,
            },
            desc_max_w,
        );
        return card_y + row_h;
    }

    struct RowSpec<'a> {
        title: &'a str,
        desc: String,
        is_error: bool,
        requires_restart: bool,
        progress: Option<f32>,
        action_kind: Option<SettingsButtonKind>,
        action_label: &'a str,
        action_primary: bool,
        btn_w: f32,
        desc_max_w: f32,
        row_h: f32,
    }

    let btn_style = TextStyle::new(FONT_CONTROL, WEIGHT_MEDIUM, pal.text_control);
    let mut rows: Vec<RowSpec<'_>> = Vec::with_capacity(view.optional_components.len());
    let mut total_h = 0.0f32;

    for (idx, item) in view.optional_components.iter().enumerate() {
        let desc = item.descriptor;
        let size_label = format_bytes(desc.estimated_size_bytes);
        let mut is_error = false;
        let mut progress = None;
        let (status_line, action_kind, action_label, action_primary) = match item.status {
            ComponentStatus::Unknown => (
                format!("{} · {}", desc.purpose_text(), t.comp_status_unknown),
                Some(SettingsButtonKind::InstallComponent(idx)),
                t.comp_btn_download,
                false,
            ),
            ComponentStatus::NotInstalled => (
                format!(
                    "{} · {}",
                    desc.purpose_text(),
                    i18n::fill(t.comp_status_not_installed, &[&size_label])
                ),
                Some(SettingsButtonKind::InstallComponent(idx)),
                t.comp_btn_download,
                true,
            ),
            ComponentStatus::Installed => (
                format!("{} · {}", desc.purpose_text(), t.comp_status_installed),
                None,
                t.comp_btn_installed,
                false,
            ),
            ComponentStatus::Installing {
                downloaded_bytes,
                total_bytes,
            } => {
                let text = if *total_bytes > 0 {
                    let frac = (*downloaded_bytes as f32 / *total_bytes as f32).clamp(0.0, 1.0);
                    let pct = (frac * 100.0).round() as u32;
                    progress = Some(frac);
                    let dl = format_bytes(*downloaded_bytes);
                    let tot = format_bytes(*total_bytes);
                    i18n::fill(t.comp_status_downloading, &[&pct, &dl, &tot])
                } else {
                    progress = Some(0.2);
                    let dl = format_bytes(*downloaded_bytes);
                    i18n::fill(t.comp_status_downloading_unknown, &[&dl])
                };
                (
                    text,
                    Some(SettingsButtonKind::CancelComponent(idx)),
                    t.btn_cancel_update,
                    false,
                )
            }
            ComponentStatus::Failed { reason } => {
                is_error = true;
                (
                    i18n::fill(t.comp_status_failed, &[reason]),
                    Some(SettingsButtonKind::InstallComponent(idx)),
                    t.comp_btn_download,
                    false,
                )
            }
        };

        let (tw, _) = text_engine.measure_styled_text(action_label, btn_style, None);
        let btn_w = (tw + 20.0).max(68.0);
        let desc_max_w = (width - CARD_PAD_X * 2.0 - btn_w - 16.0).max(110.0);
        let extra_progress_h = if progress.is_some() { 11.0 } else { 0.0 };
        let row_h = measure_row_text_h(text_engine, &status_line, desc_max_w) + extra_progress_h;
        total_h += row_h;

        rows.push(RowSpec {
            title: desc.display_name(),
            desc: status_line,
            is_error,
            requires_restart: desc.requires_restart,
            progress,
            action_kind,
            action_label,
            action_primary,
            btn_w,
            desc_max_w,
            row_h,
        });
    }

    let card_y = draw_section_card(
        scene,
        text_engine,
        pal,
        ui_to_phys,
        x,
        y,
        width,
        t.sec_optional_components,
        total_h,
    );

    let mut ry = card_y;
    for (idx, spec) in rows.into_iter().enumerate() {
        if idx > 0 {
            draw_row_sep(scene, pal, ui_to_phys, x, ry, width);
        }
        let row_rect = RectF::new(x, ry, width, spec.row_h);
        let title_style = TextStyle::new(FONT_ROW_TITLE, WEIGHT_REGULAR, pal.text_primary);
        let desc_color = if spec.is_error {
            pal.text_status_err
        } else {
            pal.text_muted
        };
        let desc_style = TextStyle::new(FONT_ROW_DESC, WEIGHT_REGULAR, desc_color);
        let (tw, title_h) = text_engine.measure_styled_text(spec.title, title_style, None);
        let (_, desc_h) =
            text_engine.measure_styled_text(&spec.desc, desc_style, Some(spec.desc_max_w));
        let extra_progress_h = if spec.progress.is_some() { 11.0 } else { 0.0 };
        let gap = 2.5f32;
        let block_h = title_h + gap + desc_h + extra_progress_h;
        let title_x = row_rect.x + CARD_PAD_X;
        let title_y = row_rect.y + (row_rect.height - block_h) * 0.5;

        text_engine.draw_styled_text(
            scene,
            spec.title,
            PointF::new(title_x, title_y),
            title_style,
            None,
            ui_to_phys,
        );

        if spec.requires_restart {
            let badge_text = t.badge_restart_needed;
            let badge_style = TextStyle::new(FONT_BADGE, WEIGHT_MEDIUM, pal.badge_fg);
            let (bw, bh) = text_engine.measure_styled_text(badge_text, badge_style, None);
            let badge_h = 16.0f32;
            let badge_w = bw + 10.0;
            let badge_rect = RectF::new(
                title_x + tw + 8.0,
                title_y + (title_h - badge_h) * 0.5,
                badge_w,
                badge_h,
            );
            let brr = RoundedRect::from_rect(to_kurbo_rect(badge_rect), RADIUS_BADGE);
            scene.fill(Fill::NonZero, ui_to_phys, pal.badge_bg, None, &brr);
            text_engine.draw_styled_text(
                scene,
                badge_text,
                PointF::new(badge_rect.x + 5.0, badge_rect.y + (badge_h - bh) * 0.5),
                badge_style,
                None,
                ui_to_phys,
            );
        }

        let desc_y = title_y + title_h + gap;
        text_engine.draw_styled_text(
            scene,
            &spec.desc,
            PointF::new(title_x, desc_y),
            desc_style,
            Some(spec.desc_max_w),
            ui_to_phys,
        );

        if let Some(frac) = spec.progress {
            let bar_y = desc_y + desc_h + 6.0;
            let bar_w = spec.desc_max_w.min(280.0);
            let bar_h = 4.0f32;
            let track = RoundedRect::new(
                f64::from(title_x),
                f64::from(bar_y),
                f64::from(title_x + bar_w),
                f64::from(bar_y + bar_h),
                2.0,
            );
            scene.fill(Fill::NonZero, ui_to_phys, pal.bg_control, None, &track);
            let fill_w = (bar_w * frac.clamp(0.0, 1.0)).max(bar_h);
            let fill_rr = RoundedRect::new(
                f64::from(title_x),
                f64::from(bar_y),
                f64::from(title_x + fill_w.min(bar_w)),
                f64::from(bar_y + bar_h),
                2.0,
            );
            scene.fill(Fill::NonZero, ui_to_phys, pal.accent_fill, None, &fill_rr);
        }

        let brect = RectF::new(
            row_rect.right() - CARD_PAD_X - spec.btn_w,
            row_rect.y + (row_rect.height - CONTROL_H) * 0.5,
            spec.btn_w,
            CONTROL_H,
        );
        if let Some(kind) = spec.action_kind {
            draw_compact_button(
                scene,
                text_engine,
                pal,
                layout,
                ui_to_phys,
                brect,
                kind,
                spec.action_label,
                spec.action_primary,
                view.hovered_button,
                Some(layout.body_rect),
            );
        } else {
            let rr = RoundedRect::from_rect(to_kurbo_rect(brect), RADIUS_CONTROL);
            scene.fill(Fill::NonZero, ui_to_phys, pal.bg_control, None, &rr);
            let style = TextStyle::new(FONT_CONTROL, WEIGHT_REGULAR, pal.text_muted);
            let (ltw, lth) = text_engine.measure_styled_text(spec.action_label, style, None);
            text_engine.draw_styled_text(
                scene,
                spec.action_label,
                PointF::new(
                    brect.x + (brect.width - ltw) * 0.5,
                    brect.y + (brect.height - lth) * 0.5,
                ),
                style,
                None,
                ui_to_phys,
            );
        }

        ry += spec.row_h;
    }

    ry
}

#[allow(clippy::too_many_arguments)]
fn draw_choice_card(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    pal: &Palette,
    layout: &mut SettingsLayout,
    triggers: &mut Vec<(DropdownId, RectF)>,
    ui_to_phys: Affine,
    x: f32,
    y: f32,
    width: f32,
    section: &str,
    rows: &[(DropdownId, &str, &str)],
) -> f32 {
    let ids: Vec<_> = rows.iter().map(|r| r.0).collect();
    let dd_w = card_dropdown_width(text_engine, &ids, &view.values);
    let control_width = |id: DropdownId| {
        if matches!(id, DropdownId::WindowSnap | DropdownId::ShowCaptureCursor) {
            36.
        } else {
            dd_w
        }
    };
    let heights: Vec<_> = rows
        .iter()
        .map(|r| measure_dropdown_row_h(text_engine, r.2, width, control_width(r.0)))
        .collect();
    let mut top = draw_section_card(
        scene,
        text_engine,
        pal,
        ui_to_phys,
        x,
        y,
        width,
        section,
        heights.iter().sum(),
    );
    for (i, (&(id, title, desc), height)) in rows.iter().zip(heights).enumerate() {
        if i != 0 {
            draw_row_sep(scene, pal, ui_to_phys, x, top, width);
        }
        let label = build_dropdown_options(id, &view.values)
            .into_iter()
            .find(|o| o.selected)
            .map(|o| o.label)
            .unwrap_or_default();
        draw_dropdown_row(
            scene,
            text_engine,
            view,
            pal,
            layout,
            triggers,
            ui_to_phys,
            RectF::new(x, top, width, height),
            control_width(id),
            RowText {
                title,
                desc,
                restart_badge: false,
                restart_pending: false,
            },
            id,
            &label,
            None,
        );
        top += height;
    }
    top
}

fn draw_capture_tab(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    pal: &Palette,
    layout: &mut SettingsLayout,
    triggers: &mut Vec<(DropdownId, RectF)>,
    ui_to_phys: Affine,
    x: f32,
    mut y: f32,
    width: f32,
) -> f32 {
    let t = i18n::t();
    y = draw_choice_card(
        scene,
        text_engine,
        view,
        pal,
        layout,
        triggers,
        ui_to_phys,
        x,
        y,
        width,
        t.capture_selection,
        &[
            (DropdownId::WindowSnap, t.window_snap, t.window_snap_desc),
            (
                DropdownId::ShowCaptureCursor,
                t.pref_show_capture_cursor,
                t.pref_show_capture_cursor_desc,
            ),
            (
                DropdownId::CaptureDelay,
                t.capture_delay,
                t.capture_delay_desc,
            ),
        ],
    ) + SECTION_GAP;

    y = draw_annotation_defaults(
        scene,
        text_engine,
        view,
        pal,
        layout,
        ui_to_phys,
        x,
        y,
        width,
    ) + SECTION_GAP;

    let fmt_lbl = view.values.color_format.label();
    let ocr_lbl = ocr_accuracy_label(view.values.ocr_accuracy);
    let card2_dd_w = card_dropdown_width(
        text_engine,
        &[
            DropdownId::ColorFormat,
            #[cfg(not(windows))]
            DropdownId::OcrAccuracy,
        ],
        &view.values,
    );
    let r3_h = measure_dropdown_row_h(text_engine, t.pref_color_format_desc, width, card2_dd_w);
    let r4_h = if cfg!(windows) {
        0.0
    } else {
        measure_dropdown_row_h(text_engine, t.pref_ocr_accuracy_desc, width, card2_dd_w)
    };

    let card2_y = draw_section_card(
        scene,
        text_engine,
        pal,
        ui_to_phys,
        x,
        y,
        width,
        if cfg!(windows) {
            t.sec_picker_ocr_generic
        } else {
            t.sec_picker_ocr
        },
        r3_h + r4_h,
    );

    draw_dropdown_row(
        scene,
        text_engine,
        view,
        pal,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, card2_y, width, r3_h),
        card2_dd_w,
        RowText {
            title: t.pref_color_format,
            desc: t.pref_color_format_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::ColorFormat,
        fmt_lbl,
        None,
    );
    if !cfg!(windows) {
        draw_row_sep(scene, pal, ui_to_phys, x, card2_y + r3_h, width);

        draw_dropdown_row(
            scene,
            text_engine,
            view,
            pal,
            layout,
            triggers,
            ui_to_phys,
            RectF::new(x, card2_y + r3_h, width, r4_h),
            card2_dd_w,
            RowText {
                title: t.pref_ocr_accuracy,
                desc: t.pref_ocr_accuracy_desc,
                restart_badge: false,
                restart_pending: false,
            },
            DropdownId::OcrAccuracy,
            ocr_lbl,
            None,
        );
    }
    y = card2_y + r3_h + r4_h + SECTION_GAP;

    let scroll_mode_lbl = scroll_rate_mode_label(view.values.scroll_capture_rate_mode);
    let scroll_speed_lbl = scroll_speed_label(view.values.scroll_capture_speed);
    let scroll_quality_lbl = scroll_quality_label(view.values.scroll_capture_quality);
    let card3_dd_w = card_dropdown_width(
        text_engine,
        &[
            DropdownId::ScrollCaptureRateMode,
            DropdownId::ScrollCaptureSpeed,
            DropdownId::ScrollCaptureQuality,
        ],
        &view.values,
    );
    let r5_h = measure_dropdown_row_h(text_engine, t.pref_scroll_rate_mode_desc, width, card3_dd_w);
    let r6_h = measure_dropdown_row_h(text_engine, t.pref_scroll_speed_desc, width, card3_dd_w);
    let r6b_h = measure_dropdown_row_h(text_engine, t.pref_scroll_quality_desc, width, card3_dd_w);

    let card3_y = draw_section_card(
        scene,
        text_engine,
        pal,
        ui_to_phys,
        x,
        y,
        width,
        t.sec_scroll_capture,
        r5_h + r6_h + r6b_h,
    );

    draw_dropdown_row(
        scene,
        text_engine,
        view,
        pal,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, card3_y, width, r5_h),
        card3_dd_w,
        RowText {
            title: t.pref_scroll_rate_mode,
            desc: t.pref_scroll_rate_mode_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::ScrollCaptureRateMode,
        scroll_mode_lbl,
        None,
    );
    draw_row_sep(scene, pal, ui_to_phys, x, card3_y + r5_h, width);

    draw_dropdown_row(
        scene,
        text_engine,
        view,
        pal,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, card3_y + r5_h, width, r6_h),
        card3_dd_w,
        RowText {
            title: t.pref_scroll_speed,
            desc: t.pref_scroll_speed_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::ScrollCaptureSpeed,
        scroll_speed_lbl,
        None,
    );
    draw_row_sep(scene, pal, ui_to_phys, x, card3_y + r5_h + r6_h, width);

    draw_dropdown_row(
        scene,
        text_engine,
        view,
        pal,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, card3_y + r5_h + r6_h, width, r6b_h),
        card3_dd_w,
        RowText {
            title: t.pref_scroll_quality,
            desc: t.pref_scroll_quality_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::ScrollCaptureQuality,
        scroll_quality_lbl,
        None,
    );

    y = card3_y + r5_h + r6_h + r6b_h + SECTION_GAP;

    let export_fmt_lbl = screenshot_format_label(view.values.screenshot_format);
    let jpeg_enabled = view.values.screenshot_format == ScreenshotFormat::Jpeg;
    let jpeg_quality_lbl = jpeg_quality_label(view.values.jpeg_quality);
    let card4_dd_w = card_dropdown_width(
        text_engine,
        &[DropdownId::ScreenshotFormat, DropdownId::JpegQuality],
        &view.values,
    );
    let r7_h = measure_dropdown_row_h(
        text_engine,
        t.pref_screenshot_format_desc,
        width,
        card4_dd_w,
    );
    let r8_h = measure_dropdown_row_h(text_engine, t.pref_jpeg_quality_desc, width, card4_dd_w);
    let card4_y = draw_section_card(
        scene,
        text_engine,
        pal,
        ui_to_phys,
        x,
        y,
        width,
        t.sec_screenshot_export,
        r7_h + r8_h,
    );

    draw_dropdown_row(
        scene,
        text_engine,
        view,
        pal,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, card4_y, width, r7_h),
        card4_dd_w,
        RowText {
            title: t.pref_screenshot_format,
            desc: t.pref_screenshot_format_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::ScreenshotFormat,
        export_fmt_lbl,
        None,
    );
    draw_row_sep(scene, pal, ui_to_phys, x, card4_y + r7_h, width);

    draw_dropdown_row_with_enabled(
        scene,
        text_engine,
        view,
        pal,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, card4_y + r7_h, width, r8_h),
        card4_dd_w,
        RowText {
            title: t.pref_jpeg_quality,
            desc: t.pref_jpeg_quality_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::JpegQuality,
        &jpeg_quality_lbl,
        None,
        jpeg_enabled,
    );
    y = card4_y + r7_h + r8_h + SECTION_GAP;
    y = draw_destination_link(
        scene,
        text_engine,
        view,
        pal,
        layout,
        ui_to_phys,
        x,
        y,
        width,
        t.capture_manual_path,
        view.values.save_dir_display,
        t.capture_path_hint,
        SettingsButtonKind::ShowFolders,
    ) + SECTION_GAP;

    draw_auto_save_card(
        scene,
        text_engine,
        view,
        pal,
        layout,
        triggers,
        ui_to_phys,
        x,
        y,
        width,
    )
}

#[allow(clippy::too_many_arguments)]
fn draw_auto_save_card(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    pal: &Palette,
    layout: &mut SettingsLayout,
    triggers: &mut Vec<(DropdownId, RectF)>,
    ui_to_phys: Affine,
    x: f32,
    y: f32,
    width: f32,
) -> f32 {
    let t = i18n::t();
    let v = &view.values;
    let card_dd_w = card_dropdown_width(
        text_engine,
        &[
            DropdownId::AutoSaveEnabled,
            DropdownId::AutoSaveRetention,
            DropdownId::AutoSaveCleanupMode,
        ],
        v,
    );
    let r1_h = measure_dropdown_row_h(text_engine, t.pref_auto_save_enabled_desc, width, 54.0);
    let r2_h = measure_directory_row_h(text_engine, v.auto_save_dir_display, width, t.btn_open);
    let r3_h = measure_dropdown_row_h(
        text_engine,
        t.pref_auto_save_retention_desc,
        width,
        card_dd_w,
    );
    let r4_h = measure_dropdown_row_h(
        text_engine,
        t.pref_auto_save_cleanup_mode_desc,
        width,
        card_dd_w,
    );

    let cleanup_desc = match &v.auto_save_summary {
        None => t.auto_save_summary_error.to_string(),
        Some(summary) if summary.total_files == 0 => t.auto_save_summary_empty.to_string(),
        Some(summary) if summary.expired_files > 0 => {
            let size = format_bytes(summary.total_bytes);
            i18n::fill(
                t.auto_save_summary_with_expired,
                &[&summary.total_files, &size, &summary.expired_files],
            )
        }
        Some(summary) => {
            let size = format_bytes(summary.total_bytes);
            i18n::fill(t.auto_save_summary_clean, &[&summary.total_files, &size])
        }
    };
    let btn_style = TextStyle::new(FONT_CONTROL, WEIGHT_REGULAR, pal.text_control);
    let (ew, _) = text_engine.measure_styled_text(t.btn_clean_expired, btn_style, None);
    let (aw, _) = text_engine.measure_styled_text(t.btn_clean_all, btn_style, None);
    let exp_btn_w = (ew + 18.0).max(68.0);
    let all_btn_w = (aw + 18.0).max(68.0);
    let cleanup_desc_max_w = (width - CARD_PAD_X * 2.0 - exp_btn_w - all_btn_w - 22.0).max(96.0);
    let r5_h = measure_row_text_h(text_engine, &cleanup_desc, cleanup_desc_max_w);

    let card_h = r1_h + r2_h + r3_h + r4_h + r5_h;
    let card_y = draw_section_card(
        scene,
        text_engine,
        pal,
        ui_to_phys,
        x,
        y,
        width,
        t.sec_auto_save,
        card_h,
    );

    let mut ry = card_y;
    draw_dropdown_row(
        scene,
        text_engine,
        view,
        pal,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, ry, width, r1_h),
        54.0,
        RowText {
            title: t.pref_auto_save_enabled,
            desc: t.pref_auto_save_enabled_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::AutoSaveEnabled,
        bool_enabled_label(v.auto_save_enabled),
        None,
    );
    ry += r1_h;
    draw_row_sep(scene, pal, ui_to_phys, x, ry, width);

    draw_directory_row(
        scene,
        text_engine,
        view,
        pal,
        layout,
        ui_to_phys,
        RectF::new(x, ry, width, r2_h),
        t.pref_auto_save_dir,
        v.auto_save_dir_display,
        DirectoryTarget::AutoSaveDir,
        t.btn_open,
    );
    ry += r2_h;
    draw_row_sep(scene, pal, ui_to_phys, x, ry, width);

    draw_dropdown_row(
        scene,
        text_engine,
        view,
        pal,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, ry, width, r3_h),
        card_dd_w,
        RowText {
            title: t.pref_auto_save_retention,
            desc: t.pref_auto_save_retention_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::AutoSaveRetention,
        auto_save_retention_label(v.auto_save_retention),
        None,
    );
    ry += r3_h;
    draw_row_sep(scene, pal, ui_to_phys, x, ry, width);

    let cleanup_mode_enabled = v.auto_save_retention.sanitized() != AutoSaveRetention::Forever;
    draw_dropdown_row_with_enabled(
        scene,
        text_engine,
        view,
        pal,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, ry, width, r4_h),
        card_dd_w,
        RowText {
            title: t.pref_auto_save_cleanup_mode,
            desc: t.pref_auto_save_cleanup_mode_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::AutoSaveCleanupMode,
        auto_save_cleanup_mode_label(v.auto_save_cleanup_mode),
        None,
        cleanup_mode_enabled,
    );
    ry += r4_h;
    draw_row_sep(scene, pal, ui_to_phys, x, ry, width);

    // Row 5: summary & manual cleanup actions ("Clean Expired" + "Clear All").
    let row5_rect = RectF::new(x, ry, width, r5_h);
    let mut row5_pal = *pal;
    if v.auto_save_summary.is_none() {
        row5_pal.text_muted = pal.text_status_err;
    }
    draw_row_text_block(
        scene,
        text_engine,
        &row5_pal,
        ui_to_phys,
        row5_rect,
        RowText {
            title: t.pref_auto_save_cleanup_actions,
            desc: &cleanup_desc,
            restart_badge: false,
            restart_pending: false,
        },
        cleanup_desc_max_w,
    );
    let btn_y = row5_rect.y + (row5_rect.height - CONTROL_H) * 0.5;
    let all_rect = RectF::new(
        row5_rect.right() - CARD_PAD_X - all_btn_w,
        btn_y,
        all_btn_w,
        CONTROL_H,
    );
    let exp_rect = RectF::new(all_rect.x - exp_btn_w - 6.0, btn_y, exp_btn_w, CONTROL_H);

    if cleanup_mode_enabled {
        draw_compact_button(
            scene,
            text_engine,
            pal,
            layout,
            ui_to_phys,
            exp_rect,
            SettingsButtonKind::CleanExpiredAutoSaves,
            t.btn_clean_expired,
            false,
            view.hovered_button,
            Some(layout.body_rect),
        );
    } else {
        let rr = RoundedRect::from_rect(to_kurbo_rect(exp_rect), RADIUS_CONTROL);
        scene.fill(Fill::NonZero, ui_to_phys, pal.bg_control, None, &rr);
        let style = TextStyle::new(FONT_CONTROL, WEIGHT_REGULAR, pal.text_muted);
        let (ltw, lth) = text_engine.measure_styled_text(t.btn_clean_expired, style, None);
        text_engine.draw_styled_text(
            scene,
            t.btn_clean_expired,
            PointF::new(
                exp_rect.x + (exp_rect.width - ltw) * 0.5,
                exp_rect.y + (exp_rect.height - lth) * 0.5,
            ),
            style,
            None,
            ui_to_phys,
        );
    }
    draw_compact_button(
        scene,
        text_engine,
        pal,
        layout,
        ui_to_phys,
        all_rect,
        SettingsButtonKind::CleanAllAutoSaves,
        t.btn_clean_all,
        false,
        view.hovered_button,
        Some(layout.body_rect),
    );

    card_y + card_h
}

#[allow(clippy::too_many_arguments)]
fn draw_recording_tab(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    pal: &Palette,
    layout: &mut SettingsLayout,
    triggers: &mut Vec<(DropdownId, RectF)>,
    ui_to_phys: Affine,
    x: f32,
    mut y: f32,
    width: f32,
) -> f32 {
    let t = i18n::t();
    y = draw_choice_card(
        scene,
        text_engine,
        view,
        pal,
        layout,
        triggers,
        ui_to_phys,
        x,
        y,
        width,
        t.delay_title,
        &[(DropdownId::RecordDelay, t.record_delay, t.record_delay_desc)],
    ) + SECTION_GAP;

    let dir1_h =
        measure_directory_row_h(text_engine, view.values.save_dir_display, width, t.btn_open);
    let dir2_h = measure_directory_row_h(
        text_engine,
        view.values.recording_dir_display,
        width,
        t.btn_open,
    );
    let card1_y = draw_section_card(
        scene,
        text_engine,
        pal,
        ui_to_phys,
        x,
        y,
        width,
        t.sec_output_dirs,
        dir1_h + dir2_h,
    );
    if view.values.navigation.target == Some(Destination::Folders) {
        layout.target_rect = Some(RectF::new(x, card1_y, width, dir1_h + dir2_h));
    }

    draw_directory_row(
        scene,
        text_engine,
        view,
        pal,
        layout,
        ui_to_phys,
        RectF::new(x, card1_y, width, dir1_h),
        t.pref_save_dir,
        view.values.save_dir_display,
        DirectoryTarget::SaveScreenshot,
        t.btn_open,
    );
    draw_row_sep(scene, pal, ui_to_phys, x, card1_y + dir1_h, width);

    draw_directory_row(
        scene,
        text_engine,
        view,
        pal,
        layout,
        ui_to_phys,
        RectF::new(x, card1_y + dir1_h, width, dir2_h),
        t.pref_recording_dir,
        view.values.recording_dir_display,
        DirectoryTarget::SaveRecording,
        t.btn_open,
    );

    y = card1_y + dir1_h + dir2_h + SECTION_GAP;

    let rec_fmt = recording_format_label(view.values.default_recording_format);
    let v = &view.values;
    let size = v.mp4.resolution.size(v.preview_size);
    let rate = v.mp4.quality.bitrate(size, v.mp4_fps);
    let rate_desc = if rate == 0 {
        t.pref_mp4_auto.to_owned()
    } else {
        format!("≈ {:.1} Mbps", rate as f64 / 1e6)
    };
    let buffer_desc = format!("{} × {} · {}", size.0, size.1, t.pref_mp4_buffer);
    let rows = [
        (
            DropdownId::Mp4Resolution,
            t.pref_mp4_resolution,
            buffer_desc.as_str(),
        ),
        (
            DropdownId::Mp4Quality,
            t.pref_mp4_quality,
            rate_desc.as_str(),
        ),
        (
            DropdownId::Mp4Codec,
            t.pref_mp4_codec,
            t.pref_mp4_codec_desc,
        ),
        (DropdownId::Mp4Fps, t.pref_mp4_fps, t.pref_mp4_fps_desc),
    ];
    let gif_lbl = format!("{} FPS", view.values.gif_fps);
    let sys_lbl = bool_enabled_label(view.values.capture_system_audio);
    let mic_lbl = bool_enabled_label(view.values.capture_microphone);
    let copy_rec_lbl = bool_enabled_label(view.values.copy_recording_to_clipboard);

    let card2_dd_w = card_dropdown_width(
        text_engine,
        &[
            DropdownId::DefaultRecordingFormat,
            DropdownId::Mp4Resolution,
            DropdownId::Mp4Quality,
            DropdownId::Mp4Codec,
            DropdownId::Mp4Fps,
            DropdownId::GifFps,
            DropdownId::SystemAudio,
            DropdownId::Microphone,
            DropdownId::CopyRecordingToClipboard,
        ],
        &view.values,
    );

    let r1_h = measure_dropdown_row_h(text_engine, t.pref_rec_format_desc, width, card2_dd_w);
    let rows = rows.map(|(id, title, desc)| {
        (
            id,
            title,
            desc,
            measure_dropdown_row_h(text_engine, desc, width, card2_dd_w),
        )
    });
    let r2_h = rows.iter().map(|row| row.3).sum::<f32>();
    let r3_h = measure_dropdown_row_h(text_engine, t.pref_gif_fps_desc, width, card2_dd_w);
    let r4_h = measure_dropdown_row_h(text_engine, t.pref_sys_audio_desc, width, card2_dd_w);
    let r5_h = measure_dropdown_row_h(text_engine, t.pref_mic_audio_desc, width, card2_dd_w);
    let r6_h = measure_dropdown_row_h(
        text_engine,
        t.pref_rec_copy_clipboard_desc,
        width,
        card2_dd_w,
    );
    let card2_h = r1_h + r2_h + r3_h + r4_h + r5_h + r6_h;

    let card2_y = draw_section_card(
        scene,
        text_engine,
        pal,
        ui_to_phys,
        x,
        y,
        width,
        t.sec_recording_params,
        card2_h,
    );

    let mut ry = card2_y;
    draw_dropdown_row(
        scene,
        text_engine,
        view,
        pal,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, ry, width, r1_h),
        card2_dd_w,
        RowText {
            title: t.pref_rec_format,
            desc: t.pref_rec_format_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::DefaultRecordingFormat,
        rec_fmt,
        None,
    );
    ry += r1_h;
    draw_row_sep(scene, pal, ui_to_phys, x, ry, width);

    for (id, title, desc, height) in rows {
        let label = build_dropdown_options(id, v)
            .into_iter()
            .find(|opt| opt.selected)
            .map(|opt| opt.label)
            .unwrap_or_else(|| format!("{} FPS", v.mp4_fps));
        draw_dropdown_row(
            scene,
            text_engine,
            view,
            pal,
            layout,
            triggers,
            ui_to_phys,
            RectF::new(x, ry, width, height),
            card2_dd_w,
            RowText {
                title,
                desc,
                restart_badge: false,
                restart_pending: false,
            },
            id,
            &label,
            None,
        );
        ry += height;
        draw_row_sep(scene, pal, ui_to_phys, x, ry, width);
    }
    draw_dropdown_row(
        scene,
        text_engine,
        view,
        pal,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, ry, width, r3_h),
        card2_dd_w,
        RowText {
            title: t.pref_gif_fps,
            desc: t.pref_gif_fps_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::GifFps,
        &gif_lbl,
        None,
    );
    ry += r3_h;
    draw_row_sep(scene, pal, ui_to_phys, x, ry, width);

    draw_dropdown_row(
        scene,
        text_engine,
        view,
        pal,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, ry, width, r4_h),
        card2_dd_w,
        RowText {
            title: t.pref_sys_audio,
            desc: t.pref_sys_audio_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::SystemAudio,
        sys_lbl,
        None,
    );
    ry += r4_h;
    draw_row_sep(scene, pal, ui_to_phys, x, ry, width);

    draw_dropdown_row(
        scene,
        text_engine,
        view,
        pal,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, ry, width, r5_h),
        card2_dd_w,
        RowText {
            title: t.pref_mic_audio,
            desc: t.pref_mic_audio_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::Microphone,
        mic_lbl,
        None,
    );
    ry += r5_h;
    draw_row_sep(scene, pal, ui_to_phys, x, ry, width);

    draw_dropdown_row(
        scene,
        text_engine,
        view,
        pal,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, ry, width, r6_h),
        card2_dd_w,
        RowText {
            title: t.pref_rec_copy_clipboard,
            desc: t.pref_rec_copy_clipboard_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::CopyRecordingToClipboard,
        copy_rec_lbl,
        None,
    );

    card2_y + card2_h
}

#[allow(clippy::too_many_arguments)]
fn draw_shortcuts_tab(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    pal: &Palette,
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
        pal,
        layout,
        ui_to_phys,
        x,
        y,
        width,
        t.settings_global_section,
        &ShortcutSlot::GLOBAL_SLOTS,
    );

    y += 16.0;
    y = draw_slot_section(
        scene,
        text_engine,
        view,
        pal,
        layout,
        ui_to_phys,
        x,
        y,
        width,
        t.settings_capture_section,
        &ShortcutSlot::CAPTURE_ACTION_SLOTS,
    );

    y += 16.0;
    y = draw_slot_section(
        scene,
        text_engine,
        view,
        pal,
        layout,
        ui_to_phys,
        x,
        y,
        width,
        t.settings_local_section,
        &ShortcutSlot::PIN_ACTIONS,
    );

    draw_slot_section(
        scene,
        text_engine,
        view,
        pal,
        layout,
        ui_to_phys,
        x,
        y + 16.0,
        width,
        t.settings_picker_section,
        &[ShortcutSlot::LocalCopyColor],
    )
}

#[allow(clippy::too_many_arguments)]
fn draw_logs_tab(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    pal: &Palette,
    layout: &mut SettingsLayout,
    triggers: &mut Vec<(DropdownId, RectF)>,
    ui_to_phys: Affine,
    x: f32,
    mut y: f32,
    width: f32,
    body_bottom: f32,
) -> f32 {
    let t = i18n::t();

    let lvl_lbl = log_level_label(view.values.log_level);
    let file_lbl = if view.values.log_file_enabled {
        t.opt_log_file_on
    } else {
        t.opt_log_file_off
    };
    let size_lbl = log_size_label(view.values.log_max_file_size_kb);

    let card1_dd_w = card_dropdown_width(
        text_engine,
        &[
            DropdownId::LogLevel,
            DropdownId::LogToFile,
            DropdownId::LogMaxFileSize,
            DropdownId::LogRetention,
        ],
        &view.values,
    );

    let r1_h = measure_dropdown_row_h(text_engine, t.pref_log_level_desc, width, card1_dd_w);
    let r2_h = measure_dropdown_row_h(text_engine, t.pref_log_file_desc, width, card1_dd_w);
    let r3_h = measure_dropdown_row_h(text_engine, t.pref_log_max_kb_desc, width, card1_dd_w);
    let r4_h = measure_directory_row_h(
        text_engine,
        view.values.log_dir_display,
        width,
        t.btn_open_log,
    );
    let retention_h =
        measure_dropdown_row_h(text_engine, t.pref_log_retention_desc, width, card1_dd_w);
    let card1_h = r1_h + r2_h + r3_h + r4_h + retention_h;

    let card1_y = draw_section_card(
        scene,
        text_engine,
        pal,
        ui_to_phys,
        x,
        y,
        width,
        t.sec_log_config,
        card1_h,
    );

    let mut ry = card1_y;
    draw_dropdown_row(
        scene,
        text_engine,
        view,
        pal,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, ry, width, r1_h),
        card1_dd_w,
        RowText {
            title: t.pref_log_level,
            desc: t.pref_log_level_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::LogLevel,
        lvl_lbl,
        None,
    );
    ry += r1_h;
    draw_row_sep(scene, pal, ui_to_phys, x, ry, width);

    draw_dropdown_row(
        scene,
        text_engine,
        view,
        pal,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, ry, width, r2_h),
        card1_dd_w,
        RowText {
            title: t.pref_log_file,
            desc: t.pref_log_file_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::LogToFile,
        file_lbl,
        None,
    );
    ry += r2_h;
    draw_row_sep(scene, pal, ui_to_phys, x, ry, width);

    draw_dropdown_row(
        scene,
        text_engine,
        view,
        pal,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, ry, width, r3_h),
        card1_dd_w,
        RowText {
            title: t.pref_log_max_kb,
            desc: t.pref_log_max_kb_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::LogMaxFileSize,
        &size_lbl,
        None,
    );
    ry += r3_h;
    draw_row_sep(scene, pal, ui_to_phys, x, ry, width);

    draw_dropdown_row(
        scene,
        text_engine,
        view,
        pal,
        layout,
        triggers,
        ui_to_phys,
        RectF::new(x, ry, width, retention_h),
        card1_dd_w,
        RowText {
            title: t.pref_log_retention,
            desc: t.pref_log_retention_desc,
            restart_badge: false,
            restart_pending: false,
        },
        DropdownId::LogRetention,
        &retention_label(view.values.retention_days),
        None,
    );
    ry += retention_h;
    draw_row_sep(scene, pal, ui_to_phys, x, ry, width);

    draw_directory_row(
        scene,
        text_engine,
        view,
        pal,
        layout,
        ui_to_phys,
        RectF::new(x, ry, width, r4_h),
        t.pref_log_dir,
        view.values.log_dir_display,
        DirectoryTarget::LogDir,
        t.btn_open_log,
    );

    y = card1_y + card1_h + 16.0;

    let usage = i18n::fill(t.log_usage, &[&usage_label(view.values.log_bytes)]);
    draw_section_heading(scene, text_engine, pal, ui_to_phys, x, y + 3.0, &usage);
    let refresh = SettingsButtonKind::RefreshLogs;
    draw_compact_button(
        scene,
        text_engine,
        pal,
        layout,
        ui_to_phys,
        RectF::new(x + width - 76.0, y - 1.0, 76.0, SMALL_BTN_H),
        refresh,
        t.btn_refresh_logs,
        false,
        view.hovered_button,
        Some(layout.body_rect),
    );
    y += 32.0;

    // Header row for log viewer
    let header_title = i18n::fill(t.sec_log_viewer, &[&view.logs.len()]);
    draw_section_heading(
        scene,
        text_engine,
        pal,
        ui_to_phys,
        x,
        y + 3.0,
        &header_title,
    );

    let btn_style = TextStyle::new(11.0, WEIGHT_REGULAR, pal.text_control);
    let mut bx = x + width;
    for (kind, label) in [
        (SettingsButtonKind::ClearLogs, t.btn_clear_logs),
        (SettingsButtonKind::CopyLogs, t.btn_copy_logs),
    ] {
        let (tw, _) = text_engine.measure_styled_text(label, btn_style, None);
        let bw = (tw + 18.0).max(52.0);
        bx -= bw;
        let brect = RectF::new(bx, y - 1.0, bw, SMALL_BTN_H);
        draw_compact_button(
            scene,
            text_engine,
            pal,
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

    let box_y = y + 26.0;
    let avail_h = (body_bottom - box_y - CONTENT_PAD_Y).max(168.0);
    let box_rect = RectF::new(x, box_y, width, avail_h);
    layout.log_box_rect = Some(box_rect);

    let box_rr = RoundedRect::from_rect(to_kurbo_rect(box_rect), RADIUS_CARD);
    scene.fill(Fill::NonZero, ui_to_phys, pal.bg_log_well, None, &box_rr);
    scene.stroke(
        &Stroke::new(1.0),
        ui_to_phys,
        pal.border_card,
        None,
        &box_rr,
    );

    let ts_style = TextStyle::new(FONT_LOG, WEIGHT_REGULAR, pal.text_muted).monospaced();
    let msg_style = TextStyle::new(FONT_LOG, WEIGHT_REGULAR, pal.log_text_msg).monospaced();
    let (_, line_h) = text_engine.measure_styled_text("00:00:00", ts_style, None);
    let msg_x = box_rect.x + 114.0;
    let msg_w = (box_rect.right() - msg_x - 14.0).max(1.0);
    let (rows, total_log_h) = log_rows(text_engine, view.logs, msg_style, msg_w, line_h);
    let max_log_scroll = (total_log_h - box_rect.height).max(0.0);
    layout.log_max_scroll = max_log_scroll;
    let log_scroll = view.log_scroll_y.clamp(0.0, max_log_scroll);

    scene.push_clip_layer(Fill::NonZero, ui_to_phys, &to_kurbo_rect(box_rect));
    if view.logs.is_empty() {
        text_engine.draw_styled_text(
            scene,
            t.logs_empty,
            PointF::new(box_rect.x + CARD_PAD_X, box_rect.y + 16.0),
            TextStyle::new(FONT_CONTROL, WEIGHT_REGULAR, pal.text_muted),
            None,
            ui_to_phys,
        );
    } else {
        for (idx, (entry, row)) in view.logs.iter().rev().zip(rows).enumerate() {
            let ry = box_rect.y + (row.top - log_scroll);
            let row_h = row.height;
            let text_offset_y = row.padding;
            let Some(bounds) = row.visible_bounds(box_rect, log_scroll) else {
                continue;
            };
            scene.push_clip_layer(Fill::NonZero, ui_to_phys, &to_kurbo_rect(bounds));
            if idx % 2 == 1 {
                let zebra = Rect::new(
                    f64::from(box_rect.x + 1.0),
                    f64::from(ry),
                    f64::from(box_rect.right() - 1.0),
                    f64::from(ry + row_h),
                );
                scene.fill(Fill::NonZero, ui_to_phys, pal.bg_log_zebra, None, &zebra);
            }

            let short_ts = entry
                .timestamp
                .split_whitespace()
                .nth(1)
                .unwrap_or(&entry.timestamp);
            text_engine.draw_styled_text(
                scene,
                short_ts,
                PointF::new(box_rect.x + 12.0, ry + text_offset_y),
                ts_style,
                None,
                ui_to_phys,
            );

            let lvl_color = match entry.level {
                LogLevel::Error => pal.log_lvl_err,
                LogLevel::Warn => pal.log_lvl_warn,
                LogLevel::Info => pal.log_lvl_info,
                LogLevel::Debug | LogLevel::Off => pal.log_lvl_debug,
            };
            let lvl_style = TextStyle::new(FONT_LOG, WEIGHT_MEDIUM, lvl_color).monospaced();
            text_engine.draw_styled_text(
                scene,
                entry.level.short_badge(),
                PointF::new(box_rect.x + 72.0, ry + text_offset_y),
                lvl_style,
                None,
                ui_to_phys,
            );

            let message_bounds = RectF::new(msg_x, ry, msg_w, row_h);
            scene.push_clip_layer(Fill::NonZero, ui_to_phys, &to_kurbo_rect(message_bounds));
            text_engine.draw_styled_text(
                scene,
                &entry.message,
                PointF::new(msg_x, ry + text_offset_y),
                msg_style,
                Some(msg_w),
                ui_to_phys,
            );
            scene.pop_layer();
            scene.pop_layer();
        }
    }
    scene.pop_layer();

    if max_log_scroll > 0.5 {
        draw_scrollbar_thumb(
            scene,
            pal,
            ui_to_phys,
            RectF::new(
                box_rect.right() - 6.0,
                box_rect.y + 5.0,
                3.0,
                box_rect.height - 10.0,
            ),
            log_scroll,
            max_log_scroll,
            box_rect.height / total_log_h.max(1.0),
        );
    }

    box_rect.bottom()
}

struct LogRow {
    top: f32,
    height: f32,
    padding: f32,
}

impl LogRow {
    fn visible_bounds(&self, viewport: RectF, scroll: f32) -> Option<RectF> {
        let y = viewport.y + (self.top - scroll);
        clip_rect_to_bounds(
            RectF::new(viewport.x, y, viewport.width, self.height),
            viewport,
        )
    }
}

fn log_rows(
    engine: &mut TextEngine,
    logs: &[LogEntry],
    style: TextStyle,
    width: f32,
    line_h: f32,
) -> (Vec<LogRow>, f32) {
    const INSET: f32 = 7.0;
    let mut top = INSET;
    let padding = ((20.0 - line_h) * 0.5).max(0.0);
    let rows = logs
        .iter()
        .rev()
        .map(|entry| {
            let (_, h) = engine.measure_styled_text(&entry.message, style, Some(width));
            let height = h.max(line_h) + padding * 2.0;
            let row = LogRow {
                top,
                height,
                padding,
            };
            top += height;
            row
        })
        .collect();
    (rows, if logs.is_empty() { 0.0 } else { top + INSET })
}

// ── Reusable Surfaces, Rows & Controls ───────────────────────────────────────

fn contains_cjk(s: &str) -> bool {
    s.chars().any(|c| ('\u{3400}'..='\u{9FFF}').contains(&c))
}

fn draw_section_heading(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    pal: &Palette,
    ui_to_phys: Affine,
    x: f32,
    y: f32,
    title: &str,
) {
    let (main_part, note_part) = match title.find(" (") {
        Some(idx) => (&title[..idx], Some(&title[idx..])),
        None => (title, None),
    };
    let tracking = if contains_cjk(main_part) { 0.0 } else { 0.2 };
    let main_style =
        TextStyle::new(FONT_SECTION, WEIGHT_MEDIUM, pal.text_section).with_letter_spacing(tracking);
    let start_x = x + 2.0;
    text_engine.draw_styled_text(
        scene,
        main_part,
        PointF::new(start_x, y),
        main_style,
        None,
        ui_to_phys,
    );

    if let Some(note) = note_part {
        let (mw, mh) = text_engine.measure_styled_text(main_part, main_style, None);
        let note_style = TextStyle::new(FONT_ROW_DESC, WEIGHT_REGULAR, pal.text_muted);
        let (_, nh) = text_engine.measure_styled_text(note, note_style, None);
        text_engine.draw_styled_text(
            scene,
            note,
            PointF::new(start_x + mw, y + (mh - nh) * 0.5),
            note_style,
            None,
            ui_to_phys,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_section_card(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    pal: &Palette,
    ui_to_phys: Affine,
    x: f32,
    y: f32,
    width: f32,
    title: &str,
    card_h: f32,
) -> f32 {
    draw_section_heading(scene, text_engine, pal, ui_to_phys, x, y, title);

    let card_y = y + SECTION_HEADER_H;
    let card_rect = RoundedRect::new(
        f64::from(x),
        f64::from(card_y),
        f64::from(x + width),
        f64::from(card_y + card_h),
        RADIUS_CARD,
    );
    scene.fill(Fill::NonZero, ui_to_phys, pal.bg_card, None, &card_rect);
    scene.stroke(
        &Stroke::new(1.0),
        ui_to_phys,
        pal.border_card,
        None,
        &card_rect,
    );
    card_y
}

fn draw_row_sep(scene: &mut Scene, pal: &Palette, ui_to_phys: Affine, x: f32, y: f32, width: f32) {
    let sep = Rect::new(
        f64::from(x + CARD_PAD_X),
        f64::from(y),
        f64::from(x + width - CARD_PAD_X),
        f64::from(y + 1.0),
    );
    scene.fill(Fill::NonZero, ui_to_phys, pal.border_divider, None, &sep);
}

/// Computes a unified dropdown width shared by every dropdown inside a single card,
/// sized to the widest option across those dropdowns and clamped to `[MIN, MAX]`.
fn card_dropdown_width(
    text_engine: &mut TextEngine,
    dd_ids: &[DropdownId],
    values: &SettingsValuesView<'_>,
) -> f32 {
    let style = TextStyle::new(FONT_CONTROL, WEIGHT_REGULAR, ColorRgba::WHITE);
    let mut widest = DROPDOWN_MIN_W;
    for &id in dd_ids {
        if matches!(id, DropdownId::ScrollCaptureQuality) {
            widest = widest.max(DROPDOWN_MAX_W);
            continue;
        }
        if matches!(
            id,
            DropdownId::GpuPower
                | DropdownId::OcrAccuracy
                | DropdownId::ScrollCaptureRateMode
                | DropdownId::DefaultRecordingFormat
                | DropdownId::Mp4Codec
                | DropdownId::ScreenshotFormat
                | DropdownId::AutoSaveCleanupMode
        ) {
            widest = widest.max(184.);
            continue;
        }
        if matches!(
            id,
            DropdownId::AutoSaveRetention | DropdownId::CaptureDelay | DropdownId::RecordDelay
        ) {
            widest = widest.max(DROPDOWN_MAX_W);
            continue;
        }
        for opt in build_dropdown_options(id, values) {
            let (tw, _) = text_engine.measure_styled_text(&opt.label, style, None);
            let swatch_w = if opt.swatch.is_some() { 15.0 } else { 0.0 };
            widest = widest.max(tw.ceil() + swatch_w + 40.0);
        }
    }
    widest.clamp(DROPDOWN_MIN_W, DROPDOWN_MAX_W)
}

fn measure_row_text_h(text_engine: &mut TextEngine, desc: &str, desc_max_w: f32) -> f32 {
    let desc_style = TextStyle::new(FONT_ROW_DESC, WEIGHT_REGULAR, ColorRgba::WHITE);
    let (_, desc_h) = text_engine.measure_styled_text(desc, desc_style, Some(desc_max_w));
    if desc_h > 19.0 {
        (ROW_H + (desc_h - 15.0)).ceil().max(60.0)
    } else {
        ROW_H
    }
}

fn measure_dropdown_row_h(
    text_engine: &mut TextEngine,
    desc: &str,
    row_w: f32,
    trig_w: f32,
) -> f32 {
    let desc_max_w = (row_w - CARD_PAD_X * 2.0 - trig_w - 16.0).max(96.0);
    measure_row_text_h(text_engine, desc, desc_max_w)
}

fn measure_directory_row_h(
    text_engine: &mut TextEngine,
    path_display: &str,
    row_w: f32,
    open_label: &str,
) -> f32 {
    let t = i18n::t();
    let btn_style = TextStyle::new(FONT_CONTROL, WEIGHT_REGULAR, ColorRgba::WHITE);
    let (cw, _) = text_engine.measure_styled_text(t.btn_choose, btn_style, None);
    let (ow, _) = text_engine.measure_styled_text(open_label, btn_style, None);
    let choose_w = (cw + 18.0).max(58.0);
    let open_w = (ow + 18.0).max(54.0);
    let path_max_w = (row_w - CARD_PAD_X * 2.0 - choose_w - open_w - 22.0).max(90.0);
    measure_row_text_h(text_engine, path_display, path_max_w)
}

fn draw_row_text_block(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    pal: &Palette,
    ui_to_phys: Affine,
    row_rect: RectF,
    row_text: RowText<'_>,
    desc_max_w: f32,
) {
    let title_style = TextStyle::new(FONT_ROW_TITLE, WEIGHT_REGULAR, pal.text_primary);
    if row_text.desc.is_empty() && !row_text.restart_badge {
        let (_, h) = text_engine.measure_styled_text(row_text.title, title_style, None);
        text_engine.draw_styled_text(
            scene,
            row_text.title,
            PointF::new(
                row_rect.x + CARD_PAD_X,
                row_rect.y + (row_rect.height - h) * 0.5,
            ),
            title_style,
            None,
            ui_to_phys,
        );
        return;
    }
    let desc_style = TextStyle::new(FONT_ROW_DESC, WEIGHT_REGULAR, pal.text_muted);

    let (tw, title_h) = text_engine.measure_styled_text(row_text.title, title_style, None);
    let (_, desc_h) = text_engine.measure_styled_text(row_text.desc, desc_style, Some(desc_max_w));

    let gap = 2.5f32;
    let block_h = title_h + gap + desc_h;
    let title_x = row_rect.x + CARD_PAD_X;
    let title_y = row_rect.y + (row_rect.height - block_h) * 0.5;

    text_engine.draw_styled_text(
        scene,
        row_text.title,
        PointF::new(title_x, title_y),
        title_style,
        None,
        ui_to_phys,
    );

    if row_text.restart_badge {
        let badge_text = i18n::t().badge_restart_needed;
        let (bg, fg) = if row_text.restart_pending {
            (pal.badge_pending_bg, pal.badge_pending_fg)
        } else {
            (pal.badge_bg, pal.badge_fg)
        };
        let badge_style = TextStyle::new(FONT_BADGE, WEIGHT_MEDIUM, fg);
        let (bw, bh) = text_engine.measure_styled_text(badge_text, badge_style, None);
        let badge_h = 16.0f32;
        let badge_w = bw + 10.0;
        let badge_rect = RectF::new(
            title_x + tw + 8.0,
            title_y + (title_h - badge_h) * 0.5,
            badge_w,
            badge_h,
        );
        let brr = RoundedRect::from_rect(to_kurbo_rect(badge_rect), RADIUS_BADGE);
        scene.fill(Fill::NonZero, ui_to_phys, bg, None, &brr);
        text_engine.draw_styled_text(
            scene,
            badge_text,
            PointF::new(badge_rect.x + 5.0, badge_rect.y + (badge_h - bh) * 0.5),
            badge_style,
            None,
            ui_to_phys,
        );
    }

    text_engine.draw_styled_text(
        scene,
        row_text.desc,
        PointF::new(title_x, title_y + title_h + gap),
        desc_style,
        Some(desc_max_w),
        ui_to_phys,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_dropdown_row(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    pal: &Palette,
    layout: &mut SettingsLayout,
    triggers: &mut Vec<(DropdownId, RectF)>,
    ui_to_phys: Affine,
    row_rect: RectF,
    trig_w: f32,
    row_text: RowText<'_>,
    dd_id: DropdownId,
    selected_label: &str,
    swatch: Option<ColorRgba>,
) {
    draw_dropdown_row_with_enabled(
        scene,
        text_engine,
        view,
        pal,
        layout,
        triggers,
        ui_to_phys,
        row_rect,
        trig_w,
        row_text,
        dd_id,
        selected_label,
        swatch,
        true,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_dropdown_row_with_enabled(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    pal: &Palette,
    layout: &mut SettingsLayout,
    triggers: &mut Vec<(DropdownId, RectF)>,
    ui_to_phys: Affine,
    row_rect: RectF,
    trig_w: f32,
    row_text: RowText<'_>,
    dd_id: DropdownId,
    selected_label: &str,
    swatch: Option<ColorRgba>,
    enabled: bool,
) {
    if view.values.navigation.target == Some(Destination::Preference(view.active_category, dd_id)) {
        layout.target_rect = Some(row_rect);
    }
    let trig_rect = RectF::new(
        row_rect.right() - CARD_PAD_X - trig_w,
        row_rect.y + (row_rect.height - CONTROL_H) * 0.5,
        trig_w,
        CONTROL_H,
    );

    let desc_max_w = (trig_rect.x - (row_rect.x + CARD_PAD_X) - 16.0).max(96.0);
    if enabled {
        draw_row_text_block(
            scene,
            text_engine,
            pal,
            ui_to_phys,
            row_rect,
            row_text,
            desc_max_w,
        );
    } else {
        let mut muted_pal = *pal;
        muted_pal.text_primary = pal.text_muted;
        draw_row_text_block(
            scene,
            text_engine,
            &muted_pal,
            ui_to_phys,
            row_rect,
            row_text,
            desc_max_w,
        );
    }

    use DropdownId::*;
    let v = &view.values;
    let toggle = match dd_id {
        DockVisibility => Some((v.show_in_dock, 1)),
        UpdateChannel => Some((v.include_prereleases, 0)),
        WindowSnap => Some((v.window_snap, 0)),
        ShowCaptureCursor => Some((v.show_capture_cursor, 0)),
        SystemAudio => Some((v.capture_system_audio, 0)),
        Microphone => Some((v.capture_microphone, 0)),
        CopyRecordingToClipboard => Some((v.copy_recording_to_clipboard, 0)),
        LogToFile => Some((v.log_file_enabled, 0)),
        AutoSaveEnabled => Some((v.auto_save_enabled, 0)),
        _ => None,
    };
    if let Some((on, true_index)) = toggle {
        let rect = RectF::new(
            trig_rect.right() - 35.,
            trig_rect.y + CONTROL_H * 0.5 - 10.,
            34.,
            20.,
        );
        let kind = SettingsButtonKind::DropdownOption(dd_id, true_index ^ usize::from(on));
        let hover = view.hovered_button == Some(kind);
        let fill = match (on, hover) {
            (true, true) => pal.accent_fill_hover,
            (true, false) => pal.accent_fill,
            (false, _) => pal.switch_off,
        };
        let track = RoundedRect::from_rect(to_kurbo_rect(rect), 11.);
        scene.fill(Fill::NonZero, ui_to_phys, fill, None, &track);
        if hover {
            scene.stroke(
                &Stroke::new(1.),
                ui_to_phys,
                pal.accent_focus_border,
                None,
                &track,
            );
        }
        let knob = Circle::new(
            (
                f64::from(rect.x + if on { 24. } else { 10. }),
                f64::from(rect.y + 10.),
            ),
            8.,
        );
        scene.fill(
            Fill::NonZero,
            ui_to_phys,
            to_peniko(ColorRgba::WHITE),
            None,
            &knob,
        );
        let hit = RectF::new(rect.x - 1., rect.y - 3., 36., 26.);
        if enabled {
            layout.body_action(kind, hit);
        }
        return;
    }
    let t = i18n::t();
    let delays;
    let labels;
    let segments: Option<(&[&str], usize)> = match dd_id {
        CaptureDelay | RecordDelay => {
            let selected = if dd_id == CaptureDelay {
                v.capture_delay
            } else {
                v.record_delay
            };
            let options = schim_core::settings::DELAYS;
            delays = options.map(|seconds| {
                if seconds == 0 {
                    t.delay_now.to_owned()
                } else {
                    i18n::fill(t.delay_seconds, &[&seconds.to_string()])
                }
            });
            labels = delays.each_ref().map(String::as_str);
            Some((
                &labels,
                options.iter().position(|&n| n == selected).unwrap_or(0),
            ))
        }
        ScrollCaptureQuality => Some((
            &[
                t.opt_scroll_quality_original,
                t.opt_scroll_quality_balanced,
                t.opt_scroll_quality_compact,
            ],
            match v.scroll_capture_quality.normalized() {
                schim_core::ScrollCaptureQuality::Original
                | schim_core::ScrollCaptureQuality::Unknown => 0,
                schim_core::ScrollCaptureQuality::Balanced => 1,
                schim_core::ScrollCaptureQuality::Compact => 2,
            },
        )),
        GpuPower => Some((
            &[t.opt_gpu_high, t.opt_gpu_low],
            usize::from(v.gpu_power_preference == GpuPowerPreference::ALL[1]),
        )),
        OcrAccuracy => Some((
            &[t.opt_ocr_accurate, t.opt_ocr_fast],
            usize::from(v.ocr_accuracy == schim_core::settings::OcrAccuracy::ALL[1]),
        )),
        ScrollCaptureRateMode => Some((
            &[t.opt_scroll_mode_auto, t.opt_scroll_mode_manual],
            usize::from(
                v.scroll_capture_rate_mode == schim_core::settings::ScrollCaptureRateMode::ALL[1],
            ),
        )),
        ScreenshotFormat => Some((
            &[t.opt_screenshot_png, t.opt_screenshot_jpeg],
            usize::from(v.screenshot_format == schim_core::ScreenshotFormat::Jpeg),
        )),
        AutoSaveRetention => Some((
            &[
                t.opt_retention_1d,
                t.opt_retention_7d,
                t.opt_retention_30d,
                t.opt_retention_forever,
            ],
            schim_core::AutoSaveRetention::ALL
                .iter()
                .position(|r| *r == v.auto_save_retention.sanitized())
                .unwrap_or(1),
        )),
        AutoSaveCleanupMode => Some((
            &[t.opt_cleanup_auto, t.opt_cleanup_manual],
            usize::from(
                v.auto_save_cleanup_mode.sanitized() == schim_core::AutoSaveCleanupMode::ManualOnly,
            ),
        )),
        DefaultRecordingFormat => Some((
            &["MP4", "GIF"],
            usize::from(v.default_recording_format == RecordingFormatPref::Gif),
        )),
        Mp4Codec => Some((
            &["H.264", "HEVC"],
            usize::from(v.mp4.codec == schim_core::recording::Codec::ALL[1]),
        )),
        _ => None,
    };
    if let Some((labels, active_idx)) = segments {
        let count = labels.len().max(1) as f32;
        let gap = 2.0f32;
        let w = (trig_w - gap * (count - 1.0)) / count;
        for (idx, &label) in labels.iter().enumerate() {
            let rect = RectF::new(
                trig_rect.x + idx as f32 * (w + gap),
                trig_rect.y,
                w,
                CONTROL_H,
            );
            if enabled {
                draw_compact_button(
                    scene,
                    text_engine,
                    pal,
                    layout,
                    ui_to_phys,
                    rect,
                    SettingsButtonKind::DropdownOption(dd_id, idx),
                    label,
                    idx == active_idx,
                    view.hovered_button,
                    Some(layout.body_rect),
                );
            } else {
                let rr = RoundedRect::from_rect(to_kurbo_rect(rect), RADIUS_CONTROL);
                scene.fill(Fill::NonZero, ui_to_phys, pal.bg_control, None, &rr);
                let style = TextStyle::new(FONT_CONTROL, WEIGHT_REGULAR, pal.text_muted);
                let (ltw, lth) = text_engine.measure_styled_text(label, style, None);
                text_engine.draw_styled_text(
                    scene,
                    label,
                    PointF::new(
                        rect.x + (rect.width - ltw) * 0.5,
                        rect.y + (rect.height - lth) * 0.5,
                    ),
                    style,
                    None,
                    ui_to_phys,
                );
            }
        }
        return;
    }
    let kind = SettingsButtonKind::DropdownTrigger(dd_id);
    let is_open = enabled && view.open_dropdown == Some(dd_id);
    let is_hovered = enabled && view.hovered_button == Some(kind);

    let fill = if is_open || is_hovered {
        pal.bg_control_hover
    } else {
        pal.bg_control
    };
    let rr = RoundedRect::from_rect(to_kurbo_rect(trig_rect), RADIUS_CONTROL);
    scene.fill(Fill::NonZero, ui_to_phys, fill, None, &rr);
    let border = if is_open {
        pal.accent_focus_border
    } else {
        pal.border_control
    };
    if border.components[3] > 0.001 {
        scene.stroke(&Stroke::new(1.0), ui_to_phys, border, None, &rr);
    }

    let mut label_x = trig_rect.x + 11.0;
    if let Some(c) = swatch {
        let dot = Circle::new(
            (
                f64::from(label_x + 4.5),
                f64::from(trig_rect.y + CONTROL_H * 0.5),
            ),
            4.5,
        );
        scene.fill(Fill::NonZero, ui_to_phys, to_peniko(c), None, &dot);
        scene.stroke(&Stroke::new(1.0), ui_to_phys, pal.swatch_ring, None, &dot);
        label_x += 15.0;
    }

    let val_color = if enabled {
        pal.text_control
    } else {
        pal.text_muted
    };
    let val_style = TextStyle::new(FONT_CONTROL, WEIGHT_REGULAR, val_color);
    let max_val_w = (trig_rect.right() - label_x - 24.0).max(32.0);
    let (_, val_h) = text_engine.measure_styled_text(selected_label, val_style, Some(max_val_w));
    text_engine.draw_styled_text(
        scene,
        selected_label,
        PointF::new(label_x, trig_rect.y + (CONTROL_H - val_h) * 0.5),
        val_style,
        Some(max_val_w),
        ui_to_phys,
    );

    draw_icon(
        scene,
        Icon::ChevronDown,
        PointF::new(trig_rect.right() - 13.0, trig_rect.y + CONTROL_H * 0.5),
        11.5,
        if is_open || is_hovered {
            pal.icon_hover
        } else {
            pal.icon_idle
        },
        ui_to_phys,
    );

    if enabled {
        triggers.push((dd_id, trig_rect));
        layout.body_action(kind, trig_rect);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_directory_row(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    pal: &Palette,
    layout: &mut SettingsLayout,
    ui_to_phys: Affine,
    row_rect: RectF,
    title: &str,
    path_display: &str,
    target: DirectoryTarget,
    open_label: &str,
) {
    let t = i18n::t();
    let choose_label = t.btn_choose;
    let btn_style = TextStyle::new(FONT_CONTROL, WEIGHT_REGULAR, pal.text_control);
    let (cw, _) = text_engine.measure_styled_text(choose_label, btn_style, None);
    let (ow, _) = text_engine.measure_styled_text(open_label, btn_style, None);
    let choose_w = (cw + 18.0).max(58.0);
    let open_w = (ow + 18.0).max(54.0);

    let btn_y = row_rect.y + (row_rect.height - CONTROL_H) * 0.5;
    let open_rect = RectF::new(
        row_rect.right() - CARD_PAD_X - open_w,
        btn_y,
        open_w,
        CONTROL_H,
    );
    let choose_rect = RectF::new(open_rect.x - choose_w - 6.0, btn_y, choose_w, CONTROL_H);

    let path_max_w = (choose_rect.x - (row_rect.x + CARD_PAD_X) - 16.0).max(90.0);
    draw_row_text_block(
        scene,
        text_engine,
        pal,
        ui_to_phys,
        row_rect,
        RowText {
            title,
            desc: path_display,
            restart_badge: false,
            restart_pending: false,
        },
        path_max_w,
    );

    draw_compact_button(
        scene,
        text_engine,
        pal,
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
        pal,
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

fn shortcut_keycaps(binding: HotkeyBinding) -> Vec<KeycapGlyph> {
    let mut caps = Vec::with_capacity(5);
    if binding.modifiers.ctrl {
        caps.push(if cfg!(windows) {
            KeycapGlyph::Text("Ctrl".into())
        } else {
            KeycapGlyph::Modifier(Icon::ModCtrl)
        });
    }
    if binding.modifiers.alt {
        caps.push(if cfg!(windows) {
            KeycapGlyph::Text("Alt".into())
        } else {
            KeycapGlyph::Modifier(Icon::ModAlt)
        });
    }
    if binding.modifiers.shift {
        caps.push(if cfg!(windows) {
            KeycapGlyph::Text("Shift".into())
        } else {
            KeycapGlyph::Modifier(Icon::ModShift)
        });
    }
    if binding.modifiers.cmd {
        caps.push(if cfg!(windows) {
            KeycapGlyph::Text("Win".into())
        } else {
            KeycapGlyph::Modifier(Icon::ModCmd)
        });
    }
    let key = match binding.key {
        ShortcutKey::Mouse(gesture) => gesture.label().to_owned(),
        ShortcutKey::Enter => "↩".to_owned(),
        ShortcutKey::Escape => "Esc".to_owned(),
        key => key.to_string(),
    };
    caps.push(KeycapGlyph::Text(key));
    caps
}

#[allow(clippy::too_many_arguments)]
fn draw_slot_section(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    pal: &Palette,
    layout: &mut SettingsLayout,
    ui_to_phys: Affine,
    x: f32,
    y: f32,
    width: f32,
    title: &str,
    slots: &[ShortcutSlot],
) -> f32 {
    // Keep extra gestures migrated from earlier versions on their action's row.
    let shortcuts = view.values.shortcuts;
    let separate_line = |slot| {
        width < 500.0 && shortcuts.get(slot).modifiers != schim_core::ShortcutModifiers::NONE
    };
    let row_height = |slot| {
        let lines = shortcuts.pin_gestures(slot).len().max(1)
            + usize::from(slot.is_pin_action() && separate_line(slot));
        lines as f32 * ROW_SHORTCUT_H
    };
    let card_h = slots.iter().copied().map(row_height).sum();
    let card_y = draw_section_card(
        scene,
        text_engine,
        pal,
        ui_to_phys,
        x,
        y,
        width,
        title,
        card_h,
    );
    let row_title_style = TextStyle::new(FONT_ROW_TITLE, WEIGHT_REGULAR, pal.text_primary);

    let mut next_y = card_y;
    for (i, &slot) in slots.iter().enumerate() {
        let row_y = next_y;
        next_y += row_height(slot);
        if view.values.navigation.target == Some(Destination::Shortcut(slot)) {
            layout.target_rect = Some(RectF::new(x, row_y, width, next_y - row_y));
        }
        if i > 0 {
            draw_row_sep(scene, pal, ui_to_phys, x, row_y, width);
        }

        let kind = SettingsButtonKind::SlotPill(slot);
        let is_recording = view.recording_slot == Some(slot);
        let is_hovered = view.hovered_button == Some(kind);
        let has_os_conflict = view.os_conflict_slots.contains(&slot);

        let right_edge = x + width - CARD_PAD_X;
        let cap_y = row_y + (ROW_SHORTCUT_H - KEYCAP_H) * 0.5;

        let pill_rect = if is_recording {
            let rec_label = if slot.accepts_mouse() {
                i18n::t().settings_pill_record_mouse
            } else {
                i18n::t().settings_pill_recording
            };
            let rec_style = TextStyle::new(FONT_CONTROL, WEIGHT_MEDIUM, pal.accent_recording_fg);
            let (tw, th) = text_engine.measure_styled_text(rec_label, rec_style, None);
            let pill_w = (tw + 32.0).max(120.0);
            let rect = RectF::new(right_edge - pill_w, cap_y, pill_w, KEYCAP_H);
            let rr = RoundedRect::from_rect(to_kurbo_rect(rect), RADIUS_KEYCAP);
            scene.fill(
                Fill::NonZero,
                ui_to_phys,
                pal.accent_recording_bg,
                None,
                &rr,
            );
            scene.stroke(
                &Stroke::new(1.0),
                ui_to_phys,
                pal.accent_focus_border,
                None,
                &rr,
            );

            let dot = Circle::new(
                (f64::from(rect.x + 12.0), f64::from(rect.y + KEYCAP_H * 0.5)),
                3.0,
            );
            scene.fill(Fill::NonZero, ui_to_phys, pal.accent_mark, None, &dot);

            text_engine.draw_styled_text(
                scene,
                rec_label,
                PointF::new(rect.x + 20.5, rect.y + (KEYCAP_H - th) * 0.5),
                rec_style,
                None,
                ui_to_phys,
            );
            rect
        } else {
            let caps = shortcut_keycaps(view.values.shortcuts.get(slot));
            let min_cap_w = if caps.len() == 1 {
                KEYCAP_SINGLE_MIN_W
            } else {
                KEYCAP_MIN_W
            };
            let cap_style = TextStyle::new(FONT_KEYCAP, WEIGHT_REGULAR, pal.text_control);

            let mut cap_dims: Vec<(KeycapGlyph, f32, f32, f32, bool)> =
                Vec::with_capacity(caps.len() + 1);
            if has_os_conflict {
                let warn_style = TextStyle::new(FONT_BADGE, WEIGHT_SEMIBOLD, pal.text_status_err);
                let (tw, th) = text_engine.measure_styled_text("!", warn_style, None);
                cap_dims.push((KeycapGlyph::Text("!".into()), 20.0, tw, th, true));
            }
            for glyph in caps {
                match &glyph {
                    KeycapGlyph::Modifier(_) => {
                        cap_dims.push((glyph, min_cap_w, 0.0, 0.0, false));
                    }
                    KeycapGlyph::Text(s) => {
                        let (tw, th) = text_engine.measure_styled_text(s, cap_style, None);
                        let cw = (tw + 12.0).max(min_cap_w);
                        cap_dims.push((glyph, cw, tw, th, false));
                    }
                }
            }

            let total_w: f32 = cap_dims.iter().map(|(_, cw, _, _, _)| *cw).sum::<f32>()
                + KEYCAP_GAP * (cap_dims.len().saturating_sub(1) as f32);
            let start_x = right_edge - total_w;

            let mut cx = start_x;
            for (glyph, cw, tw, th, is_conflict_chip) in &cap_dims {
                let crect = RectF::new(cx, cap_y, *cw, KEYCAP_H);

                let shadow_rr = RoundedRect::new(
                    f64::from(crect.x),
                    f64::from(crect.y + 1.0),
                    f64::from(crect.right()),
                    f64::from(crect.bottom() + 1.0),
                    RADIUS_KEYCAP,
                );
                scene.fill(
                    Fill::NonZero,
                    ui_to_phys,
                    pal.bg_keycap_shadow,
                    None,
                    &shadow_rr,
                );

                let crr = RoundedRect::from_rect(to_kurbo_rect(crect), RADIUS_KEYCAP);
                let (fill, border, fg) = if *is_conflict_chip {
                    (pal.conflict_bg, pal.conflict_border, pal.text_status_err)
                } else {
                    let f = if is_hovered {
                        pal.bg_keycap_hover
                    } else {
                        pal.bg_keycap
                    };
                    let b = if has_os_conflict {
                        pal.conflict_border
                    } else {
                        pal.border_keycap
                    };
                    (f, b, pal.text_control)
                };

                scene.fill(Fill::NonZero, ui_to_phys, fill, None, &crr);
                scene.stroke(&Stroke::new(1.0), ui_to_phys, border, None, &crr);

                match glyph {
                    KeycapGlyph::Modifier(icon) => {
                        let icon_size = match icon {
                            Icon::ModCmd => 14.2,
                            Icon::ModShift => 13.8,
                            Icon::ModAlt | Icon::ModCtrl => 13.6,
                            _ => 13.8,
                        };
                        draw_icon(
                            scene,
                            *icon,
                            crect.center(),
                            icon_size,
                            to_peniko(fg),
                            ui_to_phys,
                        );
                    }
                    KeycapGlyph::Text(token) => {
                        let t_style = TextStyle::new(
                            if *is_conflict_chip {
                                FONT_BADGE
                            } else {
                                FONT_KEYCAP
                            },
                            if *is_conflict_chip {
                                WEIGHT_SEMIBOLD
                            } else {
                                WEIGHT_REGULAR
                            },
                            fg,
                        );
                        text_engine.draw_styled_text(
                            scene,
                            token,
                            PointF::new(
                                crect.x + (crect.width - tw) * 0.5,
                                crect.y + (crect.height - th) * 0.5,
                            ),
                            t_style,
                            None,
                            ui_to_phys,
                        );
                    }
                }
                cx += *cw + KEYCAP_GAP;
            }

            RectF::new(start_x, cap_y, total_w, KEYCAP_H)
        };

        let mut label_end = pill_rect.x;
        if slot.is_pin_action() && !is_recording {
            let gestures = shortcuts.pin_gestures(slot);
            let style = TextStyle::new(11.0, WEIGHT_REGULAR, pal.text_control);
            for idx in 0..gestures.len().max(1) {
                let binding = gestures.get(idx).copied();
                let name = binding
                    .map(|b| b.display_platform())
                    .unwrap_or_else(|| i18n::t().pin_mouse_add.to_owned());
                let w = (text_engine.measure_styled_text(&name, style, None).0 + 20.).max(84.);
                let line = idx + usize::from(separate_line(slot));
                let mut edge = if line == 0 {
                    pill_rect.x - 12.
                } else {
                    right_edge
                };
                let top = cap_y + ROW_SHORTCUT_H * line as f32;
                if let Some(b) = binding {
                    edge -= KEYCAP_H;
                    draw_compact_button(
                        scene,
                        text_engine,
                        pal,
                        layout,
                        ui_to_phys,
                        RectF::new(edge, top, KEYCAP_H, KEYCAP_H),
                        SettingsButtonKind::ClearPinMouse(slot, b),
                        "×",
                        false,
                        view.hovered_button,
                        Some(layout.body_rect),
                    );
                    edge -= 4.;
                }
                let rect = RectF::new(edge - w, top, w, KEYCAP_H);
                draw_compact_button(
                    scene,
                    text_engine,
                    pal,
                    layout,
                    ui_to_phys,
                    rect,
                    SettingsButtonKind::PinMouse(slot, binding),
                    &name,
                    false,
                    view.hovered_button,
                    Some(layout.body_rect),
                );
                if line == 0 {
                    label_end = rect.x;
                }
            }
        }
        let label = slot.label();
        let max_lbl_w = (label_end - (x + CARD_PAD_X) - 16.0).max(80.0);
        let (_, lbl_h) = text_engine.measure_styled_text(label, row_title_style, Some(max_lbl_w));
        text_engine.draw_styled_text(
            scene,
            label,
            PointF::new(x + CARD_PAD_X, row_y + (ROW_SHORTCUT_H - lbl_h) * 0.5),
            row_title_style,
            Some(max_lbl_w),
            ui_to_phys,
        );

        layout.body_action(kind, pill_rect);
    }

    card_y + card_h
}

#[allow(clippy::too_many_arguments)]
fn draw_open_dropdown_menu(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    pal: &Palette,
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

    let opt_style = TextStyle::new(FONT_CONTROL, WEIGHT_MEDIUM, pal.text_heading);
    let max_opt_w = options
        .iter()
        .map(|opt| {
            let (tw, _) = text_engine.measure_styled_text(&opt.label, opt_style, None);
            let swatch_w = if opt.swatch.is_some() { 15.0 } else { 0.0 };
            tw.ceil() + swatch_w + 48.0
        })
        .fold(trigger_rect.width.max(128.0), f32::max);

    let menu_w = max_opt_w.min((vw - view.sidebar_width() - 24.0).max(160.0));
    let menu_h = options.len() as f32 * DROPDOWN_ITEM_H + 8.0;
    let ideal_x = trigger_rect.right() - menu_w;
    let menu_x = ideal_x.clamp(
        view.sidebar_width() + 8.0,
        (vw - menu_w - 10.0).max(view.sidebar_width() + 8.0),
    );
    let below_y = trigger_rect.bottom() + 4.0;
    let menu_y = if below_y + menu_h <= vh - 8.0 {
        below_y
    } else {
        (trigger_rect.y - 4.0 - menu_h).max(8.0)
    };
    let menu_rect = RectF::new(menu_x, menu_y, menu_w, menu_h);
    layout.dropdown_menu_rect = Some(menu_rect);

    // Feathered 4-step elevation shadow so popover menus float smoothly in both themes.
    for (spread, dy) in [(7.0, 7.5), (4.5, 5.0), (2.5, 3.0), (1.0, 1.5)] {
        let srect = RoundedRect::new(
            f64::from(menu_rect.x - spread),
            f64::from(menu_rect.y + dy * 0.35),
            f64::from(menu_rect.right() + spread),
            f64::from(menu_rect.bottom() + dy + spread * 0.4),
            RADIUS_MENU + f64::from(spread * 0.65),
        );
        scene.fill(
            Fill::NonZero,
            ui_to_phys,
            pal.bg_menu_shadow_step,
            None,
            &srect,
        );
    }

    let menu_rr = RoundedRect::from_rect(to_kurbo_rect(menu_rect), RADIUS_MENU);
    scene.fill(Fill::NonZero, ui_to_phys, pal.bg_menu, None, &menu_rr);
    scene.stroke(
        &Stroke::new(1.0),
        ui_to_phys,
        pal.border_menu,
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
        let hovered =
            view.hovered_button == Some(kind) || view.values.navigation.focus == Some(kind);
        if hovered {
            let irr = RoundedRect::from_rect(to_kurbo_rect(item_rect), RADIUS_MENU_ITEM);
            scene.fill(Fill::NonZero, ui_to_phys, pal.bg_menu_hover, None, &irr);
        }

        if opt.selected {
            draw_icon(
                scene,
                Icon::Check,
                PointF::new(item_rect.x + 13.0, item_rect.y + DROPDOWN_ITEM_H * 0.5),
                12.0,
                pal.accent_mark,
                ui_to_phys,
            );
        }

        let mut text_x = item_rect.x + 26.0;
        if let Some(c) = opt.swatch {
            let dot = Circle::new(
                (
                    f64::from(text_x + 4.5),
                    f64::from(item_rect.y + DROPDOWN_ITEM_H * 0.5),
                ),
                4.5,
            );
            scene.fill(Fill::NonZero, ui_to_phys, to_peniko(c), None, &dot);
            scene.stroke(&Stroke::new(1.0), ui_to_phys, pal.swatch_ring, None, &dot);
            text_x += 15.0;
        }

        let item_style = TextStyle::new(
            FONT_CONTROL,
            if opt.selected {
                WEIGHT_MEDIUM
            } else {
                WEIGHT_REGULAR
            },
            if opt.selected {
                pal.text_heading
            } else {
                pal.text_control
            },
        );
        let max_w = (item_rect.right() - text_x - 8.0).max(40.0);
        let label = services::fit(text_engine, &opt.label, item_style, max_w);
        let (_, ih) = text_engine.measure_styled_text(&label, item_style, None);
        text_engine.draw_styled_text(
            scene,
            &label,
            PointF::new(text_x, item_rect.y + (DROPDOWN_ITEM_H - ih) * 0.5),
            item_style,
            Some(max_w),
            ui_to_phys,
        );
        layout.dropdown_items.push((kind, item_rect));
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_undo(
    scene: &mut Scene,
    text: &mut TextEngine,
    pal: &Palette,
    layout: &mut SettingsLayout,
    view: &SettingsPanelView<'_>,
    transform: Affine,
    right: f32,
    y: f32,
    enabled: bool,
    clip: Option<RectF>,
) -> f32 {
    let t = i18n::t();
    let label = if enabled {
        t.undo_reset
    } else {
        t.undo_expired
    };
    let width =
        text.measure_styled_text(
            label,
            TextStyle::new(FONT_CONTROL, WEIGHT_REGULAR, pal.text_control),
            None,
        )
        .0 + 20.;
    let rect = RectF::new(right - width, y, width, CONTROL_H);
    let mut colors = *pal;
    if !enabled {
        colors.text_control = pal.text_muted;
    }
    let count = layout.buttons.len();
    let body_count = layout.body_actions.len();
    draw_compact_button(
        scene,
        text,
        &colors,
        layout,
        transform,
        rect,
        SettingsButtonKind::UndoReset,
        label,
        false,
        view.hovered_button.filter(|_| enabled),
        clip,
    );
    if !enabled {
        layout.buttons.truncate(count);
        layout.body_actions.truncate(body_count);
    }
    rect.x - 6.
}

#[allow(clippy::too_many_arguments)]
fn draw_compact_button(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    pal: &Palette,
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
            pal.accent_fill_hover
        } else {
            pal.accent_fill
        }
    } else if hovered {
        pal.bg_control_hover
    } else {
        pal.bg_control
    };

    let rr = RoundedRect::from_rect(to_kurbo_rect(rect), RADIUS_CONTROL);
    scene.fill(Fill::NonZero, ui_to_phys, fill, None, &rr);
    if !primary && pal.border_control.components[3] > 0.001 {
        scene.stroke(&Stroke::new(1.0), ui_to_phys, pal.border_control, None, &rr);
    }

    let font_size = if rect.height <= SMALL_BTN_H + 0.5 {
        11.0
    } else {
        FONT_CONTROL
    };
    let style = TextStyle::new(
        font_size,
        if primary {
            WEIGHT_MEDIUM
        } else {
            WEIGHT_REGULAR
        },
        if primary {
            pal.text_on_accent
        } else {
            pal.text_control
        },
    );
    let (tw, th) = text_engine.measure_styled_text(label, style, None);
    text_engine.draw_styled_text(
        scene,
        label,
        PointF::new(
            rect.x + (rect.width - tw) * 0.5,
            rect.y + (rect.height - th) * 0.5,
        ),
        style,
        None,
        ui_to_phys,
    );

    if clip_bounds.is_some() {
        debug_assert_eq!(clip_bounds, Some(layout.body_rect));
        layout.body_action(kind, rect);
    } else {
        layout.buttons.push((kind, rect));
    }
}

fn draw_scrollbar_thumb(
    scene: &mut Scene,
    pal: &Palette,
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
    scene.fill(Fill::NonZero, ui_to_phys, pal.scrollbar_thumb, None, &thumb);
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

// ── Value Formatters & Dropdown Options ──────────────────────────────────────

fn build_dropdown_options(
    dd_id: DropdownId,
    values: &SettingsValuesView<'_>,
) -> Vec<DropdownOption> {
    let t = i18n::t();
    use schim_core::recording::{Codec, PixelFormat, Quality, Resolution, buffer_mb};
    let option = |label: &str, res: Resolution, fps, selected| {
        let mb = buffer_mb(res.size(values.preview_size), fps, PixelFormat::Bgra8);
        DropdownOption {
            label: format!("{label} · ≈{mb} MB"),
            swatch: None,
            selected,
        }
    };
    match dd_id {
        DropdownId::Language => Language::ALL
            .into_iter()
            .map(|lang| DropdownOption {
                label: language_label(lang),
                swatch: None,
                selected: values.language == lang,
            })
            .collect(),
        DropdownId::Appearance => ThemeMode::ALL
            .into_iter()
            .map(|mode| DropdownOption {
                label: theme_mode_label(mode).to_string(),
                swatch: None,
                selected: values.theme == mode,
            })
            .collect(),
        DropdownId::MenuClick => schim_core::settings::MenuBarClick::ALL
            .into_iter()
            .map(|click| DropdownOption {
                label: click.label().into(),
                selected: click == values.menu_bar_click,
                swatch: None,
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
        DropdownId::TranslationEngine => schim_core::translation::PROVIDERS
            .iter()
            .enumerate()
            .map(|(i, p)| DropdownOption {
                label: p.label().into(),
                selected: i == values.service.engine,
                swatch: None,
            })
            .collect(),
        DropdownId::ServiceProxy => {
            use schim_core::network::ProxyMode::*;
            [None, Some(System), Some(Direct), Some(Custom)]
                .into_iter()
                .map(|mode| DropdownOption {
                    label: mode.map_or_else(
                        || i18n::fill(t.form_global, &[&proxy_label(values.service.global_mode)]),
                        |mode| proxy_label(mode).into(),
                    ),
                    selected: mode
                        == (!values.service.inherit).then_some(values.service.proxy_mode),
                    swatch: None,
                })
                .collect()
        }
        DropdownId::TranslationModel => {
            let service = &values.service;
            let mut options: Vec<_> = service
                .models
                .iter()
                .skip(service.model_start)
                .take(MODEL_PAGE)
                .map(|m| DropdownOption {
                    label: m.clone(),
                    selected: m == service.model,
                    swatch: None,
                })
                .collect();
            if service.model_start > 0 {
                options.push(DropdownOption {
                    label: t.tr_previous.into(),
                    selected: false,
                    swatch: None,
                });
            }
            if service.model_start + MODEL_PAGE < service.models.len() {
                options.push(DropdownOption {
                    label: t.tr_next.into(),
                    selected: false,
                    swatch: None,
                });
            }
            options
        }
        DropdownId::TranslationTarget | DropdownId::ProxyProtocol => {
            let service = &values.service;
            let (labels, selected): (&[&str], usize) = match dd_id {
                DropdownId::TranslationTarget => (&languages(t), service.target),
                _ => (&PROTOCOLS, service.protocol),
            };
            labels
                .iter()
                .enumerate()
                .map(|(i, label)| DropdownOption {
                    label: label.to_string(),
                    selected: i == selected,
                    swatch: None,
                })
                .collect()
        }
        DropdownId::NetworkProxy => {
            use schim_core::network::ProxyMode::*;
            [System, Direct, Custom]
                .into_iter()
                .map(|mode| DropdownOption {
                    label: proxy_label(mode).into(),
                    swatch: None,
                    selected: values.service.proxy_mode == mode,
                })
                .collect()
        }
        DropdownId::AutoCheckUpdates => UpdateCheckFrequency::ALL
            .into_iter()
            .map(|freq| DropdownOption {
                label: update_frequency_label(freq).to_string(),
                swatch: None,
                selected: values.update_check_frequency == freq,
            })
            .collect(),
        DropdownId::UpdateChannel => [true, false]
            .into_iter()
            .map(|pre| DropdownOption {
                label: bool_enabled_label(pre).to_string(),
                swatch: None,
                selected: values.include_prereleases == pre,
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
        DropdownId::ScrollCaptureRateMode => ScrollCaptureRateMode::ALL
            .into_iter()
            .map(|mode| DropdownOption {
                label: scroll_rate_mode_label(mode).to_string(),
                swatch: None,
                selected: values.scroll_capture_rate_mode == mode,
            })
            .collect(),
        DropdownId::ScrollCaptureSpeed => ScrollCaptureSpeed::ALL
            .into_iter()
            .map(|speed| DropdownOption {
                label: scroll_speed_label(speed).to_string(),
                swatch: None,
                selected: values.scroll_capture_speed == speed,
            })
            .collect(),
        DropdownId::ScrollCaptureQuality => ScrollCaptureQuality::ALL
            .into_iter()
            .map(|quality| DropdownOption {
                label: scroll_quality_label(quality).to_string(),
                swatch: None,
                selected: values.scroll_capture_quality.normalized() == quality,
            })
            .collect(),
        DropdownId::ScreenshotFormat => ScreenshotFormat::ALL
            .into_iter()
            .map(|fmt| DropdownOption {
                label: screenshot_format_label(fmt).to_string(),
                swatch: None,
                selected: values.screenshot_format == fmt,
            })
            .collect(),
        DropdownId::JpegQuality => JPEG_QUALITY_PRESETS
            .into_iter()
            .map(|q| DropdownOption {
                label: jpeg_quality_label(q),
                swatch: None,
                selected: values.jpeg_quality == q,
            })
            .collect(),
        DropdownId::CaptureDelay | DropdownId::RecordDelay => {
            let selected = if dd_id == DropdownId::CaptureDelay {
                values.capture_delay
            } else {
                values.record_delay
            };
            schim_core::settings::DELAYS
                .into_iter()
                .map(|seconds| DropdownOption {
                    label: if seconds == 0 {
                        t.delay_off.to_owned()
                    } else {
                        i18n::fill(t.delay_seconds, &[&seconds.to_string()])
                    },
                    swatch: None,
                    selected: seconds == selected,
                })
                .collect()
        }
        DropdownId::WindowSnap | DropdownId::ShowCaptureCursor => [true, false]
            .into_iter()
            .map(|enabled| DropdownOption {
                label: bool_enabled_label(enabled).to_string(),
                swatch: None,
                selected: (if dd_id == DropdownId::WindowSnap {
                    values.window_snap
                } else {
                    values.show_capture_cursor
                }) == enabled,
            })
            .collect(),
        DropdownId::AutoSaveEnabled => [true, false]
            .into_iter()
            .map(|enabled| DropdownOption {
                label: bool_enabled_label(enabled).to_string(),
                swatch: None,
                selected: values.auto_save_enabled == enabled,
            })
            .collect(),
        DropdownId::AutoSaveRetention => AutoSaveRetention::ALL
            .into_iter()
            .map(|ret| DropdownOption {
                label: auto_save_retention_label(ret).to_string(),
                swatch: None,
                selected: values.auto_save_retention.sanitized() == ret,
            })
            .collect(),
        DropdownId::AutoSaveCleanupMode => AutoSaveCleanupMode::ALL
            .into_iter()
            .map(|mode| DropdownOption {
                label: auto_save_cleanup_mode_label(mode).to_string(),
                swatch: None,
                selected: values.auto_save_cleanup_mode.sanitized() == mode,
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
        DropdownId::Mp4Resolution => Resolution::ALL
            .into_iter()
            .zip([t.mp4_native, "4K", "1440p", "1080p", "720p"])
            .map(|(value, label)| {
                option(label, value, values.mp4_fps, values.mp4.resolution == value)
            })
            .collect(),
        DropdownId::Mp4Quality => Quality::ALL
            .into_iter()
            .zip([t.mp4_auto, t.mp4_high, t.mp4_medium, t.mp4_low])
            .map(|(value, label)| {
                option(
                    label,
                    values.mp4.resolution,
                    values.mp4_fps,
                    values.mp4.quality == value,
                )
            })
            .collect(),
        DropdownId::Mp4Codec => Codec::ALL
            .into_iter()
            .zip(["H.264", "HEVC"])
            .map(|(value, label)| {
                option(
                    label,
                    values.mp4.resolution,
                    values.mp4_fps,
                    values.mp4.codec == value,
                )
            })
            .collect(),
        DropdownId::Mp4Fps => MP4_FPS_PRESETS
            .into_iter()
            .map(|fps| {
                option(
                    &format!("{fps} FPS"),
                    values.mp4.resolution,
                    fps,
                    values.mp4_fps == fps,
                )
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
        DropdownId::CopyRecordingToClipboard => [true, false]
            .into_iter()
            .map(|enabled| DropdownOption {
                label: bool_enabled_label(enabled).to_string(),
                swatch: None,
                selected: values.copy_recording_to_clipboard == enabled,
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
        DropdownId::LogRetention => schim_core::LOG_RETENTION_DAYS
            .into_iter()
            .map(|days| DropdownOption {
                label: retention_label(days),
                swatch: None,
                selected: values.retention_days == days,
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

fn theme_mode_label(mode: ThemeMode) -> &'static str {
    let t = i18n::t();
    match mode {
        ThemeMode::System => t.opt_theme_system,
        ThemeMode::Light => t.opt_theme_light,
        ThemeMode::Dark => t.opt_theme_dark,
    }
}

fn gpu_power_label(pref: GpuPowerPreference) -> &'static str {
    let t = i18n::t();
    match pref {
        GpuPowerPreference::HighPerformance => t.opt_gpu_high,
        GpuPowerPreference::LowPower => t.opt_gpu_low,
    }
}

fn languages(t: &i18n::Strings) -> [&'static str; 5] {
    [
        t.tr_lang_zh,
        t.tr_lang_en,
        t.tr_lang_ja,
        t.tr_lang_ko,
        t.tr_lang_fr,
    ]
}

fn proxy_label(mode: schim_core::network::ProxyMode) -> &'static str {
    use schim_core::network::ProxyMode::*;
    let t = i18n::t();
    match mode {
        System => t.proxy_system,
        Direct => t.proxy_direct,
        Custom => t.proxy_custom,
    }
}

fn update_frequency_label(freq: UpdateCheckFrequency) -> &'static str {
    let t = i18n::t();
    match freq {
        UpdateCheckFrequency::Manual => t.opt_update_freq_manual,
        UpdateCheckFrequency::OnLaunch => t.opt_update_freq_on_launch,
        UpdateCheckFrequency::Daily => t.opt_update_freq_daily,
        UpdateCheckFrequency::Weekly => t.opt_update_freq_weekly,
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

fn scroll_rate_mode_label(mode: ScrollCaptureRateMode) -> &'static str {
    let t = i18n::t();
    match mode {
        ScrollCaptureRateMode::Auto => t.opt_scroll_mode_auto,
        ScrollCaptureRateMode::Manual => t.opt_scroll_mode_manual,
    }
}

fn scroll_speed_label(speed: ScrollCaptureSpeed) -> &'static str {
    let t = i18n::t();
    match speed {
        ScrollCaptureSpeed::Low => t.opt_scroll_speed_low,
        ScrollCaptureSpeed::Standard => t.opt_scroll_speed_standard,
        ScrollCaptureSpeed::High => t.opt_scroll_speed_high,
    }
}

fn scroll_quality_label(quality: ScrollCaptureQuality) -> &'static str {
    let t = i18n::t();
    match quality.normalized() {
        ScrollCaptureQuality::Original | ScrollCaptureQuality::Unknown => {
            t.opt_scroll_quality_original
        }
        ScrollCaptureQuality::Balanced => t.opt_scroll_quality_balanced,
        ScrollCaptureQuality::Compact => t.opt_scroll_quality_compact,
    }
}

fn screenshot_format_label(fmt: ScreenshotFormat) -> &'static str {
    let t = i18n::t();
    match fmt {
        ScreenshotFormat::Png => t.opt_screenshot_png,
        ScreenshotFormat::Jpeg => t.opt_screenshot_jpeg,
    }
}

fn auto_save_retention_label(retention: AutoSaveRetention) -> &'static str {
    let t = i18n::t();
    match retention.sanitized() {
        AutoSaveRetention::OneDay => t.opt_retention_1d,
        AutoSaveRetention::SevenDays => t.opt_retention_7d,
        AutoSaveRetention::ThirtyDays => t.opt_retention_30d,
        AutoSaveRetention::Forever => t.opt_retention_forever,
        AutoSaveRetention::Unknown => unreachable!(),
    }
}

fn auto_save_cleanup_mode_label(mode: AutoSaveCleanupMode) -> &'static str {
    let t = i18n::t();
    match mode.sanitized() {
        AutoSaveCleanupMode::Auto => t.opt_cleanup_auto,
        AutoSaveCleanupMode::ManualOnly => t.opt_cleanup_manual,
        AutoSaveCleanupMode::Unknown => unreachable!(),
    }
}

fn jpeg_quality_label(quality: u8) -> String {
    let q = quality.clamp(1, 100);
    if q == DEFAULT_JPEG_QUALITY {
        i18n::fill(i18n::t().opt_jpeg_quality_default, &[&q])
    } else {
        format!("{q}%")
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

fn retention_label(days: u32) -> String {
    let t = i18n::t();
    if days == 1 {
        t.log_one_day.to_string()
    } else {
        i18n::fill(t.log_days, &[&days])
    }
}

fn usage_label(bytes: u64) -> String {
    let mut value = bytes as f64;
    for unit in ["B", "KB", "MB", "GB", "TB", "PB", "EB"] {
        if value < 1024.0 {
            return format!("{} {unit}", format!("{value:.1}").trim_end_matches(".0"));
        }
        value /= 1024.0;
    }
    unreachable!()
}

#[test]
fn log_usage_units() {
    assert_eq!(usage_label(0), "0 B");
    assert_eq!(usage_label(131072), "128 KB");
    assert_eq!(usage_label(3565158), "3.4 MB");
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
            navigation: Default::default(),
            feedback: Default::default(),
            language: Language::Auto,
            theme: ThemeMode::System,
            menu_bar_click: Default::default(),
            show_in_dock: false,
            gpu_power_preference: GpuPowerPreference::HighPerformance,
            service: Default::default(),
            update_check_frequency: UpdateCheckFrequency::OnLaunch,
            include_prereleases: false,
            default_color: ColorRgba::RED,
            stroke_width: 3.0,
            color_format: ColorFormat::Hex,
            ocr_accuracy: OcrAccuracy::Accurate,
            scroll_capture_rate_mode: ScrollCaptureRateMode::Auto,
            scroll_capture_speed: ScrollCaptureSpeed::Standard,
            scroll_capture_quality: ScrollCaptureQuality::Original,
            screenshot_format: ScreenshotFormat::Png,
            jpeg_quality: DEFAULT_JPEG_QUALITY,
            capture_delay: 0,
            record_delay: 0,
            window_snap: true,
            show_capture_cursor: false,
            auto_save_enabled: false,
            auto_save_dir_display: "~/Pictures/Schim/AutoSave",
            auto_save_retention: AutoSaveRetention::SevenDays,
            auto_save_cleanup_mode: AutoSaveCleanupMode::Auto,
            auto_save_summary: Some(AutoSaveDirSummary::default()),
            save_dir_display: "~/Pictures/Schim",
            recording_dir_display: "~/Movies/Schim",
            default_recording_format: RecordingFormatPref::Mp4,
            preview_size: (1920, 1080),
            mp4: Default::default(),
            mp4_fps: 60,
            gif_fps: 10,
            capture_system_audio: true,
            capture_microphone: false,
            copy_recording_to_clipboard: true,
            shortcuts,
            log_bytes: 0,
            undo: None,
            pending_confirmation: None,
            pending_confirmation_detail: None,
            retention_days: 7,
            log_level: LogLevel::Info,
            log_file_enabled: true,
            log_max_file_size_kb: 512,
            log_dir_display: "~/Library/Logs/Schim",
        }
    }

    #[test]
    fn menu_click_dropdown_includes_and_selects_open_settings() {
        use schim_core::settings::MenuBarClick;

        let shortcuts = ShortcutConfig::default();
        let mut values = sample_values(&shortcuts);
        values.menu_bar_click = MenuBarClick::OpenSettings;
        let options = build_dropdown_options(DropdownId::MenuClick, &values);
        let selected: Vec<_> = options
            .iter()
            .enumerate()
            .filter(|(_, option)| option.selected)
            .collect();
        assert_eq!(options.len(), MenuBarClick::ALL.len());
        assert_eq!(selected.len(), 1);
        let (index, option) = selected[0];
        assert_eq!(MenuBarClick::ALL[index], MenuBarClick::OpenSettings);
        assert!(matches!(
            option.label.as_str(),
            "Open Settings" | "打开设置"
        ));
    }

    #[test]
    fn log_row_clip_respects_fractional_viewport_edges() {
        let viewport = RectF::new(5.0, 10.0, 200.0, 80.0);
        let row = LogRow {
            top: 80.0,
            height: 160.0,
            padding: 0.0,
        };
        assert!(row.visible_bounds(viewport, 0.0).is_none());
        let first = row.visible_bounds(viewport, 0.5).unwrap();
        assert_eq!(first.y, 89.5);
        assert_eq!(first.height, 0.5);
        assert_eq!(row.visible_bounds(viewport, 100.0).unwrap().height, 80.0);
        let last = row.visible_bounds(viewport, 239.5).unwrap();
        assert_eq!(last.y, 10.0);
        assert_eq!(last.height, 0.5);
        assert!(row.visible_bounds(viewport, 240.0).is_none());
    }

    #[test]
    fn wrapped_log_rows_are_disjoint_and_scroll_to_last_inset() {
        let mut engine = TextEngine::new();
        let style = TextStyle::new(FONT_LOG, WEIGHT_REGULAR, ColorRgba::WHITE).monospaced();
        let (_, line) = engine.measure_styled_text("00:00:00", style, None);
        let logs = [
            "ok".to_owned(),
            "中文\nsecond\n第三行".into(),
            "X".repeat(4096),
        ]
        .map(|message| LogEntry {
            timestamp: "00:00:00".into(),
            level: LogLevel::Info,
            target: String::new(),
            message,
        });
        let (rows, total) = log_rows(&mut engine, &logs, style, 160.0, line);
        assert!(rows[0].height > rows[1].height);
        assert!(rows[1].height > rows[2].height);
        for pair in rows.windows(2) {
            assert_eq!(pair[0].top + pair[0].height, pair[1].top);
        }
        let end = rows[2].top + rows[2].height;
        assert_eq!(end + 7.0, total);
        let (_, wide) = log_rows(&mut engine, &logs, style, 480.0, line);
        assert!(wide < total);
        assert_eq!(log_rows(&mut engine, &[], style, 160.0, line).1, 0.0);
    }

    #[test]
    fn renders_all_categories_both_themes_and_dropdown_hit_test_priority() {
        let mut scene = Scene::new();
        let mut text_engine = TextEngine::new();
        let shortcuts = ShortcutConfig::default();
        let logs = [LogEntry {
            timestamp: "2026-12-01 14:20:00".into(),
            level: LogLevel::Info,
            target: "schim_app".into(),
            message: "initialized".into(),
        }];

        for dark in [true, false] {
            for cat in SettingsCategory::ALL {
                let view = SettingsPanelView {
                    viewport_logical: (SETTINGS_WINDOW_WIDTH, SETTINGS_WINDOW_HEIGHT),
                    scale_factor: 2.0,
                    dark,
                    active_category: cat,
                    values: sample_values(&shortcuts),
                    app_version: "0.5.0",
                    update_status: &UpdateStatus::Idle,
                    update_notes_range: None,
                    optional_components: &[],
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
                    status_saved: false,
                    status_is_error: false,
                };
                let layout = draw_settings_panel(&mut scene, &view, &mut text_engine);
                assert!(
                    layout
                        .buttons
                        .iter()
                        .any(|(k, _)| *k == SettingsButtonKind::SidebarCategory(cat)),
                    "missing sidebar button for {cat:?} (dark={dark})"
                );
                if cat == SettingsCategory::General {
                    assert!(
                        layout.buttons.iter().any(|(k, _)| *k
                            == SettingsButtonKind::DropdownTrigger(DropdownId::Appearance)),
                        "missing Appearance dropdown trigger (dark={dark})"
                    );
                } else {
                    assert!(
                        !layout
                            .buttons
                            .iter()
                            .any(|(k, _)| *k == SettingsButtonKind::OpenConfigFile),
                        "sidebar must not duplicate OpenConfigFile on {cat:?}"
                    );
                }
            }
        }

        // Verify open Appearance dropdown items take hit-test precedence over underlying buttons.
        let view = SettingsPanelView {
            viewport_logical: (SETTINGS_WINDOW_WIDTH, SETTINGS_WINDOW_HEIGHT),
            scale_factor: 2.0,
            dark: false,
            active_category: SettingsCategory::General,
            values: sample_values(&shortcuts),
            app_version: "0.5.0",
            update_status: &UpdateStatus::Idle,
            update_notes_range: None,
            optional_components: &[],
            restart_needed: false,
            dock_restart_pending: false,
            gpu_restart_pending: false,
            open_dropdown: Some(DropdownId::Appearance),
            recording_slot: None,
            hovered_button: None,
            os_conflict_slots: &[],
            logs: &logs,
            body_scroll_y: 0.0,
            log_scroll_y: 0.0,
            status_message: "",
            status_saved: false,
            status_is_error: false,
        };
        let layout = draw_settings_panel(&mut scene, &view, &mut text_engine);
        assert_eq!(layout.dropdown_items.len(), ThemeMode::ALL.len());
        let (first_kind, first_rect) = layout.dropdown_items[0];
        assert_eq!(layout.hit_test(first_rect.center()), Some(first_kind));
        let mut view = view;
        use SettingsButtonKind::*;
        for action in [ResetPageDefaults, ResetAllDefaults, ClearLogs] {
            view.values.pending_confirmation = Some(action);
            let modal = draw_settings_panel(&mut scene, &view, &mut text_engine);
            assert!(modal.dropdown_items.is_empty());
            assert_eq!(modal.hit_test(PointF::new(10., 10.)), None);
            assert_eq!(modal.buttons.len(), 3);
            for kind in [CancelModal, ConfirmModal] {
                let (_, rect) = modal.buttons.iter().find(|(k, _)| *k == kind).unwrap();
                assert_eq!(modal.hit_test(rect.center()), Some(kind));
            }
        }
        view.values.pending_confirmation = None;
        view.open_dropdown = None;
        for enabled in [true, false] {
            for scope in [Some(SettingsCategory::General), None] {
                view.values.undo = Some((scope, enabled));
                view.body_scroll_y = if scope.is_some() {
                    0.
                } else {
                    layout.body_max_scroll
                };
                let after = draw_settings_panel(&mut scene, &view, &mut text_engine);
                assert_eq!(
                    after.buttons.iter().any(|(kind, _)| *kind == UndoReset),
                    enabled
                );
                assert_eq!(
                    after
                        .buttons
                        .iter()
                        .any(|(kind, _)| *kind == ResetAllDefaults),
                    scope.is_none()
                );
            }
        }
    }

    fn assert_feedback_only_in_sidebar(layout: &SettingsLayout, height: f32) {
        use SettingsButtonKind::{OpenFeedback, SidebarCategory};
        let mut feedback = layout
            .buttons
            .iter()
            .filter(|(kind, _)| *kind == OpenFeedback);
        let (_, rect) = feedback.next().expect("missing feedback action");
        assert!(
            feedback.next().is_none(),
            "duplicate feedback action in content"
        );
        let (_, logs) = layout
            .buttons
            .iter()
            .find(|(kind, _)| *kind == SidebarCategory(SettingsCategory::Logs))
            .unwrap();
        assert_eq!(rect.x, logs.x);
        assert_eq!(rect.width, logs.width);
        assert_eq!(rect.height, logs.height);
        assert!(rect.y >= logs.bottom() + CONTENT_PAD_Y);
        assert_eq!(rect.bottom(), height - CONTENT_PAD_Y);
        assert_eq!(layout.hit_test(rect.center()), Some(OpenFeedback));
    }

    #[test]
    fn min_viewport_bilingual_and_conflict_recording_states_hit_test_cleanly() {
        let mut scene = Scene::new();
        let mut text_engine = TextEngine::new();
        let shortcuts = ShortcutConfig::default();

        for locale in i18n::Locale::ALL {
            i18n::set_locale(locale);
            for dark in [true, false] {
                for cat in SettingsCategory::ALL {
                    let view = SettingsPanelView {
                        viewport_logical: (SETTINGS_WINDOW_MIN_WIDTH, SETTINGS_WINDOW_MIN_HEIGHT),
                        scale_factor: 2.0,
                        dark,
                        active_category: cat,
                        values: sample_values(&shortcuts),
                        app_version: "0.5.0",
                        update_status: &UpdateStatus::Idle,
                        update_notes_range: None,
                        optional_components: &[],
                        restart_needed: cat == SettingsCategory::General,
                        dock_restart_pending: true,
                        gpu_restart_pending: true,
                        open_dropdown: None,
                        recording_slot: Some(ShortcutSlot::LocalPin),
                        hovered_button: Some(SettingsButtonKind::Close),
                        os_conflict_slots: &[ShortcutSlot::GlobalCapture],
                        logs: &[],
                        body_scroll_y: 0.0,
                        log_scroll_y: 0.0,
                        status_message: "conflict detected",
                        status_saved: false,
                        status_is_error: true,
                    };
                    let layout = draw_settings_panel(&mut scene, &view, &mut text_engine);
                    assert_feedback_only_in_sidebar(&layout, SETTINGS_WINDOW_MIN_HEIGHT);

                    {
                        let kind = SettingsButtonKind::ResetPageDefaults;
                        let (_, rect) = layout.buttons.iter().find(|(k, _)| *k == kind).unwrap();
                        assert_eq!(layout.hit_test(rect.center()), Some(kind));
                    }
                    let (_, close_rect) = layout
                        .buttons
                        .iter()
                        .find(|(k, _)| *k == SettingsButtonKind::Close)
                        .expect("missing Close button");
                    assert_eq!(
                        layout.hit_test(close_rect.center()),
                        Some(SettingsButtonKind::Close)
                    );

                    if cat == SettingsCategory::General {
                        let (_, restart_rect) = layout
                            .buttons
                            .iter()
                            .find(|(k, _)| *k == SettingsButtonKind::RestartApp)
                            .expect("missing RestartApp button");
                        assert_eq!(
                            layout.hit_test(restart_rect.center()),
                            Some(SettingsButtonKind::RestartApp)
                        );
                    }

                    if cat == SettingsCategory::Shortcuts {
                        let (_, cap_rect) = layout
                            .buttons
                            .iter()
                            .find(|(k, _)| {
                                *k == SettingsButtonKind::SlotPill(ShortcutSlot::GlobalCapture)
                            })
                            .expect("missing GlobalCapture pill");
                        assert!(
                            cap_rect.width < 130.0,
                            "expected compact keycap cluster width, got {}",
                            cap_rect.width
                        );
                        assert_eq!(
                            layout.hit_test(cap_rect.center()),
                            Some(SettingsButtonKind::SlotPill(ShortcutSlot::GlobalCapture))
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn renders_all_update_states_with_expected_action_buttons() {
        let mut scene = Scene::new();
        let mut text_engine = TextEngine::new();
        let shortcuts = ShortcutConfig::default();

        let states = [
            (
                UpdateStatus::Idle,
                Some(SettingsButtonKind::CheckForUpdates),
            ),
            (UpdateStatus::Checking, None),
            (
                UpdateStatus::Available(AvailableUpdate {
                    version: "0.6.0-pre".into(),
                    tag_name: "v0.6.0-pre".into(),
                    html_url: "https://github.com/JeanAulis/Schim/releases/tag/v0.6.0-pre".into(),
                    prerelease: true,
                    manual: None,
                    dmg_name: Some("Schim-0.6.0-pre-macos-universal.dmg".into()),
                    dmg_url: Some("https://example.com/a.dmg".into()),
                    dmg_size: 8_000_000,
                    sha256sums_url: Some("https://example.com/SHA256SUMS.txt".into()),
                    asset_digest_sha256: None,
                }),
                Some(SettingsButtonKind::InstallUpdate),
            ),
            (
                UpdateStatus::Downloading {
                    version: "0.6.0-pre".into(),
                    downloaded_bytes: 4_000_000,
                    total_bytes: 8_000_000,
                },
                Some(SettingsButtonKind::CancelUpdate),
            ),
            (
                UpdateStatus::Verifying {
                    version: "0.6.0-pre".into(),
                },
                None,
            ),
            (
                UpdateStatus::Failed {
                    message: "network error".into(),
                    release_url: Some("https://github.com/JeanAulis/Schim/releases".into()),
                },
                Some(SettingsButtonKind::OpenReleasePage),
            ),
        ];

        for (status, expected_btn) in &states {
            let view = SettingsPanelView {
                viewport_logical: (SETTINGS_WINDOW_WIDTH, SETTINGS_WINDOW_HEIGHT),
                scale_factor: 2.0,
                dark: true,
                active_category: SettingsCategory::General,
                values: SettingsValuesView {
                    navigation: SettingsNavigation {
                        updates: true,
                        ..Default::default()
                    },
                    ..sample_values(&shortcuts)
                },
                app_version: "0.5.0",
                update_status: status,
                update_notes_range: Some(("0.4.9", "0.5.0")),
                optional_components: &[],
                restart_needed: false,
                dock_restart_pending: false,
                gpu_restart_pending: false,
                open_dropdown: None,
                recording_slot: None,
                hovered_button: None,
                os_conflict_slots: &[],
                logs: &[],
                body_scroll_y: 0.0,
                log_scroll_y: 0.0,
                status_message: "",
                status_saved: false,
                status_is_error: false,
            };
            let layout = draw_settings_panel(&mut scene, &view, &mut text_engine);
            let scrolled = SettingsPanelView {
                body_scroll_y: layout.body_max_scroll,
                ..view
            };
            let bottom = draw_settings_panel(&mut scene, &scrolled, &mut text_engine);
            assert_feedback_only_in_sidebar(&layout, SETTINGS_WINDOW_HEIGHT);
            assert_feedback_only_in_sidebar(&bottom, SETTINGS_WINDOW_HEIGHT);
            if let Some(btn) = expected_btn {
                assert!(
                    layout.buttons.iter().any(|(k, _)| k == btn),
                    "expected button {btn:?} for status {status:?}"
                );
            }
        }
    }

    #[test]
    fn manual_windows_update_renders_only_release_page_and_bilingual_guidance() {
        use schim_core::i18n::Locale;

        let mut scene = Scene::new();
        let mut text_engine = TextEngine::new();
        let shortcuts = ShortcutConfig::default();
        let cases = [
            ManualDownload {
                arch: Some("x64"),
                setup: true,
                zip: true,
                sums: true,
            },
            ManualDownload {
                arch: Some("x64"),
                setup: true,
                zip: false,
                sums: false,
            },
            ManualDownload {
                arch: Some("arm64"),
                setup: false,
                zip: false,
                sums: true,
            },
            ManualDownload {
                arch: None,
                setup: false,
                zip: false,
                sums: false,
            },
        ];
        for manual in cases {
            let update = AvailableUpdate {
                version: "1.2.3".into(),
                tag_name: "v1.2.3".into(),
                html_url: "https://github.com/JeanAulis/Schim/releases/tag/v1.2.3".into(),
                prerelease: false,
                manual: Some(manual.clone()),
                dmg_name: None,
                dmg_url: None,
                dmg_size: 0,
                sha256sums_url: None,
                asset_digest_sha256: None,
            };
            for (t, is_zh) in [
                (Locale::ZhHans.strings(), true),
                (Locale::En.strings(), false),
            ] {
                assert!(!t.pref_update_manual_no_arch.is_empty());
                assert!(!t.pref_update_manual_no_assets.is_empty());
                assert!(!t.pref_update_manual_no_sums.is_empty());
                let desc = manual_update_description(&update, &manual, t);
                assert!(desc.contains("1.2.3"), "{desc:?}");
                assert!(desc.contains(if is_zh { "未签名" } else { "unsigned" }));
                if let Some(arch) = manual.arch {
                    assert!(
                        desc.contains(
                            t.pref_update_manual_arch
                                .split("{}")
                                .next()
                                .unwrap_or_default()
                        )
                    );
                    assert!(desc.contains(arch));
                } else {
                    assert!(desc.contains(t.pref_update_manual_no_arch));
                }
                if manual.setup {
                    assert!(desc.contains(t.pref_update_manual_pkg_setup));
                }
                if manual.zip {
                    assert!(desc.contains(t.pref_update_manual_pkg_zip));
                }
                if manual.arch.is_some() && !manual.setup && !manual.zip {
                    assert!(desc.contains(t.pref_update_manual_no_assets));
                }
                if manual.sums {
                    assert!(desc.contains("Get-FileHash -Algorithm SHA256 -LiteralPath"));
                } else {
                    assert!(desc.contains(t.pref_update_manual_no_sums));
                }
            }

            let status = UpdateStatus::Available(update);
            let view = SettingsPanelView {
                viewport_logical: (SETTINGS_WINDOW_WIDTH, SETTINGS_WINDOW_HEIGHT),
                scale_factor: 2.0,
                dark: true,
                active_category: SettingsCategory::General,
                values: SettingsValuesView {
                    navigation: SettingsNavigation {
                        updates: true,
                        ..Default::default()
                    },
                    ..sample_values(&shortcuts)
                },
                app_version: "0.5.0",
                update_status: &status,
                update_notes_range: None,
                optional_components: &[],
                restart_needed: false,
                dock_restart_pending: false,
                gpu_restart_pending: false,
                open_dropdown: None,
                recording_slot: None,
                hovered_button: None,
                os_conflict_slots: &[],
                logs: &[],
                body_scroll_y: 0.0,
                log_scroll_y: 0.0,
                status_message: "",
                status_saved: false,
                status_is_error: false,
            };
            let layout = draw_settings_panel(&mut scene, &view, &mut text_engine);
            assert!(
                layout
                    .buttons
                    .iter()
                    .any(|(k, _)| *k == SettingsButtonKind::OpenReleasePage),
                "manual update must show OpenReleasePage"
            );
            assert!(
                !layout
                    .buttons
                    .iter()
                    .any(|(k, _)| *k == SettingsButtonKind::InstallUpdate),
                "manual update must never show InstallUpdate"
            );
        }
    }

    #[test]
    fn jpeg_quality_dropdown_is_disabled_for_png_and_enabled_for_jpeg() {
        let mut scene = Scene::new();
        let mut text_engine = TextEngine::new();
        let shortcuts = ShortcutConfig::default();

        for (fmt, expect_quality_clickable) in [
            (ScreenshotFormat::Png, false),
            (ScreenshotFormat::Jpeg, true),
        ] {
            let mut values = sample_values(&shortcuts);
            values.screenshot_format = fmt;
            values.jpeg_quality = 85;
            let mut view = SettingsPanelView {
                viewport_logical: (SETTINGS_WINDOW_WIDTH, SETTINGS_WINDOW_HEIGHT),
                scale_factor: 2.0,
                dark: true,
                active_category: SettingsCategory::Capture,
                values,
                app_version: "0.5.3-rc.1",
                update_status: &UpdateStatus::Idle,
                update_notes_range: None,
                optional_components: &[],
                restart_needed: false,
                dock_restart_pending: false,
                gpu_restart_pending: false,
                open_dropdown: None,
                recording_slot: None,
                hovered_button: None,
                os_conflict_slots: &[],
                logs: &[],
                body_scroll_y: 0.0,
                log_scroll_y: 0.0,
                status_message: "",
                status_saved: false,
                status_is_error: false,
            };
            view.values.navigation.target = Some(Destination::Preference(
                SettingsCategory::Capture,
                DropdownId::ScrollCaptureQuality,
            ));
            let initial = draw_settings_panel(&mut scene, &view, &mut text_engine);
            view.body_scroll_y = initial.target_rect.unwrap().y - initial.body_rect.y - 12.;
            let layout = draw_settings_panel(&mut scene, &view, &mut text_engine);
            for idx in 0..ScreenshotFormat::ALL.len() {
                let kind = SettingsButtonKind::DropdownOption(DropdownId::ScreenshotFormat, idx);
                let (_, rect) = layout
                    .buttons
                    .iter()
                    .find(|(k, _)| *k == kind)
                    .expect("missing format segment");
                assert_eq!(layout.hit_test(rect.center()), Some(kind));
            }
            assert_eq!(
                layout.buttons.iter().any(
                    |(k, _)| *k == SettingsButtonKind::DropdownTrigger(DropdownId::JpegQuality)
                ),
                expect_quality_clickable,
                "unexpected JpegQuality enabled state for {fmt:?}"
            );
            for idx in 0..ScrollCaptureQuality::ALL.len() {
                let kind =
                    SettingsButtonKind::DropdownOption(DropdownId::ScrollCaptureQuality, idx);
                let (_, rect) = layout
                    .buttons
                    .iter()
                    .find(|(k, _)| *k == kind)
                    .expect("missing scroll capture quality segment");
                assert_eq!(layout.hit_test(rect.center()), Some(kind));
            }
        }
    }

    #[test]
    fn optional_components_card_renders_registered_component_states() {
        use schim_core::{ComponentDescriptor, ComponentText};

        let mut scene = Scene::new();
        let mut text_engine = TextEngine::new();
        let shortcuts = ShortcutConfig::default();

        let desc = ComponentDescriptor {
            id: "test-ocr-pack",
            name: ComponentText::new("sec_optional_components", |s| s.sec_optional_components),
            purpose: ComponentText::new("comp_empty_desc", |s| s.comp_empty_desc),
            estimated_size_bytes: 12 * 1024 * 1024,
            requires_restart: true,
            download_url: "https://example.com/pack.bin",
            expected_sha256: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            install_rel_path: "ocr/pack.bin",
        };

        let cases = [
            (
                ComponentStatus::NotInstalled,
                Some(SettingsButtonKind::InstallComponent(0)),
            ),
            (
                ComponentStatus::Installing {
                    downloaded_bytes: 6 * 1024 * 1024,
                    total_bytes: 12 * 1024 * 1024,
                },
                Some(SettingsButtonKind::CancelComponent(0)),
            ),
            (ComponentStatus::Installed, None),
            (
                ComponentStatus::Failed {
                    reason: "network error".into(),
                },
                Some(SettingsButtonKind::InstallComponent(0)),
            ),
        ];

        for (status, expected_btn) in &cases {
            let items = [ComponentStateView {
                descriptor: &desc,
                status,
            }];
            let view = SettingsPanelView {
                viewport_logical: (SETTINGS_WINDOW_WIDTH, 960.0),
                scale_factor: 2.0,
                dark: true,
                active_category: SettingsCategory::General,
                values: sample_values(&shortcuts),
                app_version: "0.5.3-rc.1",
                update_status: &UpdateStatus::Idle,
                update_notes_range: None,
                optional_components: &items,
                restart_needed: false,
                dock_restart_pending: false,
                gpu_restart_pending: false,
                open_dropdown: None,
                recording_slot: None,
                hovered_button: None,
                os_conflict_slots: &[],
                logs: &[],
                body_scroll_y: 0.0,
                log_scroll_y: 0.0,
                status_message: "",
                status_saved: false,
                status_is_error: false,
            };
            let layout = draw_settings_panel(&mut scene, &view, &mut text_engine);
            match expected_btn {
                Some(btn) => assert!(
                    layout.buttons.iter().any(|(k, _)| k == btn),
                    "expected {btn:?} for component status {status:?}"
                ),
                None => assert!(
                    !layout.buttons.iter().any(|(k, _)| matches!(
                        k,
                        SettingsButtonKind::InstallComponent(_)
                            | SettingsButtonKind::CancelComponent(_)
                    )),
                    "installed component should not expose download/cancel button"
                ),
            }
        }
    }

    #[test]
    fn whats_new_button_is_enabled_only_when_update_record_exists() {
        let mut scene = Scene::new();
        let mut text_engine = TextEngine::new();
        let shortcuts = ShortcutConfig::default();

        for (range, expected_clickable) in [(None, false), (Some(("0.5.1", "0.5.3-rc.1")), true)] {
            let view = SettingsPanelView {
                viewport_logical: (SETTINGS_WINDOW_WIDTH, 960.0),
                scale_factor: 2.0,
                dark: true,
                active_category: SettingsCategory::General,
                values: SettingsValuesView {
                    navigation: SettingsNavigation {
                        updates: true,
                        ..Default::default()
                    },
                    ..sample_values(&shortcuts)
                },
                app_version: "0.5.3-rc.1",
                update_status: &UpdateStatus::Idle,
                update_notes_range: range,
                optional_components: &[],
                restart_needed: false,
                dock_restart_pending: false,
                gpu_restart_pending: false,
                open_dropdown: None,
                recording_slot: None,
                hovered_button: None,
                os_conflict_slots: &[],
                logs: &[],
                body_scroll_y: 0.0,
                log_scroll_y: 0.0,
                status_message: "",
                status_saved: false,
                status_is_error: false,
            };
            let layout = draw_settings_panel(&mut scene, &view, &mut text_engine);
            if let Some((kind, rect)) = layout
                .buttons
                .iter()
                .find(|(k, _)| *k == SettingsButtonKind::OpenWhatsNew)
            {
                assert_eq!(layout.hit_test(rect.center()), Some(*kind));
            }
            assert_eq!(
                layout
                    .buttons
                    .iter()
                    .any(|(k, _)| *k == SettingsButtonKind::OpenWhatsNew),
                expected_clickable,
                "unexpected OpenWhatsNew button state for range {range:?}"
            );
        }
    }

    #[test]
    fn show_capture_cursor_toggle_renders_in_capture_tab_and_flips_target_index() {
        let mut scene = Scene::new();
        let mut text_engine = TextEngine::new();
        let shortcuts = ShortcutConfig::default();

        for (enabled, expected_next_idx) in [(false, 0usize), (true, 1usize)] {
            let mut values = sample_values(&shortcuts);
            values.show_capture_cursor = enabled;
            values.window_snap = enabled;
            let view = SettingsPanelView {
                viewport_logical: (SETTINGS_WINDOW_WIDTH, 1100.0),
                scale_factor: 2.0,
                dark: true,
                active_category: SettingsCategory::Capture,
                values,
                app_version: "0.5.3",
                update_status: &UpdateStatus::Idle,
                update_notes_range: None,
                optional_components: &[],
                restart_needed: false,
                dock_restart_pending: false,
                gpu_restart_pending: false,
                open_dropdown: None,
                recording_slot: None,
                hovered_button: None,
                os_conflict_slots: &[],
                logs: &[],
                body_scroll_y: 0.0,
                log_scroll_y: 0.0,
                status_message: "",
                status_saved: false,
                status_is_error: false,
            };
            let layout = draw_settings_panel(&mut scene, &view, &mut text_engine);
            for id in [DropdownId::WindowSnap, DropdownId::ShowCaptureCursor] {
                let expected = SettingsButtonKind::DropdownOption(id, expected_next_idx);
                let (_, rect) = layout
                    .buttons
                    .iter()
                    .find(|(k, _)| *k == expected)
                    .expect("missing capture toggle");
                assert_eq!(layout.hit_test(rect.center()), Some(expected));
            }
        }
    }

    #[test]
    fn auto_save_card_and_danger_cleanup_modal_hit_test_cleanly() {
        let mut scene = Scene::new();
        let mut text_engine = TextEngine::new();
        let shortcuts = ShortcutConfig::default();

        // Capture tab with Forever disables cleanup mode segments & CleanExpired button.
        let mut values = sample_values(&shortcuts);
        values.auto_save_enabled = true;
        values.auto_save_retention = AutoSaveRetention::Forever;
        values.auto_save_summary = Some(AutoSaveDirSummary {
            total_files: 3,
            total_bytes: 12_345,
            expired_files: 0,
            expired_bytes: 0,
        });
        let view = SettingsPanelView {
            viewport_logical: (SETTINGS_WINDOW_WIDTH, 1400.0),
            scale_factor: 2.0,
            dark: true,
            active_category: SettingsCategory::Capture,
            values,
            app_version: "0.5.3",
            update_status: &UpdateStatus::Idle,
            update_notes_range: None,
            optional_components: &[],
            restart_needed: false,
            dock_restart_pending: false,
            gpu_restart_pending: false,
            open_dropdown: None,
            recording_slot: None,
            hovered_button: None,
            os_conflict_slots: &[],
            logs: &[],
            body_scroll_y: 0.0,
            log_scroll_y: 0.0,
            status_message: "",
            status_saved: false,
            status_is_error: false,
        };
        let layout = draw_settings_panel(&mut scene, &view, &mut text_engine);
        assert!(layout.buttons.iter().any(|(k, _)| {
            *k == SettingsButtonKind::ChooseDirectory(DirectoryTarget::AutoSaveDir)
        }));
        assert!(
            layout
                .buttons
                .iter()
                .any(|(k, _)| *k == SettingsButtonKind::CleanAllAutoSaves)
        );
        assert!(
            !layout
                .buttons
                .iter()
                .any(|(k, _)| *k == SettingsButtonKind::CleanExpiredAutoSaves),
            "CleanExpired should be disabled when retention is Forever"
        );
        for idx in 0..AutoSaveRetention::ALL.len() {
            let kind = SettingsButtonKind::DropdownOption(DropdownId::AutoSaveRetention, idx);
            let (_, rect) = layout
                .buttons
                .iter()
                .find(|(k, _)| *k == kind)
                .expect("missing retention segment");
            assert_eq!(layout.hit_test(rect.center()), Some(kind));
        }

        // Danger confirmation modal for retention shortening exposes Cancel & Confirm buttons.
        let mut modal_values = sample_values(&shortcuts);
        modal_values.pending_confirmation =
            Some(SettingsButtonKind::ConfirmShortenAutoSaveRetention);
        modal_values.pending_confirmation_detail =
            Some("Found 2 expired files:\n• Schim_auto_capture_20261201_100000.png");
        let modal_view = SettingsPanelView {
            values: modal_values,
            ..view
        };
        let modal = draw_settings_panel(&mut scene, &modal_view, &mut text_engine);
        assert_eq!(modal.buttons.len(), 3);
        for kind in [
            SettingsButtonKind::CancelModal,
            SettingsButtonKind::ConfirmModal,
        ] {
            let (_, rect) = modal.buttons.iter().find(|(k, _)| *k == kind).unwrap();
            assert_eq!(modal.hit_test(rect.center()), Some(kind));
        }

        // At minimum window height with very long multi-line detail, modal clamps within the
        // viewport so Cancel & Delete buttons remain completely visible and clickable.
        let huge_detail = format!(
            "Shortening retention affects 20 files:\n{}\n{}\n{}\n{}\n… and 16 more\nCancel restores previous retention.",
            "• Schim_auto_capture_20261201_100000_very_long_name_segment_aaaaaa.png",
            "• Schim_auto_capture_20261201_100001_very_long_name_segment_bbbbbb.png",
            "• Schim_auto_capture_20261201_100002_very_long_name_segment_cccccc.png",
            "• Schim_auto_capture_20261201_100003_very_long_name_segment_dddddd.png",
        );
        let mut min_modal_values = sample_values(&shortcuts);
        min_modal_values.pending_confirmation =
            Some(SettingsButtonKind::ConfirmShortenAutoSaveRetention);
        min_modal_values.pending_confirmation_detail = Some(&huge_detail);
        let min_modal_view = SettingsPanelView {
            viewport_logical: (SETTINGS_WINDOW_MIN_WIDTH, SETTINGS_WINDOW_MIN_HEIGHT),
            values: min_modal_values,
            ..view
        };
        let min_modal = draw_settings_panel(&mut scene, &min_modal_view, &mut text_engine);
        for kind in [
            SettingsButtonKind::ModalPanel,
            SettingsButtonKind::CancelModal,
            SettingsButtonKind::ConfirmModal,
        ] {
            let (_, rect) = min_modal.buttons.iter().find(|(k, _)| *k == kind).unwrap();
            assert!(
                rect.x >= 0.0
                    && rect.y >= 0.0
                    && rect.right() <= SETTINGS_WINDOW_MIN_WIDTH
                    && rect.bottom() <= SETTINGS_WINDOW_MIN_HEIGHT,
                "modal element {kind:?} escaped minimum viewport: {rect:?}"
            );
            if kind != SettingsButtonKind::ModalPanel {
                assert_eq!(min_modal.hit_test(rect.center()), Some(kind));
            }
        }
    }

    #[test]
    fn timer_and_pin_controls_are_reachable() {
        use SettingsButtonKind::DropdownOption;
        fn save_preview(scene: &Scene, view: &SettingsPanelView<'_>, name: &str) {
            if let Ok(dir) = std::env::var("SCHIM_PREVIEW_DIR")
                && view.viewport_logical.0 == SETTINGS_WINDOW_WIDTH
            {
                let gpu = crate::GpuContext::global().unwrap();
                let (w, h) = (
                    (view.viewport_logical.0 * view.scale_factor) as u32,
                    (view.viewport_logical.1 * view.scale_factor) as u32,
                );
                let tex = gpu.render_scene_to_texture(scene, w, h, None).unwrap();
                let rgba = crate::readback_rgba_texture(&gpu, &tex, w, h).unwrap();
                let frame = schim_core::RgbaFrame::new(w, h, view.scale_factor, rgba).unwrap();
                std::fs::write(
                    format!("{dir}/{name}.png"),
                    crate::encode_png(&frame).unwrap(),
                )
                .unwrap();
            }
        }
        let mut scene = Scene::new();
        let mut text_engine = TextEngine::new();
        let shortcuts = ShortcutConfig::default();
        let mut view = SettingsPanelView {
            viewport_logical: (SETTINGS_WINDOW_WIDTH, SETTINGS_WINDOW_HEIGHT),
            scale_factor: 1.5,
            dark: false,
            active_category: SettingsCategory::General,
            values: sample_values(&shortcuts),
            app_version: env!("CARGO_PKG_VERSION"),
            update_status: &UpdateStatus::Idle,
            update_notes_range: None,
            optional_components: &[],
            restart_needed: false,
            dock_restart_pending: false,
            gpu_restart_pending: false,
            open_dropdown: None,
            recording_slot: None,
            hovered_button: None,
            os_conflict_slots: &[],
            logs: &[],
            body_scroll_y: 0.0,
            log_scroll_y: 0.0,
            status_message: "",
            status_saved: false,
            status_is_error: false,
        };

        for locale in i18n::Locale::ALL {
            i18n::set_locale(locale);
            for size in [(820., 584.), (680., 480.)] {
                for dark in [false, true] {
                    view.active_category = SettingsCategory::Shortcuts;
                    view.open_dropdown = None;
                    view.viewport_logical = size;
                    view.dark = dark;
                    view.body_scroll_y = 0.;
                    let first = draw_settings_panel(&mut scene, &view, &mut text_engine);
                    view.body_scroll_y = first.body_max_scroll;
                    let layout = draw_settings_panel(&mut scene, &view, &mut text_engine);
                    let check = |kind| {
                        let rect = layout
                            .buttons
                            .iter()
                            .find(|b| b.0 == kind)
                            .expect("missing action control")
                            .1;
                        assert_eq!(layout.hit_test(rect.center()), Some(kind));
                    };
                    for slot in ShortcutSlot::PIN_ACTIONS {
                        let binding = shortcuts.pin_gestures(slot).first().copied();
                        check(SettingsButtonKind::SlotPill(slot));
                        check(SettingsButtonKind::PinMouse(slot, binding));
                        if let Some(b) = binding {
                            check(SettingsButtonKind::ClearPinMouse(slot, b));
                        }
                    }
                    save_preview(
                        &scene,
                        &view,
                        &format!("Pins-{locale:?}-{}", if dark { "dark" } else { "light" }),
                    );
                }
            }
            for (cat, id, count) in [
                (SettingsCategory::Capture, DropdownId::CaptureDelay, 4),
                (SettingsCategory::Recording, DropdownId::RecordDelay, 4),
            ] {
                for size in [(820., 584.), (680., 480.)] {
                    view.viewport_logical = size;
                    view.dark = false;
                    view.active_category = cat;
                    view.open_dropdown = None;
                    view.body_scroll_y = 0.;
                    let layout = draw_settings_panel(&mut scene, &view, &mut text_engine);
                    assert!(layout.dropdown_items.is_empty());
                    let mut edge = 0.;
                    for i in 0..count {
                        let key = DropdownOption(id, i);
                        let (_, r) = layout
                            .buttons
                            .iter()
                            .find(|(k, _)| *k == key)
                            .expect("missing delay segment");
                        assert_eq!(layout.hit_test(r.center()), Some(key));
                        assert!(
                            r.bottom() <= layout.body_rect.bottom()
                                && r.y >= layout.body_rect.y
                                && r.x >= edge
                        );
                        edge = r.right();
                    }
                    save_preview(&scene, &view, &format!("{id:?}-{locale:?}"));
                }
            }
        }
    }

    mod grouped;
    mod service_feedback;

    fn service_panel(shortcuts: &ShortcutConfig) -> SettingsPanelView<'_> {
        SettingsPanelView {
            viewport_logical: (SETTINGS_WINDOW_WIDTH, SETTINGS_WINDOW_HEIGHT),
            scale_factor: 1.5,
            dark: false,
            active_category: SettingsCategory::General,
            values: sample_values(shortcuts),
            app_version: env!("CARGO_PKG_VERSION"),
            update_status: &UpdateStatus::Idle,
            update_notes_range: None,
            optional_components: &[],
            restart_needed: false,
            dock_restart_pending: false,
            gpu_restart_pending: false,
            open_dropdown: None,
            recording_slot: None,
            hovered_button: None,
            os_conflict_slots: &[],
            logs: &[],
            body_scroll_y: 0.0,
            log_scroll_y: 0.0,
            status_message: "",
            status_saved: false,
            status_is_error: false,
        }
    }

    #[test]
    fn service_controls_follow_engine_and_clip_to_body() {
        use ServiceField::*;
        use SettingsButtonKind::*;
        let mut scene = Scene::new();
        let mut text_engine = TextEngine::new();
        let shortcuts = ShortcutConfig::default();
        let mut view = service_panel(&shortcuts);
        for locale in i18n::Locale::ALL {
            i18n::set_locale(locale);
            view.status_message = i18n::t().form_dirty;
            for cat in [SettingsCategory::Translation, SettingsCategory::Proxy] {
                view.active_category = cat;
                for (i, mode) in [
                    schim_core::network::ProxyMode::System,
                    schim_core::network::ProxyMode::Direct,
                    schim_core::network::ProxyMode::Custom,
                ]
                .into_iter()
                .enumerate()
                {
                    view.values.service = ServiceView {
                        proxy_mode: mode,
                        engine: i,
                        host: "127.0.0.1",
                        port: "7890",
                        username: schim_core::privacy::mask("example"),
                        password_mask: "•".repeat(12),
                        key_mask: "•".repeat(12),
                        region: "eastasia",
                        url: "https://api.openai.com/v1",
                        model: "gpt-4o-mini",
                        dirty: true,
                        ..Default::default()
                    };
                    for size in [(820., 584.), (680., 480.)] {
                        view.viewport_logical = size;
                        view.dark = cat == SettingsCategory::Proxy;
                        view.body_scroll_y = 0.;
                        let layout = draw_settings_panel(&mut scene, &view, &mut text_engine);
                        let has = |field| {
                            layout
                                .buttons
                                .iter()
                                .any(|(kind, _)| *kind == EditField(field))
                        };
                        assert_eq!(has(Region), cat == SettingsCategory::Translation && i == 1);
                        assert_eq!(has(Url), cat == SettingsCategory::Translation && i == 2);
                        assert_eq!(has(Key), cat == SettingsCategory::Translation && i != 0);
                        assert_eq!(has(Password), cat == SettingsCategory::Proxy && i == 2);
                        for (kind, r) in &layout.buttons {
                            assert_eq!(
                                layout.hit_test(r.center()),
                                Some(*kind),
                                "{cat:?} {kind:?}"
                            );
                        }
                        view.body_scroll_y = layout.body_max_scroll;
                        let layout = draw_settings_panel(&mut scene, &view, &mut text_engine);
                        for action in [SaveService, RevertService, TestService] {
                            let r = layout
                                .buttons
                                .iter()
                                .find(|(kind, _)| *kind == action)
                                .unwrap()
                                .1;
                            assert_eq!(layout.hit_test(r.center()), Some(action));
                            assert!(
                                r.bottom()
                                    <= if action == TestService {
                                        layout.body_rect.bottom() + 0.01
                                    } else {
                                        size.1
                                    }
                            );
                        }
                        if let Ok(dir) = std::env::var("SCHIM_PREVIEW_DIR")
                            && i == 2
                            && size.0 == 820.
                        {
                            let gpu = crate::GpuContext::global().unwrap();
                            let (w, h) = (
                                (size.0 * view.scale_factor) as u32,
                                (size.1 * view.scale_factor) as u32,
                            );
                            let tex = gpu.render_scene_to_texture(&scene, w, h, None).unwrap();
                            let rgba = crate::readback_rgba_texture(&gpu, &tex, w, h).unwrap();
                            let frame =
                                schim_core::RgbaFrame::new(w, h, view.scale_factor, rgba).unwrap();
                            std::fs::write(
                                format!("{dir}/{cat:?}-{locale:?}.png"),
                                crate::encode_png(&frame).unwrap(),
                            )
                            .unwrap();
                        }
                    }
                }
            }
        }
    }
}
