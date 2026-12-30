//! Native window colors. Values are constant, including focus and feedback
//! colors, so switching appearance requires no file or system lookups.
use schim_core::ColorRgba;
use vello::peniko::Color;

#[derive(Clone, Copy)]
pub(crate) struct Palette {
    pub(crate) bg_sidebar: Color,
    pub(crate) bg_window: Color,
    pub(crate) bg_card: Color,
    pub(crate) bg_log_well: Color,
    pub(crate) bg_log_zebra: Color,

    pub(crate) bg_sidebar_active: Color,
    pub(crate) text_active: ColorRgba,
    pub(crate) switch_off: Color,
    pub(crate) bg_sidebar_hover: Color,

    pub(crate) bg_control: Color,
    pub(crate) bg_control_hover: Color,
    pub(crate) border_control: Color,

    pub(crate) bg_keycap: Color,
    pub(crate) bg_keycap_hover: Color,
    pub(crate) bg_keycap_shadow: Color,
    pub(crate) border_keycap: Color,

    pub(crate) bg_menu: Color,
    pub(crate) bg_menu_hover: Color,
    pub(crate) bg_menu_shadow_step: Color,

    pub(crate) border_structural: Color,
    pub(crate) border_card: Color,
    pub(crate) border_divider: Color,
    pub(crate) border_menu: Color,
    pub(crate) swatch_ring: Color,

    pub(crate) accent_fill: Color,
    pub(crate) accent_fill_hover: Color,
    pub(crate) accent_recording_bg: Color,
    pub(crate) accent_recording_fg: ColorRgba,
    pub(crate) accent_focus_border: Color,
    pub(crate) accent_mark: Color,

    pub(crate) badge_bg: Color,
    pub(crate) badge_fg: ColorRgba,
    pub(crate) badge_pending_bg: Color,
    pub(crate) badge_pending_fg: ColorRgba,
    pub(crate) sidebar_pending_dot: Color,

    pub(crate) banner_bg: Color,
    pub(crate) banner_border: Color,
    pub(crate) banner_fg: ColorRgba,

    pub(crate) conflict_bg: Color,
    pub(crate) conflict_border: Color,
    pub(crate) scrollbar_thumb: Color,

    pub(crate) text_heading: ColorRgba,
    pub(crate) text_primary: ColorRgba,
    pub(crate) text_control: ColorRgba,
    pub(crate) text_on_accent: ColorRgba,
    pub(crate) text_sidebar_idle: ColorRgba,
    pub(crate) text_sidebar_hover: ColorRgba,
    pub(crate) text_section: ColorRgba,
    pub(crate) text_muted: ColorRgba,
    pub(crate) text_status_err: ColorRgba,
    pub(crate) text_success: ColorRgba,

    pub(crate) log_text_msg: ColorRgba,
    pub(crate) log_lvl_err: ColorRgba,
    pub(crate) log_lvl_warn: ColorRgba,
    pub(crate) log_lvl_info: ColorRgba,
    pub(crate) log_lvl_debug: ColorRgba,

    pub(crate) icon_active: Color,
    pub(crate) icon_idle: Color,
    pub(crate) icon_hover: Color,
}

impl Palette {
    const DARK: Self = Self {
        bg_sidebar: Color::from_rgba8(25, 27, 29, 255),
        bg_window: Color::from_rgba8(32, 33, 35, 255),
        bg_card: Color::from_rgba8(41, 43, 46, 255),
        bg_log_well: Color::from_rgba8(17, 17, 20, 255),
        bg_log_zebra: Color::from_rgba8(255, 255, 255, 9),

        text_active: ColorRgba::new(255, 177, 153, 255),
        switch_off: Color::from_rgba8(152, 158, 164, 255),
        bg_sidebar_active: Color::from_rgba8(81, 51, 46, 255),
        bg_sidebar_hover: Color::from_rgba8(255, 255, 255, 11),

        bg_control: Color::from_rgba8(52, 55, 59, 255),
        bg_control_hover: Color::from_rgba8(64, 68, 73, 255),
        border_control: Color::TRANSPARENT,

        bg_keycap: Color::from_rgba8(52, 55, 59, 255),
        bg_keycap_hover: Color::from_rgba8(57, 57, 65, 255),
        bg_keycap_shadow: Color::from_rgba8(0, 0, 0, 100),
        border_keycap: Color::from_rgba8(255, 255, 255, 16),

        bg_menu: Color::from_rgba8(38, 38, 44, 255),
        bg_menu_hover: Color::from_rgba8(255, 255, 255, 20),
        bg_menu_shadow_step: Color::from_rgba8(0, 0, 0, 44),

        border_structural: Color::from_rgba8(255, 255, 255, 15),
        border_card: Color::from_rgba8(255, 255, 255, 14),
        border_divider: Color::from_rgba8(255, 255, 255, 13),
        border_menu: Color::from_rgba8(255, 255, 255, 28),
        swatch_ring: Color::from_rgba8(255, 255, 255, 48),

        accent_fill: Color::from_rgba8(255, 152, 125, 255),
        accent_fill_hover: Color::from_rgba8(255, 168, 143, 255),
        accent_recording_bg: Color::from_rgba8(81, 51, 46, 255),
        accent_recording_fg: ColorRgba::new(255, 177, 153, 255),
        accent_focus_border: Color::from_rgba8(121, 178, 250, 255),
        accent_mark: Color::from_rgba8(255, 177, 153, 255),

        badge_bg: Color::from_rgba8(255, 255, 255, 15),
        badge_fg: ColorRgba::new(169, 173, 181, 255),
        badge_pending_bg: Color::from_rgba8(196, 150, 82, 34),
        badge_pending_fg: ColorRgba::new(214, 186, 142, 255),
        sidebar_pending_dot: Color::from_rgba8(255, 152, 125, 255),

        banner_bg: Color::from_rgba8(35, 33, 31, 255),
        banner_border: Color::from_rgba8(206, 170, 116, 48),
        banner_fg: ColorRgba::new(222, 214, 200, 255),

        conflict_bg: Color::from_rgba8(185, 72, 72, 34),
        conflict_border: Color::from_rgba8(216, 98, 98, 120),
        scrollbar_thumb: Color::from_rgba8(255, 255, 255, 44),

        text_heading: ColorRgba::new(246, 246, 244, 255),
        text_primary: ColorRgba::new(246, 246, 244, 255),
        text_control: ColorRgba::new(232, 232, 237, 255),
        text_on_accent: ColorRgba::new(50, 21, 12, 255),
        text_sidebar_idle: ColorRgba::new(209, 213, 213, 255),
        text_sidebar_hover: ColorRgba::new(214, 214, 222, 255),
        text_section: ColorRgba::new(179, 185, 191, 255),
        text_muted: ColorRgba::new(179, 185, 191, 255),
        text_status_err: ColorRgba::new(255, 166, 150, 255),
        text_success: ColorRgba::new(107, 219, 156, 255),

        log_text_msg: ColorRgba::new(208, 208, 216, 255),
        log_lvl_err: ColorRgba::new(255, 166, 150, 255),
        log_lvl_warn: ColorRgba::new(244, 192, 120, 255),
        log_lvl_info: ColorRgba::new(206, 208, 211, 255),
        log_lvl_debug: ColorRgba::new(179, 185, 191, 255),

        icon_active: Color::from_rgba8(255, 177, 153, 255),
        icon_idle: Color::from_rgba8(179, 185, 191, 255),
        icon_hover: Color::from_rgba8(192, 192, 202, 255),
    };

    const LIGHT: Self = Self {
        bg_sidebar: Color::from_rgba8(240, 240, 237, 255),
        bg_window: Color::from_rgba8(248, 248, 246, 255),
        bg_card: Color::from_rgba8(255, 255, 255, 255),
        bg_log_well: Color::from_rgba8(250, 249, 247, 255),
        bg_log_zebra: Color::from_rgba8(0, 0, 0, 9),

        text_active: ColorRgba::new(150, 49, 30, 255),
        switch_off: Color::from_rgba8(131, 136, 138, 255),
        bg_sidebar_active: Color::from_rgba8(250, 227, 218, 255),
        bg_sidebar_hover: Color::from_rgba8(0, 0, 0, 10),

        bg_control: Color::from_rgba8(245, 246, 243, 255),
        bg_control_hover: Color::from_rgba8(231, 233, 228, 255),
        border_control: Color::from_rgba8(212, 214, 209, 255),

        bg_keycap: Color::from_rgba8(245, 246, 243, 255),
        bg_keycap_hover: Color::from_rgba8(234, 233, 229, 255),
        bg_keycap_shadow: Color::from_rgba8(0, 0, 0, 18),
        border_keycap: Color::from_rgba8(0, 0, 0, 24),

        bg_menu: Color::from_rgba8(255, 255, 255, 255),
        bg_menu_hover: Color::from_rgba8(0, 0, 0, 15),
        bg_menu_shadow_step: Color::from_rgba8(0, 0, 0, 11),

        border_structural: Color::from_rgba8(0, 0, 0, 20),
        border_card: Color::from_rgba8(0, 0, 0, 21),
        border_divider: Color::from_rgba8(0, 0, 0, 20),
        border_menu: Color::from_rgba8(0, 0, 0, 30),
        swatch_ring: Color::from_rgba8(0, 0, 0, 36),

        accent_fill: Color::from_rgba8(184, 63, 39, 255),
        accent_fill_hover: Color::from_rgba8(162, 50, 30, 255),
        accent_recording_bg: Color::from_rgba8(250, 227, 218, 255),
        accent_recording_fg: ColorRgba::new(150, 49, 30, 255),
        accent_focus_border: Color::from_rgba8(21, 104, 191, 255),
        accent_mark: Color::from_rgba8(150, 49, 30, 255),

        badge_bg: Color::from_rgba8(0, 0, 0, 14),
        badge_fg: ColorRgba::new(98, 98, 108, 255),
        badge_pending_bg: Color::from_rgba8(184, 126, 36, 26),
        badge_pending_fg: ColorRgba::new(146, 94, 22, 255),
        sidebar_pending_dot: Color::from_rgba8(184, 63, 39, 255),

        banner_bg: Color::from_rgba8(248, 243, 234, 255),
        banner_border: Color::from_rgba8(184, 138, 64, 64),
        banner_fg: ColorRgba::new(72, 58, 38, 255),

        conflict_bg: Color::from_rgba8(204, 58, 58, 22),
        conflict_border: Color::from_rgba8(196, 64, 64, 120),
        scrollbar_thumb: Color::from_rgba8(0, 0, 0, 48),

        text_heading: ColorRgba::new(32, 35, 35, 255),
        text_primary: ColorRgba::new(32, 35, 35, 255),
        text_control: ColorRgba::new(42, 42, 48, 255),
        text_on_accent: ColorRgba::new(255, 255, 255, 255),
        text_sidebar_idle: ColorRgba::new(66, 71, 71, 255),
        text_sidebar_hover: ColorRgba::new(34, 34, 40, 255),
        text_section: ColorRgba::new(92, 98, 100, 255),
        text_muted: ColorRgba::new(92, 98, 100, 255),
        text_success: ColorRgba::new(15, 112, 61, 255),
        text_status_err: ColorRgba::new(172, 48, 44, 255),

        log_text_msg: ColorRgba::new(48, 48, 56, 255),
        log_lvl_err: ColorRgba::new(172, 48, 44, 255),
        log_lvl_warn: ColorRgba::new(133, 83, 0, 255),
        log_lvl_info: ColorRgba::new(76, 83, 85, 255),
        log_lvl_debug: ColorRgba::new(92, 98, 100, 255),

        icon_active: Color::from_rgba8(150, 49, 30, 255),
        icon_idle: Color::from_rgba8(92, 98, 100, 255),
        icon_hover: Color::from_rgba8(54, 54, 62, 255),
    };

    pub(crate) const fn resolve(dark: bool) -> Self {
        if dark { Self::DARK } else { Self::LIGHT }
    }

    /// Reserve saturated red for confirmations that remove stored data.
    pub(crate) fn destructive(self) -> Self {
        Self {
            text_on_accent: ColorRgba::WHITE,
            accent_fill: Color::from_rgba8(183, 34, 45, 255),
            accent_fill_hover: Color::from_rgba8(160, 25, 33, 255),
            ..self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance([r, g, b, _]: [f32; 4]) -> f32 {
        fn linear(c: f32) -> f32 {
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
    }

    fn check(fg: [f32; 4], bg: [f32; 4], minimum: f32) {
        let (a, b) = (luminance(fg), luminance(bg));
        let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
        assert!(ratio >= minimum, "{fg:?} over {bg:?} gives {ratio:.2}");
    }

    #[test]
    fn both_palettes_distinguish_labels_focus_and_switch_states() {
        for p in [Palette::LIGHT, Palette::DARK] {
            for (text, bg) in [
                (p.text_primary, p.bg_card),
                (p.text_control, p.bg_control),
                (p.text_section, p.bg_window),
                (p.text_muted, p.bg_control),
                (p.text_sidebar_idle, p.bg_sidebar),
                (p.text_active, p.bg_sidebar_active),
                (p.text_status_err, p.bg_window),
                (p.text_success, p.bg_card),
                (p.text_on_accent, p.accent_fill),
                (p.text_on_accent, p.accent_fill_hover),
                (p.destructive().text_on_accent, p.destructive().accent_fill),
                (p.log_lvl_warn, p.bg_log_well),
            ] {
                check(text.to_f32_array(), bg.components, 4.5);
            }
            for (text, bg) in [
                (p.badge_fg, p.badge_bg),
                (p.badge_pending_fg, p.badge_pending_bg),
            ] {
                let mut composite = p.bg_card.components;
                let alpha = bg.components[3];
                for (i, channel) in composite[..3].iter_mut().enumerate() {
                    *channel += alpha * (bg.components[i] - *channel);
                }
                check(text.to_f32_array(), composite, 4.5);
            }
            for indicator in [
                p.accent_focus_border,
                p.icon_idle,
                p.switch_off,
                p.accent_fill,
                p.accent_fill_hover,
            ] {
                check(indicator.components, p.bg_card.components, 3.);
            }
        }
    }
}
