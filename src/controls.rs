//! Builds a [`Control`] from the current state, so every screen shows the same facts.

use crate::{engine::View, model::*};

pub fn build(state: &View, id: &ControlId, fallback_name: &str) -> Control {
    let reading = state.readings.get(id).copied();
    let loading = |loaded: bool| {
        if loaded {
            Availability::Missing
        } else {
            Availability::Loading
        }
    };
    let ready = |otherwise: Availability| match reading {
        Some(_) => Availability::Ready,
        None => otherwise,
    };
    let value = reading.map_or(0, |r| r.value);
    let shared = |label: &str, scope, kind| Control {
        id: id.clone(),
        label: label.into(),
        scope,
        kind,
        value,
        availability: ready(Availability::Loading),
    };
    match id {
        ControlId::PointerSpeed => shared(
            "Pointer speed",
            Scope::AllMice,
            Kind::Range {
                min: u32::from(SPEED_MIN),
                max: u32::from(SPEED_MAX),
            },
        ),
        ControlId::ScrollLines => shared(
            "Wheel scroll",
            Scope::AllMice,
            Kind::Range {
                min: 1,
                max: SCROLL_MAX,
            },
        ),
        ControlId::PrimaryButton => shared(
            "Primary button",
            Scope::AllMice,
            Kind::Choice(vec![(0, "Left"), (1, "Right")]),
        ),
        ControlId::KeyRepeatDelay => shared(
            "Key repeat delay",
            Scope::AllKeyboards,
            Kind::Choice(vec![
                (0, "Shortest"),
                (1, "Short"),
                (2, "Long"),
                (3, "Longest"),
            ]),
        ),
        ControlId::KeyRepeatRate => shared(
            "Key repeat rate",
            Scope::AllKeyboards,
            Kind::Range {
                min: 0,
                max: KEY_RATE_MAX,
            },
        ),
        ControlId::Endpoint(e) => {
            let endpoint = state.audio.endpoint(e);
            let availability = match endpoint {
                Some(e) if e.unsupported.is_some() => {
                    Availability::Unsupported(e.unsupported.clone().unwrap_or_default())
                }
                Some(_) => ready(Availability::Loading),
                None => loading(state.audio.loaded),
            };
            Control {
                id: id.clone(),
                label: endpoint.map_or(fallback_name, |e| &e.name).into(),
                scope: Scope::Endpoint,
                kind: Kind::Volume {
                    muted: reading.and_then(|r| r.muted).unwrap_or(false),
                },
                value,
                availability,
            }
        }
        ControlId::Brightness(key) => {
            let display = state.displays.list.iter().find(|d| &d.key == key);
            let levels = display.and_then(|d| d.levels.clone());
            let availability = match (display, &levels) {
                (None, _) => loading(state.displays.loaded),
                (Some(_), None) => Availability::Unsupported(NO_BRIGHTNESS.into()),
                (Some(_), Some(_)) => ready(Availability::Loading),
            };
            Control {
                id: id.clone(),
                label: display.map_or_else(
                    || fallback_name.to_owned(),
                    |d| format!("{} brightness", d.name),
                ),
                scope: Scope::Display,
                kind: Kind::Levels(levels.unwrap_or_default()),
                value,
                availability,
            }
        }
    }
}

pub const NO_BRIGHTNESS: &str = "Windows offers no brightness control for this display. Try Display settings or the display’s own buttons.";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        edits::Reading,
        engine::{Audio, AudioEndpoint, Display, Displays, State},
    };

    #[test]
    fn a_missing_pinned_endpoint_keeps_its_name_and_is_marked() {
        let mut s = State::default();
        let id = ControlId::Endpoint("x".into());
        assert_eq!(
            build(&s, &id, "Headset").availability,
            Availability::Loading
        );
        s.set_audio(Audio {
            loaded: true,
            ..Default::default()
        });
        let c = build(&s, &id, "Headset");
        assert_eq!(
            (c.label.as_str(), c.availability),
            ("Headset", Availability::Missing)
        );
    }

    #[test]
    fn unsupported_hardware_gets_an_explanation_not_a_control() {
        let mut s = State::default();
        s.set_displays(Displays {
            loaded: true,
            list: vec![Display {
                key: "d".into(),
                name: "Dell".into(),
                width: 1,
                height: 1,
                hz: None,
                levels: None,
            }],
            error: None,
        });
        let c = build(&s, &ControlId::Brightness("d".into()), "");
        assert!(matches!(c.availability, Availability::Unsupported(_)));

        s.set_audio(Audio {
            loaded: true,
            endpoints: vec![AudioEndpoint {
                id: "e".into(),
                name: "HDMI".into(),
                is_output: true,
                unsupported: Some("no volume".into()),
            }],
            ..Default::default()
        });
        let c = build(&s, &ControlId::Endpoint("e".into()), "");
        assert_eq!(
            c.availability,
            Availability::Unsupported("no volume".into())
        );
    }

    #[test]
    fn mute_and_volume_are_independent() {
        let mut s = State::default();
        let id = ControlId::Endpoint("e".into());
        s.set_audio(Audio {
            loaded: true,
            endpoints: vec![AudioEndpoint {
                id: "e".into(),
                name: "S".into(),
                is_output: true,
                unsupported: None,
            }],
            ..Default::default()
        });
        s.observe(
            id.clone(),
            Reading {
                value: 40,
                muted: Some(true),
            },
        );
        let c = build(&s, &id, "");
        assert_eq!(
            (c.value, c.kind, c.availability),
            (40, Kind::Volume { muted: true }, Availability::Ready)
        );
    }
}
