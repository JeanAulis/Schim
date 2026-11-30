//! Singleton wgpu device/queue, vello renderer, and multi-window Metal blit surfaces.

use std::sync::{Arc, Mutex};

use bytemuck::{Pod, Zeroable};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use vello::wgpu;
use vello::{AaConfig, AaSupport, RenderParams, Renderer, RendererOptions, Scene};

use crate::RenderError;

#[cfg(not(target_os = "windows"))]
static GLOBAL_GPU: std::sync::OnceLock<Result<Arc<GpuContext>, String>> = std::sync::OnceLock::new();
#[cfg(target_os = "windows")]
static GLOBAL_GPU: Mutex<std::sync::Weak<GpuContext>> = Mutex::new(std::sync::Weak::new());

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct BlitStub(u32);

/// Global singleton GPU context shared across all capture overlays and pin windows.
pub struct GpuContext {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub renderer: Mutex<Renderer>,
    blit_bgl: wgpu::BindGroupLayout,
    blit_sampler: wgpu::Sampler,
}

impl GpuContext {
    /// Returns (or lazily initializes) the application-wide singleton GPU context.
    pub fn global() -> Result<Arc<Self>, RenderError> {
        #[cfg(target_os = "windows")]
        {
            let mut cache = GLOBAL_GPU.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(context) = cache.upgrade() {
                return Ok(context);
            }
            let context = Self::init_inner()?;
            *cache = Arc::downgrade(&context);
            Ok(context)
        }
        #[cfg(not(target_os = "windows"))]
        match GLOBAL_GPU.get_or_init(|| Self::init_inner().map_err(|e| e.to_string())) {
            Ok(ctx) => Ok(Arc::clone(ctx)),
            Err(msg) => Err(RenderError::GpuInit(msg.clone())),
        }
    }

    fn init_inner() -> Result<Arc<Self>, RenderError> {
        let backends = wgpu::Backends::from_env().unwrap_or_default();
        let flags = wgpu::InstanceFlags::from_build_config().with_env();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            display: None,
            backends,
            flags,
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            backend_options: wgpu::BackendOptions::from_env_or_default(),
        });

        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            ..Default::default()
        }))
        .map_err(|e| RenderError::GpuInit(format!("no compatible GPU adapter: {e}")))?;

        tracing::info!(adapter = %adapter.get_info().name, "initialized singleton wgpu context");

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

        let renderer = Renderer::new(
            &device,
            RendererOptions {
                use_cpu: false,
                antialiasing_support: AaSupport::area_only(),
                num_init_threads: std::num::NonZeroUsize::new(1),
                pipeline_cache: None,
            },
        )
        .map_err(|e| RenderError::Vello(format!("vello Renderer::new failed: {e}")))?;

        let blit_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("schim-blit-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let blit_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("schim-blit-sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        Ok(Arc::new(Self {
            instance,
            adapter,
            device,
            queue,
            renderer: Mutex::new(renderer),
            blit_bgl,
            blit_sampler,
        }))
    }

    pub fn adapter_name(&self) -> String {
        self.adapter.get_info().name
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

        let blit_shader = self
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("schim-blit-shader"),
                source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/blit.wgsl").into()),
            });
        let pipeline_layout = self
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("schim-blit-layout"),
                bind_group_layouts: &[Some(&self.blit_bgl)],
                immediate_size: 0,
            });
        let blit_pipeline = self
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("schim-blit-pipeline"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &blit_shader,
                    entry_point: Some("vs_main"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &blit_shader,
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
            });

        let (vello_texture, vello_view, blit_bg) = self.create_vello_target(w, h);

        Ok(WindowSurface {
            surface,
            config,
            vello_texture,
            vello_view,
            blit_pipeline,
            blit_bg,
        })
    }

    fn create_vello_target(
        &self,
        width: u32,
        height: u32,
    ) -> (wgpu::Texture, wgpu::TextureView, wgpu::BindGroup) {
        let tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("schim-vello-target"),
            size: wgpu::Extent3d {
                width: width.max(1),
                height: height.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("schim-blit-bg"),
            layout: &self.blit_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.blit_sampler),
                },
            ],
        });
        (tex, view, bg)
    }

    pub fn resize_surface(&self, win_surface: &mut WindowSurface<'_>, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        if win_surface.config.width == w && win_surface.config.height == h {
            return;
        }
        win_surface.config.width = w;
        win_surface.config.height = h;
        win_surface.surface.configure(&self.device, &win_surface.config);
        let (tex, view, bg) = self.create_vello_target(w, h);
        win_surface.vello_texture = tex;
        win_surface.vello_view = view;
        win_surface.blit_bg = bg;
    }

    /// Renders a `vello::Scene` and presents it onto the window swapchain surface.
    pub fn render_scene_to_surface(
        &self,
        win_surface: &mut WindowSurface<'_>,
        scene: &Scene,
        base_color: vello::peniko::Color,
    ) -> Result<(), RenderError> {
        let width = win_surface.config.width;
        let height = win_surface.config.height;

        {
            let mut renderer = self
                .renderer
                .lock()
                .map_err(|_| RenderError::Vello("renderer mutex poisoned".into()))?;
            renderer
                .render_to_texture(
                    &self.device,
                    &self.queue,
                    scene,
                    &win_surface.vello_view,
                    &RenderParams {
                        base_color,
                        width,
                        height,
                        antialiasing_method: AaConfig::Area,
                    },
                )
                .map_err(|e| RenderError::Vello(e.to_string()))?;
        }

        let frame = match win_surface.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                win_surface.surface.configure(&self.device, &win_surface.config);
                match win_surface.surface.get_current_texture() {
                    wgpu::CurrentSurfaceTexture::Success(frame)
                    | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
                    wgpu::CurrentSurfaceTexture::Timeout
                    | wgpu::CurrentSurfaceTexture::Occluded => return Ok(()),
                    other => {
                        return Err(RenderError::Surface(format!(
                            "surface acquire failed after reconfigure: {other:?}"
                        )));
                    }
                }
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                return Ok(());
            }
            other => {
                return Err(RenderError::Surface(format!(
                    "surface acquire error: {other:?}"
                )));
            }
        };

        let frame_view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("schim-blit-encoder"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("schim-blit-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &frame_view,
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
            pass.set_pipeline(&win_surface.blit_pipeline);
            pass.set_bind_group(0, &win_surface.blit_bg, &[]);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit(Some(encoder.finish()));
        self.queue.present(frame);
        Ok(())
    }
}

/// Per-window GPU swapchain surface + intermediate `Rgba8Unorm` vello target.
pub struct WindowSurface<'w> {
    pub surface: wgpu::Surface<'w>,
    pub config: wgpu::SurfaceConfiguration,
    pub vello_texture: wgpu::Texture,
    pub vello_view: wgpu::TextureView,
    blit_pipeline: wgpu::RenderPipeline,
    blit_bg: wgpu::BindGroup,
}
