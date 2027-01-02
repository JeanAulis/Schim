//! Reproducible, desktop-free export probe. The same source can be run against
//! an older renderer. Compare the generated files on the same GPU and OS.
use schim_core::{
    AnnotationNode, ArrowStyle, ColorRgba, FilterRegion, PhysicalRect, PointF, RectF, RgbaFrame,
    SchimDocument, TextStyle, translation::Block,
};
use schim_render::{
    BaseLayer, FilterPipelineCache, GpuContext, TextEngine, encode_jpeg, encode_png,
    export_document_rgba,
};
use std::{path::PathBuf, sync::Arc};

fn add_layer(document: &mut SchimDocument, stage: usize) {
    match stage {
        0 => (),
        1 => {
            document.add_node(AnnotationNode::Arrow {
                id: 0,
                start: PointF::new(42.25, 42.75),
                end: PointF::new(205.5, 78.),
                ctrl: None,
                style: ArrowStyle {
                    color: ColorRgba::RED,
                    stroke_width: 3.,
                    head_size: 11.,
                },
            });
            document.add_node(AnnotationNode::Text {
                id: 0,
                origin: PointF::new(64., 108.),
                content: "Schim · 01 / 02".into(),
                font: TextStyle {
                    font_size: 17.,
                    color: ColorRgba::WHITE,
                    ..Default::default()
                },
                box_width: None,
            });
        }
        2 => {
            document.add_node(AnnotationNode::Mosaic {
                id: 0,
                region: FilterRegion::Rect(RectF::new(30., 65., 80., 34.)),
                block_size: 8,
            });
            document.add_node(AnnotationNode::Blur {
                id: 0,
                region: FilterRegion::Rect(RectF::new(140., 33., 63., 57.)),
                sigma: 6.,
            });
        }
        _ => document.translation.push(Block {
            rect: RectF::new(32., 126., 152., 26.),
            source: "Source".into(),
            text: "Visible translation".into(),
            height: 14.,
            bg: ColorRgba::WHITE,
            fg: ColorRgba::BLACK,
        }),
    }
}

#[test]
#[ignore = "Requires offscreen GPU and SCHIM_PREVIEW_DIR"]
fn export_document_at_physical_resolution() {
    let dir = PathBuf::from(std::env::var_os("SCHIM_PREVIEW_DIR").unwrap());
    let gpu = GpuContext::global().unwrap();
    let mut filters = FilterPipelineCache::new(gpu.clone());
    let mut engine = TextEngine::new();
    for scale in [1., 1.25, 1.5, 2.] {
        let (w, h) = ((272. * scale) as u32, (184. * scale) as u32);
        let pixels = (0..w * h)
            .flat_map(|n| {
                let (x, y) = (n % w, n / w);
                [x as u8, (y ^ x) as u8, (3 * x + y) as u8, 255]
            })
            .collect();
        let frame = Arc::new(RgbaFrame::new(w, h, scale, pixels).unwrap());
        // Deliberately use odd physical offsets and lengths at fractional DPI.
        let crop = PhysicalRect::new(13, 11, w - 31, h - 23);
        let base = BaseLayer::from_frame(&gpu, &frame);
        let mut doc = SchimDocument::new(1, frame.clone(), crop);
        let mut previous = Vec::new();
        for stage in 0..4 {
            add_layer(&mut doc, stage);
            let output =
                export_document_rgba(&gpu, &mut filters, &mut engine, &mut doc, Some(&base))
                    .unwrap();
            assert_eq!(
                (output.width, output.height, output.scale_factor),
                (crop.width, crop.height, scale)
            );
            if stage == 0 {
                assert!(frame.crop(crop).unwrap().data == output.data);
            } else {
                assert!(previous != output.data);
            }
            let write = |ext, bytes| {
                std::fs::write(dir.join(format!("export-{scale}-{stage}.{ext}")), bytes).unwrap()
            };
            write("png", encode_png(&output).unwrap());
            write("jpg", encode_jpeg(&output, 90).unwrap());
            previous = output.data;
            std::fs::write(dir.join(format!("export-{scale}-{stage}.rgba")), &previous).unwrap();
        }
        filters.release_layer(base.id());
    }
}
