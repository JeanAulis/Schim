//! Shared appearance and monitor-local positioning for floating controls.
use schim_core::{LogicalRect, ThemeMode};
use winit::window::{Theme, Window};

/// Cache system appearance per window. It is first queried only when that
/// window actually needs themed controls. Nothing runs on the freeze path.
#[derive(Default)]
pub(crate) struct Appearance(Option<Theme>);

impl Appearance {
    pub(crate) fn changed(&mut self, theme: Theme) {
        self.0 = Some(theme);
    }

    pub(crate) fn dark(&mut self, mode: ThemeMode, window: &Window) -> bool {
        match mode {
            ThemeMode::Light => false,
            ThemeMode::Dark => true,
            ThemeMode::System => {
                *self
                    .0
                    .get_or_insert_with(|| window.theme().unwrap_or(Theme::Dark))
                    == Theme::Dark
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Panel {
    Recording,
    Scroll,
}

/// The region and monitor are both in global logical units, including negative
/// monitor origins. Prefer a clear edge, reducing margins before covering any
/// selected pixels. Full-screen selection still relies on native exclusions.
pub(crate) fn panel_origin(
    panel: Panel,
    screen: LogicalRect,
    region: LogicalRect,
    (w, h): (f64, f64),
) -> (f64, f64) {
    let candidates = [
        (region.x, region.y - h - 10.),
        (region.x, region.bottom() + 10.),
        (region.right() + 12., region.y),
        (region.x - w - 12., region.y),
    ];
    let order = match panel {
        Panel::Recording => [0, 1, 2, 3],
        Panel::Scroll => [2, 3, 0, 1],
    };
    let clamp = |(x, y): (f64, f64), margin: f64| {
        let lo_x = screen.x + margin;
        let lo_y = screen.y + margin;
        (
            x.clamp(lo_x, (screen.right() - w - margin).max(lo_x)),
            y.clamp(lo_y, (screen.bottom() - h - margin).max(lo_y)),
        )
    };
    for margin in [8., 0.] {
        for idx in order {
            let (x, y) = clamp(candidates[idx], margin);
            if region.intersect(&LogicalRect::new(x, y, w, h)).is_none() {
                return (x, y);
            }
        }
    }
    let fallback = match panel {
        Panel::Recording => (region.x, screen.y + 16.),
        Panel::Scroll => (screen.right() - w - 10., region.y),
    };
    clamp(fallback, 8.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hud_uses_available_space_before_overlapping_the_region() {
        let screen = LogicalRect::new(-1440., -160., 1440., 900.);
        for (panel, w, h) in [
            (Panel::Recording, 226., 40.),
            (Panel::Recording, 280., 40.),
            (Panel::Scroll, 224., 312.),
            (Panel::Scroll, 224., 440.),
        ] {
            for region in [
                LogicalRect::new(-1320., 0., 800., 450.),
                LogicalRect::new(-1440., -160., 1440., 450.),
                LogicalRect::new(-1440., -160., 840., 900.),
                LogicalRect::new(-540., -160., 540., 900.),
                LogicalRect::new(-1440., 320., 1440., 420.),
            ] {
                let (x, y) = panel_origin(panel, screen, region, (w, h));
                let bounds = LogicalRect::new(x, y, w, h);
                assert!(
                    bounds.intersect(&region).is_none(),
                    "{bounds:?} / {region:?}"
                );
                assert_eq!(bounds.intersect(&screen), Some(bounds));
            }
            let (x, y) = panel_origin(panel, screen, screen, (w, h));
            assert!(
                x >= screen.x
                    && y >= screen.y
                    && x + w <= screen.right()
                    && y + h <= screen.bottom()
            );
        }
        let region = LogicalRect::new(-800., 100., 400., 300.);
        assert_eq!(
            panel_origin(Panel::Recording, screen, region, (226., 40.)),
            (-800., 50.)
        );
        assert_eq!(
            panel_origin(Panel::Scroll, screen, region, (224., 312.)),
            (-388., 100.)
        );
    }
}
