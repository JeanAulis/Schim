//! A frozen display and its window list describe the same point in time. The
//! hot path only searches this front-to-back list. It never queries the OS.
use schim_core::{LogicalRect, PointF, RectF, WindowRectInfo};

/// The last overlay ordered by the OS can have keyboard focus while the
/// pointer is still on another display. Only reroute an unambiguous preview.
pub(super) enum Focus {
    Editing,
    Preview,
    Empty,
}

pub(super) fn enter_target<T>(focused: T, displays: impl IntoIterator<Item = (T, Focus)>) -> T {
    let mut target = None;
    for (id, state) in displays {
        match state {
            Focus::Empty => {}
            Focus::Preview if target.is_none() => target = Some(id),
            _ => return focused,
        }
    }
    target.unwrap_or(focused)
}

pub(super) fn clip(windows: &[WindowRectInfo], screen: LogicalRect) -> Vec<WindowRectInfo> {
    windows
        .iter()
        .filter_map(|w| {
            let rect = w.logical_rect.intersect(&screen)?;
            if rect.width < 12.0 || rect.height < 12.0 {
                return None;
            }
            Some(WindowRectInfo {
                logical_rect: LogicalRect::new(
                    rect.x - screen.x,
                    rect.y - screen.y,
                    rect.width,
                    rect.height,
                ),
                ..w.clone()
            })
        })
        .collect()
}

pub(super) fn bounds(window: &WindowRectInfo) -> RectF {
    let r = window.logical_rect;
    RectF::new(r.x as f32, r.y as f32, r.width as f32, r.height as f32)
}

pub(super) fn hit(windows: &[WindowRectInfo], pt: PointF) -> Option<usize> {
    windows.iter().position(|win| {
        let r = bounds(win);
        pt.x >= r.x && pt.x < r.right() && pt.y >= r.y && pt.y < r.bottom()
    })
}

/// A long but thin drag is not a click. Preserve the existing minimum crop size.
pub(super) fn resolve(
    anchor: PointF,
    end: PointF,
    candidate: Option<&WindowRectInfo>,
) -> Option<(RectF, bool)> {
    let drag = RectF::from_points(anchor, end);
    match (drag.width >= 6., drag.height >= 6.) {
        (true, true) => Some((drag, false)),
        (false, false) => candidate.map(|w| (bounds(w), true)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use schim_core::PhysicalRect;

    #[test]
    fn enter_follows_a_unique_preview_but_never_steals_an_editing_shortcut() {
        use Focus::*;
        assert_eq!(enter_target(2, [(1, Preview), (2, Empty)]), 1);
        assert_eq!(enter_target(2, [(2, Empty), (1, Preview)]), 1);
        assert_eq!(enter_target(2, [(1, Preview), (2, Editing)]), 2);
        assert_eq!(enter_target(1, [(1, Empty), (2, Empty)]), 1);
        assert_eq!(enter_target(2, [(1, Preview), (2, Preview)]), 2);
    }

    fn window(r: LogicalRect) -> WindowRectInfo {
        WindowRectInfo {
            window_id: 42,
            owner_pid: 1,
            title: String::new(),
            owner_name: String::new(),
            logical_rect: r,
            z_order: 0,
        }
    }

    #[test]
    fn hover_uses_frontmost_visible_bounds_and_exclusive_edges() {
        let screen = LogicalRect::new(0., 0., 1440., 900.);
        let front = window(LogicalRect::new(100., 30., 400., 300.));
        let windows = clip(&[front, window(screen)], screen);
        for _ in 0..250 {
            assert_eq!(hit(&windows, PointF::new(100., 30.)), Some(0));
            assert_eq!(hit(&windows, PointF::new(500., 30.)), Some(1));
            assert_eq!(hit(&windows, PointF::new(499., 329.)), Some(0));
            assert_eq!(hit(&windows, PointF::new(1440., 330.)), None);
        }
        assert_eq!(hit(&[], PointF::default()), None);
    }

    #[test]
    fn mixed_dpi_negative_origin_and_full_screen_clip_to_native_pixels() {
        let left = LogicalRect::new(-1680., -100., 1680., 1050.);
        let right = LogicalRect::new(0., 0., 2560., 1440.);
        let crossing = window(LogicalRect::new(-100., 50., 480., 150.));
        let left_windows = clip(&[crossing.clone(), window(left)], left);
        assert_eq!(
            PhysicalRect::from_logical_rect_f(bounds(&left_windows[0]), 2.),
            PhysicalRect::new(3160, 300, 200, 300)
        );
        assert_eq!(
            PhysicalRect::from_logical_rect_f(bounds(&left_windows[1]), 2.),
            PhysicalRect::new(0, 0, 3360, 2100)
        );
        let right_windows = clip(
            &[
                crossing,
                window(left),
                window(LogicalRect::new(1., 1., 5., 10.)),
            ],
            right,
        );
        assert_eq!(right_windows.len(), 1);
        assert_eq!(
            PhysicalRect::from_logical_rect_f(bounds(&right_windows[0]), 1.),
            PhysicalRect::new(0, 50, 380, 150)
        );
        let r = LogicalRect::new(12.8, 0., 320., 480.);
        assert_eq!(
            PhysicalRect::from_logical_rect_f(bounds(&window(r)), 1.25),
            PhysicalRect::new(16, 0, 400, 600)
        );
    }

    #[test]
    fn drag_beats_window_and_no_hit_does_not_select_everything() {
        let origin = PointF::new(20., 30.);
        let w = window(LogicalRect::new(0., 0., 640., 480.));
        assert_eq!(resolve(origin, origin, Some(&w)), Some((bounds(&w), true)));
        assert_eq!(resolve(origin, origin, None), None);
        assert_eq!(resolve(origin, PointF::new(100., 30.), Some(&w)), None);
        for candidate in [None, Some(&w)] {
            assert_eq!(
                resolve(origin, PointF::new(10., 20.), candidate),
                Some((RectF::new(10., 20., 10., 10.), false))
            );
        }
    }
}
