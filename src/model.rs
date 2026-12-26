//! Platform-independent description of everything QuickDeck can show or change.

use serde::{Deserialize, Serialize};

pub const SPEED_MIN: u8 = 1;
pub const SPEED_MAX: u8 = 20;
/// `WHEEL_PAGESCROLL`: one wheel notch scrolls a whole page.
pub const SCROLL_PAGE: u32 = u32::MAX;
pub const SCROLL_MAX: u32 = 100;
pub const KEY_DELAY_MAX: u32 = 3;
pub const KEY_RATE_MAX: u32 = 31;

/// Identifies one adjustable setting. Audio and brightness carry the exact
/// target they were built for, so an edit can never land on another device.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ControlId {
    PointerSpeed,
    ScrollLines,
    PrimaryButton,
    KeyRepeatDelay,
    KeyRepeatRate,
    /// Volume and mute of one Core Audio endpoint.
    Endpoint(String),
    /// Brightness of one display, by monitor key.
    Brightness(String),
}

impl ControlId {
    /// Input settings that Windows shares between every mouse or keyboard.
    pub fn is_shared_input(&self) -> bool {
        !matches!(self, Self::Endpoint(_) | Self::Brightness(_))
    }
}

/// Something the user placed on the quick panel.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PinTarget {
    Control(ControlId),
    /// A device, by [`crate::inventory::DeviceGroup::key`].
    Device(String),
}

/// A pin keeps the last known name so it stays readable while the device is away.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pin {
    pub target: PinTarget,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    AllMice,
    AllKeyboards,
    Endpoint,
    Display,
}

impl Scope {
    pub fn describe(self) -> &'static str {
        match self {
            Self::AllMice => "Shared by every mouse and touchpad connected to this PC.",
            Self::AllKeyboards => "Shared by every keyboard connected to this PC.",
            Self::Endpoint => "Changes this audio device only, not the Windows default.",
            Self::Display => "Changes this display only.",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Range {
        min: u32,
        max: u32,
    },
    /// Only these levels are accepted by the hardware.
    Levels(Vec<u8>),
    Choice(Vec<(u32, &'static str)>),
    /// 0–100 % plus an independent mute flag.
    Volume {
        muted: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Availability {
    Ready,
    Loading,
    /// The target exists in preferences but Windows does not report it now.
    Missing,
    Unsupported(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    pub id: ControlId,
    pub label: String,
    pub scope: Scope,
    pub kind: Kind,
    pub value: u32,
    pub availability: Availability,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ControlError {
    /// The endpoint or display went away; the edit was dropped.
    TargetGone,
    OutOfRange,
    /// Windows accepted the call but reports a different value.
    NotApplied,
    Os(String),
}

impl std::fmt::Display for ControlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TargetGone => f.write_str("The device disconnected, so nothing was changed."),
            Self::OutOfRange => f.write_str("That value is outside the range Windows supports."),
            Self::NotApplied => f.write_str("Windows kept a different value."),
            Self::Os(m) => write!(f, "Windows refused the change: {m}"),
        }
    }
}

/// Rejects anything outside the documented 1–20 range.
pub fn checked_speed(value: i64) -> Result<u8, ControlError> {
    u8::try_from(value)
        .ok()
        .filter(|v| (SPEED_MIN..=SPEED_MAX).contains(v))
        .ok_or(ControlError::OutOfRange)
}

pub fn percent_to_scalar(percent: u8) -> f32 {
    f32::from(percent.min(100)) / 100.0
}

pub fn scalar_to_percent(scalar: f32) -> u8 {
    if scalar.is_finite() {
        (scalar.clamp(0.0, 1.0) * 100.0).round() as u8
    } else {
        0
    }
}

/// The supported level closest to `wanted`, or `None` when there are no levels.
pub fn nearest_level(levels: &[u8], wanted: u8) -> Option<u8> {
    levels
        .iter()
        .copied()
        .min_by_key(|l| (l.abs_diff(wanted), *l))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_bounds() {
        assert_eq!(checked_speed(1), Ok(1));
        assert_eq!(checked_speed(20), Ok(20));
        for bad in [0, 21, -1, 256, 257, i64::MAX] {
            assert_eq!(checked_speed(bad), Err(ControlError::OutOfRange), "{bad}");
        }
    }

    #[test]
    fn percent_round_trips_exactly() {
        for p in 0..=100 {
            assert_eq!(scalar_to_percent(percent_to_scalar(p)), p);
        }
    }

    #[test]
    fn percent_conversion_clamps_bad_input() {
        assert_eq!(percent_to_scalar(200), 1.0);
        assert_eq!(scalar_to_percent(-0.5), 0);
        assert_eq!(scalar_to_percent(7.0), 100);
        assert_eq!(scalar_to_percent(f32::NAN), 0);
        assert_eq!(scalar_to_percent(0.005), 1);
    }

    #[test]
    fn brightness_snaps_to_supported_levels() {
        assert_eq!(nearest_level(&[0, 25, 50, 75, 100], 60), Some(50));
        assert_eq!(nearest_level(&[0, 25, 50, 75, 100], 100), Some(100));
        assert_eq!(nearest_level(&[], 10), None);
    }

    #[test]
    fn control_ids_survive_serialization() {
        for id in [
            ControlId::PointerSpeed,
            ControlId::Endpoint("{0.0.0}.{a}".into()),
        ] {
            let json = serde_json::to_string(&id).unwrap();
            assert_eq!(serde_json::from_str::<ControlId>(&json).unwrap(), id);
        }
    }
}
