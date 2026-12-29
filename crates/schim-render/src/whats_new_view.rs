//! Pure-GPU (`vello` + `parley`) scrollable "What's New" panel showing version-by-version
//! release notes across an update range.

use schim_core::{ColorRgba, PointF, RectF, VersionReleaseNote, i18n};
use vello::Scene;
use vello::kurbo::{Affine, Rect, RoundedRect, Stroke};
use vello::peniko::{Color, Fill};

use crate::canvas::to_kurbo_rect;
use crate::text::{TextEngine, TextStyle};

pub const WHATS_NEW_WIDTH: f32 = 560.0;
pub const WHATS_NEW_HEIGHT: f32 = 480.0;
pub const WHATS_NEW_MIN_WIDTH: f32 = 440.0;
pub const WHATS_NEW_MIN_HEIGHT: f32 = 340.0;

const HEADER_H: f32 = 66.0;
const FOOTER_H: f32 = 50.0;
const PAD_X: f32 = 22.0;
const PAD_Y: f32 = 16.0;
const CARD_PAD_X: f32 = 16.0;
const CARD_PAD_Y: f32 = 14.0;
const CARD_GAP: f32 = 12.0;
const BTN_H: f32 = 28.0;

const RADIUS_CARD: f64 = 9.0;
const RADIUS_CONTROL: f64 = 6.0;
const RADIUS_BADGE: f64 = 4.0;

const WEIGHT_REGULAR: u16 = 400;
const WEIGHT_MEDIUM: u16 = 500;
const WEIGHT_SEMIBOLD: u16 = 600;

#[derive(Clone, Copy)]
struct Palette {
    bg_window: Color,
    bg_card: Color,
    bg_control: Color,
    bg_control_hover: Color,
    border_structural: Color,
    border_card: Color,
    border_control: Color,
    accent_fill: Color,
    accent_fill_hover: Color,
    badge_bg: Color,
    badge_fg: ColorRgba,
    scrollbar_thumb: Color,
    text_heading: ColorRgba,
    text_primary: ColorRgba,
    text_control: ColorRgba,
    text_on_accent: ColorRgba,
    text_muted: ColorRgba,
    text_error: ColorRgba,
}

impl Palette {
    const DARK: Self = Self {
        bg_window: Color::from_rgba8(24, 24, 27, 255),
        bg_card: Color::from_rgba8(31, 31, 35, 255),
        bg_control: Color::from_rgba8(46, 46, 52, 255),
        bg_control_hover: Color::from_rgba8(57, 57, 65, 255),
        border_structural: Color::from_rgba8(255, 255, 255, 15),
        border_card: Color::from_rgba8(255, 255, 255, 14),
        border_control: Color::TRANSPARENT,
        accent_fill: Color::from_rgba8(47, 95, 186, 255),
        accent_fill_hover: Color::from_rgba8(59, 109, 204, 255),
        badge_bg: Color::from_rgba8(196, 150, 82, 34),
        badge_fg: ColorRgba::new(214, 186, 142, 255),
        scrollbar_thumb: Color::from_rgba8(255, 255, 255, 44),
        text_heading: ColorRgba::new(244, 244, 246, 255),
        text_primary: ColorRgba::new(224, 224, 232, 255),
        text_control: ColorRgba::new(232, 232, 237, 255),
        text_on_accent: ColorRgba::new(250, 251, 255, 255),
        text_muted: ColorRgba::new(142, 142, 152, 255),
        text_error: ColorRgba::new(224, 108, 108, 255),
    };

    const LIGHT: Self = Self {
        bg_window: Color::from_rgba8(244, 243, 241, 255),
        bg_card: Color::from_rgba8(255, 255, 255, 255),
        bg_control: Color::from_rgba8(231, 230, 226, 255),
        bg_control_hover: Color::from_rgba8(220, 219, 214, 255),
        border_structural: Color::from_rgba8(0, 0, 0, 20),
        border_card: Color::from_rgba8(0, 0, 0, 21),
        border_control: Color::from_rgba8(0, 0, 0, 11),
        accent_fill: Color::from_rgba8(39, 86, 178, 255),
        accent_fill_hover: Color::from_rgba8(32, 74, 158, 255),
        badge_bg: Color::from_rgba8(184, 126, 36, 26),
        badge_fg: ColorRgba::new(146, 94, 22, 255),
        scrollbar_thumb: Color::from_rgba8(0, 0, 0, 48),
        text_heading: ColorRgba::new(28, 28, 32, 255),
        text_primary: ColorRgba::new(42, 42, 48, 255),
        text_control: ColorRgba::new(42, 42, 48, 255),
        text_on_accent: ColorRgba::new(255, 255, 255, 255),
        text_muted: ColorRgba::new(112, 112, 122, 255),
        text_error: ColorRgba::new(196, 54, 54, 255),
    };

    const fn resolve(dark: bool) -> Self {
        if dark { Self::DARK } else { Self::LIGHT }
    }
}

pub const fn whats_new_window_bg(dark: bool) -> Color {
    Palette::resolve(dark).bg_window
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WhatsNewState {
    Loading,
    Loaded(Vec<VersionReleaseNote>),
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhatsNewButtonKind {
    Retry,
    OpenGitHub,
    Close,
}

#[derive(Debug, Clone, Default)]
pub struct WhatsNewLayout {
    pub buttons: Vec<(WhatsNewButtonKind, RectF)>,
    pub body_rect: RectF,
    pub body_max_scroll: f32,
}

impl WhatsNewLayout {
    pub fn hit_test(&self, pt: PointF) -> Option<WhatsNewButtonKind> {
        self.buttons
            .iter()
            .rev()
            .find(|(_, r)| r.contains(pt))
            .map(|(k, _)| *k)
    }
}

pub struct WhatsNewView<'a> {
    pub viewport_logical: (f32, f32),
    pub scale_factor: f32,
    pub dark: bool,
    pub previous_version: &'a str,
    pub updated_version: &'a str,
    pub state: &'a WhatsNewState,
    pub hovered_button: Option<WhatsNewButtonKind>,
    pub scroll_y: f32,
}

pub fn draw_whats_new_panel(
    scene: &mut Scene,
    view: &WhatsNewView<'_>,
    text_engine: &mut TextEngine,
) -> WhatsNewLayout {
    scene.reset();
    let (vw, vh) = view.viewport_logical;
    let ui_to_phys = Affine::scale(f64::from(view.scale_factor.max(0.1)));
    let pal = Palette::resolve(view.dark);
    let t = i18n::t();

    let bg = Rect::new(0.0, 0.0, f64::from(vw), f64::from(vh));
    scene.fill(Fill::NonZero, ui_to_phys, pal.bg_window, None, &bg);

    // Header
    text_engine.draw_styled_text(
        scene,
        t.whats_new_heading,
        PointF::new(PAD_X, 14.0),
        TextStyle::new(16.5, WEIGHT_SEMIBOLD, pal.text_heading),
        None,
        ui_to_phys,
    );
    let subtitle = i18n::fill(
        t.whats_new_subtitle,
        &[&view.previous_version, &view.updated_version],
    );
    text_engine.draw_styled_text(
        scene,
        &subtitle,
        PointF::new(PAD_X, 38.0),
        TextStyle::new(12.0, WEIGHT_REGULAR, pal.text_muted),
        Some((vw - PAD_X * 2.0).max(120.0)),
        ui_to_phys,
    );
    let header_sep = Rect::new(
        0.0,
        f64::from(HEADER_H - 1.0),
        f64::from(vw),
        f64::from(HEADER_H),
    );
    scene.fill(
        Fill::NonZero,
        ui_to_phys,
        pal.border_structural,
        None,
        &header_sep,
    );

    let footer_y = vh - FOOTER_H;
    let body_rect = RectF::new(0.0, HEADER_H, vw, (footer_y - HEADER_H).max(80.0));
    let mut layout = WhatsNewLayout {
        buttons: Vec::new(),
        body_rect,
        body_max_scroll: 0.0,
    };

    let content_w = (vw - PAD_X * 2.0).max(200.0);
    let scroll_y = view.scroll_y.max(0.0);
    let content_start_y = body_rect.y + PAD_Y - scroll_y;

    scene.push_clip_layer(Fill::NonZero, ui_to_phys, &to_kurbo_rect(body_rect));

    let content_end_y = match view.state {
        WhatsNewState::Loading => draw_status_card(
            scene,
            text_engine,
            &pal,
            ui_to_phys,
            PAD_X,
            content_start_y,
            content_w,
            t.whats_new_loading,
            false,
            None,
            view.hovered_button,
            &mut layout,
        ),
        WhatsNewState::Failed(reason) => draw_status_card(
            scene,
            text_engine,
            &pal,
            ui_to_phys,
            PAD_X,
            content_start_y,
            content_w,
            &i18n::fill(t.whats_new_failed, &[reason]),
            true,
            Some((WhatsNewButtonKind::Retry, t.whats_new_btn_retry)),
            view.hovered_button,
            &mut layout,
        ),
        WhatsNewState::Loaded(notes) if notes.is_empty() => draw_status_card(
            scene,
            text_engine,
            &pal,
            ui_to_phys,
            PAD_X,
            content_start_y,
            content_w,
            t.whats_new_empty,
            false,
            None,
            view.hovered_button,
            &mut layout,
        ),
        WhatsNewState::Loaded(notes) => {
            let mut y = content_start_y;
            for (idx, note) in notes.iter().enumerate() {
                if idx > 0 {
                    y += CARD_GAP;
                }
                y = draw_release_card(
                    scene,
                    text_engine,
                    &pal,
                    ui_to_phys,
                    PAD_X,
                    y,
                    content_w,
                    note,
                );
            }
            y
        }
    };

    scene.pop_layer();

    let total_content_h = (content_end_y - content_start_y) + PAD_Y * 2.0;
    layout.body_max_scroll = (total_content_h - body_rect.height).max(0.0);
    if layout.body_max_scroll > 0.5 {
        let track = RectF::new(vw - 8.0, body_rect.y + 6.0, 3.5, body_rect.height - 12.0);
        let visible_ratio = (body_rect.height / total_content_h.max(1.0)).clamp(0.15, 0.9);
        let thumb_h = (track.height * visible_ratio).max(24.0);
        let progress = (scroll_y / layout.body_max_scroll).clamp(0.0, 1.0);
        let thumb_y = track.y + (track.height - thumb_h) * progress;
        let thumb = RoundedRect::new(
            f64::from(track.x),
            f64::from(thumb_y),
            f64::from(track.right()),
            f64::from(thumb_y + thumb_h),
            2.0,
        );
        scene.fill(Fill::NonZero, ui_to_phys, pal.scrollbar_thumb, None, &thumb);
    }

    // Footer
    let footer_sep = Rect::new(
        0.0,
        f64::from(footer_y),
        f64::from(vw),
        f64::from(footer_y + 1.0),
    );
    scene.fill(
        Fill::NonZero,
        ui_to_phys,
        pal.border_structural,
        None,
        &footer_sep,
    );

    let btn_y = footer_y + (FOOTER_H - BTN_H) * 0.5;
    let gh_style = TextStyle::new(11.5, WEIGHT_REGULAR, pal.text_control);
    let (gh_w, _) = text_engine.measure_styled_text(t.whats_new_btn_github, gh_style, None);
    let gh_rect = RectF::new(PAD_X, btn_y, (gh_w + 22.0).max(96.0), BTN_H);
    draw_button(
        scene,
        text_engine,
        &pal,
        &mut layout,
        ui_to_phys,
        gh_rect,
        WhatsNewButtonKind::OpenGitHub,
        t.whats_new_btn_github,
        false,
        view.hovered_button,
        None,
    );

    let done_style = TextStyle::new(11.5, WEIGHT_MEDIUM, pal.text_on_accent);
    let (done_w, _) = text_engine.measure_styled_text(t.whats_new_btn_done, done_style, None);
    let done_btn_w = (done_w + 28.0).max(76.0);
    let done_rect = RectF::new(vw - PAD_X - done_btn_w, btn_y, done_btn_w, BTN_H);
    draw_button(
        scene,
        text_engine,
        &pal,
        &mut layout,
        ui_to_phys,
        done_rect,
        WhatsNewButtonKind::Close,
        t.whats_new_btn_done,
        true,
        view.hovered_button,
        None,
    );

    layout
}

fn draw_status_card(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    pal: &Palette,
    ui_to_phys: Affine,
    x: f32,
    y: f32,
    width: f32,
    message: &str,
    is_error: bool,
    action: Option<(WhatsNewButtonKind, &str)>,
    hovered: Option<WhatsNewButtonKind>,
    layout: &mut WhatsNewLayout,
) -> f32 {
    let msg_color = if is_error {
        pal.text_error
    } else {
        pal.text_muted
    };
    let msg_style = TextStyle::new(12.5, WEIGHT_REGULAR, msg_color);
    let inner_w = (width - CARD_PAD_X * 2.0).max(120.0);
    let (_, msg_h) = text_engine.measure_styled_text(message, msg_style, Some(inner_w));
    let action_extra = if action.is_some() { 12.0 + BTN_H } else { 0.0 };
    let card_h = CARD_PAD_Y * 2.0 + msg_h + action_extra;

    let card_rr = RoundedRect::new(
        f64::from(x),
        f64::from(y),
        f64::from(x + width),
        f64::from(y + card_h),
        RADIUS_CARD,
    );
    scene.fill(Fill::NonZero, ui_to_phys, pal.bg_card, None, &card_rr);
    scene.stroke(
        &Stroke::new(1.0),
        ui_to_phys,
        pal.border_card,
        None,
        &card_rr,
    );

    text_engine.draw_styled_text(
        scene,
        message,
        PointF::new(x + CARD_PAD_X, y + CARD_PAD_Y),
        msg_style,
        Some(inner_w),
        ui_to_phys,
    );

    if let Some((kind, label)) = action {
        let btn_style = TextStyle::new(11.5, WEIGHT_REGULAR, pal.text_control);
        let (bw, _) = text_engine.measure_styled_text(label, btn_style, None);
        let rect = RectF::new(
            x + CARD_PAD_X,
            y + CARD_PAD_Y + msg_h + 12.0,
            (bw + 24.0).max(74.0),
            BTN_H,
        );
        draw_button(
            scene,
            text_engine,
            pal,
            layout,
            ui_to_phys,
            rect,
            kind,
            label,
            false,
            hovered,
            Some(layout.body_rect),
        );
    }

    y + card_h
}

#[derive(Debug, PartialEq, Eq)]
enum NoteLine {
    Heading,
    Subheading,
    Bullet,
    Paragraph,
}

fn parse_note_line(line: &str) -> (NoteLine, String) {
    let line = line.trim();
    let (kind, content) = if let Some(title) = line.strip_prefix("## ") {
        (NoteLine::Heading, title)
    } else if let Some(title) = line.strip_prefix("### ") {
        (NoteLine::Subheading, title)
    } else if let Some(item) = ["- ", "* ", "+ "]
        .into_iter()
        .find_map(|prefix| line.strip_prefix(prefix))
    {
        (NoteLine::Bullet, item)
    } else {
        (NoteLine::Paragraph, line)
    };
    let mut text = if kind == NoteLine::Bullet {
        String::from("• ")
    } else {
        String::new()
    };
    let mut rest = content;
    // Keep Markdown labels, abbreviate bare links to their host.
    while let Some(start) = [rest.find("https://"), rest.find("http://")]
        .into_iter()
        .flatten()
        .min()
    {
        let prefix = &rest[..start];
        let url = &rest[start..];
        if let Some(before) = prefix.strip_suffix("](")
            && let Some((leading, label)) = before.rsplit_once('[')
            && let Some((_, tail)) = url.split_once(')')
        {
            text.push_str(leading);
            text.push_str(label);
            rest = tail;
            continue;
        }
        text.push_str(prefix);
        let end = url
            .find(|c: char| c.is_whitespace() || "，。；）)>".contains(c))
            .unwrap_or(url.len());
        let host = url[..end]
            .split_once("://")
            .unwrap()
            .1
            .split(['/', '?', '#'])
            .next()
            .unwrap_or_default();
        text.push_str(host);
        rest = &url[end..];
    }
    text.push_str(rest);
    (kind, text.replace("**", ""))
}

fn draw_release_card(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    pal: &Palette,
    ui_to_phys: Affine,
    x: f32,
    y: f32,
    width: f32,
    note: &VersionReleaseNote,
) -> f32 {
    let t = i18n::t();
    let inner_w = (width - CARD_PAD_X * 2.0).max(120.0);
    let title_style = TextStyle::new(14.0, WEIGHT_SEMIBOLD, pal.text_heading);
    let subhead_style = TextStyle::new(12.5, WEIGHT_SEMIBOLD, pal.text_heading);
    let body_style = TextStyle::new(12.0, WEIGHT_REGULAR, pal.text_primary);

    let (title_w, title_h) = text_engine.measure_styled_text(&note.title, title_style, None);

    // Pre-measure every line so we know exact card height before painting the card backdrop.
    let mut lines_measured: Vec<(String, TextStyle, f32)> = Vec::new();
    let mut body_h = 0.0f32;
    for raw_line in note.notes.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            body_h += 5.0;
            continue;
        }
        let (kind, line) = parse_note_line(trimmed);
        let is_subhead = matches!(kind, NoteLine::Heading | NoteLine::Subheading);
        let style = match kind {
            NoteLine::Heading => title_style,
            NoteLine::Subheading => subhead_style,
            _ => body_style,
        };
        let top_gap = if is_subhead && !lines_measured.is_empty() {
            8.0
        } else if !lines_measured.is_empty() {
            3.0
        } else {
            0.0
        };
        let (_, lh) = text_engine.measure_styled_text(&line, style, Some(inner_w));
        body_h += top_gap;
        lines_measured.push((line, style, body_h));
        body_h += lh;
    }

    let title_to_body_gap = if lines_measured.is_empty() { 0.0 } else { 8.0 };
    let card_h = CARD_PAD_Y * 2.0 + title_h + title_to_body_gap + body_h;

    let card_rr = RoundedRect::new(
        f64::from(x),
        f64::from(y),
        f64::from(x + width),
        f64::from(y + card_h),
        RADIUS_CARD,
    );
    scene.fill(Fill::NonZero, ui_to_phys, pal.bg_card, None, &card_rr);
    scene.stroke(
        &Stroke::new(1.0),
        ui_to_phys,
        pal.border_card,
        None,
        &card_rr,
    );

    let title_x = x + CARD_PAD_X;
    let title_y = y + CARD_PAD_Y;
    text_engine.draw_styled_text(
        scene,
        &note.title,
        PointF::new(title_x, title_y),
        title_style,
        None,
        ui_to_phys,
    );

    if note.prerelease {
        let badge_text = t.badge_prerelease;
        let badge_style = TextStyle::new(10.0, WEIGHT_MEDIUM, pal.badge_fg);
        let (bw, bh) = text_engine.measure_styled_text(badge_text, badge_style, None);
        let badge_h = 16.0f32;
        let badge_w = bw + 10.0;
        let badge_rect = RectF::new(
            title_x + title_w + 8.0,
            title_y + (title_h - badge_h) * 0.5,
            badge_w,
            badge_h,
        );
        let brr = RoundedRect::from_rect(to_kurbo_rect(badge_rect), RADIUS_BADGE);
        scene.fill(Fill::NonZero, ui_to_phys, pal.badge_bg, None, &brr);
        text_engine.draw_styled_text(
            scene,
            badge_text,
            PointF::new(badge_rect.x + 5.0, badge_rect.y + (badge_h - bh) * 0.5),
            badge_style,
            None,
            ui_to_phys,
        );
    }

    let body_origin_y = title_y + title_h + title_to_body_gap;
    for (line, style, rel_y) in lines_measured {
        text_engine.draw_styled_text(
            scene,
            &line,
            PointF::new(title_x, body_origin_y + rel_y),
            style,
            Some(inner_w),
            ui_to_phys,
        );
    }

    y + card_h
}

fn draw_button(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    pal: &Palette,
    layout: &mut WhatsNewLayout,
    ui_to_phys: Affine,
    rect: RectF,
    kind: WhatsNewButtonKind,
    label: &str,
    primary: bool,
    hovered_button: Option<WhatsNewButtonKind>,
    clip_bounds: Option<RectF>,
) {
    let hovered = hovered_button == Some(kind);
    let fill = if primary {
        if hovered {
            pal.accent_fill_hover
        } else {
            pal.accent_fill
        }
    } else if hovered {
        pal.bg_control_hover
    } else {
        pal.bg_control
    };
    let rr = RoundedRect::from_rect(to_kurbo_rect(rect), RADIUS_CONTROL);
    scene.fill(Fill::NonZero, ui_to_phys, fill, None, &rr);
    if !primary && pal.border_control.components[3] > 0.001 {
        scene.stroke(&Stroke::new(1.0), ui_to_phys, pal.border_control, None, &rr);
    }
    let style = TextStyle::new(
        11.5,
        if primary {
            WEIGHT_MEDIUM
        } else {
            WEIGHT_REGULAR
        },
        if primary {
            pal.text_on_accent
        } else {
            pal.text_control
        },
    );
    let (tw, th) = text_engine.measure_styled_text(label, style, None);
    text_engine.draw_styled_text(
        scene,
        label,
        PointF::new(
            rect.x + (rect.width - tw) * 0.5,
            rect.y + (rect.height - th) * 0.5,
        ),
        style,
        None,
        ui_to_phys,
    );

    if let Some(bounds) = clip_bounds {
        let x0 = rect.x.max(bounds.x);
        let y0 = rect.y.max(bounds.y);
        let x1 = rect.right().min(bounds.right());
        let y1 = rect.bottom().min(bounds.bottom());
        if x1 > x0 && y1 > y0 {
            layout
                .buttons
                .push((kind, RectF::new(x0, y0, x1 - x0, y1 - y0)));
        }
    } else {
        layout.buttons.push((kind, rect));
    }
}

#[cfg(test)]
mod tests {
    use schim_core::AppVersion;

    use super::*;

    #[test]
    fn markdown_notes_keep_structure_and_link_labels() {
        use NoteLine::*;
        assert_eq!(parse_note_line("## 中文"), (Heading, "中文".into()));
        assert_eq!(parse_note_line("### 修复"), (Subheading, "修复".into()));
        assert_eq!(
            parse_note_line("- [设置窗口](https://example.org/settings)已修复"),
            (Bullet, "• 设置窗口已修复".into())
        );
        assert_eq!(
            parse_note_line("* fix by @user in https://github.com/a/b/pull/1"),
            (Bullet, "• fix by @user in github.com".into())
        );
        assert_eq!(
            parse_note_line("**Full Changelog**: http://github.com/a/b"),
            (Paragraph, "Full Changelog: github.com".into())
        );
    }

    #[test]
    fn renders_loading_loaded_and_failed_states_across_themes_and_locales() {
        let mut scene = Scene::new();
        let mut text_engine = TextEngine::new();
        let sample_notes = vec![
            VersionReleaseNote {
                version: AppVersion::parse("0.5.3-rc.1").unwrap(),
                tag_name: "v0.5.3-rc.1".into(),
                title: "Schim v0.5.3-rc.1".into(),
                prerelease: true,
                notes: "### 新增\n- 支持 JPEG 截图格式\n### 修复\n- 修复问题".into(),
            },
            VersionReleaseNote {
                version: AppVersion::parse("0.5.2").unwrap(),
                tag_name: "v0.5.2".into(),
                title: "v0.5.2".into(),
                prerelease: false,
                notes: "### 优化\n- 降低内存占用".into(),
            },
        ];

        for locale in i18n::Locale::ALL {
            i18n::set_locale(locale);
            for dark in [true, false] {
                for state in [
                    WhatsNewState::Loading,
                    WhatsNewState::Loaded(sample_notes.clone()),
                    WhatsNewState::Loaded(Vec::new()),
                    WhatsNewState::Failed(format!(
                        "{} (HTTP 403)",
                        i18n::fill(i18n::t().network_rate_wait, &[&21])
                    )),
                ] {
                    let view = WhatsNewView {
                        viewport_logical: (WHATS_NEW_WIDTH, WHATS_NEW_HEIGHT),
                        scale_factor: 2.0,
                        dark,
                        previous_version: "0.5.1",
                        updated_version: "0.5.3-rc.1",
                        state: &state,
                        hovered_button: None,
                        scroll_y: 0.0,
                    };
                    let layout = draw_whats_new_panel(&mut scene, &view, &mut text_engine);
                    let (_, close_rect) = layout
                        .buttons
                        .iter()
                        .find(|(k, _)| *k == WhatsNewButtonKind::Close)
                        .expect("missing Close button");
                    assert_eq!(
                        layout.hit_test(close_rect.center()),
                        Some(WhatsNewButtonKind::Close)
                    );
                    let has_retry = layout
                        .buttons
                        .iter()
                        .any(|(k, _)| *k == WhatsNewButtonKind::Retry);
                    assert_eq!(has_retry, matches!(state, WhatsNewState::Failed(_)));
                    if has_retry {
                        let narrow = WhatsNewView {
                            viewport_logical: (WHATS_NEW_MIN_WIDTH, WHATS_NEW_MIN_HEIGHT),
                            ..view
                        };
                        let layout = draw_whats_new_panel(&mut scene, &narrow, &mut text_engine);
                        let retry = layout
                            .buttons
                            .iter()
                            .find(|(k, _)| *k == WhatsNewButtonKind::Retry)
                            .unwrap()
                            .1;
                        assert!(retry.bottom() <= layout.body_rect.bottom());
                        assert_eq!(
                            layout.hit_test(retry.center()),
                            Some(WhatsNewButtonKind::Retry)
                        );
                        if let Some(dir) = std::env::var_os("SCHIM_PREVIEW_DIR") {
                            let gpu = crate::GpuContext::global().unwrap();
                            let scale = narrow.scale_factor;
                            let (w, h) = (
                                (WHATS_NEW_MIN_WIDTH * scale) as u32,
                                (WHATS_NEW_MIN_HEIGHT * scale) as u32,
                            );
                            let tex = gpu.render_scene_to_texture(&scene, w, h, None).unwrap();
                            let bytes = crate::readback_rgba_texture(&gpu, &tex, w, h).unwrap();
                            let frame = schim_core::RgbaFrame::new(w, h, scale, bytes).unwrap();
                            let theme = if dark { "dark" } else { "light" };
                            std::fs::write(
                                std::path::PathBuf::from(dir)
                                    .join(format!("{locale:?}-{theme}-440-notes.png")),
                                crate::encode_png(&frame).unwrap(),
                            )
                            .unwrap();
                        }
                    }
                }
            }
        }
    }
}
