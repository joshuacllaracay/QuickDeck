//! Draws a [`Control`] the same way on the quick panel and in the dashboard.

use std::sync::Arc;

use eframe::egui::{Id, Ui};

use super::{
    theme::{glyph, palette},
    widgets::{self, Button, Look, Slide},
};
use crate::{
    controls,
    edits::Change,
    engine::{Engine, View},
    inventory::Category,
    model::*,
    prefs::Prefs,
};

/// What every drawing function needs.
#[derive(Clone, Copy)]
pub struct Cx<'a> {
    pub engine: &'a Arc<Engine>,
    pub view: &'a View,
    pub prefs: &'a Prefs,
    pub place: Place,
}

/// Where a control is drawn. One device can appear in several places at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    Core,
    Pin,
    Dashboard,
}

/// Identifies a slider by place and exact target. When a row switches to another
/// device its slider is a different widget, so an ongoing drag cannot carry over.
pub fn slider_id(place: Place, id: &ControlId) -> Id {
    Id::unique(("slider", place, id))
}

impl Cx<'_> {
    pub fn control(&self, id: &ControlId, fallback_name: &str) -> Control {
        controls::build(self.view, id, fallback_name)
    }

    fn slide(&self, id: &ControlId, slide: Option<Slide>) {
        if let Some(s) = slide {
            self.engine
                .edit(id.clone(), Change::Value(s.value), s.commit);
        }
    }
}

pub const WINDOWS_SPEED: &str = "Windows pointer speed · shared across mice";
pub const SPEED_SCOPE: &str = "Changes the desktop pointer for every mouse and touchpad. \
     It does not change a mouse’s hardware DPI, and games that read raw input may ignore it.";

pub fn control_icon(view: &View, c: &Control) -> &'static str {
    match (&c.id, &c.kind) {
        (ControlId::PointerSpeed | ControlId::ScrollLines | ControlId::PrimaryButton, _) => {
            glyph::MOUSE
        }
        (ControlId::KeyRepeatDelay | ControlId::KeyRepeatRate, _) => glyph::KEYBOARD,
        (ControlId::Brightness(_), _) => glyph::BRIGHTNESS,
        (ControlId::Endpoint(id), kind) => {
            let input = view.audio.endpoint(id).is_some_and(|e| !e.is_output);
            let muted = matches!(kind, Kind::Volume { muted: true });
            match (input, muted) {
                (true, true) => glyph::MICROPHONE_OFF,
                (true, false) => glyph::MICROPHONE,
                (false, true) => glyph::MUTED,
                (false, false) => glyph::SPEAKER,
            }
        }
    }
}

pub fn category_icon(c: Category) -> &'static str {
    match c {
        Category::Mouse => glyph::MOUSE,
        Category::Touchpad => glyph::TOUCHPAD,
        Category::Keyboard => glyph::KEYBOARD,
        Category::Audio => glyph::SPEAKER,
        Category::Display => glyph::DISPLAY,
        Category::Camera => glyph::CAMERA,
        Category::Controller => glyph::CONTROLLER,
        Category::Printer => glyph::PRINTER,
        Category::Bluetooth => glyph::BLUETOOTH,
        Category::Storage => glyph::STORAGE,
        Category::Usb => glyph::USB,
        Category::Network => glyph::NETWORK,
        Category::Other => glyph::UNKNOWN,
        Category::System => glyph::SYSTEM,
    }
}

/// The explicit mute button. It never touches the volume.
pub fn mute_button(ui: &mut Ui, cx: Cx, c: &Control) {
    let Kind::Volume { muted } = c.kind else {
        return;
    };
    if c.availability != Availability::Ready {
        return;
    }
    let name = format!("{} {}", if muted { "Unmute" } else { "Mute" }, c.label);
    let (label, look) = if muted {
        ("Muted", Look::Accent)
    } else {
        ("Mute", Look::Standard)
    };
    let button = Button::new(label)
        .glyph(control_icon(cx.view, c))
        .name(&name)
        .look(look)
        .toggled(muted);
    if button.show(ui).on_hover_text(name.as_str()).clicked() {
        cx.engine.edit(c.id.clone(), Change::Mute(!muted), true);
    }
}

/// The adjustable part of a control, or an honest explanation when there is none.
pub fn body(ui: &mut Ui, cx: Cx, c: &Control) {
    match &c.availability {
        Availability::Ready => adjust(ui, cx, c),
        Availability::Loading => {
            if !cx.view.errors.contains_key(&c.id) {
                widgets::caption(ui, "Reading from Windows…");
            }
        }
        Availability::Missing => {
            widgets::caption(
                ui,
                "Unavailable. It will return here when the device is connected.",
            );
        }
        Availability::Unsupported(why) => {
            widgets::caption(ui, why.as_str());
        }
    }
    if let Some(error) = cx.view.errors.get(&c.id) {
        widgets::error(ui, error.as_str());
    }
}

fn adjust(ui: &mut Ui, cx: Cx, c: &Control) {
    const VALUE: f32 = 42.0;
    let gap = ui.spacing().item_spacing.x;
    let id = slider_id(cx.place, &c.id);
    match &c.kind {
        Kind::Volume { .. } => {
            ui.horizontal(|ui| {
                let width = ui.available_width() - VALUE - gap;
                let name = format!("{} volume", c.label);
                let slide = widgets::slider(ui, id, &name, c.value, 0..=100, 10, width);
                cx.slide(&c.id, slide);
                widgets::value(
                    ui,
                    &format!("{}%", slide.map_or(c.value, |s| s.value)),
                    VALUE,
                );
            });
        }
        Kind::Levels(levels) => {
            ui.horizontal(|ui| {
                let width = ui.available_width() - VALUE - gap;
                let last = levels.len().saturating_sub(1) as u32;
                let nearest = nearest_level(levels, c.value.min(100) as u8);
                let at = levels.iter().position(|l| Some(*l) == nearest).unwrap_or(0) as u32;
                let slide = widgets::slider(
                    ui,
                    id,
                    &c.label,
                    at,
                    0..=last,
                    last.div_ceil(10).max(1),
                    width,
                );
                let level = |i: u32| u32::from(levels.get(i as usize).copied().unwrap_or(0));
                // Panels are slow to answer, so write once, when the thumb is released.
                cx.slide(
                    &c.id,
                    slide.filter(|s| s.commit).map(|s| Slide {
                        value: level(s.value),
                        ..s
                    }),
                );
                widgets::value(
                    ui,
                    &format!("{}%", slide.map_or(c.value, |s| level(s.value))),
                    VALUE,
                );
            });
        }
        Kind::Choice(choices) => {
            if let Some(v) = widgets::segmented(ui, &c.label, choices, c.value) {
                cx.engine.edit(c.id.clone(), Change::Value(v), true);
            }
        }
        Kind::Range { min, max } => {
            if c.id == ControlId::ScrollLines {
                scroll_mode(ui, cx, c);
                if c.value == SCROLL_PAGE {
                    return;
                }
            }
            range(ui, cx, c, id, *min, *max);
        }
    }
}

fn range(ui: &mut Ui, cx: Cx, c: &Control, id: Id, min: u32, max: u32) {
    const STEP: f32 = 32.0;
    const VALUE: f32 = 28.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let commit = |value| {
            Some(Slide {
                value,
                commit: true,
            })
        };
        let lower = format!("Decrease {}", c.label.to_lowercase());
        let raise = format!("Increase {}", c.label.to_lowercase());
        let width = ui.available_width() - 2.0 * STEP - VALUE - 3.0 * 4.0;
        if Button::icon(glyph::MINUS, &lower).show(ui).clicked() && c.value > min {
            cx.slide(&c.id, commit(c.value - 1));
        }
        let page = ((max - min) / 5).max(1);
        let slide = widgets::slider(ui, id, &c.label, c.value, min..=max, page, width);
        cx.slide(&c.id, slide);
        if Button::icon(glyph::PLUS, &raise).show(ui).clicked() && c.value < max {
            cx.slide(&c.id, commit(c.value + 1));
        }
        widgets::value(ui, &slide.map_or(c.value, |s| s.value).to_string(), VALUE);
    });
}

fn scroll_mode(ui: &mut Ui, cx: Cx, c: &Control) {
    let paged = c.value == SCROLL_PAGE;
    // Remember the line count so leaving page mode returns to it.
    let memory = Id::unique("scroll-lines-before-page");
    if !paged {
        ui.data_mut(|d| d.insert_temp(memory, c.value));
    }
    if let Some(v) = widgets::segmented(
        ui,
        "Scroll by",
        &[(0, "Lines"), (1, "One page")],
        u32::from(paged),
    ) {
        let lines = ui
            .data(|d| d.get_temp(memory))
            .unwrap_or(3)
            .clamp(1, SCROLL_MAX);
        let value = if v == 1 { SCROLL_PAGE } else { lines };
        cx.engine.edit(c.id.clone(), Change::Value(value), true);
    }
    if c.value == 0 {
        widgets::caption(
            ui,
            "Wheel scrolling is turned off in Windows. Pick a value to turn it on.",
        );
    }
}

/// Pins or unpins a control or device.
pub fn pin_button(ui: &mut Ui, cx: Cx, target: PinTarget, name: &str) {
    let pinned = cx.prefs.is_pinned(&target);
    let (glyph, verb) = if pinned {
        (glyph::PINNED, "Unpin")
    } else {
        (glyph::PIN, "Pin")
    };
    let label = format!(
        "{verb} {name} {} the quick panel",
        if pinned { "from" } else { "to" }
    );
    if Button::icon(glyph, &label)
        .toggled(pinned)
        .show(ui)
        .clicked()
    {
        cx.engine.update_prefs(|p| p.toggle_pin(target, name));
    }
}

/// Undo for the last deliberate speed change.
pub fn undo_button(ui: &mut Ui, cx: Cx) {
    if let Some(before) = cx.view.undo_speed {
        let label = format!("Undo to {before}");
        let button = Button::new("Undo")
            .glyph(glyph::UNDO)
            .look(Look::Subtle)
            .name(&label);
        if button.show(ui).on_hover_text(label.as_str()).clicked() {
            cx.engine.undo_speed();
        }
    }
}

pub fn presets(ui: &mut Ui, cx: Cx) {
    let ready = cx.view.speed().is_some();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let count = cx.prefs.presets.len().max(1) as f32;
        let width = (ui.available_width() - 6.0 * (count - 1.0)) / count;
        for (i, preset) in cx.prefs.presets.iter().enumerate() {
            let on = cx.view.speed() == Some(preset.speed);
            let label = format!("{} {}", preset.name, preset.speed);
            let hint = match preset.hotkey {
                Some(k) => format!("Set pointer speed to {} ({k})", preset.speed),
                None => format!("Set pointer speed to {}", preset.speed),
            };
            let look = if on { Look::Accent } else { Look::Standard };
            ui.add_enabled_ui(ready, |ui| {
                let button = Button::new(&label).look(look).width(width).toggled(on);
                if button.show(ui).on_hover_text(hint).clicked() {
                    cx.engine.apply_preset(i);
                }
            });
        }
    });
}

/// Name and value editors for the presets. `names` holds text while it is typed.
pub fn preset_editor(ui: &mut Ui, cx: Cx, names: &mut Vec<String>) {
    if names.len() != cx.prefs.presets.len() {
        *names = cx.prefs.presets.iter().map(|p| p.name.clone()).collect();
    }
    let speed = cx.view.speed();
    for (i, preset) in cx.prefs.presets.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            const SAVE: f32 = 104.0;
            let width = ui.available_width() - SAVE - 24.0 - 12.0;
            let field = eframe::egui::TextEdit::singleline(&mut names[i])
                .char_limit(14)
                .margin(eframe::egui::Margin::symmetric(8, 7))
                .desired_width(width);
            let field = ui.add(field).on_hover_text("Preset name");
            // Saved while typing, so closing the panel or the editor cannot lose a name.
            if field.changed() && !names[i].trim().is_empty() {
                cx.engine.update_prefs(|p| p.rename_preset(i, &names[i]));
            }
            if field.lost_focus() {
                names[i] = cx.engine.prefs().presets[i].name.clone();
            }
            widgets::value(ui, &preset.speed.to_string(), 24.0);
            let label = speed.map_or("Save current".into(), |s| format!("Save {s} here"));
            let name = format!("Save the current speed to {}", preset.name);
            let same = speed.is_none_or(|s| s == preset.speed);
            ui.add_enabled_ui(!same, |ui| {
                let button = Button::new(&label).name(&name).width(SAVE);
                if button.show(ui).clicked()
                    && let Some(speed) = speed
                {
                    cx.engine.update_prefs(|p| p.save_speed_to_preset(i, speed));
                }
            });
        });
    }
}

/// Message shown once in place of a dialog, with a way to dismiss it.
pub fn notice(ui: &mut Ui, cx: Cx) {
    let Some(message) = &cx.view.notice else {
        return;
    };
    widgets::card(ui, |ui| {
        ui.horizontal(|ui| {
            let width = ui.available_width() - 40.0;
            ui.allocate_ui(eframe::egui::vec2(width, 0.0), |ui| {
                ui.set_width(width);
                ui.colored_label(palette(ui.ctx()).error, message.as_str());
            });
            if Button::icon(glyph::CLOSE, "Dismiss message")
                .show(ui)
                .clicked()
            {
                cx.engine.state().notice = None;
            }
        });
    });
}
