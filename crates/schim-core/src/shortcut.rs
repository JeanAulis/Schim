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

/// Primary non-modifier key in a shortcut binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShortcutKey {
    /// Uppercase ASCII letter (`A..=Z`), digit (`0..=9`), or standard ANSI punctuation.
    Char(char),
    /// Function key `F1..=F12`.
    F(u8),
    Space,
    Tab,
}

impl ShortcutKey {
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

    /// Formats using macOS Apple symbols (`⌃⌥⇧⌘A`, `F1`, `T`).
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
        }
        out
    }

    pub fn display_platform(&self) -> String {
        if cfg!(windows) {
            self.to_string().replace("Cmd", "Win")
        } else {
            self.display_macos()
        }
    }

    /// Global OS hotkeys must carry `Cmd`/`Ctrl`/`Alt` or be a function key (`F1..=F12`)
    /// so normal typing isn't hijacked system-wide.
    pub fn is_valid_global(&self) -> bool {
        self.modifiers.has_primary_modifier() || matches!(self.key, ShortcutKey::F(1..=12))
    }

    fn is_reserved_local(&self) -> bool {
        let m = self.modifiers;
        let reserved_modifier = (m.cmd && !m.ctrl) || (cfg!(windows) && m.ctrl && !m.cmd);
        if m.alt || !reserved_modifier {
            return false;
        }
        matches!(
            (m.shift, self.key),
            (false, ShortcutKey::Char('C'))
                | (false, ShortcutKey::Char('S'))
                | (false, ShortcutKey::Char('Z'))
                | (true, ShortcutKey::Char('Z'))
        )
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
        for token in tokens {
            if token.is_empty() {
                return Err(ShortcutError::ParseError(format!(
                    "invalid empty token in shortcut {raw:?}"
                )));
            }
            let lower = token.to_ascii_lowercase();
            match lower.as_str() {
                "cmd" | "command" | "win" | "super" | "meta" | "⌘" => mods.cmd = true,
                "ctrl" | "control" | "⌃" => mods.ctrl = true,
                "alt" | "opt" | "option" | "⌥" => mods.alt = true,
                "shift" | "⇧" => mods.shift = true,
                "space" => {
                    if key.replace(ShortcutKey::Space).is_some() {
                        return Err(ShortcutError::ParseError(format!(
                            "multiple keys in shortcut {raw:?}"
                        )));
                    }
                }
                "tab" => {
                    if key.replace(ShortcutKey::Tab).is_some() {
                        return Err(ShortcutError::ParseError(format!(
                            "multiple keys in shortcut {raw:?}"
                        )));
                    }
                }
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
    GlobalRecord,
    GlobalUnlockPins,
    LocalPin,
    LocalEditPin,
    LocalOcr,
    LocalPassthrough,
    LocalCopyColor,
}

impl ShortcutSlot {
    pub const ALL: [Self; 9] = [
        Self::GlobalCapture,
        Self::GlobalOcr,
        Self::GlobalRecord,
        Self::GlobalUnlockPins,
        Self::LocalPin,
        Self::LocalEditPin,
        Self::LocalOcr,
        Self::LocalPassthrough,
        Self::LocalCopyColor,
    ];

    pub const GLOBAL_SLOTS: [Self; 4] = [
        Self::GlobalCapture,
        Self::GlobalOcr,
        Self::GlobalRecord,
        Self::GlobalUnlockPins,
    ];

    pub const LOCAL_SLOTS: [Self; 5] = [
        Self::LocalPin,
        Self::LocalEditPin,
        Self::LocalOcr,
        Self::LocalPassthrough,
        Self::LocalCopyColor,
    ];

    pub fn is_global(self) -> bool {
        matches!(
            self,
            Self::GlobalCapture
                | Self::GlobalOcr
                | Self::GlobalRecord
                | Self::GlobalUnlockPins
        )
    }

    /// Localised, human-readable name of the action bound to this slot.
    pub fn label(self) -> &'static str {
        let t = crate::i18n::t();
        match self {
            Self::GlobalCapture => t.slot_global_capture,
            Self::GlobalOcr => t.slot_global_ocr,
            Self::GlobalRecord => t.slot_global_record,
            Self::GlobalUnlockPins => t.slot_global_unlock_pins,
            Self::LocalPin => t.slot_local_pin,
            Self::LocalEditPin => t.slot_local_edit_pin,
            Self::LocalOcr => t.slot_local_ocr,
            Self::LocalPassthrough => t.slot_local_passthrough,
            Self::LocalCopyColor => t.slot_local_copy_color,
        }
    }
}

/// Shortcut validation failure; `Display` renders it in the active UI language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShortcutError {
    ParseError(String),
    GlobalRequiresModifier,
    ReservedKey,
    Conflict { existing: ShortcutSlot },
}

impl fmt::Display for ShortcutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let t = crate::i18n::t();
        match self {
            Self::ParseError(raw) => f.write_str(&crate::i18n::fill(t.err_shortcut_parse, &[raw])),
            Self::GlobalRequiresModifier => f.write_str(t.err_shortcut_needs_modifier),
            Self::ReservedKey => f.write_str(t.err_shortcut_reserved),
            Self::Conflict { existing } => f.write_str(&crate::i18n::fill(
                t.err_shortcut_conflict,
                &[&existing.label()],
            )),
        }
    }
}

impl std::error::Error for ShortcutError {}

/// Persisted custom shortcut map stored under `[shortcuts]` in `config.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShortcutConfig {
    pub global_capture: HotkeyBinding,
    pub global_ocr: HotkeyBinding,
    pub global_record: HotkeyBinding,
    pub global_unlock_pins: HotkeyBinding,
    pub local_pin: HotkeyBinding,
    pub local_edit_pin: HotkeyBinding,
    pub local_ocr: HotkeyBinding,
    pub local_passthrough: HotkeyBinding,
    pub local_copy_color: HotkeyBinding,
}

impl Default for ShortcutConfig {
    fn default() -> Self {
        let modifiers = if cfg!(windows) {
            ShortcutModifiers { ctrl: true, shift: true, ..ShortcutModifiers::NONE }
        } else {
            ShortcutModifiers::CMD_SHIFT
        };
        Self {
            global_capture: HotkeyBinding::new(
                modifiers,
                ShortcutKey::Char('A'),
            ),
            global_ocr: HotkeyBinding::new(
                modifiers,
                ShortcutKey::Char('O'),
            ),
            global_record: HotkeyBinding::new(
                modifiers,
                ShortcutKey::Char('R'),
            ),
            global_unlock_pins: HotkeyBinding::new(
                modifiers,
                ShortcutKey::Char('U'),
            ),
            local_pin: HotkeyBinding::key_only(ShortcutKey::Char('T')),
            local_edit_pin: HotkeyBinding::key_only(ShortcutKey::Char('E')),
            local_ocr: HotkeyBinding::key_only(ShortcutKey::Char('O')),
            local_passthrough: HotkeyBinding::key_only(ShortcutKey::Char('P')),
            local_copy_color: HotkeyBinding::key_only(ShortcutKey::Char('C')),
        }
    }
}

impl ShortcutConfig {
    pub fn get(&self, slot: ShortcutSlot) -> HotkeyBinding {
        match slot {
            ShortcutSlot::GlobalCapture => self.global_capture,
            ShortcutSlot::GlobalOcr => self.global_ocr,
            ShortcutSlot::GlobalRecord => self.global_record,
            ShortcutSlot::GlobalUnlockPins => self.global_unlock_pins,
            ShortcutSlot::LocalPin => self.local_pin,
            ShortcutSlot::LocalEditPin => self.local_edit_pin,
            ShortcutSlot::LocalOcr => self.local_ocr,
            ShortcutSlot::LocalPassthrough => self.local_passthrough,
            ShortcutSlot::LocalCopyColor => self.local_copy_color,
        }
    }

    fn set_unchecked(&mut self, slot: ShortcutSlot, binding: HotkeyBinding) {
        match slot {
            ShortcutSlot::GlobalCapture => self.global_capture = binding,
            ShortcutSlot::GlobalOcr => self.global_ocr = binding,
            ShortcutSlot::GlobalRecord => self.global_record = binding,
            ShortcutSlot::GlobalUnlockPins => self.global_unlock_pins = binding,
            ShortcutSlot::LocalPin => self.local_pin = binding,
            ShortcutSlot::LocalEditPin => self.local_edit_pin = binding,
            ShortcutSlot::LocalOcr => self.local_ocr = binding,
            ShortcutSlot::LocalPassthrough => self.local_passthrough = binding,
            ShortcutSlot::LocalCopyColor => self.local_copy_color = binding,
        }
    }

    /// Validates modifier rules, reserved built-in bindings, and per-scope duplicates
    /// before assigning `binding` to `slot`.
    pub fn try_set(
        &mut self,
        slot: ShortcutSlot,
        binding: HotkeyBinding,
    ) -> Result<(), ShortcutError> {
        if slot.is_global() && !binding.is_valid_global() {
            return Err(ShortcutError::GlobalRequiresModifier);
        }
        if !slot.is_global() && binding.is_reserved_local() {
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
            if peer != slot && self.get(peer) == binding {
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
}
