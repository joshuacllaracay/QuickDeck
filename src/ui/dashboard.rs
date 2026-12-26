//! The larger window: every device, the less common settings and preferences.

use std::collections::HashSet;

use eframe::egui::{self, Align, Key, Layout, Ui, vec2};

use super::{
    rows::{self, Cx, SPEED_SCOPE, WINDOWS_SPEED},
    theme::{self, glyph, palette},
    widgets::{self, Button, Look},
};
use crate::{
    controls::NO_BRIGHTNESS,
    destinations::Destination,
    hotkey::{Hotkey, vk_from_key},
    inventory::{Category, Connection, DeviceGroup, Status, UNKNOWN},
    model::*,
    prefs::{HotkeySlot, PRESET_COUNT, ThemeChoice},
    win::{shell, startup},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Devices,
    Input,
    Audio,
    Displays,
    Preferences,
}

impl Page {
    const ALL: [(Self, &'static str, &'static str); 5] = [
        (Self::Devices, glyph::DEVICES, "Devices"),
        (Self::Input, glyph::MOUSE, "Mouse and keyboard"),
        (Self::Audio, glyph::SPEAKER, "Audio"),
        (Self::Displays, glyph::DISPLAY, "Displays"),
        (Self::Preferences, glyph::SETTINGS, "Preferences"),
    ];
}

#[derive(Default)]
pub struct DashboardState {
    pub page: Page,
    search: String,
    expanded: HashSet<String>,
    details: HashSet<String>,
    names: Vec<String>,
    recording: Option<HotkeySlot>,
    record_error: Option<(HotkeySlot, String)>,
    /// Read once per visit; the shortcut file is the only source of truth.
    starts_at_sign_in: Option<bool>,
    startup_error: Option<String>,
}

impl DashboardState {
    /// Called when the window closes, so nothing stays half done.
    pub fn close(&mut self) {
        self.stop_recording();
        self.starts_at_sign_in = None;
    }

    fn stop_recording(&mut self) {
        if self.recording.take().is_some() {
            shell::pause_hotkeys(false);
        }
    }
}

pub fn show(ui: &mut Ui, cx: Cx, state: &mut DashboardState) {
    if ui.input(|i| i.viewport().focused) == Some(false) {
        state.stop_recording(); // never leave shortcuts paused in the background
    }
    let p = palette(ui.ctx());
    let nav = egui::Frame::new()
        .fill(p.background)
        .inner_margin(egui::Margin::same(12));
    egui::Panel::left("nav")
        .exact_size(212.0)
        .resizable(false)
        .show_separator_line(false)
        .frame(nav)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for (page, icon, label) in Page::ALL {
                let on = state.page == page;
                let look = if on { Look::Standard } else { Look::Subtle };
                let width = ui.available_width();
                let button = Button::new(label)
                    .glyph(icon)
                    .look(look)
                    .left()
                    .width(width)
                    .toggled(on);
                if button.show(ui).clicked() {
                    state.page = page;
                    state.stop_recording();
                }
            }
        });
    let content = egui::Frame::new()
        .fill(p.background)
        .inner_margin(egui::Margin {
            left: 8,
            right: 0,
            top: 12,
            bottom: 0,
        });
    egui::CentralPanel::default()
        .frame(content)
        .show(ui, |ui| match state.page {
            Page::Devices => devices(ui, cx, state),
            page => {
                scroll(ui, page as usize, |ui| match page {
                    Page::Input => input(ui, cx, state),
                    Page::Audio => audio(ui, cx),
                    Page::Displays => displays(ui, cx),
                    _ => preferences(ui, cx, state),
                });
            }
        });
}

fn scroll(ui: &mut Ui, salt: usize, add: impl FnOnce(&mut Ui)) {
    egui::ScrollArea::vertical()
        .id_salt(salt)
        .auto_shrink(false)
        .show(ui, |ui| {
            egui::Frame::new()
                .inner_margin(egui::Margin {
                    left: 0,
                    right: 20,
                    top: 0,
                    bottom: 20,
                })
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 8.0;
                    add(ui);
                });
        });
}

fn title(ui: &mut Ui, s: &str) {
    ui.label(egui::RichText::new(s).font(theme::title()));
}

fn section(ui: &mut Ui, s: &str) {
    ui.add_space(8.0);
    widgets::strong(ui, s);
}

fn settings_link(ui: &mut Ui, cx: Cx, to: Destination) {
    let name = format!("Open Windows {}", to.label());
    if Button::new(to.label())
        .glyph(glyph::OPEN)
        .name(&name)
        .show(ui)
        .on_hover_text(name.as_str())
        .clicked()
    {
        cx.engine.open(to);
    }
}

/// A control in its own card with its scope and a pin.
fn control_card(ui: &mut Ui, cx: Cx, id: &ControlId, tag: Option<&str>, detail: Option<&str>) {
    let c = cx.control(id, UNKNOWN);
    widgets::card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.set_min_height(32.0);
            widgets::icon(ui, rows::control_icon(cx.view, &c));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                // The core rows are always on the quick panel, so they need no pin.
                if *id != ControlId::PointerSpeed {
                    rows::pin_button(ui, cx, PinTarget::Control(id.clone()), &c.label);
                } else {
                    rows::undo_button(ui, cx);
                }
                rows::mute_button(ui, cx, &c);
                if let Some(tag) = tag {
                    widgets::chip(ui, tag, palette(ui.ctx()).good);
                }
                widgets::titles(ui, &c.label, detail, c.scope.describe());
            });
        });
        rows::body(ui, cx, &c);
        if *id == ControlId::PointerSpeed {
            rows::presets(ui, cx);
        }
    });
}

fn input(ui: &mut Ui, cx: Cx, state: &mut DashboardState) {
    title(ui, "Mouse and keyboard");
    section(ui, "Shared by every mouse and touchpad");
    widgets::caption(
        ui,
        used_by(
            cx,
            &[Category::Mouse, Category::Touchpad],
            "mice or touchpads",
        ),
    );
    control_card(ui, cx, &ControlId::PointerSpeed, None, Some(WINDOWS_SPEED));
    widgets::caption(ui, SPEED_SCOPE);
    control_card(
        ui,
        cx,
        &ControlId::ScrollLines,
        None,
        Some("How far one notch of the wheel moves"),
    );
    control_card(
        ui,
        cx,
        &ControlId::PrimaryButton,
        None,
        Some("The button used to select and drag"),
    );
    section(ui, "Speed presets");
    widgets::card(ui, |ui| rows::preset_editor(ui, cx, &mut state.names));
    section(ui, "Shared by every keyboard");
    widgets::caption(ui, used_by(cx, &[Category::Keyboard], "keyboards"));
    control_card(
        ui,
        cx,
        &ControlId::KeyRepeatDelay,
        None,
        Some("How long to hold a key before it repeats"),
    );
    control_card(
        ui,
        cx,
        &ControlId::KeyRepeatRate,
        None,
        Some("How quickly a held key repeats. Higher is faster."),
    );
    section(ui, "More in Windows Settings");
    ui.horizontal_wrapped(|ui| {
        for to in [
            Destination::Mouse,
            Destination::Touchpad,
            Destination::Keyboard,
        ] {
            settings_link(ui, cx, to);
        }
    });
}

fn used_by(cx: Cx, categories: &[Category], kind: &str) -> String {
    let names: Vec<&str> = cx
        .view
        .devices
        .iter()
        .filter(|d| d.everyday && categories.contains(&d.category))
        .map(|d| d.name.as_str())
        .collect();
    match names.len() {
        0 if !cx.view.devices_loaded => "Looking for devices…".into(),
        0 => format!("Windows reports no {kind} right now."),
        _ => format!("Applies to: {}", names.join(", ")),
    }
}

fn audio(ui: &mut Ui, cx: Cx) {
    title(ui, "Audio");
    widgets::caption(
        ui,
        "Adjusting a device here does not make it the Windows default.",
    );
    ui.horizontal_wrapped(|ui| {
        settings_link(ui, cx, Destination::Sound);
        settings_link(ui, cx, Destination::VolumeMixer);
    });
    let audio = &cx.view.audio;
    if let Some(e) = &audio.error {
        widgets::error(ui, e.as_str());
    }
    for (output, heading) in [(true, "Playback"), (false, "Recording")] {
        section(ui, heading);
        let default = audio.default_endpoint(output).map(|e| e.id.as_str());
        let mut any = false;
        for e in audio.endpoints.iter().filter(|e| e.is_output == output) {
            any = true;
            let tag = (default == Some(&e.id)).then_some("Windows default");
            control_card(ui, cx, &ControlId::Endpoint(e.id.clone()), tag, None);
        }
        if !any {
            let text = if audio.loaded {
                "No available devices."
            } else {
                "Reading from Windows…"
            };
            widgets::caption(ui, text);
        }
    }
}

fn displays(ui: &mut Ui, cx: Cx) {
    title(ui, "Displays");
    ui.horizontal(|ui| settings_link(ui, cx, Destination::Display));
    let displays = &cx.view.displays;
    if let Some(e) = &displays.error {
        widgets::error(ui, e.as_str());
    }
    if displays.list.is_empty() {
        widgets::caption(
            ui,
            if displays.loaded {
                "No active displays."
            } else {
                "Reading from Windows…"
            },
        );
    }
    for d in &displays.list {
        let mode = match (d.width, d.hz) {
            (0, _) if d.levels.is_some() => {
                "Built-in panel. Windows lists it separately from the active desktop display."
                    .into()
            }
            (0, _) => "Resolution unknown".into(),
            (_, Some(hz)) => format!(
                "{} × {} · {} Hz",
                d.width,
                d.height,
                (hz * 100.0).round() / 100.0
            ),
            (_, None) => format!("{} × {}", d.width, d.height),
        };
        if d.levels.is_some() {
            control_card(
                ui,
                cx,
                &ControlId::Brightness(d.key.clone()),
                None,
                Some(&mode),
            );
        } else {
            widgets::card(ui, |ui| {
                ui.horizontal(|ui| {
                    widgets::icon(ui, glyph::DISPLAY);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        widgets::strong(ui, d.name.as_str());
                        widgets::caption(ui, mode);
                        widgets::caption(ui, NO_BRIGHTNESS);
                    });
                });
            });
        }
    }
}

fn devices(ui: &mut Ui, cx: Cx, state: &mut DashboardState) {
    let view = cx.view;
    let show_system = cx.prefs.show_system_devices;
    let shown: Vec<&DeviceGroup> = view
        .devices
        .iter()
        .filter(|d| (show_system || d.everyday) && d.matches(&state.search))
        .collect();
    egui::Frame::new()
        .inner_margin(egui::Margin {
            left: 0,
            right: 20,
            top: 0,
            bottom: 0,
        })
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.horizontal(|ui| {
                title(ui, "Devices");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if Button::new("Refresh")
                        .glyph(glyph::REFRESH)
                        .show(ui)
                        .clicked()
                    {
                        cx.engine.refresh_devices();
                        cx.engine.refresh_controls();
                    }
                    let status = match (view.scanning, view.devices_loaded) {
                        (true, _) => "Scanning…".into(),
                        (false, false) => "Not scanned yet".into(),
                        _ => format!("{} shown", shown.len()),
                    };
                    widgets::caption(ui, status);
                });
            });
            let search = egui::TextEdit::singleline(&mut state.search)
                .hint_text("Search by name, maker, type or connection")
                .margin(egui::Margin::symmetric(10, 7))
                .desired_width(f32::INFINITY);
            let search = ui.add(search);
            search.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::SearchInput, true, "Search devices")
            });
            let detail =
                "Everything Windows reports as present, including drivers and unclassified entries";
            if widgets::switch(
                ui,
                "Show system and virtual devices",
                Some(detail),
                show_system,
            ) {
                cx.engine
                    .update_prefs(|p| p.show_system_devices = !show_system);
            }
            if let Some(e) = &view.devices_error {
                widgets::error(ui, format!("Windows could not list devices: {e}"));
            }
        });
    ui.add_space(4.0);
    scroll(ui, 0, |ui| {
        if shown.is_empty() {
            let text = if !view.devices_loaded {
                "Looking for devices…"
            } else if state.search.trim().is_empty() {
                "Windows reports no everyday devices."
            } else {
                "No device matches your search."
            };
            widgets::caption(ui, text);
        }
        let mut last = None;
        for d in shown {
            if last != Some(d.category) {
                last = Some(d.category);
                section(ui, d.category.label());
            }
            ui.push_id(&d.key, |ui| device(ui, cx, state, d));
        }
    });
}

fn device(ui: &mut Ui, cx: Cx, state: &mut DashboardState, d: &DeviceGroup) {
    let p = palette(ui.ctx());
    let open = state.expanded.contains(&d.key);
    widgets::card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.set_min_height(32.0);
            let (arrow, verb) = if open {
                (glyph::DOWN, "Hide")
            } else {
                (glyph::RIGHT, "Show")
            };
            let label = format!("{verb} details of {}", d.name);
            if Button::icon(arrow, &label).toggled(open).show(ui).clicked() {
                toggle(&mut state.expanded, &d.key);
            }
            widgets::icon(ui, rows::category_icon(d.category));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                rows::pin_button(ui, cx, PinTarget::Device(d.key.clone()), &d.name);
                let color = match d.status {
                    Status::Connected | Status::Active => p.good,
                    Status::Problem(_) => p.error,
                    _ => p.secondary,
                };
                widgets::chip(ui, &d.status.label(), color);
                let maker = d.manufacturer.as_deref().unwrap_or("Unknown manufacturer");
                let detail = format!("{maker} · {}", d.connection.label());
                widgets::titles(ui, &d.name, Some(&detail), "");
            });
        });
        if open {
            widgets::separator(ui);
            device_body(ui, cx, state, d);
        }
    });
}

/// Controls this device really has, then links, then technical details.
fn device_body(ui: &mut Ui, cx: Cx, state: &mut DashboardState, d: &DeviceGroup) {
    let mut adjustable = false;
    for id in &d.endpoints {
        // Match without case: device instance IDs are uppercase, endpoint IDs are not.
        let Some(e) = cx
            .view
            .audio
            .endpoints
            .iter()
            .find(|e| e.id.eq_ignore_ascii_case(id))
        else {
            continue;
        };
        adjustable = true;
        let c = cx.control(&ControlId::Endpoint(e.id.clone()), &e.name);
        ui.horizontal(|ui| {
            ui.set_min_height(32.0);
            widgets::icon(ui, rows::control_icon(cx.view, &c));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                rows::pin_button(ui, cx, PinTarget::Control(c.id.clone()), &c.label);
                rows::mute_button(ui, cx, &c);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    widgets::text(ui, c.label.as_str())
                });
            });
        });
        ui.push_id("in-device", |ui| rows::body(ui, cx, &c));
    }
    let screen = d.nodes.iter().find_map(|n| {
        cx.view
            .displays
            .list
            .iter()
            .find(|s| s.key.eq_ignore_ascii_case(&n.instance_id))
    });
    if let Some(s) = screen.filter(|s| s.levels.is_some()) {
        adjustable = true;
        rows::body(
            ui,
            cx,
            &cx.control(&ControlId::Brightness(s.key.clone()), &s.name),
        );
    }

    ui.horizontal_wrapped(|ui| {
        if matches!(
            d.category,
            Category::Mouse | Category::Touchpad | Category::Keyboard
        ) {
            adjustable = true;
            if Button::new("Shared mouse and keyboard controls")
                .show(ui)
                .clicked()
            {
                state.page = Page::Input;
            }
        }
        if let Some(page) = d.category.destination() {
            settings_link(ui, cx, page);
        }
        let open = state.details.contains(&d.key);
        let label = if open {
            "Hide technical details"
        } else {
            "Technical details"
        };
        if Button::new(label).toggled(open).show(ui).clicked() {
            toggle(&mut state.details, &d.key);
        }
    });
    if !adjustable {
        let text = match (d.category.destination(), d.connection) {
            (Some(_), _) => {
                "QuickDeck shows this device read-only. Windows Settings has its options."
            }
            (None, Connection::Virtual) => "Software device. It has no user settings.",
            (None, _) => "Windows offers no standard settings for this device.",
        };
        widgets::caption(ui, text);
    }
    if state.details.contains(&d.key) {
        technical(ui, d);
    }
}

fn technical(ui: &mut Ui, d: &DeviceGroup) {
    widgets::caption(
        ui,
        format!("{} function(s) reported by Windows", d.nodes.len()),
    );
    for (i, n) in d.nodes.iter().enumerate() {
        widgets::separator(ui);
        widgets::text(ui, n.name.as_deref().unwrap_or("Unknown device"));
        egui::Grid::new(i)
            .num_columns(2)
            .spacing(vec2(12.0, 2.0))
            .show(ui, |ui| {
                let known = |v: &Option<String>| v.clone().unwrap_or_else(|| UNKNOWN.into());
                let mut fields = vec![
                    ("Class", known(&n.class)),
                    ("Manufacturer", known(&n.manufacturer)),
                    ("Driver version", known(&n.driver_version)),
                    ("Instance ID", n.instance_id.clone()),
                ];
                fields.extend(n.location.clone().map(|l| ("Location", l)));
                fields.extend(n.problem.map(|p| ("Problem code", p.to_string())));
                for (name, value) in fields {
                    let name = egui::RichText::new(name).font(theme::caption());
                    let name = name.color(palette(ui.ctx()).secondary);
                    ui.add(egui::Label::new(name).extend());
                    let value = egui::RichText::new(value).font(theme::caption());
                    ui.add(egui::Label::new(value).selectable(true).wrap());
                    ui.end_row();
                }
            });
    }
}

fn toggle(set: &mut HashSet<String>, key: &str) {
    if !set.remove(key) {
        set.insert(key.to_owned());
    }
}

fn preferences(ui: &mut Ui, cx: Cx, state: &mut DashboardState) {
    title(ui, "Preferences");
    section(ui, "Appearance");
    widgets::card(ui, |ui| {
        let choices = [(0, "Use Windows"), (1, "Light"), (2, "Dark")];
        if let Some(v) = widgets::segmented(ui, "Theme", &choices, cx.prefs.theme as u32) {
            let theme = [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark][v as usize];
            cx.engine.update_prefs(|p| p.theme = theme);
        }
    });

    section(ui, "Startup");
    widgets::card(ui, |ui| {
        let on = *state
            .starts_at_sign_in
            .get_or_insert_with(startup::is_enabled);
        let detail = "Adds a QuickDeck shortcut to your Startup folder. Off unless you turn it on.";
        if widgets::switch(ui, "Start QuickDeck when I sign in", Some(detail), on) {
            state.startup_error = startup::set_enabled(!on).err();
            state.starts_at_sign_in = None;
        }
        if let Some(e) = &state.startup_error {
            widgets::error(ui, format!("Windows did not change this: {e}"));
        }
    });

    section(ui, "Global shortcuts");
    widgets::caption(
        ui,
        "These work in any program. A shortcut that another program already uses is reported here and left alone.",
    );
    widgets::card(ui, |ui| {
        shortcut(
            ui,
            cx,
            state,
            HotkeySlot::Panel,
            "Open or close the quick panel",
        );
        for i in 0..PRESET_COUNT {
            widgets::separator(ui);
            let p = &cx.prefs.presets[i];
            shortcut(
                ui,
                cx,
                state,
                HotkeySlot::Preset(i),
                &format!("Pointer speed: {} {}", p.name, p.speed),
            );
        }
    });

    section(ui, "About");
    widgets::card(ui, |ui| {
        widgets::text(ui, concat!("QuickDeck ", env!("CARGO_PKG_VERSION")));
        widgets::caption(
            ui,
            "Works offline with no account and no telemetry. Preferences are kept in \
             %LOCALAPPDATA%\\QuickDeck and never include your Windows settings.",
        );
    });
}

fn shortcut(ui: &mut Ui, cx: Cx, state: &mut DashboardState, slot: HotkeySlot, label: &str) {
    let current = cx.prefs.hotkey(slot);
    let recording = state.recording == Some(slot);
    if recording {
        record(ui, cx, state, slot);
    }
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if current.is_some()
                && Button::icon(glyph::CLOSE, &format!("Remove shortcut for {label}"))
                    .show(ui)
                    .clicked()
            {
                cx.engine.update_prefs(|p| p.set_hotkey(slot, None));
            }
            let text = match (recording, current) {
                (true, _) => "Press keys, Esc to cancel".to_owned(),
                (false, Some(k)) => k.to_string(),
                (false, None) => "Not set".to_owned(),
            };
            let name = format!("Shortcut for {label}: {text}");
            let look = if recording {
                Look::Accent
            } else {
                Look::Standard
            };
            if Button::new(&text)
                .name(&name)
                .look(look)
                .width(190.0)
                .show(ui)
                .clicked()
                && !recording
            {
                state.recording = Some(slot);
                state.record_error = None;
                shell::pause_hotkeys(true);
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                widgets::text(ui, label)
            });
        });
    });
    let own = state
        .record_error
        .as_ref()
        .filter(|(s, _)| *s == slot)
        .map(|(_, e)| e);
    if let Some(e) = own.or(cx.view.hotkey_errors.get(&slot)) {
        widgets::error(ui, e.as_str());
    }
}

fn record(ui: &mut Ui, cx: Cx, state: &mut DashboardState, slot: HotkeySlot) {
    let pressed = ui.input_mut(|i| {
        let mut found = None;
        i.events.retain(|e| match e {
            egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => {
                found = Some((*key, *modifiers));
                false
            }
            _ => true,
        });
        found
    });
    let Some((key, m)) = pressed else { return };
    if key == Key::Escape {
        return state.stop_recording();
    }
    let hotkey = vk_from_key(key).map(|vk| Hotkey {
        ctrl: m.ctrl,
        alt: m.alt,
        shift: m.shift,
        vk,
    });
    let error = match hotkey.filter(Hotkey::is_usable) {
        None => "Use Ctrl or Alt with a letter, digit, arrow or function key.".to_owned(),
        Some(k) => match cx.prefs.hotkey_owner(k, slot) {
            Some(owner) => format!("{k} already belongs to {owner}."),
            None => {
                cx.engine.update_prefs(|p| p.set_hotkey(slot, Some(k)));
                state.record_error = None;
                return state.stop_recording();
            }
        },
    };
    state.record_error = Some((slot, error));
}
