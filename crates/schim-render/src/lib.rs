//! Singleton GPU (wgpu + vello + parley + WGSL filters) rendering pipeline for Schim.

pub mod canvas;
pub mod context;
pub mod export;
pub mod filters;
pub mod overlays;
pub mod settings_view;
pub mod text;

use thiserror::Error;

pub use vello::{kurbo, peniko, wgpu, Scene};

pub use canvas::{
    draw_annotations, draw_capture_overlay, draw_pin_editing_toolbar, estimate_pin_toolbar_height,
    frame_to_image_brush, shared_frame_to_image_brush, CaptureOverlayView, ToolbarButtonKind, ToolbarButtonRect, ToolbarLayout,
};
pub use context::{GpuContext, WindowSurface};
pub use export::{encode_png, export_document_png, export_document_rgba, readback_rgba_texture};
pub use filters::{rgba_to_brush, FilterPipelineCache, ResolvedFilters};
pub use overlays::{
    draw_ocr_overlay, draw_pin_window, draw_recording_hud, HudButtonKind, HudLayout,
    PinActionKind, PinOverlayLayout, PinWindowView, RecordingHudView,
};
pub use settings_view::{
    draw_settings_panel, SettingsButtonKind, SettingsLayout, SettingsPanelView,
    SETTINGS_WINDOW_HEIGHT, SETTINGS_WINDOW_WIDTH,
};
pub use text::TextEngine;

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
