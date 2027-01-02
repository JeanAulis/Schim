//! Keep the draft confirmation and failure escalation mutually exclusive.
//! Repeated redraws never count as user actions.
use super::*;
use crate::config::services::Changes;
use SettingsButtonKind as Button;
use schim_pal::platform::{credentials::System, reduce_motion};
use schim_render::settings_view::{DialogView, FeedbackView};
use std::time::Duration;

const WINDOW: Duration = Duration::from_secs(4);
const DEBOUNCE: Duration = Duration::from_millis(250);
const SHAKE: Duration = Duration::from_millis(220);
const RISE: Duration = Duration::from_millis(240);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Pages {
    proxy: bool,
    translation: bool,
}
impl Pages {
    fn affected(self, action: Button, page: SettingsCategory) -> Self {
        use Button::*;
        match action {
            Close | QuitApp | RestartApp | InstallUpdate | ReloadFromDisk | ResetAllDefaults
            | UndoReset => self,
            AddService | EditService(_) | DeleteService(_) | ActivateService(_) => Self {
                proxy: false,
                ..self
            },
            ResetPageDefaults => Self {
                proxy: self.proxy && page == SettingsCategory::Proxy,
                translation: self.translation && page == SettingsCategory::Translation,
            },
            _ => Self::default(),
        }
    }
    fn any(self) -> bool {
        self.proxy || self.translation
    }
}

enum Dialog {
    Unsaved(Button, Pages),
    Alert(String),
    Delete(u64),
}
impl Dialog {
    fn buttons(&self) -> usize {
        match self {
            Self::Unsaved(..) => 3,
            Self::Delete(_) => 2,
            Self::Alert(_) => 1,
        }
    }
}

struct Series {
    action: Button,
    message: String,
    last: Instant,
    count: u8,
}

#[derive(Default)]
pub(super) struct State {
    dialog: Option<Dialog>,
    focus: usize,
    series: Option<Series>,
    motion: Option<(Instant, Duration)>,
    last_action: Option<Button>,
    resume: Option<Button>,
}

impl State {
    pub(super) fn initial(storage_error: bool) -> Self {
        let mut state = Self::default();
        if storage_error {
            state.alert(i18n::t().storage_blocked);
        }
        state
    }

    pub(super) fn alert(&mut self, message: &str) {
        if !self.blocked() {
            self.open(Dialog::Alert(message.into()));
            tracing::warn!("blocking settings error displayed");
        }
    }

    pub(super) fn blocked(&self) -> bool {
        self.dialog.is_some()
    }

    pub(super) fn reset(&mut self) {
        self.series = None;
        self.motion = None;
        self.last_action = None;
    }

    pub(super) fn begin(&mut self, action: Button) {
        if self.last_action != Some(action) {
            self.reset();
            self.last_action = Some(action);
        }
    }

    fn open(&mut self, dialog: Dialog) {
        self.reset();
        // Save is safe as a default. A destructive confirmation defaults to Cancel.
        self.focus = if matches!(dialog, Dialog::Unsaved(..)) {
            2
        } else {
            0
        };
        self.dialog = Some(dialog);
    }

    pub(super) fn failure(&mut self, action: Button, message: &str, now: Instant, reduced: bool) {
        if self.blocked() || message.is_empty() {
            return;
        }
        self.begin(action);
        let count = match self.series.as_ref() {
            Some(old) if old.action == action && old.message == message => {
                let gap = now.saturating_duration_since(old.last);
                if gap < DEBOUNCE {
                    return;
                }
                if gap <= WINDOW { old.count + 1 } else { 1 }
            }
            _ => 1,
        };
        tracing::debug!(?action, count, reduced, "settings feedback changed");
        self.motion = None;
        if count >= 3 {
            self.open(Dialog::Alert(message.into()));
            if !reduced {
                self.motion = Some((now, RISE));
            }
            tracing::info!(?action, "repeated settings failure shown in center");
        } else {
            self.series = Some(Series {
                action,
                message: message.into(),
                last: now,
                count,
            });
            if count == 2 && !reduced {
                self.motion = Some((now, SHAKE));
            }
        }
    }

    pub(super) fn view(&self, now: Instant) -> FeedbackView<'_> {
        let progress = self.motion.map_or(1., |(start, span)| {
            (now.saturating_duration_since(start).as_secs_f32() / span.as_secs_f32()).min(1.)
        });
        let dialog = self.dialog.as_ref().map(|d| match d {
            Dialog::Unsaved(_, pages) => DialogView::Unsaved {
                proxy: pages.proxy,
                translation: pages.translation,
            },
            Dialog::Delete(_) => DialogView::Delete,
            Dialog::Alert(msg) => DialogView::Alert(msg),
        });
        FeedbackView {
            dialog,
            focus: self.focus,
            progress: 1. - (1. - progress).powi(3),
            shake_x: if dialog.is_none() && progress < 1. {
                (progress * std::f32::consts::TAU * 2.).sin() * 4. * (1. - progress)
            } else {
                0.
            },
        }
    }

    fn key(&mut self, key: PhysicalKey, reverse: bool) -> Option<usize> {
        let n = self.dialog.as_ref()?.buttons();
        match key {
            PhysicalKey::Code(KeyCode::Escape) => Some(0),
            PhysicalKey::Code(KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space) => {
                Some(self.focus)
            }
            PhysicalKey::Code(
                code @ (KeyCode::Tab
                | KeyCode::ArrowLeft
                | KeyCode::ArrowRight
                | KeyCode::ArrowUp
                | KeyCode::ArrowDown),
            ) => {
                let backwards = matches!(code, KeyCode::ArrowLeft | KeyCode::ArrowUp)
                    || (code == KeyCode::Tab && reverse);
                self.focus = (self.focus + if backwards { n - 1 } else { 1 }) % n;
                None
            }
            _ => None,
        }
    }
}

impl SettingsWindow {
    pub fn request_close(&mut self) -> SettingsOutcome {
        self.invoke(Button::Close)
    }

    pub fn request_quit(&mut self) -> SettingsOutcome {
        self.external_action(Button::QuitApp)
    }

    pub fn request_reload(&mut self) -> SettingsOutcome {
        self.external_action(Button::ReloadFromDisk)
    }

    fn external_action(&mut self, action: Button) -> SettingsOutcome {
        if self.proxy.dirty || self.translation.dirty || self.feedback.blocked() {
            let _ = focus_regular_window(&*self.window);
        }
        self.invoke(action)
    }

    pub fn resume_action(&mut self) -> Option<SettingsOutcome> {
        self.feedback
            .resume
            .take()
            .map(|action| self.invoke(action))
    }

    pub(super) fn feedback_wake(&mut self, now: Instant) -> Option<Instant> {
        let (start, duration) = self.feedback.motion?;
        self.window.request_redraw();
        if now >= start + duration {
            self.feedback.motion = None;
            return None;
        }
        Some((now + Duration::from_millis(16)).min(start + duration))
    }

    pub(super) fn poll_editor(&mut self) {
        let Some(editor) = self.editor() else {
            return;
        };
        editor.poll();
        if let Some((action, message)) = editor.take_feedback()
            && !self.feedback.blocked()
            && self.pending_confirmation.is_none()
        {
            if let Some(msg) = message {
                self.feedback
                    .failure(action, &msg, Instant::now(), reduce_motion());
            } else {
                self.feedback.reset();
            }
        }
    }

    pub(super) fn note_error(&mut self, msg: &str) {
        let t = i18n::t();
        if [
            t.storage_blocked,
            t.tr_write_failed,
            t.tr_save_failed,
            t.storage_unavailable,
            t.tr_credentials,
        ]
        .contains(&msg)
        {
            self.feedback.alert(msg);
            return;
        }
        if let Some(action) = self.feedback.last_action
            && self.pending_confirmation.is_none()
        {
            self.feedback
                .failure(action, msg, Instant::now(), reduce_motion());
        }
    }

    pub(super) fn guard(&mut self, action: Button) -> bool {
        if self.feedback.blocked() {
            return true;
        }
        let pages = Pages {
            proxy: self.proxy.dirty,
            translation: self.translation.dirty,
        }
        .affected(action, self.active_category);
        if !pages.any() {
            return false;
        }
        self.pending_confirmation = None;
        self.pending_confirmation_detail = None;
        self.open_dropdown = None;
        self.hovered_button = None;
        self.feedback.open(Dialog::Unsaved(action, pages));
        tracing::info!(
            ?action,
            proxy = pages.proxy,
            translation_page = pages.translation,
            "unsaved changes confirmation opened"
        );
        true
    }

    pub(super) fn confirm_delete(&mut self, id: u64) {
        self.feedback.open(Dialog::Delete(id));
        tracing::debug!("service removal confirmation opened");
    }

    pub(super) fn dialog_key(&mut self, event: &KeyEvent) -> SettingsOutcome {
        if event.repeat {
            return SettingsOutcome::None;
        }
        match self
            .feedback
            .key(event.physical_key, self.modifiers.shift_key())
        {
            Some(index) => self.answer_dialog(index),
            None => SettingsOutcome::Redraw,
        }
    }

    pub(super) fn answer_dialog(&mut self, index: usize) -> SettingsOutcome {
        if self
            .feedback
            .dialog
            .as_ref()
            .is_none_or(|d| index >= d.buttons())
        {
            return SettingsOutcome::None;
        }
        let Some(dialog) = self.feedback.dialog.take() else {
            return SettingsOutcome::None;
        };
        self.feedback.reset();
        self.backdrop = None;
        self.hovered_button = None;
        tracing::debug!(choice = index, "settings dialog dismissed");
        if index == 0 {
            return SettingsOutcome::Redraw;
        }
        match dialog {
            Dialog::Delete(id) => self.service_list_action(Button::DeleteService(id), true),
            Dialog::Alert(_) => SettingsOutcome::Redraw,
            Dialog::Unsaved(action, pages) => {
                if index == 2 {
                    let mut next = self.config.clone();
                    let mut changes = Changes::new(&System);
                    // Both drafts must validate and reach disk in a single transaction.
                    for (selected, page) in [
                        (pages.proxy, SettingsCategory::Proxy),
                        (pages.translation, SettingsCategory::Translation),
                    ] {
                        let editor = if page == SettingsCategory::Proxy {
                            &self.proxy
                        } else {
                            &self.translation
                        };
                        if selected && let Err(error) = editor.stage(&mut next, &mut changes) {
                            tracing::warn!(?page, "draft validation failed; action suspended");
                            self.switch_category(page);
                            self.editor().unwrap().report_error(error);
                            self.reveal_issue();
                            self.feedback.alert(error);
                            return SettingsOutcome::Redraw;
                        }
                    }
                    let clean =
                        match changes.commit(&mut self.config, next, &AppConfig::config_path()) {
                            Ok(clean) => clean,
                            Err(error) => {
                                let page = if pages.proxy {
                                    SettingsCategory::Proxy
                                } else {
                                    SettingsCategory::Translation
                                };
                                self.switch_category(page);
                                self.editor().unwrap().report_error(error);
                                self.reveal_issue();
                                self.feedback.alert(error);
                                return SettingsOutcome::Redraw;
                            }
                        };
                    self.reset_editors(pages);
                    let t = i18n::t();
                    self.set_status(
                        if clean {
                            t.settings_status_pref_saved
                        } else {
                            t.storage_cleanup
                        }
                        .into(),
                        !clean,
                    );
                    if clean {
                        self.feedback.resume = Some(action);
                    }
                    tracing::info!(?action, clean, "drafts saved before continuing");
                    SettingsOutcome::ConfigUpdated(self.config.clone(), ConfigChange::ServicesSaved)
                } else {
                    self.reset_editors(pages);
                    tracing::info!(?action, "drafts discarded before continuing");
                    self.invoke(action)
                }
            }
        }
    }

    fn reset_editors(&mut self, pages: Pages) {
        if pages.proxy {
            self.proxy = Editor::new(&self.config, true);
        }
        if pages.translation {
            self.translation = Editor::new(&self.config, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blocked_start_is_immediate_static_and_dismissible() {
        assert!(!State::initial(false).blocked());
        let mut f = State::initial(true);
        let now = Instant::now();
        assert!(matches!(f.view(now).dialog, Some(DialogView::Alert(_))));
        assert_eq!(f.view(now).progress, 1.);
        assert!(f.motion.is_none());
        f.alert("another");
        assert!(matches!(f.view(now).dialog,Some(DialogView::Alert(m)) if m!="another"));
        assert_eq!(f.key(PhysicalKey::Code(KeyCode::Escape), false), Some(0));
    }

    #[test]
    fn identical_actions_debounce_shake_and_rise_once_then_stop() {
        let now = Instant::now();
        let mut f = State::default();
        let at = |ms| now + Duration::from_millis(ms);
        for ms in [0, 100, 230] {
            f.failure(Button::SaveService, "same", at(ms), false);
        }
        assert_eq!(f.series.as_ref().unwrap().count, 1);
        f.failure(Button::SaveService, "same", at(300), false);
        assert!(f.view(at(325)).shake_x.abs() > 1.);
        assert_eq!(f.view(at(535)).shake_x, 0.);
        f.failure(Button::SaveService, "same", at(690), false);
        assert!(matches!(
            f.view(at(690)).dialog,
            Some(DialogView::Alert("same"))
        ));
        assert_eq!(f.view(at(690)).progress, 0.);
        assert_eq!(f.view(at(930)).progress, 1.);
        f.failure(Button::TestService, "other", at(980), false);
        assert!(matches!(
            f.view(at(980)).dialog,
            Some(DialogView::Alert("same"))
        ));
    }

    #[test]
    fn success_operation_message_or_time_changes_reset_escalation() {
        let mut f = State::default();
        let mut time = Instant::now();
        for (action, msg, gap) in [
            (Button::SaveService, "one", 1),
            (Button::SaveService, "two", 1),
            (Button::TestService, "two", 1),
            (Button::TestService, "two", 5),
        ] {
            time += Duration::from_secs(gap);
            f.failure(action, msg, time, false);
            assert_eq!(f.series.as_ref().unwrap().count, 1);
        }
        f.reset();
        for _ in 0..3 {
            time += Duration::from_secs(1);
            f.failure(Button::TestService, "two", time, true);
            assert!(f.motion.is_none());
        }
        assert!(f.blocked());
        assert_eq!(f.view(time).progress, 1.);
    }

    #[test]
    fn focus_and_page_scope_for_switch_reset_and_close() {
        let both = Pages {
            proxy: true,
            translation: true,
        };
        for action in [
            Button::Close,
            Button::QuitApp,
            Button::ReloadFromDisk,
            Button::RestartApp,
            Button::ResetAllDefaults,
        ] {
            assert_eq!(both.affected(action, SettingsCategory::Logs), both);
        }
        assert_eq!(
            both.affected(Button::ActivateService(3), SettingsCategory::Translation),
            Pages {
                proxy: false,
                translation: true
            }
        );
        assert!(
            !both
                .affected(
                    Button::SidebarCategory(SettingsCategory::Logs),
                    SettingsCategory::Proxy
                )
                .any()
        );
        assert!(
            !both
                .affected(Button::ResetPageDefaults, SettingsCategory::Logs)
                .any()
        );
        let mut state = State::default();
        state.open(Dialog::Unsaved(Button::Close, both));
        assert_eq!(state.focus, 2);
        state.key(PhysicalKey::Code(KeyCode::Tab), false);
        assert_eq!(state.key(PhysicalKey::Code(KeyCode::Enter), false), Some(0));
        state.key(PhysicalKey::Code(KeyCode::Tab), true);
        state.key(PhysicalKey::Code(KeyCode::ArrowLeft), false);
        assert_eq!(state.key(PhysicalKey::Code(KeyCode::Space), false), Some(1));
        assert_eq!(
            state.key(PhysicalKey::Code(KeyCode::Escape), false),
            Some(0)
        );
        state.open(Dialog::Delete(1));
        assert_eq!(state.focus, 0);
    }
}
