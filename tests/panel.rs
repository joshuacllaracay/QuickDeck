//! Drives the real quick panel without a window. The engine has no Windows workers
//! here, so nothing in these tests can change a setting on this computer.

use std::sync::Arc;

use eframe::egui::{
    self, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Role, accesskit, vec2,
};
use quickdeck::{
    edits::{Change, Edit, Reading},
    engine::{Audio, AudioEndpoint, Engine, Msg, Receivers},
    model::{ControlId, Pin, PinTarget},
    ui::{
        panel::{self, PanelState},
        rows::{Cx, Place, slider_id},
        theme,
    },
    win::system::Accent,
};

struct Harness {
    ctx: egui::Context,
    engine: Arc<Engine>,
    rx: Receivers,
    panel: PanelState,
    nodes: Vec<(accesskit::NodeId, accesskit::Node)>,
    height: f32,
    time: f64,
}

fn endpoint(id: &str, name: &str, is_output: bool) -> AudioEndpoint {
    AudioEndpoint {
        id: id.into(),
        name: name.into(),
        is_output,
        unsupported: None,
    }
}

fn topology(output: &str) -> Audio {
    let mut endpoints = vec![
        endpoint("speakers", "Speakers", true),
        endpoint("mic", "Array mic", false),
    ];
    if output == "headset" {
        endpoints.push(endpoint("headset", "Headset", true));
    }
    Audio {
        loaded: true,
        endpoints,
        default_output: Some(output.into()),
        default_input: Some("mic".into()),
        error: None,
    }
}

impl Harness {
    fn new() -> Self {
        let (engine, rx) = Engine::new(None);
        engine.update_prefs(|p| p.welcomed = true);
        {
            let mut s = engine.state();
            s.set_audio(topology("headset"));
            s.observe(
                ControlId::PointerSpeed,
                Reading {
                    value: 10,
                    muted: None,
                },
            );
            for (id, value) in [("headset", 40), ("speakers", 25), ("mic", 70)] {
                s.observe(
                    ControlId::Endpoint(id.into()),
                    Reading {
                        value,
                        muted: Some(false),
                    },
                );
            }
        }
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        theme::install_fonts(&ctx);
        theme::apply(&ctx, Accent::default());
        let mut h = Self {
            ctx,
            engine,
            rx,
            panel: PanelState::default(),
            nodes: vec![],
            height: 0.0,
            time: 0.0,
        };
        h.frame(vec![]);
        h.frame(vec![]);
        h
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.time += 0.05;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(panel::WIDTH, 1000.0))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let (view, prefs) = (self.engine.view(), self.engine.prefs());
        let cx = Cx {
            engine: &self.engine,
            view: &view,
            prefs: &prefs,
            place: Place::Core,
        };
        let (state, height) = (&mut self.panel, &mut self.height);
        let mut out = self
            .ctx
            .run_ui(input, |ui| *height = panel::show(ui, cx, state, 1000.0).0);
        out.textures_delta.clear(); // nothing is painted here
        self.nodes = out
            .platform_output
            .accesskit_update
            .map(|u| u.nodes)
            .unwrap_or_default();
    }

    fn rect(&self, name: &str) -> Rect {
        let node = self.nodes.iter().find(|(_, n)| n.label() == Some(name));
        let b = node
            .and_then(|(_, n)| n.bounds())
            .unwrap_or_else(|| panic!("no widget named {name:?}"));
        Rect::from_min_max(
            Pos2::new(b.x0 as f32, b.y0 as f32),
            Pos2::new(b.x1 as f32, b.y1 as f32),
        )
    }

    fn button(&mut self, pos: Pos2, pressed: bool) {
        let button = PointerButton::Primary;
        self.frame(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]);
    }

    fn click(&mut self, name: &str) {
        let at = self.rect(name).center();
        self.button(at, true);
        self.button(at, false);
        self.frame(vec![]);
    }

    fn key(&mut self, key: Key) {
        let press = |pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![press(true), press(false)]);
        if self.ctx.has_requested_repaint() {
            self.frame(vec![]);
        }
    }

    fn edits(&self) -> Vec<Edit> {
        [&self.rx.input, &self.rx.audio, &self.rx.display]
            .into_iter()
            .flat_map(|r| r.try_iter())
            .filter_map(|m| if let Msg::Edit(e) = m { Some(e) } else { None })
            .collect()
    }
}

fn at(r: Rect, t: f32) -> Pos2 {
    Pos2::new(r.left() + 10.0 + t * (r.width() - 20.0), r.center().y)
}

#[test]
fn opening_the_panel_changes_nothing() {
    let h = Harness::new();
    assert!(h.edits().is_empty());
}

#[test]
fn both_core_sliders_fit_without_scrolling() {
    let h = Harness::new();
    assert!(h.height < 520.0, "panel is {} points tall", h.height);
    assert!(h.rect("Pointer speed").bottom() < 200.0);
    assert!(h.rect("Headset volume").bottom() < 320.0);
}

#[test]
fn one_click_on_a_preset_changes_the_speed_and_undo_restores_it() {
    let mut h = Harness::new();
    h.click("Fast 14");
    let edits = h.edits();
    assert_eq!(edits.len(), 1);
    assert_eq!(
        (edits[0].change, edits[0].commit),
        (Change::Value(14), true)
    );
    h.click("Undo to 10");
    assert_eq!(h.edits()[0].change, Change::Value(10));
}

#[test]
fn a_drag_previews_then_commits_once_as_one_undo() {
    let mut h = Harness::new();
    let r = h.rect("Pointer speed");
    h.button(at(r, 0.5), true);
    for t in [0.6, 0.7, 0.8, 1.0] {
        h.frame(vec![Event::PointerMoved(at(r, t))]);
    }
    h.button(at(r, 1.0), false);
    let edits = h.edits();
    assert_eq!(edits.iter().filter(|e| e.commit).count(), 1);
    assert_eq!(
        (edits.last().unwrap().change, edits.last().unwrap().commit),
        (Change::Value(20), true)
    );
    assert!(edits.len() > 3, "the drag should preview");
    assert_eq!(h.engine.view().undo_speed, Some(10));
}

#[test]
fn unplugging_a_headset_mid_drag_leaves_the_speakers_alone() {
    let mut h = Harness::new();
    let r = h.rect("Headset volume");
    h.button(at(r, 0.5), true);
    h.frame(vec![Event::PointerMoved(at(r, 0.8))]);
    assert!(
        h.edits()
            .iter()
            .all(|e| e.id == ControlId::Endpoint("headset".into()))
    );

    h.engine.state().set_audio(topology("speakers"));
    h.frame(vec![]);
    for t in [0.85, 0.9, 1.0] {
        h.frame(vec![Event::PointerMoved(at(r, t))]);
    }
    h.button(at(r, 1.0), false);
    h.frame(vec![]);
    assert!(
        h.edits().is_empty(),
        "no edit may reach the new default device"
    );
    assert_eq!(
        h.engine
            .view()
            .value(&ControlId::Endpoint("speakers".into())),
        Some(25)
    );
}

#[test]
fn mute_is_its_own_button() {
    let mut h = Harness::new();
    h.click("Mute Array mic");
    let edits = h.edits();
    assert_eq!(edits.len(), 1);
    assert_eq!(
        (edits[0].id.clone(), edits[0].change),
        (ControlId::Endpoint("mic".into()), Change::Mute(true))
    );
    h.rect("Unmute Array mic"); // the muted state is announced
}

#[test]
fn the_keyboard_reaches_and_moves_the_sliders() {
    let mut h = Harness::new();
    let slider = slider_id(Place::Core, &ControlId::PointerSpeed);
    let reached = (0..12).any(|_| {
        h.key(Key::Tab);
        h.ctx.memory(|m| m.has_focus(slider))
    });
    assert!(reached, "Tab never reached the pointer speed slider");
    h.key(Key::ArrowRight);
    assert_eq!(h.engine.view().speed(), Some(11));
    h.key(Key::End);
    assert_eq!(h.engine.view().speed(), Some(20));
    h.key(Key::ArrowRight);
    assert_eq!(h.engine.view().speed(), Some(20), "stays inside 1 to 20");
}

#[test]
fn every_button_and_slider_has_an_accessible_name() {
    let h = Harness::new();
    let mut seen = 0;
    for (_, n) in &h.nodes {
        if matches!(n.role(), Role::Button | Role::Slider | Role::Switch) {
            seen += 1;
            assert!(
                n.label().is_some_and(|l| !l.trim().is_empty()),
                "unnamed {:?}",
                n.role()
            );
        }
    }
    assert!(seen >= 10);
}

#[test]
fn a_pin_for_the_default_device_and_a_missing_one_can_coexist() {
    let mut h = Harness::new();
    let pin = |target, name: &str| Pin {
        target,
        name: name.into(),
    };
    h.engine.update_prefs(|p| {
        p.pins = vec![
            pin(
                PinTarget::Control(ControlId::Endpoint("headset".into())),
                "Headset",
            ),
            pin(
                PinTarget::Control(ControlId::Endpoint("gone".into())),
                "Old speaker",
            ),
            pin(PinTarget::Device("container:gone".into()), "Old mouse"),
        ];
    });
    h.engine.state().set_scan(Default::default());
    h.frame(vec![]);
    h.frame(vec![]);
    let sliders = h
        .nodes
        .iter()
        .filter(|(_, n)| n.label() == Some("Headset volume"))
        .count();
    assert_eq!(sliders, 2, "the default row and the pin");
    h.rect("Options for Old speaker");
    let missing = h
        .nodes
        .iter()
        .any(|(_, n)| n.label() == Some("Old speaker volume"));
    assert!(
        !missing,
        "a missing device must not get a working-looking slider"
    );
}

#[test]
fn a_typed_preset_name_survives_an_immediate_done_click() {
    let mut h = Harness::new();
    h.click("Edit speed presets");
    let field = h
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::TextInput)
        .expect("a name field");
    let b = field.1.bounds().unwrap();
    let at = Pos2::new(b.x1 as f32 - 6.0, ((b.y0 + b.y1) / 2.0) as f32);
    h.button(at, true);
    h.button(at, false);
    h.frame(vec![Event::Text("er".into())]);
    h.click("Finish editing presets");
    assert_eq!(h.engine.prefs().presets[0].name, "Slower");
    h.rect("Slower 6");
}
