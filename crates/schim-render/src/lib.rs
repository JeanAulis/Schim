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
mod theme;
pub mod toolbar;
pub mod tooltip;
pub mod whats_new_view;

use thiserror::Error;

pub use vello::{Scene, kurbo, peniko, wgpu};

pub use canvas::{CaptureOverlayView, draw_annotations, draw_capture_overlay};
pub use context::{BaseDraw, BaseLayer, GpuContext, WindowSurface, set_preferred_gpu_power};
pub use export::{
    encode_jpeg, encode_jpeg_rgb_to_writer, encode_jpeg_rgb_to_writer_ex, encode_png,
    encode_png_to_writer, encode_screenshot, encode_screenshot_to_writer, export_document_png,
    export_document_rgba, export_document_screenshot, readback_rgba_texture,
};
pub use filters::{FilterImage, FilterPipelineCache, ResolvedFilters};
pub use overlays::{
    HudButtonKind, HudLayout, PinActionKind, PinOverlayLayout, PinWindowView,
    RECORDING_DONE_HUD_HEIGHT, RECORDING_DONE_HUD_WIDTH, RecordingDoneButtonKind,
    RecordingDoneHudLayout, RecordingDoneHudView, RecordingHudView, ScrollHudButtonKind,
    ScrollHudLayout, ScrollHudView, ScrollWarning, draw_ocr_overlay, draw_pin_window,
    draw_recording_done_hud, draw_recording_hud, draw_scroll_capture_hud, pin_base_dest_phys,
};
pub use scratch::ScratchStats;
pub use settings_view::{
    DirectoryTarget, DropdownId, SETTINGS_WINDOW_HEIGHT, SETTINGS_WINDOW_MIN_HEIGHT,
    SETTINGS_WINDOW_MIN_WIDTH, SETTINGS_WINDOW_WIDTH, SettingsButtonKind, SettingsLayout,
    SettingsPanelView, SettingsValuesView, draw_settings_panel, settings_window_bg,
};
pub use text::TextEngine;
pub use toolbar::{
    PIN_TOOLBAR_MIN_WIDTH, ToolbarButtonKind, ToolbarButtonRect, ToolbarControls, ToolbarLayout,
    estimate_pin_toolbar_height, estimate_pin_toolbar_height_for,
};
pub use tooltip::{ToolbarSurface, pin_action_tooltip, toolbar_tooltip};
pub use whats_new_view::{
    WHATS_NEW_HEIGHT, WHATS_NEW_MIN_HEIGHT, WHATS_NEW_MIN_WIDTH, WHATS_NEW_WIDTH,
    WhatsNewButtonKind, WhatsNewLayout, WhatsNewState, WhatsNewView, draw_whats_new_panel,
    whats_new_window_bg,
};

/// The catalog is process-wide. Keep other bilingual tests from changing
/// language halfway through a frame, and restore the old one on unwind.
#[cfg(test)]
fn test_locale(locale: schim_core::i18n::Locale) -> impl Drop {
    use schim_core::i18n;
    use std::sync::{Mutex, MutexGuard};

    static LANGUAGE: Mutex<()> = Mutex::new(());
    struct Guard {
        previous: i18n::Locale,
        _lock: MutexGuard<'static, ()>,
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            i18n::set_locale(self.previous);
        }
    }

    let lock = LANGUAGE.lock().unwrap_or_else(|err| err.into_inner());
    let previous = i18n::locale();
    i18n::set_locale(locale);
    Guard {
        previous,
        _lock: lock,
    }
}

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
