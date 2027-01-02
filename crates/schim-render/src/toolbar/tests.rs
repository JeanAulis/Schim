use super::*;
fn overlaps(a: RectF, b: RectF) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

#[test]
fn drawn_pin_toolbar_matches_its_estimate_and_hit_tests_every_button() {
    let mut text_engine = TextEngine::new();
    let state = ToolbarState {
        active_tool: ToolKind::Select,
        filter_mode: FilterMode::Brush,
        active_color: ColorRgba::RED,
        stroke_width: 3.0,
        ocr_mode: false,
        can_undo: false,
        can_redo: false,
        hover: None,
        controls: Default::default(),
    };
    for width in [PIN_TOOLBAR_MIN_WIDTH, 500.0, 900.0] {
        let layout = draw_pin_editing_toolbar(
            &mut Scene::new(),
            PointF::new(0.0, 100.0),
            width,
            &state,
            &mut text_engine,
            Affine::IDENTITY,
        );
        assert_eq!(layout.bar_rect.height, estimate_pin_toolbar_height(width));
        for b in &layout.buttons {
            assert!(layout.contains(b.rect.center()));
            assert_eq!(layout.hit_test(b.rect.center()), Some(b.kind));
        }
    }
}

#[test]
fn filter_tools_expose_brush_and_rect_mode_buttons() {
    let mut text_engine = TextEngine::new();
    let state = ToolbarState {
        active_tool: ToolKind::Mosaic,
        filter_mode: FilterMode::Brush,
        active_color: ColorRgba::RED,
        stroke_width: 3.0,
        ocr_mode: false,
        can_undo: false,
        can_redo: false,
        hover: None,
        controls: Default::default(),
    };
    let layout = draw_capture_toolbar(
        &mut Scene::new(),
        (1440.0, 900.0),
        RectF::new(100.0, 100.0, 300.0, 200.0),
        &state,
        &mut text_engine,
        Affine::IDENTITY,
    );
    assert!(
        layout
            .buttons
            .iter()
            .any(|b| b.kind == ToolbarButtonKind::FilterMode(FilterMode::Brush))
    );
    assert!(
        layout
            .buttons
            .iter()
            .any(|b| b.kind == ToolbarButtonKind::FilterMode(FilterMode::Rect))
    );
    assert!(
        layout
            .buttons
            .iter()
            .any(|b| b.kind == ToolbarButtonKind::StrokeDecrease)
    );
    assert!(
        layout
            .buttons
            .iter()
            .any(|b| b.kind == ToolbarButtonKind::StrokeIndicator)
    );
    assert!(
        layout
            .buttons
            .iter()
            .any(|b| b.kind == ToolbarButtonKind::StrokeIncrease)
    );
}

#[test]
fn stroke_controls_only_appear_for_thickness_capable_tools() {
    let has_stroke = |tool: ToolKind, mode: FilterMode| {
        let mut state = sample();
        state.active_tool = tool;
        state.filter_mode = mode;
        layout::arrange(
            Placement::Pin {
                origin: PointF::new(0., 0.),
                width: 500.,
            },
            &state,
            80.,
        )
        .buttons
        .iter()
        .any(|item| item.kind == ToolbarButtonKind::StrokeIndicator)
    };
    assert!(!has_stroke(ToolKind::Select, FilterMode::Brush));
    assert!(has_stroke(ToolKind::Pen, FilterMode::Brush));
    assert!(has_stroke(ToolKind::Mosaic, FilterMode::Brush));
    assert!(!has_stroke(ToolKind::Mosaic, FilterMode::Rect));
    assert!(has_stroke(ToolKind::Blur, FilterMode::Brush));
    assert!(!has_stroke(ToolKind::Blur, FilterMode::Rect));
}

#[test]
fn capture_toolbar_stays_on_screen_and_clears_the_selection() {
    let mut text_engine = TextEngine::new();
    let state = ToolbarState {
        active_tool: ToolKind::Select,
        filter_mode: FilterMode::Brush,
        active_color: ColorRgba::RED,
        stroke_width: 3.0,
        ocr_mode: false,
        can_undo: false,
        can_redo: false,
        hover: None,
        controls: Default::default(),
    };
    let viewport = (1440.0, 900.0);
    let selections = [
        RectF::new(100.0, 100.0, 300.0, 200.0),  // room below
        RectF::new(1200.0, 700.0, 230.0, 190.0), // bottom-right corner: goes above
    ];
    for sel in selections {
        let bar = draw_capture_toolbar(
            &mut Scene::new(),
            viewport,
            sel,
            &state,
            &mut text_engine,
            Affine::IDENTITY,
        )
        .bar_rect;
        assert!(bar.x >= 0.0 && bar.right() <= viewport.0, "{bar:?}");
        assert!(bar.y >= 0.0 && bar.bottom() <= viewport.1, "{bar:?}");
        assert!(!overlaps(bar, sel), "toolbar covers the selection: {bar:?}");
    }
}

fn sample() -> ToolbarState {
    ToolbarState {
        controls: Default::default(),
        active_tool: ToolKind::Arrow,
        filter_mode: FilterMode::Brush,
        active_color: ColorRgba::RED,
        stroke_width: 3.,
        ocr_mode: false,
        can_undo: true,
        can_redo: false,
        hover: None,
    }
}

fn check_layout(bar: &ToolbarLayout, w: f32, h: f32) {
    let outer = bar.bar_rect;
    assert!(
        outer.x >= 0. && outer.y >= 0. && outer.right() <= w && outer.bottom() <= h,
        "{w} x {h} {outer:?}"
    );
    assert!(!overlaps(bar.primary_rect, bar.secondary_rect));
    for (i, b) in bar.buttons.iter().enumerate() {
        let mid = b.rect.center();
        assert_eq!(bar.hit_test(mid), Some(b.kind));
        assert_eq!(bar.action_at(mid), b.enabled.then_some(b.kind));
        assert!(bar.contains(mid));
        let row = if bar.primary_rect.contains(mid) {
            bar.primary_rect
        } else {
            bar.secondary_rect
        };
        assert!(
            b.rect.x >= row.x
                && b.rect.y >= row.y
                && b.rect.right() <= row.right()
                && b.rect.bottom() <= row.bottom(),
            "{w} {b:?} {row:?}"
        );
        for prev in &bar.buttons[..i] {
            assert_ne!(prev.kind, b.kind);
            assert!(!overlaps(b.rect, prev.rect));
        }
    }
}

#[test]
fn every_command_is_reachable_once_and_primary_actions_stay_put() {
    use ToolbarButtonKind as B;
    for pin in [true, false] {
        let arrange = |w, state: &ToolbarState| {
            layout::arrange(
                if pin {
                    Placement::Pin {
                        origin: PointF::new(0., 0.),
                        width: w,
                    }
                } else {
                    Placement::Capture {
                        selection: RectF::new(20., 30., w - 40., 432.),
                        viewport: (w, 480.),
                    }
                },
                state,
                80.,
            )
        };
        let full = arrange(1440., &sample());
        assert_eq!(full.buttons.len(), if pin { 26 } else { 33 });
        assert_eq!(full.primary_rect.width, if pin { 623. } else { 847. });
        assert_eq!(full.secondary_rect.width, 276.);
        for w in [
            220., 300., 340., 400., 449., 500., 594., 637., 680., 780., 900., 1050., 1440.,
        ] {
            if pin && w < PIN_TOOLBAR_MIN_WIDTH {
                continue;
            }
            let mut state = sample();
            let closed = arrange(w, &state);
            state.controls.expanded = true;
            let open = arrange(w, &state);
            for actual in [&closed, &open] {
                check_layout(
                    actual,
                    w,
                    if pin {
                        estimate_pin_toolbar_height(w)
                    } else {
                        480.
                    },
                );
            }
            for b in &full.buttons {
                assert!(
                    closed
                        .buttons
                        .iter()
                        .chain(&open.buttons)
                        .any(|item| item.kind == b.kind),
                    "{w} {:?}",
                    b.kind
                );
            }
            let main = |bar: &ToolbarLayout| {
                bar.buttons
                    .iter()
                    .filter(|b| bar.primary_rect.contains(b.rect.center()))
                    .map(|b| (b.kind, b.rect))
                    .collect::<Vec<_>>()
            };
            let visible = main(&closed);
            assert!(visible.iter().any(|(kind, _)| *kind == B::Copy));
            assert!(visible.iter().any(|(kind, _)| *kind == B::Cancel));
            assert_eq!(visible, main(&open));
            state.controls.expanded = false;
            state.active_tool = ToolKind::Mosaic;
            state.filter_mode = FilterMode::Rect;
            assert_eq!(visible, main(&arrange(w, &state)));
            if pin && w == 340. {
                assert_eq!(
                    visible.iter().map(|v| v.0).collect::<Vec<_>>(),
                    [
                        B::Tool(ToolKind::Select),
                        B::Tool(ToolKind::Arrow),
                        B::Tool(ToolKind::Pen),
                        B::Tool(ToolKind::Text),
                        B::More,
                        B::Copy,
                        B::Cancel
                    ]
                );
            }
            if !pin && w == 680. {
                assert_eq!(closed.primary_rect.width, 655.);
                assert_eq!(open.buttons.len() - visible.len(), 7);
            }
        }
    }
}

#[test]
fn hover_actions_stay_inside_even_a_tiny_pin() {
    for size in [
        (40., 40.),
        (50., 200.),
        (183., 46.),
        (193., 54.),
        (590., 280.),
    ] {
        let (bar, actions) =
            draw_pin_action_bar(&mut Scene::new(), size, None, false, Affine::IDENTITY);
        assert_eq!(actions.len(), 5);
        if size.0 >= 193. {
            assert_eq!(bar, RectF::new(size.0 - 187., 6., 181., 42.));
            assert_eq!(actions[4].1.x - actions[3].1.right(), 13.);
        }
        for (i, (_, rect)) in actions.iter().enumerate() {
            assert!(bar.contains(rect.center()));
            assert!(
                rect.x >= 0. && rect.y >= 0. && rect.right() <= size.0 && rect.bottom() <= size.1
            );
            assert!(actions[..i].iter().all(|(_, r)| !overlaps(*r, *rect)));
        }
    }
}

#[test]
fn inactive_commands_and_row_gap_do_not_dispatch_or_pass_through() {
    use ToolbarButtonKind as B;
    let mut state = sample();
    state.stroke_width = STROKE_WIDTH_MIN;
    let bar = layout::arrange(
        layout::Placement::Pin {
            origin: PointF::new(0., 200.),
            width: 900.,
        },
        &state,
        80.,
    );
    let m = bar.primary_rect;
    let s = bar.secondary_rect;
    let gap = (m.bottom() + s.y) / 2.;
    assert!(bar.contains(PointF::new(s.center().x, gap)));
    assert!(!bar.contains(PointF::new(m.x + 1., gap)));
    assert!(!bar.contains(PointF::new(m.x + 1., s.center().y)));
    let at = |kind| {
        bar.buttons
            .iter()
            .find(|b| b.kind == kind)
            .unwrap()
            .rect
            .center()
    };
    for kind in [B::StrokeIndicator, B::StrokeDecrease, B::Redo] {
        let pt = at(kind);
        assert!(bar.contains(pt));
        assert_eq!(bar.hit_test(pt), Some(kind));
        assert_eq!(bar.action_at(pt), None);
    }
    for kind in [B::Undo, B::StrokeIncrease] {
        assert_eq!(bar.action_at(at(kind)), Some(kind));
    }
}
