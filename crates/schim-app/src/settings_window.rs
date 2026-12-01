//! GPU-rendered Shortcut Settings window controller and macOS PhysicalKey recorder.

use std::sync::Arc;

use schim_core::i18n;
use schim_core::{
    HotkeyBinding, PointF, ShortcutConfig, ShortcutKey, ShortcutModifiers, ShortcutSlot,
};
use schim_pal::platform::focus_regular_window;
use schim_render::{
    draw_settings_panel, peniko, GpuContext, Scene, SettingsButtonKind, SettingsLayout,
    SettingsPanelView, TextEngine, WindowSurface, SETTINGS_WINDOW_HEIGHT, SETTINGS_WINDOW_WIDTH,
};
use winit::dpi::LogicalSize;
use winit::event::{ElementState, KeyEvent, MouseButton};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};
use winit::window::Window;

pub fn primary_modifier(modifiers: ModifiersState) -> bool {
    if cfg!(windows) { modifiers.control_key() } else { modifiers.super_key() }
}

/// Maps physical ANSI keys (ignoring macOS `Option` dead-key layout transforms) to `ShortcutKey`.
pub fn physical_key_to_shortcut_key(code: KeyCode) -> Option<ShortcutKey> {
    let ch = match code {
        KeyCode::KeyA => 'A',
        KeyCode::KeyB => 'B',
        KeyCode::KeyC => 'C',
        KeyCode::KeyD => 'D',
        KeyCode::KeyE => 'E',
        KeyCode::KeyF => 'F',
        KeyCode::KeyG => 'G',
        KeyCode::KeyH => 'H',
        KeyCode::KeyI => 'I',
        KeyCode::KeyJ => 'J',
        KeyCode::KeyK => 'K',
        KeyCode::KeyL => 'L',
        KeyCode::KeyM => 'M',
        KeyCode::KeyN => 'N',
        KeyCode::KeyO => 'O',
        KeyCode::KeyP => 'P',
        KeyCode::KeyQ => 'Q',
        KeyCode::KeyR => 'R',
        KeyCode::KeyS => 'S',
        KeyCode::KeyT => 'T',
        KeyCode::KeyU => 'U',
        KeyCode::KeyV => 'V',
        KeyCode::KeyW => 'W',
        KeyCode::KeyX => 'X',
        KeyCode::KeyY => 'Y',
        KeyCode::KeyZ => 'Z',
        KeyCode::Digit0 => '0',
        KeyCode::Digit1 => '1',
        KeyCode::Digit2 => '2',
        KeyCode::Digit3 => '3',
        KeyCode::Digit4 => '4',
        KeyCode::Digit5 => '5',
        KeyCode::Digit6 => '6',
        KeyCode::Digit7 => '7',
        KeyCode::Digit8 => '8',
        KeyCode::Digit9 => '9',
        KeyCode::Minus => '-',
        KeyCode::Equal => '=',
        KeyCode::BracketLeft => '[',
        KeyCode::BracketRight => ']',
        KeyCode::Backslash => '\\',
        KeyCode::Semicolon => ';',
        KeyCode::Quote => '\'',
        KeyCode::Comma => ',',
        KeyCode::Period => '.',
        KeyCode::Slash => '/',
        KeyCode::Backquote => '`',
        KeyCode::Space => return Some(ShortcutKey::Space),
        KeyCode::Tab => return Some(ShortcutKey::Tab),
        KeyCode::F1 => return Some(ShortcutKey::F(1)),
        KeyCode::F2 => return Some(ShortcutKey::F(2)),
        KeyCode::F3 => return Some(ShortcutKey::F(3)),
        KeyCode::F4 => return Some(ShortcutKey::F(4)),
        KeyCode::F5 => return Some(ShortcutKey::F(5)),
        KeyCode::F6 => return Some(ShortcutKey::F(6)),
        KeyCode::F7 => return Some(ShortcutKey::F(7)),
        KeyCode::F8 => return Some(ShortcutKey::F(8)),
        KeyCode::F9 => return Some(ShortcutKey::F(9)),
        KeyCode::F10 => return Some(ShortcutKey::F(10)),
        KeyCode::F11 => return Some(ShortcutKey::F(11)),
        KeyCode::F12 => return Some(ShortcutKey::F(12)),
        _ => return None,
    };
    Some(ShortcutKey::Char(ch))
}

/// Converts a `winit` physical key + modifier state into a `HotkeyBinding`.
pub fn key_event_to_binding(
    physical_key: PhysicalKey,
    mods: ModifiersState,
) -> Option<HotkeyBinding> {
    let PhysicalKey::Code(code) = physical_key else {
        return None;
    };
    let key = physical_key_to_shortcut_key(code)?;
    Some(HotkeyBinding {
        modifiers: ShortcutModifiers {
            cmd: mods.super_key(),
            ctrl: mods.control_key(),
            alt: mods.alt_key(),
            shift: mods.shift_key(),
        },
        key,
    })
}

pub enum SettingsOutcome {
    None,
    Redraw,
    ShortcutsUpdated(ShortcutConfig),
    ReloadRequested,
    OpenConfigRequested,
    CloseWindow,
}

/// Interactive GPU-rendered window for customizing global and local keyboard shortcuts.
pub struct SettingsWindow {
    pub window: Arc<Window>,
    win_surface: WindowSurface<'static>,
    scale_factor: f32,
    shortcuts: ShortcutConfig,
    recording_slot: Option<ShortcutSlot>,
    hovered_button: Option<SettingsButtonKind>,
    os_conflict_slots: Vec<ShortcutSlot>,
    status_message: String,
    status_is_error: bool,
    cursor_logical: PointF,
    modifiers: ModifiersState,
    layout: SettingsLayout,
    scene: Scene,
}

impl SettingsWindow {
    pub fn create(
        event_loop: &ActiveEventLoop,
        gpu: &GpuContext,
        shortcuts: ShortcutConfig,
        os_conflict_slots: Vec<ShortcutSlot>,
    ) -> Result<Self, String> {
        let attrs = Window::default_attributes()
            .with_title(i18n::t().settings_window_title)
            .with_resizable(false)
            .with_visible(true)
            .with_inner_size(LogicalSize::new(
                f64::from(SETTINGS_WINDOW_WIDTH),
                f64::from(SETTINGS_WINDOW_HEIGHT),
            ));

        let window = Arc::new(
            event_loop
                .create_window(attrs)
                .map_err(|e| format!("failed to create settings window: {e}"))?,
        );
        let _ = focus_regular_window(&*window);

        let scale_factor = window.scale_factor().max(1.0) as f32;
        let phys = window.inner_size();
        let win_surface = gpu
            .create_surface_from_target(Arc::clone(&window), phys.width.max(1), phys.height.max(1))
            .map_err(|e| e.to_string())?;

        let (status_message, status_is_error) = if os_conflict_slots.is_empty() {
            (i18n::t().settings_status_ready.to_string(), false)
        } else {
            (
                i18n::t().settings_status_some_taken.to_string(),
                true,
            )
        };

        window.request_redraw();

        Ok(Self {
            window,
            win_surface,
            scale_factor,
            shortcuts,
            recording_slot: None,
            hovered_button: None,
            os_conflict_slots,
            status_message,
            status_is_error,
            cursor_logical: PointF::new(0.0, 0.0),
            modifiers: ModifiersState::empty(),
            layout: SettingsLayout::default(),
            scene: Scene::new(),
        })
    }

    pub fn focus(&self) {
        let _ = focus_regular_window(&*self.window);
        self.window.request_redraw();
    }

    pub fn sync_from_app(
        &mut self,
        shortcuts: ShortcutConfig,
        os_conflict_slots: Vec<ShortcutSlot>,
        status_message: String,
        status_is_error: bool,
    ) {
        self.shortcuts = shortcuts;
        self.os_conflict_slots = os_conflict_slots;
        self.recording_slot = None;
        self.status_message = status_message;
        self.status_is_error = status_is_error;
        self.window.request_redraw();
    }

    /// Re-applies the window title after a UI language change.
    pub fn refresh_title(&self) {
        self.window.set_title(i18n::t().settings_window_title);
    }

    pub fn set_os_conflicts(&mut self, os_conflict_slots: Vec<ShortcutSlot>) {
        self.os_conflict_slots = os_conflict_slots;
        if !self.os_conflict_slots.is_empty() {
            self.status_message = i18n::t().settings_status_register_failed.to_string();
            self.status_is_error = true;
        }
        self.window.request_redraw();
    }

    pub fn resize(&mut self, gpu: &GpuContext, phys_w: u32, phys_h: u32) {
        self.scale_factor = self.window.scale_factor().max(1.0) as f32;
        gpu.resize_surface(&mut self.win_surface, phys_w, phys_h);
    }

    pub fn set_modifiers(&mut self, mods: ModifiersState) {
        self.modifiers = mods;
    }

    pub fn render(&mut self, gpu: &GpuContext, text_engine: &mut TextEngine) {
        let phys = self.window.inner_size();
        let s = self.scale_factor.max(0.1);
        let vw = (phys.width as f32 / s).max(SETTINGS_WINDOW_WIDTH);
        let vh = (phys.height as f32 / s).max(SETTINGS_WINDOW_HEIGHT);

        let view = SettingsPanelView {
            viewport_logical: (vw, vh),
            scale_factor: self.scale_factor,
            shortcuts: &self.shortcuts,
            recording_slot: self.recording_slot,
            hovered_button: self.hovered_button,
            os_conflict_slots: &self.os_conflict_slots,
            status_message: &self.status_message,
            status_is_error: self.status_is_error,
        };
        self.layout = draw_settings_panel(&mut self.scene, &view, text_engine);
        if let Err(e) = gpu.render_scene_to_surface(
            &mut self.win_surface,
            &self.scene,
            peniko::Color::from_rgba8(24, 24, 27, 255),
            None,
        ) {
            tracing::error!(error = %e, "settings window render failed");
        }
    }

    pub fn on_cursor_moved(&mut self, phys_x: f64, phys_y: f64) -> SettingsOutcome {
        let s = f64::from(self.scale_factor.max(0.1));
        let pt = PointF::new((phys_x / s) as f32, (phys_y / s) as f32);
        self.cursor_logical = pt;
        let hovered = self.layout.hit_test(pt);
        if hovered != self.hovered_button {
            self.hovered_button = hovered;
            SettingsOutcome::Redraw
        } else {
            SettingsOutcome::None
        }
    }

    pub fn on_mouse_input(&mut self, state: ElementState, button: MouseButton) -> SettingsOutcome {
        if button != MouseButton::Left || state != ElementState::Pressed {
            return SettingsOutcome::None;
        }
        let Some(btn) = self.layout.hit_test(self.cursor_logical) else {
            if self.recording_slot.take().is_some() {
                self.status_message = i18n::t().settings_status_cancelled.to_string();
                self.status_is_error = false;
                return SettingsOutcome::Redraw;
            }
            return SettingsOutcome::None;
        };

        match btn {
            SettingsButtonKind::SlotPill(slot) => {
                if self.recording_slot == Some(slot) {
                    self.recording_slot = None;
                    self.status_message = i18n::t().settings_status_cancelled.to_string();
                    self.status_is_error = false;
                } else {
                    self.recording_slot = Some(slot);
                    self.status_message =
                        i18n::fill(i18n::t().settings_status_recording, &[&slot.label()]);
                    self.status_is_error = false;
                }
                SettingsOutcome::Redraw
            }
            SettingsButtonKind::ResetDefaults => {
                self.recording_slot = None;
                self.shortcuts = ShortcutConfig::default();
                self.status_message = i18n::t().settings_status_reset.to_string();
                self.status_is_error = false;
                SettingsOutcome::ShortcutsUpdated(self.shortcuts.clone())
            }
            SettingsButtonKind::OpenConfigFile => {
                self.recording_slot = None;
                self.status_message = i18n::t().settings_status_opened_config.to_string();
                self.status_is_error = false;
                SettingsOutcome::OpenConfigRequested
            }
            SettingsButtonKind::ReloadFromDisk => {
                self.recording_slot = None;
                SettingsOutcome::ReloadRequested
            }
            SettingsButtonKind::Close => SettingsOutcome::CloseWindow,
        }
    }

    pub fn on_key_input(&mut self, event: &KeyEvent) -> SettingsOutcome {
        if event.state != ElementState::Pressed {
            return SettingsOutcome::None;
        }

        if let Some(slot) = self.recording_slot {
            if matches!(event.physical_key, PhysicalKey::Code(KeyCode::Escape)) {
                self.recording_slot = None;
                self.status_message = i18n::t().settings_status_cancelled.to_string();
                self.status_is_error = false;
                return SettingsOutcome::Redraw;
            }
            let Some(binding) = key_event_to_binding(event.physical_key, self.modifiers) else {
                return SettingsOutcome::None;
            };
            match self.shortcuts.try_set(slot, binding) {
                Ok(()) => {
                    self.recording_slot = None;
                    self.status_message = i18n::fill(
                        i18n::t().settings_status_updated,
                        &[&slot.label(), &binding.display_platform()],
                    );
                    self.status_is_error = false;
                    SettingsOutcome::ShortcutsUpdated(self.shortcuts.clone())
                }
                Err(err) => {
                    self.status_message = err.to_string();
                    self.status_is_error = true;
                    SettingsOutcome::Redraw
                }
            }
        } else {
            match event.physical_key {
                PhysicalKey::Code(KeyCode::Escape) => SettingsOutcome::CloseWindow,
                PhysicalKey::Code(KeyCode::KeyW) if primary_modifier(self.modifiers) => {
                    SettingsOutcome::CloseWindow
                }
                _ => SettingsOutcome::None,
            }
        }
    }
}
