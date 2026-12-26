//! Global shortcut definitions, independent of how Windows registers them.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Windows virtual-key code.
    pub vk: u16,
}

const VK_F1: u16 = 0x70;
const VK_F12: u16 = 0x7B;
const VK_F24: u16 = 0x87;

impl Hotkey {
    /// Ctrl+Alt+Shift+Q. Plain Ctrl+Alt is AltGr on many layouts, so it is avoided.
    pub const DEFAULT_PANEL: Self = Self {
        ctrl: true,
        alt: true,
        shift: true,
        vk: b'Q' as u16,
    };

    /// Requires Ctrl or Alt, except for function keys. F12 alone is reserved for debuggers.
    pub fn is_usable(&self) -> bool {
        let function = (VK_F1..=VK_F24).contains(&self.vk);
        let known = key_name(self.vk).is_some();
        known && (self.ctrl || self.alt || (function && self.vk != VK_F12))
    }
}

impl std::fmt::Display for Hotkey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (on, name) in [
            (self.ctrl, "Ctrl+"),
            (self.alt, "Alt+"),
            (self.shift, "Shift+"),
        ] {
            if on {
                f.write_str(name)?;
            }
        }
        f.write_str(&key_name(self.vk).unwrap_or_else(|| "Unknown".into()))
    }
}

fn key_name(vk: u16) -> Option<String> {
    Some(match vk {
        0x30..=0x39 | 0x41..=0x5A => char::from(vk as u8).to_string(),
        VK_F1..=VK_F24 => format!("F{}", vk - VK_F1 + 1),
        0x20 => "Space".into(),
        0x21 => "Page Up".into(),
        0x22 => "Page Down".into(),
        0x23 => "End".into(),
        0x24 => "Home".into(),
        0x25 => "Left".into(),
        0x26 => "Up".into(),
        0x27 => "Right".into(),
        0x28 => "Down".into(),
        0x2D => "Insert".into(),
        _ => return None,
    })
}

/// Maps the UI toolkit's key to a virtual-key code; `None` for keys we do not offer.
pub fn vk_from_key(key: eframe::egui::Key) -> Option<u16> {
    use eframe::egui::Key;
    let name = key.name();
    let bytes = name.as_bytes();
    if bytes.len() == 1 && (bytes[0].is_ascii_uppercase() || bytes[0].is_ascii_digit()) {
        return Some(u16::from(bytes[0]));
    }
    if let Some(n) = name.strip_prefix('F').and_then(|n| n.parse::<u16>().ok())
        && (1..=24).contains(&n)
    {
        return Some(VK_F1 + n - 1);
    }
    Some(match key {
        Key::Space => 0x20,
        Key::PageUp => 0x21,
        Key::PageDown => 0x22,
        Key::End => 0x23,
        Key::Home => 0x24,
        Key::ArrowLeft => 0x25,
        Key::ArrowUp => 0x26,
        Key::ArrowRight => 0x27,
        Key::ArrowDown => 0x28,
        Key::Insert => 0x2D,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Key;

    #[test]
    fn names_are_readable() {
        assert_eq!(Hotkey::DEFAULT_PANEL.to_string(), "Ctrl+Alt+Shift+Q");
        let f = Hotkey {
            ctrl: false,
            alt: true,
            shift: false,
            vk: VK_F24,
        };
        assert_eq!(f.to_string(), "Alt+F24");
    }

    #[test]
    fn plain_typing_keys_are_rejected() {
        let base = Hotkey {
            ctrl: false,
            alt: false,
            shift: true,
            vk: u16::from(b'A'),
        };
        assert!(!base.is_usable());
        assert!(Hotkey { ctrl: true, ..base }.is_usable());
        assert!(
            Hotkey {
                vk: VK_F1 + 8,
                ..base
            }
            .is_usable()
        );
        assert!(!Hotkey { vk: VK_F12, ..base }.is_usable());
        assert!(
            !Hotkey {
                ctrl: true,
                vk: 0xFF,
                ..base
            }
            .is_usable()
        );
    }

    #[test]
    fn toolkit_keys_map_to_virtual_keys() {
        assert_eq!(vk_from_key(Key::Q), Some(0x51));
        assert_eq!(vk_from_key(Key::Num7), Some(0x37));
        assert_eq!(vk_from_key(Key::F10), Some(0x79));
        assert_eq!(vk_from_key(Key::F), Some(0x46));
        assert_eq!(vk_from_key(Key::Escape), None);
    }
}
