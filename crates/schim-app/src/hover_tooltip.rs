//! When to show the tooltip of a hovered toolbar button.
//!
//! The tracker only remembers which button is under the cursor and since when; the
//! event loop asks for the next deadline (`about_to_wait`) and sleeps until then, so a
//! window resting on a button costs one extra frame, not a stream of redraws.

use std::time::{Duration, Instant};

/// How long the cursor has to rest on a button before its name appears.
pub const TOOLTIP_DELAY: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Waiting {
        since: Instant,
    },
    Shown,
    /// Clicked: stays hidden until the cursor moves to another button.
    Dismissed,
}

/// Hover state of one window's toolbar buttons; `K` identifies a button.
#[derive(Debug, Clone, Copy)]
pub struct HoverTooltip<K> {
    hovered: Option<(K, Phase)>,
}

impl<K> Default for HoverTooltip<K> {
    fn default() -> Self {
        Self { hovered: None }
    }
}

/// What the event loop has to do for a window's tooltip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TooltipPoll {
    /// Nothing pending.
    Idle,
    /// The delay just elapsed: repaint once to show the tooltip.
    Show,
    /// Wake up at this instant and poll again.
    At(Instant),
}

impl<K: Copy + PartialEq> HoverTooltip<K> {
    /// Records the button now under the cursor. Returns `true` if a visible tooltip was
    /// hidden by the change, i.e. the window must repaint.
    pub fn set_hovered(&mut self, target: Option<K>, now: Instant) -> bool {
        if self.hovered.map(|(k, _)| k) == target {
            return false;
        }
        let was_shown = self.is_visible();
        self.hovered = target.map(|k| (k, Phase::Waiting { since: now }));
        was_shown
    }

    /// Hides the tooltip after a click. Returns `true` if it was visible.
    pub fn dismiss(&mut self) -> bool {
        let was_shown = self.is_visible();
        if let Some((_, phase)) = &mut self.hovered {
            *phase = Phase::Dismissed;
        }
        was_shown
    }

    pub fn is_visible(&self) -> bool {
        matches!(self.hovered, Some((_, Phase::Shown)))
    }

    pub fn poll(&mut self, now: Instant) -> TooltipPoll {
        let Some((_, phase)) = &mut self.hovered else {
            return TooltipPoll::Idle;
        };
        let Phase::Waiting { since } = *phase else {
            return TooltipPoll::Idle;
        };
        let due = since + TOOLTIP_DELAY;
        if now >= due {
            *phase = Phase::Shown;
            TooltipPoll::Show
        } else {
            TooltipPoll::At(due)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_after_the_delay_and_hides_on_move_or_click() {
        let t0 = Instant::now();
        let mut tip = HoverTooltip::default();
        assert_eq!(tip.poll(t0), TooltipPoll::Idle);

        assert!(!tip.set_hovered(Some(1), t0));
        assert_eq!(tip.poll(t0), TooltipPoll::At(t0 + TOOLTIP_DELAY));
        // Moving within the same button keeps the timer running.
        assert!(!tip.set_hovered(Some(1), t0 + Duration::from_millis(300)));
        assert!(!tip.is_visible());
        assert_eq!(tip.poll(t0 + TOOLTIP_DELAY), TooltipPoll::Show);
        assert!(tip.is_visible());
        assert_eq!(tip.poll(t0 + TOOLTIP_DELAY * 2), TooltipPoll::Idle);

        // Moving to another button hides it and restarts the delay there.
        let t1 = t0 + Duration::from_secs(2);
        assert!(tip.set_hovered(Some(2), t1));
        assert!(!tip.is_visible());
        assert_eq!(tip.poll(t1), TooltipPoll::At(t1 + TOOLTIP_DELAY));
        assert_eq!(tip.poll(t1 + TOOLTIP_DELAY), TooltipPoll::Show);

        // A click hides it for good while the cursor stays on that button.
        assert!(tip.dismiss());
        assert!(!tip.is_visible());
        assert_eq!(tip.poll(t1 + TOOLTIP_DELAY * 4), TooltipPoll::Idle);
        assert!(!tip.set_hovered(Some(2), t1 + TOOLTIP_DELAY * 5));
        assert_eq!(tip.poll(t1 + TOOLTIP_DELAY * 9), TooltipPoll::Idle);

        // Leaving the bar clears everything.
        assert!(!tip.set_hovered(None, t1));
        assert_eq!(tip.poll(t1 + TOOLTIP_DELAY * 9), TooltipPoll::Idle);
    }
}
