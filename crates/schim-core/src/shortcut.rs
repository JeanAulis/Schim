//! Customizable global and local keyboard shortcut model, parser, formatter, and validator.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Modifier keys for a keyboard shortcut binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ShortcutModifiers {
    pub cmd: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

impl ShortcutModifiers {
    pub const NONE: Self = Self {
        cmd: false,
        ctrl: false,
        alt: false,
        shift: false,
    };

    pub const CMD: Self = Self {
        cmd: true,
        ctrl: false,
        alt: false,
        shift: false,
    };

    pub const CMD_SHIFT: Self = Self {
        cmd: true,
        ctrl: false,
        alt: false,
        shift: true,
    };

    pub fn has_primary_modifier(self) -> bool {
        self.cmd || self.ctrl || self.alt
    }

    pub fn is_empty(self) -> bool {
        !self.cmd && !self.ctrl && !self.alt && !self.shift
    }
}

/// Mouse gesture usable in place of a key in a [`HotkeyBinding`].
///
/// Capture actions accept gestures in place of keys. Pin actions keep the keyboard
/// binding and can also be triggered by gestures in the current pin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MouseGesture {
    /// Pressing the middle button (scroll wheel) once.
    MiddleClick,
    DoubleMiddleClick,
    /// Two left presses within the double-click interval and distance tolerance.
    DoubleLeftClick,
    /// Two right presses within the double-click interval and distance tolerance.
    DoubleRightClick,
}

impl MouseGesture {
    pub const ALL: [Self; 4] = [
        Self::MiddleClick,
        Self::DoubleMiddleClick,
        Self::DoubleLeftClick,
        Self::DoubleRightClick,
    ];

    /// Canonical token written to `config.toml`.
    pub const fn config_token(self) -> &'static str {
        match self {
            Self::DoubleMiddleClick => "DoubleClickMiddle",
            Self::MiddleClick => "MouseMiddle",
            Self::DoubleLeftClick => "DoubleClickLeft",
            Self::DoubleRightClick => "DoubleClickRight",
        }
    }

    /// Parses a lowercase token; accepts the canonical form plus a few readable aliases.
    fn from_lower_token(lower: &str) -> Option<Self> {
        match lower {
            "doubleclickmiddle" | "middledoubleclick" => Some(Self::DoubleMiddleClick),
            "mousemiddle" | "middleclick" | "middle" => Some(Self::MiddleClick),
            "doubleclickleft" | "leftdoubleclick" | "doubleclick" => Some(Self::DoubleLeftClick),
            "doubleclickright" | "rightdoubleclick" => Some(Self::DoubleRightClick),
            _ => None,
        }
    }

    /// Localised, human-readable gesture name.
    pub fn label(self) -> &'static str {
        let t = crate::i18n::t();
        match self {
            Self::DoubleMiddleClick => t.mouse_double_middle_click,
            Self::MiddleClick => t.mouse_middle_click,
            Self::DoubleLeftClick => t.mouse_double_left_click,
            Self::DoubleRightClick => t.mouse_double_right_click,
        }
    }
}

/// Primary non-modifier key in a shortcut binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShortcutKey {
    /// Uppercase ASCII letter (`A..=Z`), digit (`0..=9`), or standard ANSI punctuation.
    Char(char),
    /// Function key `F1..=F12`.
    F(u8),
    Space,
    Tab,
    /// Return / keypad Enter.
    Enter,
    Escape,
    /// A mouse gesture instead of a key.
    Mouse(MouseGesture),
}

impl ShortcutKey {
    pub const fn is_mouse(self) -> bool {
        matches!(self, Self::Mouse(_))
    }

    fn is_supported_char(ch: char) -> bool {
        ch.is_ascii_uppercase()
            || ch.is_ascii_digit()
            || matches!(
                ch,
                '-' | '=' | '[' | ']' | '\\' | ';' | '\'' | ',' | '.' | '/' | '`'
            )
    }
}

impl fmt::Display for ShortcutKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Char(c) => write!(f, "{c}"),
            Self::F(n) => write!(f, "F{n}"),
            Self::Space => f.write_str("Space"),
            Self::Tab => f.write_str("Tab"),
            Self::Enter => f.write_str("Enter"),
            Self::Escape => f.write_str("Escape"),
            Self::Mouse(g) => f.write_str(g.config_token()),
        }
    }
}

/// Complete keyboard shortcut binding (modifiers + key).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HotkeyBinding {
    pub modifiers: ShortcutModifiers,
    pub key: ShortcutKey,
}

impl HotkeyBinding {
    pub const fn new(modifiers: ShortcutModifiers, key: ShortcutKey) -> Self {
        Self { modifiers, key }
    }

    pub const fn key_only(key: ShortcutKey) -> Self {
        Self {
            modifiers: ShortcutModifiers::NONE,
            key,
        }
    }

    pub const fn mouse(modifiers: ShortcutModifiers, gesture: MouseGesture) -> Self {
        Self {
            modifiers,
            key: ShortcutKey::Mouse(gesture),
        }
    }

    /// The mouse gesture this binding uses, if it is not a keyboard binding.
    pub const fn mouse_gesture(&self) -> Option<MouseGesture> {
        match self.key {
            ShortcutKey::Mouse(g) => Some(g),
            _ => None,
        }
    }

    /// Formats using macOS Apple symbols (`⌃⌥⇧⌘A`, `F1`, `T`, `↩`, `⌘ 中键单击`).
    pub fn display_macos(&self) -> String {
        let mut out = String::new();
        if self.modifiers.ctrl {
            out.push('⌃');
        }
        if self.modifiers.alt {
            out.push('⌥');
        }
        if self.modifiers.shift {
            out.push('⇧');
        }
        if self.modifiers.cmd {
            out.push('⌘');
        }
        match self.key {
            ShortcutKey::Char(c) => out.push(c),
            ShortcutKey::F(n) => {
                out.push('F');
                out.push_str(&n.to_string());
            }
            ShortcutKey::Space => out.push_str("Space"),
            ShortcutKey::Tab => out.push_str("Tab"),
            ShortcutKey::Enter => out.push('↩'),
            ShortcutKey::Escape => out.push_str("Esc"),
            ShortcutKey::Mouse(g) => {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(g.label());
            }
        }
        out
    }

    /// Formats using Windows-style labels (`Ctrl+Shift+A`, `Win+S`, `Ctrl+Middle Click`).
    pub fn display_windows(&self) -> String {
        let mut parts: Vec<String> = Vec::with_capacity(5);
        if self.modifiers.cmd {
            parts.push("Win".into());
        }
        if self.modifiers.ctrl {
            parts.push("Ctrl".into());
        }
        if self.modifiers.alt {
            parts.push("Alt".into());
        }
        if self.modifiers.shift {
            parts.push("Shift".into());
        }
        let key = match self.key {
            ShortcutKey::Escape => "Esc".to_string(),
            ShortcutKey::Mouse(g) => g.label().to_string(),
            other => other.to_string(),
        };
        parts.push(key);
        parts.join("+")
    }

    pub fn display_platform(&self) -> String {
        if cfg!(windows) {
            self.display_windows()
        } else {
            self.display_macos()
        }
    }

    /// Global OS hotkeys must carry `Cmd`/`Ctrl`/`Alt` or be a function key (`F1..=F12`)
    /// so normal typing isn't hijacked system-wide. Mouse gestures can never be global.
    pub fn is_valid_global(&self) -> bool {
        !self.key.is_mouse()
            && (self.modifiers.has_primary_modifier() || matches!(self.key, ShortcutKey::F(1..=12)))
    }

    /// Built-in bindings a local slot can't take: `⌘C` (copy) and `⌘Z` / `⌘⇧Z` (undo /
    /// redo) are fixed everywhere; `⌘S` (pin windows save with it) and plain `Esc` (backs out
    /// of modes, then closes) are fixed except for the capture slot that owns them by default.
    fn is_reserved_for(&self, slot: ShortcutSlot) -> bool {
        let m = self.modifiers;
        let primary = (m.cmd && !m.ctrl) || (cfg!(windows) && m.ctrl && !m.cmd);
        if m.alt {
            return false;
        }
        match (primary, m.shift, self.key) {
            (true, false, ShortcutKey::Char('C' | 'Z')) | (true, true, ShortcutKey::Char('Z')) => {
                true
            }
            (true, false, ShortcutKey::Char('S')) => slot != ShortcutSlot::CaptureSave,
            (false, false, ShortcutKey::Escape) if !m.cmd && !m.ctrl => {
                slot != ShortcutSlot::CaptureCancel
            }
            _ => false,
        }
    }
}

impl fmt::Display for HotkeyBinding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts: Vec<String> = Vec::with_capacity(5);
        if self.modifiers.cmd {
            parts.push("Cmd".into());
        }
        if self.modifiers.ctrl {
            parts.push("Ctrl".into());
        }
        if self.modifiers.alt {
            parts.push("Alt".into());
        }
        if self.modifiers.shift {
            parts.push("Shift".into());
        }
        parts.push(self.key.to_string());
        f.write_str(&parts.join("+"))
    }
}

impl FromStr for HotkeyBinding {
    type Err = ShortcutError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(ShortcutError::ParseError("empty shortcut string".into()));
        }

        // Also support compact Apple-symbol strings such as "⌃⌥⇧⌘A" if written manually.
        let mut mods = ShortcutModifiers::default();
        let mut rest = String::new();
        if !trimmed.contains('+') && trimmed.chars().any(|c| matches!(c, '⌘' | '⌃' | '⌥' | '⇧'))
        {
            for ch in trimmed.chars() {
                match ch {
                    '⌘' => mods.cmd = true,
                    '⌃' => mods.ctrl = true,
                    '⌥' => mods.alt = true,
                    '⇧' => mods.shift = true,
                    other => rest.push(other),
                }
            }
        } else {
            rest = trimmed.to_string();
        }

        let tokens: Vec<&str> = if rest.contains('+') {
            rest.split('+').map(str::trim).collect()
        } else {
            vec![rest.trim()]
        };

        let mut key: Option<ShortcutKey> = None;
        let named_key = |lower: &str| -> Option<ShortcutKey> {
            match lower {
                "space" => Some(ShortcutKey::Space),
                "tab" => Some(ShortcutKey::Tab),
                "enter" | "return" | "↩" => Some(ShortcutKey::Enter),
                "escape" | "esc" | "⎋" => Some(ShortcutKey::Escape),
                _ => MouseGesture::from_lower_token(lower).map(ShortcutKey::Mouse),
            }
        };
        for token in tokens {
            if token.is_empty() {
                return Err(ShortcutError::ParseError(format!(
                    "invalid empty token in shortcut {raw:?}"
                )));
            }
            let lower = token.to_ascii_lowercase();
            if let Some(named) = named_key(&lower) {
                if key.replace(named).is_some() {
                    return Err(ShortcutError::ParseError(format!(
                        "multiple keys in shortcut {raw:?}"
                    )));
                }
                continue;
            }
            match lower.as_str() {
                "cmd" | "command" | "win" | "super" | "meta" | "⌘" => mods.cmd = true,
                "ctrl" | "control" | "⌃" => mods.ctrl = true,
                "alt" | "opt" | "option" | "⌥" => mods.alt = true,
                "shift" | "⇧" => mods.shift = true,
                _ if lower.starts_with('f') && lower.len() >= 2 => {
                    let num: u8 = lower[1..].parse().map_err(|_| {
                        ShortcutError::ParseError(format!("unknown key token {token:?}"))
                    })?;
                    if !(1..=12).contains(&num) {
                        return Err(ShortcutError::ParseError(format!(
                            "function key out of F1..=F12 range: {token:?}"
                        )));
                    }
                    if key.replace(ShortcutKey::F(num)).is_some() {
                        return Err(ShortcutError::ParseError(format!(
                            "multiple keys in shortcut {raw:?}"
                        )));
                    }
                }
                _ => {
                    let mut chars = token.chars();
                    let ch = chars.next().ok_or_else(|| {
                        ShortcutError::ParseError(format!("empty key token in {raw:?}"))
                    })?;
                    if chars.next().is_some() {
                        return Err(ShortcutError::ParseError(format!(
                            "unknown key token {token:?}"
                        )));
                    }
                    let upper = ch.to_ascii_uppercase();
                    if !ShortcutKey::is_supported_char(upper) {
                        return Err(ShortcutError::ParseError(format!(
                            "unsupported key {ch:?} in {raw:?}"
                        )));
                    }
                    if key.replace(ShortcutKey::Char(upper)).is_some() {
                        return Err(ShortcutError::ParseError(format!(
                            "multiple keys in shortcut {raw:?}"
                        )));
                    }
                }
            }
        }

        let key = key.ok_or_else(|| {
            ShortcutError::ParseError(format!("missing non-modifier key in {raw:?}"))
        })?;
        Ok(Self {
            modifiers: mods,
            key,
        })
    }
}

impl Serialize for HotkeyBinding {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for HotkeyBinding {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

/// Identifies each user-customizable shortcut action slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShortcutSlot {
    GlobalCapture,
    GlobalOcr,
    GlobalTranslate,
    GlobalRecord,
    GlobalClosePins,
    GlobalUnlockPins,
    GlobalToggleCursor,
    LocalPin,
    LocalClosePin,
    LocalEditPin,
    LocalOcr,
    LocalPassthrough,
    LocalCopyColor,
    /// After capture: copy the selection to the clipboard and close.
    CaptureCopy,
    /// After capture: save the selection as PNG and close.
    CaptureSave,
    /// After capture: hand the selection off to scrolling ("long") screenshot mode.
    CaptureScroll,
    CaptureEdit,
    /// After capture: discard and close the overlay.
    CaptureCancel,
}

impl ShortcutSlot {
    pub const ALL: [Self; 18] = [
        Self::GlobalCapture,
        Self::GlobalOcr,
        Self::GlobalTranslate,
        Self::GlobalRecord,
        Self::GlobalClosePins,
        Self::GlobalUnlockPins,
        Self::GlobalToggleCursor,
        Self::CaptureCopy,
        Self::CaptureSave,
        Self::LocalPin,
        Self::LocalOcr,
        Self::CaptureScroll,
        Self::CaptureEdit,
        Self::CaptureCancel,
        Self::LocalClosePin,
        Self::LocalEditPin,
        Self::LocalPassthrough,
        Self::LocalCopyColor,
    ];

    pub const GLOBAL_SLOTS: [Self; 7] = [
        Self::GlobalCapture,
        Self::GlobalOcr,
        Self::GlobalTranslate,
        Self::GlobalRecord,
        Self::GlobalClosePins,
        Self::GlobalUnlockPins,
        Self::GlobalToggleCursor,
    ];

    /// Every in-app (non-global) slot; one binding may be used by only one of them.
    pub const LOCAL_SLOTS: [Self; 11] = [
        Self::CaptureCopy,
        Self::CaptureSave,
        Self::LocalPin,
        Self::LocalOcr,
        Self::CaptureScroll,
        Self::CaptureEdit,
        Self::CaptureCancel,
        Self::LocalClosePin,
        Self::LocalEditPin,
        Self::LocalPassthrough,
        Self::LocalCopyColor,
    ];

    /// Actions available once a capture selection is confirmed; these also accept mouse
    /// gestures. Listed in the order the Settings window shows them.
    pub const CAPTURE_ACTION_SLOTS: [Self; 7] = [
        Self::CaptureCopy,
        Self::CaptureSave,
        Self::LocalPin,
        Self::LocalOcr,
        Self::CaptureScroll,
        Self::CaptureEdit,
        Self::CaptureCancel,
    ];

    pub fn is_global(self) -> bool {
        matches!(
            self,
            Self::GlobalCapture
                | Self::GlobalOcr
                | Self::GlobalTranslate
                | Self::GlobalRecord
                | Self::GlobalClosePins
                | Self::GlobalUnlockPins
                | Self::GlobalToggleCursor
        )
    }

    pub const PIN_ACTIONS: [Self; 3] = [
        Self::LocalClosePin,
        Self::LocalEditPin,
        Self::LocalPassthrough,
    ];

    pub fn is_pin_action(self) -> bool {
        Self::PIN_ACTIONS.contains(&self)
    }

    pub fn accepts_mouse(self) -> bool {
        self.is_pin_action() || Self::CAPTURE_ACTION_SLOTS.contains(&self)
    }

    /// Localised, human-readable name of the action bound to this slot.
    pub fn label(self) -> &'static str {
        self.localized_label(crate::i18n::t())
    }

    /// Search can match both catalogs without changing the process-wide locale.
    pub fn localized_label(self, t: &crate::i18n::Strings) -> &'static str {
        match self {
            Self::GlobalCapture => t.slot_global_capture,
            Self::GlobalOcr => t.slot_global_ocr,
            Self::GlobalTranslate => t.slot_global_translate,
            Self::GlobalRecord => t.slot_global_record,
            Self::GlobalClosePins => t.tray_close_pins,
            Self::GlobalUnlockPins => t.slot_global_unlock_pins,
            Self::GlobalToggleCursor => t.slot_global_toggle_cursor,
            Self::LocalPin => t.slot_local_pin,
            Self::LocalClosePin => t.slot_local_close_pin,
            Self::LocalEditPin => t.slot_local_edit_pin,
            Self::LocalOcr => t.slot_local_ocr,
            Self::LocalPassthrough => t.slot_local_passthrough,
            Self::LocalCopyColor => t.slot_local_copy_color,
            Self::CaptureCopy => t.slot_capture_copy,
            Self::CaptureSave => t.slot_capture_save,
            Self::CaptureScroll => t.slot_capture_scroll,
            Self::CaptureEdit => t.capture_edit,
            Self::CaptureCancel => t.slot_capture_cancel,
        }
    }
}

/// Shortcut validation failure; `Display` renders it in the active UI language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShortcutError {
    ParseError(String),
    GlobalRequiresModifier,
    ReservedKey,
    MouseNotSupported,
    Conflict { existing: ShortcutSlot },
}

impl fmt::Display for ShortcutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let t = crate::i18n::t();
        match self {
            Self::ParseError(raw) => f.write_str(&crate::i18n::fill(t.err_shortcut_parse, &[raw])),
            Self::GlobalRequiresModifier => f.write_str(t.err_shortcut_needs_modifier),
            Self::ReservedKey => f.write_str(t.err_shortcut_reserved),
            Self::MouseNotSupported => f.write_str(t.err_shortcut_mouse_unsupported),
            Self::Conflict { existing } => f.write_str(&crate::i18n::fill(
                t.err_shortcut_conflict,
                &[&existing.label()],
            )),
        }
    }
}

impl std::error::Error for ShortcutError {}

/// Read alpha.3's per-button choices once, before saving the action-based configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum LegacyPinGesture {
    Edit,
    Close,
    DoubleEdit,
    DoubleClose,
    #[serde(other)]
    Disabled,
}

/// Old configurations can have both mouse buttons assigned to the same action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct PinMouseBindings {
    close: Vec<HotkeyBinding>,
    edit: Vec<HotkeyBinding>,
    passthrough: Vec<HotkeyBinding>,
}

impl Default for PinMouseBindings {
    fn default() -> Self {
        Self {
            close: vec![HotkeyBinding::mouse(
                ShortcutModifiers::NONE,
                MouseGesture::MiddleClick,
            )],
            edit: vec![HotkeyBinding::mouse(
                ShortcutModifiers::NONE,
                MouseGesture::DoubleLeftClick,
            )],
            passthrough: Vec::new(),
        }
    }
}

impl PinMouseBindings {
    fn for_action(&self, slot: ShortcutSlot) -> &[HotkeyBinding] {
        match slot {
            ShortcutSlot::LocalClosePin => &self.close,
            ShortcutSlot::LocalEditPin => &self.edit,
            ShortcutSlot::LocalPassthrough => &self.passthrough,
            _ => &[],
        }
    }

    fn for_action_mut(&mut self, slot: ShortcutSlot) -> &mut Vec<HotkeyBinding> {
        match slot {
            ShortcutSlot::LocalClosePin => &mut self.close,
            ShortcutSlot::LocalEditPin => &mut self.edit,
            ShortcutSlot::LocalPassthrough => &mut self.passthrough,
            _ => unreachable!("only pin actions have mouse alternatives"),
        }
    }
}

fn overlaps(a: HotkeyBinding, b: HotkeyBinding) -> bool {
    a == b
        || (a.modifiers == b.modifiers
            && [a, b].iter().all(|binding| {
                matches!(
                    binding.mouse_gesture(),
                    Some(MouseGesture::MiddleClick | MouseGesture::DoubleMiddleClick)
                )
            }))
}

/// Persisted custom shortcut map stored under `[shortcuts]` in `config.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShortcutConfig {
    pub global_capture: HotkeyBinding,
    pub global_ocr: HotkeyBinding,
    pub global_translate: HotkeyBinding,
    pub global_record: HotkeyBinding,
    pub global_close_pins: HotkeyBinding,
    pub global_unlock_pins: HotkeyBinding,
    pub global_toggle_cursor: HotkeyBinding,
    pub local_pin: HotkeyBinding,
    pub local_close_pin: HotkeyBinding,
    #[serde(skip_serializing_if = "Option::is_none")]
    pin_double_left: Option<LegacyPinGesture>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pin_middle: Option<LegacyPinGesture>,
    pin_mouse: PinMouseBindings,
    pub local_edit_pin: HotkeyBinding,
    pub local_ocr: HotkeyBinding,
    pub local_passthrough: HotkeyBinding,
    pub local_copy_color: HotkeyBinding,
    pub capture_copy: HotkeyBinding,
    pub capture_save: HotkeyBinding,
    pub capture_scroll: HotkeyBinding,
    pub capture_edit: HotkeyBinding,
    pub capture_cancel: HotkeyBinding,
}

impl Default for ShortcutConfig {
    fn default() -> Self {
        let (primary, primary_shift) = if cfg!(windows) {
            (
                ShortcutModifiers {
                    ctrl: true,
                    ..ShortcutModifiers::NONE
                },
                ShortcutModifiers {
                    ctrl: true,
                    shift: true,
                    ..ShortcutModifiers::NONE
                },
            )
        } else {
            (ShortcutModifiers::CMD, ShortcutModifiers::CMD_SHIFT)
        };
        Self {
            global_capture: HotkeyBinding::new(primary_shift, ShortcutKey::Char('A')),
            global_ocr: HotkeyBinding::new(primary_shift, ShortcutKey::Char('O')),
            global_translate: HotkeyBinding::new(
                ShortcutModifiers {
                    alt: true,
                    shift: true,
                    ..ShortcutModifiers::NONE
                },
                ShortcutKey::Char('T'),
            ),
            global_record: HotkeyBinding::new(primary_shift, ShortcutKey::Char('R')),
            global_close_pins: HotkeyBinding::new(
                ShortcutModifiers {
                    alt: true,
                    shift: true,
                    ..ShortcutModifiers::NONE
                },
                ShortcutKey::Char('X'),
            ),
            global_unlock_pins: HotkeyBinding::new(primary_shift, ShortcutKey::Char('U')),
            global_toggle_cursor: HotkeyBinding::new(
                ShortcutModifiers {
                    alt: true,
                    shift: true,
                    ..ShortcutModifiers::NONE
                },
                ShortcutKey::Char('M'),
            ),
            local_pin: HotkeyBinding::key_only(ShortcutKey::Char('T')),
            local_close_pin: HotkeyBinding::key_only(ShortcutKey::Char('X')),
            pin_double_left: None,
            pin_middle: None,
            pin_mouse: PinMouseBindings::default(),
            local_edit_pin: HotkeyBinding::key_only(ShortcutKey::Char('E')),
            local_ocr: HotkeyBinding::key_only(ShortcutKey::Char('O')),
            local_passthrough: HotkeyBinding::key_only(ShortcutKey::Char('P')),
            local_copy_color: HotkeyBinding::key_only(ShortcutKey::Char('C')),
            capture_copy: HotkeyBinding::key_only(ShortcutKey::Enter),
            capture_save: HotkeyBinding::new(primary, ShortcutKey::Char('S')),
            capture_scroll: HotkeyBinding::key_only(ShortcutKey::Char('L')),
            capture_edit: HotkeyBinding::key_only(ShortcutKey::Char('B')),
            capture_cancel: HotkeyBinding::key_only(ShortcutKey::Escape),
        }
    }
}

impl ShortcutConfig {
    pub fn pin_gestures(&self, slot: ShortcutSlot) -> &[HotkeyBinding] {
        self.pin_mouse.for_action(slot)
    }

    pub fn pin_action_for(&self, binding: HotkeyBinding) -> Option<ShortcutSlot> {
        ShortcutSlot::PIN_ACTIONS
            .into_iter()
            .find(|&slot| self.get(slot) == binding || self.pin_gestures(slot).contains(&binding))
    }

    pub fn clear_pin_gesture(&mut self, slot: ShortcutSlot, binding: HotkeyBinding) {
        if slot.is_pin_action() {
            self.pin_mouse
                .for_action_mut(slot)
                .retain(|&b| b != binding);
        }
    }

    /// Change just the selected gesture. A failed recording leaves all bindings intact.
    pub fn set_pin_gesture(
        &mut self,
        slot: ShortcutSlot,
        old: Option<HotkeyBinding>,
        binding: HotkeyBinding,
    ) -> Result<(), ShortcutError> {
        if !slot.is_pin_action() || !binding.key.is_mouse() {
            return Err(ShortcutError::MouseNotSupported);
        }
        for peer in ShortcutSlot::PIN_ACTIONS {
            for &other in self.pin_gestures(peer) {
                if peer == slot && (Some(other) == old || other == binding) {
                    continue;
                }
                if overlaps(other, binding) {
                    return Err(ShortcutError::Conflict { existing: peer });
                }
            }
        }
        let gestures = self.pin_mouse.for_action_mut(slot);
        if !gestures.contains(&binding) {
            if let Some(existing) = gestures.iter_mut().find(|b| Some(**b) == old) {
                *existing = binding;
            } else {
                gestures.push(binding);
            }
        }
        Ok(())
    }

    fn sanitize_pin_gestures(&mut self) {
        use LegacyPinGesture::*;
        if self.pin_double_left.is_some() || self.pin_middle.is_some() {
            self.pin_mouse.close.clear();
            self.pin_mouse.edit.clear();
            let left = self.pin_double_left.take().unwrap_or(Edit);
            let middle = self.pin_middle.take().unwrap_or(Close);
            for (action, gesture) in [
                (left, MouseGesture::DoubleLeftClick),
                (
                    middle,
                    if matches!(middle, DoubleEdit | DoubleClose) {
                        MouseGesture::DoubleMiddleClick
                    } else {
                        MouseGesture::MiddleClick
                    },
                ),
            ] {
                if gesture == MouseGesture::DoubleLeftClick
                    && matches!(action, DoubleEdit | DoubleClose)
                {
                    continue;
                }
                let target = match action {
                    Edit | DoubleEdit => &mut self.pin_mouse.edit,
                    Close | DoubleClose => &mut self.pin_mouse.close,
                    Disabled => continue,
                };
                target.push(HotkeyBinding::mouse(ShortcutModifiers::NONE, gesture));
            }
        }
        // Reject hand-written keyboard entries and ambiguous single/double pairs.
        let mut used = Vec::new();
        for slot in ShortcutSlot::PIN_ACTIONS {
            self.pin_mouse.for_action_mut(slot).retain(|&binding| {
                if !binding.key.is_mouse() || used.iter().any(|&b| overlaps(b, binding)) {
                    return false;
                }
                used.push(binding);
                true
            });
        }
    }

    pub fn get(&self, slot: ShortcutSlot) -> HotkeyBinding {
        match slot {
            ShortcutSlot::GlobalCapture => self.global_capture,
            ShortcutSlot::GlobalOcr => self.global_ocr,
            ShortcutSlot::GlobalTranslate => self.global_translate,
            ShortcutSlot::GlobalRecord => self.global_record,
            ShortcutSlot::GlobalClosePins => self.global_close_pins,
            ShortcutSlot::GlobalUnlockPins => self.global_unlock_pins,
            ShortcutSlot::GlobalToggleCursor => self.global_toggle_cursor,
            ShortcutSlot::LocalPin => self.local_pin,
            ShortcutSlot::LocalClosePin => self.local_close_pin,
            ShortcutSlot::LocalEditPin => self.local_edit_pin,
            ShortcutSlot::LocalOcr => self.local_ocr,
            ShortcutSlot::LocalPassthrough => self.local_passthrough,
            ShortcutSlot::LocalCopyColor => self.local_copy_color,
            ShortcutSlot::CaptureCopy => self.capture_copy,
            ShortcutSlot::CaptureSave => self.capture_save,
            ShortcutSlot::CaptureScroll => self.capture_scroll,
            ShortcutSlot::CaptureEdit => self.capture_edit,
            ShortcutSlot::CaptureCancel => self.capture_cancel,
        }
    }

    fn set_unchecked(&mut self, slot: ShortcutSlot, binding: HotkeyBinding) {
        match slot {
            ShortcutSlot::GlobalCapture => self.global_capture = binding,
            ShortcutSlot::GlobalOcr => self.global_ocr = binding,
            ShortcutSlot::GlobalTranslate => self.global_translate = binding,
            ShortcutSlot::GlobalRecord => self.global_record = binding,
            ShortcutSlot::GlobalClosePins => self.global_close_pins = binding,
            ShortcutSlot::GlobalUnlockPins => self.global_unlock_pins = binding,
            ShortcutSlot::GlobalToggleCursor => self.global_toggle_cursor = binding,
            ShortcutSlot::LocalPin => self.local_pin = binding,
            ShortcutSlot::LocalClosePin => self.local_close_pin = binding,
            ShortcutSlot::LocalEditPin => self.local_edit_pin = binding,
            ShortcutSlot::LocalOcr => self.local_ocr = binding,
            ShortcutSlot::LocalPassthrough => self.local_passthrough = binding,
            ShortcutSlot::LocalCopyColor => self.local_copy_color = binding,
            ShortcutSlot::CaptureCopy => self.capture_copy = binding,
            ShortcutSlot::CaptureSave => self.capture_save = binding,
            ShortcutSlot::CaptureScroll => self.capture_scroll = binding,
            ShortcutSlot::CaptureEdit => self.capture_edit = binding,
            ShortcutSlot::CaptureCancel => self.capture_cancel = binding,
        }
    }

    /// The after-capture action slot `binding` triggers, if any.
    pub fn capture_action_for(&self, binding: HotkeyBinding) -> Option<ShortcutSlot> {
        ShortcutSlot::CAPTURE_ACTION_SLOTS
            .into_iter()
            .find(|&slot| self.get(slot) == binding)
    }

    /// Resets bindings a hand-edited `config.toml` put where they can never fire (a mouse
    /// gesture on a slot that only takes keys) back to their defaults. Returns the slots reset.
    pub fn sanitize(&mut self) -> Vec<ShortcutSlot> {
        let defaults = Self::default();
        let mut reset = Vec::new();
        for slot in ShortcutSlot::ALL {
            if self.get(slot).key.is_mouse() && !ShortcutSlot::CAPTURE_ACTION_SLOTS.contains(&slot)
            {
                self.set_unchecked(slot, defaults.get(slot));
                reset.push(slot);
            }
        }
        self.sanitize_pin_gestures();
        // Prefer user bindings from earlier versions over newly added defaults.
        for slot in [
            ShortcutSlot::LocalClosePin,
            ShortcutSlot::CaptureEdit,
            ShortcutSlot::GlobalClosePins,
        ] {
            let peers: &[ShortcutSlot] = if slot.is_global() {
                &ShortcutSlot::GLOBAL_SLOTS
            } else {
                &ShortcutSlot::LOCAL_SLOTS
            };
            if peers
                .iter()
                .any(|&peer| peer != slot && self.get(peer) == self.get(slot))
            {
                let modifiers = defaults.get(slot).modifiers;
                if let Some(binding) = ('A'..='Z')
                    .map(|key| HotkeyBinding::new(modifiers, ShortcutKey::Char(key)))
                    .find(|binding| peers.iter().all(|&peer| self.get(peer) != *binding))
                {
                    self.set_unchecked(slot, binding);
                    reset.push(slot);
                }
            }
        }
        reset
    }

    /// Validates modifier rules, reserved built-in bindings, and per-scope duplicates
    /// before assigning `binding` to `slot`.
    pub fn try_set(
        &mut self,
        slot: ShortcutSlot,
        binding: HotkeyBinding,
    ) -> Result<(), ShortcutError> {
        if binding.key.is_mouse() && slot.is_pin_action() {
            return self.set_pin_gesture(slot, self.pin_gestures(slot).first().copied(), binding);
        }
        if binding.key.is_mouse() && !slot.accepts_mouse() {
            return Err(ShortcutError::MouseNotSupported);
        }
        if slot.is_global() && !binding.is_valid_global() {
            return Err(ShortcutError::GlobalRequiresModifier);
        }
        if !slot.is_global() && binding.is_reserved_for(slot) {
            return Err(ShortcutError::ReservedKey);
        }
        if self.get(slot) == binding {
            return Ok(());
        }

        let peer_slots: &[ShortcutSlot] = if slot.is_global() {
            &ShortcutSlot::GLOBAL_SLOTS
        } else {
            &ShortcutSlot::LOCAL_SLOTS
        };

        for &peer in peer_slots {
            let other = self.get(peer);
            // A single middle click fires immediately. Never let it consume the
            // first half of an assigned double click with the same modifiers.
            if peer != slot && overlaps(other, binding) {
                return Err(ShortcutError::Conflict { existing: peer });
            }
        }

        self.set_unchecked(slot, binding);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_pin_actions_preserve_both_gestures_and_user_key() {
        let mut cfg: ShortcutConfig = toml::from_str(
            r#"
pin_double_left = "edit"
pin_middle = "double-edit"
local_edit_pin = "Y"
"#,
        )
        .unwrap();
        cfg.sanitize();
        let edit = ShortcutSlot::LocalEditPin;
        for token in ["Y", "DoubleClickLeft", "DoubleClickMiddle"] {
            assert_eq!(cfg.pin_action_for(token.parse().unwrap()), Some(edit));
        }
        assert_eq!(cfg.pin_action_for("MouseMiddle".parse().unwrap()), None);
        let saved = toml::to_string(&cfg).unwrap();
        assert!(!saved.contains("pin_middle"));
        assert_eq!(toml::from_str::<ShortcutConfig>(&saved).unwrap(), cfg);
        let mut disabled: ShortcutConfig =
            toml::from_str("pin_middle = 'disabled'\npin_double_left = 'disabled'").unwrap();
        disabled.sanitize();
        assert!(
            ShortcutSlot::PIN_ACTIONS
                .iter()
                .all(|&s| disabled.pin_gestures(s).is_empty())
        );
    }

    #[test]
    fn pin_mouse_recording_is_atomic_and_preserves_keyboard() {
        use ShortcutSlot::*;
        let mut cfg = ShortcutConfig::default();
        let initial = cfg.clone();
        let double = "DoubleClickMiddle".parse().unwrap();
        assert_eq!(
            cfg.try_set(LocalEditPin, double),
            Err(ShortcutError::Conflict {
                existing: LocalClosePin
            })
        );
        assert_eq!(cfg, initial);
        cfg.clear_pin_gesture(LocalClosePin, "MouseMiddle".parse().unwrap());
        cfg.try_set(LocalEditPin, double).unwrap();
        assert_eq!(cfg.pin_action_for(double), Some(LocalEditPin));
        assert_eq!(cfg.pin_action_for("MouseMiddle".parse().unwrap()), None);
        assert_eq!(cfg.pin_action_for("E".parse().unwrap()), Some(LocalEditPin));
        assert_eq!(
            cfg.pin_action_for("X".parse().unwrap()),
            Some(LocalClosePin)
        );
        let alt = "Alt+MouseMiddle".parse().unwrap();
        cfg.try_set(LocalPassthrough, alt).unwrap();
        assert_eq!(cfg.pin_action_for(alt), Some(LocalPassthrough));
        assert!(cfg.try_set(LocalClosePin, alt).is_err());
        assert!(
            cfg.try_set(LocalClosePin, "MouseMiddle".parse().unwrap())
                .is_err()
        );
    }

    #[test]
    fn pin_and_capture_gestures_are_independent() {
        let mut cfg = ShortcutConfig::default();
        let double = "DoubleClickMiddle".parse().unwrap();
        cfg.try_set(ShortcutSlot::CaptureEdit, double).unwrap();
        assert_eq!(
            cfg.capture_action_for(double),
            Some(ShortcutSlot::CaptureEdit)
        );
        assert_eq!(cfg.capture_action_for("MouseMiddle".parse().unwrap()), None);
        assert!(matches!(
            cfg.try_set(ShortcutSlot::CaptureCancel, "MouseMiddle".parse().unwrap()),
            Err(ShortcutError::Conflict {
                existing: ShortcutSlot::CaptureEdit
            })
        ));
        cfg.try_set(
            ShortcutSlot::CaptureCancel,
            "Alt+MouseMiddle".parse().unwrap(),
        )
        .unwrap();
        let parsed: ShortcutConfig = toml::from_str(&toml::to_string(&cfg).unwrap()).unwrap();
        assert_eq!(parsed, cfg);
    }

    #[test]
    fn added_shortcuts_do_not_shadow_legacy_custom_keys() {
        let mut cfg: ShortcutConfig = toml::from_str(
            r#"local_edit_pin = "X"
capture_cancel = "B"
global_ocr = "Alt+Shift+X""#,
        )
        .unwrap();
        cfg.sanitize();
        assert_eq!(cfg.local_edit_pin.to_string(), "X");
        assert_eq!(cfg.capture_cancel.to_string(), "B");
        assert_eq!(cfg.global_ocr.to_string(), "Alt+Shift+X");
        assert_ne!(cfg.global_close_pins, cfg.global_ocr);
        assert_ne!(cfg.local_edit_pin, cfg.local_close_pin);
        assert_ne!(cfg.capture_edit, cfg.capture_cancel);
        assert_eq!(cfg.sanitize(), vec![]);
    }

    #[test]
    fn translate_slot_label_uses_active_catalog() {
        let label = ShortcutSlot::GlobalTranslate.label();
        assert!(
            label == "原地翻译" || label == "Translate in place",
            "unexpected translate slot label: {label:?}"
        );
        assert_eq!(
            crate::i18n::Locale::ZhHans.strings().slot_global_translate,
            "原地翻译"
        );
        assert_eq!(
            crate::i18n::Locale::En.strings().slot_global_translate,
            "Translate in place"
        );
    }

    #[test]
    fn binding_roundtrip_and_macos_display() {
        let cases = [
            ("Cmd+Shift+A", "⇧⌘A"),
            ("Ctrl+Alt+F5", "⌃⌥F5"),
            ("⌥P", "⌥P"),
            ("Space", "Space"),
            ("F1", "F1"),
        ];
        for (raw, expected_mac) in cases {
            let parsed: HotkeyBinding = raw.parse().expect("parse shortcut");
            assert_eq!(parsed.display_macos(), expected_mac);
            let reparsed: HotkeyBinding = parsed.to_string().parse().expect("reparse canonical");
            assert_eq!(parsed, reparsed);
        }
    }

    #[test]
    fn mouse_and_named_key_bindings_roundtrip() {
        let cases = [
            (
                "MouseMiddle",
                HotkeyBinding::mouse(ShortcutModifiers::NONE, MouseGesture::MiddleClick),
            ),
            (
                "DoubleClickLeft",
                HotkeyBinding::mouse(ShortcutModifiers::NONE, MouseGesture::DoubleLeftClick),
            ),
            (
                "DoubleClickRight",
                HotkeyBinding::mouse(ShortcutModifiers::NONE, MouseGesture::DoubleRightClick),
            ),
            (
                "Cmd+MouseMiddle",
                HotkeyBinding::mouse(ShortcutModifiers::CMD, MouseGesture::MiddleClick),
            ),
            (
                "Cmd+Shift+DoubleClickRight",
                HotkeyBinding::mouse(ShortcutModifiers::CMD_SHIFT, MouseGesture::DoubleRightClick),
            ),
            ("Enter", HotkeyBinding::key_only(ShortcutKey::Enter)),
            ("Escape", HotkeyBinding::key_only(ShortcutKey::Escape)),
            (
                "Cmd+Enter",
                HotkeyBinding::new(ShortcutModifiers::CMD, ShortcutKey::Enter),
            ),
        ];
        for (canonical, expected) in cases {
            let parsed: HotkeyBinding = canonical.parse().expect("parse binding");
            assert_eq!(parsed, expected, "{canonical}");
            assert_eq!(parsed.to_string(), canonical);
        }

        // Aliases and case-insensitivity normalise to the canonical spelling.
        let aliases = [
            ("middleclick", "MouseMiddle"),
            ("cmd + doubleclickleft", "Cmd+DoubleClickLeft"),
            ("RightDoubleClick", "DoubleClickRight"),
            ("⌘DoubleClickLeft", "Cmd+DoubleClickLeft"),
            ("return", "Enter"),
            ("Esc", "Escape"),
        ];
        for (alias, canonical) in aliases {
            let parsed: HotkeyBinding = alias.parse().expect("parse alias");
            assert_eq!(parsed.to_string(), canonical, "{alias}");
        }

        // A key and a gesture (or two gestures) can't share one binding.
        assert!("A+MouseMiddle".parse::<HotkeyBinding>().is_err());
        assert!(
            "DoubleClickLeft+DoubleClickRight"
                .parse::<HotkeyBinding>()
                .is_err()
        );
        assert!("TripleClick".parse::<HotkeyBinding>().is_err());

        let middle: HotkeyBinding = "MouseMiddle".parse().unwrap();
        assert_eq!(middle.mouse_gesture(), Some(MouseGesture::MiddleClick));
        assert!(!middle.is_valid_global());
        let cmd_middle: HotkeyBinding = "Cmd+MouseMiddle".parse().unwrap();
        assert!(!cmd_middle.is_valid_global());
    }

    #[test]
    fn mouse_gestures_only_bind_to_capture_and_pin_actions() {
        let mut cfg = ShortcutConfig::default();
        let dbl_left: HotkeyBinding = "DoubleClickLeft".parse().unwrap();
        let middle: HotkeyBinding = "Alt+MouseMiddle".parse().unwrap();

        for slot in ShortcutSlot::ALL {
            let expected_ok = slot.accepts_mouse();
            let mut probe = cfg.clone();
            let res = probe.try_set(slot, middle);
            assert_eq!(res.is_ok(), expected_ok, "{slot:?}");
            if !expected_ok {
                assert_eq!(res, Err(ShortcutError::MouseNotSupported));
            }
        }

        assert_eq!(cfg.try_set(ShortcutSlot::LocalPin, dbl_left), Ok(()));
        assert_eq!(
            cfg.capture_action_for(dbl_left),
            Some(ShortcutSlot::LocalPin)
        );
        // Same gesture on a second capture action is a conflict.
        assert_eq!(
            cfg.try_set(ShortcutSlot::CaptureCopy, dbl_left),
            Err(ShortcutError::Conflict {
                existing: ShortcutSlot::LocalPin
            })
        );
        // Modifiers make a different binding.
        let cmd_dbl_left: HotkeyBinding = "Cmd+DoubleClickLeft".parse().unwrap();
        assert_eq!(cfg.try_set(ShortcutSlot::CaptureCopy, cmd_dbl_left), Ok(()));
        assert_eq!(
            cfg.capture_action_for(cmd_dbl_left),
            Some(ShortcutSlot::CaptureCopy)
        );
        assert_eq!(cfg.capture_action_for(middle), None);
    }

    #[test]
    fn capture_action_defaults_keep_existing_keys() {
        let cfg = ShortcutConfig::default();
        let lookup = |raw: &str| cfg.capture_action_for(raw.parse().unwrap());
        let default_save = if cfg!(windows) { "Ctrl+S" } else { "Cmd+S" };
        assert_eq!(lookup("Enter"), Some(ShortcutSlot::CaptureCopy));
        assert_eq!(lookup(default_save), Some(ShortcutSlot::CaptureSave));
        assert_eq!(lookup("T"), Some(ShortcutSlot::LocalPin));
        assert_eq!(lookup("O"), Some(ShortcutSlot::LocalOcr));
        assert_eq!(lookup("Escape"), Some(ShortcutSlot::CaptureCancel));
        assert_eq!(lookup("C"), None);

        // ⌘S / Esc stay reserved for every other local slot.
        let mut cfg = cfg;
        let cmd_s: HotkeyBinding = "Cmd+S".parse().unwrap();
        let esc: HotkeyBinding = "Escape".parse().unwrap();
        assert_eq!(
            cfg.try_set(ShortcutSlot::LocalPin, cmd_s),
            Err(ShortcutError::ReservedKey)
        );
        assert_eq!(
            cfg.try_set(ShortcutSlot::LocalEditPin, esc),
            Err(ShortcutError::ReservedKey)
        );
        let f5: HotkeyBinding = "F5".parse().unwrap();
        assert_eq!(cfg.try_set(ShortcutSlot::CaptureSave, f5), Ok(()));
        assert_eq!(cfg.try_set(ShortcutSlot::CaptureSave, cmd_s), Ok(()));
        assert_eq!(cfg.try_set(ShortcutSlot::CaptureCancel, esc), Ok(()));
    }

    #[test]
    fn legacy_shortcuts_table_fills_new_actions_with_defaults() {
        let legacy = r#"
global_capture = "Cmd+Shift+A"
local_pin = "Y"
local_ocr = "Alt+O"
local_copy_color = "C"
"#;
        let parsed: ShortcutConfig = toml::from_str(legacy).expect("parse legacy shortcuts");
        let defaults = ShortcutConfig::default();
        assert_eq!(parsed.local_pin, "Y".parse().unwrap());
        assert_eq!(parsed.local_ocr, "Alt+O".parse().unwrap());
        assert_eq!(parsed.capture_copy, defaults.capture_copy);
        assert_eq!(parsed.capture_save, defaults.capture_save);
        assert_eq!(parsed.capture_cancel, defaults.capture_cancel);

        let out = toml::to_string(&parsed).expect("serialize shortcuts");
        let expected_save = if cfg!(windows) {
            "capture_save = \"Ctrl+S\""
        } else {
            "capture_save = \"Cmd+S\""
        };
        assert!(out.contains("capture_copy = \"Enter\""), "{out}");
        assert!(out.contains(expected_save), "{out}");
        assert!(out.contains("capture_cancel = \"Escape\""), "{out}");
        let back: ShortcutConfig = toml::from_str(&out).expect("reparse");
        assert_eq!(back, parsed);
    }

    #[test]
    fn sanitize_resets_gestures_on_key_only_slots() {
        let hand_edited = r#"
global_ocr = "Cmd+MouseMiddle"
local_passthrough = "DoubleClickRight"
capture_copy = "DoubleClickLeft"
"#;
        let mut cfg: ShortcutConfig = toml::from_str(hand_edited).expect("parse");
        let reset = cfg.sanitize();
        assert_eq!(
            reset,
            vec![ShortcutSlot::GlobalOcr, ShortcutSlot::LocalPassthrough]
        );
        let defaults = ShortcutConfig::default();
        assert_eq!(cfg.global_ocr, defaults.global_ocr);
        assert_eq!(cfg.local_passthrough, defaults.local_passthrough);
        assert_eq!(cfg.capture_copy, "DoubleClickLeft".parse().unwrap());
    }

    #[test]
    fn validates_global_modifiers_conflicts_and_reserved() {
        let mut cfg = ShortcutConfig::default();

        // Single character rejected for global OS hotkey; F1 accepted
        let single_a: HotkeyBinding = "A".parse().unwrap();
        assert_eq!(
            cfg.try_set(ShortcutSlot::GlobalCapture, single_a),
            Err(ShortcutError::GlobalRequiresModifier)
        );
        let f1: HotkeyBinding = "F1".parse().unwrap();
        assert_eq!(cfg.try_set(ShortcutSlot::GlobalCapture, f1), Ok(()));
        assert_eq!(cfg.global_capture, f1);

        // Duplicate global hotkey rejected
        assert_eq!(
            cfg.try_set(ShortcutSlot::GlobalOcr, f1),
            Err(ShortcutError::Conflict {
                existing: ShortcutSlot::GlobalCapture
            })
        );

        // Duplicate local hotkey rejected
        let key_e: HotkeyBinding = "E".parse().unwrap();
        assert_eq!(
            cfg.try_set(ShortcutSlot::LocalPin, key_e),
            Err(ShortcutError::Conflict {
                existing: ShortcutSlot::LocalEditPin
            })
        );

        // Built-in Cmd+C / Cmd+Z rejected for local slots
        let cmd_c: HotkeyBinding = "Cmd+C".parse().unwrap();
        assert_eq!(
            cfg.try_set(ShortcutSlot::LocalCopyColor, cmd_c),
            Err(ShortcutError::ReservedKey)
        );
        let cmd_shift_z: HotkeyBinding = "Cmd+Shift+Z".parse().unwrap();
        assert_eq!(
            cfg.try_set(ShortcutSlot::LocalOcr, cmd_shift_z),
            Err(ShortcutError::ReservedKey)
        );
    }

    #[test]
    fn default_shortcuts_have_no_conflicts_and_toggle_cursor_migrates() {
        let mut cfg = ShortcutConfig::default();
        assert_eq!(cfg.global_toggle_cursor, "Option+Shift+M".parse().unwrap());
        assert!(cfg.global_toggle_cursor.is_valid_global());

        // Every default global shortcut is distinct and valid.
        for (i, &slot_a) in ShortcutSlot::GLOBAL_SLOTS.iter().enumerate() {
            let bind_a = cfg.get(slot_a);
            assert!(
                bind_a.is_valid_global(),
                "{slot_a:?} should be valid global"
            );
            for &slot_b in &ShortcutSlot::GLOBAL_SLOTS[i + 1..] {
                assert_ne!(
                    bind_a,
                    cfg.get(slot_b),
                    "default global conflict between {slot_a:?} and {slot_b:?}"
                );
            }
        }
        // Every default local shortcut is distinct.
        for (i, &slot_a) in ShortcutSlot::LOCAL_SLOTS.iter().enumerate() {
            let bind_a = cfg.get(slot_a);
            for &slot_b in &ShortcutSlot::LOCAL_SLOTS[i + 1..] {
                assert_ne!(
                    bind_a,
                    cfg.get(slot_b),
                    "default local conflict between {slot_a:?} and {slot_b:?}"
                );
            }
        }

        // GlobalToggleCursor rejects bare keys, mouse gestures, and duplicate global bindings.
        assert_eq!(
            cfg.try_set(ShortcutSlot::GlobalToggleCursor, "M".parse().unwrap()),
            Err(ShortcutError::GlobalRequiresModifier)
        );
        assert_eq!(
            cfg.try_set(
                ShortcutSlot::GlobalToggleCursor,
                "MouseMiddle".parse().unwrap()
            ),
            Err(ShortcutError::MouseNotSupported)
        );
        assert_eq!(
            cfg.try_set(ShortcutSlot::GlobalToggleCursor, cfg.global_capture,),
            Err(ShortcutError::Conflict {
                existing: ShortcutSlot::GlobalCapture
            })
        );
        let custom_m: HotkeyBinding = "Cmd+Shift+M".parse().unwrap();
        assert_eq!(
            cfg.try_set(ShortcutSlot::GlobalToggleCursor, custom_m),
            Ok(())
        );
        assert_eq!(cfg.global_toggle_cursor, custom_m);
        let saved: ShortcutConfig =
            toml::from_str(r#"global_toggle_cursor = "Cmd+Shift+M""#).unwrap();
        assert_eq!(saved.global_toggle_cursor, custom_m);

        // Legacy TOML missing global_toggle_cursor fills in the default Option+Shift+M.
        let legacy: ShortcutConfig = toml::from_str("global_capture = \"F2\"").unwrap();
        assert_eq!(
            legacy.global_toggle_cursor,
            "Option+Shift+M".parse().unwrap()
        );
    }

    #[test]
    fn windows_display_and_win_alias() {
        let win_a: HotkeyBinding = "Win+Shift+A".parse().expect("parse Win alias");
        assert_eq!(win_a.display_windows(), "Win+Shift+A");
        let ctrl_s: HotkeyBinding = "Ctrl+S".parse().expect("parse Ctrl+S");
        assert_eq!(ctrl_s.display_windows(), "Ctrl+S");
        let esc: HotkeyBinding = "Escape".parse().expect("parse Escape");
        assert_eq!(esc.display_windows(), "Esc");
    }
}
