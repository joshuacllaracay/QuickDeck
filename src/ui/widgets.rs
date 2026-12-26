//! Small Windows 11 style widgets with keyboard and screen reader support.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, EventFilter, Id, Key, Rect, Response, Role, Sense, Stroke,
    StrokeKind, Ui, Vec2, WidgetInfo, accesskit, pos2, vec2,
};

use super::theme::{self, Palette, palette};

const KEYBOARD_MODE: &str = "keyboard-mode";

/// Remembers whether the user is navigating by keyboard. Call once per frame.
pub fn track_input_mode(ui: &Ui) {
    let (keys, pointer) = ui.input(|i| {
        let nav = [
            Key::Tab,
            Key::ArrowUp,
            Key::ArrowDown,
            Key::ArrowLeft,
            Key::ArrowRight,
        ];
        (
            nav.iter().any(|k| i.key_pressed(*k)),
            i.pointer.any_pressed(),
        )
    });
    if keys || pointer {
        set_keyboard_mode(ui.ctx(), keys);
    }
}

pub fn set_keyboard_mode(ctx: &egui::Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(Id::unique(KEYBOARD_MODE), on));
}

/// Windows shows the focus rectangle only for keyboard users.
fn focus_ring(ui: &Ui, response: &Response, rect: Rect, radius: u8, p: &Palette) {
    let keyboard = ui
        .data(|d| d.get_temp(Id::unique(KEYBOARD_MODE)))
        .unwrap_or(false);
    if response.has_focus() && keyboard {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            CornerRadius::same(radius),
            Stroke::new(2.0, p.text),
            StrokeKind::Outside,
        );
    }
}

pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let p = palette(ui.ctx());
    egui::Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0, p.card_stroke))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

pub fn text(ui: &mut Ui, s: impl Into<String>) -> Response {
    ui.add(egui::Label::new(egui::RichText::new(s).font(theme::body())).truncate())
}

pub fn strong(ui: &mut Ui, s: impl Into<String>) -> Response {
    ui.add(egui::Label::new(egui::RichText::new(s).font(theme::strong())).truncate())
}

pub fn caption(ui: &mut Ui, s: impl Into<String>) -> Response {
    let color = palette(ui.ctx()).secondary;
    ui.add(egui::Label::new(egui::RichText::new(s).font(theme::caption()).color(color)).wrap())
}

/// One or two lines filling the rest of a row, centred on its height.
pub fn titles(ui: &mut Ui, title: &str, detail: Option<&str>, hover: &str) {
    let layout = match detail {
        Some(_) => egui::Layout::top_down(egui::Align::Min),
        None => egui::Layout::left_to_right(egui::Align::Center),
    };
    ui.with_layout(layout, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let hint = |r: Response| {
            if hover.is_empty() {
                r
            } else {
                r.on_hover_text(hover)
            }
        };
        hint(strong(ui, title));
        if let Some(detail) = detail {
            hint(caption(ui, detail));
        }
    });
}

pub fn error(ui: &mut Ui, s: impl Into<String>) -> Response {
    let color = palette(ui.ctx()).error;
    ui.add(egui::Label::new(egui::RichText::new(s).font(theme::caption()).color(color)).wrap())
}

pub fn icon(ui: &mut Ui, glyph: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
    let p = palette(ui.ctx());
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        glyph,
        theme::icon(16.0),
        p.text,
    );
}

/// A small label such as "Default" or "Connected".
pub fn chip(ui: &mut Ui, label: &str, color: Color32) {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), theme::caption(), color);
    let (rect, response) = ui.allocate_exact_size(galley.size() + vec2(12.0, 4.0), Sense::hover());
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(9),
        Stroke::new(1.0, color.gamma_multiply(0.6)),
        StrokeKind::Inside,
    );
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, color);
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, label));
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Standard,
    Accent,
    /// No background until hovered.
    Subtle,
}

pub struct Button<'a> {
    glyph: Option<&'a str>,
    label: Option<&'a str>,
    /// Read by screen readers and shown as a tooltip on icon-only buttons.
    name: &'a str,
    look: Look,
    width: Option<f32>,
    left: bool,
    toggled: Option<bool>,
}

impl<'a> Button<'a> {
    pub fn new(label: &'a str) -> Self {
        Self {
            glyph: None,
            label: Some(label),
            name: label,
            look: Look::Standard,
            width: None,
            left: false,
            toggled: None,
        }
    }
    pub fn icon(glyph: &'a str, name: &'a str) -> Self {
        Self {
            glyph: Some(glyph),
            label: None,
            look: Look::Subtle,
            ..Self::new(name)
        }
    }
    pub fn glyph(mut self, glyph: &'a str) -> Self {
        self.glyph = Some(glyph);
        self
    }
    pub fn look(mut self, look: Look) -> Self {
        self.look = look;
        self
    }
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }
    pub fn name(mut self, name: &'a str) -> Self {
        self.name = name;
        self
    }
    pub fn left(mut self) -> Self {
        self.left = true;
        self
    }
    /// Announces the button as an on/off button.
    pub fn toggled(mut self, on: bool) -> Self {
        self.toggled = Some(on);
        self
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        const HEIGHT: f32 = 32.0;
        const ICON: f32 = 16.0;
        let p = palette(ui.ctx());
        let pad = if self.label.is_some() { 11.0 } else { 8.0 };
        let gap = if self.glyph.is_some() && self.label.is_some() {
            8.0
        } else {
            0.0
        };
        let icon_width = if self.glyph.is_some() { ICON } else { 0.0 };
        let chrome = 2.0 * pad + gap + icon_width;
        let max_text = (self.width.unwrap_or_else(|| ui.available_width()) - chrome).max(8.0);
        let galley = self.label.map(|label| {
            let mut job = egui::text::LayoutJob::simple_singleline(
                label.to_owned(),
                theme::body(),
                Color32::PLACEHOLDER,
            );
            job.wrap = egui::text::TextWrapping::truncate_at_width(max_text);
            ui.fonts_mut(|f| f.layout_job(job))
        });
        let content = icon_width + gap + galley.as_ref().map_or(0.0, |g| g.size().x);
        let size = vec2(self.width.unwrap_or(content + 2.0 * pad), HEIGHT);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        let enabled = ui.is_enabled();
        response.widget_info(|| match self.toggled {
            Some(on) => WidgetInfo::selected(Role::Button, enabled, on, self.name),
            None => WidgetInfo::labeled(Role::Button, enabled, self.name),
        });

        let hovered = response.hovered() && enabled;
        let pressed = response.is_pointer_button_down_on();
        let (fill, stroke, color) = match self.look {
            Look::Accent => {
                let fade = if pressed {
                    0.8
                } else if hovered {
                    0.9
                } else {
                    1.0
                };
                (
                    p.accent.gamma_multiply(fade),
                    Color32::TRANSPARENT,
                    p.on_accent,
                )
            }
            look => {
                let fill = if pressed {
                    p.control_pressed
                } else if hovered {
                    p.control_hover
                } else if look == Look::Subtle {
                    Color32::TRANSPARENT
                } else {
                    p.control
                };
                let stroke = if look == Look::Subtle {
                    Color32::TRANSPARENT
                } else {
                    p.control_stroke
                };
                (fill, stroke, if pressed { p.secondary } else { p.text })
            }
        };
        let painter = ui.painter();
        painter.rect(
            rect,
            CornerRadius::same(4),
            fill,
            Stroke::new(1.0, stroke),
            StrokeKind::Inside,
        );
        let mut x = if self.left {
            rect.left() + pad
        } else {
            rect.center().x - content / 2.0
        };
        if let Some(glyph) = self.glyph {
            let at = pos2(x + ICON / 2.0, rect.center().y);
            painter.text(at, Align2::CENTER_CENTER, glyph, theme::icon(ICON), color);
            x += ICON + gap;
        }
        if let Some(galley) = galley {
            painter.galley(
                pos2(x, rect.center().y - galley.size().y / 2.0),
                galley,
                color,
            );
        }
        focus_ring(ui, &response, rect, 5, &p);
        if self.label.is_none() {
            response.on_hover_text(self.name)
        } else {
            response
        }
    }
}

/// On/off switch with its label on the left. Returns true when switched.
pub fn switch(ui: &mut Ui, label: &str, detail: Option<&str>, on: bool) -> bool {
    let p = palette(ui.ctx());
    ui.horizontal(|ui| {
        let label_width = (ui.available_width() - 48.0).max(40.0);
        ui.allocate_ui_with_layout(
            vec2(label_width, 24.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_width(label_width);
                text(ui, label);
                if let Some(detail) = detail {
                    caption(ui, detail);
                }
            },
        );
        let (rect, response) = ui.allocate_exact_size(vec2(40.0, 20.0), Sense::click());
        response.widget_info(|| WidgetInfo::selected(Role::Switch, ui.is_enabled(), on, label));
        let t = ui.ctx().animate_bool_with_time(response.id, on, 0.12);
        let (fill, stroke, knob) = if on {
            (p.accent, p.accent, p.on_accent)
        } else {
            (Color32::TRANSPARENT, p.rail, p.rail)
        };
        ui.painter().rect(
            rect,
            CornerRadius::same(10),
            fill,
            Stroke::new(1.0, stroke),
            StrokeKind::Inside,
        );
        let x = egui::lerp(rect.left() + 10.0..=rect.right() - 10.0, t);
        let radius = if response.hovered() { 7.0 } else { 6.0 };
        ui.painter()
            .circle_filled(pos2(x, rect.center().y), radius, knob);
        focus_ring(ui, &response, rect, 11, &p);
        response.clicked()
    })
    .inner
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slide {
    pub value: u32,
    /// False while the thumb is still being dragged.
    pub commit: bool,
}

/// A horizontal slider over whole numbers. `id` must identify the target device, so
/// that a drag ends, instead of moving on, when the row starts showing another device.
pub fn slider(
    ui: &mut Ui,
    id: Id,
    name: &str,
    value: u32,
    range: std::ops::RangeInclusive<u32>,
    page: u32,
    width: f32,
) -> Option<Slide> {
    const RADIUS: f32 = 10.0;
    let p = palette(ui.ctx());
    let (min, max) = (*range.start(), *range.end());
    let (_, rect) = ui.allocate_space(vec2(width, 32.0));
    let response = ui.interact(rect, id, Sense::click_and_drag());
    let drag_id = id.with("dragging");
    let mut out = None;
    let mut shown = value.clamp(min, max);

    let from_x = |x: f32| {
        let t = egui::remap_clamp(x, rect.left() + RADIUS..=rect.right() - RADIUS, 0.0..=1.0);
        min + (t * (max - min) as f32).round() as u32
    };
    // While the button is down the thumb follows the pointer, not late notifications.
    let dragging: Option<u32> = ui.data(|d| d.get_temp(drag_id));
    if response.is_pointer_button_down_on()
        && let Some(at) = response.interact_pointer_pos()
    {
        shown = from_x(at.x);
        if dragging.unwrap_or(value) != shown {
            out = Some(Slide {
                value: shown,
                commit: false,
            });
        }
        ui.data_mut(|d| d.insert_temp(drag_id, shown));
        response.request_focus();
    } else if let Some(last) = dragging {
        ui.data_mut(|d| d.remove::<u32>(drag_id));
        shown = last;
        out = Some(Slide {
            value: last,
            commit: true,
        });
    }

    if response.has_focus() {
        let filter = EventFilter {
            horizontal_arrows: true,
            vertical_arrows: false,
            ..Default::default()
        };
        ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
        if response.gained_focus() {
            // The arrow keys only stay with the slider from the next frame on.
            ui.ctx().request_repaint();
        }
    }
    if let Some(target) = key_target(ui, &response, shown, min, max, page) {
        shown = target;
        if target != value {
            out = Some(Slide {
                value: target,
                commit: true,
            });
        }
    }

    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::slider(enabled, f64::from(shown), name));
    ui.ctx().accesskit_node_builder(id, |node| {
        node.set_min_numeric_value(f64::from(min));
        node.set_max_numeric_value(f64::from(max));
        node.set_numeric_value_step(1.0);
        for action in [
            accesskit::Action::SetValue,
            accesskit::Action::Increment,
            accesskit::Action::Decrement,
        ] {
            node.add_action(action);
        }
    });

    let t = if max > min {
        (shown - min) as f32 / (max - min) as f32
    } else {
        0.0
    };
    let x = egui::lerp(rect.left() + RADIUS..=rect.right() - RADIUS, t);
    let y = rect.center().y;
    let rail = Rect::from_min_max(
        pos2(rect.left() + 2.0, y - 2.0),
        pos2(rect.right() - 2.0, y + 2.0),
    );
    let filled = Rect::from_min_max(rail.min, pos2(x, rail.max.y));
    let (accent, rail_color) = if enabled {
        (p.accent, p.rail)
    } else {
        (p.control_stroke, p.control_stroke)
    };
    let painter = ui.painter();
    painter.rect_filled(rail, CornerRadius::same(2), rail_color);
    painter.rect_filled(filled, CornerRadius::same(2), accent);
    painter.circle(
        pos2(x, y),
        RADIUS,
        p.thumb,
        Stroke::new(1.0, p.control_stroke),
    );
    let inner = if response.is_pointer_button_down_on() {
        5.0
    } else if response.hovered() {
        7.0
    } else {
        6.0
    };
    painter.circle_filled(pos2(x, y), inner, accent);
    focus_ring(ui, &response, rect, 6, &p);
    out
}

/// Arrow, Page, Home and End keys plus the matching screen reader actions.
fn key_target(
    ui: &Ui,
    response: &Response,
    now: u32,
    min: u32,
    max: u32,
    page: u32,
) -> Option<u32> {
    use accesskit::Action;
    let id = response.id;
    let focused = response.has_focus();
    ui.input(|i| {
        let keys = |k: Key| if focused { i.num_presses(k) as i64 } else { 0 };
        let asks = |a: Action| i.num_accesskit_action_requests(id, a) as i64;
        let set = i
            .accesskit_action_requests(id, Action::SetValue)
            .filter_map(|r| match r.data {
                Some(accesskit::ActionData::NumericValue(v)) => Some(v.round() as i64),
                _ => None,
            })
            .last();
        let step = keys(Key::ArrowRight) - keys(Key::ArrowLeft) + asks(Action::Increment)
            - asks(Action::Decrement)
            + i64::from(page) * (keys(Key::PageUp) - keys(Key::PageDown));
        let target = if keys(Key::Home) > 0 {
            i64::from(min)
        } else if keys(Key::End) > 0 {
            i64::from(max)
        } else if let Some(v) = set {
            v
        } else if step != 0 {
            i64::from(now) + step
        } else {
            return None;
        };
        Some(target.clamp(i64::from(min), i64::from(max)) as u32)
    })
}

/// Right-aligned number next to a slider.
pub fn value(ui: &mut Ui, s: &str, width: f32) {
    let p = palette(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(vec2(width, 32.0), Sense::hover());
    ui.painter().text(
        rect.right_center(),
        Align2::RIGHT_CENTER,
        s,
        theme::strong(),
        p.text,
    );
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, s));
}

/// Mutually exclusive choices in one row.
pub fn segmented(ui: &mut Ui, name: &str, choices: &[(u32, &str)], current: u32) -> Option<u32> {
    let mut picked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let count = choices.len().max(1) as f32;
        let width = ((ui.available_width() - 4.0 * (count - 1.0)) / count).min(110.0);
        for (value, label) in choices {
            let on = *value == current;
            let look = if on { Look::Accent } else { Look::Standard };
            let full = format!("{name}: {label}");
            if Button::new(label)
                .name(&full)
                .look(look)
                .width(width)
                .toggled(on)
                .show(ui)
                .clicked()
                && !on
            {
                picked = Some(*value);
            }
        }
    });
    picked
}

pub fn separator(ui: &mut Ui) {
    let p = palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, p.card_stroke);
}
