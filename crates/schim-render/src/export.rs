//! 1:1 physical-resolution GPU offscreen compositor for clipboard copy and PNG/JPEG export.

use std::io::Write;

use schim_core::{
    PhysicalRect, RectF, RgbaFrame, SchimDocument, ScreenshotExportOptions, ScreenshotFormat,
};
use vello::kurbo::Affine;
use vello::{Scene, wgpu};

use crate::RenderError;
use crate::canvas::draw_annotations;
use crate::context::{BaseDraw, BaseLayer, GpuContext};
use crate::filters::FilterPipelineCache;
use crate::text::TextEngine;

fn layer_covers(layer: &BaseLayer, r: PhysicalRect) -> bool {
    let (ox, oy) = (layer.origin().0 as i32, layer.origin().1 as i32);
    r.x >= ox
        && r.y >= oy
        && r.x + r.width as i32 <= ox + layer.width() as i32
        && r.y + r.height as i32 <= oy + layer.height() as i32
}

/// Composites `doc` (cropped base + GPU Mosaic/Blur + 1:1 Retina vector annotations) on the
/// GPU and reads back tightly packed RGBA8 pixels.
///
/// Pass the window's own `base` layer when it covers the crop (capture overlay, pin) so
/// nothing is re-uploaded and filter passes are shared; otherwise only the crop is uploaded
/// for the duration of the call.
pub fn export_document_rgba(
    gpu: &GpuContext,
    filters: &mut FilterPipelineCache,
    text_engine: &mut TextEngine,
    doc: &mut SchimDocument,
    base: Option<&BaseLayer>,
) -> Result<RgbaFrame, RenderError> {
    // Nothing to composite: a CPU crop is cheaper than a GPU round trip, as long as the full
    // frame is already resident (a compressed pin is better served by its GPU layer).
    if doc.translation.is_empty() && doc.annotations.is_empty() && !doc.base_frame.is_compressed() {
        let full_frame = doc
            .ensure_base_frame()
            .map_err(|e| RenderError::Export(e.to_string()))?;
        return full_frame
            .crop(doc.crop_rect)
            .map_err(|e| RenderError::Export(e.to_string()));
    }

    let temp_layer;
    let (layer, is_temp, crop) = match base {
        // The window's layer already holds every pixel we need: no CPU frame access, so a
        // compressed pin frame is never decompressed just to copy it.
        Some(layer)
            if doc.crop_rect.width > 0
                && doc.crop_rect.height > 0
                && layer_covers(layer, doc.crop_rect) =>
        {
            (layer, false, doc.crop_rect)
        }
        _ => {
            let full_frame = doc
                .ensure_base_frame()
                .map_err(|e| RenderError::Export(e.to_string()))?;
            let crop = doc
                .crop_rect
                .clamp_to_bounds(full_frame.width, full_frame.height);
            if crop.width == 0 || crop.height == 0 {
                return Err(RenderError::Export(format!(
                    "invalid dimensions: {}x{}",
                    crop.width, crop.height
                )));
            }
            temp_layer = BaseLayer::from_frame_region(gpu, &full_frame, crop)?;
            (&temp_layer, true, crop)
        }
    };
    let (out_w, out_h) = (crop.width, crop.height);
    let scale = layer.scale_factor().max(0.1);

    let result = (|| {
        let resolved_filters = filters.prepare_for_document(doc, layer)?;
        let crop_logical = doc.crop_logical_rect();
        let logical_to_export_phys = Affine::scale(f64::from(scale))
            * Affine::translate((-f64::from(crop_logical.x), -f64::from(crop_logical.y)));

        let mut scene = Scene::new();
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

        let (ox, oy) = layer.origin();
        let base_draw = BaseDraw {
            layer,
            dest: RectF::new(0.0, 0.0, out_w as f32, out_h as f32),
            src: RectF::new(
                (crop.x - ox as i32) as f32,
                (crop.y - oy as i32) as f32,
                out_w as f32,
                out_h as f32,
            ),
        };
        let out_tex = gpu.render_scene_to_texture(&scene, out_w, out_h, Some(base_draw))?;
        let bytes = readback_rgba_texture(gpu, &out_tex, out_w, out_h)?;
        RgbaFrame::new(out_w, out_h, scale, bytes).map_err(|e| RenderError::Export(e.to_string()))
    })();

    if is_temp {
        filters.release_layer(layer.id());
    }
    result
}

/// Composites `doc` at 1:1 physical resolution and encodes a Retina-aware PNG byte vector.
pub fn export_document_png(
    gpu: &GpuContext,
    filters: &mut FilterPipelineCache,
    text_engine: &mut TextEngine,
    doc: &mut SchimDocument,
    base: Option<&BaseLayer>,
) -> Result<Vec<u8>, RenderError> {
    let frame = export_document_rgba(gpu, filters, text_engine, doc, base)?;
    encode_png(&frame)
}

/// Composites `doc` at 1:1 physical resolution and encodes using the user's file export format
/// (PNG or JPEG). Clipboard copy should continue using lossless RGBA/PNG.
pub fn export_document_screenshot(
    gpu: &GpuContext,
    filters: &mut FilterPipelineCache,
    text_engine: &mut TextEngine,
    doc: &mut SchimDocument,
    base: Option<&BaseLayer>,
    options: ScreenshotExportOptions,
) -> Result<Vec<u8>, RenderError> {
    let frame = export_document_rgba(gpu, filters, text_engine, doc, base)?;
    encode_screenshot(&frame, options)
}

/// Encodes `frame` into either lossless PNG or lossy JPEG according to `options`.
pub fn encode_screenshot(
    frame: &RgbaFrame,
    options: ScreenshotExportOptions,
) -> Result<Vec<u8>, RenderError> {
    match options.format {
        ScreenshotFormat::Png => encode_png(frame),
        ScreenshotFormat::Jpeg => encode_jpeg(frame, options.jpeg_quality),
    }
}

/// Streams `frame` directly to `writer` as either PNG or JPEG without allocating an intermediate
/// encoded byte buffer.
pub fn encode_screenshot_to_writer<W: Write>(
    frame: &RgbaFrame,
    options: ScreenshotExportOptions,
    writer: W,
) -> Result<(), RenderError> {
    match options.format {
        ScreenshotFormat::Png => encode_png_to_writer(frame, writer),
        ScreenshotFormat::Jpeg => encode_jpeg_rgba_to_writer(
            writer,
            frame.width,
            frame.height,
            frame.scale_factor,
            &frame.data,
            options.jpeg_quality,
        ),
    }
}

/// Streams `frame` directly into `writer` as a Retina-aware PNG.
pub fn encode_png_to_writer<W: Write>(frame: &RgbaFrame, writer: W) -> Result<(), RenderError> {
    let mut encoder = png::Encoder::new(writer, frame.width, frame.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let ppm = ((72.0 * frame.scale_factor) / 0.0254).round().max(1.0) as u32;
    encoder.set_pixel_dims(Some(png::PixelDimensions {
        xppu: ppm,
        yppu: ppm,
        unit: png::Unit::Meter,
    }));
    let mut png_writer = encoder
        .write_header()
        .map_err(|e| RenderError::Export(e.to_string()))?;
    png_writer
        .write_image_data(&frame.data)
        .map_err(|e| RenderError::Export(e.to_string()))?;
    Ok(())
}

pub fn encode_png(frame: &RgbaFrame) -> Result<Vec<u8>, RenderError> {
    let mut out = Vec::new();
    encode_png_to_writer(frame, &mut out)?;
    Ok(out)
}

/// Encodes an RGBA frame as a baseline JFIF JPEG with Retina-aware DPI metadata.
///
/// `quality` is clamped to `1..=100`. Semi-transparent pixels (if any) are composited over white
/// before encoding because JPEG does not carry an alpha channel.
pub fn encode_jpeg(frame: &RgbaFrame, quality: u8) -> Result<Vec<u8>, RenderError> {
    let mut out = Vec::new();
    encode_jpeg_rgba_to_writer(
        &mut out,
        frame.width,
        frame.height,
        frame.scale_factor,
        &frame.data,
        quality,
    )?;
    Ok(out)
}

/// Encodes tightly packed RGB8 pixels into `writer` as a JFIF JPEG with Retina-aware DPI metadata.
pub fn encode_jpeg_rgb_to_writer<W: Write>(
    writer: W,
    width: u32,
    height: u32,
    scale_factor: f32,
    rgb: &[u8],
    quality: u8,
) -> Result<(), RenderError> {
    let clamped = quality.clamp(1, 100);
    encode_jpeg_rgb_to_writer_ex(
        writer,
        width,
        height,
        scale_factor,
        rgb,
        clamped,
        clamped >= 90,
    )
}

/// Encodes tightly packed RGB8 pixels into `writer` as a JFIF JPEG with explicit chroma
/// subsampling control (`chroma_444 = true` keeps 4:4:4 chroma for crisp colored UI text).
pub fn encode_jpeg_rgb_to_writer_ex<W: Write>(
    writer: W,
    width: u32,
    height: u32,
    scale_factor: f32,
    rgb: &[u8],
    quality: u8,
    chroma_444: bool,
) -> Result<(), RenderError> {
    let (w, h) = jpeg_dimensions(width, height)?;
    let expected = usize::from(w) * usize::from(h) * 3;
    if rgb.len() != expected {
        return Err(RenderError::Export(format!(
            "invalid RGB buffer length: expected {expected}, got {}",
            rgb.len()
        )));
    }
    let encoder = new_jpeg_encoder(writer, scale_factor, quality, chroma_444);
    encoder
        .encode(rgb, w, h, jpeg_encoder::ColorType::Rgb)
        .map_err(|e| RenderError::Export(e.to_string()))
}

/// Encodes tightly packed RGBA8 pixels into `writer` as a JFIF JPEG.
fn encode_jpeg_rgba_to_writer<W: Write>(
    writer: W,
    width: u32,
    height: u32,
    scale_factor: f32,
    rgba: &[u8],
    quality: u8,
) -> Result<(), RenderError> {
    let (w, h) = jpeg_dimensions(width, height)?;
    let expected = usize::from(w) * usize::from(h) * 4;
    if rgba.len() != expected {
        return Err(RenderError::Export(format!(
            "invalid RGBA buffer length: expected {expected}, got {}",
            rgba.len()
        )));
    }
    let clamped_q = quality.clamp(1, 100);
    let encoder = new_jpeg_encoder(writer, scale_factor, clamped_q, clamped_q >= 90);
    let has_transparency = rgba.as_chunks::<4>().0.iter().any(|px| px[3] < 255);
    if !has_transparency {
        encoder
            .encode(rgba, w, h, jpeg_encoder::ColorType::Rgba)
            .map_err(|e| RenderError::Export(e.to_string()))
    } else {
        let mut rgb = Vec::with_capacity(usize::from(w) * usize::from(h) * 3);
        for px in rgba.as_chunks::<4>().0 {
            let a = u16::from(px[3]);
            let inv = 255 - a;
            rgb.push(((u16::from(px[0]) * a + 255 * inv + 127) / 255) as u8);
            rgb.push(((u16::from(px[1]) * a + 255 * inv + 127) / 255) as u8);
            rgb.push(((u16::from(px[2]) * a + 255 * inv + 127) / 255) as u8);
        }
        encoder
            .encode(&rgb, w, h, jpeg_encoder::ColorType::Rgb)
            .map_err(|e| RenderError::Export(e.to_string()))
    }
}

fn jpeg_dimensions(width: u32, height: u32) -> Result<(u16, u16), RenderError> {
    if width == 0 || height == 0 {
        return Err(RenderError::Export(format!(
            "invalid JPEG dimensions: {width}x{height}"
        )));
    }
    let w = u16::try_from(width)
        .map_err(|_| RenderError::Export(format!("JPEG width exceeds 65535 px: {width}")))?;
    let h = u16::try_from(height)
        .map_err(|_| RenderError::Export(format!("JPEG height exceeds 65535 px: {height}")))?;
    Ok((w, h))
}

fn new_jpeg_encoder<W: Write>(
    writer: W,
    scale_factor: f32,
    quality: u8,
    chroma_444: bool,
) -> jpeg_encoder::Encoder<W> {
    let mut encoder = jpeg_encoder::Encoder::new(writer, quality.clamp(1, 100));
    if chroma_444 {
        encoder.set_sampling_factor(jpeg_encoder::SamplingFactor::F_1_1);
    }
    let dpi = (72.0 * scale_factor.max(0.1))
        .round()
        .clamp(1.0, f32::from(u16::MAX)) as u16;
    encoder.set_density(jpeg_encoder::PixelDensity::dpi(dpi));
    encoder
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

        let png_bytes = export_document_png(&gpu, &mut filters, &mut text_engine, &mut doc, None)
            .expect("GPU export should produce PNG");
        assert!(png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(png_bytes.len() > 200);
    }

    /// Deterministic, high-entropy test frame (every pixel differs from its neighbours).
    fn noise_frame(w: u32, h: u32, scale: f32) -> Arc<RgbaFrame> {
        let mut data = vec![0u8; (w * h * 4) as usize];
        let mut s = 0x9E37_79B9u32;
        for px in data.as_chunks_mut::<4>().0 {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            *px = [s as u8, (s >> 8) as u8, (s >> 16) as u8, 255];
        }
        Arc::new(RgbaFrame::new(w, h, scale, data).unwrap())
    }

    fn px(frame: &RgbaFrame, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * frame.width + x) * 4) as usize;
        frame.data[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn composite_reproduces_base_pixels_exactly_for_any_crop_and_layer() {
        let gpu = GpuContext::global().expect("Metal GPU context should initialize");
        let mut filters = FilterPipelineCache::new(Arc::clone(&gpu));
        let mut te = TextEngine::new();
        let frame = noise_frame(301, 203, 2.0);
        let crop = PhysicalRect::new(37, 19, 150, 101);

        // Through a temporary crop-only layer, and through a full-frame window layer.
        let full_layer = BaseLayer::from_frame(&gpu, &frame);
        for base in [None, Some(&full_layer)] {
            let mut doc = SchimDocument::new(7, Arc::clone(&frame), crop);
            let out = export_document_rgba(&gpu, &mut filters, &mut te, &mut doc, base).unwrap();
            assert_eq!((out.width, out.height), (150, 101));
            for y in 0..out.height {
                for x in 0..out.width {
                    assert_eq!(
                        px(&out, x, y),
                        px(&frame, x + 37, y + 19),
                        "pixel ({x},{y}) differs (base layer: {})",
                        base.is_some()
                    );
                }
            }
        }
    }

    #[test]
    fn translation_only_export_respects_crop_scale_and_visibility() {
        use schim_core::{ColorRgba, RectF, translation::Block};
        let gpu = GpuContext::global().unwrap();
        let mut filters = FilterPipelineCache::new(Arc::clone(&gpu));
        let mut te = TextEngine::new();
        let frame = noise_frame(300, 200, 2.);
        let mut doc = SchimDocument::new(1, frame.clone(), PhysicalRect::new(40, 20, 180, 100));
        let layer = BaseLayer::from_frame(&gpu, &frame);
        doc.translation.push(Block {
            source: "test".into(),
            text: "译".into(),
            rect: RectF::new(30., 20., 60., 25.),
            height: 20.,
            bg: ColorRgba::WHITE,
            fg: ColorRgba::BLACK,
        });
        for base in [None, Some(&layer)] {
            let out = export_document_rgba(&gpu, &mut filters, &mut te, &mut doc, base).unwrap();
            assert_eq!(px(&out, 130, 45), [255; 4]);
            assert_eq!(px(&out, 5, 5), px(&frame, 45, 25));
            assert!((24..65).any(|y| (24..70).any(|x| px(&out, x, y)[0] < 100)));
        }
        doc.translation.clear();
        let out = export_document_rgba(&gpu, &mut filters, &mut te, &mut doc, None).unwrap();
        assert_eq!(px(&out, 130, 45), px(&frame, 170, 65));
    }

    #[test]
    fn expanding_filter_cache_preserves_pixels_at_offset_and_block_edges() {
        let gpu = GpuContext::global().unwrap();
        let mut filters = FilterPipelineCache::new(Arc::clone(&gpu));
        let mut te = TextEngine::new();
        let frame = noise_frame(1280, 768, 1.0);
        let layer = BaseLayer::from_frame(&gpu, &frame);
        let crop = PhysicalRect::new(545, 549, 560, 190);
        for blur in [false, true] {
            let node = |bounds| {
                let region = FilterRegion::Rect(bounds);
                if blur {
                    AnnotationNode::Blur {
                        id: 0,
                        region,
                        sigma: 24.0,
                    }
                } else {
                    AnnotationNode::Mosaic {
                        id: 0,
                        region,
                        block_size: 17,
                    }
                }
            };
            let mut doc = SchimDocument::new(91, Arc::clone(&frame), crop);
            doc.add_node(node(RectF::new(555.0, 560.0, 465.0, 170.0)));
            let small =
                export_document_rgba(&gpu, &mut filters, &mut te, &mut doc, Some(&layer)).unwrap();
            // Outside the crop, but forces the same pass to grow toward the layer origin.
            doc.add_node(node(RectF::new(1.0, 1.0, 55.0, 55.0)));
            doc.add_node(node(RectF::new(1190.0, 40.0, 50.0, 50.0)));
            let expanded =
                export_document_rgba(&gpu, &mut filters, &mut te, &mut doc, Some(&layer)).unwrap();
            let max_diff = small
                .data
                .iter()
                .zip(&expanded.data)
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap();
            assert!(
                max_diff <= u8::from(blur),
                "blur={blur}, max difference {max_diff}"
            );
            assert_eq!(filters.cached_pass_count(), 1);
            filters.release_layer(layer.id());
        }
    }

    #[test]
    fn mosaic_only_touches_its_region_and_matches_between_full_and_cropped_layers() {
        let gpu = GpuContext::global().expect("Metal GPU context should initialize");
        let mut filters = FilterPipelineCache::new(Arc::clone(&gpu));
        let mut te = TextEngine::new();
        let frame = noise_frame(320, 240, 2.0);
        // Crop origin deliberately not a multiple of the mosaic block size.
        let crop = PhysicalRect::new(21, 13, 260, 200);
        let region = RectF::new(40.0, 30.0, 50.0, 40.0); // logical; phys 80..180 x 60..140

        let render = |filters: &mut FilterPipelineCache, te: &mut TextEngine, base| {
            let mut doc = SchimDocument::new(9, Arc::clone(&frame), crop);
            doc.add_node(AnnotationNode::Mosaic {
                id: 0,
                region: FilterRegion::Rect(region),
                block_size: 6,
            });
            export_document_rgba(&gpu, filters, te, &mut doc, base).unwrap()
        };
        let full_layer = BaseLayer::from_frame(&gpu, &frame);
        let via_full = render(&mut filters, &mut te, Some(&full_layer));
        let via_crop = render(&mut filters, &mut te, None);

        let (mut changed_inside, mut checked) = (0, 0);
        for y in 0..via_full.height {
            for x in 0..via_full.width {
                let (gx, gy) = (x + 21, y + 13);
                let inside = (82..178).contains(&gx) && (62..138).contains(&gy);
                let outside = !(78..182).contains(&gx) || !(58..142).contains(&gy);
                let a = px(&via_full, x, y);
                if outside {
                    assert_eq!(
                        a,
                        px(&frame, gx, gy),
                        "pixel ({gx},{gy}) outside region changed"
                    );
                }
                if inside {
                    checked += 1;
                    if a != px(&frame, gx, gy) {
                        changed_inside += 1;
                    }
                    // Same tile grid whether the layer is the whole screen or just the crop.
                    let b = px(&via_crop, x, y);
                    for c in 0..4 {
                        assert!(
                            a[c].abs_diff(b[c]) <= 1,
                            "mosaic differs at ({gx},{gy}): {a:?} vs {b:?}"
                        );
                    }
                }
            }
        }
        assert!(
            changed_inside * 10 > checked * 9,
            "mosaic barely changed the region"
        );
        assert_eq!(
            filters.cached_pass_count(),
            1,
            "only the live layer's pass stays cached"
        );
        filters.release_layer(full_layer.id());
        assert_eq!(filters.cached_pass_count(), 0);
    }

    #[test]
    fn encode_jpeg_produces_valid_jfif_and_respects_quality() {
        let frame = noise_frame(160, 120, 2.0);
        let q60 = encode_jpeg(&frame, 60).expect("encode q60");
        let q95 = encode_jpeg(&frame, 95).expect("encode q95");

        for bytes in [&q60, &q95] {
            assert!(bytes.starts_with(&[0xFF, 0xD8]), "missing JPEG SOI marker");
            assert!(bytes.ends_with(&[0xFF, 0xD9]), "missing JPEG EOI marker");
        }
        assert!(
            q95.len() > q60.len(),
            "higher quality should produce more bytes ({} vs {})",
            q95.len(),
            q60.len()
        );

        // Out-of-range quality values clamp cleanly instead of failing.
        assert!(encode_jpeg(&frame, 0).unwrap().starts_with(&[0xFF, 0xD8]));
        assert!(encode_jpeg(&frame, 255).unwrap().starts_with(&[0xFF, 0xD8]));

        // Semi-transparent pixels flatten onto white without error.
        let semi = RgbaFrame::new(16, 16, 1.0, [20, 40, 60, 128].repeat(256)).unwrap();
        let semi_jpeg = encode_jpeg(&semi, 90).expect("encode semi-transparent JPEG");
        assert!(semi_jpeg.starts_with(&[0xFF, 0xD8]));
        assert!(semi_jpeg.ends_with(&[0xFF, 0xD9]));

        // Dispatcher selects PNG vs JPEG.
        let png = encode_screenshot(&frame, ScreenshotExportOptions::default()).unwrap();
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        let jpg = encode_screenshot(
            &frame,
            ScreenshotExportOptions::new(ScreenshotFormat::Jpeg, 85),
        )
        .unwrap();
        assert!(jpg.starts_with(&[0xFF, 0xD8]));
    }
}
