//! Optional local navigation for confirmed captures and Pin editing.
//! Until Tab or More is used, all configured shortcuts keep their usual priority.

use schim_core::{PointF, ThemeMode};
use schim_render::{ToolbarButtonKind as Button, ToolbarControls, ToolbarLayout};
use winit::keyboard::{Key, ModifiersState, NamedKey};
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

#[derive(Default)]
pub(crate) struct ToolbarInput {
    pub(crate) appearance: Appearance,
    pub(crate) controls: ToolbarControls,
    swallowed: Option<NamedKey>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Navigation {
    Pass,
    Redraw,
    Activate(Button),
}

impl ToolbarInput {
    pub(crate) fn view(
        &mut self,
        mode: ThemeMode,
        window: &Window,
        visible: bool,
    ) -> ToolbarControls {
        if visible {
            self.controls.dark = self.appearance.dark(mode, window);
        } else {
            self.dismiss();
        }
        self.controls
    }

    pub(crate) fn sync(&mut self, layout: &ToolbarLayout) -> bool {
        let old_focus = self.controls.focus;
        self.controls.expanded = layout.expanded;
        if let Some(focus) = self.controls.focus {
            if !layout.buttons.iter().any(|b| b.kind == focus) {
                self.controls.focus = None;
            } else if layout.expanded && focus == Button::More {
                self.controls.focus = layout
                    .buttons
                    .iter()
                    .find(|b| layout.secondary_rect.contains(b.rect.center()))
                    .map(|b| b.kind);
            }
        }
        old_focus != self.controls.focus
    }

    pub(crate) fn handles_escape(&self, repeat: bool) -> bool {
        self.controls.expanded
            || self.controls.focus.is_some()
            || (repeat && self.swallowed == Some(NamedKey::Escape))
    }

    pub(crate) fn dismiss(&mut self) -> bool {
        let changed = self.controls.expanded || self.controls.focus.is_some();
        self.controls.expanded = false;
        self.controls.focus = None;
        changed
    }

    pub(crate) fn toggle(&mut self) {
        self.controls.expanded = !self.controls.expanded;
    }

    /// An outside press dismisses the expanded row without also drawing,
    /// clearing the selection or triggering a configured mouse gesture.
    pub(crate) fn outside_press(&mut self, layout: &ToolbarLayout, pt: PointF, left: bool) -> bool {
        if self.controls.expanded != layout.expanded
            || (self.controls.expanded && (!left || layout.hit_test(pt).is_none()))
        {
            self.dismiss();
            return true;
        }
        false
    }

    pub(crate) fn key(
        &mut self,
        key: &Key,
        mods: ModifiersState,
        repeat: bool,
        bound: bool,
        layout: &ToolbarLayout,
    ) -> Navigation {
        if !repeat {
            self.swallowed = None;
        }
        let Key::Named(key) = key else {
            return Navigation::Pass;
        };
        if repeat && self.swallowed == Some(*key) {
            return Navigation::Redraw;
        }
        if layout.buttons.is_empty()
            || mods
                .intersects(ModifiersState::SUPER | ModifiersState::CONTROL | ModifiersState::ALT)
        {
            return Navigation::Pass;
        }
        let engaged = self.controls.focus.is_some() || self.controls.expanded;
        if !engaged && (bound || *key != NamedKey::Tab) {
            return Navigation::Pass;
        }
        match key {
            NamedKey::Escape => {
                self.dismiss();
                self.swallowed = Some(*key);
                Navigation::Redraw
            }
            NamedKey::Enter | NamedKey::Space => {
                self.swallowed = Some(*key);
                if let Some(kind) = self.controls.focus
                    && layout.buttons.iter().any(|b| b.kind == kind)
                {
                    if kind != Button::More {
                        self.dismiss();
                    }
                    return Navigation::Activate(kind);
                }
                self.dismiss();
                Navigation::Redraw
            }
            NamedKey::Tab
            | NamedKey::ArrowRight
            | NamedKey::ArrowDown
            | NamedKey::ArrowLeft
            | NamedKey::ArrowUp => {
                let reverse = matches!(key, NamedKey::ArrowLeft | NamedKey::ArrowUp)
                    || (*key == NamedKey::Tab && mods.shift_key());
                let buttons = &layout.buttons;
                let n = buttons.len();
                let mut idx = buttons
                    .iter()
                    .position(|b| Some(b.kind) == self.controls.focus)
                    .unwrap_or(if reverse { 0 } else { n - 1 });
                for _ in 0..n {
                    idx = if reverse {
                        (idx + n - 1) % n
                    } else {
                        (idx + 1) % n
                    };
                    let b = buttons[idx];
                    if b.kind != Button::StrokeIndicator
                        && (!layout.expanded || layout.secondary_rect.contains(b.rect.center()))
                    {
                        self.controls.focus = Some(b.kind);
                        break;
                    }
                }
                Navigation::Redraw
            }
            _ => Navigation::Pass,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use schim_core::RectF;
    use schim_render::ToolbarButtonRect;

    fn sample(expanded: bool) -> ToolbarLayout {
        let mut layout = ToolbarLayout {
            expanded,
            primary_rect: RectF::new(0., 0., 120., 42.),
            secondary_rect: RectF::new(0., 47., 120., 36.),
            ..Default::default()
        };
        let mut add = |kind, x, y| {
            layout.buttons.push(ToolbarButtonRect {
                kind,
                rect: RectF::new(x, y, 28., 28.),
            })
        };
        add(Button::More, 5., 5.);
        add(Button::Copy, 40., 5.);
        if expanded {
            add(Button::Scan, 5., 51.);
            add(Button::SaveAs, 40., 51.);
        } else {
            add(Button::StrokeIndicator, 5., 51.);
        }
        layout
    }

    #[test]
    fn unengaged_shortcuts_win_and_focus_skips_the_readout() {
        let mut input = ToolbarInput::default();
        let closed = sample(false);
        for key in [
            NamedKey::Enter,
            NamedKey::Space,
            NamedKey::Escape,
            NamedKey::Tab,
            NamedKey::ArrowLeft,
        ] {
            assert_eq!(
                input.key(
                    &Key::Named(key),
                    ModifiersState::empty(),
                    false,
                    true,
                    &closed
                ),
                Navigation::Pass
            );
        }
        assert_eq!(
            input.key(
                &Key::Named(NamedKey::Tab),
                ModifiersState::SHIFT,
                false,
                false,
                &closed
            ),
            Navigation::Redraw
        );
        assert_eq!(input.controls.focus, Some(Button::Copy));
        assert_eq!(
            input.key(
                &Key::Named(NamedKey::Enter),
                ModifiersState::empty(),
                false,
                true,
                &closed
            ),
            Navigation::Activate(Button::Copy)
        );
        assert_eq!(
            input.key(
                &Key::Named(NamedKey::Enter),
                ModifiersState::empty(),
                true,
                true,
                &closed
            ),
            Navigation::Redraw
        );
    }

    #[test]
    fn more_cycles_inside_the_drawer_and_dismisses_before_canvas_actions() {
        let mut input = ToolbarInput::default();
        let open = sample(true);
        input.controls.focus = Some(Button::More);
        input.toggle();
        input.sync(&open);
        assert_eq!(input.controls.focus, Some(Button::Scan));
        let key = |input: &mut ToolbarInput, k| {
            input.key(&Key::Named(k), ModifiersState::empty(), false, false, &open)
        };
        assert_eq!(key(&mut input, NamedKey::ArrowLeft), Navigation::Redraw);
        assert_eq!(input.controls.focus, Some(Button::SaveAs));
        assert_eq!(key(&mut input, NamedKey::Escape), Navigation::Redraw);
        assert!(!input.controls.expanded && input.controls.focus.is_none());
        assert_eq!(key(&mut input, NamedKey::Escape), Navigation::Pass);
        input.toggle();
        assert!(input.outside_press(&open, PointF::new(200., 100.), true));
        assert!(!input.controls.expanded);
    }
}
