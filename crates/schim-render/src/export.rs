//! 1:1 physical-resolution GPU offscreen compositor for clipboard copy and PNG export.

use schim_core::{RgbaFrame, SchimDocument};
use vello::kurbo::Affine;
use vello::peniko::Color;
use vello::{wgpu, AaConfig, RenderParams, Scene};

use crate::canvas::draw_annotations;
use crate::context::GpuContext;
use crate::filters::{rgba_to_brush, FilterPipelineCache};
use crate::text::TextEngine;
use crate::RenderError;

/// Composites `doc` (cropped base frame + GPU WGSL Mosaic/Blur + 1:1 Retina vector annotations)
/// onto an offscreen `Rgba8Unorm` texture and reads back tightly packed RGBA8 pixels.
pub fn export_document_rgba(
    gpu: &GpuContext,
    filters: &mut FilterPipelineCache,
    text_engine: &mut TextEngine,
    doc: &mut SchimDocument,
) -> Result<RgbaFrame, RenderError> {
    let full_frame = doc
        .ensure_base_frame()
        .map_err(|e| RenderError::Export(e.to_string()))?;

    let cropped = full_frame
        .crop(doc.crop_rect)
        .map_err(|e| RenderError::Export(e.to_string()))?;
    if doc.annotations.is_empty() {
        return Ok(cropped);
    }
    let resolved_filters = filters.prepare_for_document(doc, &full_frame)?;
    let out_w = cropped.width;
    let out_h = cropped.height;
    let scale = full_frame.scale_factor.max(0.1);
    let crop_logical = doc.crop_logical_rect();

    let mut scene = Scene::new();
    let cropped_brush = rgba_to_brush(cropped.data, out_w, out_h);
    scene.draw_image(&cropped_brush, Affine::IDENTITY);

    let logical_to_export_phys = Affine::scale(f64::from(scale))
        * Affine::translate((-f64::from(crop_logical.x), -f64::from(crop_logical.y)));

    draw_annotations(
        &mut scene,
        doc,
        &resolved_filters,
        text_engine,
        scale,
        logical_to_export_phys,
        None,
        false,
    );

    let out_tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("schim-export-target"),
        size: wgpu::Extent3d {
            width: out_w,
            height: out_h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let out_view = out_tex.create_view(&wgpu::TextureViewDescriptor::default());

    {
        let mut renderer = gpu
            .renderer
            .lock()
            .map_err(|_| RenderError::Vello("renderer mutex poisoned".into()))?;
        renderer
            .render_to_texture(
                &gpu.device,
                &gpu.queue,
                &scene,
                &out_view,
                &RenderParams {
                    base_color: Color::TRANSPARENT,
                    width: out_w,
                    height: out_h,
                    antialiasing_method: AaConfig::Area,
                },
            )
            .map_err(|e| RenderError::Vello(e.to_string()))?;
    }

    let bytes = readback_rgba_texture(gpu, &out_tex, out_w, out_h)?;
    RgbaFrame::new(out_w, out_h, scale, bytes).map_err(|e| RenderError::Export(e.to_string()))
}

/// Composites `doc` at 1:1 physical resolution and encodes a Retina-aware PNG byte vector.
pub fn export_document_png(
    gpu: &GpuContext,
    filters: &mut FilterPipelineCache,
    text_engine: &mut TextEngine,
    doc: &mut SchimDocument,
) -> Result<Vec<u8>, RenderError> {
    let frame = export_document_rgba(gpu, filters, text_engine, doc)?;
    encode_png(&frame)
}

pub fn encode_png(frame: &RgbaFrame) -> Result<Vec<u8>, RenderError> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, frame.width, frame.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let ppm = ((72.0 * frame.scale_factor) / 0.0254).round().max(1.0) as u32;
        encoder.set_pixel_dims(Some(png::PixelDimensions {
            xppu: ppm,
            yppu: ppm,
            unit: png::Unit::Meter,
        }));
        let mut writer = encoder
            .write_header()
            .map_err(|e| RenderError::Export(e.to_string()))?;
        writer
            .write_image_data(&frame.data)
            .map_err(|e| RenderError::Export(e.to_string()))?;
    }
    Ok(out)
}

/// Reads back an `Rgba8Unorm` texture using a 256-byte row-aligned staging buffer.
pub fn readback_rgba_texture(
    gpu: &GpuContext,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, RenderError> {
    let unpadded_bytes_per_row = width * 4;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let padded_bytes_per_row = unpadded_bytes_per_row.div_ceil(align) * align;
    let buffer_size = u64::from(padded_bytes_per_row) * u64::from(height);

    let staging = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("schim-readback-staging"),
        size: buffer_size,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("schim-readback-enc"),
        });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &staging,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_bytes_per_row),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    gpu.queue.submit(Some(encoder.finish()));

    let slice = staging.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |res| {
        let _ = tx.send(res);
    });
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| RenderError::Export(format!("gpu poll failed: {e}")))?;
    rx.recv()
        .map_err(|e| RenderError::Export(format!("map channel failed: {e}")))?
        .map_err(|e| RenderError::Export(format!("buffer map failed: {e}")))?;

    let mapped = slice
        .get_mapped_range()
        .map_err(|e| RenderError::Export(format!("get_mapped_range failed: {e}")))?;
    let mut pixels = Vec::with_capacity((unpadded_bytes_per_row as usize) * (height as usize));
    for row in 0..height as usize {
        let start = row * (padded_bytes_per_row as usize);
        pixels.extend_from_slice(&mapped[start..start + (unpadded_bytes_per_row as usize)]);
    }
    drop(mapped);
    staging.unmap();
    Ok(pixels)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use schim_core::{
        AnnotationNode, ArrowStyle, ColorRgba, FilterRegion, PhysicalRect, PointF, RectF,
        RgbaFrame, SchimDocument, StrokeFillStyle, TextStyle,
    };

    use super::*;

    #[test]
    fn export_pipeline_renders_annotations_mosaic_blur_and_cjk_text_to_png() {
        let gpu = GpuContext::global().expect("Metal GPU context should initialize");
        let mut filters = FilterPipelineCache::new(Arc::clone(&gpu));
        let mut text_engine = TextEngine::new();

        // Create a 320x240 @2x gradient frame (160x120 logical)
        let w = 320u32;
        let h = 240u32;
        let mut bg = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                bg[i] = ((x * 255) / w) as u8;
                bg[i + 1] = ((y * 255) / h) as u8;
                bg[i + 2] = 60;
                bg[i + 3] = 255;
            }
        }
        let frame = Arc::new(RgbaFrame::new(w, h, 2.0, bg).unwrap());
        let mut doc = SchimDocument::new(1, frame, PhysicalRect::new(20, 20, 240, 180));

        doc.add_node(AnnotationNode::Rect {
            id: 0,
            bounds: RectF::new(20.0, 20.0, 60.0, 40.0),
            style: StrokeFillStyle {
                stroke_color: ColorRgba::RED,
                stroke_width: 3.0,
                fill_color: None,
            },
            radius: 6.0,
        });
        doc.add_node(AnnotationNode::Arrow {
            id: 0,
            start: PointF::new(30.0, 75.0),
            end: PointF::new(100.0, 75.0),
            ctrl: None,
            style: ArrowStyle {
                color: ColorRgba::GREEN,
                stroke_width: 3.0,
                head_size: 12.0,
            },
        });
        doc.add_node(AnnotationNode::Mosaic {
            id: 0,
            region: FilterRegion::Rect(RectF::new(85.0, 20.0, 35.0, 35.0)),
            block_size: 8,
        });
        doc.add_node(AnnotationNode::Blur {
            id: 0,
            region: FilterRegion::Rect(RectF::new(20.0, 82.0, 40.0, 20.0)),
            sigma: 6.0,
        });
        doc.add_node(AnnotationNode::StepCounter {
            id: 0,
            center: PointF::new(110.0, 95.0),
            index: 1,
            radius: 11.0,
            color: ColorRgba::BLUE,
        });
        doc.add_node(AnnotationNode::Text {
            id: 0,
            origin: PointF::new(18.0, 45.0),
            content: "你好 Schim".into(),
            font: TextStyle {
                font_size: 16.0,
                color: ColorRgba::WHITE,
                ..Default::default()
            },
            box_width: None,
        });

        let png_bytes = export_document_png(&gpu, &mut filters, &mut text_engine, &mut doc)
            .expect("GPU export should produce PNG");
        assert!(png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(png_bytes.len() > 200);
    }
}
