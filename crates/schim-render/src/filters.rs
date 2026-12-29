//! WGSL GPU Compute pipelines for real-time Mosaic and Kawase Gaussian Blur filters.
//!
//! Filter passes run once per (base layer, parameter) on the GPU and their output stays
//! there. Each Mosaic/Blur node is handed to vello as an image that *aliases* just the
//! node's bounding box inside the pass texture (`Renderer::override_image`), so vello's
//! atlas only ever holds region-sized pixels and nothing is read back to the CPU.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use schim_core::{AnnotationNode, NodeId, SchimDocument};
use vello::peniko::{Blob, ImageAlphaType, ImageBrush, ImageData, ImageFormat};
use vello::wgpu;

use crate::RenderError;
use crate::context::{BaseLayer, GpuContext};

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct MosaicParams {
    width: u32,
    height: u32,
    block_size: u32,
    origin_x: u32,
    origin_y: u32,
    start_x: u32,
    start_y: u32,
    _pad: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct BlurParams {
    width: u32,
    height: u32,
    offset: f32,
    start_x: u32,
    start_y: u32,
    _pad: [u32; 3],
}

/// Layer-local work area. Grow in blocks so a brush can move without reallocating every frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct WorkArea {
    x: u32,
    y: u32,
    right: u32,
    bottom: u32,
}

impl WorkArea {
    fn for_node([x, y, w, h]: [u32; 4], layer: &BaseLayer, pass: PassKey) -> Self {
        const BLOCK: u32 = 512;
        // Four bilinear blur passes reach at most 1 + 7 + 13 + 19 pixels.
        // Mosaic samples directly from the full input layer.
        let pad = if matches!(pass, PassKey::Blur { .. }) {
            40
        } else {
            0
        };
        Self {
            x: x.saturating_sub(pad) / BLOCK * BLOCK,
            y: y.saturating_sub(pad) / BLOCK * BLOCK,
            right: ((x + w + pad).div_ceil(BLOCK) * BLOCK).min(layer.width()),
            bottom: ((y + h + pad).div_ceil(BLOCK) * BLOCK).min(layer.height()),
        }
    }

    fn union(self, other: Self) -> Self {
        Self {
            x: self.x.min(other.x),
            y: self.y.min(other.y),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }
}

struct CachedPass {
    area: WorkArea,
    texture: wgpu::Texture,
}

/// One shared filter output per layer and parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum PassKey {
    Mosaic { layer: u64, block_size: u32 },
    Blur { layer: u64, sigma_tenths: u32 },
}

impl PassKey {
    fn layer(self) -> u64 {
        match self {
            Self::Mosaic { layer, .. } | Self::Blur { layer, .. } => layer,
        }
    }
}

/// A vello image aliasing `rect` (layer pixels: x, y, w, h) of a pass texture.
struct NodeImage {
    pass: PassKey,
    area: WorkArea,
    rect: [u32; 4],
    image: ImageData,
}

/// Runs and caches GPU WGSL Mosaic and Kawase Blur passes over base layers.
pub struct FilterPipelineCache {
    gpu: Arc<GpuContext>,
    mosaic_pipeline: wgpu::ComputePipeline,
    mosaic_bgl: wgpu::BindGroupLayout,
    blur_pipeline: wgpu::ComputePipeline,
    blur_bgl: wgpu::BindGroupLayout,
    linear_sampler: wgpu::Sampler,
    passes: HashMap<PassKey, CachedPass>,
    nodes: HashMap<(u64, NodeId), NodeImage>,
}

impl FilterPipelineCache {
    pub fn new(gpu: Arc<GpuContext>) -> Self {
        let device = &gpu.device;

        let mosaic_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("schim-mosaic-shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/mosaic.wgsl").into()),
        });
        let mosaic_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("schim-mosaic-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let mosaic_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("schim-mosaic-layout"),
            bind_group_layouts: &[Some(&mosaic_bgl)],
            immediate_size: 0,
        });
        let mosaic_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("schim-mosaic-pipeline"),
            layout: Some(&mosaic_layout),
            module: &mosaic_shader,
            entry_point: Some("cs_main"),
            compilation_options: Default::default(),
            cache: None,
        });

        let blur_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("schim-kawase-blur-shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/kawase_blur.wgsl").into()),
        });
        let blur_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("schim-blur-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let blur_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("schim-blur-layout"),
            bind_group_layouts: &[Some(&blur_bgl)],
            immediate_size: 0,
        });
        let blur_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("schim-blur-pipeline"),
            layout: Some(&blur_layout),
            module: &blur_shader,
            entry_point: Some("cs_main"),
            compilation_options: Default::default(),
            cache: None,
        });

        let linear_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("schim-blur-sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });

        Self {
            gpu,
            mosaic_pipeline,
            mosaic_bgl,
            blur_pipeline,
            blur_bgl,
            linear_sampler,
            passes: HashMap::new(),
            nodes: HashMap::new(),
        }
    }

    /// A settings alert holds one blurred background while it animates. This
    /// does not allocate a document, annotation, vello override or cache entry.
    pub fn blur_backdrop(
        &self,
        scene: &vello::Scene,
        width: u32,
        height: u32,
        scale: f32,
    ) -> Result<BaseLayer, RenderError> {
        let source = self.gpu.scene_layer(scene, width, height, scale)?;
        let area = WorkArea {
            x: 0,
            y: 0,
            right: source.width(),
            bottom: source.height(),
        };
        Ok(BaseLayer::from_texture(
            self.run_kawase_blur_pass(&source, 3., area),
            scale,
        ))
    }

    /// Drops every cached pass and unregisters every vello image override.
    /// Run before releasing the GPU context so no texture outlives it in this cache.
    pub fn clear(&mut self) {
        self.release_where(|_| true);
    }

    /// Frees all GPU work derived from one base layer (call when its window closes).
    pub fn release_layer(&mut self, layer_id: u64) {
        self.release_where(|layer| layer == layer_id);
    }

    /// Number of cached filter passes (for diagnostics and tests).
    pub fn cached_pass_count(&self) -> usize {
        self.passes.len()
    }

    fn release_where(&mut self, mut pred: impl FnMut(u64) -> bool) {
        let doomed: Vec<_> = self
            .nodes
            .keys()
            .filter(|(layer, _)| pred(*layer))
            .copied()
            .collect();
        if !doomed.is_empty()
            && let Ok(mut renderer) = self.gpu.renderer.lock()
        {
            for key in doomed {
                if let Some(node) = self.nodes.remove(&key) {
                    renderer.override_image(&node.image, None);
                }
            }
        }
        self.passes.retain(|key, _| !pred(key.layer()));
    }

    /// Ensures a GPU filter image exists for every `Mosaic` and `Blur` node of `doc`,
    /// computed from `layer`. Nodes, passes and overrides no longer referenced by `doc`
    /// on this layer are released.
    pub fn prepare_for_document(
        &mut self,
        doc: &SchimDocument,
        layer: &BaseLayer,
    ) -> Result<ResolvedFilters, RenderError> {
        let layer_id = layer.id();
        let scale = layer.scale_factor().max(0.1);
        let mut resolved = ResolvedFilters::default();
        let mut live_nodes = HashSet::new();
        let mut live_passes = HashMap::new();
        let mut regions = Vec::new();

        for node in &doc.annotations {
            let pass = match node {
                AnnotationNode::Mosaic { block_size, .. } => PassKey::Mosaic {
                    layer: layer_id,
                    block_size: ((*block_size as f32) * scale).round().max(4.0) as u32,
                },
                AnnotationNode::Blur { sigma, .. } => PassKey::Blur {
                    layer: layer_id,
                    sigma_tenths: (sigma * 10.0).round().max(10.0) as u32,
                },
                _ => continue,
            };
            let Some(rect) = node_rect_in_layer(node, layer) else {
                continue;
            };
            let area = WorkArea::for_node(rect, layer, pass);
            live_passes
                .entry(pass)
                .and_modify(|a: &mut WorkArea| *a = a.union(area))
                .or_insert(area);
            regions.push((node.id(), pass, rect));
        }

        for (&pass, &required) in &live_passes {
            let mut area = required;
            if let Some(cached) = self.passes.get(&pass) {
                area = area.union(cached.area);
                if area == cached.area {
                    continue;
                }
            }
            let texture = match pass {
                PassKey::Mosaic { block_size, .. } => self.run_mosaic_pass(layer, block_size, area),
                PassKey::Blur { sigma_tenths, .. } => {
                    self.run_kawase_blur_pass(layer, sigma_tenths as f32 / 10.0, area)
                }
            };
            self.passes.insert(pass, CachedPass { area, texture });
        }

        for (id, pass, rect) in regions {
            let cached = &self.passes[&pass];
            let area = cached.area;
            let key = (layer_id, id);
            live_nodes.insert(key);
            let reusable = self
                .nodes
                .get(&key)
                .is_some_and(|n| n.pass == pass && n.rect == rect && n.area == area);
            if !reusable {
                let image = ImageData {
                    data: Blob::new(Arc::new([0u8; 0])),
                    format: ImageFormat::Rgba8,
                    alpha_type: ImageAlphaType::Alpha,
                    width: rect[2],
                    height: rect[3],
                };
                let texture = cached.texture.clone();
                let mut renderer = self
                    .gpu
                    .renderer
                    .lock()
                    .map_err(|_| RenderError::Vello("renderer mutex poisoned".into()))?;
                if let Some(old) = self.nodes.remove(&key) {
                    renderer.override_image(&old.image, None);
                }
                renderer.override_image(
                    &image,
                    Some(wgpu::TexelCopyTextureInfoBase {
                        texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: rect[0] - area.x,
                            y: rect[1] - area.y,
                            z: 0,
                        },
                        aspect: wgpu::TextureAspect::All,
                    }),
                );
                self.nodes.insert(
                    key,
                    NodeImage {
                        pass,
                        rect,
                        area,
                        image,
                    },
                );
            }

            let node_image = &self.nodes[&key];
            let (ox, oy) = layer.origin();
            resolved.nodes.insert(
                id,
                FilterImage {
                    brush: ImageBrush::new(node_image.image.clone()),
                    origin_phys: ((ox + rect[0]) as f32, (oy + rect[1]) as f32),
                },
            );
        }

        // Drop what this layer no longer needs.
        let stale: Vec<_> = self
            .nodes
            .keys()
            .filter(|k| k.0 == layer_id && !live_nodes.contains(*k))
            .copied()
            .collect();
        if !stale.is_empty() {
            let mut renderer = self
                .gpu
                .renderer
                .lock()
                .map_err(|_| RenderError::Vello("renderer mutex poisoned".into()))?;
            for key in stale {
                if let Some(node) = self.nodes.remove(&key) {
                    renderer.override_image(&node.image, None);
                }
            }
        }
        self.passes
            .retain(|key, _| key.layer() != layer_id || live_passes.contains_key(key));

        Ok(resolved)
    }

    fn create_pass_texture(&self, width: u32, height: u32) -> wgpu::Texture {
        self.gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("schim-filter-pass"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    }

    fn run_mosaic_pass(&self, layer: &BaseLayer, block_size: u32, area: WorkArea) -> wgpu::Texture {
        let (w, h) = (area.right - area.x, area.bottom - area.y);
        let dst = self.create_pass_texture(w, h);
        let dst_view = dst.create_view(&wgpu::TextureViewDescriptor::default());
        let (origin_x, origin_y) = layer.origin();
        let params = MosaicParams {
            width: w,
            height: h,
            block_size,
            origin_x,
            origin_y,
            start_x: area.x,
            start_y: area.y,
            _pad: 0,
        };
        let ubo = self.uniform_buffer(bytemuck::bytes_of(&params));
        let bg = self
            .gpu
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("schim-mosaic-bg"),
                layout: &self.mosaic_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(layer.view()),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&dst_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: ubo.as_entire_binding(),
                    },
                ],
            });
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("schim-mosaic-enc"),
            });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("schim-mosaic-pass"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.mosaic_pipeline);
            pass.set_bind_group(0, &bg, &[]);
            pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
        }
        self.gpu.queue.submit(Some(encoder.finish()));
        dst
    }

    fn run_kawase_blur_pass(&self, layer: &BaseLayer, sigma: f32, area: WorkArea) -> wgpu::Texture {
        let (w, h) = (area.right - area.x, area.bottom - area.y);
        let ping = self.create_pass_texture(w, h);
        let pong = self.create_pass_texture(w, h);

        let scale = layer.scale_factor().max(1.0);
        let base_step = (sigma * scale * 0.25).clamp(1.0, 6.0);
        let offsets = [0.0f32, base_step, base_step * 2.0, base_step * 3.0];

        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("schim-blur-enc"),
            });
        // Pass 0 reads the base layer directly; later passes ping-pong between two textures.
        let ping_view = ping.create_view(&wgpu::TextureViewDescriptor::default());
        let pong_view = pong.create_view(&wgpu::TextureViewDescriptor::default());
        let mut src_view: &wgpu::TextureView = layer.view();
        let mut write_ping = true;
        let mut buffers = Vec::with_capacity(offsets.len());
        for offset in offsets {
            let dst_view = if write_ping { &ping_view } else { &pong_view };
            let params = BlurParams {
                width: w,
                height: h,
                offset,
                start_x: if offset == 0.0 { area.x } else { 0 },
                start_y: if offset == 0.0 { area.y } else { 0 },
                _pad: [0; 3],
            };
            let ubo = self.uniform_buffer(bytemuck::bytes_of(&params));
            let bg = self
                .gpu
                .device
                .create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("schim-blur-bg"),
                    layout: &self.blur_bgl,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(src_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&self.linear_sampler),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::TextureView(dst_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: ubo.as_entire_binding(),
                        },
                    ],
                });
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("schim-blur-pass"),
                    timestamp_writes: None,
                });
                pass.set_pipeline(&self.blur_pipeline);
                pass.set_bind_group(0, &bg, &[]);
                pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
            }
            buffers.push(ubo);
            src_view = dst_view;
            write_ping = !write_ping;
        }
        self.gpu.queue.submit(Some(encoder.finish()));
        // Four passes write ping, pong, ping, pong: the result is in `pong`.
        drop(ping);
        pong
    }

    fn uniform_buffer(&self, bytes: &[u8]) -> wgpu::Buffer {
        let ubo = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("schim-filter-ubo"),
            size: bytes.len() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.gpu.queue.write_buffer(&ubo, 0, bytes);
        ubo
    }
}

/// Bounding box of a filter node inside `layer`, in layer pixels `[x, y, w, h]`, padded by
/// 2px for anti-aliased clip edges. `None` when the node lies outside the layer.
fn node_rect_in_layer(node: &AnnotationNode, layer: &BaseLayer) -> Option<[u32; 4]> {
    let b = node.bounding_rect();
    let s = layer.scale_factor().max(0.1);
    let (ox, oy) = layer.origin();
    let x0 = (b.x * s - 2.0 - ox as f32).floor().max(0.0);
    let y0 = (b.y * s - 2.0 - oy as f32).floor().max(0.0);
    let x1 = ((b.right()) * s + 2.0 - ox as f32)
        .ceil()
        .min(layer.width() as f32);
    let y1 = ((b.bottom()) * s + 2.0 - oy as f32)
        .ceil()
        .min(layer.height() as f32);
    if x1 - x0 < 1.0 || y1 - y0 < 1.0 {
        return None;
    }
    Some([x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32])
}

/// A filtered region ready to draw: `brush` covers the node's bounding box, whose
/// top-left sits at `origin_phys` in the document's full-frame physical pixels.
#[derive(Clone)]
pub struct FilterImage {
    pub brush: ImageBrush,
    pub origin_phys: (f32, f32),
}

/// Pre-resolved GPU filter images passed into scene drawing, keyed by annotation node.
#[derive(Default)]
pub struct ResolvedFilters {
    pub nodes: HashMap<NodeId, FilterImage>,
}
