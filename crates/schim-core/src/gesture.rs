//! Double-click detection shared by the capture overlay and the Settings shortcut recorder.

use std::time::{Duration, Instant};

use crate::geometry::PointF;

/// Fallback when the OS double-click interval is unavailable.
pub const DEFAULT_DOUBLE_CLICK_INTERVAL: Duration = Duration::from_millis(400);

/// Farthest (in logical points) the second press may land from the first and still count.
pub const DOUBLE_CLICK_SLOP: f32 = 6.0;

/// Mouse button a [`ClickTracker`] distinguishes double clicks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClickButton {
    Left,
    Middle,
    Right,
}

/// Recognises double clicks from raw press / release events.
///
/// Two presses of the same button form a double click when the second comes within
/// `interval` of the first and lands within `slop` points of it. A press that is dragged
/// farther than `slop` before release can't start a double click, and a completed double
/// click is consumed, so a third quick press starts a new sequence instead of firing again.
#[derive(Debug, Clone)]
pub struct ClickTracker {
    interval: Duration,
    slop: f32,
    last: Option<(ClickButton, Instant, PointF)>,
}

impl Default for ClickTracker {
    fn default() -> Self {
        Self::new(DEFAULT_DOUBLE_CLICK_INTERVAL, DOUBLE_CLICK_SLOP)
    }
}

impl ClickTracker {
    pub fn new(interval: Duration, slop: f32) -> Self {
        Self {
            interval,
            slop,
            last: None,
        }
    }

    pub fn interval(&self) -> Duration {
        self.interval
    }

    /// Records a press at `pos`; returns `true` when it completes a double click.
    pub fn press(&mut self, button: ClickButton, at: Instant, pos: PointF) -> bool {
        let is_double = self.last.is_some_and(|(b, t, p)| {
            b == button
                && at
                    .checked_duration_since(t)
                    .is_some_and(|dt| dt <= self.interval)
                && p.distance_to(pos) <= self.slop
        });
        self.last = if is_double {
            None
        } else {
            Some((button, at, pos))
        };
        is_double
    }

    /// Records a release; a press dragged beyond the slop no longer starts a double click.
    pub fn release(&mut self, pos: PointF) {
        if self
            .last
            .is_some_and(|(_, _, p)| p.distance_to(pos) > self.slop)
        {
            self.last = None;
        }
    }

    pub fn reset(&mut self) {
        self.last = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracker() -> (ClickTracker, Instant) {
        (
            ClickTracker::new(Duration::from_millis(400), DOUBLE_CLICK_SLOP),
            Instant::now(),
        )
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn two_quick_close_presses_are_a_double_click() {
        let (mut c, t0) = tracker();
        let p = PointF::new(100.0, 100.0);
        assert!(!c.press(ClickButton::Left, t0, p));
        c.release(p);
        assert!(c.press(ClickButton::Left, t0 + ms(250), PointF::new(103.0, 104.0)));
    }

    #[test]
    fn interval_boundary_is_inclusive_and_slower_presses_are_single() {
        let (mut c, t0) = tracker();
        let p = PointF::new(10.0, 10.0);
        assert!(!c.press(ClickButton::Left, t0, p));
        assert!(c.press(ClickButton::Left, t0 + ms(400), p));

        let (mut c, t0) = tracker();
        assert!(!c.press(ClickButton::Right, t0, p));
        assert!(!c.press(ClickButton::Right, t0 + ms(401), p));
        // The slow press becomes the first press of a new sequence.
        assert!(c.press(ClickButton::Right, t0 + ms(600), p));
    }

    #[test]
    fn presses_too_far_apart_are_single() {
        let (mut c, t0) = tracker();
        assert!(!c.press(ClickButton::Left, t0, PointF::new(0.0, 0.0)));
        // 6.0 away is still within the slop, 6.5 is not.
        assert!(c.press(ClickButton::Left, t0 + ms(100), PointF::new(6.0, 0.0)));
        assert!(!c.press(ClickButton::Left, t0 + ms(200), PointF::new(20.0, 0.0)));
        assert!(!c.press(ClickButton::Left, t0 + ms(300), PointF::new(26.5, 0.0)));
    }

    #[test]
    fn different_buttons_do_not_combine() {
        let (mut c, t0) = tracker();
        let p = PointF::new(5.0, 5.0);
        assert!(!c.press(ClickButton::Left, t0, p));
        assert!(!c.press(ClickButton::Right, t0 + ms(100), p));
        assert!(c.press(ClickButton::Right, t0 + ms(200), p));
    }

    #[test]
    fn dragged_press_cannot_start_a_double_click() {
        let (mut c, t0) = tracker();
        let p = PointF::new(50.0, 50.0);
        assert!(!c.press(ClickButton::Left, t0, p));
        c.release(PointF::new(90.0, 50.0));
        assert!(!c.press(ClickButton::Left, t0 + ms(150), p));
    }

    #[test]
    fn third_press_does_not_fire_again_and_reset_clears() {
        let (mut c, t0) = tracker();
        let p = PointF::new(1.0, 1.0);
        assert!(!c.press(ClickButton::Left, t0, p));
        assert!(c.press(ClickButton::Left, t0 + ms(100), p));
        assert!(!c.press(ClickButton::Left, t0 + ms(200), p));

        c.reset();
        assert!(!c.press(ClickButton::Left, t0 + ms(250), p));
    }
}
