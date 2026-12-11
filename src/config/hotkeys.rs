use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HotkeyKey {
    A,
    B,
    C,
    D,
    E,
    F,
    G,
    H,
    I,
    J,
    K,
    L,
    M,
    N,
    O,
    P,
    Q,
    R,
    S,
    T,
    U,
    V,
    W,
    X,
    Y,
    Z,
    Num0,
    Num1,
    Num2,
    Num3,
    Num4,
    Num5,
    Num6,
    Num7,
    Num8,
    Num9,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    Plus,
    Minus,
    Comma,
    Period,
    Space,
    Enter,
    Escape,
    Tab,
    Up,
    Down,
    Left,
    Right,
}

impl HotkeyKey {
    pub fn from_token(s: &str) -> Option<Self> {
        let upper = s.trim().to_ascii_uppercase();
        match upper.as_str() {
            "A" => Some(Self::A),
            "B" => Some(Self::B),
            "C" => Some(Self::C),
            "D" => Some(Self::D),
            "E" => Some(Self::E),
            "F" => Some(Self::F),
            "G" => Some(Self::G),
            "H" => Some(Self::H),
            "I" => Some(Self::I),
            "J" => Some(Self::J),
            "K" => Some(Self::K),
            "L" => Some(Self::L),
            "M" => Some(Self::M),
            "N" => Some(Self::N),
            "O" => Some(Self::O),
            "P" => Some(Self::P),
            "Q" => Some(Self::Q),
            "R" => Some(Self::R),
            "S" => Some(Self::S),
            "T" => Some(Self::T),
            "U" => Some(Self::U),
            "V" => Some(Self::V),
            "W" => Some(Self::W),
            "X" => Some(Self::X),
            "Y" => Some(Self::Y),
            "Z" => Some(Self::Z),
            "0" | "NUM0" => Some(Self::Num0),
            "1" | "NUM1" => Some(Self::Num1),
            "2" | "NUM2" => Some(Self::Num2),
            "3" | "NUM3" => Some(Self::Num3),
            "4" | "NUM4" => Some(Self::Num4),
            "5" | "NUM5" => Some(Self::Num5),
            "6" | "NUM6" => Some(Self::Num6),
            "7" | "NUM7" => Some(Self::Num7),
            "8" | "NUM8" => Some(Self::Num8),
            "9" | "NUM9" => Some(Self::Num9),
            "F1" => Some(Self::F1),
            "F2" => Some(Self::F2),
            "F3" => Some(Self::F3),
            "F4" => Some(Self::F4),
            "F5" => Some(Self::F5),
            "F6" => Some(Self::F6),
            "F7" => Some(Self::F7),
            "F8" => Some(Self::F8),
            "F9" => Some(Self::F9),
            "F10" => Some(Self::F10),
            "F11" => Some(Self::F11),
            "F12" => Some(Self::F12),
            "PLUS" | "+" | "EQUALS" => Some(Self::Plus),
            "MINUS" | "-" => Some(Self::Minus),
            "COMMA" | "," => Some(Self::Comma),
            "PERIOD" | "." => Some(Self::Period),
            "SPACE" => Some(Self::Space),
            "ENTER" | "RETURN" => Some(Self::Enter),
            "ESC" | "ESCAPE" => Some(Self::Escape),
            "TAB" => Some(Self::Tab),
            "UP" | "ARROWUP" => Some(Self::Up),
            "DOWN" | "ARROWDOWN" => Some(Self::Down),
            "LEFT" | "ARROWLEFT" => Some(Self::Left),
            "RIGHT" | "ARROWRIGHT" => Some(Self::Right),
            _ => None,
        }
    }

    pub fn as_token(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
            Self::C => "C",
            Self::D => "D",
            Self::E => "E",
            Self::F => "F",
            Self::G => "G",
            Self::H => "H",
            Self::I => "I",
            Self::J => "J",
            Self::K => "K",
            Self::L => "L",
            Self::M => "M",
            Self::N => "N",
            Self::O => "O",
            Self::P => "P",
            Self::Q => "Q",
            Self::R => "R",
            Self::S => "S",
            Self::T => "T",
            Self::U => "U",
            Self::V => "V",
            Self::W => "W",
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Z",
            Self::Num0 => "0",
            Self::Num1 => "1",
            Self::Num2 => "2",
            Self::Num3 => "3",
            Self::Num4 => "4",
            Self::Num5 => "5",
            Self::Num6 => "6",
            Self::Num7 => "7",
            Self::Num8 => "8",
            Self::Num9 => "9",
            Self::F1 => "F1",
            Self::F2 => "F2",
            Self::F3 => "F3",
            Self::F4 => "F4",
            Self::F5 => "F5",
            Self::F6 => "F6",
            Self::F7 => "F7",
            Self::F8 => "F8",
            Self::F9 => "F9",
            Self::F10 => "F10",
            Self::F11 => "F11",
            Self::F12 => "F12",
            Self::Plus => "Plus",
            Self::Minus => "Minus",
            Self::Comma => "Comma",
            Self::Period => "Period",
            Self::Space => "Space",
            Self::Enter => "Enter",
            Self::Escape => "Escape",
            Self::Tab => "Tab",
            Self::Up => "Up",
            Self::Down => "Down",
            Self::Left => "Left",
            Self::Right => "Right",
        }
    }

    pub fn to_egui_key(self) -> Option<eframe::egui::Key> {
        use eframe::egui::Key;
        Some(match self {
            Self::A => Key::A,
            Self::B => Key::B,
            Self::C => Key::C,
            Self::D => Key::D,
            Self::E => Key::E,
            Self::F => Key::F,
            Self::G => Key::G,
            Self::H => Key::H,
            Self::I => Key::I,
            Self::J => Key::J,
            Self::K => Key::K,
            Self::L => Key::L,
            Self::M => Key::M,
            Self::N => Key::N,
            Self::O => Key::O,
            Self::P => Key::P,
            Self::Q => Key::Q,
            Self::R => Key::R,
            Self::S => Key::S,
            Self::T => Key::T,
            Self::U => Key::U,
            Self::V => Key::V,
            Self::W => Key::W,
            Self::X => Key::X,
            Self::Y => Key::Y,
            Self::Z => Key::Z,
            Self::Num0 => Key::Num0,
            Self::Num1 => Key::Num1,
            Self::Num2 => Key::Num2,
            Self::Num3 => Key::Num3,
            Self::Num4 => Key::Num4,
            Self::Num5 => Key::Num5,
            Self::Num6 => Key::Num6,
            Self::Num7 => Key::Num7,
            Self::Num8 => Key::Num8,
            Self::Num9 => Key::Num9,
            Self::F1 => Key::F1,
            Self::F2 => Key::F2,
            Self::F3 => Key::F3,
            Self::F4 => Key::F4,
            Self::F5 => Key::F5,
            Self::F6 => Key::F6,
            Self::F7 => Key::F7,
            Self::F8 => Key::F8,
            Self::F9 => Key::F9,
            Self::F10 => Key::F10,
            Self::F11 => Key::F11,
            Self::F12 => Key::F12,
            Self::Plus => Key::Plus,
            Self::Minus => Key::Minus,
            Self::Comma => Key::Comma,
            Self::Period => Key::Period,
            Self::Space => Key::Space,
            Self::Enter => Key::Enter,
            Self::Escape => Key::Escape,
            Self::Tab => Key::Tab,
            Self::Up => Key::ArrowUp,
            Self::Down => Key::ArrowDown,
            Self::Left => Key::ArrowLeft,
            Self::Right => Key::ArrowRight,
        })
    }

    pub fn from_egui_key(key: eframe::egui::Key) -> Option<Self> {
        use eframe::egui::Key;
        Some(match key {
            Key::A => Self::A,
            Key::B => Self::B,
            Key::C => Self::C,
            Key::D => Self::D,
            Key::E => Self::E,
            Key::F => Self::F,
            Key::G => Self::G,
            Key::H => Self::H,
            Key::I => Self::I,
            Key::J => Self::J,
            Key::K => Self::K,
            Key::L => Self::L,
            Key::M => Self::M,
            Key::N => Self::N,
            Key::O => Self::O,
            Key::P => Self::P,
            Key::Q => Self::Q,
            Key::R => Self::R,
            Key::S => Self::S,
            Key::T => Self::T,
            Key::U => Self::U,
            Key::V => Self::V,
            Key::W => Self::W,
            Key::X => Self::X,
            Key::Y => Self::Y,
            Key::Z => Self::Z,
            Key::Num0 => Self::Num0,
            Key::Num1 => Self::Num1,
            Key::Num2 => Self::Num2,
            Key::Num3 => Self::Num3,
            Key::Num4 => Self::Num4,
            Key::Num5 => Self::Num5,
            Key::Num6 => Self::Num6,
            Key::Num7 => Self::Num7,
            Key::Num8 => Self::Num8,
            Key::Num9 => Self::Num9,
            Key::F1 => Self::F1,
            Key::F2 => Self::F2,
            Key::F3 => Self::F3,
            Key::F4 => Self::F4,
            Key::F5 => Self::F5,
            Key::F6 => Self::F6,
            Key::F7 => Self::F7,
            Key::F8 => Self::F8,
            Key::F9 => Self::F9,
            Key::F10 => Self::F10,
            Key::F11 => Self::F11,
            Key::F12 => Self::F12,
            Key::Plus | Key::Equals => Self::Plus,
            Key::Minus => Self::Minus,
            Key::Comma => Self::Comma,
            Key::Period => Self::Period,
            Key::Space => Self::Space,
            Key::Enter => Self::Enter,
            Key::Escape => Self::Escape,
            Key::Tab => Self::Tab,
            Key::ArrowUp => Self::Up,
            Key::ArrowDown => Self::Down,
            Key::ArrowLeft => Self::Left,
            Key::ArrowRight => Self::Right,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HotkeyCombo {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: HotkeyKey,
}

impl HotkeyCombo {
    pub fn parse(input: &str) -> Option<Self> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return None;
        }
        let mut ctrl = false;
        let mut alt = false;
        let mut shift = false;
        let mut key: Option<HotkeyKey> = None;

        // Handle bare "+" or "Ctrl++" edge cases
        let parts: Vec<&str> = if trimmed == "+" {
            vec!["+"]
        } else {
            trimmed.split('+').collect()
        };

        for (idx, raw) in parts.iter().enumerate() {
            let part = raw.trim();
            if part.is_empty() && idx == parts.len() - 1 && parts.len() >= 2 {
                // Trailing '+' like "Ctrl++"
                key = Some(HotkeyKey::Plus);
                continue;
            }
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => ctrl = true,
                "alt" => alt = true,
                "shift" => shift = true,
                _ => {
                    key = HotkeyKey::from_token(part);
                }
            }
        }

        key.map(|k| Self {
            ctrl,
            alt,
            shift,
            key: k,
        })
    }

    pub fn matches_input(&self, input: &eframe::egui::InputState) -> bool {
        let Some(egui_key) = self.key.to_egui_key() else {
            return false;
        };
        let key_pressed = if self.key == HotkeyKey::Plus {
            input.key_pressed(eframe::egui::Key::Plus)
                || input.key_pressed(eframe::egui::Key::Equals)
        } else {
            input.key_pressed(egui_key)
        };
        key_pressed
            && input.modifiers.ctrl == self.ctrl
            && input.modifiers.alt == self.alt
            && input.modifiers.shift == self.shift
    }
}

impl fmt::Display for HotkeyCombo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.ctrl {
            f.write_str("Ctrl+")?;
        }
        if self.alt {
            f.write_str("Alt+")?;
        }
        if self.shift {
            f.write_str("Shift+")?;
        }
        f.write_str(self.key.as_token())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeysConfig {
    pub toggle_fullscreen: String,
    pub toggle_clean_ui: String,
    pub toggle_recording: String,
    pub take_snapshot: String,
    pub toggle_monitor_mute: String,
    pub zoom_in: String,
    pub zoom_out: String,
    pub zoom_reset: String,
    pub toggle_always_on_top: String,
    pub toggle_settings: String,
    pub toggle_osd: String,
    pub toggle_background_mask: String,
    pub toggle_switcher: String,
    pub toggle_switcher_dock: String,
    pub quick_switch_1: String,
    pub quick_switch_2: String,
    pub quick_switch_3: String,
    pub quick_switch_4: String,
    pub quick_switch_5: String,
    pub quick_switch_6: String,
    pub quick_switch_7: String,
    pub quick_switch_8: String,
    pub quick_switch_9: String,
}

impl Default for HotkeysConfig {
    fn default() -> Self {
        Self {
            toggle_fullscreen: "F11".into(),
            toggle_clean_ui: "H".into(),
            toggle_recording: "F9".into(),
            take_snapshot: "F12".into(),
            toggle_monitor_mute: "M".into(),
            zoom_in: "Ctrl+Plus".into(),
            zoom_out: "Ctrl+Minus".into(),
            zoom_reset: "Ctrl+0".into(),
            toggle_always_on_top: "Ctrl+T".into(),
            toggle_settings: "Ctrl+Comma".into(),
            toggle_osd: "F3".into(),
            toggle_background_mask: "Ctrl+B".into(),
            toggle_switcher: "Ctrl+Space".into(),
            toggle_switcher_dock: "Ctrl+Shift+S".into(),
            quick_switch_1: "Ctrl+1".into(),
            quick_switch_2: "Ctrl+2".into(),
            quick_switch_3: "Ctrl+3".into(),
            quick_switch_4: "Ctrl+4".into(),
            quick_switch_5: "Ctrl+5".into(),
            quick_switch_6: "Ctrl+6".into(),
            quick_switch_7: "Ctrl+7".into(),
            quick_switch_8: "Ctrl+8".into(),
            quick_switch_9: "Ctrl+9".into(),
        }
    }
}

impl HotkeysConfig {
    pub fn validate_and_normalize(&mut self) {
        let def = Self::default();
        let pairs = [
            (&mut self.toggle_fullscreen, &def.toggle_fullscreen),
            (&mut self.toggle_clean_ui, &def.toggle_clean_ui),
            (&mut self.toggle_recording, &def.toggle_recording),
            (&mut self.take_snapshot, &def.take_snapshot),
            (&mut self.toggle_monitor_mute, &def.toggle_monitor_mute),
            (&mut self.zoom_in, &def.zoom_in),
            (&mut self.zoom_out, &def.zoom_out),
            (&mut self.zoom_reset, &def.zoom_reset),
            (&mut self.toggle_always_on_top, &def.toggle_always_on_top),
            (&mut self.toggle_settings, &def.toggle_settings),
            (&mut self.toggle_osd, &def.toggle_osd),
            (
                &mut self.toggle_background_mask,
                &def.toggle_background_mask,
            ),
            (&mut self.toggle_switcher, &def.toggle_switcher),
            (&mut self.toggle_switcher_dock, &def.toggle_switcher_dock),
            (&mut self.quick_switch_1, &def.quick_switch_1),
            (&mut self.quick_switch_2, &def.quick_switch_2),
            (&mut self.quick_switch_3, &def.quick_switch_3),
            (&mut self.quick_switch_4, &def.quick_switch_4),
            (&mut self.quick_switch_5, &def.quick_switch_5),
            (&mut self.quick_switch_6, &def.quick_switch_6),
            (&mut self.quick_switch_7, &def.quick_switch_7),
            (&mut self.quick_switch_8, &def.quick_switch_8),
            (&mut self.quick_switch_9, &def.quick_switch_9),
        ];
        for (slot, fallback) in pairs {
            if slot.trim().eq_ignore_ascii_case("none") {
                *slot = "None".to_string();
            } else if let Some(parsed) = HotkeyCombo::parse(slot) {
                *slot = parsed.to_string();
            } else {
                *slot = fallback.clone();
            }
        }
    }

    pub fn quick_switch_bindings(&self) -> [&str; 9] {
        [
            &self.quick_switch_1,
            &self.quick_switch_2,
            &self.quick_switch_3,
            &self.quick_switch_4,
            &self.quick_switch_5,
            &self.quick_switch_6,
            &self.quick_switch_7,
            &self.quick_switch_8,
            &self.quick_switch_9,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_format_combos() {
        let cases = [
            ("F11", "F11"),
            ("ctrl+plus", "Ctrl+Plus"),
            ("Ctrl+Comma", "Ctrl+Comma"),
            ("ctrl+shift+0", "Ctrl+Shift+0"),
            ("h", "H"),
            ("Ctrl+1", "Ctrl+1"),
        ];
        for (raw, expected) in cases {
            let parsed = HotkeyCombo::parse(raw).expect("valid hotkey");
            assert_eq!(parsed.to_string(), expected);
        }
    }

    #[test]
    fn invalid_hotkey_falls_back_on_validate() {
        let mut cfg = HotkeysConfig {
            toggle_fullscreen: "not_a_key".into(),
            ..Default::default()
        };
        cfg.validate_and_normalize();
        assert_eq!(cfg.toggle_fullscreen, "F11");
    }
}
