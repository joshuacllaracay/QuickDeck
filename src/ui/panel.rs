//! Contents of the quick panel: speed, output, microphone, pins, All devices.

use eframe::egui::{self, Align, Layout, Ui};

use super::{
    rows::{self, Cx, Place, SPEED_SCOPE, WINDOWS_SPEED},
    theme::glyph,
    widgets::{self, Button, Look},
};
use crate::{inventory::DeviceGroup, model::*};

pub const WIDTH: f32 = 372.0;
const PADDING: i8 = 12;

#[derive(Default)]
pub struct PanelState {
    editing_presets: bool,
    names: Vec<String>,
    /// Height of everything except the pinned list, from the previous frame.
    fixed_height: f32,
}

/// What the user asked for beyond changing a setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Dashboard,
    Preferences,
}

/// Draws the panel and returns its natural height, plus any request.
pub fn show(ui: &mut Ui, cx: Cx, state: &mut PanelState, max_height: f32) -> (f32, Option<Ask>) {
    let mut ask = None;
    let frame = egui::Frame::new().inner_margin(egui::Margin::same(PADDING));
    let inner = frame.show(ui, |ui| {
        ui.set_width(WIDTH - 2.0 * f32::from(PADDING));
        ui.spacing_mut().item_spacing.y = 8.0;
        rows::notice(ui, cx);
        if !cx.prefs.welcomed {
            welcome(ui, cx);
        }
        speed(ui, cx, state);
        endpoint(ui, cx, true);
        endpoint(ui, cx, false);
        let pins = if cx.prefs.pins.is_empty() {
            0.0
        } else {
            let room = (max_height - state.fixed_height).max(96.0);
            let shown = egui::ScrollArea::vertical()
                .id_salt("pins")
                .max_height(room)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    pinned(
                        ui,
                        Cx {
                            place: Place::Pin,
                            ..cx
                        },
                    );
                });
            shown.inner_rect.height()
        };
        ui.horizontal(|ui| {
            let width = ui.available_width() - 32.0 - ui.spacing().item_spacing.x;
            if Button::new("All devices")
                .glyph(glyph::DEVICES)
                .width(width)
                .show(ui)
                .clicked()
            {
                ask = Some(Ask::Dashboard);
            }
            if Button::icon(glyph::SETTINGS, "Preferences")
                .show(ui)
                .clicked()
            {
                ask = Some(Ask::Preferences);
            }
        });
        pins
    });
    let height = inner.response.rect.height();
    state.fixed_height = height - inner.inner;
    (height, ask)
}

/// Title on the left, actions on the right.
fn header(
    ui: &mut Ui,
    icon: &str,
    title: &str,
    detail: Option<&str>,
    hover: &str,
    actions: impl FnOnce(&mut Ui),
) {
    ui.horizontal(|ui| {
        ui.set_min_height(32.0);
        widgets::icon(ui, icon);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            actions(ui);
            widgets::titles(ui, title, detail, hover);
        });
    });
}

fn welcome(ui: &mut Ui, cx: Cx) {
    widgets::card(ui, |ui| {
        widgets::strong(ui, "QuickDeck lives in the notification area");
        let shortcut = cx
            .prefs
            .panel_hotkey
            .map(|k| format!(" or press {k}"))
            .unwrap_or_default();
        widgets::caption(
            ui,
            format!(
                "Click its icon{shortcut} to open this panel. If the icon is under the ^ arrow, \
                 drag it onto the taskbar. Nothing on your PC has been changed."
            ),
        );
        if Button::new("Got it").show(ui).clicked() {
            cx.engine.update_prefs(|p| p.welcomed = true);
        }
    });
}

fn speed(ui: &mut Ui, cx: Cx, state: &mut PanelState) {
    let c = cx.control(&ControlId::PointerSpeed, "");
    widgets::card(ui, |ui| {
        header(
            ui,
            glyph::MOUSE,
            "Pointer speed",
            Some(WINDOWS_SPEED),
            SPEED_SCOPE,
            |ui| {
                let (icon, name) = if state.editing_presets {
                    (glyph::DONE, "Finish editing presets")
                } else {
                    (glyph::EDIT, "Edit speed presets")
                };
                if Button::icon(icon, name)
                    .toggled(state.editing_presets)
                    .show(ui)
                    .clicked()
                {
                    state.editing_presets = !state.editing_presets;
                    state.names.clear();
                }
                rows::undo_button(ui, cx);
            },
        );
        rows::body(ui, cx, &c);
        if state.editing_presets {
            rows::preset_editor(ui, cx, &mut state.names);
        } else {
            rows::presets(ui, cx);
        }
    });
}

fn endpoint(ui: &mut Ui, cx: Cx, output: bool) {
    let title = if output { "Output" } else { "Microphone" };
    let device = cx.view.audio.default_endpoint(output);
    let id = device.map(|d| ControlId::Endpoint(d.id.clone()));
    let c = id.as_ref().map(|id| cx.control(id, ""));
    let icon = match &c {
        Some(c) => rows::control_icon(cx.view, c),
        None if output => glyph::SPEAKER,
        None => glyph::MICROPHONE,
    };
    let scope = if output {
        "The current Windows default playback device. This row follows Windows when it changes."
    } else {
        "The current Windows default recording device. QuickDeck never records or listens."
    };
    widgets::card(ui, |ui| {
        let audio = &cx.view.audio;
        let detail = match (device, &audio.error) {
            (Some(d), _) => d.name.as_str(),
            (None, Some(e)) => e.as_str(),
            (None, None) if !audio.loaded => "Reading from Windows…",
            (None, None) if output => "No playback device is connected",
            (None, None) => "No recording device is connected",
        };
        header(ui, icon, title, Some(detail), scope, |ui| {
            if let Some(c) = &c {
                rows::mute_button(ui, cx, c);
            }
        });
        if let Some(c) = &c {
            rows::body(ui, cx, c);
        }
    });
}

fn pinned(ui: &mut Ui, cx: Cx) {
    let count = cx.prefs.pins.len();
    for (i, pin) in cx.prefs.pins.iter().enumerate() {
        ui.push_id(&pin.target, |ui| {
            widgets::card(ui, |ui| match &pin.target {
                PinTarget::Control(id) => {
                    let c = cx.control(id, &pin.name);
                    let icon = rows::control_icon(cx.view, &c);
                    header(ui, icon, &c.label, None, c.scope.describe(), |ui| {
                        pin_menu(ui, cx, i, count, pin);
                        rows::mute_button(ui, cx, &c);
                    });
                    rows::body(ui, cx, &c);
                }
                PinTarget::Device(key) => {
                    let device = cx.view.devices.iter().find(|d| &d.key == key);
                    device_pin(ui, cx, device, i, count, pin);
                }
            });
        });
    }
}

fn device_pin(
    ui: &mut Ui,
    cx: Cx,
    device: Option<&DeviceGroup>,
    i: usize,
    count: usize,
    pin: &Pin,
) {
    let icon = device.map_or(glyph::UNKNOWN, |d| rows::category_icon(d.category));
    let status = match device {
        Some(d) => format!("{} · {}", d.status.label(), d.connection.label()),
        None if !cx.view.devices_loaded => "Looking for this device…".into(),
        None => "Unavailable. It will return here when the device is connected.".into(),
    };
    let name = device.map_or(pin.name.as_str(), |d| &d.name);
    header(ui, icon, name, Some(&status), "", |ui| {
        pin_menu(ui, cx, i, count, pin);
        if let Some(page) = device.and_then(|d| d.category.destination()) {
            let name = format!("Open Windows {}", page.label());
            if Button::icon(glyph::OPEN, &name).show(ui).clicked() {
                cx.engine.open(page);
            }
        }
    });
}

fn pin_menu(ui: &mut Ui, cx: Cx, index: usize, count: usize, pin: &Pin) {
    let name = format!("Options for {}", pin.name);
    let button = Button::icon(glyph::MORE, &name).show(ui);
    egui::Popup::menu(&button).width(150.0).show(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        let item = |ui: &mut Ui, enabled: bool, label: &str| {
            ui.add_enabled_ui(enabled, |ui| {
                Button::new(label)
                    .look(Look::Subtle)
                    .left()
                    .width(146.0)
                    .show(ui)
                    .clicked()
            })
            .inner
        };
        if item(ui, index > 0, "Move up") {
            cx.engine.update_prefs(|p| p.move_pin(index, false));
            ui.close();
        }
        if item(ui, index + 1 < count, "Move down") {
            cx.engine.update_prefs(|p| p.move_pin(index, true));
            ui.close();
        }
        if item(ui, true, "Unpin") {
            cx.engine
                .update_prefs(|p| p.toggle_pin(pin.target.clone(), &pin.name));
            ui.close();
        }
    });
}
