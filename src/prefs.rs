//! QuickDeck's own preferences. Windows settings are never stored here,
//! and loading preferences never changes a Windows setting.

use std::{fs, io, path::PathBuf};

use serde::{Deserialize, Serialize};

use crate::{
    hotkey::Hotkey,
    model::{Pin, PinTarget, SPEED_MAX, SPEED_MIN},
};

pub const PRESET_COUNT: usize = 3;
const MAX_NAME: usize = 14;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    pub speed: u8,
    #[serde(default)]
    pub hotkey: Option<Hotkey>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub presets: Vec<Preset>,
    pub panel_hotkey: Option<Hotkey>,
    pub theme: ThemeChoice,
    pub pins: Vec<Pin>,
    pub show_system_devices: bool,
    /// The introduction was dismissed.
    pub welcomed: bool,
    /// QuickDeck has run before, so a background start stays in the tray.
    pub launched: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            presets: default_presets(),
            panel_hotkey: Some(Hotkey::DEFAULT_PANEL),
            theme: ThemeChoice::System,
            pins: Vec::new(),
            show_system_devices: false,
            welcomed: false,
            launched: false,
        }
    }
}

fn default_presets() -> Vec<Preset> {
    [("Slow", 6), ("Standard", 10), ("Fast", 14)]
        .into_iter()
        .map(|(name, speed)| Preset {
            name: name.into(),
            speed,
            hotkey: None,
        })
        .collect()
}

impl Prefs {
    /// Repairs hand-edited or older files so the rest of the app can trust them.
    fn normalized(mut self) -> Self {
        let defaults = default_presets();
        self.presets.truncate(PRESET_COUNT);
        let have = self.presets.len();
        self.presets.extend(defaults.iter().skip(have).cloned());
        for (preset, default) in self.presets.iter_mut().zip(&defaults) {
            preset.speed = preset.speed.clamp(SPEED_MIN, SPEED_MAX);
            preset.name = clean_name(&preset.name, &default.name);
            preset.hotkey = preset.hotkey.filter(|h| h.is_usable());
        }
        self.panel_hotkey = self.panel_hotkey.filter(|h| h.is_usable());
        let mut seen = std::collections::HashSet::new();
        self.pins.retain(|p| seen.insert(p.target.clone()));
        self
    }

    pub fn rename_preset(&mut self, index: usize, name: &str) {
        if let Some(p) = self.presets.get_mut(index) {
            p.name = clean_name(name, &p.name);
        }
    }

    pub fn save_speed_to_preset(&mut self, index: usize, speed: u8) {
        if let Some(p) = self.presets.get_mut(index) {
            p.speed = speed.clamp(SPEED_MIN, SPEED_MAX);
        }
    }

    pub fn is_pinned(&self, target: &PinTarget) -> bool {
        self.pins.iter().any(|p| &p.target == target)
    }

    pub fn toggle_pin(&mut self, target: PinTarget, name: &str) {
        if self.is_pinned(&target) {
            self.pins.retain(|p| p.target != target);
        } else {
            self.pins.push(Pin {
                target,
                name: name.into(),
            });
        }
    }

    /// Moves a pin by one place; does nothing at either end.
    pub fn move_pin(&mut self, index: usize, down: bool) {
        let other = if down {
            index.checked_add(1)
        } else {
            index.checked_sub(1)
        };
        if let Some(other) = other
            && other < self.pins.len()
            && index < self.pins.len()
        {
            self.pins.swap(index, other);
        }
    }

    /// Name of the QuickDeck action already using `hotkey`, ignoring `slot`.
    pub fn hotkey_owner(&self, hotkey: Hotkey, slot: HotkeySlot) -> Option<String> {
        if slot != HotkeySlot::Panel && self.panel_hotkey == Some(hotkey) {
            return Some("the quick panel".into());
        }
        self.presets
            .iter()
            .enumerate()
            .find(|(i, p)| slot != HotkeySlot::Preset(*i) && p.hotkey == Some(hotkey))
            .map(|(_, p)| format!("“{}”", p.name))
    }

    pub fn hotkey(&self, slot: HotkeySlot) -> Option<Hotkey> {
        match slot {
            HotkeySlot::Panel => self.panel_hotkey,
            HotkeySlot::Preset(i) => self.presets.get(i).and_then(|p| p.hotkey),
        }
    }

    pub fn set_hotkey(&mut self, slot: HotkeySlot, hotkey: Option<Hotkey>) {
        match slot {
            HotkeySlot::Panel => self.panel_hotkey = hotkey,
            HotkeySlot::Preset(i) => {
                if let Some(p) = self.presets.get_mut(i) {
                    p.hotkey = hotkey;
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HotkeySlot {
    Panel,
    Preset(usize),
}

fn clean_name(name: &str, fallback: &str) -> String {
    let name: String = name
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME)
        .collect();
    if name.is_empty() {
        fallback.into()
    } else {
        name
    }
}

/// Reads and writes the preferences file.
pub struct Store {
    path: PathBuf,
}

impl Store {
    pub fn new(folder: PathBuf) -> Self {
        Self {
            path: folder.join("preferences.json"),
        }
    }

    /// `%LOCALAPPDATA%\QuickDeck`.
    pub fn default_location() -> Option<Self> {
        std::env::var_os("LOCALAPPDATA").map(|p| Self::new(PathBuf::from(p).join("QuickDeck")))
    }

    /// Returns defaults when there is no file. A damaged file is set aside, not deleted.
    pub fn load(&self) -> (Prefs, Option<String>) {
        let text = match fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return (Prefs::default(), None),
            Err(e) => {
                return (
                    Prefs::default(),
                    Some(format!("Preferences could not be read: {e}")),
                );
            }
        };
        match serde_json::from_str::<Prefs>(&text) {
            Ok(prefs) => (prefs.normalized(), None),
            Err(_) => {
                let _ = fs::rename(&self.path, self.path.with_extension("damaged.json"));
                let note =
                    "Preferences were damaged, so defaults are in use. The old file was kept.";
                (Prefs::default(), Some(note.into()))
            }
        }
    }

    /// Writes to a temporary file first so a crash cannot truncate the real one.
    pub fn save(&self, prefs: &Prefs) -> io::Result<()> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = self.path.with_extension("tmp");
        fs::write(&tmp, serde_json::to_string_pretty(prefs)?)?;
        fs::rename(&tmp, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ControlId;

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("quickdeck-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn pin(id: &str) -> PinTarget {
        PinTarget::Device(id.into())
    }

    #[test]
    fn defaults_match_the_documented_examples() {
        let speeds: Vec<_> = Prefs::default()
            .presets
            .iter()
            .map(|p| (p.name.clone(), p.speed))
            .collect();
        assert_eq!(
            speeds,
            [
                ("Slow".into(), 6),
                ("Standard".into(), 10),
                ("Fast".into(), 14)
            ]
        );
    }

    #[test]
    fn pins_and_order_survive_a_restart() {
        let dir = temp("pins");
        let store = Store::new(dir.clone());
        let mut p = store.load().0;
        p.toggle_pin(PinTarget::Control(ControlId::ScrollLines), "Scroll");
        p.toggle_pin(pin("a"), "A");
        p.toggle_pin(pin("b"), "B");
        p.move_pin(2, false);
        p.move_pin(0, false);
        p.move_pin(2, true);
        store.save(&p).unwrap();
        let again = Store::new(dir.clone()).load().0;
        let names: Vec<_> = again.pins.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Scroll", "B", "A"]);
        assert_eq!(again, p);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn toggling_a_pin_twice_removes_it() {
        let mut p = Prefs::default();
        p.toggle_pin(pin("a"), "A");
        assert!(p.is_pinned(&pin("a")));
        p.toggle_pin(pin("a"), "A");
        assert!(p.pins.is_empty());
    }

    #[test]
    fn preset_edits_are_validated() {
        let mut p = Prefs::default();
        p.save_speed_to_preset(1, 12);
        p.save_speed_to_preset(2, 99);
        p.save_speed_to_preset(9, 5);
        p.rename_preset(0, "  Photo work and more words ");
        p.rename_preset(1, "   ");
        assert_eq!((p.presets[1].speed, p.presets[2].speed), (12, 20));
        assert_eq!(p.presets[0].name, "Photo work and");
        assert_eq!(p.presets[1].name, "Standard");
    }

    #[test]
    fn damaged_or_partial_files_are_repaired() {
        let dir = temp("damaged");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("preferences.json"), "{ nope").unwrap();
        let store = Store::new(dir.clone());
        let (prefs, note) = store.load();
        assert_eq!(prefs, Prefs::default());
        assert!(note.is_some());
        assert!(dir.join("preferences.damaged.json").exists());

        fs::write(
            dir.join("preferences.json"),
            r#"{"presets":[{"name":"","speed":0}],"pins":[{"target":{"Device":"a"},"name":"A"},{"target":{"Device":"a"},"name":"A"}]}"#,
        )
        .unwrap();
        let prefs = store.load().0;
        assert_eq!(prefs.presets.len(), PRESET_COUNT);
        assert_eq!(
            (prefs.presets[0].name.as_str(), prefs.presets[0].speed),
            ("Slow", 1)
        );
        assert_eq!(prefs.pins.len(), 1);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn hotkey_conflicts_inside_quickdeck_are_found() {
        let mut p = Prefs::default();
        let k = Hotkey::DEFAULT_PANEL;
        assert_eq!(p.hotkey_owner(k, HotkeySlot::Panel), None);
        assert_eq!(
            p.hotkey_owner(k, HotkeySlot::Preset(0)).as_deref(),
            Some("the quick panel")
        );
        p.set_hotkey(HotkeySlot::Panel, None);
        p.set_hotkey(HotkeySlot::Preset(2), Some(k));
        assert_eq!(
            p.hotkey_owner(k, HotkeySlot::Preset(0)).as_deref(),
            Some("“Fast”")
        );
        assert_eq!(p.hotkey_owner(k, HotkeySlot::Preset(2)), None);
    }
}
