//! Singleton wgpu device/queue, vello renderer, GPU-resident screenshot layers, and the
//! compositor that puts them on screen.
//!
//! Memory model: the captured screenshot lives in its own [`BaseLayer`] texture and is
//! sampled directly by the composite pass. vello only renders the (small, mostly
//! transparent) annotation/UI layer on top, so full-screen pixels never enter vello's image
//! atlas or its CPU-side image cache. When the app goes idle, [`GpuContext::release_global`]
//! lets the whole context go (device, queue, vello renderer, pipelines), so the menu-bar
//! daemon holds no GPU state between captures. While windows are open, vello's scratch
//! buffers are sized to what our scenes use rather than upstream's fixed ~165 MiB; see
//! [`crate::scratch`].

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use bytemuck::{Pod, Zeroable};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use schim_core::{GpuPowerPreference, PhysicalRect, RectF, RgbaFrame};
use vello::wgpu;
use vello::{AaConfig, AaSupport, RenderParams, Renderer, RendererOptions, Scene};

use crate::RenderError;
use crate::scratch::{ScratchBudget, ScratchStats, Verdict};

/// CPU wall time in microseconds, without forcing a GPU fence or a display sync.
#[derive(Default)]
pub struct SurfaceTimings {
    pub vello: u64,
    pub acquire: u64,
    pub encode: u64,
    pub submit: u64,
    pub present: u64,
}

static GLOBAL_GPU: Mutex<Option<Arc<GpuContext>>> = Mutex::new(None);
static NEXT_LAYER_ID: AtomicU64 = AtomicU64::new(1);
static PREFERRED_GPU_POWER: AtomicU8 = AtomicU8::new(0);

/// Sets the GPU adapter power preference used when [`GpuContext::global`] lazily initializes.
pub fn set_preferred_gpu_power(pref: GpuPowerPreference) {
    let code = match pref {
        GpuPowerPreference::HighPerformance => 0,
        GpuPowerPreference::LowPower => 1,
    };
    PREFERRED_GPU_POWER.store(code, Ordering::Relaxed);
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct CompositeParams {
    dest: [f32; 4],
    src: [f32; 4],
    has_base: u32,
    _pad: [u32; 3],
}

/// A screenshot (or a region of one) uploaded once to the GPU and sampled in place.
pub struct BaseLayer {
    id: u64,
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    width: u32,
    height: u32,
    origin: (u32, u32),
    scale_factor: f32,
}

impl BaseLayer {
    pub(crate) fn from_texture(texture: wgpu::Texture, scale_factor: f32) -> Self {
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            id: NEXT_LAYER_ID.fetch_add(1, Ordering::Relaxed),
            width: texture.width(),
            height: texture.height(),
            origin: (0, 0),
            scale_factor,
            _texture: texture,
            view,
        }
    }

    pub fn full_draw(&self) -> BaseDraw<'_> {
        let rect = RectF::new(0., 0., self.width as f32, self.height as f32);
        BaseDraw {
            layer: self,
            dest: rect,
            src: rect,
        }
    }

    /// Uploads the whole `frame`.
    pub fn from_frame(gpu: &GpuContext, frame: &RgbaFrame) -> Self {
        Self::upload(
            gpu,
            frame,
            PhysicalRect::new(0, 0, frame.width, frame.height),
        )
    }

    /// Uploads only `region` (physical pixels) of `frame`, straight from the frame's rows,
    /// without building an intermediate CPU crop.
    pub fn from_frame_region(
        gpu: &GpuContext,
        frame: &RgbaFrame,
        region: PhysicalRect,
    ) -> Result<Self, RenderError> {
        let r = region.clamp_to_bounds(frame.width, frame.height);
        if r.width == 0 || r.height == 0 {
            return Err(RenderError::Export("base layer region is empty".into()));
        }
        Ok(Self::upload(gpu, frame, r))
    }

    fn upload(gpu: &GpuContext, frame: &RgbaFrame, r: PhysicalRect) -> Self {
        let (x, y) = (r.x.max(0) as u32, r.y.max(0) as u32);
        let size = wgpu::Extent3d {
            width: r.width.max(1),
            height: r.height.max(1),
            depth_or_array_layers: 1,
        };
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("schim-base-layer"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let offset = (u64::from(y) * u64::from(frame.width) + u64::from(x)) * 4;
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &frame.data,
            wgpu::TexelCopyBufferLayout {
                offset,
                bytes_per_row: Some(frame.width * 4),
                rows_per_image: Some(size.height),
            },
            size,
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            id: NEXT_LAYER_ID.fetch_add(1, Ordering::Relaxed),
            _texture: texture,
            view,
            width: size.width,
            height: size.height,
            origin: (x, y),
            scale_factor: frame.scale_factor,
        }
    }

    /// Process-unique identity, used to key derived GPU resources (filter passes).
    pub fn id(&self) -> u64 {
        self.id
    }
    pub fn width(&self) -> u32 {
        self.width
    }
    pub fn height(&self) -> u32 {
        self.height
    }
    /// Top-left of this layer inside the document's full base frame, in physical pixels.
    pub fn origin(&self) -> (u32, u32) {
        self.origin
    }
    pub fn scale_factor(&self) -> f32 {
        self.scale_factor
    }
    pub(crate) fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// Draws the whole layer into `dest` (target pixels), stretching if sizes differ.
    pub fn placement(&self, dest: RectF) -> BaseDraw<'_> {
        BaseDraw {
            layer: self,
            dest,
            src: RectF::new(0.0, 0.0, self.width as f32, self.height as f32),
        }
    }
}

/// How a [`BaseLayer`] is mapped into the render target for one frame.
#[derive(Clone, Copy)]
pub struct BaseDraw<'a> {
    pub layer: &'a BaseLayer,
    /// Destination in target pixels.
    pub dest: RectF,
    /// Source in base-layer texture pixels.
    pub src: RectF,
}

/// Global singleton GPU context shared across all capture overlays and pin windows.
pub struct GpuContext {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// Render through [`Self::render_scene_to_surface`] / [`Self::render_scene_to_texture`]:
    /// `Renderer::render_to_texture` would pool vello's fixed ~165 MiB of scratch buffers.
    pub renderer: Mutex<Renderer>,
    /// Capacities of vello's scratch buffers; only touched with `renderer` locked.
    scratch: Mutex<ScratchBudget>,
    /// `SCHIM_VELLO_SCRATCH=fixed`: render with vello's upstream fixed scratch buffers.
    fixed_scratch: bool,
    composite_bgl: wgpu::BindGroupLayout,
    composite_layout: wgpu::PipelineLayout,
    composite_shader: wgpu::ShaderModule,
    composite_pipelines: Mutex<HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>>,
    base_sampler: wgpu::Sampler,
    dummy_base: wgpu::TextureView,
}

fn renderer_options() -> RendererOptions {
    RendererOptions {
        use_cpu: false,
        antialiasing_support: AaSupport::area_only(),
        // Compile vello's pipelines on all cores: the context is rebuilt on the first
        // capture after each idle release, so this sits on the capture path.
        num_init_threads: None,
        pipeline_cache: None,
    }
}

impl GpuContext {
    /// Returns the application-wide shared GPU context, creating it if none is alive.
    ///
    /// A failed initialization is not cached, so a later call retries.
    pub fn global() -> Result<Arc<Self>, RenderError> {
        let mut slot = GLOBAL_GPU
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(ctx) = slot.as_ref() {
            return Ok(Arc::clone(ctx));
        }
        let fixed_scratch = std::env::var("SCHIM_VELLO_SCRATCH").is_ok_and(|v| v == "fixed");
        let ctx = Self::init_inner(fixed_scratch)?;
        *slot = Some(Arc::clone(&ctx));
        Ok(ctx)
    }

    /// Drops the shared handle kept by [`GpuContext::global`]. The context (Metal device,
    /// queue and their command-buffer pools, vello's renderer, every pipeline) is freed once
    /// the last other `Arc` goes too; the next [`GpuContext::global`] call builds a new one,
    /// warm from the system shader cache.
    pub fn release_global() {
        let taken = GLOBAL_GPU
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        if let Some(ctx) = taken {
            // Let in-flight work retire so the dropped resources are actually returned.
            let _ = ctx.device.poll(wgpu::PollType::wait_indefinitely());
        }
    }

    fn init_inner(fixed_scratch: bool) -> Result<Arc<Self>, RenderError> {
        let started = Instant::now();
        let backends = wgpu::Backends::from_env().unwrap_or_default();
        let flags = wgpu::InstanceFlags::from_build_config().with_env();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            display: None,
            backends,
            flags,
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            backend_options: wgpu::BackendOptions::from_env_or_default(),
        });

        let power_preference = match PREFERRED_GPU_POWER.load(Ordering::Relaxed) {
            1 => wgpu::PowerPreference::LowPower,
            _ => wgpu::PowerPreference::HighPerformance,
        };
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference,
            compatible_surface: None,
            force_fallback_adapter: false,
            ..Default::default()
        }))
        .map_err(|e| RenderError::GpuInit(format!("no compatible GPU adapter: {e}")))?;

        let features = adapter.features();
        let maybe = wgpu::Features::CLEAR_TEXTURE | wgpu::Features::PIPELINE_CACHE;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("schim-gpu-device"),
            required_features: features & maybe,
            required_limits: wgpu::Limits::default(),
            #[cfg(target_os = "windows")]
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        }))
        .map_err(|e| RenderError::GpuInit(format!("request_device failed: {e}")))?;

        let renderer = Renderer::new(&device, renderer_options())
            .map_err(|e| RenderError::Vello(format!("vello Renderer::new failed: {e}")))?;
        let limits = device.limits();
        let scratch = ScratchBudget::new(
            limits
                .max_storage_buffer_binding_size
                .min(limits.max_buffer_size),
        );
        if fixed_scratch {
            tracing::warn!("SCHIM_VELLO_SCRATCH=fixed: using vello's fixed scratch buffers");
        }

        let composite_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("schim-composite-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let composite_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("schim-composite-layout"),
            bind_group_layouts: &[Some(&composite_bgl)],
            immediate_size: 0,
        });
        let composite_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("schim-composite-shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/composite.wgsl").into()),
        });
        let base_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("schim-base-sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let dummy_base = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("schim-dummy-base"),
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor::default());

        tracing::info!(
            adapter = %adapter.get_info().name,
            ms = started.elapsed().as_millis() as u64,
            "initialized shared wgpu context"
        );
        Ok(Arc::new(Self {
            instance,
            adapter,
            device,
            queue,
            renderer: Mutex::new(renderer),
            scratch: Mutex::new(scratch),
            fixed_scratch,
            composite_bgl,
            composite_layout,
            composite_shader,
            composite_pipelines: Mutex::new(HashMap::new()),
            base_sampler,
            dummy_base,
        }))
    }

    pub fn adapter_name(&self) -> String {
        self.adapter.get_info().name
    }

    /// How vello's scratch buffers are currently sized, and how much the renders used.
    pub fn scratch_stats(&self) -> ScratchStats {
        self.scratch
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .stats()
    }

    #[cfg(test)]
    fn force_scratch_sizes(&self, sizes: vello::BumpBufferSizes) {
        self.scratch
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .force_sizes(sizes);
    }

    /// Bytes of GPU buffers vello keeps pooled between renders (its scratch buffers among
    /// them).
    pub fn pooled_buffer_bytes(&self) -> u64 {
        self.renderer
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pooled_buffer_bytes()
    }

    /// Creates a window rendering surface from an owned `'static` target (e.g. `Arc<winit::window::Window>`).
    pub fn create_surface_from_target(
        &self,
        target: impl Into<wgpu::SurfaceTarget<'static>>,
        width: u32,
        height: u32,
    ) -> Result<WindowSurface<'static>, RenderError> {
        let surface = self
            .instance
            .create_surface(target)
            .map_err(|e| RenderError::Surface(format!("create_surface failed: {e}")))?;
        self.init_window_surface(surface, width, height)
    }

    /// Creates a window rendering surface bridged with an intermediate `Rgba8Unorm` vello target.
    pub fn create_window_surface<'w, W>(
        &self,
        window: &'w W,
        width: u32,
        height: u32,
    ) -> Result<WindowSurface<'w>, RenderError>
    where
        W: HasWindowHandle + HasDisplayHandle + Sync,
    {
        let target = unsafe {
            wgpu::SurfaceTargetUnsafe::from_window(window)
                .map_err(|e| RenderError::Surface(format!("surface target error: {e}")))?
        };
        let surface = unsafe {
            self.instance
                .create_surface_unsafe(target)
                .map_err(|e| RenderError::Surface(format!("create_surface failed: {e}")))?
        };
        self.init_window_surface(surface, width, height)
    }

    fn init_window_surface<'w>(
        &self,
        surface: wgpu::Surface<'w>,
        width: u32,
        height: u32,
    ) -> Result<WindowSurface<'w>, RenderError> {
        let caps = surface.get_capabilities(&self.adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| {
                matches!(
                    f,
                    wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm
                )
            })
            .or_else(|| caps.formats.first().copied())
            .ok_or_else(|| RenderError::Surface("no supported surface texture formats".into()))?;

        let alpha_mode = caps
            .alpha_modes
            .iter()
            .copied()
            .find(|m| {
                matches!(
                    m,
                    wgpu::CompositeAlphaMode::PreMultiplied
                        | wgpu::CompositeAlphaMode::PostMultiplied
                )
            })
            .unwrap_or(wgpu::CompositeAlphaMode::Auto);

        let w = width.max(1);
        let h = height.max(1);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: w,
            height: h,
            present_mode: wgpu::PresentMode::Fifo,
            color_space: wgpu::SurfaceColorSpace::Auto,
            desired_maximum_frame_latency: 2,
            alpha_mode,
            view_formats: vec![],
        };
        surface.configure(&self.device, &config);

        let layer = VelloTarget::new(&self.device, w, h);
        Ok(WindowSurface {
            surface,
            config,
            layer,
            params: self.create_params_buffer(),
        })
    }

    fn create_params_buffer(&self) -> wgpu::Buffer {
        self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("schim-composite-params"),
            size: std::mem::size_of::<CompositeParams>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    pub fn resize_surface(&self, win_surface: &mut WindowSurface<'_>, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        if win_surface.config.width == w && win_surface.config.height == h {
            return;
        }
        win_surface.config.width = w;
        win_surface.config.height = h;
        win_surface
            .surface
            .configure(&self.device, &win_surface.config);
        win_surface.layer = VelloTarget::new(&self.device, w, h);
    }

    fn composite_pipeline(&self, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
        let mut cache = self
            .composite_pipelines
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        cache
            .entry(format)
            .or_insert_with(|| {
                self.device
                    .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                        label: Some("schim-composite-pipeline"),
                        layout: Some(&self.composite_layout),
                        vertex: wgpu::VertexState {
                            module: &self.composite_shader,
                            entry_point: Some("vs_main"),
                            buffers: &[],
                            compilation_options: Default::default(),
                        },
                        fragment: Some(wgpu::FragmentState {
                            module: &self.composite_shader,
                            entry_point: Some("fs_main"),
                            targets: &[Some(wgpu::ColorTargetState {
                                format,
                                blend: None,
                                write_mask: wgpu::ColorWrites::ALL,
                            })],
                            compilation_options: Default::default(),
                        }),
                        primitive: wgpu::PrimitiveState::default(),
                        depth_stencil: None,
                        multisample: wgpu::MultisampleState::default(),
                        multiview_mask: None,
                        cache: None,
                    })
            })
            .clone()
    }

    fn render_vello(
        &self,
        scene: &Scene,
        target: &VelloTarget,
        base_color: vello::peniko::Color,
    ) -> Result<(), RenderError> {
        /// Bounds the work for one frame; each retry grows some buffer at least 1.5x, and
        /// a scene that jumps from nothing to busy needs about four.
        const MAX_ATTEMPTS: u32 = 12;

        let mut renderer = self
            .renderer
            .lock()
            .map_err(|_| RenderError::Vello("renderer mutex poisoned".into()))?;
        let params = RenderParams {
            base_color,
            width: target.width,
            height: target.height,
            antialiasing_method: AaConfig::Area,
        };
        if self.fixed_scratch {
            return renderer
                .render_to_texture(&self.device, &self.queue, scene, &target.view, &params)
                .map_err(|e| RenderError::Vello(e.to_string()));
        }

        let mut budget = self.scratch.lock().unwrap_or_else(PoisonError::into_inner);
        for _ in 0..MAX_ATTEMPTS {
            let sizes = budget.sizes();
            let bump = renderer
                .render_to_texture_sized(
                    &self.device,
                    &self.queue,
                    scene,
                    &target.view,
                    &params,
                    &sizes,
                )
                .map_err(|e| RenderError::Vello(e.to_string()))?;
            let verdict = budget.record(&bump);
            if verdict != (Verdict::Fit { resized: false }) {
                // Buffers of the old sizes would otherwise stay pooled for good.
                renderer.purge_buffer_pool();
                tracing::debug!(
                    ?verdict,
                    ?bump,
                    sizes = ?budget.sizes(),
                    kib = budget.stats().bytes / 1024,
                    "resized vello scratch buffers"
                );
            }
            match verdict {
                Verdict::Fit { .. } => return Ok(()),
                Verdict::Retry => {}
                Verdict::TooLarge => {
                    return Err(RenderError::Vello(format!(
                        "scene needs more scratch memory than the GPU allows: {bump:?}"
                    )));
                }
            }
        }
        Err(RenderError::Vello(format!(
            "scene still overflowed vello's scratch buffers after {MAX_ATTEMPTS} attempts"
        )))
    }

    /// Encodes the composite pass: `base` (if any) under the vello `layer`, into `target`.
    fn encode_composite(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        layer: &VelloTarget,
        params_buf: &wgpu::Buffer,
        base: Option<BaseDraw<'_>>,
    ) {
        let params = match base {
            Some(b) => {
                let (w, h) = (b.layer.width as f32, b.layer.height as f32);
                CompositeParams {
                    dest: [b.dest.x, b.dest.y, b.dest.right(), b.dest.bottom()],
                    src: [
                        b.src.x / w,
                        b.src.y / h,
                        b.src.right() / w,
                        b.src.bottom() / h,
                    ],
                    has_base: 1,
                    _pad: [0; 3],
                }
            }
            None => CompositeParams {
                dest: [0.0; 4],
                src: [0.0; 4],
                has_base: 0,
                _pad: [0; 3],
            },
        };
        self.queue
            .write_buffer(params_buf, 0, bytemuck::bytes_of(&params));
        let base_view = base.map_or(&self.dummy_base, |b| b.layer.view());
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("schim-composite-bg"),
            layout: &self.composite_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&layer.view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(base_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.base_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: params_buf.as_entire_binding(),
                },
            ],
        });
        let pipeline = self.composite_pipeline(format);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("schim-composite-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Render once directly into a sampleable texture. No CPU pixel readback.
    pub(crate) fn scene_layer(
        &self,
        scene: &Scene,
        width: u32,
        height: u32,
        scale: f32,
    ) -> Result<BaseLayer, RenderError> {
        let target = VelloTarget::new(&self.device, width, height);
        self.render_vello(scene, &target, vello::peniko::Color::TRANSPARENT)?;
        Ok(BaseLayer::from_texture(target._texture, scale))
    }

    /// Renders `scene` over the optional GPU `base` and presents it onto the window swapchain.
    pub fn render_scene_to_surface(
        &self,
        win_surface: &mut WindowSurface<'_>,
        scene: &Scene,
        base_color: vello::peniko::Color,
        base: Option<BaseDraw<'_>>,
    ) -> Result<(), RenderError> {
        self.render_surface_frame(win_surface, scene, base_color, base, None)
            .map(|_| ())
    }

    /// Returns false when the surface was unavailable and present was skipped.
    pub fn render_surface_frame(
        &self,
        win_surface: &mut WindowSurface<'_>,
        scene: &Scene,
        base_color: vello::peniko::Color,
        base: Option<BaseDraw<'_>>,
        timings: Option<&mut SurfaceTimings>,
    ) -> Result<bool, RenderError> {
        let start = timings.as_ref().map(|_| Instant::now());
        let elapsed = || start.map_or(0, |t| t.elapsed().as_micros() as u64);
        self.render_vello(scene, &win_surface.layer, base_color)?;

        let vello = elapsed();
        let frame = match win_surface.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                win_surface
                    .surface
                    .configure(&self.device, &win_surface.config);
                match win_surface.surface.get_current_texture() {
                    wgpu::CurrentSurfaceTexture::Success(frame)
                    | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
                    reason @ (wgpu::CurrentSurfaceTexture::Timeout
                    | wgpu::CurrentSurfaceTexture::Occluded) => {
                        tracing::debug!(
                            ?reason,
                            acquire_us = elapsed() - vello,
                            "surface unavailable after reconfigure"
                        );
                        return Ok(false);
                    }
                    other => {
                        return Err(RenderError::Surface(format!(
                            "surface acquire failed after reconfigure: {other:?}"
                        )));
                    }
                }
            }
            reason @ (wgpu::CurrentSurfaceTexture::Timeout
            | wgpu::CurrentSurfaceTexture::Occluded) => {
                tracing::debug!(
                    ?reason,
                    acquire_us = elapsed() - vello,
                    "surface not ready; frame skipped"
                );
                return Ok(false);
            }
            other => {
                return Err(RenderError::Surface(format!(
                    "surface acquire error: {other:?}"
                )));
            }
        };

        let acquired = elapsed();
        let frame_view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("schim-composite-encoder"),
            });
        self.encode_composite(
            &mut encoder,
            &frame_view,
            win_surface.config.format,
            &win_surface.layer,
            &win_surface.params,
            base,
        );
        let commands = encoder.finish();
        let encoded = elapsed();
        self.queue.submit(Some(commands));
        let submitted = elapsed();
        self.queue.present(frame);
        if let Some(t) = timings {
            *t = SurfaceTimings {
                vello,
                acquire: acquired - vello,
                encode: encoded - acquired,
                submit: submitted - encoded,
                present: elapsed() - submitted,
            };
        }
        Ok(true)
    }

    /// Renders `scene` over the optional `base` into a fresh `Rgba8Unorm` texture of
    /// `width`×`height` (usable as a copy source for readback).
    pub fn render_scene_to_texture(
        &self,
        scene: &Scene,
        width: u32,
        height: u32,
        base: Option<BaseDraw<'_>>,
    ) -> Result<wgpu::Texture, RenderError> {
        let layer = VelloTarget::new(&self.device, width, height);
        self.render_vello(scene, &layer, vello::peniko::Color::TRANSPARENT)?;
        let out = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("schim-offscreen-target"),
            size: wgpu::Extent3d {
                width: layer.width,
                height: layer.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let out_view = out.create_view(&wgpu::TextureViewDescriptor::default());
        let params = self.create_params_buffer();
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("schim-offscreen-encoder"),
            });
        self.encode_composite(
            &mut encoder,
            &out_view,
            wgpu::TextureFormat::Rgba8Unorm,
            &layer,
            &params,
            base,
        );
        self.queue.submit(Some(encoder.finish()));
        Ok(out)
    }
}

/// vello's storage-texture output for one render target.
struct VelloTarget {
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    width: u32,
    height: u32,
}

impl VelloTarget {
    fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let (width, height) = (width.max(1), height.max(1));
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("schim-vello-target"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            _texture: texture,
            view,
            width,
            height,
        }
    }
}

/// Per-window GPU swapchain surface + intermediate `Rgba8Unorm` vello layer.
pub struct WindowSurface<'w> {
    pub surface: wgpu::Surface<'w>,
    pub config: wgpu::SurfaceConfiguration,
    layer: VelloTarget,
    params: wgpu::Buffer,
}

#[cfg(test)]
mod tests {
    use schim_core::{ColorRgba, PointF};
    use vello::kurbo::{Affine, Circle, Stroke};
    use vello::peniko::Color;

    use super::*;
    use crate::{TextEngine, readback_rgba_texture};

    #[test]
    fn overflowing_render_is_redone_with_larger_scratch_buffers() {
        // Contexts of our own, so other tests' renders do not resize the buffers meanwhile.
        let gpu = GpuContext::init_inner(false).expect("Metal GPU context");
        let upstream = GpuContext::init_inner(true).expect("Metal GPU context");
        let mut text = TextEngine::new();
        let mut scene = Scene::new();
        for i in 0..24 {
            text.draw_text(
                &mut scene,
                "Schim scratch buffers 内存 0123456789",
                PointF::new(6.0, 4.0 + i as f32 * 16.0),
                13.0,
                ColorRgba::WHITE,
                None,
                Affine::IDENTITY,
            );
        }
        for i in 0..60 {
            let c = Circle::new((20.0 + 8.0 * f64::from(i), 200.0), 6.0 + f64::from(i % 7));
            let color = Color::from_rgba8(255, (i * 4) as u8, 0, 255);
            scene.stroke(&Stroke::new(1.5), Affine::IDENTITY, color, None, &c);
        }
        let (w, h) = (512, 400);
        let render = |gpu: &GpuContext| {
            let tex = gpu
                .render_scene_to_texture(&scene, w, h, None)
                .expect("render");
            readback_rgba_texture(gpu, &tex, w, h).expect("readback")
        };

        let reference = render(&upstream);
        let fits = render(&gpu);
        assert_eq!(
            gpu.scratch_stats().retries,
            0,
            "the scene fits the base sizes"
        );
        gpu.force_scratch_sizes(vello::BumpBufferSizes::MIN);
        let redone = render(&gpu);

        let stats = gpu.scratch_stats();
        assert!(stats.retries > 0, "{stats:?}");
        assert!(
            stats.peak_used.lines > vello::BumpBufferSizes::MIN.lines,
            "{stats:?}"
        );
        let lit = reference
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[3] > 0)
            .count();
        assert!(lit > 2000, "reference render drew only {lit} pixels");
        for (name, img) in [("fitting", &fits), ("redone", &redone)] {
            let max_diff = reference
                .iter()
                .zip(img)
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap_or(0);
            assert!(
                max_diff <= 2,
                "{name} render differs from upstream by {max_diff}"
            );
        }
    }
}
