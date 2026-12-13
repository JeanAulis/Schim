//! Singleton GPU (wgpu + vello + parley + WGSL filters) rendering pipeline for Schim.

pub mod canvas;
pub mod context;
pub mod export;
pub mod filters;
mod icons;
pub mod overlays;
mod scratch;
pub mod settings_view;
pub mod text;
pub mod toolbar;
pub mod tooltip;

use thiserror::Error;

pub use vello::{Scene, kurbo, peniko, wgpu};

pub use canvas::{CaptureOverlayView, draw_annotations, draw_capture_overlay};
pub use context::{BaseDraw, BaseLayer, GpuContext, WindowSurface, set_preferred_gpu_power};
pub use export::{
    encode_jpeg, encode_jpeg_rgb_to_writer, encode_png, encode_screenshot, export_document_png,
    export_document_rgba, export_document_screenshot, readback_rgba_texture,
};
pub use filters::{FilterImage, FilterPipelineCache, ResolvedFilters};
pub use overlays::{
    HudButtonKind, HudLayout, PinActionKind, PinOverlayLayout, PinWindowView, RecordingHudView,
    ScrollHudButtonKind, ScrollHudLayout, ScrollHudView, draw_ocr_overlay, draw_pin_window,
    draw_recording_hud, draw_scroll_capture_hud, pin_base_dest_phys,
};
pub use scratch::ScratchStats;
pub use settings_view::{
    DirectoryTarget, DropdownId, SETTINGS_WINDOW_HEIGHT, SETTINGS_WINDOW_MIN_HEIGHT,
    SETTINGS_WINDOW_MIN_WIDTH, SETTINGS_WINDOW_WIDTH, SettingsButtonKind, SettingsLayout,
    SettingsPanelView, SettingsValuesView, draw_settings_panel, settings_window_bg,
};
pub use text::TextEngine;
pub use toolbar::{
    PIN_TOOLBAR_MIN_WIDTH, ToolbarButtonKind, ToolbarButtonRect, ToolbarLayout,
    estimate_pin_toolbar_height,
};
pub use tooltip::{ToolbarSurface, pin_action_tooltip, toolbar_tooltip};

#[derive(Debug, Error)]
pub enum RenderError {
    #[error("GPU initialization failed: {0}")]
    GpuInit(String),
    #[error("window surface error: {0}")]
    Surface(String),
    #[error("vello render error: {0}")]
    Vello(String),
    #[error("export failed: {0}")]
    Export(String),
}
