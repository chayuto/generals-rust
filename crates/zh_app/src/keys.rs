//! A `winit` key to the reference's key code (`KeyDefs.h`).

use winit::keyboard::KeyCode;
use zh_assets::client_ini::command_map::KEY_NAMES;
use zh_client_core::input::{KEY_LALT, KEY_LCTRL, KEY_LSHIFT, KEY_RALT, KEY_RCTRL, KEY_RSHIFT};
use zh_client_core::meta_tables::KEY_CODES;

/// The code of a key name of the command map (`KEY_A`, `KEY_F5`, ...).
pub fn code_of(name: &str) -> Option<u8> {
    KEY_NAMES
        .iter()
        .position(|n| *n == name)
        .map(|i| KEY_CODES[i])
}

/// The reference's code for a physical key, or `None` for a key the game has no code for.
pub fn key_code(key: KeyCode) -> Option<u8> {
    use KeyCode as K;
    let name = match key {
        K::ShiftLeft => return Some(KEY_LSHIFT),
        K::ShiftRight => return Some(KEY_RSHIFT),
        K::ControlLeft => return Some(KEY_LCTRL),
        K::ControlRight => return Some(KEY_RCTRL),
        K::AltLeft => return Some(KEY_LALT),
        K::AltRight => return Some(KEY_RALT),
        K::ArrowUp => "KEY_UP",
        K::ArrowDown => "KEY_DOWN",
        K::ArrowLeft => "KEY_LEFT",
        K::ArrowRight => "KEY_RIGHT",
        K::Escape => "KEY_ESC",
        K::Space => "KEY_SPACE",
        K::Enter => "KEY_ENTER",
        K::Tab => "KEY_TAB",
        K::Backspace => "KEY_BACKSPACE",
        K::Delete => "KEY_DEL",
        K::Insert => "KEY_INS",
        K::Home => "KEY_HOME",
        K::End => "KEY_END",
        K::PageUp => "KEY_PGUP",
        K::PageDown => "KEY_PGDN",
        K::Minus => "KEY_MINUS",
        K::Equal => "KEY_EQUAL",
        K::Comma => "KEY_COMMA",
        K::Period => "KEY_PERIOD",
        K::Slash => "KEY_SLASH",
        K::Backslash => "KEY_BACKSLASH",
        K::Semicolon => "KEY_SEMICOLON",
        K::Quote => "KEY_APOSTROPHE",
        K::BracketLeft => "KEY_LBRACKET",
        K::BracketRight => "KEY_RBRACKET",
        K::Backquote => "KEY_TICK",
        other => {
            // `KeyA` is `KEY_A`, `Digit1` is `KEY_1`, `F5` is `KEY_F5`, `Numpad1` is `KEY_KP1`.
            let debug = format!("{other:?}");
            let name = if let Some(rest) = debug.strip_prefix("Key") {
                format!("KEY_{rest}")
            } else if let Some(rest) = debug.strip_prefix("Digit") {
                format!("KEY_{rest}")
            } else if let Some(rest) = debug.strip_prefix("Numpad") {
                format!("KEY_KP{rest}")
            } else {
                format!("KEY_{debug}")
            };
            return code_of(&name);
        }
    };
    code_of(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zh_client_core::input::{
        KEY_A, KEY_DOWN, KEY_ESC, KEY_F1, KEY_LEFT, KEY_RIGHT, KEY_SPACE, KEY_UP,
    };

    #[test]
    fn keys_map_to_the_reference_codes() {
        assert_eq!(key_code(KeyCode::KeyA), Some(KEY_A));
        assert_eq!(key_code(KeyCode::ArrowUp), Some(KEY_UP));
        assert_eq!(key_code(KeyCode::ArrowDown), Some(KEY_DOWN));
        assert_eq!(key_code(KeyCode::ArrowLeft), Some(KEY_LEFT));
        assert_eq!(key_code(KeyCode::ArrowRight), Some(KEY_RIGHT));
        assert_eq!(key_code(KeyCode::Escape), Some(KEY_ESC));
        assert_eq!(key_code(KeyCode::Space), Some(KEY_SPACE));
        assert_eq!(key_code(KeyCode::F1), Some(KEY_F1));
        assert_eq!(key_code(KeyCode::ShiftLeft), Some(KEY_LSHIFT));
        assert!(key_code(KeyCode::Digit5).is_some());
        assert!(key_code(KeyCode::Numpad1).is_some());
        assert_eq!(key_code(KeyCode::MediaPlayPause), None);
    }
}
