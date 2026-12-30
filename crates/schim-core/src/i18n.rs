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
    pub const ALL: [Self; 3] = [Self::Auto, Self::ZhHans, Self::En];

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
    click_capture => { zh: "区域截图", en: "Capture Area" },
    click_open_settings => { zh: "打开设置", en: "Open Settings" },
    click_record => { zh: "开始录屏", en: "Start Recording" },
    click_pref => { zh: "菜单栏单击行为", en: "Menu Bar Click" },
    click_detail => { zh: "左键单击菜单栏图标时执行的操作", en: "Action when you click the menu bar icon" },
    tray_tooltip => { zh: "左键截图（{}），右键打开菜单", en: "Click to capture ({}), right-click for menu" },
    tray_capture => { zh: "区域截图 / 贴图", en: "Capture Area / Pin" },
    tray_show_capture_cursor => { zh: "截屏显示鼠标指针", en: "Include Mouse Cursor in Captures" },
    tray_ocr => { zh: "快速 OCR 识字", en: "Quick OCR" },
    tray_record => { zh: "屏幕录制 (MP4/GIF)", en: "Record Screen (MP4/GIF)" },
    tray_stop_recording => { zh: "停止当前录屏", en: "Stop Recording" },
    tray_unlock_pins => { zh: "解除所有贴图鼠标穿透", en: "Turn Off Click-Through for All Pins" },
    tray_close_pins => { zh: "关闭所有贴图", en: "Close All Pins" },
    tray_shortcut_settings => { zh: "偏好设置…", en: "Settings…" },
    tray_reload_config => { zh: "重新加载配置文件", en: "Reload Config File" },
    tray_check_permission => { zh: "检查屏幕录制权限", en: "Check Screen Recording Permission" },
    tray_check_updates => { zh: "检查更新…", en: "Check for Updates…" },
    tray_update_available => { zh: "发现新版本 v{}…", en: "Update Available (v{})…" },
    tray_quit => { zh: "退出 Schim", en: "Quit Schim" },

    // ── Shortcut slots ──────────────────────────────────────────────────────
    slot_local_close_pin => { zh: "关闭当前贴图", en: "Close current pin" },
    pin_mouse_add => { zh: "+ 鼠标", en: "+ Mouse" },
    pin_mouse_removed => { zh: "已移除「{}」的鼠标快捷键", en: "Removed mouse shortcut for “{}”" },
    pin_mouse_conflict => { zh: "与「{}」冲突，请先点 × 移除该鼠标快捷键", en: "Conflict with “{}”. Click × to remove its mouse shortcut first." },
    settings_pill_record_mouse => { zh: "按键或点击鼠标… (Esc 取消)", en: "Press keys or click… (Esc)" },
    settings_picker_section => { zh: "取色器", en: "Color picker" },
    delay_title => { zh: "倒计时", en: "Countdown" },
    capture_delay => { zh: "延时截图", en: "Screenshot delay" },
    capture_delay_desc => { zh: "倒计时结束后冻结屏幕，再框选区域。再次触发截图可取消。", en: "Select an area after the delay. Trigger again to cancel." },
    record_delay => { zh: "延时录屏", en: "Recording delay" },
    record_delay_desc => { zh: "选好区域后开始倒计时。再次触发录屏可取消。", en: "Count down after selecting an area. Trigger recording again to cancel." },
    delay_seconds => { zh: "{} 秒", en: "{} s" },
    delay_off => { zh: "立即", en: "Immediately" },
    delay_cancelled => { zh: "已取消倒计时", en: "Countdown cancelled" },
    count_capture => { zh: "{} 秒后截图 · 再次截图取消", en: "Capture in {} s · Trigger capture again to cancel" },
    count_record => { zh: "{} 秒后录屏 · 再次录屏取消", en: "Record in {} s · Trigger recording again to cancel" },
    scan_tip => { zh: "识别选区中的二维码或条形码", en: "Read QR code or barcode in selection" },
    scan_busy => { zh: "正在识别…", en: "Scanning…" },
    scan_empty => { zh: "未识别到码，请框选一个完整的码并保留四周白边。", en: "No code found. Select one complete code with a clear margin." },
    scan_invalid => { zh: "码不完整或校验失败，请换一张清晰的截图。", en: "Invalid or damaged code. Try a clearer screenshot." },
    scan_size => { zh: "请缩小选区，只保留一个码。", en: "Select a smaller area around one code." },
    scan_error => { zh: "识别失败，请重新框选后再试。", en: "Scan failed. Reselect the code and try again." },
    scan_copy => { zh: "复制内容", en: "Copy result" },
    watermark_tip => { zh: "添加半透明文字水印", en: "Add a translucent text watermark" },
    watermark_sample => { zh: "仅供预览", en: "Preview only" },
    mouse_double_middle_click => { zh: "中键双击", en: "Double middle-click" },
    capture_edit => { zh: "快速编辑（画笔 / 选择）", en: "Quick edit (pen / select)" },
    scan_wait => { zh: "上一次识别还在处理中，请稍后重试。", en: "Previous scan still running. Retry shortly." },
    slot_global_capture => { zh: "区域截图 / 窗口吸附", en: "Capture area / snap to window" },
    slot_global_ocr => { zh: "快速选区 OCR 识字", en: "Quick OCR on a selection" },
    slot_global_translate => { zh: "原地翻译", en: "Translate in place" },
    slot_global_record => { zh: "开始 / 停止区域录屏", en: "Start / stop area recording" },
    slot_global_unlock_pins => { zh: "解除全部贴图穿透", en: "Turn off click-through on all pins" },
    slot_global_toggle_cursor => { zh: "切换截屏显示鼠标指针", en: "Toggle mouse cursor in screenshots" },
    slot_local_pin => { zh: "选区转贴图 (截屏时)", en: "Pin selection (while capturing)" },
    slot_local_edit_pin => { zh: "编辑贴图", en: "Edit pin" },
    slot_local_ocr => { zh: "进入/退出实况识字 (OCR)", en: "Enter / exit Live Text (OCR)" },
    slot_local_passthrough => { zh: "切换鼠标穿透", en: "Toggle click-through" },
    slot_local_copy_color => { zh: "取色器复制像素色值", en: "Copy pixel color (picker)" },
    slot_capture_copy => { zh: "复制选区并关闭", en: "Copy selection and close" },
    slot_capture_save => { zh: "保存选区为图片并关闭", en: "Save selection to file and close" },
    slot_capture_scroll => { zh: "进入滚动长截图 (截屏时)", en: "Start scrolling capture (while capturing)" },
    slot_capture_cancel => { zh: "取消截图并关闭", en: "Cancel capture and close" },
    mouse_middle_click => { zh: "中键单击", en: "Middle Click" },
    mouse_double_left_click => { zh: "左键双击", en: "Double Left Click" },
    mouse_double_right_click => { zh: "右键双击", en: "Double Right Click" },

    // ── Shortcut errors ─────────────────────────────────────────────────────
    err_shortcut_parse => { zh: "快捷键格式无效: {}", en: "Invalid shortcut: {}" },
    err_shortcut_needs_modifier => { zh: "全局快捷键需包含 ⌘ / ⌃ / ⌥ 修饰键，或使用 F1~F12", en: "Global shortcuts need ⌘ / ⌃ / ⌥, or use F1–F12" },
    err_shortcut_reserved => { zh: "不能覆盖内置保留键 (⌘C / ⌘S / ⌘Z / Esc)", en: "Can't override reserved keys (⌘C / ⌘S / ⌘Z / Esc)" },
    err_shortcut_mouse_unsupported => { zh: "此操作仅支持键盘快捷键", en: "This action only accepts keyboard shortcuts." },
    err_shortcut_conflict => { zh: "与「{}」快捷键冲突", en: "Already used by “{}”" },

    // ── Config ──────────────────────────────────────────────────────────────
    config_read_failed => { zh: "读取配置文件失败 ({}): {}", en: "Couldn't read the config file ({}): {}" },
    config_parse_failed => { zh: "解析 config.toml 失败: {}", en: "Couldn't parse config.toml: {}" },
    config_reloaded => { zh: "已从 config.toml 重载并实时生效", en: "Reloaded from config.toml and applied" },
    config_reloaded_with_conflicts => { zh: "配置已重载，但部分全局快捷键被系统或其他应用占用", en: "Config reloaded, but some global shortcuts are taken by the system or another app" },

    // ── Settings window & categories ────────────────────────────────────────
    settings_window_title => { zh: "Schim — 设置", en: "Schim — Settings" },
    settings_heading => { zh: "设置", en: "Settings" },
    settings_subtitle => { zh: "点击右侧按键胶囊直接按下新快捷键 · 实时热生效并保存至 config.toml", en: "Click a key pill and press the new shortcut · applies instantly and saves to config.toml" },
    settings_global_section => { zh: "全局快捷键（组合键或 F1–F12）", en: "Global shortcuts (key combinations or F1–F12)" },
    settings_capture_section => { zh: "截图后操作（按键、中键单击或左中右键双击）", en: "After capture (keys, middle click or double-click)" },
    settings_local_section => { zh: "贴图（键盘与鼠标可同时设置）", en: "Pins (keyboard and mouse shortcuts)" },
    settings_btn_reset => { zh: "恢复默认", en: "Restore Defaults" },
    settings_btn_reset_page => { zh: "恢复本页默认", en: "Reset Page" },
    reset_page_detail => { zh: "仅恢复当前页面的默认设置，其他页面保持不变。", en: "Restore defaults for this page only. Settings on other pages will stay unchanged." },
    reset_all_detail => { zh: "所有页面的设置（包括快捷键和保存目录）都将恢复默认。已保存的文件不受影响。", en: "Restore defaults on every page, including shortcuts and save locations. Saved files will be kept." },
    clear_logs_detail => { zh: "清除日志列表和本地日志文件。此操作无法撤销。", en: "Clear the log list and local log files. This cannot be undone." },
    confirm_action => { zh: "确认", en: "Confirm" },
    settings_confirm_page => { zh: "确认恢复本页", en: "Confirm Page Reset" },
    settings_confirm_all => { zh: "确认重置所有页面", en: "Confirm Reset of All Pages" },
    undo_reset => { zh: "撤销", en: "Undo" },
    undo_expired => { zh: "撤销已过期", en: "Undo expired" },
    undo_done => { zh: "已撤销恢复默认", en: "Reset undone" },
    maintenance => { zh: "设置维护", en: "Settings Maintenance" },
    backup_desc => { zh: "复制当前 config.toml", en: "Copy current config.toml" },
    reset_desc => { zh: "重置所有页面", en: "Reset every page" },
    backup_config => { zh: "备份设置", en: "Back Up Settings" },
    backup_ok => { zh: "设置已备份至 {}", en: "Settings backed up to {}" },
    backup_failed => { zh: "备份设置失败：{}", en: "Backup failed: {}" },
    settings_btn_reset_all => { zh: "全部恢复默认", en: "Reset All Defaults" },
    settings_btn_open_config => { zh: "打开 config.toml", en: "Open config.toml" },
    settings_btn_reload => { zh: "重载文件", en: "Reload File" },
    settings_btn_done => { zh: "完成", en: "Done" },
    settings_pill_recording => { zh: "请按键… (Esc 取消)", en: "Press keys… (Esc)" },
    settings_status_ready => { zh: "更改自动保存", en: "Changes save automatically" },
    settings_status_some_taken => { zh: "部分全局快捷键被系统或其他应用占用（见 [!] 标记）", en: "Some global shortcuts are taken by the system or another app (marked [!])" },
    settings_status_register_failed => { zh: "[冲突] 系统热键注册失败（可能与系统或其它软件冲突）", en: "[Conflict] Couldn't register the hotkey (likely taken by the system or another app)" },
    settings_status_cancelled => { zh: "已取消快捷键录制", en: "Shortcut recording cancelled" },
    settings_status_recording => { zh: "正在录制「{}」：请按下组合键或功能键…", en: "Recording “{}”: press a key combination or function key…" },
    settings_status_recording_mouse => { zh: "录入「{}」时可按键、中键单击或在录入区双击左、中、右键", en: "“{}” — press keys, middle-click or double-click any button here." },
    settings_status_reset => { zh: "本页设置已恢复默认并保存", en: "Page defaults restored and saved" },
    settings_status_reset_all => { zh: "所有设置已恢复默认并保存至 config.toml", en: "All settings restored to defaults and saved to config.toml" },
    settings_status_opened_config => { zh: "已打开 config.toml（编辑后点击「重载文件」生效）", en: "Opened config.toml (click “Reload File” after editing)" },
    settings_status_updated => { zh: "已更新「{}」为 {}（已写入 config.toml）", en: "“{}” set to {} (saved to config.toml)" },
    settings_save_failed => { zh: "保存 config.toml 失败：{}", en: "Could not save config.toml: {}" },
    settings_status_pref_saved => { zh: "已更新设置并保存至 config.toml", en: "Setting updated and saved to config.toml" },
    settings_status_pref_restart => { zh: "已保存至 config.toml，重启 Schim 后生效", en: "Saved to config.toml — restart Schim to apply" },
    settings_status_dir_updated => { zh: "已更新目录为 {}（已写入 config.toml）", en: "Directory set to {} (saved to config.toml)" },
    settings_status_logs_copied => { zh: "已复制最近日志到剪贴板", en: "Recent logs copied to clipboard" },
    settings_status_logs_cleared => { zh: "已清空日志缓冲和所有日志文件", en: "Cleared log buffer and all log files" },

    nav_preferences => { zh: "偏好", en: "Preferences" },
    nav_services => { zh: "服务", en: "Services" },
    nav_maintenance => { zh: "维护", en: "Maintenance" },
    nav_recording => { zh: "录屏与路径", en: "Record & Save" },
    nav_translation => { zh: "翻译服务", en: "Translation" },
    nav_proxy => { zh: "网络代理", en: "Proxy" },
    nav_updates => { zh: "软件更新", en: "Updates" },
    settings_find => { zh: "查找设置", en: "Find settings" },
    settings_find_short => { zh: "查找", en: "Find" },
    settings_find_hint => { zh: "按名称、用途或快捷键查找", en: "Find a setting, task, or shortcut" },
    settings_scroll_alias => { zh: "长图", en: "Long capture" },
    nav_capture => { zh: "截图与标注", en: "Capture" },
    settings_no_matches => { zh: "没有匹配项，试试“长图”或“代理”", en: "No matches. Try “scroll” or “proxy”." },
    settings_find_keys => { zh: "↑ ↓ 选择    Enter 定位    Esc 返回", en: "↑ ↓ Select     Enter Show     Esc Back" },
    settings_reset_general => { zh: "恢复通用设置和软件更新偏好。其他页面保持不变。", en: "Reset General and its Software Updates preferences. Other pages will stay unchanged." },
    settings_reset_owner => { zh: "恢复通用设置", en: "Reset General" },
    settings_open_update => { zh: "版本、更新频率与预发布通道", en: "Version, schedule, and preview releases" },
    capture_manual_path => { zh: "手动截图目录", en: "Screenshot folder" },
    capture_path_hint => { zh: "在“录屏与路径”中设置，与自动保存分开。", en: "Set in Recording & Paths, separate from Auto-Save." },
    settings_go => { zh: "前往", en: "Open" },
    delay_now => { zh: "立即", en: "Now" },
    cat_general => { zh: "通用", en: "General" },
    cat_general_sub => { zh: "语言、菜单栏外观、GPU 功耗、软件更新与配置文件", en: "Language, appearance, GPU power, updates, and config file" },
    cat_capture => { zh: "截图与标注", en: "Capture & Markup" },
    cat_capture_sub => { zh: "截图倒计时、标注、识字与导出", en: "Screenshot timer, annotations, OCR and export" },
    cat_recording => { zh: "录屏与路径", en: "Recording & Paths" },
    cat_recording_sub => { zh: "录屏倒计时、保存目录、格式、帧率与音频", en: "Recording timer, folders, format, frame rate and audio" },
    cat_shortcuts => { zh: "快捷键", en: "Shortcuts" },
    cat_shortcuts_sub => { zh: "点击操作右侧的快捷键开始录入，按 Esc 取消", en: "Click a shortcut beside an action to record. Press Esc to cancel." },
    cat_logs => { zh: "日志", en: "Logs" },
    cat_logs_sub => { zh: "日志级别、滚动文件大小限制与实时日志查看", en: "Log verbosity, rotating file limit, and live log viewer" },

    sec_appearance_system => { zh: "界面与系统行为", en: "Appearance & System" },
    settings_btn_feedback => { zh: "提交反馈", en: "Send Feedback" },
    settings_status_feedback_failed => { zh: "无法打开 GitHub 反馈表单，请检查默认浏览器设置", en: "Couldn’t open the GitHub feedback form. Check your default browser settings." },
    updates_version_channel => { zh: "版本与更新偏好", en: "Version & Preferences" },
    sec_software_updates => { zh: "软件更新", en: "Software Updates" },
    sec_optional_components => { zh: "可选组件", en: "Optional Components" },
    sec_config_file => { zh: "配置文件管理", en: "Configuration File" },
    sec_annotation_defaults => { zh: "标注默认样式", en: "Annotation Defaults" },
    sec_picker_ocr_generic => { zh: "取色器与 OCR", en: "Color Picker & OCR" },
    sec_picker_ocr => { zh: "取色器与 Vision OCR", en: "Color Picker & Vision OCR" },
    sec_scroll_capture => { zh: "滚动长截图", en: "Scrolling Capture" },
    sec_screenshot_export => { zh: "截图导出", en: "Screenshot Export" },
    sec_output_dirs => { zh: "文件保存目录", en: "Output Directories" },
    sec_recording_params => { zh: "屏幕录制参数", en: "Recording Parameters" },
    sec_log_config => { zh: "日志策略", en: "Logging Policy" },
    sec_log_viewer => { zh: "最近运行日志 ({} 条)", en: "Recent Logs ({})" },

    pref_language => { zh: "界面语言", en: "UI Language" },
    pref_language_desc => { zh: "切换后立即生效，无需重启", en: "Applies immediately without restart" },
    opt_lang_auto => { zh: "跟随系统 (Auto)", en: "Follow System (Auto)" },
    opt_lang_zh => { zh: "简体中文", en: "Simplified Chinese" },
    opt_lang_en => { zh: "English", en: "English" },

    pref_appearance => { zh: "外观", en: "Appearance" },
    pref_appearance_desc => { zh: "设置和浮动工具栏的外观，切换后立即生效", en: "Applies immediately to Settings and floating controls" },
    opt_theme_system => { zh: "跟随系统 (Auto)", en: "Follow System (Auto)" },
    opt_theme_light => { zh: "浅色", en: "Light" },
    opt_theme_dark => { zh: "深色", en: "Dark" },

    pref_dock => { zh: "程序坞图标", en: "Dock Icon" },
    pref_dock_desc => { zh: "仅菜单栏常驻或同时在程序坞显示图标", en: "Keep menu bar only or also show in macOS Dock" },
    opt_dock_menubar_only => { zh: "仅菜单栏常驻", en: "Menu Bar Only" },
    opt_dock_show => { zh: "菜单栏 + 程序坞图标", en: "Menu Bar + Dock Icon" },

    pref_gpu => { zh: "GPU 功耗策略", en: "GPU Power Mode" },
    pref_gpu_desc => { zh: "为渲染选择高性能或低功耗图形处理器", en: "Prefer performance or lower power use when choosing a GPU" },
    opt_gpu_high => { zh: "高性能优先", en: "Performance" },
    opt_gpu_low => { zh: "低功耗节能", en: "Low Power" },

    pref_config_actions => { zh: "config.toml 操作", en: "config.toml Actions" },
    pref_config_actions_desc => { zh: "编辑或重新加载配置文件", en: "Edit or reload the configuration file" },

    pref_update_version => { zh: "当前版本 v{}", en: "Current Version v{}" },
    pref_update_idle_desc => { zh: "检查 GitHub Releases 获取最新版本", en: "Check GitHub Releases for the latest version" },
    pref_update_checking_desc => { zh: "正在连接 GitHub 检查最新版本…", en: "Checking GitHub Releases for updates…" },
    pref_update_uptodate_desc => { zh: "当前已是最新版本", en: "Schim is up to date" },
    pref_update_uptodate_latest_desc => { zh: "当前已是最新版本（线上最新 v{}）", en: "Schim is up to date (latest release: v{})" },
    pref_update_available_desc => { zh: "发现新版本 v{} ({})，支持自动校验并安装重启", en: "Version v{} ({}) is available — verifies SHA-256 and restarts" },
    pref_update_available_nosize_desc => { zh: "发现新版本 v{}，可前往发布页下载", en: "Version v{} is available on GitHub Releases" },
    pref_update_manual_desc => { zh: "发现新版本 v{}：当前为未签名 Windows 构建，请前往 GitHub Release 手动下载对应架构的 -setup.exe 安装包或 .zip 便携版。", en: "Version v{} is available. This unsigned Windows build requires a manual download: get the matching -setup.exe installer or .zip portable package from GitHub Releases." },
    pref_update_manual_arch => { zh: "目标架构：{}", en: "Target architecture: {}" },
    pref_update_manual_packages => { zh: "可用包：{}", en: "Available packages: {}" },
    pref_update_manual_pkg_setup => { zh: "安装包 (-setup.exe)", en: "Installer (-setup.exe)" },
    pref_update_manual_pkg_zip => { zh: "便携版 (.zip)", en: "Portable (.zip)" },
    pref_update_manual_no_arch => { zh: "当前架构暂无对应 Windows 下载包，请前往 GitHub Release 查看可用资产或暂停更新。", en: "No Windows package is available for this architecture. Check GitHub Releases for available assets or pause this update." },
    pref_update_manual_no_assets => { zh: "该版本未找到当前架构的 -setup.exe 或 .zip 包，请前往 GitHub Release 手动核对资产，勿运行来源不明的文件。", en: "No -setup.exe or .zip was found for this version and architecture. Check the release assets manually and do not run files from untrusted sources." },
    pref_update_manual_no_sums => { zh: "未找到 SHA256SUMS.txt，无法校验下载文件；请勿运行未校验文件，可在 GitHub Release 核对清单。", en: "SHA256SUMS.txt is missing, so the download cannot be verified. Do not run unverified files; check the release assets for the checksum list." },
    pref_update_manual_verify => { zh: "下载后可用 PowerShell 校验：Get-FileHash -Algorithm SHA256 -LiteralPath <文件>，对照同版本 SHA256SUMS.txt 同名行的哈希；不一致或缺少清单请勿运行。", en: "After downloading, verify with PowerShell: Get-FileHash -Algorithm SHA256 -LiteralPath <file> and compare with the matching line in SHA256SUMS.txt for this version. Do not run the file if the hash differs or the checksum list is missing." },
    pref_update_downloading_desc => { zh: "正在下载 v{}… {}% ({} / {})", en: "Downloading v{}… {}% ({} / {})" },
    pref_update_downloading_unknown_desc => { zh: "正在下载 v{}… {}", en: "Downloading v{}… {}" },
    pref_update_verifying_desc => { zh: "正在校验 v{} 的 SHA-256 完整性…", en: "Verifying SHA-256 checksum for v{}…" },
    pref_update_installing_desc => { zh: "正在安装 v{} 并准备重启…", en: "Installing v{} and restarting…" },
    pref_update_failed_desc => { zh: "更新失败：{}", en: "Update failed: {}" },
    form_draft_badge => { zh: "未保存", en: "Unsaved" },
    form_unavailable => { zh: "本机不可用", en: "Unavailable" },
    form_on_device => { zh: "设备端翻译", en: "On device" },
    form_proxy_scope => { zh: "更新、下载及继承全局设置的翻译请求使用此方式。回环地址始终直连。", en: "Applies to updates, downloads, and services using the global proxy. Loopback always connects directly." },
    form_proxy_link => { zh: "查看翻译服务", en: "View services" },
    form_proxy_test_host => { zh: "测试目标为 api.github.com", en: "Tests api.github.com" },
    form_active => { zh: "当前生效", en: "Active" },
    form_inherit => { zh: "继承全局代理", en: "Use global proxy" },
    form_override => { zh: "此服务独立设置", en: "Service override" },
    form_testing_draft => { zh: "正在测试草稿…", en: "Testing draft…" },
    form_test_passed => { zh: "草稿测试通过，尚未保存", en: "Draft passed. Changes are unsaved." },
    form_proxy_draft => { zh: "仅测试了草稿。当前仍使用「{}」，保存后才会切换。", en: "Only the draft was tested. {} stays active until you save." },
    form_translation_draft => { zh: "仅测试了草稿。已保存的翻译服务未变。", en: "Only the draft was tested. Saved services are unchanged." },
    form_loopback => { zh: "本机直连", en: "Direct to this device" },
    form_loopback_info => { zh: "回环地址始终直连。所选代理仅用于远程地址。", en: "Local endpoints always connect directly. The proxy applies to remote addresses." },
    form_draft_ok => { zh: "草稿测试通过，尚未生效", en: "Draft passed. Save to apply." },
    form_draft_failed => { zh: "草稿测试失败，已保存的设置未变", en: "Draft failed. Saved settings are unchanged." },
    form_saved_ok => { zh: "已保存的配置测试通过", en: "Saved settings passed" },
    form_saved_failed => { zh: "已保存的配置测试失败", en: "Saved settings failed" },
    form_key_prompt => { zh: "输入 API 密钥", en: "Enter an API key" },
    form_local_key => { zh: "本机服务可留空", en: "Optional for local services" },
    form_global => { zh: "继承全局 · {}", en: "Global · {}" },
    form_secured => { zh: "已安全保存，留空保留", en: "Stored securely · leave blank to keep" },
    form_secret_invalid => { zh: "请将凭据填入专用的密钥或密码栏", en: "Use the dedicated key or password field for credentials" },
    form_new => { zh: "新建服务", en: "New service" },
    form_editing => { zh: "正在编辑", en: "Editing" },
    form_name => { zh: "服务名称", en: "Service name" },
    form_add => { zh: "＋ 添加服务", en: "+ Add service" },
    form_edit => { zh: "编辑", en: "Edit" },
    form_use => { zh: "启用", en: "Use" },
    form_remove => { zh: "删除", en: "Delete" },
    form_clear_proxy => { zh: "移除代理认证", en: "Remove proxy login" },
    tr_list => { zh: "已保存的服务", en: "Saved services" },
    tr_proxy => { zh: "翻译代理", en: "Translation proxy" },
    tr_query => { zh: "获取模型", en: "Get models" },
    tr_refresh_models => { zh: "刷新", en: "Refresh" },
    tr_querying => { zh: "获取中…", en: "Loading…" },
    tr_pick => { zh: "选择模型", en: "Choose model" },
    tr_previous => { zh: "上一页", en: "Previous page" },
    tr_next => { zh: "下一页", en: "Next page" },
    tr_model_hint => { zh: "输入模型 ID 或从列表选择", en: "Enter an ID or choose a model" },
    tr_model_count => { zh: "已获取 {} 个模型，请选择支持对话的型号", en: "{} models returned. Choose one that supports chat." },
    tr_qwen_list => { zh: "仅显示百炼返回的前 20 个模型，其他型号可手动输入", en: "First 20 models from Model Studio. Enter other IDs manually." },
    tr_model_failure => { zh: "{}。可手动输入模型 ID。", en: "{} You can enter a model ID manually." },
    tr_activate_saved => { zh: "保存并启用", en: "Save & use" },
    tr_edit_saved => { zh: "已保存，当前服务不变", en: "Saved. Active service unchanged." },
    tr_delete_title => { zh: "删除这个翻译服务？", en: "Delete this translation service?" },
    tr_delete_detail => { zh: "服务及其专用凭据将被移除。删除当前服务后会切换到本机翻译。", en: "This removes its settings and credentials. Deleting the active service switches to on-device translation." },
    tr_remove_saved => { zh: "已删除服务", en: "Service deleted" },
    tr_active_saved => { zh: "已切换翻译服务", en: "Translation service switched" },
    proxy_title => { zh: "网络代理", en: "Network Proxy" },
    proxy_desc => { zh: "用于云端翻译、软件更新和组件下载", en: "Used for cloud translation, updates and downloads" },
    proxy_system => { zh: "跟随系统", en: "System" },
    proxy_direct => { zh: "直连", en: "Direct" },
    proxy_custom => { zh: "自定义", en: "Custom" },
    proxy_mode => { zh: "连接方式", en: "Connection" },
    proxy_env => { zh: "优先读取环境变量，再读取系统静态代理。暂不支持 PAC 和自动发现。", en: "Environment first, then static system proxies. PAC and auto-discovery are unavailable." },
    proxy_no => { zh: "忽略系统代理和环境变量。", en: "Ignore system proxies and environment variables." },
    proxy_server => { zh: "代理服务器", en: "Proxy server" },
    proxy_protocol => { zh: "协议", en: "Protocol" },
    proxy_host => { zh: "服务器", en: "Host" },
    proxy_port => { zh: "端口", en: "Port" },
    proxy_username => { zh: "用户名", en: "Username" },
    proxy_password => { zh: "密码", en: "Password" },
    proxy_bypass => { zh: "绕过代理", en: "Bypass proxy" },
    proxy_optional => { zh: "无需认证时留空", en: "Optional for unauthenticated proxies" },
    proxy_note => { zh: "账号和密码存入系统凭据库。多个绕过地址用逗号分隔。测试会忽略绕过列表。", en: "Logins use secure storage. Separate bypass hosts with commas. The test ignores this list." },
    proxy_port_invalid => { zh: "端口必须是 1 到 65535 之间的整数", en: "Enter a port between 1 and 65535" },
    proxy_host_invalid => { zh: "服务器只需填写域名或 IP 地址", en: "Enter only the hostname or IP address" },
    proxy_username_invalid => { zh: "请输入用户名，不能包含冒号", en: "Enter a username without a colon" },
    proxy_bypass_invalid => { zh: "绕过列表请填写域名或 IP，用逗号分隔", en: "Separate bypass hostnames or IPs with commas" },
    proxy_invalid => { zh: "请检查主机、端口（1–65535）、用户名和绕过列表", en: "Check host, port (1–65535), username and bypass list" },
    proxy_password_missing => { zh: "请输入此服务器和用户名对应的密码", en: "Enter a password for this server and username" },
    proxy_auth_failed => { zh: "代理认证失败，请检查用户名和密码", en: "Proxy authentication failed. Check the username and password." },
    proxy_test => { zh: "测试连接", en: "Test connection" },
    proxy_ok => { zh: "已连接到 api.github.com", en: "Connected to api.github.com" },
    form_save => { zh: "保存", en: "Save" },
    form_revert => { zh: "撤销更改", en: "Revert" },
    form_testing => { zh: "测试中…", en: "Testing…" },
    form_keep => { zh: "留空沿用已保存的凭据", en: "Leave blank to keep the saved credential" },
    form_clear => { zh: "清除凭据", en: "Clear credential" },
    form_confirm => { zh: "确认清除", en: "Confirm removal" },
    form_save_hint => { zh: "保存后生效", en: "Save to apply changes" },
    form_unsaved_title => { zh: "要保存更改吗？", en: "Save your changes?" },
    form_unsaved_detail => { zh: "{}有未保存的更改。保存后继续，或撤销这些更改。", en: "{} has unsaved changes. Save or discard them to continue." },
    form_unsaved_both => { zh: "网络代理和翻译都有未保存的更改。你可以一起保存或撤销。", en: "Network Proxy and Translation have unsaved changes. Save or discard both drafts to continue." },
    form_cancel => { zh: "取消", en: "Cancel" },
    form_alert_title => { zh: "操作未完成", en: "Action incomplete" },
    form_alert_close => { zh: "知道了", en: "Dismiss" },
    form_close_hint => { zh: "请先保存或撤销当前更改，再关闭设置", en: "Save or revert changes before closing Settings" },
    form_too_long => { zh: "输入内容过长", en: "The value is too long" },
    form_dirty => { zh: "更改尚未保存", en: "Unsaved changes" },
    proxy_failed => { zh: "代理连接或握手失败，请启动代理或在设置中切换为直连", en: "Proxy connection or handshake failed. Start the proxy or select Direct connection in Settings." },
    target_failed => { zh: "无法解析或连接目标站点", en: "Cannot resolve or reach the destination." },
    network_dns => { zh: "无法解析目标域名，请检查 DNS", en: "Could not resolve the destination. Check DNS." },
    network_proxy_dns => { zh: "无法解析代理服务器域名", en: "Could not resolve the proxy host." },
    network_tls => { zh: "TLS 握手或证书验证失败", en: "TLS handshake or certificate verification failed." },
    network_timeout => { zh: "请求超时，请检查网络连接", en: "The network request timed out." },
    network_http => { zh: "目标站点返回了异常状态", en: "The destination returned an unexpected status." },
    network_permission => { zh: "目标站点拒绝访问，请检查权限或访问限制", en: "Access denied by the destination. Check permissions or access restrictions." },
    network_rate => { zh: "已连接到目标站点，当前请求受限。请稍后重试。", en: "Connected, but the site is rate limiting requests. Try again later." },
    network_rate_wait => { zh: "已连接到目标站点，请求额度受限。请在约 {} 分钟后重试。", en: "Connected, but rate limited. Wait about {} min before retrying." },
    network_server => { zh: "目标服务暂时不可用，请稍后重试", en: "The service is unavailable. Try again later." },
    transfer_failed => { zh: "请求失败，请检查网络、代理或目标站点", en: "Request failed. Check network, proxy or destination." },
    pref_auto_check_updates => { zh: "自动检查更新", en: "Auto-check for Updates" },
    pref_auto_check_updates_desc => { zh: "按设定的频率在后台静默检查新版本", en: "Silently check for updates in the background on this schedule" },
    pref_update_channel => { zh: "是否加入测试", en: "Join Beta Testing" },
    pref_update_channel_desc => { zh: "默认仅检测正式版，开启后包含测试预览版", en: "Stable releases only by default; enable to include preview builds" },
    opt_update_freq_manual => { zh: "仅手动", en: "Manual Only" },
    opt_update_freq_on_launch => { zh: "每次启动", en: "On Launch" },
    opt_update_freq_daily => { zh: "每天", en: "Daily" },
    opt_update_freq_weekly => { zh: "每周", en: "Weekly" },
    btn_check_updates => { zh: "检查更新", en: "Check Now" },
    btn_checking_updates => { zh: "检查中…", en: "Checking…" },
    btn_install_update => { zh: "立即更新", en: "Update Now" },
    btn_installing_update => { zh: "更新中…", en: "Updating…" },
    btn_cancel_update => { zh: "取消", en: "Cancel" },
    btn_release_notes => { zh: "发布页", en: "Release Page" },
    pref_whats_new => { zh: "本次更新内容", en: "What's New" },
    pref_whats_new_range_desc => { zh: "查看从 v{} 更新到 v{} 的逐版变更说明", en: "View changes from v{} to v{} across every version" },
    pref_whats_new_empty_desc => { zh: "完成一次应用内更新后，可在此随时回顾更新说明", en: "Available here after completing an in-app update" },
    btn_view_whats_new => { zh: "查看本次更新内容", en: "What's New" },
    whats_new_window_title => { zh: "Schim — 本次更新内容", en: "Schim — What's New" },
    whats_new_heading => { zh: "本次更新内容", en: "What's New" },
    whats_new_subtitle => { zh: "已从 v{} 更新至 v{}", en: "Updated from v{} to v{}" },
    whats_new_loading => { zh: "正在获取更新说明…", en: "Loading release notes…" },
    whats_new_empty => { zh: "未在发布记录中找到该版本区间的更新说明", en: "No release notes were found for this version range" },
    whats_new_failed => { zh: "无法获取更新说明\n{}", en: "Couldn’t load release notes.\n{}" },
    whats_new_btn_retry => { zh: "重试", en: "Retry" },
    whats_new_btn_github => { zh: "在浏览器查看", en: "View on GitHub" },
    whats_new_btn_done => { zh: "知道了", en: "Done" },
    badge_prerelease => { zh: "预发布", en: "Pre" },
    update_status_available => { zh: "发现新版本 v{}，可点击「立即更新」自动安装", en: "Schim v{} is available — click “Update Now” to install" },
    update_status_manual_available => { zh: "发现新版本 v{}，请前往 GitHub Release 手动下载并校验", en: "Schim v{} is available — download and verify it manually from GitHub Releases" },
    update_status_uptodate => { zh: "当前已是最新版本", en: "Schim is already up to date" },
    update_status_cancelled => { zh: "已取消下载更新", en: "Update download cancelled" },
    update_status_restarting => { zh: "v{} 安装完成，正在重启 Schim…", en: "Installed v{} — restarting Schim…" },
    update_err_response => { zh: "无法解析更新列表，请稍后重试。", en: "Could not read the release list. Try again later." },
    update_err_not_app_bundle => { zh: "当前并非以 .app 包方式运行，请通过发布页下载 DMG 安装", en: "Not running from a .app bundle; download the DMG from Releases" },
    update_err_no_dmg => { zh: "该版本未找到适用的 macOS DMG 安装包", en: "No macOS DMG asset found for this release" },
    update_err_no_checksum => { zh: "未找到 SHA256SUMS.txt 校验信息，已中止自动安装", en: "Missing SHA-256 checksum; automatic install aborted" },
    update_err_checksum_mismatch => { zh: "安装包 SHA-256 校验失败，已放弃安装", en: "SHA-256 verification failed; install aborted" },
    update_err_no_write_perm => { zh: "无权写入应用所在目录，请通过发布页手动安装", en: "No write permission to the app directory; install manually from Releases" },
    update_err_codesign => { zh: "新版本应用签名校验失败", en: "Code signature verification failed for the downloaded app" },
    update_err_manual_only => { zh: "此更新需前往 GitHub Release 手动下载并校验，未执行自动安装", en: "This update requires manual download and verification from GitHub Releases; automatic install was not started" },
    update_err_open_browser_failed => { zh: "无法打开浏览器，请手动访问：{}", en: "Could not open the browser; visit manually: {}" },

    comp_empty_title => { zh: "当前版本没有需要额外下载的内容", en: "No extra downloads are needed in this version" },
    comp_empty_desc => { zh: "当前所有功能均直接使用系统原生能力；未来新增的按需下载组件将统一显示在此处", en: "All features currently use native system capabilities; future on-demand components will appear here" },
    comp_status_unknown => { zh: "状态未知", en: "Status unknown" },
    comp_status_not_installed => { zh: "未安装 · {}", en: "Not installed · {}" },
    comp_status_installed => { zh: "已安装", en: "Installed" },
    comp_status_downloading => { zh: "正在下载… {}% ({} / {})", en: "Downloading… {}% ({} / {})" },
    comp_status_downloading_unknown => { zh: "正在下载… {}", en: "Downloading… {}" },
    comp_status_failed => { zh: "安装失败：{}", en: "Install failed: {}" },
    comp_btn_download => { zh: "下载", en: "Download" },
    comp_btn_later => { zh: "稍后", en: "Later" },
    comp_btn_open_settings => { zh: "去设置", en: "Open Settings" },
    comp_btn_installed => { zh: "已安装", en: "Installed" },
    comp_prompt_title => { zh: "需要下载可选组件「{}」", en: "Optional Component “{}” Required" },
    comp_prompt_body => { zh: "{}\n\n预计下载体积：{}。Schim 不会在后台自动下载组件，是否现在下载并校验安装？", en: "{}\n\nEstimated download size: {}. Schim never downloads components automatically. Download and verify now?" },
    comp_prompt_restart_note => { zh: "安装完成后需要重启 Schim 生效。", en: "Schim will need to restart after installation." },
    comp_err_checksum => { zh: "组件 SHA-256 校验失败，已放弃安装", en: "Component SHA-256 verification failed; install aborted" },
    comp_status_msg_installed => { zh: "可选组件「{}」已安装", en: "Installed optional component “{}”" },
    comp_status_msg_installed_restart => { zh: "可选组件「{}」已安装，重启 Schim 后生效", en: "Installed “{}” — restart Schim to apply" },
    comp_status_msg_cancelled => { zh: "已取消下载「{}」", en: "Cancelled downloading “{}”" },
    comp_status_msg_failed => { zh: "安装「{}」失败：{}", en: "Failed to install “{}”: {}" },

    pref_default_color => { zh: "默认标注颜色", en: "Default Annotation Color" },
    pref_default_color_desc => { zh: "新截屏与贴图编辑时的初始画笔颜色", en: "Initial stroke color for new captures and pins" },
    color_red => { zh: "红色", en: "Red" },
    color_orange => { zh: "橙色", en: "Orange" },
    color_yellow => { zh: "黄色", en: "Yellow" },
    color_green => { zh: "绿色", en: "Green" },
    color_blue => { zh: "蓝色", en: "Blue" },
    color_purple => { zh: "紫色", en: "Purple" },
    color_white => { zh: "白色", en: "White" },
    color_black => { zh: "黑色", en: "Black" },

    pref_stroke_width => { zh: "默认线条粗细", en: "Default Stroke Width" },
    pref_stroke_width_desc => { zh: "矩形、椭圆、箭头与画笔的默认线宽", en: "Default width for shapes, arrows, and pen" },
    opt_stroke_1_5 => { zh: "1.5 px · 细", en: "1.5 px · Thin" },
    opt_stroke_3_0 => { zh: "3.0 px · 标准", en: "3.0 px · Medium" },
    opt_stroke_5_0 => { zh: "5.0 px · 粗", en: "5.0 px · Thick" },
    opt_stroke_8_0 => { zh: "8.0 px · 特粗", en: "8.0 px · Bold" },

    pref_color_format => { zh: "取色器复制格式", en: "Color Picker Format" },
    pref_color_format_desc => { zh: "截屏放大镜取色时默认复制的色值格式", en: "Default format copied by the pixel loupe picker" },

    pref_ocr_accuracy => { zh: "OCR 识别精度", en: "OCR Recognition Mode" },
    pref_ocr_accuracy_desc => { zh: "Apple Vision 离线识字的精度与速度权衡", en: "Accuracy vs. speed tradeoff for Vision OCR" },
    opt_ocr_accurate => { zh: "高精度", en: "Accurate" },
    opt_ocr_fast => { zh: "极速", en: "Fast" },

    pref_scroll_rate_mode => { zh: "截取频率模式", en: "Capture Rate Mode" },
    pref_scroll_rate_mode_desc => { zh: "自动按滚动速度动态调节抓帧频率，或切换为手动固定档位", en: "Adapt capture cadence to scroll speed automatically, or lock a manual tier" },
    opt_scroll_mode_auto => { zh: "自动调节", en: "Auto" },
    opt_scroll_mode_manual => { zh: "手动设置", en: "Manual" },

    pref_scroll_speed => { zh: "手动截取频率", en: "Manual Capture Rate" },
    pref_scroll_speed_desc => { zh: "手动模式下的三挡抓帧频率（选择后自动切换为手动模式）", en: "Three fixed capture rates for manual mode (selecting one switches to Manual)" },
    opt_scroll_speed_low => { zh: "低频 · 省电 (~4.5 fps)", en: "Low · Power Saver (~4.5 fps)" },
    opt_scroll_speed_standard => { zh: "标准 · 均衡 (~7 fps)", en: "Standard · Balanced (~7 fps)" },
    opt_scroll_speed_high => { zh: "高频 · 流畅 (~12.5 fps)", en: "High · Smooth (~12.5 fps)" },

    pref_scroll_quality => { zh: "长截屏质量", en: "Scrolling Capture Quality" },
    pref_scroll_quality_desc => { zh: "原图保持 1:1 清晰度（较大）；均衡 75%；省空间 50%", en: "Original keeps 1:1 sharpness; Balanced 75%; Compact 50%" },
    opt_scroll_quality_original => { zh: "原图", en: "Original" },
    opt_scroll_quality_balanced => { zh: "均衡", en: "Balanced" },
    opt_scroll_quality_compact => { zh: "省空间", en: "Compact" },

    pref_screenshot_format => { zh: "截图格式", en: "Screenshot Format" },
    pref_screenshot_format_desc => { zh: "保存到文件与拖拽导出使用的图片格式（复制到剪贴板始终为无损 PNG）", en: "Format for saved files and drag export (clipboard copy stays lossless PNG)" },
    opt_screenshot_png => { zh: "PNG", en: "PNG" },
    opt_screenshot_jpeg => { zh: "JPEG", en: "JPEG" },
    pref_jpeg_quality => { zh: "JPEG 清晰度", en: "JPEG Quality" },
    pref_jpeg_quality_desc => { zh: "仅在 JPEG 格式时生效，数值越高画质越清晰、体积越大", en: "Used only for JPEG; higher values improve clarity with larger files" },
    opt_jpeg_quality_default => { zh: "{}% · 默认", en: "{}% · Default" },
    capture_selection => { zh: "截屏选区", en: "Screenshot selection" },
    window_snap => { zh: "自动吸附窗口", en: "Snap to windows" },
    window_snap_desc => { zh: "悬停预选窗口，单击或按回车选中。拖动可自由框选。", en: "Hover to preview a window, click or press Enter to select it. Drag for a custom area." },
    pref_show_capture_cursor => { zh: "截屏显示鼠标指针", en: "Include Mouse Cursor" },
    pref_show_capture_cursor_desc => { zh: "截屏时包含系统鼠标指针（滚动长截图除外），可用快捷键快速切换", en: "Toggle the pointer with its shortcut. Scrolling captures always exclude it." },
    status_capture_cursor_on => { zh: "截屏鼠标指针：已开启", en: "Screenshot cursor: On" },
    status_capture_cursor_off => { zh: "截屏鼠标指针：已关闭", en: "Screenshot cursor: Off" },

    pref_save_dir => { zh: "截图保存目录", en: "Screenshot Save Folder" },
    pref_recording_dir => { zh: "录屏保存目录", en: "Recording Save Folder" },
    btn_choose => { zh: "选择…", en: "Choose…" },
    btn_open => { zh: "打开", en: "Open" },

    pref_rec_format => { zh: "默认录屏格式", en: "Default Recording Format" },
    pref_rec_format_desc => { zh: "菜单栏或全局快捷键直接触发录屏时使用", en: "Used when starting recording from menu bar or hotkey" },
    opt_rec_mp4 => { zh: "MP4 (H.264 硬件编码)", en: "MP4 (H.264 Hardware)" },
    opt_rec_gif => { zh: "GIF (动态图)", en: "GIF (Animated)" },

    pref_mp4_resolution => { zh: "MP4 分辨率", en: "MP4 Resolution" },
    pref_mp4_buffer => { zh: "按设置所在屏幕全屏估算，选区可能更小。仅计采集队列（4 字节/像素），不含编码器和系统额外内存。", en: "Full screen on this display. Crops may use less. Capture queue only (4 bytes/pixel), excluding encoder and system overhead." },
    pref_mp4_quality => { zh: "MP4 码率", en: "MP4 Bitrate" },
    pref_mp4_auto => { zh: "系统自动控制码率", en: "System rate control" },
    pref_mp4_codec => { zh: "MP4 编码器", en: "MP4 Codec" },
    pref_mp4_codec_desc => { zh: "HEVC 需要兼容的播放器", en: "HEVC requires a compatible player" },
    mp4_native => { zh: "原始", en: "Native" },
    mp4_auto => { zh: "自动", en: "Auto" },
    mp4_high => { zh: "高", en: "High" },
    mp4_medium => { zh: "中", en: "Medium" },
    mp4_low => { zh: "低", en: "Low" },
    pref_mp4_fps => { zh: "MP4 帧率", en: "MP4 Frame Rate" },
    pref_mp4_fps_desc => { zh: "ScreenCaptureKit 硬件录制帧率", en: "Target FPS for ScreenCaptureKit MP4 capture" },
    pref_gif_fps => { zh: "GIF 帧率", en: "GIF Frame Rate" },
    pref_gif_fps_desc => { zh: "流式调色板量化 GIF 采样帧率", en: "Target FPS for streaming quantized GIF export" },

    pref_sys_audio => { zh: "录制系统声音", en: "Capture System Audio" },
    pref_sys_audio_desc => { zh: "录制 MP4 时同时采集系统音频输出", en: "Include system audio output in MP4 recordings" },
    pref_mic_audio => { zh: "录制麦克风", en: "Capture Microphone" },
    pref_mic_audio_desc => { zh: "录制 MP4 时同时采集默认麦克风输入", en: "Include default microphone input in MP4 recordings" },
    pref_rec_copy_clipboard => { zh: "录制完成后复制到剪贴板", en: "Copy Recording to Clipboard" },
    pref_rec_copy_clipboard_desc => { zh: "停止录屏后将文件写入剪贴板，不重编码、不读入整段视频", en: "Copy the saved recording file to the clipboard when stopping without re-encoding" },
    opt_enabled => { zh: "开启", en: "Enabled" },
    opt_disabled => { zh: "关闭", en: "Disabled" },

    pref_log_level => { zh: "日志级别", en: "Log Level" },
    pref_log_level_desc => { zh: "仅记录所选级别及以上的 Schim 运行日志", en: "Record Schim diagnostics at or above this level" },
    opt_log_off => { zh: "关闭 (Off)", en: "Off" },
    opt_log_error => { zh: "仅错误 (Error)", en: "Error" },
    opt_log_warn => { zh: "警告及以上 (Warn)", en: "Warn" },
    opt_log_info => { zh: "常规信息 (Info)", en: "Info" },
    opt_log_debug => { zh: "调试详情 (Debug)", en: "Debug" },

    pref_log_file => { zh: "写入日志文件", en: "Write Log File" },
    pref_log_file_desc => { zh: "自动轮转保存至本地磁盘，便于排查问题", en: "Persist rotating schim.log on disk for diagnostics" },
    opt_log_file_on => { zh: "开启文件日志", en: "File + Memory" },
    opt_log_file_off => { zh: "仅内存缓冲", en: "Memory Only" },

    pref_log_max_kb => { zh: "单日志文件上限", en: "Max Log File Size" },
    pref_log_max_kb_desc => { zh: "超出上限后自动轮转为 schim.log.1 防止膨胀", en: "Rotates to schim.log.1 once exceeded" },
    pref_log_dir => { zh: "日志目录", en: "Log Directory" },

    btn_open_log => { zh: "打开日志", en: "Open Log" },
    btn_copy_logs => { zh: "复制", en: "Copy" },
    btn_clear_logs => { zh: "清除所有日志", en: "Clear All Logs" },
    btn_confirm_clear_logs => { zh: "确认清除", en: "Confirm Clear" },
    settings_status_logs_failed => { zh: "未能清除全部日志，请检查目录和权限", en: "Some logs could not be cleared. Check the directory and permissions." },
    btn_refresh_logs => { zh: "刷新", en: "Refresh" },
    log_usage => { zh: "日志占用 {}", en: "Log storage {}" },
    pref_log_retention => { zh: "日志保留时间", en: "Log Retention" },
    pref_log_retention_desc => { zh: "按最后修改时间清理过期文件，保留正在写入的日志", en: "Delete older files by modification time, keeping the active log" },
    log_one_day => { zh: "1 天", en: "1 day" },
    log_days => { zh: "{} 天", en: "{} days" },
    log_request_id => { zh: "请求编号", en: "Request ID" },
    log_all_requests => { zh: "全部请求", en: "All requests" },
    log_copy_all => { zh: "复制全部", en: "Copy All" },
    log_no_request => { zh: "此请求的记录已移出最近日志。选择“全部请求”查看其他记录。", en: "This request has left the recent log. Select All requests to see other entries." },
    logs_empty => { zh: "当前暂无日志记录", en: "No log entries recorded yet" },

    badge_restart_needed => { zh: "需重启", en: "Restart" },
    banner_restart_prompt => { zh: "部分启动项配置已更改并保存，重启 Schim 后生效", en: "Startup settings saved — restart Schim to apply" },
    btn_restart_now => { zh: "立即重启", en: "Restart Now" },

    // ── Capture overlay ─────────────────────────────────────────────────────
    picker_hint => { zh: "[{}] 复制  [Shift] {}", en: "[{}] Copy  [Shift] {}" },

    // ── Toolbar tooltips (`{}` is the button's shortcut) ────────────────────
    tip_tool_select => { zh: "选择", en: "Select" },
    tip_tool_rect => { zh: "矩形", en: "Rectangle" },
    tip_tool_ellipse => { zh: "椭圆", en: "Ellipse" },
    tip_tool_arrow => { zh: "箭头", en: "Arrow" },
    tip_tool_pen => { zh: "画笔", en: "Pen" },
    tip_tool_highlighter => { zh: "荧光笔", en: "Highlighter" },
    tip_tool_step => { zh: "序号", en: "Step Number" },
    tip_tool_mosaic => { zh: "马赛克", en: "Mosaic" },
    tip_tool_blur => { zh: "模糊", en: "Blur" },
    tip_tool_text => { zh: "文字", en: "Text" },
    tip_filter_mode_brush => { zh: "自由涂抹", en: "Freehand Brush" },
    tip_filter_mode_rect => { zh: "框选区域", en: "Box Select" },
    tip_stroke_decrease => { zh: "减小粗细（滚轮向下）", en: "Decrease Thickness (Scroll Down)" },
    tip_stroke_increase => { zh: "增大粗细（滚轮向上）", en: "Increase Thickness (Scroll Up)" },
    tip_stroke_indicator => { zh: "当前粗细（滚轮或点击 ± 调节）", en: "Thickness (Scroll or click ±)" },
    tip_undo => { zh: "撤销  {}", en: "Undo  {}" },
    tip_redo => { zh: "重做  {}", en: "Redo  {}" },
    tip_pin => { zh: "贴到屏幕  {}", en: "Pin to Screen  {}" },
    toolbar_copy => { zh: "复制", en: "Copy" },
    toolbar_done => { zh: "完成", en: "Done" },
    toolbar_more => { zh: "更多操作", en: "More actions" },
    tip_original_pixels => { zh: "{} · 读取未遮挡的原图", en: "{} · Reads the original, including masked areas" },
    tip_pin_unlock => { zh: "{} · 按 {} 解除穿透", en: "{} · Press {} to unlock" },
    tip_ocr => { zh: "识字 (OCR)  {}", en: "Live Text (OCR)  {}" },
    tip_translate => { zh: "翻译", en: "Translate" },
    tip_record_mp4 => { zh: "录制 MP4", en: "Record MP4" },
    tip_record_gif => { zh: "录制 GIF", en: "Record GIF" },
    tip_scroll_capture => { zh: "滚动长截图  {}", en: "Scrolling Capture  {}" },
    tip_save => { zh: "保存  {}", en: "Save  {}" },
    tip_save_as => { zh: "另存为…  {}", en: "Save As…  {}" },
    tip_save_as_no_key => { zh: "另存为…", en: "Save As…" },
    tip_confirm => { zh: "复制并退出  {}", en: "Copy and close  {}" },
    tip_cancel => { zh: "取消  {}", en: "Cancel  {}" },
    tip_copy => { zh: "复制  {}", en: "Copy  {}" },
    tip_done_editing => { zh: "完成编辑  {}", en: "Done Editing  {}" },
    tip_pin_edit => { zh: "编辑标注  {}", en: "Annotate  {}" },
    tip_pin_passthrough => { zh: "鼠标穿透  {}", en: "Click-Through  {}" },
    tip_pin_close => { zh: "关闭贴图  {}", en: "Close Pin  {}" },

    // ── Translation ─────────────────────────────────────────────────────────
    tr_original_notice => { zh: "识别会读取被遮挡的原文，云翻译会将文字发给所选服务", en: "OCR reads masked text too. Cloud translation sends it to the selected provider." },
    tr_recognizing => { zh: "识别中…", en: "Recognizing…" },
    tr_no_text => { zh: "未识别到文字，请重新框选", en: "No text found. Select again." },
    tr_translating => { zh: "翻译中…", en: "Translating…" },
    tr_show_translation => { zh: "显示译文", en: "Show translation" },
    tr_show_source => { zh: "显示原文", en: "Show original" },
    tr_lang_zh => { zh: "简体中文", en: "Simplified Chinese" },
    tr_lang_en => { zh: "英语", en: "English" },
    tr_lang_ja => { zh: "日语", en: "Japanese" },
    tr_lang_ko => { zh: "韩语", en: "Korean" },
    tr_lang_fr => { zh: "法语", en: "French" },
    tr_close => { zh: "关闭 ×", en: "Close ×" },
    tr_compare => { zh: "双语对照", en: "Compare" },
    tr_copy_source => { zh: "复制原文", en: "Copy original" },
    tr_copy_translation => { zh: "复制译文", en: "Copy translation" },
    tr_target => { zh: "目标语言", en: "Target language" },
    tr_title => { zh: "翻译", en: "Translation" },
    tr_apple => { zh: "Apple 离线", en: "Apple Offline" },
    tr_azure => { zh: "Azure", en: "Azure" },
    tr_openai => { zh: "OpenAI 兼容", en: "OpenAI-compatible" },
    tr_service => { zh: "翻译服务", en: "Translation service" },
    tr_sub => { zh: "设置截图和原地翻译使用的引擎与目标语言", en: "Choose an engine and language for screenshot translation" },
    tr_engine => { zh: "翻译引擎", en: "Engine" },
    tr_region => { zh: "服务区域", en: "Azure region" },
    tr_base_url => { zh: "服务地址", en: "Base URL" },
    tr_deepseek => { zh: "DeepSeek", en: "DeepSeek" },
    tr_kimi => { zh: "Kimi · Moonshot", en: "Kimi · Moonshot" },
    tr_openai_cloud => { zh: "OpenAI", en: "OpenAI" },
    tr_gemini => { zh: "Gemini", en: "Gemini" },
    tr_qwen => { zh: "通义千问 · 百炼", en: "Qwen · Model Studio" },
    tr_glm => { zh: "智谱 GLM", en: "Zhipu GLM" },
    tr_model_manual => { zh: "请手动输入模型 ID", en: "Enter the model ID manually" },
    tr_models_unavailable => { zh: "未取得模型列表，请手动输入模型 ID", en: "Model list unavailable. Enter a model ID manually." },
    tr_model => { zh: "模型", en: "Model" },
    tr_key => { zh: "API 密钥", en: "API key" },
    tr_privacy => { zh: "识别出的文字会发给所选服务，可能产生费用。密钥保存在系统凭据库中。", en: "Recognized text goes to the provider and may incur charges. Keys use the system credential store." },
    tr_windows_hint => { zh: "Windows 暂不支持 Apple 离线翻译，请选择 Azure 或 OpenAI 兼容服务。", en: "Apple Offline is unavailable on Windows. Choose Azure or an OpenAI-compatible service." },
    tr_local_hint => { zh: "在本机翻译。需要 macOS 26 或更高版本，请先在系统设置中下载原文和目标语言的语言包。", en: "Translation runs on device. Requires macOS 26 or later and both language packs downloaded in System Settings." },
    tr_sample_text => { zh: "你好，世界！", en: "Hello, world!" },
    tr_sample => { zh: "测试翻译", en: "Test translation" },
    tr_example => { zh: "测试只发送示例短句，使用当前页面的设置。", en: "The test sends only a sample sentence using these settings." },
    tr_copied => { zh: "已复制", en: "Copied" },
    tr_copy_error => { zh: "复制失败", en: "Copy failed" },
    tr_retry => { zh: "重试", en: "Retry" },
    tr_back => { zh: "返回", en: "Back" },
    tr_clear_failed => { zh: "无法清除系统密钥", en: "Could not clear the stored key" },
    credential_pending => { zh: "保存后移除凭据，撤销可保留", en: "Save to remove credentials or revert to keep them" },
    tr_cleared => { zh: "已清除凭据", en: "Credential cleared" },
    tr_saved => { zh: "已保存", en: "Saved" },
    tr_write_failed => { zh: "无法写入系统凭据库", en: "Could not write to the system credential store" },
    tr_save_failed => { zh: "配置保存失败", en: "Could not save settings" },
    tr_offline => { zh: "需 macOS 26+ 和已下载语言包，请切换 Azure / OpenAI", en: "Requires macOS 26+ and downloaded language packs. Switch to Azure or OpenAI." },
    tr_controls => { zh: "配置包含控制字符", en: "Settings contain control characters" },
    tr_url_invalid => { zh: "地址不能包含凭据、空格或参数", en: "URL cannot contain credentials, spaces or parameters" },
    storage_blocked => { zh: "配置读取或凭据迁移失败，原文件已保留。请检查权限后重新加载。", en: "Cannot load settings or secure credentials. Original file kept. Check access and reload." },
    storage_cleanup => { zh: "已保存，旧凭据清理失败。请检查系统凭据库。", en: "Saved, but an old entry remains. Check the system credential store." },
    storage_unavailable => { zh: "此平台尚无安全凭据库，无法保存密码或密钥。", en: "Secure storage unavailable on this platform. Credentials cannot be saved." },
    tr_credentials => { zh: "系统凭据不可用", en: "System credential store unavailable" },
    tr_bad => { zh: "翻译响应不完整或 ID 不匹配", en: "Incomplete response or mismatched IDs" },
    tr_missing_key => { zh: "请在设置页配置翻译密钥", en: "Set a translation key in Settings" },
    tr_missing_region => { zh: "请配置 Region", en: "Set the Azure region" },
    tr_endpoint => { zh: "请检查 Base URL 和 Model", en: "Check the base URL and model" },
    tr_network => { zh: "网络或代理错误，请检查连接", en: "Network or proxy error. Check your connection." },
    tr_cancelled => { zh: "已取消", en: "Cancelled" },
    tr_too_large => { zh: "翻译响应过大", en: "Translation response too large" },
    tr_rate => { zh: "额度不足或请求过快", en: "Quota exceeded or too many requests" },
    tr_auth => { zh: "请检查密钥和区域", en: "Check your key and region" },
    tr_request => { zh: "请检查服务地址、模型或请求长度", en: "Check the URL, model or request length" },
    tr_timeout => { zh: "离线翻译超时", en: "Offline translation timed out" },
    tr_failed => { zh: "离线翻译失败", en: "Offline translation failed" },
    tr_language => { zh: "语种无法识别或不支持", en: "Unrecognized or unsupported language" },
    tr_pack => { zh: "未安装语言包，请在系统设置中下载", en: "Download the missing language pack in System Settings" },

    // ── Pin window ──────────────────────────────────────────────────────────
    quick_ocr_busy => { zh: "正在识别文字… · Esc 取消", en: "Recognizing text… · Esc to cancel" },
    quick_ocr_empty => { zh: "未识别到文字 · 请重新框选 · Esc 退出", en: "No text found · Select again · Esc to exit" },
    quick_ocr_failed => { zh: "文字识别失败 · 请重新框选 · Esc 退出", en: "OCR failed · Select again · Esc to exit" },
    quick_ocr_copy_failed => { zh: "复制文字失败 · 请重新框选 · Esc 退出", en: "Copy failed · Select again · Esc to exit" },
    ocr_hint_empty => { zh: "未识别到文字 · Esc 退出识字", en: "No text found · Esc to exit" },
    ocr_hint_live => { zh: "识别原图，含遮挡处 · 拖选后自动复制 · Esc 退出", en: "OCR reads masked text too · Drag to copy · Esc to exit" },

    // ── Recording HUD ───────────────────────────────────────────────────────
    hud_stop => { zh: "停止", en: "Stop" },
    hud_pause => { zh: "暂停", en: "Pause" },
    hud_resume => { zh: "继续", en: "Resume" },
    hud_rec_saved => { zh: "已保存 · {}", en: "Saved · {}" },
    hud_rec_saved_copied => { zh: "已保存并复制 · {}", en: "Saved & copied · {}" },
    hud_rec_copied => { zh: "已复制 · {}", en: "Copied · {}" },
    hud_rec_copy_failed => { zh: "已保存 · 复制失败 · {}", en: "Saved · Copy failed · {}" },
    hud_rec_copy_skipped => { zh: "已保存 · 已跳过复制 · {}", en: "Saved · Copy skipped · {}" },
    hud_rec_copy => { zh: "复制", en: "Copy" },
    hud_rec_open => { zh: "打开", en: "Open" },

    // ── Scrolling / Long Screenshot HUD ─────────────────────────────────────
    scroll_hud_title => { zh: "长截图", en: "Scrolling capture" },
    scroll_hud_status => { zh: "{}×{} px · {} 帧", en: "{}×{} px · {} frames" },
    scroll_hud_hint => { zh: "请向下滚动选区内容…", en: "Scroll down inside frame…" },
    scroll_hud_limit => { zh: "已达长截图上限，请保存或复制", en: "Limit reached — save or copy" },
    scroll_hud_interrupted => { zh: "长截图采集中断，请重试", en: "Capture interrupted — retry" },
    scroll_hud_nomatch => { zh: "滚动过快，请慢一点", en: "Too fast — scroll slower" },
    scroll_hud_save => { zh: "保存", en: "Save" },
    scroll_hud_save_as => { zh: "另存为…", en: "Save As…" },
    scroll_hud_pin => { zh: "钉住", en: "Pin" },
    scroll_hud_copy => { zh: "复制", en: "Copy" },
    scroll_hud_cancel => { zh: "取消", en: "Cancel" },

    // ── Capture output status feedback ──────────────────────────────────────
    capture_status_saved => { zh: "已保存至 {}", en: "Saved to {}" },
    capture_status_save_failed => { zh: "保存失败：{}", en: "Save failed: {}" },

    // ── Auto-save settings & cleanup dialogs ────────────────────────────────
    sec_auto_save => { zh: "自动保存", en: "Auto-Save" },
    pref_auto_save_enabled => { zh: "开启自动保存", en: "Auto-Save Screenshots" },
    pref_auto_save_enabled_desc => { zh: "截屏完成后自动保存到下方目录，原有手动保存与复制行为不变", en: "Automatically save screenshots to the folder below; keeps manual save and copy" },
    pref_auto_save_dir => { zh: "自动保存目录", en: "Auto-Save Folder" },
    pref_auto_save_retention => { zh: "最大保存时间", en: "Max Retention" },
    pref_auto_save_retention_desc => { zh: "仅清理 Schim 自动保存的文件；调短时长时会先弹窗确认再删除超期文件", en: "Only prunes Schim auto-saved files; shortening asks before deleting older ones" },
    opt_retention_1d => { zh: "1 天", en: "1d" },
    opt_retention_7d => { zh: "7 天", en: "7d" },
    opt_retention_30d => { zh: "30 天", en: "30d" },
    opt_retention_forever => { zh: "永久", en: "Forever" },
    pref_auto_save_cleanup_mode => { zh: "过期清理方式", en: "Cleanup Mode" },
    pref_auto_save_cleanup_mode_desc => { zh: "自动模式在启动与保存后定时清理超期文件；仅手动模式不会后台删除", en: "Auto prunes expired files on launch and periodically after saves; Manual never auto-deletes" },
    opt_cleanup_auto => { zh: "自动清理", en: "Auto" },
    opt_cleanup_manual => { zh: "仅手动", en: "Manual" },
    pref_auto_save_cleanup_actions => { zh: "清理自动保存文件", en: "Clean Up Auto-Saves" },
    auto_save_summary_empty => { zh: "当前目录暂无自动保存文件", en: "No auto-saved files in folder" },
    auto_save_summary_clean => { zh: "共 {} 个文件 · {}", en: "{} files · {}" },
    auto_save_summary_with_expired => { zh: "共 {} 个文件 · {}（其中 {} 个已超期）", en: "{} files · {} ({} expired)" },
    auto_save_summary_error => { zh: "无法读取自动保存目录，请检查路径或权限", en: "Cannot read auto-save folder — check path or permissions" },
    btn_clean_expired => { zh: "清理过期", en: "Clean Expired" },
    btn_clean_all => { zh: "清空全部", en: "Clear All" },
    btn_confirm_delete => { zh: "确认删除", en: "Delete" },
    auto_save_confirm_shorten_title => { zh: "清理超期的自动保存文件", en: "Delete Expired Auto-Saves" },
    auto_save_confirm_shorten_detail => { zh: "将最大保存时间缩短为 {} 后，检测到 {} 个已超出时长的自动保存文件（共 {}）。确认后将应用新时长并永久删除这些文件：\n{}\n取消将恢复原保留时长，不删除任何文件。", en: "Shortening max retention to {} affects {} expired auto-saved file(s) ({}). Confirm to apply the new retention and permanently delete them:\n{}\nCancelling restores the previous retention without deleting any files." },
    auto_save_confirm_expired_title => { zh: "清理超期的自动保存文件", en: "Delete Expired Auto-Saves" },
    auto_save_confirm_expired_detail => { zh: "将永久删除 {} 个超出保存时间（{}）的自动保存文件（共 {}），不会影响手动保存或其他文件。\n{}\n此操作无法撤销。", en: "Permanently delete {} auto-saved file(s) older than {} ({}). Manual saves and other files are untouched.\n{}\nThis cannot be undone." },
    auto_save_confirm_all_title => { zh: "清空全部自动保存文件", en: "Clear All Auto-Saves" },
    auto_save_confirm_all_detail => { zh: "将永久删除当前目录中全部 {} 个 Schim 自动保存文件（共 {}），不会影响手动保存或其他文件。\n{}\n此操作无法撤销。", en: "Permanently delete all {} Schim auto-saved file(s) ({}) in this folder. Manual saves and other files are untouched.\n{}\nThis cannot be undone." },
    auto_save_confirm_more_files => { zh: "… 等共 {} 个文件", en: "… and {} more file(s)" },
    auto_save_dir_invalid => { zh: "所选目录无效或无写入权限（{}），已保留原目录", en: "Selected folder is invalid or not writable ({}); kept previous folder" },
    auto_save_dir_same_as_save => { zh: "已更新自动保存目录为 {}（与截图保存目录相同，手动保存不会重复写入）", en: "Auto-save folder set to {} (same as screenshot folder; manual saves won't duplicate)" },
    auto_save_status_no_expired => { zh: "当前没有超出保存时间的自动保存文件", en: "No expired auto-saved files to clean" },
    auto_save_status_no_files => { zh: "当前目录没有可清理的自动保存文件", en: "No auto-saved files to clean" },
    auto_save_status_kept_old => { zh: "已取消缩短保留时间，已恢复为 {}，未删除任何文件", en: "Cancelled shortening retention; restored {} with no files deleted" },
    auto_save_status_cleaned => { zh: "已清理 {} 个自动保存文件（释放 {}）", en: "Cleaned {} auto-saved file(s) (freed {})" },
    auto_save_status_cleaned_partial => { zh: "已清理 {} 个文件（释放 {}），另有 {} 个删除失败，请检查权限", en: "Cleaned {} file(s) (freed {}), {} failed — check permissions" },
    auto_save_status_scan_failed => { zh: "无法检查自动保存目录：{}，请检查路径与权限", en: "Couldn't scan auto-save folder: {}. Check path and permissions" },
    settings_status_open_dir_failed => { zh: "无法打开目录（{}）：{}", en: "Couldn't open folder ({}): {}" },
    auto_save_alert_title => { zh: "自动保存提示", en: "Auto-Save Notice" },
    auto_save_fallback_notice => { zh: "自动保存目录 {} 不可用（{}），已安全回退保存到 {}", en: "Auto-save folder {} was unavailable ({}); saved to fallback folder {}" },
    auto_save_failed_notice => { zh: "自动保存截图失败（{}）：{}", en: "Auto-save failed ({}): {}" },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_follows_first_supported_system_language() {
        assert_eq!(
            Language::Auto.resolve(&["zh-Hans-CN", "en-US"]),
            Locale::ZhHans
        );
        assert_eq!(Language::Auto.resolve(&["en-GB", "zh-Hans"]), Locale::En);
        assert_eq!(
            Language::Auto.resolve(&["ja-JP", "zh-Hant-TW"]),
            Locale::ZhHans
        );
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
        assert_eq!(
            fill("“{}” set to {}", &[&"Capture", &"⇧⌘A"]),
            "“Capture” set to ⇧⌘A"
        );
        assert_eq!(fill("no args", &[]), "no args");
        assert_eq!(fill("{} and {}", &[&1]), "1 and ");
    }

    #[test]
    fn catalogs_have_matching_placeholders_and_no_blanks() {
        let zh = Locale::ZhHans.strings().entries();
        let en = Locale::En.strings().entries();
        assert_eq!(zh.len(), en.len());
        for ((key, zh_text), (_, en_text)) in zh.iter().zip(en.iter()) {
            assert!(
                !zh_text.is_empty() && !en_text.is_empty(),
                "blank string for {key}"
            );
            assert_eq!(
                zh_text.matches("{}").count(),
                en_text.matches("{}").count(),
                "placeholder count differs for {key}"
            );
        }
    }

    #[test]
    fn translation_keys_are_complete_in_both_locales() {
        let required = [
            "tr_recognizing",
            "tr_no_text",
            "tr_translating",
            "tr_show_translation",
            "tr_show_source",
            "tr_lang_zh",
            "tr_lang_en",
            "tr_lang_ja",
            "tr_lang_ko",
            "tr_lang_fr",
            "tr_close",
            "tr_compare",
            "tr_copy_source",
            "tr_copy_translation",
            "tr_target",
            "tr_title",
            "tr_apple",
            "tr_azure",
            "tr_openai",
            "tr_engine",
            "tr_region",
            "tr_base_url",
            "tr_model",
            "tr_key",
            "tr_privacy",
            "tr_clear_failed",
            "tr_cleared",
            "tr_saved",
            "tr_write_failed",
            "tr_save_failed",
            "tr_offline",
            "tr_controls",
            "tr_url_invalid",
            "tr_credentials",
            "tr_bad",
            "tr_missing_key",
            "tr_missing_region",
            "tr_endpoint",
            "tr_network",
            "tr_cancelled",
            "tr_too_large",
            "tr_rate",
            "tr_auth",
            "tr_request",
            "tr_timeout",
            "tr_failed",
            "tr_language",
            "tr_pack",
        ];
        let zh_entries = Locale::ZhHans.strings().entries();
        let en_entries = Locale::En.strings().entries();
        for key in required {
            let zh_text = zh_entries
                .iter()
                .find_map(|(k, text)| (*k == key).then_some(*text))
                .unwrap_or_else(|| panic!("missing zh key {key}"));
            let en_text = en_entries
                .iter()
                .find_map(|(k, text)| (*k == key).then_some(*text))
                .unwrap_or_else(|| panic!("missing en key {key}"));
            assert!(
                !zh_text.is_empty() && !en_text.is_empty(),
                "blank translation string for {key}"
            );
            assert_eq!(
                zh_text.matches("{}").count(),
                en_text.matches("{}").count(),
                "placeholder count differs for {key}"
            );
        }
        let zh = Locale::ZhHans.strings();
        let en = Locale::En.strings();
        assert_eq!(zh.slot_global_translate, "原地翻译");
        assert_eq!(en.slot_global_translate, "Translate in place");
        assert_eq!(zh.tip_translate, "翻译");
        assert_eq!(en.tip_translate, "Translate");
        assert_eq!(zh.tr_engine, "翻译引擎");
        assert_eq!(en.tr_engine, "Engine");
    }

    #[test]
    fn language_serializes_as_config_tags() {
        #[derive(Serialize, Deserialize)]
        struct Wrap {
            language: Language,
        }
        let parsed: Wrap = toml::from_str("language = \"zh-Hans\"").unwrap();
        assert_eq!(parsed.language, Language::ZhHans);
        let out = toml::to_string(&Wrap {
            language: Language::Auto,
        })
        .unwrap();
        assert_eq!(out.trim(), "language = \"auto\"");
    }

    #[test]
    fn manual_windows_update_prompts_are_bilingual() {
        let zh = Locale::ZhHans.strings();
        let en = Locale::En.strings();
        assert_eq!(
            zh.pref_update_idle_desc,
            "检查 GitHub Releases 获取最新版本"
        );
        assert_eq!(
            en.pref_update_idle_desc,
            "Check GitHub Releases for the latest version"
        );
        assert!(!zh.pref_update_idle_desc.contains("自动安装"));
        assert!(!en.pref_update_idle_desc.contains("install"));

        let zh_manual = fill(zh.pref_update_manual_desc, &[&"1.2.3"]);
        let en_manual = fill(en.pref_update_manual_desc, &[&"1.2.3"]);
        assert!(zh_manual.contains("1.2.3") && zh_manual.contains("未签名"));
        assert!(zh_manual.contains("-setup.exe") && zh_manual.contains(".zip"));
        assert!(en_manual.contains("1.2.3") && en_manual.contains("unsigned"));
        assert!(en_manual.contains("-setup.exe") && en_manual.contains(".zip"));

        for text in [zh.pref_update_manual_verify, en.pref_update_manual_verify] {
            assert!(text.contains("Get-FileHash -Algorithm SHA256 -LiteralPath"));
            assert!(text.contains("SHA256SUMS.txt"));
            assert!(!text.is_empty());
        }
        for text in [zh.pref_update_manual_no_sums, en.pref_update_manual_no_sums] {
            assert!(text.contains("SHA256SUMS.txt"));
            assert!(!text.is_empty());
        }
        for text in [
            zh.pref_update_manual_no_assets,
            en.pref_update_manual_no_assets,
        ] {
            assert!(text.contains("-setup.exe") && text.contains(".zip"));
            assert!(!text.is_empty());
        }
        assert!(!zh.pref_update_manual_no_arch.is_empty());
        assert!(!en.pref_update_manual_no_arch.is_empty());
        assert!(!zh.pref_update_manual_pkg_setup.is_empty());
        assert!(!en.pref_update_manual_pkg_setup.is_empty());
        assert!(!zh.pref_update_manual_pkg_zip.is_empty());
        assert!(!en.pref_update_manual_pkg_zip.is_empty());
        assert!(fill(zh.update_status_manual_available, &[&"1.2.3"]).contains("1.2.3"));
        assert!(fill(en.update_status_manual_available, &[&"1.2.3"]).contains("1.2.3"));
        assert!(!zh.update_err_manual_only.is_empty());
        assert!(!en.update_err_manual_only.is_empty());
        let url = "https://github.com/JeanAulis/Schim/releases";
        assert!(fill(zh.update_err_open_browser_failed, &[&url]).contains(url));
        assert!(fill(en.update_err_open_browser_failed, &[&url]).contains(url));
    }
}
