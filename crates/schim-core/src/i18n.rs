//! Lightweight, zero-dependency UI localisation.
//!
//! Every user-facing string lives in the [`catalog!`] table below with its
//! Simplified Chinese and English text side by side, so a missing translation
//! is a compile error rather than a blank label at runtime.
//!
//! - [`Language`] is what the user writes in `config.toml` (`language = "auto"`).
//! - [`Locale`] is the resolved catalog actually in use.
//! - [`t()`] returns the active catalog; [`fill`] substitutes `{}` placeholders.

use std::fmt::Display;
use std::sync::atomic::{AtomicU8, Ordering};

use serde::{Deserialize, Serialize};

/// Language preference persisted in `config.toml`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Language {
    /// Follow the system's preferred languages.
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "zh-Hans")]
    ZhHans,
    #[serde(rename = "en")]
    En,
}

impl Language {
    /// Resolves the preference against the OS language list (most preferred first),
    /// e.g. `["zh-Hans-CN", "en-US"]`. The first tag Schim has a catalog for wins;
    /// unsupported tags are skipped and English is the final fallback.
    pub fn resolve<S: AsRef<str>>(self, preferred: &[S]) -> Locale {
        match self {
            Self::ZhHans => Locale::ZhHans,
            Self::En => Locale::En,
            Self::Auto => preferred
                .iter()
                .find_map(|tag| Locale::from_tag(tag.as_ref()))
                .unwrap_or(Locale::En),
        }
    }
}

/// A language Schim ships a string catalog for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Locale {
    ZhHans = 0,
    En = 1,
}

impl Locale {
    pub const ALL: [Self; 2] = [Self::ZhHans, Self::En];

    /// Maps a BCP 47 / POSIX tag (`zh-Hans-CN`, `zh_CN.UTF-8`, `en-GB`) to a catalog.
    pub fn from_tag(tag: &str) -> Option<Self> {
        let primary = tag
            .split(['-', '_', '.', '@'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        match primary.as_str() {
            // Only Simplified Chinese is shipped; it is still the closest match for zh-Hant.
            "zh" => Some(Self::ZhHans),
            "en" => Some(Self::En),
            _ => None,
        }
    }

    pub fn strings(self) -> &'static Strings {
        match self {
            Self::ZhHans => &ZH_HANS,
            Self::En => &EN,
        }
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(Locale::ZhHans as u8);

/// Switches the active catalog process-wide. Already drawn native UI (menus,
/// window titles) must be relabelled by the caller.
pub fn set_locale(locale: Locale) {
    CURRENT.store(locale as u8, Ordering::Relaxed);
}

pub fn locale() -> Locale {
    match CURRENT.load(Ordering::Relaxed) {
        1 => Locale::En,
        _ => Locale::ZhHans,
    }
}

/// The active string catalog.
pub fn t() -> &'static Strings {
    locale().strings()
}

/// Replaces each `{}` in `template` with the next argument, in order.
pub fn fill(template: &str, args: &[&dyn Display]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut args = args.iter();
    let mut rest = template;
    while let Some(pos) = rest.find("{}") {
        out.push_str(&rest[..pos]);
        if let Some(arg) = args.next() {
            out.push_str(&arg.to_string());
        }
        rest = &rest[pos + 2..];
    }
    out.push_str(rest);
    out
}

macro_rules! catalog {
    ($( $key:ident => { zh: $zh:literal, en: $en:literal $(,)? } ),* $(,)?) => {
        /// One complete set of UI strings. Fields containing `{}` are templates for [`fill`].
        #[derive(Debug)]
        pub struct Strings {
            $( pub $key: &'static str, )*
        }

        static ZH_HANS: Strings = Strings { $( $key: $zh, )* };
        static EN: Strings = Strings { $( $key: $en, )* };

        impl Strings {
            /// `(key, text)` pairs, used by tests to check catalogs stay in sync.
            pub fn entries(&self) -> Vec<(&'static str, &'static str)> {
                vec![ $( (stringify!($key), self.$key), )* ]
            }
        }
    };
}

catalog! {
    // ── Menu bar ────────────────────────────────────────────────────────────
    tray_tooltip => { zh: "Schim 截图 / 贴图 / OCR / 录屏 ({})", en: "Schim — capture, pin, OCR, record ({})" },
    tray_capture => { zh: "区域截图 / 贴图  {}", en: "Capture Area / Pin  {}" },
    tray_ocr => { zh: "快速 OCR 识字  {}", en: "Quick OCR  {}" },
    tray_record => { zh: "屏幕录制 (MP4/GIF)  {}", en: "Record Screen (MP4/GIF)  {}" },
    tray_stop_recording => { zh: "停止当前录屏", en: "Stop Recording" },
    tray_unlock_pins => { zh: "解除所有贴图鼠标穿透  {}", en: "Turn Off Click-Through for All Pins  {}" },
    tray_close_pins => { zh: "关闭所有贴图", en: "Close All Pins" },
    tray_shortcut_settings => { zh: "快捷键设置…", en: "Keyboard Shortcuts…" },
    tray_reload_config => { zh: "重新加载配置文件", en: "Reload Config File" },
    tray_check_permission => { zh: "检查屏幕录制权限", en: "Check Screen Recording Permission" },
    tray_quit => { zh: "退出 Schim", en: "Quit Schim" },

    // ── Shortcut slots ──────────────────────────────────────────────────────
    slot_global_capture => { zh: "区域截图 / 窗口吸附", en: "Capture area / snap to window" },
    slot_global_ocr => { zh: "快速选区 OCR 识字", en: "Quick OCR on a selection" },
    slot_global_record => { zh: "开始 / 停止区域录屏", en: "Start / stop area recording" },
    slot_global_unlock_pins => { zh: "解除全部贴图穿透", en: "Turn off click-through on all pins" },
    slot_local_pin => { zh: "选区转贴图 (截屏时)", en: "Pin selection (while capturing)" },
    slot_local_edit_pin => { zh: "贴图进入/退出二次编辑", en: "Enter / exit pin editing" },
    slot_local_ocr => { zh: "进入/退出实况识字 (OCR)", en: "Enter / exit Live Text (OCR)" },
    slot_local_passthrough => { zh: "切换贴图鼠标穿透", en: "Toggle pin click-through" },
    slot_local_copy_color => { zh: "取色器复制像素色值", en: "Copy pixel color (picker)" },

    // ── Shortcut errors ─────────────────────────────────────────────────────
    err_shortcut_parse => { zh: "快捷键格式无效: {}", en: "Invalid shortcut: {}" },
    err_shortcut_needs_modifier => { zh: "全局快捷键需包含 ⌘ / ⌃ / ⌥ 修饰键，或使用 F1~F12", en: "Global shortcuts need ⌘ / ⌃ / ⌥, or use F1–F12" },
    err_shortcut_reserved => { zh: "不能覆盖内置保留键 (⌘C / ⌘S / ⌘Z)", en: "Can't override reserved keys (⌘C / ⌘S / ⌘Z)" },
    err_shortcut_conflict => { zh: "与「{}」快捷键冲突", en: "Already used by “{}”" },

    // ── Config ──────────────────────────────────────────────────────────────
    config_read_failed => { zh: "读取配置文件失败 ({}): {}", en: "Couldn't read the config file ({}): {}" },
    config_parse_failed => { zh: "解析 config.toml 失败: {}", en: "Couldn't parse config.toml: {}" },
    config_reloaded => { zh: "已从 config.toml 重载并实时生效", en: "Reloaded from config.toml and applied" },
    config_reloaded_with_conflicts => { zh: "配置已重载，但部分全局快捷键被系统或其他应用占用", en: "Config reloaded, but some global shortcuts are taken by the system or another app" },

    // ── Shortcut settings window ────────────────────────────────────────────
    settings_window_title => { zh: "Schim — 快捷键设置", en: "Schim — Keyboard Shortcuts" },
    settings_heading => { zh: "快捷键设置", en: "Keyboard Shortcuts" },
    settings_subtitle => { zh: "点击右侧按键胶囊直接按下新快捷键 · 实时热生效并保存至 config.toml", en: "Click a key pill and press the new shortcut · applies instantly and saves to config.toml" },
    settings_global_section => { zh: "全局快捷键 (需包含 ⌘ / ⌃ / ⌥ 或 F1~F12)", en: "Global shortcuts (need ⌘ / ⌃ / ⌥, or F1–F12)" },
    settings_local_section => { zh: "截屏与贴图快捷键 (支持单键或组合键)", en: "Capture and pin shortcuts (single keys or combos)" },
    settings_btn_reset => { zh: "恢复默认", en: "Restore Defaults" },
    settings_btn_open_config => { zh: "打开 config.toml", en: "Open config.toml" },
    settings_btn_reload => { zh: "重载文件", en: "Reload File" },
    settings_btn_done => { zh: "完成", en: "Done" },
    settings_pill_recording => { zh: "请按键… (Esc 取消)", en: "Press keys… (Esc)" },
    settings_status_ready => { zh: "就绪：点击右侧胶囊录制快捷键，修改后立即热生效", en: "Ready: click a pill to record a shortcut; changes apply instantly" },
    settings_status_some_taken => { zh: "部分全局快捷键被系统或其他应用占用（见 [!] 标记）", en: "Some global shortcuts are taken by the system or another app (marked [!])" },
    settings_status_register_failed => { zh: "[冲突] 系统热键注册失败（可能与系统或其它软件冲突）", en: "[Conflict] Couldn't register the hotkey (likely taken by the system or another app)" },
    settings_status_cancelled => { zh: "已取消快捷键录制", en: "Shortcut recording cancelled" },
    settings_status_recording => { zh: "正在录制「{}」：请按下组合键或功能键…", en: "Recording “{}”: press a key combination or function key…" },
    settings_status_reset => { zh: "已恢复全部默认快捷键并实时生效", en: "All shortcuts restored to defaults and applied" },
    settings_status_opened_config => { zh: "已打开 config.toml（编辑后点击「重载文件」生效）", en: "Opened config.toml (click “Reload File” after editing)" },
    settings_status_updated => { zh: "已更新「{}」为 {}（已写入 config.toml）", en: "“{}” set to {} (saved to config.toml)" },

    // ── Capture / pin editing toolbar ───────────────────────────────────────
    tool_select => { zh: "选", en: "Select" },
    tool_rect => { zh: "框", en: "Rect" },
    tool_ellipse => { zh: "圆", en: "Oval" },
    tool_arrow => { zh: "箭", en: "Arrow" },
    tool_pen => { zh: "笔", en: "Pen" },
    tool_highlighter => { zh: "光", en: "Marker" },
    tool_step => { zh: "序", en: "Step" },
    tool_mosaic => { zh: "码", en: "Mosaic" },
    tool_blur => { zh: "糊", en: "Blur" },
    tool_text => { zh: "文", en: "Text" },
    tool_undo => { zh: "撤", en: "Undo" },
    tool_redo => { zh: "重", en: "Redo" },
    tool_pin => { zh: "贴图", en: "Pin" },
    tool_ocr => { zh: "识字", en: "OCR" },
    tool_record => { zh: "录屏", en: "Record" },
    tool_save => { zh: "存", en: "Save" },
    tool_copy => { zh: "复制", en: "Copy" },
    tool_done => { zh: "完成", en: "Done" },
    picker_hint => { zh: "[C] 复制  [Shift] {}", en: "[C] Copy  [Shift] {}" },

    // ── Pin window ──────────────────────────────────────────────────────────
    pin_edit => { zh: "编辑", en: "Edit" },
    pin_ocr => { zh: "识字", en: "OCR" },
    pin_passthrough => { zh: "穿透", en: "Click-thru" },
    pin_copy => { zh: "复制", en: "Copy" },
    ocr_hint_empty => { zh: "未识别到文字 · Esc 退出识字", en: "No text found · Esc to exit" },
    ocr_hint_live => { zh: "实况选词：拖拽框选局部文字自动复制 · Esc 退出识字", en: "Live Text: drag over text to copy it · Esc to exit" },

    // ── Recording HUD ───────────────────────────────────────────────────────
    hud_stop => { zh: "■ 停止", en: "■ Stop" },
    hud_pause => { zh: "暂停", en: "Pause" },
    hud_resume => { zh: "继续", en: "Resume" },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_follows_first_supported_system_language() {
        assert_eq!(Language::Auto.resolve(&["zh-Hans-CN", "en-US"]), Locale::ZhHans);
        assert_eq!(Language::Auto.resolve(&["en-GB", "zh-Hans"]), Locale::En);
        assert_eq!(Language::Auto.resolve(&["ja-JP", "zh-Hant-TW"]), Locale::ZhHans);
        assert_eq!(Language::Auto.resolve(&["zh_CN.UTF-8"]), Locale::ZhHans);
        assert_eq!(Language::Auto.resolve(&["fr-FR", "de"]), Locale::En);
        assert_eq!(Language::Auto.resolve::<&str>(&[]), Locale::En);
    }

    #[test]
    fn explicit_language_ignores_system_list() {
        assert_eq!(Language::En.resolve(&["zh-Hans"]), Locale::En);
        assert_eq!(Language::ZhHans.resolve(&["en-US"]), Locale::ZhHans);
    }

    #[test]
    fn fill_substitutes_placeholders_in_order() {
        assert_eq!(fill("“{}” set to {}", &[&"Capture", &"⇧⌘A"]), "“Capture” set to ⇧⌘A");
        assert_eq!(fill("no args", &[]), "no args");
        assert_eq!(fill("{} and {}", &[&1]), "1 and ");
    }

    #[test]
    fn catalogs_have_matching_placeholders_and_no_blanks() {
        let zh = Locale::ZhHans.strings().entries();
        let en = Locale::En.strings().entries();
        assert_eq!(zh.len(), en.len());
        for ((key, zh_text), (_, en_text)) in zh.iter().zip(en.iter()) {
            assert!(!zh_text.is_empty() && !en_text.is_empty(), "blank string for {key}");
            assert_eq!(
                zh_text.matches("{}").count(),
                en_text.matches("{}").count(),
                "placeholder count differs for {key}"
            );
        }
    }

    #[test]
    fn language_serializes_as_config_tags() {
        #[derive(Serialize, Deserialize)]
        struct Wrap {
            language: Language,
        }
        let parsed: Wrap = toml::from_str("language = \"zh-Hans\"").unwrap();
        assert_eq!(parsed.language, Language::ZhHans);
        let out = toml::to_string(&Wrap { language: Language::Auto }).unwrap();
        assert_eq!(out.trim(), "language = \"auto\"");
    }
}
