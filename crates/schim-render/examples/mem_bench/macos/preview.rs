//! Isolate the overlay before confirmation. Both displays use synthetic pixels.
//! Excludes acquisition, layer upload, actual window presentation and hotkey
//! handling. Keep the first frame separate from the steady pointer samples.
use super::*;

pub(super) fn run() {
    let gpu = GpuContext::global().expect("GPU");
    let mut filters = FilterPipelineCache::new(Arc::clone(&gpu));
    let mut text = TextEngine::new();
    let mut scene = Scene::new();
    let shortcuts = ShortcutConfig::default();
    let window = WindowRectInfo {
        window_id: 1,
        owner_pid: 1,
        title: "Synthetic".into(),
        owner_name: "Schim".into(),
        logical_rect: LogicalRect::new(100., 80., 420., 320.),
        z_order: 0,
    };
    let count = frames();
    println!("scale,phase,frame,scene_ns,submit_ns,total_ns");
    for (w, h, scale) in [(2560, 1440, 1.), (2560, 1600, 2.)] {
        let frame = synthetic_frame(w, h, scale, 42);
        let base = BaseLayer::from_frame(&gpu, &frame);
        let doc = SchimDocument::new(1, Arc::clone(&frame), PhysicalRect::new(0, 0, w, h));
        let full = RectF::new(0., 0., w as f32, h as f32);
        gpu.queue.submit([]);
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        for phase in ["loupe", "snap", "drag"] {
            let mut samples = Vec::with_capacity(count + 1);
            for i in 0..=count {
                objc2::rc::autoreleasepool(|_| {
                    let dx = (i % 64) as f32;
                    let start = Instant::now();
                    let resolved = filters.prepare_for_document(&doc, &base).unwrap();
                    let view = CaptureOverlayView {
                        viewport_logical: (full.width / scale, full.height / scale),
                        scale_factor: scale,
                        doc: &doc,
                        base_frame: &frame,
                        filters: &resolved,
                        selection_rect: (phase == "drag").then_some(RectF::new(
                            100.,
                            80.,
                            220. + dx,
                            260.,
                        )),
                        selection_confirmed: false,
                        hovered_window: (phase == "snap").then_some(&window),
                        active_tool: ToolKind::Select,
                        filter_mode: FilterMode::Brush,
                        active_color: ColorRgba::RED,
                        stroke_width: 3.,
                        cursor_logical: PointF::new(320. + dx, 340.),
                        color_format: ColorFormat::Hex,
                        show_loupe: true,
                        hidden_text_node: None,
                        ocr_mode: false,
                        ocr_selected_rects: &[],
                        show_tooltip: false,
                        toolbar_controls: Default::default(),
                        show_stroke_hud: false,
                        shortcuts: &shortcuts,
                    };
                    let layout = draw_capture_overlay(&mut scene, &view, &mut text);
                    assert!(layout.buttons.is_empty());
                    let built = Instant::now();
                    let _result = gpu
                        .render_scene_to_texture(&scene, w, h, Some(base.placement(full)))
                        .unwrap();
                    let submitted = Instant::now();
                    gpu.device
                        .poll(wgpu::PollType::wait_indefinitely())
                        .unwrap();
                    samples.push((
                        (built - start).as_nanos(),
                        (submitted - built).as_nanos(),
                        start.elapsed().as_nanos(),
                    ));
                });
            }
            for (i, (draw, submit, total)) in samples.iter().enumerate() {
                println!("{scale},{phase},{i},{draw},{submit},{total}");
            }
        }
        filters.release_layer(base.id());
    }
}
