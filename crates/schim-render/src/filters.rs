//! WGSL GPU Compute pipelines for real-time Mosaic and Kawase Gaussian Blur filters.

use std::collections::HashMap;
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use schim_core::{AnnotationNode, DocId, RgbaFrame, SchimDocument};
use vello::peniko::{Blob, ImageAlphaType, ImageBrush, ImageData, ImageFormat};
use vello::wgpu;

use crate::context::GpuContext;
use crate::export::readback_rgba_texture;
use crate::RenderError;

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct MosaicParams {
    width: u32,
    height: u32,
    block_size: u32,
    _pad: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct BlurParams {
    width: u32,
    height: u32,
    offset: f32,
    _pad: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum FilterKey {
    Mosaic { doc_id: DocId, rev: u64, block_size: u32 },
    Blur { doc_id: DocId, rev: u64, sigma_tenths: u32 },
}

/// Runs and caches GPU WGSL Mosaic and Kawase Blur passes over `SchimDocument` base frames.
pub struct FilterPipelineCache {
    gpu: Arc<GpuContext>,
    mosaic_pipeline: wgpu::ComputePipeline,
    mosaic_bgl: wgpu::BindGroupLayout,
    blur_pipeline: wgpu::ComputePipeline,
    blur_bgl: wgpu::BindGroupLayout,
    linear_sampler: wgpu::Sampler,
    cache: HashMap<FilterKey, ImageBrush>,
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
            cache: HashMap::new(),
        }
    }

    pub fn clear(&mut self) {
        self.cache.clear();
    }

    /// Ensures cached GPU-filtered `ImageBrush` layers exist for every `Mosaic` and `Blur` node.
    pub fn prepare_for_document(
        &mut self,
        doc: &SchimDocument,
        frame: &RgbaFrame,
    ) -> Result<ResolvedFilters, RenderError> {
        let rev = doc.base_frame.revision();
        let mut mosaics = HashMap::new();
        let mut blurs = HashMap::new();

        for node in &doc.annotations {
            match node {
                AnnotationNode::Mosaic { block_size, .. } => {
                    let phys_block = ((*block_size as f32) * frame.scale_factor)
                        .round()
                        .max(4.0) as u32;
                    let key = FilterKey::Mosaic {
                        doc_id: doc.id,
                        rev,
                        block_size: phys_block,
                    };
                    if !self.cache.contains_key(&key) {
                        let brush = self.run_mosaic_pass(frame, phys_block)?;
                        self.cache.insert(key, brush);
                    }
                    if let Some(b) = self.cache.get(&key) {
                        mosaics.insert(*block_size, b.clone());
                    }
                }
                AnnotationNode::Blur { sigma, .. } => {
                    let tenths = (sigma * 10.0).round().max(10.0) as u32;
                    let key = FilterKey::Blur {
                        doc_id: doc.id,
                        rev,
                        sigma_tenths: tenths,
                    };
                    if !self.cache.contains_key(&key) {
                        let brush = self.run_kawase_blur_pass(frame, *sigma)?;
                        self.cache.insert(key, brush);
                    }
                    if let Some(b) = self.cache.get(&key) {
                        blurs.insert(tenths, b.clone());
                    }
                }
                _ => {}
            }
        }

        Ok(ResolvedFilters { mosaics, blurs })
    }

    fn upload_rgba_texture(&self, frame: &RgbaFrame) -> wgpu::Texture {
        let tex = self.gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("schim-filter-src"),
            size: wgpu::Extent3d {
                width: frame.width,
                height: frame.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        self.gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &frame.data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(frame.width * 4),
                rows_per_image: Some(frame.height),
            },
            wgpu::Extent3d {
                width: frame.width,
                height: frame.height,
                depth_or_array_layers: 1,
            },
        );
        tex
    }

    fn create_rw_texture(&self, width: u32, height: u32) -> wgpu::Texture {
        self.gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("schim-filter-rw"),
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

    fn run_mosaic_pass(
        &self,
        frame: &RgbaFrame,
        block_size: u32,
    ) -> Result<ImageBrush, RenderError> {
        let src_tex = self.upload_rgba_texture(frame);
        let dst_tex = self.create_rw_texture(frame.width, frame.height);
        let src_view = src_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let dst_view = dst_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let params = MosaicParams {
            width: frame.width,
            height: frame.height,
            block_size,
            _pad: 0,
        };
        let ubo = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("schim-mosaic-ubo"),
            size: std::mem::size_of::<MosaicParams>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.gpu
            .queue
            .write_buffer(&ubo, 0, bytemuck::bytes_of(&params));

        let bg = self
            .gpu
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("schim-mosaic-bg"),
                layout: &self.mosaic_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&src_view),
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
            pass.dispatch_workgroups(frame.width.div_ceil(8), frame.height.div_ceil(8), 1);
        }
        self.gpu.queue.submit(Some(encoder.finish()));

        let bytes = readback_rgba_texture(&self.gpu, &dst_tex, frame.width, frame.height)?;
        Ok(rgba_to_brush(bytes, frame.width, frame.height))
    }

    fn run_kawase_blur_pass(
        &self,
        frame: &RgbaFrame,
        sigma: f32,
    ) -> Result<ImageBrush, RenderError> {
        let mut ping = self.upload_rgba_texture(frame);
        let mut pong = self.create_rw_texture(frame.width, frame.height);

        let scale = frame.scale_factor.max(1.0);
        let base_step = (sigma * scale * 0.25).clamp(1.0, 6.0);
        let offsets = [0.0f32, base_step, base_step * 2.0, base_step * 3.0];

        for offset in offsets {
            let src_view = ping.create_view(&wgpu::TextureViewDescriptor::default());
            let dst_view = pong.create_view(&wgpu::TextureViewDescriptor::default());
            let params = BlurParams {
                width: frame.width,
                height: frame.height,
                offset,
                _pad: 0.0,
            };
            let ubo = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("schim-blur-ubo"),
                size: std::mem::size_of::<BlurParams>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.gpu
                .queue
                .write_buffer(&ubo, 0, bytemuck::bytes_of(&params));

            let bg = self
                .gpu
                .device
                .create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("schim-blur-bg"),
                    layout: &self.blur_bgl,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&src_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&self.linear_sampler),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::TextureView(&dst_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: ubo.as_entire_binding(),
                        },
                    ],
                });

            let mut encoder = self
                .gpu
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("schim-blur-enc"),
                });
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("schim-blur-pass"),
                    timestamp_writes: None,
                });
                pass.set_pipeline(&self.blur_pipeline);
                pass.set_bind_group(0, &bg, &[]);
                pass.dispatch_workgroups(frame.width.div_ceil(8), frame.height.div_ceil(8), 1);
            }
            self.gpu.queue.submit(Some(encoder.finish()));
            std::mem::swap(&mut ping, &mut pong);
        }

        // After even/4 swaps, the latest output resides in `ping`.
        let bytes = readback_rgba_texture(&self.gpu, &ping, frame.width, frame.height)?;
        Ok(rgba_to_brush(bytes, frame.width, frame.height))
    }
}

/// Pre-resolved GPU filter brushes passed into scene drawing.
#[derive(Default)]
pub struct ResolvedFilters {
    pub mosaics: HashMap<u32, ImageBrush>,
    pub blurs: HashMap<u32, ImageBrush>,
}

pub fn rgba_to_brush(rgba: Vec<u8>, width: u32, height: u32) -> ImageBrush {
    blob_to_brush(Blob::new(Arc::new(rgba)), width, height)
}

pub(crate) fn blob_to_brush(pixels: Blob<u8>, width: u32, height: u32) -> ImageBrush {
    let data = ImageData {
        data: pixels,
        format: ImageFormat::Rgba8,
        alpha_type: ImageAlphaType::Alpha,
        width,
        height,
    };
    ImageBrush::new(data)
}
