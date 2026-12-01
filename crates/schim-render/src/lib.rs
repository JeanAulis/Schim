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

use thiserror::Error;

pub use vello::{kurbo, peniko, wgpu, Scene};

pub use canvas::{draw_annotations, draw_capture_overlay, CaptureOverlayView};
pub use context::{set_preferred_gpu_power, BaseDraw, BaseLayer, GpuContext, WindowSurface};
pub use export::{encode_png, export_document_png, export_document_rgba, readback_rgba_texture};
pub use filters::{FilterImage, FilterPipelineCache, ResolvedFilters};
pub use scratch::ScratchStats;
pub use overlays::{
    draw_ocr_overlay, draw_pin_window, draw_recording_hud, pin_base_dest_phys, HudButtonKind,
    HudLayout, PinActionKind, PinOverlayLayout, PinWindowView, RecordingHudView,
};
pub use settings_view::{
    draw_settings_panel, DirectoryTarget, DropdownId, SettingsButtonKind, SettingsLayout,
    SettingsPanelView, SettingsValuesView, SETTINGS_WINDOW_HEIGHT, SETTINGS_WINDOW_MIN_HEIGHT,
    SETTINGS_WINDOW_MIN_WIDTH, SETTINGS_WINDOW_WIDTH,
};
pub use text::TextEngine;
pub use toolbar::{
    estimate_pin_toolbar_height, ToolbarButtonKind, ToolbarButtonRect, ToolbarLayout,
    PIN_TOOLBAR_MIN_WIDTH,
};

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
