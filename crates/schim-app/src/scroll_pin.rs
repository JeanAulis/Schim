//! Read-only pin backed by the frozen lossless scroll strips.
use schim_core::{LogicalRect, RectF, ScrollStitcher};
use schim_pal::platform::place_and_configure_pin_window;
use schim_render::{BaseDraw, BaseLayer, GpuContext, Scene, WindowSurface, peniko};
use std::{
    cell::Cell,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};
use winit::{
    dpi::{LogicalPosition, LogicalSize},
    event::{MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::ActiveEventLoop,
    keyboard::{Key, NamedKey},
    window::Window,
};

#[derive(Default)]
struct View {
    // Physical destination pixels per native source pixel.
    zoom: f64,
    offset: [f64; 2],
    cursor: [f64; 2],
}
impl View {
    fn origin(&self, size: [u32; 2], image: [u32; 2]) -> [f64; 2] {
        std::array::from_fn(|i| {
            ((size[i] as f64 - image[i] as f64 * self.zoom) * 0.5)
                .max(0.)
                .floor()
        })
    }
    fn zoom_to(&mut self, z: f64, size: [u32; 2], image: [u32; 2]) {
        self.zoom_at(z, size, image, self.cursor);
    }
    fn zoom_center(&mut self, z: f64, size: [u32; 2], image: [u32; 2]) {
        self.zoom_at(z, size, image, size.map(|n| n as f64 / 2.));
    }
    fn zoom_at(&mut self, z: f64, size: [u32; 2], image: [u32; 2], anchor: [f64; 2]) {
        self.constrain(size, image);
        let old = self.origin(size, image);
        let prev = self.zoom;
        self.zoom = z;
        let new = self.origin(size, image);
        for i in 0..2 {
            self.offset[i] += (anchor[i] - old[i]) / prev - (anchor[i] - new[i]) / z;
        }
        self.constrain(size, image);
    }
    fn constrain(&mut self, size: [u32; 2], image: [u32; 2]) {
        for i in 0..2 {
            self.offset[i] =
                self.offset[i].clamp(0., (image[i] as f64 - size[i] as f64 / self.zoom).max(0.));
        }
    }
}

#[derive(Default)]
struct Gesture {
    dragging: Rc<Cell<bool>>,
    shift: bool,
}
impl Gesture {
    fn reset(&mut self) {
        self.shift = false;
        self.dragging.set(false);
    }
}
#[derive(Default)]
struct Retry {
    deadline: Option<Instant>,
    attempts: u8,
    occluded: bool,
}

impl Retry {
    fn set_occluded(&mut self, occluded: bool) {
        *self = Self {
            occluded,
            ..Default::default()
        };
    }

    fn after_frame(&mut self, presented: bool, now: Instant) {
        if presented {
            self.attempts = 0;
            self.deadline = None;
        } else if !self.occluded && self.deadline.is_none() && self.attempts < 8 {
            self.deadline = Some(now + Duration::from_millis(16 << self.attempts.min(5)));
            self.attempts += 1;
        }
    }

    fn poll_retry(&mut self, now: Instant, redraw: impl FnOnce()) -> Option<Instant> {
        let at = self.deadline?;
        if now < at {
            return Some(at);
        }
        self.deadline = None;
        redraw();
        None
    }
}

pub struct ScrollPin {
    pub window: Arc<Window>,
    surface: WindowSurface<'static>,
    image: Arc<ScrollStitcher>,
    tile: Option<(u32, u32, BaseLayer)>,
    view: View,
    gesture: Gesture,
    retry: Retry,
}
impl ScrollPin {
    pub fn create(
        events: &ActiveEventLoop,
        gpu: &GpuContext,
        image: Arc<ScrollStitcher>,
        region: LogicalRect,
    ) -> Result<Self, String> {
        let scale = image.scale_factor().max(1.) as f64;
        let w = region.width.min(2048. / scale).max(40.);
        let h = region
            .height
            .min(image.total_height() as f64 / scale)
            .min(1600. / scale)
            .max(40.);
        let attrs = Window::default_attributes()
            .with_title("Schim Scroll Pin")
            .with_decorations(false)
            .with_resizable(false)
            .with_inner_size(LogicalSize::new(w, h))
            .with_position(LogicalPosition::new(region.x, region.y));
        #[cfg(target_os = "macos")]
        let attrs = {
            use winit::platform::macos::WindowAttributesExtMacOS;
            attrs.with_accepts_first_mouse(true)
        };
        let window = Arc::new(events.create_window(attrs).map_err(|e| e.to_string())?);
        place_and_configure_pin_window(
            &*window,
            Some(LogicalRect::new(region.x, region.y, w, h)),
            true,
            false,
            1.,
        )
        .map_err(|e| e.to_string())?;
        let size = window.inner_size();
        let surface = gpu
            .create_surface_from_target(window.clone(), size.width.max(1), size.height.max(1))
            .map_err(|e| e.to_string())?;
        let mut pin = Self {
            window,
            surface,
            image,
            tile: None,
            view: View {
                zoom: 1.,
                ..Default::default()
            },
            gesture: Gesture::default(),
            retry: Retry::default(),
        };
        #[cfg(windows)]
        schim_pal::platform::watch_pan(&*pin.window, pin.gesture.dragging.clone())
            .map_err(|e| e.to_string())?;
        pin.render(gpu)?;
        pin.window.request_redraw();
        Ok(pin)
    }

    pub fn poll_retry(&mut self, now: Instant) -> Option<Instant> {
        self.retry.poll_retry(now, || self.window.request_redraw())
    }

    fn render(&mut self, gpu: &GpuContext) -> Result<(), String> {
        let size = self.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return Ok(());
        }
        let dims = [self.image.width(), self.image.total_height()];
        // A DPI change can increase the physical viewport on another monitor.
        let limit = gpu.device.limits().max_texture_dimension_2d;
        let min_zoom = size.width.max(size.height) as f64 / (limit - 2) as f64;
        if self.view.zoom < min_zoom {
            self.view.zoom_to(min_zoom, [size.width, size.height], dims);
        }
        self.view.constrain([size.width, size.height], dims);
        let z = self.view.zoom;
        let [x, y] = self
            .view
            .offset
            .map(|v| if z == 1. { v.round() } else { v });

        let w = (size.width as f64 / z)
            .min(dims[0] as f64)
            .min(limit as f64 - 2.);
        let h = (size.height as f64 / z)
            .min(dims[1] as f64)
            .min(limit as f64 - 2.);
        let right = ((x + w).ceil() as u32).min(dims[0]);
        let bottom = ((y + h).ceil() as u32).min(dims[1]);
        if !self.tile.as_ref().is_some_and(|(a, b, t)| {
            *a <= x as u32 && *b <= y as u32 && *a + t.width() >= right && *b + t.height() >= bottom
        }) {
            // Overscan avoids decoding again on each small pan.
            let axis = |start: f64, end: u32, total: u32| {
                let pad = 128.min((limit - (end - start as u32)) / 2);
                let origin = (start as u32).saturating_sub(pad);
                (origin, end.saturating_add(pad).min(total) - origin)
            };
            let (a, tw) = axis(x, right, dims[0]);
            let (b, th) = axis(y, bottom, dims[1]);
            let frame = self
                .image
                .viewport_frame(a, b, tw, th)
                .map_err(|e| e.to_string())?;
            self.tile = Some((a, b, BaseLayer::from_frame(gpu, &frame)));
        }
        let (a, b, layer) = self.tile.as_ref().unwrap();
        let [dx, dy] = self.view.origin([size.width, size.height], dims);
        let dw = (w * z).round().max(1.);
        let dh = (h * z).round().max(1.);
        let draw = BaseDraw {
            layer,
            src: RectF::new(
                (x - *a as f64) as f32,
                (y - *b as f64) as f32,
                w as f32,
                h as f32,
            ),
            dest: RectF::new(dx as f32, dy as f32, dw as f32, dh as f32),
        };
        // The scene overlays the image. Leave the image rectangle clear.
        use schim_render::kurbo::{Affine, Rect, Shape, Stroke};
        let mut scene = Scene::new();
        let outer = Rect::new(0., 0., size.width as f64, size.height as f64);
        let mut bars = outer.to_path(0.1);
        bars.extend(Rect::new(dx, dy, dx + dw, dy + dh).to_path(0.1));
        scene.fill(
            peniko::Fill::EvenOdd,
            Affine::IDENTITY,
            peniko::Color::from_rgb8(32, 32, 34),
            None,
            &bars,
        );
        scene.stroke(
            &Stroke::new(1.),
            Affine::IDENTITY,
            peniko::Color::from_rgb8(90, 90, 94),
            None,
            &outer.inset(-0.5),
        );
        let presented = gpu
            .render_surface_frame(
                &mut self.surface,
                &scene,
                peniko::Color::TRANSPARENT,
                Some(draw),
                None,
            )
            .map_err(|e| e.to_string())?;
        self.retry.after_frame(presented, Instant::now());
        Ok(())
    }

    pub fn handle(&mut self, gpu: &GpuContext, event: WindowEvent) -> bool {
        let size = self.window.inner_size();
        let size = [size.width, size.height];
        let dims = [self.image.width(), self.image.total_height()];
        match event {
            WindowEvent::Occluded(hidden) => {
                self.retry.set_occluded(hidden);
                if hidden {
                    return false;
                }
            }
            WindowEvent::CloseRequested => return true,
            WindowEvent::RedrawRequested if self.retry.occluded => return false,
            WindowEvent::RedrawRequested => {
                if let Err(e) = self.render(gpu) {
                    tracing::warn!("scroll pin: {e}");
                }
                return false;
            }
            WindowEvent::Resized(s) if s.width > 0 && s.height > 0 => {
                gpu.resize_surface(&mut self.surface, s.width, s.height)
            }
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state,
                ..
            } => {
                if state.is_pressed() {
                    self.gesture.shift =
                        schim_pal::platform::shift_pressed().unwrap_or(self.gesture.shift);
                }
                self.gesture
                    .dragging
                    .set(state.is_pressed() && !self.gesture.shift);
                #[cfg(windows)]
                schim_pal::platform::capture_pan(&*self.window, self.gesture.dragging.get());
                if self.gesture.shift && state.is_pressed() {
                    let _ = self.window.drag_window();
                    self.gesture.reset();
                }
            }
            WindowEvent::ModifiersChanged(m) => self.gesture.shift = m.state().shift_key(),
            WindowEvent::Focused(false) => {
                self.gesture.reset();
                #[cfg(windows)]
                schim_pal::platform::capture_pan(&*self.window, false);
            }
            WindowEvent::MouseInput {
                button: MouseButton::Right,
                state,
                ..
            } if state.is_pressed() => return true,
            WindowEvent::CursorMoved { position, .. } => {
                let next = [position.x, position.y];
                let old = std::mem::replace(&mut self.view.cursor, next);
                if !self.gesture.dragging.get() {
                    return false;
                }
                for i in 0..2 {
                    self.view.offset[i] += (old[i] - next[i]) / self.view.zoom;
                }
                self.view.constrain(size, dims);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let steps = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y as f64,
                    MouseScrollDelta::PixelDelta(p) => p.y / self.window.scale_factor() / 100.,
                };
                self.view.zoom_to(
                    (self.view.zoom * 1.15_f64.powf(steps)).clamp(0.5, 8.),
                    size,
                    dims,
                );
            }
            WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() => {
                match event.logical_key.as_ref() {
                    Key::Named(NamedKey::Escape) => return true,
                    Key::Character("0") => self.view.zoom_center(1., size, dims),
                    Key::Character("+" | "=") => {
                        self.view
                            .zoom_center((self.view.zoom * 1.2).min(8.), size, dims)
                    }
                    Key::Character("-") => {
                        self.view
                            .zoom_center((self.view.zoom / 1.2).max(0.5), size, dims)
                    }
                    _ => return false,
                }
            }
            _ => return false,
        }
        self.window.request_redraw();
        false
    }
}

#[test]
fn zoom_preserves_anchor_and_clamps_long_tail() {
    let mut view = View {
        zoom: 1.,
        cursor: [90., 200.],
        offset: [0., 90000.],
    };
    view.zoom_to(2., [800, 1200], [900, 92000]);
    assert_eq!(view.offset, [45., 90100.]);
    view.zoom_to(1., [800, 1200], [900, 92000]);
    view.constrain([800, 1200], [400, 91000]);
    assert_eq!(view.offset, [0., 89800.]);
}

#[test]
fn centered_zoom_anchor() {
    let mut v = View {
        zoom: 0.5,
        cursor: [120., 100.],
        ..Default::default()
    };
    assert_eq!(v.origin([200; 2], [200; 2]), [50.; 2]);
    v.zoom_to(2., [200; 2], [200; 2]);
    assert_eq!(v.offset, [80., 50.]);
}

#[test]
fn gesture_reset_clears_modifiers_and_pan() {
    let mut gesture = Gesture {
        shift: true,
        dragging: Rc::new(Cell::new(true)),
    };
    gesture.reset();
    assert!(!gesture.shift && !gesture.dragging.get());
}

#[test]
fn center_zoom_clips_stale_pan_first() {
    let mut view = View {
        zoom: 1.,
        offset: [-50., 1000.],
        cursor: [0.; 2],
    };
    view.zoom_center(2., [100; 2], [200; 2]);
    assert_eq!(view.offset, [25., 125.]);
}

#[test]
fn skipped_frames_stop_after_eight_retries_until_success() {
    let mut r = Retry::default();
    let mut now = Instant::now();
    let mut draws = 0;
    for ms in [16, 32, 64, 128, 256, 512, 512, 512] {
        r.after_frame(false, now);
        let due = now + Duration::from_millis(ms);
        assert_eq!(r.poll_retry(now, || panic!()), Some(due));
        now = due;
        assert_eq!(r.poll_retry(now, || draws += 1), None);
    }
    assert_eq!(draws, 8);
    r.after_frame(false, now);
    assert_eq!(r.poll_retry(now, || panic!()), None);
    r.after_frame(true, now);
    r.after_frame(false, now);
    assert_eq!(r.deadline, Some(now + Duration::from_millis(16)));
}

#[test]
fn occlusion_cancels_pending_and_suppresses_late_retries() {
    let mut r = Retry::default();
    let now = Instant::now();
    r.after_frame(false, now);
    assert!(r.deadline.is_some());
    r.set_occluded(true);
    r.after_frame(false, now);
    assert_eq!(
        r.poll_retry(now + Duration::from_secs(1), || panic!()),
        None
    );
    r.set_occluded(false);
    r.after_frame(false, now);
    assert_eq!(r.deadline, Some(now + Duration::from_millis(16)));
}
