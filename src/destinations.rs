//! Allowlist of documented Windows Settings pages. Nothing else is ever launched,
//! so text reported by a device can never become a command.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Destination {
    Mouse,
    Touchpad,
    Keyboard,
    Sound,
    VolumeMixer,
    Display,
    Bluetooth,
    ConnectedDevices,
    Printers,
    Camera,
    Usb,
    Storage,
    Network,
}

impl Destination {
    pub const ALL: [Self; 13] = [
        Self::Mouse,
        Self::Touchpad,
        Self::Keyboard,
        Self::Sound,
        Self::VolumeMixer,
        Self::Display,
        Self::Bluetooth,
        Self::ConnectedDevices,
        Self::Printers,
        Self::Camera,
        Self::Usb,
        Self::Storage,
        Self::Network,
    ];

    pub fn uri(self) -> &'static str {
        match self {
            Self::Mouse => "ms-settings:mousetouchpad",
            Self::Touchpad => "ms-settings:devices-touchpad",
            Self::Keyboard => "ms-settings:easeofaccess-keyboard",
            Self::Sound => "ms-settings:sound",
            Self::VolumeMixer => "ms-settings:apps-volume",
            Self::Display => "ms-settings:display",
            Self::Bluetooth => "ms-settings:bluetooth",
            Self::ConnectedDevices => "ms-settings:connecteddevices",
            Self::Printers => "ms-settings:printers",
            Self::Camera => "ms-settings:camera",
            Self::Usb => "ms-settings:usb",
            Self::Storage => "ms-settings:storagesense",
            Self::Network => "ms-settings:network",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Mouse => "Mouse settings",
            Self::Touchpad => "Touchpad settings",
            Self::Keyboard => "Keyboard settings",
            Self::Sound => "Sound settings",
            Self::VolumeMixer => "Volume mixer",
            Self::Display => "Display settings",
            Self::Bluetooth => "Bluetooth settings",
            Self::ConnectedDevices => "Connected devices",
            Self::Printers => "Printer settings",
            Self::Camera => "Camera settings",
            Self::Usb => "USB settings",
            Self::Storage => "Storage settings",
            Self::Network => "Network settings",
        }
    }
}

/// Opened when a specific page cannot be launched.
pub const FALLBACK_URI: &str = "ms-settings:";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_destination_is_a_plain_settings_uri() {
        for d in Destination::ALL {
            let page = d
                .uri()
                .strip_prefix("ms-settings:")
                .expect("settings scheme");
            assert!(!page.is_empty());
            assert!(
                page.chars().all(|c| c.is_ascii_lowercase() || c == '-'),
                "{page}"
            );
        }
    }
}
