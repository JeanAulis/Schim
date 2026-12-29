//! Scrollable GPU-rendered "What's New" window displaying version-by-version release notes
//! after an in-app update.

use std::sync::Arc;

use schim_core::{PointF, ThemeMode, VersionReleaseNote, i18n};
use schim_pal::platform::focus_regular_window;
use schim_render::{
    GpuContext, Scene, TextEngine, WHATS_NEW_HEIGHT, WHATS_NEW_MIN_HEIGHT, WHATS_NEW_MIN_WIDTH,
    WHATS_NEW_WIDTH, WhatsNewButtonKind, WhatsNewLayout, WhatsNewState, WhatsNewView,
    WindowSurface, draw_whats_new_panel, whats_new_window_bg,
};
use winit::dpi::LogicalSize;
use winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};
use winit::window::{Theme, Window};

pub enum WhatsNewOutcome {
    None,
    Redraw,
    RetryRequested,
    OpenGitHubRequested,
    CloseWindow,
}

fn winit_theme(mode: ThemeMode) -> Option<Theme> {
    match mode {
        ThemeMode::System => None,
        ThemeMode::Light => Some(Theme::Light),
        ThemeMode::Dark => Some(Theme::Dark),
    }
}

pub struct WhatsNewWindow {
    pub window: Arc<Window>,
    win_surface: WindowSurface<'static>,
    scale_factor: f32,
    theme: ThemeMode,
    previous_version: String,
    updated_version: String,
    state: WhatsNewState,
    hovered_button: Option<WhatsNewButtonKind>,
    scroll_y: f32,
    cursor_logical: PointF,
    modifiers: ModifiersState,
    layout: WhatsNewLayout,
    scene: Scene,
}

impl WhatsNewWindow {
    pub fn create(
        event_loop: &ActiveEventLoop,
        gpu: &GpuContext,
        theme: ThemeMode,
        previous_version: String,
        updated_version: String,
    ) -> Result<Self, String> {
        let attrs = Window::default_attributes()
            .with_title(i18n::t().whats_new_window_title)
            .with_theme(winit_theme(theme))
            .with_resizable(true)
            .with_visible(true)
            .with_inner_size(LogicalSize::new(
                f64::from(WHATS_NEW_WIDTH),
                f64::from(WHATS_NEW_HEIGHT),
            ))
            .with_min_inner_size(LogicalSize::new(
                f64::from(WHATS_NEW_MIN_WIDTH),
                f64::from(WHATS_NEW_MIN_HEIGHT),
            ));

        let window = Arc::new(
            event_loop
                .create_window(attrs)
                .map_err(|e| format!("failed to create What's New window: {e}"))?,
        );
        window.set_theme(winit_theme(theme));
        let _ = focus_regular_window(&*window);

        let scale_factor = window.scale_factor().max(1.0) as f32;
        let phys = window.inner_size();
        let win_surface = gpu
            .create_surface_from_target(Arc::clone(&window), phys.width.max(1), phys.height.max(1))
            .map_err(|e| e.to_string())?;
        window.request_redraw();

        Ok(Self {
            window,
            win_surface,
            scale_factor,
            theme,
            previous_version,
            updated_version,
            state: WhatsNewState::Loading,
            hovered_button: None,
            scroll_y: 0.0,
            cursor_logical: PointF::new(0.0, 0.0),
            modifiers: ModifiersState::empty(),
            layout: WhatsNewLayout::default(),
            scene: Scene::new(),
        })
    }

    pub fn focus(&self) {
        self.window.set_minimized(false);
        let _ = focus_regular_window(&*self.window);
        self.window.request_redraw();
    }

    pub fn set_loading(&mut self) {
        self.state = WhatsNewState::Loading;
        self.scroll_y = 0.0;
        self.window.request_redraw();
    }

    pub fn set_loaded(&mut self, notes: Vec<VersionReleaseNote>) {
        self.state = WhatsNewState::Loaded(notes);
        self.scroll_y = 0.0;
        self.window.request_redraw();
    }

    pub fn set_failed(&mut self, reason: String) {
        self.state = WhatsNewState::Failed(reason);
        self.scroll_y = 0.0;
        self.window.request_redraw();
    }

    pub fn sync_appearance(&mut self, theme: ThemeMode) {
        self.theme = theme;
        self.window.set_theme(winit_theme(theme));
        self.window.set_title(i18n::t().whats_new_window_title);
        self.window.request_redraw();
    }

    pub fn resize(&mut self, gpu: &GpuContext, phys_w: u32, phys_h: u32) {
        self.scale_factor = self.window.scale_factor().max(1.0) as f32;
        gpu.resize_surface(&mut self.win_surface, phys_w, phys_h);
    }

    pub fn set_modifiers(&mut self, mods: ModifiersState) {
        self.modifiers = mods;
    }

    fn is_dark(&self) -> bool {
        match self.theme {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::System => !matches!(self.window.theme(), Some(Theme::Light)),
        }
    }

    pub fn render(&mut self, gpu: &GpuContext, text_engine: &mut TextEngine) {
        let phys = self.window.inner_size();
        let s = self.scale_factor.max(0.1);
        let vw = (phys.width as f32 / s).max(WHATS_NEW_MIN_WIDTH);
        let vh = (phys.height as f32 / s).max(WHATS_NEW_MIN_HEIGHT);
        let dark = self.is_dark();

        let view = WhatsNewView {
            viewport_logical: (vw, vh),
            scale_factor: self.scale_factor,
            dark,
            previous_version: &self.previous_version,
            updated_version: &self.updated_version,
            state: &self.state,
            hovered_button: self.hovered_button,
            scroll_y: self.scroll_y,
        };
        self.layout = draw_whats_new_panel(&mut self.scene, &view, text_engine);
        self.scroll_y = self.scroll_y.clamp(0.0, self.layout.body_max_scroll);

        if let Err(e) = gpu.render_scene_to_surface(
            &mut self.win_surface,
            &self.scene,
            whats_new_window_bg(dark),
            None,
        ) {
            tracing::error!(error = %e, "What's New window render failed");
        }
    }

    pub fn on_cursor_moved(&mut self, phys_x: f64, phys_y: f64) -> WhatsNewOutcome {
        let s = f64::from(self.scale_factor.max(0.1));
        let pt = PointF::new((phys_x / s) as f32, (phys_y / s) as f32);
        self.cursor_logical = pt;
        let hovered = self.layout.hit_test(pt);
        if hovered != self.hovered_button {
            self.hovered_button = hovered;
            WhatsNewOutcome::Redraw
        } else {
            WhatsNewOutcome::None
        }
    }

    pub fn on_mouse_wheel(&mut self, delta: MouseScrollDelta) -> WhatsNewOutcome {
        let dy = match delta {
            MouseScrollDelta::LineDelta(_, y) => -y * 28.0,
            MouseScrollDelta::PixelDelta(pos) => -(pos.y as f32) / self.scale_factor.max(0.1),
        };
        if dy.abs() < 0.01 || self.layout.body_max_scroll <= 0.5 {
            return WhatsNewOutcome::None;
        }
        let next = (self.scroll_y + dy).clamp(0.0, self.layout.body_max_scroll);
        if (next - self.scroll_y).abs() > 0.1 {
            self.scroll_y = next;
            WhatsNewOutcome::Redraw
        } else {
            WhatsNewOutcome::None
        }
    }

    pub fn on_mouse_input(&mut self, state: ElementState, button: MouseButton) -> WhatsNewOutcome {
        if button != MouseButton::Left || state != ElementState::Pressed {
            return WhatsNewOutcome::None;
        }
        match self.layout.hit_test(self.cursor_logical) {
            Some(WhatsNewButtonKind::Retry) => WhatsNewOutcome::RetryRequested,
            Some(WhatsNewButtonKind::OpenGitHub) => WhatsNewOutcome::OpenGitHubRequested,
            Some(WhatsNewButtonKind::Close) => WhatsNewOutcome::CloseWindow,
            None => WhatsNewOutcome::None,
        }
    }

    pub fn on_key_input(&mut self, event: &KeyEvent) -> WhatsNewOutcome {
        if event.state != ElementState::Pressed {
            return WhatsNewOutcome::None;
        }
        match event.physical_key {
            PhysicalKey::Code(KeyCode::Escape) => WhatsNewOutcome::CloseWindow,
            PhysicalKey::Code(KeyCode::KeyW)
                if crate::settings_window::primary_modifier(self.modifiers) =>
            {
                WhatsNewOutcome::CloseWindow
            }
            _ => WhatsNewOutcome::None,
        }
    }
}
