//! Settings-only navigation. No additional global shortcuts, persisted keys,
//! service lookups or work on the capture path.
use super::*;
use SettingsButtonKind as Button;
use SettingsOutcome::{None as Idle, Redraw};
use schim_core::{RectF, ShortcutConfig};
use schim_render::settings_view::{Destination, SettingsNavigation, SettingsSearch};
use std::sync::mpsc;
use winit::event::Ime;

#[derive(Default)]
pub(super) struct Navigation {
    pub(super) updates: bool,
    pub(super) requests: schim_render::settings_view::RequestFilter,
    pub(super) target: Option<Destination>,
    pub(super) reveal: bool,
    pub(super) focus: Option<Button>,
    pub(super) search: Option<SettingsSearch>,
    paste: Option<mpsc::Receiver<Option<String>>>,
    wheel: f32,
}

impl Navigation {
    pub(super) fn locate(&mut self, dest: Destination) {
        self.target = Some(dest);
        self.reveal = true;
        self.focus = None;
    }
    pub(super) fn view(&self) -> SettingsNavigation<'_> {
        SettingsNavigation {
            updates: self.updates,
            requests: Some(&self.requests),
            target: self.target,
            search: self.search.as_ref(),
            focus: self.focus,
        }
    }
    pub(super) fn poll_paste(&mut self, bindings: &ShortcutConfig) {
        if let Some(rx) = &self.paste {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return,
                Ok(Some(text)) => self.insert(&text, bindings),
                _ => {}
            }
            self.paste = None;
        }
    }

    fn insert(&mut self, text: &str, bindings: &ShortcutConfig) {
        self.paste = None;
        if let Some(search) = &mut self.search {
            if text.chars().all(char::is_control) {
                search.preedit.clear();
                return;
            }
            search.edit(text, false, false);
            search.refresh(bindings);
        }
    }

    pub(super) fn scroll_search(&mut self, dy: f32) -> bool {
        let Some(search) = self.search.as_mut() else {
            return false;
        };
        self.wheel += dy;
        let delta = (self.wheel / 24.).trunc() as isize;
        self.wheel -= delta as f32 * 24.;
        search.step(delta);
        true
    }

    /// A search result is a row, not necessarily a button. A disabled row
    /// can still be shown but must never gain a keyboard activation path.
    pub(super) fn reveal_result(
        target: Option<Destination>,
        layout: &SettingsLayout,
        scroll: f32,
    ) -> (Option<Button>, f32) {
        let Some(row) = layout.target_rect else {
            return (None, scroll);
        };
        let focus = layout
            .body_actions
            .iter()
            .find(|(kind, rect)| {
                if !row.contains(rect.center()) {
                    return false;
                }
                match target {
                    Some(Destination::Shortcut(slot)) => *kind == Button::SlotPill(slot),
                    Some(Destination::Field(_, field)) => *kind == Button::EditField(field),
                    Some(Destination::Preference(_, id)) => matches!(
                        kind,
                        Button::DropdownTrigger(d) | Button::DropdownOption(d, _) if *d == id
                    ),
                    _ => true,
                }
            })
            .map(|(kind, _)| *kind);
        (
            focus,
            (scroll + row.y - layout.body_rect.y - 32.).clamp(0., layout.body_max_scroll),
        )
    }
}

impl SettingsWindow {
    pub(super) fn open_search(&mut self) -> SettingsOutcome {
        self.cancel_recording();
        self.open_dropdown = None;
        // Return keyboard focus to the field on Escape. Leave text input
        // disarmed so a late IME commit cannot edit the previous draft.
        if let Some(editor) = self.editor()
            && let Some(field) = editor.focus
        {
            editor.focus(None);
            self.navigation.focus = Some(Button::EditField(field));
        }
        let mut search = SettingsSearch::default();
        search.refresh(&self.config.shortcuts);
        self.navigation.search = Some(search);
        self.navigation.wheel = 0.;
        self.hovered_button = None;
        Redraw
    }

    pub(super) fn close_search(&mut self) {
        self.navigation.paste = None;
        if self.navigation.search.take().is_some() {
            self.hovered_button = None;
        }
    }

    pub(super) fn jump(&mut self, dest: Destination) -> SettingsOutcome {
        self.switch_category(dest.category());
        self.navigation.updates = dest.is_updates();
        self.body_scroll_y = 0.;
        self.log_scroll_y = 0.;
        self.navigation.locate(dest);
        if let Some(editor) = self.editor() {
            editor.focus(None);
        }
        Redraw
    }

    pub fn on_ime(&mut self, ime: Ime) -> SettingsOutcome {
        if self.feedback.blocked() || self.pending_confirmation.is_some() {
            return Idle;
        }
        let Some(search) = &mut self.navigation.search else {
            if self.active_category == SettingsCategory::Translation && self.open_dropdown.is_none()
            {
                return self.translation.name_ime(ime);
            }
            return Idle;
        };
        match ime {
            Ime::Commit(text) => self.navigation.insert(&text, &self.config.shortcuts),
            Ime::Preedit(text, _) => {
                self.navigation.paste = None;
                search.preedit = text
                    .chars()
                    .filter(|ch| !ch.is_control())
                    .take(96)
                    .collect();
            }
            Ime::Disabled => search.preedit.clear(),
            Ime::Enabled => return Idle,
        }
        Redraw
    }

    pub(super) fn search_click(&mut self, hit: Option<Button>) -> SettingsOutcome {
        let Some(search) = self.navigation.search.as_mut() else {
            return Idle;
        };
        match hit {
            Some(Button::SearchInput) => {
                if search.preedit.is_empty()
                    && let Some(index) =
                        closest_cursor(&self.layout.search_positions, self.cursor_logical.x)
                {
                    self.navigation.paste = None;
                    search.cursor = index.min(search.query.chars().count());
                    search.select_all = false;
                }
            }
            Some(Button::SearchItem(index)) => {
                search.selected = index;
                if let Some(dest) = search.current() {
                    return self.jump(dest);
                }
            }
            Some(Button::ModalPanel) => return Idle,
            _ => self.close_search(),
        }
        Redraw
    }

    fn search_key(&mut self, event: &KeyEvent) -> SettingsOutcome {
        let primary = primary_modifier(self.modifiers);
        let Some(search) = &mut self.navigation.search else {
            return Idle;
        };
        let PhysicalKey::Code(key) = event.physical_key else {
            return Idle;
        };
        if key == KeyCode::KeyW && primary {
            self.close_search();
            return self.request_close();
        }
        // Candidate navigation belongs to the input method.
        if !search.preedit.is_empty() {
            return Idle;
        }
        self.navigation.paste = None;
        let len = search.query.chars().count();
        match key {
            KeyCode::Escape => self.close_search(),
            KeyCode::Enter | KeyCode::NumpadEnter if !event.repeat => {
                if let Some(dest) = search.current() {
                    return self.jump(dest);
                }
            }
            KeyCode::ArrowUp => search.step(-1),
            KeyCode::ArrowDown => search.step(1),
            KeyCode::Tab => search.step(if self.modifiers.shift_key() { -1 } else { 1 }),
            KeyCode::PageUp => search.step(-8),
            KeyCode::PageDown => search.step(8),
            KeyCode::KeyA | KeyCode::KeyF if primary => {
                search.select_all = true;
                search.cursor = len;
            }
            KeyCode::KeyV if primary && !event.repeat => {
                self.navigation.paste = Some(services::background(&self.window, || {
                    schim_pal::platform::default_clipboard().read_text()
                }));
            }
            KeyCode::ArrowLeft | KeyCode::Home => {
                search.cursor = if primary || search.select_all || key == KeyCode::Home {
                    0
                } else {
                    search.cursor.saturating_sub(1)
                };
                search.select_all = false;
            }
            KeyCode::ArrowRight | KeyCode::End => {
                search.cursor = if primary || search.select_all || key == KeyCode::End {
                    len
                } else {
                    (search.cursor + 1).min(len)
                };
                search.select_all = false;
            }
            KeyCode::Backspace | KeyCode::Delete => {
                search.edit("", key == KeyCode::Backspace, key == KeyCode::Delete);
                search.refresh(&self.config.shortcuts);
            }
            _ if !primary && !self.modifiers.control_key() => {
                if let Some(text) = &event.text
                    && text.chars().any(|ch| !ch.is_control())
                {
                    self.navigation.insert(text, &self.config.shortcuts);
                }
            }
            _ => return Idle,
        }
        Redraw
    }

    pub(super) fn navigation_key(&mut self, event: &KeyEvent) -> Option<SettingsOutcome> {
        if self.recording_slot.is_some() {
            return None;
        }
        if self.navigation.search.is_some() {
            return Some(self.search_key(event));
        }
        let PhysicalKey::Code(key) = event.physical_key else {
            return None;
        };
        if self.active_category == SettingsCategory::Translation && self.translation.composing() {
            return Some(Idle);
        }
        if primary_modifier(self.modifiers) && key == KeyCode::KeyF {
            return Some(self.open_search());
        }
        if let Some(id) = self.open_dropdown {
            let items = &self.layout.dropdown_items;
            let current = self.navigation.focus;
            let index = items.iter().position(|(k, _)| Some(*k) == current);
            match key {
                KeyCode::ArrowUp | KeyCode::ArrowDown | KeyCode::Tab => {
                    let reverse = key == KeyCode::ArrowUp
                        || (key == KeyCode::Tab && self.modifiers.shift_key());
                    if let Some(idx) = next_index(index, items.len(), reverse) {
                        self.navigation.focus = Some(items[idx].0);
                    }
                    return Some(Redraw);
                }
                KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space => {
                    if let Some(i) = index
                        && !event.repeat
                    {
                        let button = items[i].0;
                        self.navigation.focus = Some(Button::DropdownTrigger(id));
                        return Some(self.invoke(button));
                    }
                    return Some(Idle);
                }
                KeyCode::Escape => {
                    self.open_dropdown = None;
                    self.navigation.focus = Some(Button::DropdownTrigger(id));
                    return Some(Redraw);
                }
                _ => return None,
            }
        }
        if let Some(field) = self.editor().and_then(|editor| editor.focus) {
            // While typing, Tab moves between editable fields as before.
            // Esc exits text input at this field, ready to resume traversal.
            self.navigation.focus = (key == KeyCode::Escape).then_some(Button::EditField(field));
            return None;
        }
        if key == KeyCode::Tab {
            self.advance_focus(self.modifiers.shift_key());
            return Some(Redraw);
        }
        if matches!(key, KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space)
            && let Some(btn) = self.navigation.focus
            && self.layout.buttons.iter().any(|(kind, _)| *kind == btn)
        {
            return Some(if event.repeat { Idle } else { self.invoke(btn) });
        }
        None
    }

    fn advance_focus(&mut self, reverse: bool) {
        let Some((kind, rect)) = next_action(&self.layout, self.navigation.focus, reverse) else {
            return;
        };
        // A focus ring alone must not start editing, move the caret to the
        // last pointer location or trap Tab inside the form.
        self.navigation.target = None;
        self.navigation.focus = Some(kind);
        if let Some(area) = rect {
            self.body_scroll_y = scroll_to(area, &self.layout, self.body_scroll_y);
        }
    }
}

pub(super) fn closest_cursor(positions: &[(f32, usize)], x: f32) -> Option<usize> {
    positions
        .iter()
        .min_by(|a, b| (a.0 - x).abs().total_cmp(&(b.0 - x).abs()))
        .map(|p| p.1)
}

fn next_index(current: Option<usize>, len: usize, reverse: bool) -> Option<usize> {
    if len == 0 {
        return None;
    }
    Some(if reverse {
        current.map_or(len - 1, |i| (i + len - 1) % len)
    } else {
        current.map_or(0, |i| (i + 1) % len)
    })
}

fn next_action(
    layout: &SettingsLayout,
    focus: Option<Button>,
    reverse: bool,
) -> Option<(Button, Option<RectF>)> {
    let body = layout.body_rect;
    let fixed = layout
        .buttons
        .iter()
        .filter(|(_, r)| !body.contains(r.center()));
    let head = fixed
        .clone()
        .filter(|(_, r)| r.center().y < body.bottom() || r.x < body.x)
        .map(|(k, _)| (*k, None));
    let tail = fixed
        .filter(|(_, r)| r.center().y >= body.bottom() && r.x >= body.x)
        .map(|(k, _)| (*k, None));
    let items = head
        .chain(layout.body_actions.iter().map(|(k, r)| (*k, Some(*r))))
        .chain(tail);
    let index = items.clone().position(|(kind, _)| Some(kind) == focus);
    let next = next_index(index, items.clone().count(), reverse)?;
    items.clone().nth(next)
}

fn scroll_to(area: RectF, layout: &SettingsLayout, scroll: f32) -> f32 {
    let body = layout.body_rect;
    (scroll + (area.y - body.y - 8.).min(0.) + (area.bottom() - body.bottom() + 8.).max(0.))
        .clamp(0., layout.body_max_scroll)
}

#[cfg(test)]
mod tests {
    use super::*;
    use schim_core::settings::DELAYS;
    #[test]
    fn tab_order_reveals_unclipped_rows_and_wraps_both_ways() {
        let mut layout = SettingsLayout {
            body_rect: RectF::new(176., 52., 644., 488.),
            body_max_scroll: 333.,
            ..Default::default()
        };
        let delay = Button::DropdownOption(DropdownId::CaptureDelay, DELAYS.len() - 1);
        let row = RectF::new(560., 810., 46., 28.);
        layout.buttons = vec![
            (Button::FindSettings, RectF::new(10., 48., 146., 28.)),
            (Button::Close, RectF::new(730., 548., 70., 28.)),
        ];
        layout.body_actions = vec![(delay, row)];
        layout.target_rect = Some(RectF::new(196., 800., 604., 48.));
        assert_eq!(layout.hit_test(row.center()), None);
        assert_eq!(
            next_action(&layout, Some(Button::FindSettings), false),
            Some((delay, Some(row)))
        );
        assert_eq!(
            next_action(&layout, Some(Button::Close), true),
            Some((delay, Some(row)))
        );
        assert_eq!(
            next_action(&layout, Some(Button::Close), false),
            Some((Button::FindSettings, None))
        );
        assert_eq!(
            next_action(&layout, Some(Button::FindSettings), true),
            Some((Button::Close, None))
        );
        let scroll = scroll_to(row, &layout, 0.);
        assert_eq!(row.bottom() - scroll, layout.body_rect.bottom() - 8.);
        let (focus, scroll) = Navigation::reveal_result(
            Some(Destination::Preference(
                SettingsCategory::Capture,
                DropdownId::CaptureDelay,
            )),
            &layout,
            0.,
        );
        assert_eq!(focus, Some(delay));
        assert!(row.bottom() - scroll <= layout.body_rect.bottom());
        assert_eq!(next_index(None, 0, true), None);
    }
    #[test]
    fn keyboard_traversal_can_leave_the_form_in_both_directions() {
        use schim_render::settings_view::ServiceField;
        let field = Button::EditField(ServiceField::Name);
        let input = RectF::new(436., 296., 342., 28.);
        let test = RectF::new(646., 358., 132., 28.);
        let layout = SettingsLayout {
            body_rect: RectF::new(176., 52., 644., 488.),
            buttons: vec![(Button::SaveService, RectF::new(730., 548., 70., 28.))],
            body_actions: vec![(field, input), (Button::TestService, test)],
            ..Default::default()
        };
        assert_eq!(
            next_action(&layout, Some(field), false),
            Some((Button::TestService, Some(test)))
        );
        assert_eq!(
            next_action(&layout, Some(Button::TestService), false),
            Some((Button::SaveService, None))
        );
        assert_eq!(
            next_action(&layout, Some(Button::TestService), true),
            Some((field, Some(input)))
        );
    }

    #[test]
    fn search_editing_is_local_bounded_and_handles_unicode_and_ime() {
        let mut nav = Navigation {
            search: Some(SettingsSearch::default()),
            ..Default::default()
        };
        let stops = [(22., 0), (37., 1), (52., 2)];
        assert_eq!(closest_cursor(&stops, -1.), Some(0));
        assert_eq!(closest_cursor(&stops, 34.), Some(1));
        assert_eq!(closest_cursor(&stops, 60.), Some(2));
        let bindings = ShortcutConfig::default();
        nav.insert("长图", &bindings);
        let search = nav.search.as_mut().unwrap();
        assert_eq!(
            search.current(),
            Some(Destination::Preference(
                SettingsCategory::Capture,
                DropdownId::ScrollCaptureRateMode
            ))
        );
        search.cursor = 1;
        search.edit("截", false, false);
        assert_eq!(search.query, "长截图");
        search.edit("", true, false);
        assert_eq!(search.query, "长图");
        search.select_all = true;
        search.preedit = "dai".to_owned();
        nav.insert("", &bindings);
        let search = nav.search.as_mut().unwrap();
        assert!(search.preedit.is_empty() && search.select_all);
        assert_eq!(search.query, "长图");
        search.preedit = "dai".to_owned();
        nav.insert("代理", &bindings);
        let search = nav.search.as_mut().unwrap();
        assert!(search.preedit.is_empty());
        assert_eq!(
            search.current(),
            Some(Destination::Page(SettingsCategory::Proxy))
        );
        search.select_all = true;
        nav.insert(&"x\n".repeat(250), &bindings);
        assert_eq!(nav.search.as_ref().unwrap().query, "x".repeat(96));
        assert!(nav.scroll_search(-15.));
        nav.search = None;
        assert!(!nav.scroll_search(40.));
    }
}
