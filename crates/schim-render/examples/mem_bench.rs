//! Memory benchmark for the rendering pipeline (macOS).
//!
//! Replays what a user does in the app — capture on two displays with annotations (incl.
//! mosaic and blur), copy the selection, pin it, close everything — three times, and prints
//! the process physical footprint (what Activity Monitor shows) after each stage. Window
//! surfaces are simulated with offscreen textures, so no Screen Recording permission or
//! window server is needed.
//!
//! ```sh
//! cargo run --release -p schim-render --example mem_bench
//! ```

use std::sync::Arc;
use std::time::Instant;

use schim_core::*;
use schim_render::*;

fn footprint_mb() -> (f64, f64) {
    let mut info: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
    let ok = unsafe {
        libc::proc_pid_rusage(
            libc::getpid(),
            libc::RUSAGE_INFO_V4,
            (&mut info as *mut libc::rusage_info_v4).cast(),
        )
    };
    assert_eq!(ok, 0, "proc_pid_rusage failed");
    (
        info.ri_phys_footprint as f64 / 1_048_576.0,
        info.ri_lifetime_max_phys_footprint as f64 / 1_048_576.0,
    )
}

fn report(stage: &str) {
    let (now, peak) = footprint_mb();
    println!("{stage:<34} footprint {now:7.1} MB   peak {peak:7.1} MB");
}

fn settle(gpu: &GpuContext) {
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    std::thread::sleep(std::time::Duration::from_millis(300));
}

fn synthetic_frame(w: u32, h: u32, scale: f32, seed: u32) -> Arc<RgbaFrame> {
    let mut data = vec![0u8; (w * h * 4) as usize];
    let mut s = seed.wrapping_mul(2_654_435_761).max(1);
    for (i, px) in data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        let x = (i as u32) % w;
        let y = (i as u32) / w;
        px[0] = ((x * 255) / w) as u8 ^ (s as u8 & 0x1f);
        px[1] = ((y * 255) / h) as u8;
        px[2] = (s >> 8) as u8;
        px[3] = 255;
    }
    Arc::new(RgbaFrame::new(w, h, scale, data).unwrap())
}

fn annotate(doc: &mut SchimDocument, sel: RectF) {
    let style = StrokeFillStyle {
        stroke_color: ColorRgba::RED,
        stroke_width: 3.0,
        fill_color: None,
    };
    doc.add_node(AnnotationNode::Rect {
        id: 0,
        bounds: RectF::new(sel.x + 20.0, sel.y + 20.0, 160.0, 90.0),
        style,
        radius: 6.0,
    });
    doc.add_node(AnnotationNode::Arrow {
        id: 0,
        start: PointF::new(sel.x + 40.0, sel.y + 160.0),
        end: PointF::new(sel.x + 260.0, sel.y + 140.0),
        ctrl: None,
        style: ArrowStyle {
            color: ColorRgba::GREEN,
            stroke_width: 3.0,
            head_size: 12.0,
        },
    });
    doc.add_node(AnnotationNode::Mosaic {
        id: 0,
        region: FilterRegion::Rect(RectF::new(sel.x + 220.0, sel.y + 30.0, 120.0, 80.0)),
        block_size: 8,
    });
    doc.add_node(AnnotationNode::Blur {
        id: 0,
        region: FilterRegion::Rect(RectF::new(sel.x + 40.0, sel.y + 200.0, 200.0, 60.0)),
        sigma: 6.0,
    });
    doc.add_node(AnnotationNode::Text {
        id: 0,
        origin: PointF::new(sel.x + 30.0, sel.y + 280.0),
        content: "Schim 内存基准 memory bench".into(),
        font: TextStyle {
            font_size: 18.0,
            color: ColorRgba::WHITE,
            ..Default::default()
        },
        box_width: None,
    });
}

/// Stand-in for a window's swapchain (the real one is owned by the window server).
fn surface_texture(gpu: &GpuContext, w: u32, h: u32) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("bench-surface"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Bgra8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    })
}

struct Session {
    frame: Arc<RgbaFrame>,
    layer: BaseLayer,
    doc: SchimDocument,
    sel: RectF,
    _surface: wgpu::Texture,
    scene: Scene,
}

const FRAMES: usize = 20;

fn main() {
    report("start");
    let mut te = TextEngine::new();
    let t = Instant::now();
    let gpu = GpuContext::global().expect("GPU");
    let mut filters = FilterPipelineCache::new(Arc::clone(&gpu));
    println!("  (gpu init {} ms)", t.elapsed().as_millis());
    report("gpu initialised");

    // External 2560x1440 @1x + built-in 2560x1600 @2x.
    let displays = [(2560u32, 1440u32, 1.0f32), (2560, 1600, 2.0)];
    for cycle in 1..=3u32 {
        // ── capture on every display ──
        let mut sessions: Vec<Session> = displays
            .iter()
            .enumerate()
            .map(|(i, &(w, h, s))| {
                let frame = synthetic_frame(w, h, s, cycle * 10 + i as u32);
                let layer = BaseLayer::from_frame(&gpu, &frame);
                let id = u64::from(cycle * 10 + i as u32);
                let mut doc =
                    SchimDocument::new(id, Arc::clone(&frame), PhysicalRect::new(0, 0, w, h));
                let sel = RectF::new(100.0, 80.0, 420.0, 320.0);
                annotate(&mut doc, sel);
                Session {
                    frame,
                    layer,
                    doc,
                    sel,
                    _surface: surface_texture(&gpu, w, h),
                    scene: Scene::new(),
                }
            })
            .collect();
        for _ in 0..FRAMES {
            for s in sessions.iter_mut() {
                // The app renders inside AppKit's per-event autorelease pool; mirror that.
                objc2::rc::autoreleasepool(|_| {
                    let rf = filters.prepare_for_document(&s.doc, &s.layer).unwrap();
                    let (w, h) = (s.layer.width(), s.layer.height());
                    let view = CaptureOverlayView {
                        viewport_logical: (
                            w as f32 / s.frame.scale_factor,
                            h as f32 / s.frame.scale_factor,
                        ),
                        scale_factor: s.frame.scale_factor,
                        doc: &s.doc,
                        base_frame: &s.frame,
                        filters: &rf,
                        selection_rect: Some(s.sel),
                        selection_confirmed: true,
                        hovered_window: None,
                        active_tool: ToolKind::Rect,
                        active_color: ColorRgba::RED,
                        cursor_logical: PointF::new(300.0, 300.0),
                        color_format: ColorFormat::Hex,
                        show_loupe: false,
                        hidden_text_node: None,
                        ocr_mode: false,
                        ocr_selected_rects: &[],
                    };
                    draw_capture_overlay(&mut s.scene, &view, &mut te);
                    let full = RectF::new(0.0, 0.0, w as f32, h as f32);
                    let _ = gpu
                        .render_scene_to_texture(&s.scene, w, h, Some(s.layer.placement(full)))
                        .unwrap();
                    // Real windows are vsync-paced; let each frame finish before the next.
                    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
                });
            }
        }
        settle(&gpu);
        report(&format!("cycle {cycle}: capturing (2 displays)"));

        // ── copy the selection, then pin it (closing the overlays) ──
        let mut s = sessions.remove(1);
        let sf = s.frame.scale_factor;
        s.doc.crop_rect = PhysicalRect::new(
            (s.sel.x * sf) as i32,
            (s.sel.y * sf) as i32,
            (s.sel.width * sf) as u32,
            (s.sel.height * sf) as u32,
        );
        let _copied =
            export_document_rgba(&gpu, &mut filters, &mut te, &mut s.doc, Some(&s.layer)).unwrap();
        for other in &sessions {
            filters.release_layer(other.layer.id());
        }
        drop(sessions);
        filters.release_layer(s.layer.id());
        let Session { frame, mut doc, .. } = s;
        drop(frame);

        let full = doc.ensure_base_frame().unwrap();
        let pin_layer = BaseLayer::from_frame_region(&gpu, &full, doc.crop_rect).unwrap();
        drop(full);
        let _ = doc.compress_base_frame();
        let (pw, ph) = (pin_layer.width(), pin_layer.height());
        let _pin_surface = surface_texture(&gpu, pw, ph);
        let mut pin_scene = Scene::new();
        for _ in 0..FRAMES {
            objc2::rc::autoreleasepool(|_| {
                let rf = filters.prepare_for_document(&doc, &pin_layer).unwrap();
                let view = PinWindowView {
                    viewport_logical: (pw as f32 / sf, ph as f32 / sf),
                    image_logical: (pw as f32 / sf, ph as f32 / sf),
                    zoom: 1.0,
                    scale_factor: sf,
                    doc: &doc,
                    filters: &rf,
                    is_editing: false,
                    is_hovered: true,
                    hover_point: None,
                    ocr_mode: false,
                    ocr_selected_rects: &[],
                    active_tool: ToolKind::Select,
                    active_color: ColorRgba::RED,
                    hidden_text_node: None,
                };
                draw_pin_window(&mut pin_scene, &view, &mut te);
                let (dest, src) = pin_base_dest_phys(&view, pw, ph);
                let _ = gpu
                    .render_scene_to_texture(
                        &pin_scene,
                        pw,
                        ph,
                        Some(BaseDraw {
                            layer: &pin_layer,
                            dest,
                            src,
                        }),
                    )
                    .unwrap();
                let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
            });
        }
        settle(&gpu);
        report(&format!("cycle {cycle}: pin open"));

        // ── close the pin: the app is idle again ──
        filters.release_layer(pin_layer.id());
        drop(pin_scene);
        drop(pin_layer);
        drop(doc);
        filters.clear();
        let took = gpu.release_idle_memory().unwrap();
        settle(&gpu);
        // Same as schim_pal::platform::release_free_heap_memory, which the app calls here.
        unsafe extern "C" {
            fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize;
        }
        unsafe { malloc_zone_pressure_relief(std::ptr::null_mut(), 0) };
        // Metal and libmalloc return freed pages lazily; sample the settled idle state, which
        // is what a menu-bar daemon sits in between captures.
        std::thread::sleep(std::time::Duration::from_secs(3));
        report(&format!("cycle {cycle}: all closed (idle)"));
        println!("  (renderer recycled in {} ms)", took.as_millis());
    }
    if let Ok(secs) = std::env::var("SCHIM_BENCH_HOLD") {
        println!("holding for inspection, pid {}", std::process::id());
        std::thread::sleep(std::time::Duration::from_secs(secs.parse().unwrap_or(30)));
    }
}
