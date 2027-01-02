use super::*;

#[test]
fn scroll_capture_hud_lays_out_and_hit_tests_save_save_as_copy_and_cancel() {
    let mut scene = Scene::new();
    let mut text_engine = TextEngine::new();
    let view = ScrollHudView {
        viewport_logical: (224.0, 340.0),
        scale_factor: 2.0,
        stitched_width: 800,
        stitched_height: 2400,
        frame_count: 6,
        preview_aspect: Some(0.5),
        warning: None,
        dark: true,
        hovered_button: None,
    };
    let layout = draw_scroll_capture_hud(&mut scene, &view, &mut text_engine);
    for warning in [ScrollWarning::Limit, ScrollWarning::Interrupted] {
        let warned = draw_scroll_capture_hud(
            &mut scene,
            &ScrollHudView {
                warning: Some(warning),
                ..view
            },
            &mut text_engine,
        );
        assert_eq!(warned.buttons, layout.buttons);
    }
    assert_eq!(layout.buttons.len(), 5);
    for kind in [
        ScrollHudButtonKind::Pin,
        ScrollHudButtonKind::Save,
        ScrollHudButtonKind::SaveAs,
        ScrollHudButtonKind::Copy,
        ScrollHudButtonKind::Cancel,
    ] {
        let (_, rect) = layout
            .buttons
            .iter()
            .find(|(k, _)| *k == kind)
            .unwrap_or_else(|| panic!("missing scroll HUD button {kind:?}"));
        assert!(rect.x >= 0.0 && rect.right() <= 224.0);
        assert!(rect.y >= layout.preview_rect.bottom() && rect.bottom() <= 340.0);
        assert_eq!(layout.hit_test(rect.center()), Some(kind));
    }
    // Buttons must not overlap one another.
    for (i, (_, a)) in layout.buttons.iter().enumerate() {
        for (_, b) in &layout.buttons[i + 1..] {
            let overlaps =
                a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom();
            assert!(!overlaps, "scroll HUD buttons overlap: {a:?} vs {b:?}");
        }
    }
}

#[test]
fn recording_done_hud_lays_out_distinct_buttons_for_all_states() {
    let mut scene = Scene::new();
    let mut text_engine = TextEngine::new();
    let states = [
        RecordingClipboardState::Saved,
        RecordingClipboardState::CopySkipped,
        RecordingClipboardState::SavedAndCopied,
        RecordingClipboardState::Copied,
        RecordingClipboardState::CopyFailed,
    ];
    for state in states {
        let layout = draw_recording_done_hud(
            &mut scene,
            &RecordingDoneHudView {
                viewport_logical: (RECORDING_DONE_HUD_WIDTH, RECORDING_DONE_HUD_HEIGHT),
                scale_factor: 2.0,
                format_label: "MP4",
                state,
                dark: false,
                hovered_button: Some(RecordingDoneButtonKind::Copy),
            },
            &mut text_engine,
        );
        assert_eq!(layout.buttons.len(), 3);
        for (kind, rect) in &layout.buttons {
            let center = PointF::new(rect.x + rect.width * 0.5, rect.y + rect.height * 0.5);
            assert_eq!(layout.hit_test(center), Some(*kind));
        }
    }
}

#[test]
fn hours_and_pause_state_do_not_shift_stop_or_expose_pause_for_mp4() {
    for (seconds, expected) in [
        (0, "00:00"),
        (3599, "59:59"),
        (3600, "01:00:00"),
        (360061, "100:01:01"),
    ] {
        assert_eq!(elapsed_label(seconds), expected);
    }
    let mut scene = Scene::new();
    let mut te = TextEngine::new();
    for gif in [false, true] {
        let mut previous = None;
        for (seconds, paused) in [(1, false), (3599, true), (3600, false), (360061, true)] {
            let width = if gif { 280. } else { 226. };
            let bar = draw_recording_hud(
                &mut scene,
                &RecordingHudView {
                    viewport_logical: (width, 40.),
                    scale_factor: 1.25,
                    elapsed_secs: seconds,
                    format_label: if gif { "GIF" } else { "MP4" },
                    is_paused: paused,
                    supports_pause: gif,
                    dark: paused,
                    hovered_button: Some(HudButtonKind::Stop),
                },
                &mut te,
            );
            assert_eq!(bar.buttons.len(), if gif { 2 } else { 1 });
            assert_eq!(
                bar.buttons
                    .iter()
                    .any(|(b, _)| *b == HudButtonKind::PauseResume),
                gif
            );
            for &(kind, r) in &bar.buttons {
                assert!(r.x >= 0. && r.y >= 0. && r.right() <= width && r.bottom() <= 40.);
                assert_eq!(bar.hit_test(r.center()), Some(kind));
            }
            assert_eq!(
                *previous.get_or_insert_with(|| bar.buttons.clone()),
                bar.buttons
            );
        }
    }
}

#[test]
fn warning_does_not_hide_scroll_progress_or_move_the_actions() {
    let mut scene = Scene::new();
    let mut engine = TextEngine::new();
    for h in [312., 340., 440.] {
        let mut baseline = None;
        for (idx, warning) in [
            None,
            Some(ScrollWarning::TooFast),
            Some(ScrollWarning::Interrupted),
            Some(ScrollWarning::Limit),
        ]
        .into_iter()
        .enumerate()
        {
            let layout = draw_scroll_capture_hud(
                &mut scene,
                &ScrollHudView {
                    viewport_logical: (224., h),
                    scale_factor: 1.5,
                    stitched_width: 3840,
                    stitched_height: 102400,
                    frame_count: 1296,
                    preview_aspect: [None, Some(3.), Some(0.4), Some(0.05)][idx],
                    dark: idx % 2 == 0,
                    hovered_button: Some(ScrollHudButtonKind::Pin),
                    warning,
                },
                &mut engine,
            );
            assert_eq!(layout.preview_rect.x, 12.);
            assert_eq!(layout.preview_rect.width, 200.);
            assert!(layout.preview_rect.height >= 140.);
            assert_eq!(
                *baseline.get_or_insert_with(|| layout.buttons.clone()),
                layout.buttons
            );
        }
    }
}
