//! Colours, fonts and icon glyphs that follow Windows 11.

use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, Theme,
    Visuals,
};

use crate::win::system::Accent;

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub background: Color32,
    pub card: Color32,
    pub card_stroke: Color32,
    pub control: Color32,
    pub control_hover: Color32,
    pub control_pressed: Color32,
    pub control_stroke: Color32,
    pub text: Color32,
    pub secondary: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub rail: Color32,
    pub thumb: Color32,
    pub error: Color32,
    pub good: Color32,
}

impl Palette {
    pub fn new(dark: bool, accent: Accent) -> Self {
        let rgb = |[r, g, b]: [u8; 3]| Color32::from_rgb(r, g, b);
        if dark {
            Self {
                background: Color32::from_gray(0x20),
                card: Color32::from_gray(0x2B),
                card_stroke: Color32::from_gray(0x35),
                control: Color32::from_gray(0x38),
                control_hover: Color32::from_gray(0x40),
                control_pressed: Color32::from_gray(0x32),
                control_stroke: Color32::from_gray(0x48),
                text: Color32::WHITE,
                secondary: Color32::from_gray(0xC8),
                accent: rgb(accent.on_dark),
                on_accent: Color32::BLACK,
                rail: Color32::from_gray(0x8C),
                thumb: Color32::from_gray(0x4C),
                error: Color32::from_rgb(0xFF, 0x99, 0xA4),
                good: Color32::from_rgb(0x6C, 0xCB, 0x5F),
            }
        } else {
            Self {
                background: Color32::from_gray(0xF3),
                card: Color32::from_gray(0xFC),
                card_stroke: Color32::from_gray(0xE3),
                control: Color32::from_gray(0xFF),
                control_hover: Color32::from_gray(0xF4),
                control_pressed: Color32::from_gray(0xEC),
                control_stroke: Color32::from_gray(0xD2),
                text: Color32::from_gray(0x1B),
                secondary: Color32::from_gray(0x5A),
                accent: rgb(accent.on_light),
                on_accent: Color32::WHITE,
                rail: Color32::from_gray(0x88),
                thumb: Color32::WHITE,
                error: Color32::from_rgb(0xC4, 0x2B, 0x1C),
                good: Color32::from_rgb(0x0F, 0x7B, 0x0F),
            }
        }
    }
}

pub const BODY: f32 = 14.0;
pub const CAPTION: f32 = 12.0;

pub fn body() -> FontId {
    FontId::proportional(BODY)
}
pub fn caption() -> FontId {
    FontId::proportional(CAPTION)
}
pub fn strong() -> FontId {
    FontId::new(BODY, FontFamily::Name("strong".into()))
}
pub fn title() -> FontId {
    FontId::new(20.0, FontFamily::Name("strong".into()))
}
pub fn icon(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

/// Glyphs from Segoe Fluent Icons, which ships with Windows 11.
pub mod glyph {
    pub const MOUSE: &str = "\u{E962}";
    pub const SPEAKER: &str = "\u{E767}";
    pub const MUTED: &str = "\u{E74F}";
    pub const MICROPHONE: &str = "\u{E720}";
    pub const MICROPHONE_OFF: &str = "\u{EC54}";
    pub const UNDO: &str = "\u{E7A7}";
    pub const PLUS: &str = "\u{E710}";
    pub const MINUS: &str = "\u{E738}";
    pub const EDIT: &str = "\u{E70F}";
    pub const DONE: &str = "\u{E73E}";
    pub const SETTINGS: &str = "\u{E713}";
    pub const DEVICES: &str = "\u{E772}";
    pub const MORE: &str = "\u{E712}";
    pub const PIN: &str = "\u{E718}";
    pub const PINNED: &str = "\u{E841}";
    pub const DOWN: &str = "\u{E70D}";
    pub const RIGHT: &str = "\u{E76C}";
    pub const REFRESH: &str = "\u{E72C}";
    pub const KEYBOARD: &str = "\u{E765}";
    pub const BRIGHTNESS: &str = "\u{E706}";
    pub const DISPLAY: &str = "\u{E7F4}";
    pub const TOUCHPAD: &str = "\u{EFA5}";
    pub const CAMERA: &str = "\u{E722}";
    pub const CONTROLLER: &str = "\u{E7FC}";
    pub const PRINTER: &str = "\u{E749}";
    pub const BLUETOOTH: &str = "\u{E702}";
    pub const STORAGE: &str = "\u{EDA2}";
    pub const USB: &str = "\u{E88E}";
    pub const NETWORK: &str = "\u{E839}";
    pub const SYSTEM: &str = "\u{E770}";
    pub const UNKNOWN: &str = "\u{E9CE}";
    pub const OPEN: &str = "\u{E8A7}";
    pub const CLOSE: &str = "\u{E711}";
}

/// Uses the fonts already installed with Windows; nothing is bundled.
pub fn install_fonts(ctx: &egui::Context) {
    let folder = std::env::var_os("SystemRoot")
        .map_or_else(|| "C:\\Windows".into(), std::path::PathBuf::from);
    let read = |file: &str| std::fs::read(folder.join("Fonts").join(file)).ok();
    let mut fonts = FontDefinitions::default();
    let fallback = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let mut add = |family: FontFamily, files: &[&str]| {
        let mut list = fallback.clone();
        if let Some((name, data)) = files.iter().find_map(|f| read(f).map(|d| (*f, d))) {
            fonts
                .font_data
                .insert(name.into(), Arc::new(FontData::from_owned(data)));
            list.insert(0, name.into());
        }
        fonts.families.insert(family, list);
    };
    add(FontFamily::Proportional, &["segoeui.ttf"]);
    add(
        FontFamily::Name("strong".into()),
        &["seguisb.ttf", "segoeuib.ttf", "segoeui.ttf"],
    );
    add(
        FontFamily::Name("icons".into()),
        &["SegoeIcons.ttf", "segmdl2.ttf"],
    );
    ctx.set_fonts(fonts);
}

/// Applies the palette to the toolkit's own widgets: text fields, menus, tooltips.
pub fn apply(ctx: &egui::Context, accent: Accent) {
    for (theme, dark) in [(Theme::Dark, true), (Theme::Light, false)] {
        let p = Palette::new(dark, accent);
        let mut v = if dark {
            Visuals::dark()
        } else {
            Visuals::light()
        };
        v.override_text_color = Some(p.text);
        v.weak_text_color = Some(p.secondary);
        v.panel_fill = p.background;
        v.window_fill = p.card;
        v.window_stroke = Stroke::new(1.0, p.control_stroke);
        v.extreme_bg_color = p.control;
        v.selection.bg_fill = p.accent.gamma_multiply(0.45);
        v.selection.stroke = Stroke::new(1.0, p.text);
        v.hyperlink_color = p.accent;
        v.error_fg_color = p.error;
        v.menu_corner_radius = CornerRadius::same(8);
        v.window_corner_radius = CornerRadius::same(8);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.card_stroke);
        for (w, fill, stroke) in [
            (
                &mut v.widgets.inactive,
                p.control,
                Stroke::new(1.0, p.control_stroke),
            ),
            (
                &mut v.widgets.hovered,
                p.control_hover,
                Stroke::new(1.0, p.control_stroke),
            ),
            (
                &mut v.widgets.active,
                p.control_pressed,
                Stroke::new(2.0, p.accent),
            ),
            (
                &mut v.widgets.open,
                p.control_hover,
                Stroke::new(1.0, p.control_stroke),
            ),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.bg_stroke = stroke;
            w.corner_radius = CornerRadius::same(4);
            w.expansion = 0.0;
        }
        ctx.style_mut_of(theme, |s| {
            s.visuals = v;
            s.spacing.item_spacing = egui::vec2(8.0, 6.0);
            s.spacing.button_padding = egui::vec2(10.0, 5.0);
            s.spacing.scroll = egui::style::ScrollStyle::thin();
            s.interaction.selectable_labels = false;
            s.interaction.tooltip_delay = 0.35;
        });
    }
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("accent"), accent));
}

/// The palette for the theme currently in effect.
pub fn palette(ctx: &egui::Context) -> Palette {
    let accent = ctx
        .data(|d| d.get_temp(egui::Id::unique("accent")))
        .unwrap_or_default();
    Palette::new(ctx.theme() == Theme::Dark, accent)
}
