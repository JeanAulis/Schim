//! Navigation is local to the settings window. The update view belongs to General
//! so existing reset, undo, configuration and digit bindings keep their scope.
use super::*;

#[derive(Default, Clone, Copy)]
pub struct SettingsNavigation<'a> {
    pub updates: bool,
    pub search: Option<&'a SettingsSearch>,
    pub requests: Option<&'a RequestFilter>,
    pub target: Option<Destination>,
    pub focus: Option<SettingsButtonKind>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destination {
    Page(SettingsCategory),
    Updates,
    Preference(SettingsCategory, DropdownId),
    Shortcut(ShortcutSlot),
    Field(SettingsCategory, ServiceField),
    Folders,
    Config,
}

impl Destination {
    pub fn category(self) -> SettingsCategory {
        use SettingsCategory::*;
        match self {
            Self::Page(page) | Self::Preference(page, _) | Self::Field(page, _) => page,
            Self::Shortcut(_) => Shortcuts,
            Self::Updates | Self::Config => General,
            Self::Folders => Recording,
        }
    }

    pub fn is_updates(self) -> bool {
        matches!(
            self,
            Self::Updates
                | Self::Preference(_, DropdownId::AutoCheckUpdates | DropdownId::UpdateChannel)
        )
    }

    pub(super) fn label(self, t: &i18n::Strings) -> &'static str {
        if self.is_updates() {
            return t.sec_software_updates;
        }
        match self.category() {
            SettingsCategory::General => t.cat_general,
            SettingsCategory::Capture => t.cat_capture,
            SettingsCategory::Recording => t.cat_recording,
            SettingsCategory::Shortcuts => t.cat_shortcuts,
            SettingsCategory::Translation => t.nav_translation,
            SettingsCategory::Proxy => t.proxy_title,
            SettingsCategory::Logs => t.cat_logs,
        }
    }
}

#[derive(Default)]
pub struct SettingsSearch {
    pub query: String,
    /// Caret in Unicode scalars, not bytes. IME text is a separate, uncommitted run.
    pub cursor: usize,
    pub select_all: bool,
    pub preedit: String,
    pub selected: usize,
    hits: Vec<(Destination, &'static str, String)>,
}

fn normalized(input: &str) -> String {
    let text = input
        .to_lowercase()
        .replace([' ', '+', '-', '_'], "")
        .replace("enter", "↩")
        .replace("return", "↩")
        .replace("command", "⌘")
        .replace("cmd", "⌘")
        .replace("control", "⌃")
        .replace("ctrl", "⌃")
        .replace("shift", "⇧")
        .replace("option", "⌥")
        .replace("alt", "⌥");
    // Users type Cmd+Shift as often as Shift+Cmd. Keep ordinary word
    // searches intact, but compare leading modifier keys in a stable order.
    let mods = ['⌃', '⌥', '⇧', '⌘'];
    let tail = text.trim_start_matches(mods);
    let prefix = &text[..text.len() - tail.len()];
    let mut result: String = mods.into_iter().filter(|c| prefix.contains(*c)).collect();
    result.push_str(tail);
    result
}

impl SettingsSearch {
    pub fn edit(&mut self, insert: &str, backspace: bool, delete: bool) {
        let mut chars: Vec<_> = self.query.chars().collect();
        self.cursor = self.cursor.min(chars.len());
        if self.select_all {
            chars.clear();
            self.cursor = 0;
            self.select_all = false;
        } else if backspace && self.cursor > 0 {
            self.cursor -= 1;
            chars.remove(self.cursor);
        } else if delete && self.cursor < chars.len() {
            chars.remove(self.cursor);
        }
        let to_add = insert
            .chars()
            .filter(|ch| !ch.is_control())
            .take(96usize.saturating_sub(chars.len()));
        for ch in to_add {
            chars.insert(self.cursor, ch);
            self.cursor += 1;
        }
        self.query = chars.into_iter().collect();
        self.preedit.clear();
    }

    pub fn current(&self) -> Option<Destination> {
        self.hits.get(self.selected).map(|hit| hit.0)
    }

    pub fn step(&mut self, delta: isize) {
        self.selected = self
            .selected
            .saturating_add_signed(delta)
            .min(self.hits.len().saturating_sub(1));
    }

    pub fn refresh(&mut self, config: &ShortcutConfig) {
        use Destination::*;
        use DropdownId::*;
        use SettingsCategory::*;
        let t = i18n::t();
        let zh = i18n::Locale::ZhHans.strings();
        let en = i18n::Locale::En.strings();
        let needle = normalized(self.query.trim());
        self.selected = 0;
        self.hits.clear();
        // Only public labels and bindings enter this index. No free-form fields,
        // paths, log messages or service identifiers are available here.
        let mut add = |dest: Destination, label, a: &str, b: &str, aliases: &str, key: String| {
            if needle.is_empty()
                || [a, b, aliases, key.as_str()]
                    .iter()
                    .any(|s| normalized(s).contains(&needle))
            {
                self.hits.push((dest, label, key));
            }
        };
        macro_rules! item {
            ($dest:expr, $field:ident, $aliases:literal) => {
                add(
                    $dest,
                    t.$field,
                    zh.$field,
                    en.$field,
                    $aliases,
                    String::new(),
                )
            };
        }
        for page in SettingsCategory::ALL {
            let dest = Page(page);
            add(
                dest,
                dest.label(t),
                dest.label(zh),
                dest.label(en),
                "",
                String::new(),
            );
        }
        item!(Updates, sec_software_updates, "release version");
        if needle.is_empty() {
            return;
        }
        item!(Preference(General, Language), pref_language, "lang");
        item!(
            Preference(General, Appearance),
            pref_appearance,
            "theme dark light"
        );
        item!(Preference(General, MenuClick), click_pref, "tray");
        #[cfg(not(windows))]
        item!(Preference(General, DockVisibility), pref_dock, "dock");
        item!(Preference(General, GpuPower), pref_gpu, "gpu");
        item!(Config, sec_config_file, "config.toml");
        item!(Config, maintenance, "backup reset");
        item!(
            Preference(General, AutoCheckUpdates),
            pref_auto_check_updates,
            "schedule"
        );
        item!(
            Preference(General, UpdateChannel),
            pref_update_channel,
            "alpha beta prerelease"
        );
        item!(Updates, pref_whats_new, "notes");
        item!(Preference(Capture, WindowSnap), window_snap, "snap");
        item!(
            Preference(Capture, ShowCaptureCursor),
            pref_show_capture_cursor,
            "pointer cursor"
        );
        item!(
            Preference(Capture, CaptureDelay),
            capture_delay,
            "timer countdown"
        );
        item!(
            Preference(Capture, DefaultColor),
            pref_default_color,
            "colour"
        );
        item!(
            Preference(Capture, StrokeWidth),
            pref_stroke_width,
            "stroke"
        );
        item!(
            Preference(Capture, ColorFormat),
            pref_color_format,
            "hex rgb hsl oklch"
        );
        #[cfg(not(windows))]
        item!(
            Preference(Capture, OcrAccuracy),
            pref_ocr_accuracy,
            "vision"
        );
        add(
            Preference(Capture, ScrollCaptureRateMode),
            t.sec_scroll_capture,
            zh.sec_scroll_capture,
            en.sec_scroll_capture,
            &format!("{} {}", zh.settings_scroll_alias, en.settings_scroll_alias),
            String::new(),
        );
        item!(
            Preference(Capture, ScrollCaptureRateMode),
            pref_scroll_rate_mode,
            "scroll mode"
        );
        item!(
            Preference(Capture, ScrollCaptureSpeed),
            pref_scroll_speed,
            "scroll speed"
        );
        item!(
            Preference(Capture, ScrollCaptureQuality),
            pref_scroll_quality,
            "scroll quality"
        );
        item!(
            Preference(Capture, ScreenshotFormat),
            pref_screenshot_format,
            "png jpg jpeg export"
        );
        item!(Preference(Capture, JpegQuality), pref_jpeg_quality, "jpg");
        item!(
            Preference(Capture, AutoSaveEnabled),
            sec_auto_save,
            "autosave"
        );
        item!(
            Preference(Capture, AutoSaveRetention),
            pref_auto_save_retention,
            "retention"
        );
        item!(
            Preference(Capture, AutoSaveCleanupMode),
            pref_auto_save_cleanup_mode,
            "cleanup"
        );
        item!(Folders, pref_save_dir, "path folder");
        item!(Folders, pref_recording_dir, "path folder");
        item!(
            Preference(Recording, RecordDelay),
            record_delay,
            "timer countdown"
        );
        item!(
            Preference(Recording, DefaultRecordingFormat),
            pref_rec_format,
            "mp4 gif"
        );
        item!(
            Preference(Recording, Mp4Resolution),
            pref_mp4_resolution,
            "4k 1080p 720p"
        );
        item!(
            Preference(Recording, Mp4Quality),
            pref_mp4_quality,
            "quality"
        );
        item!(Preference(Recording, Mp4Codec), pref_mp4_codec, "hevc h264");
        item!(Preference(Recording, Mp4Fps), pref_mp4_fps, "fps");
        item!(Preference(Recording, GifFps), pref_gif_fps, "fps");
        item!(Preference(Recording, SystemAudio), pref_sys_audio, "sound");
        item!(Preference(Recording, Microphone), pref_mic_audio, "mic");
        item!(
            Preference(Recording, CopyRecordingToClipboard),
            pref_rec_copy_clipboard,
            "clipboard"
        );
        item!(
            Preference(Translation, TranslationEngine),
            tr_engine,
            "openai apple azure deepseek kimi gemini qwen glm"
        );
        item!(
            Preference(Translation, TranslationTarget),
            tr_target,
            "language"
        );
        item!(Field(Translation, ServiceField::Model), tr_model, "model");
        item!(Field(Translation, ServiceField::Key), tr_key, "api key");
        item!(
            Field(Translation, ServiceField::Url),
            tr_base_url,
            "endpoint"
        );
        item!(
            Preference(Translation, ServiceProxy),
            tr_proxy,
            "service route"
        );
        item!(Field(Proxy, ServiceField::Host), proxy_host, "hostname");
        item!(Field(Proxy, ServiceField::Port), proxy_port, "port");
        item!(Field(Proxy, ServiceField::Bypass), proxy_bypass, "bypass");
        item!(Preference(Proxy, NetworkProxy), proxy_mode, "socks5 http");
        item!(
            Preference(Logs, LogRequest),
            log_request_id,
            "filter request id"
        );
        item!(Preference(Logs, LogLevel), pref_log_level, "debug");
        item!(Preference(Logs, LogToFile), pref_log_file, "log");
        item!(Preference(Logs, LogMaxFileSize), pref_log_max_kb, "kb");
        item!(
            Preference(Logs, LogRetention),
            pref_log_retention,
            "retention"
        );
        for slot in ShortcutSlot::ALL {
            let mut key = config.get(slot).display_platform();
            for gesture in config.pin_gestures(slot) {
                key.push_str(" / ");
                key.push_str(&gesture.display_platform());
            }
            add(
                Shortcut(slot),
                slot.label(),
                slot.localized_label(zh),
                slot.localized_label(en),
                "",
                key,
            );
        }
    }
}

/// Display IME candidates without committing them to a query or a draft.
/// The input cursor counts scalars, the returned offset slices the UTF-8 run.
pub(super) fn input_run<'a>(
    value: &'a str,
    cursor: usize,
    select_all: bool,
    preedit: &'a str,
) -> (std::borrow::Cow<'a, str>, usize) {
    use std::borrow::Cow;
    if select_all && !preedit.is_empty() {
        return (Cow::Borrowed(preedit), preedit.len());
    }
    let caret = value
        .char_indices()
        .nth(cursor)
        .map_or(value.len(), |(i, _)| i);
    if preedit.is_empty() {
        return (Cow::Borrowed(value), caret);
    }
    let mut composed = String::with_capacity(value.len() + preedit.len());
    composed.push_str(&value[..caret]);
    composed.push_str(preedit);
    composed.push_str(&value[caret..]);
    (Cow::Owned(composed), caret + preedit.len())
}

/// Use the same shaped glyph advances for pointer placement in both inputs.
pub(super) fn cursor_positions(
    value: &str,
    shaped: &parley::Layout<[u8; 4]>,
    x: f32,
) -> Vec<(f32, usize)> {
    let mut positions = vec![(x, 0)];
    if !value.is_empty() {
        let mut px = x;
        let mut count = 0;
        for cluster in shaped
            .lines()
            .flat_map(|line| line.runs())
            .flat_map(|run| run.clusters())
        {
            count += value[cluster.text_range()].chars().count();
            px += cluster.advance();
            positions.push((px, count));
        }
    }
    positions
}

pub(super) fn draw_search(
    scene: &mut Scene,
    te: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    pal: &Palette,
    layout: &mut SettingsLayout,
    tr: Affine,
    search: &SettingsSearch,
) {
    let (vw, vh) = view.viewport_logical;
    let t = i18n::t();
    let width = 512_f32.min(vw - 48.);
    let rows = search.hits.len().clamp(1, 8);
    let height = 98. + rows as f32 * 36.;
    let x = (vw - width) / 2.;
    let y = (vh * 0.13).min((vh - height) / 2.).max(12.);
    let panel = RectF::new(x, y, width, height);
    layout.buttons.clear();
    layout.body_actions.clear();
    layout.dropdown_items.clear();
    layout.dropdown_menu_rect = None;
    layout.field_positions.clear();
    layout.buttons.push((SettingsButtonKind::ModalPanel, panel));
    scene.fill(
        Fill::NonZero,
        tr,
        Color::from_rgba8(0, 0, 0, 86),
        None,
        &Rect::new(0., 0., vw as f64, vh as f64),
    );
    let rr = RoundedRect::from_rect(to_kurbo_rect(panel), 12.);
    scene.fill(Fill::NonZero, tr, pal.bg_card, None, &rr);
    scene.stroke(&Stroke::new(1.), tr, pal.border_menu, None, &rr);
    draw_icon(
        scene,
        Icon::Search,
        PointF::new(x + 23., y + 26.),
        17.,
        pal.icon_idle,
        tr,
    );
    let (text, cursor) = input_run(
        &search.query,
        search.cursor,
        search.select_all,
        &search.preedit,
    );
    let prefix = &text[..cursor];
    let placeholder = text.is_empty();
    let style = TextStyle::new(
        14.,
        WEIGHT_MEDIUM,
        if placeholder {
            pal.text_muted
        } else {
            pal.text_primary
        },
    );
    let printed = if placeholder {
        t.settings_find_hint
    } else {
        &text
    };
    let shaped = te.build_styled_layout(printed, style, None);
    let (tw, th) = (shaped.full_width(), shaped.height());
    let tx = x + 40.;
    let end = x + width - 48.;
    scene.push_clip_layer(
        Fill::NonZero,
        tr,
        &to_kurbo_rect(RectF::new(tx, y + 3., end - tx + 3., 46.)),
    );
    let offset = if prefix.is_empty() {
        0.
    } else {
        te.measure_styled_text(prefix, style, None).0
    };
    let start = tx.min(end - offset);
    if search.select_all && search.preedit.is_empty() && !placeholder {
        scene.fill(
            Fill::NonZero,
            tr,
            pal.bg_sidebar_active,
            None,
            &to_kurbo_rect(RectF::new(start, y + 15., tw, 22.)),
        );
    }
    TextEngine::paint(scene, &shaped, PointF::new(start, y + 26. - th / 2.), tr);
    layout.buttons.push((
        SettingsButtonKind::SearchInput,
        RectF::new(tx - 5., y + 4., end - tx + 10., 44.),
    ));
    layout.search_positions = cursor_positions(&text, &shaped, start);
    let caret = start + offset;
    layout.ime_caret = Some(RectF::new(caret, y + 16., 1.5, 20.));
    if !search.preedit.is_empty() {
        let len = te.measure_styled_text(&search.preedit, style, None).0;
        scene.fill(
            Fill::NonZero,
            tr,
            pal.accent_mark,
            None,
            &to_kurbo_rect(RectF::new(caret - len, y + 37., len, 1.)),
        );
    }
    scene.fill(
        Fill::NonZero,
        tr,
        pal.accent_mark,
        None,
        &to_kurbo_rect(RectF::new(caret, y + 16., 1.5, 20.)),
    );
    scene.pop_layer();
    let close = RectF::new(panel.right() - 37., y + 12., 28., 28.);
    draw_icon(scene, Icon::Close, close.center(), 15., pal.icon_idle, tr);
    layout
        .buttons
        .push((SettingsButtonKind::CancelModal, close));
    draw_row_sep(scene, pal, tr, x, y + 51., width);
    let first = search.selected.saturating_sub(rows - 1);
    for (index, (dest, label, key)) in search.hits.iter().enumerate().skip(first).take(rows) {
        let rect = RectF::new(
            x + 8.,
            y + 58. + (index - first) as f32 * 36.,
            width - 16.,
            34.,
        );
        let kind = SettingsButtonKind::SearchItem(index);
        let selected = search.selected == index;
        if selected || view.hovered_button == Some(kind) {
            scene.fill(
                Fill::NonZero,
                tr,
                if selected {
                    pal.bg_sidebar_active
                } else {
                    pal.bg_sidebar_hover
                },
                None,
                &RoundedRect::from_rect(to_kurbo_rect(rect), 6.),
            );
        }
        let detail = if !key.is_empty() {
            key.as_str()
        } else if *label == dest.label(t) {
            ""
        } else {
            dest.label(t)
        };
        let hint = TextStyle::new(
            11.5,
            WEIGHT_REGULAR,
            if selected {
                pal.text_active
            } else {
                pal.text_muted
            },
        );
        let detail = services::fit(te, detail, hint, rect.width * 0.44);
        let (dw, dh) = te.measure_styled_text(&detail, hint, None);
        te.draw_styled_text(
            scene,
            &detail,
            PointF::new(rect.right() - dw - 12., rect.center().y - dh / 2.),
            hint,
            None,
            tr,
        );
        let style = TextStyle::new(
            13.,
            WEIGHT_MEDIUM,
            if selected {
                pal.text_active
            } else {
                pal.text_primary
            },
        );
        let text = services::fit(te, label, style, rect.width - dw - 40.);
        let h = te.measure_styled_text(&text, style, None).1;
        te.draw_styled_text(
            scene,
            &text,
            PointF::new(rect.x + 12., rect.center().y - h / 2.),
            style,
            None,
            tr,
        );
        layout.buttons.push((kind, rect));
    }
    if search.hits.is_empty() {
        te.draw_styled_text(
            scene,
            t.settings_no_matches,
            PointF::new(x + 20., y + 66.),
            TextStyle::new(13., WEIGHT_REGULAR, pal.text_muted),
            Some(width - 40.),
            tr,
        );
    }
    te.draw_styled_text(
        scene,
        t.settings_find_keys,
        PointF::new(x + 20., panel.bottom() - 28.),
        TextStyle::new(11.5, WEIGHT_REGULAR, pal.text_muted),
        None,
        tr,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use schim_core::ShortcutModifiers;
    #[test]
    fn composing_replaces_a_selection_only_in_the_visible_run() {
        let text = "代理🔎";
        for (cursor, selected, candidate, expected, left) in [
            (1, false, "li", "代li理🔎", "代li"),
            (3, true, "ch", "ch", "ch"),
            (3, true, "", text, text),
            (4, false, "中", "代理🔎中", "代理🔎中"),
        ] {
            let (run, caret) = input_run(text, cursor, selected, candidate);
            assert_eq!(run, expected);
            assert_eq!(&run[..caret], left);
        }
    }

    #[test]
    fn search_follows_the_current_binding_with_modifier_aliases() {
        let mut bindings = ShortcutConfig::default();
        let mods = ShortcutModifiers {
            shift: true,
            ctrl: cfg!(windows),
            cmd: !cfg!(windows),
            alt: false,
        };
        let slot = ShortcutSlot::GlobalCapture;
        bindings
            .try_set(slot, HotkeyBinding::new(mods, ShortcutKey::Char('J')))
            .unwrap();
        let mut search = SettingsSearch::default();
        for text in [
            if cfg!(windows) {
                "Ctrl+Shift+J"
            } else {
                "Cmd+Shift+J"
            },
            &bindings.get(slot).display_platform(),
        ] {
            search.select_all = true;
            search.edit(text, false, false);
            search.refresh(&bindings);
            assert_eq!(search.current(), Some(Destination::Shortcut(slot)));
        }
        search.select_all = true;
        search.edit("Enter", false, false);
        search.refresh(&bindings);
        assert!(
            search
                .hits
                .iter()
                .any(|(dest, _, _)| matches!(dest, Destination::Shortcut(_)))
        );
    }
}
