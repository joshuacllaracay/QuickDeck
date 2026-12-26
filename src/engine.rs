//! Shared state between the UI, the tray and the Windows workers.
//!
//! The UI only talks to [`Engine`]. Each worker owns one group of Windows calls on
//! its own thread, sleeps until it has something to do, and publishes results here.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        mpsc::{self, Receiver, Sender},
    },
    thread::JoinHandle,
};

use crate::{
    destinations::Destination,
    edits::{Change, Edit, Outcome, Reading, SpeedHistory},
    inventory::{self, DeviceGroup, Scan},
    model::{ControlError, ControlId, checked_speed},
    placement::Rect,
    prefs::{HotkeySlot, Prefs, Store},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioEndpoint {
    pub id: String,
    pub name: String,
    pub is_output: bool,
    /// Why the volume cannot be changed, when Windows offers no volume interface.
    pub unsupported: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Audio {
    pub loaded: bool,
    pub endpoints: Vec<AudioEndpoint>,
    pub default_output: Option<String>,
    pub default_input: Option<String>,
    pub error: Option<String>,
}

impl Audio {
    pub fn endpoint(&self, id: &str) -> Option<&AudioEndpoint> {
        self.endpoints.iter().find(|e| e.id == id)
    }
    pub fn default_endpoint(&self, output: bool) -> Option<&AudioEndpoint> {
        let id = if output {
            &self.default_output
        } else {
            &self.default_input
        };
        id.as_deref().and_then(|id| self.endpoint(id))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Display {
    /// Device instance ID of the monitor.
    pub key: String,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub hz: Option<f32>,
    /// Supported brightness levels; `None` without a verified Windows interface.
    pub levels: Option<Vec<u8>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Displays {
    pub loaded: bool,
    pub list: Vec<Display>,
    pub error: Option<String>,
}

/// Everything the UI needs for one frame. Cloning it is cheap, so the UI never
/// holds the lock while it draws or sends an edit.
#[derive(Clone, Default)]
pub struct View {
    pub readings: HashMap<ControlId, Reading>,
    pub errors: HashMap<ControlId, String>,
    pub audio: Audio,
    pub displays: Displays,
    pub devices: Arc<Vec<DeviceGroup>>,
    pub devices_loaded: bool,
    pub scanning: bool,
    pub devices_error: Option<String>,
    pub hotkey_errors: HashMap<HotkeySlot, String>,
    /// A message for the user that belongs to no single control.
    pub notice: Option<String>,
    /// Pointer speed that Undo would restore.
    pub undo_speed: Option<u8>,
}

impl View {
    pub fn value(&self, id: &ControlId) -> Option<u32> {
        self.readings.get(id).map(|r| r.value)
    }

    pub fn speed(&self) -> Option<u8> {
        self.value(&ControlId::PointerSpeed)
            .and_then(|v| u8::try_from(v).ok())
    }
}

#[derive(Default)]
pub struct State {
    view: View,
    pub history: SpeedHistory,
    scan: Scan,
    next_seq: u64,
    /// Latest edit sent and latest edit finished, per control.
    sent: HashMap<ControlId, u64>,
    done: HashMap<ControlId, u64>,
}

impl std::ops::Deref for State {
    type Target = View;
    fn deref(&self) -> &View {
        &self.view
    }
}

impl std::ops::DerefMut for State {
    fn deref_mut(&mut self) -> &mut View {
        &mut self.view
    }
}

impl State {
    fn is_pending(&self, id: &ControlId) -> bool {
        self.sent.get(id) != self.done.get(id)
    }

    /// Records an edit and shows it immediately; Windows confirms or corrects it later.
    fn begin(&mut self, id: ControlId, change: Change, commit: bool) -> Edit {
        self.errors.remove(&id);
        if id == ControlId::PointerSpeed
            && let Change::Value(after) = change
            && let Some(before) = self.speed()
        {
            if commit {
                self.history.commit(before, after as u8);
            } else {
                self.history.preview(before);
            }
        }
        if let Some(r) = self.readings.get_mut(&id) {
            match change {
                Change::Value(v) => r.value = v,
                Change::Mute(m) => r.muted = Some(m),
            }
        }
        self.next_seq += 1;
        self.sent.insert(id.clone(), self.next_seq);
        Edit {
            id,
            change,
            commit,
            seq: self.next_seq,
        }
    }

    /// Takes the result of an edit. Results overtaken by a newer edit are ignored.
    pub fn settle(&mut self, edit: &Edit, outcome: Outcome) {
        if self.sent.get(&edit.id) != Some(&edit.seq) {
            return;
        }
        self.done.insert(edit.id.clone(), edit.seq);
        match outcome.reading {
            Some(r) => {
                self.readings.insert(edit.id.clone(), r);
            }
            None => {
                self.readings.remove(&edit.id);
            }
        }
        if let Some(error) = outcome.error {
            if edit.id == ControlId::PointerSpeed {
                self.history.forget();
            }
            self.errors.insert(edit.id.clone(), error.to_string());
        }
    }

    /// Takes a value that changed outside QuickDeck, or was read again.
    pub fn observe(&mut self, id: ControlId, reading: Reading) {
        if self.is_pending(&id) {
            return; // our own read-back is on its way
        }
        let old = self.readings.insert(id.clone(), reading);
        if old.is_none() {
            self.errors.remove(&id); // it could not be read before, and now it can
        }
        if id == ControlId::PointerSpeed
            && old.is_some_and(|o| o != reading)
            && !self.history.in_gesture()
        {
            self.history.forget();
        }
    }

    /// Replaces the audio topology and drops everything about departed endpoints.
    pub fn set_audio(&mut self, audio: Audio) {
        let gone = |id: &ControlId| match id {
            ControlId::Endpoint(e) => audio.endpoint(e).is_none(),
            _ => false,
        };
        self.readings.retain(|id, _| !gone(id));
        self.errors.retain(|id, _| !gone(id));
        self.sent.retain(|id, _| !gone(id));
        self.done.retain(|id, _| !gone(id));
        self.audio = audio;
        self.regroup();
    }

    pub fn set_displays(&mut self, displays: Displays) {
        let gone = |id: &ControlId| match id {
            ControlId::Brightness(k) => !displays.list.iter().any(|d| &d.key == k),
            _ => false,
        };
        self.readings.retain(|id, _| !gone(id));
        self.errors.retain(|id, _| !gone(id));
        self.displays = displays;
    }

    pub fn set_scan(&mut self, scan: Scan) {
        self.scan = scan;
        self.devices_loaded = true;
        self.devices_error = None;
        self.regroup();
    }

    fn regroup(&mut self) {
        if self.devices_loaded {
            let active: Vec<String> = self
                .audio
                .endpoints
                .iter()
                .map(|e| e.id.to_lowercase())
                .collect();
            self.devices = Arc::new(inventory::group(&self.scan, &active));
        }
    }
}

/// Messages for a worker thread. Not every worker uses every message.
#[derive(Debug)]
pub enum Msg {
    Edit(Edit),
    Refresh,
    /// An audio endpoint stopped being available.
    EndpointGone(String),
    /// Volume or mute changed outside QuickDeck.
    EndpointChanged {
        id: String,
        reading: Reading,
    },
    Stop,
}

/// Requests from the tray and hotkeys to the UI thread.
#[derive(Clone, Debug, PartialEq)]
pub enum UiEvent {
    /// `anchor` is the tray icon when it was clicked, `None` for the shortcut.
    TogglePanel {
        anchor: Option<Rect>,
    },
    ShowPanel,
    OpenDashboard {
        preferences: bool,
    },
    Quit,
}

struct Channels {
    input: Sender<Msg>,
    audio: Sender<Msg>,
    display: Sender<Msg>,
    devices: Sender<Msg>,
}

pub struct Receivers {
    pub input: Receiver<Msg>,
    pub audio: Receiver<Msg>,
    pub display: Receiver<Msg>,
    pub devices: Receiver<Msg>,
}

type Hook = Box<dyn Fn() + Send + Sync>;

pub struct Engine {
    state: Mutex<State>,
    prefs: Mutex<Prefs>,
    store: Option<Store>,
    channels: Channels,
    ui_events: Mutex<Vec<UiEvent>>,
    repaint: OnceLock<Hook>,
    /// Tells the tray thread that hotkeys or the tooltip need another look.
    tray_changed: OnceLock<Hook>,
    threads: Mutex<Vec<JoinHandle<()>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Engine {
    /// Creates an engine without any Windows workers attached.
    pub fn new(store: Option<Store>) -> (Arc<Self>, Receivers) {
        let (input, input_rx) = mpsc::channel();
        let (audio, audio_rx) = mpsc::channel();
        let (display, display_rx) = mpsc::channel();
        let (devices, devices_rx) = mpsc::channel();
        let (prefs, note) = store.as_ref().map_or_else(Default::default, Store::load);
        let engine = Arc::new(Self {
            state: Mutex::new(State {
                view: View {
                    notice: note,
                    ..Default::default()
                },
                ..Default::default()
            }),
            prefs: Mutex::new(prefs),
            store,
            channels: Channels {
                input,
                audio,
                display,
                devices,
            },
            ui_events: Mutex::default(),
            repaint: OnceLock::new(),
            tray_changed: OnceLock::new(),
            threads: Mutex::default(),
        });
        let rx = Receivers {
            input: input_rx,
            audio: audio_rx,
            display: display_rx,
            devices: devices_rx,
        };
        (engine, rx)
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    /// A copy of the current state for drawing one frame.
    pub fn view(&self) -> View {
        let state = self.state();
        View {
            undo_speed: state.history.can_undo(),
            ..state.view.clone()
        }
    }

    /// Ends a slider gesture that was cut short, for example by closing the panel,
    /// so the speed in effect is also the one that is saved.
    pub fn finish_gesture(&self) {
        let speed = {
            let s = self.state();
            s.speed().filter(|_| s.history.in_gesture())
        };
        if let Some(speed) = speed {
            self.set_speed(speed);
        }
    }

    pub fn prefs(&self) -> Prefs {
        lock(&self.prefs).clone()
    }

    /// Changes preferences and saves them if they are different.
    pub fn update_prefs(&self, change: impl FnOnce(&mut Prefs)) {
        let mut prefs = lock(&self.prefs);
        let before = prefs.clone();
        change(&mut prefs);
        if *prefs == before {
            return;
        }
        let saved = self.store.as_ref().map(|s| s.save(&prefs));
        drop(prefs);
        if let Some(Err(e)) = saved {
            self.state().notice = Some(format!("Preferences could not be saved: {e}"));
        }
        self.notify();
    }

    pub fn on_repaint(&self, hook: impl Fn() + Send + Sync + 'static) {
        let _ = self.repaint.set(Box::new(hook));
    }

    pub fn on_tray_change(&self, hook: impl Fn() + Send + Sync + 'static) {
        let _ = self.tray_changed.set(Box::new(hook));
    }

    /// Wakes the UI and the tray after something changed.
    pub fn notify(&self) {
        for hook in [&self.repaint, &self.tray_changed] {
            if let Some(hook) = hook.get() {
                hook();
            }
        }
    }

    /// Redraws the UI without waking the tray.
    pub fn repaint(&self) {
        if let Some(repaint) = self.repaint.get() {
            repaint();
        }
    }

    pub fn send_ui(&self, event: UiEvent) {
        lock(&self.ui_events).push(event);
        self.repaint();
    }

    pub fn take_ui_events(&self) -> Vec<UiEvent> {
        std::mem::take(&mut *lock(&self.ui_events))
    }

    /// Requests one change. `commit` is false while a slider is moving.
    pub fn edit(&self, id: ControlId, change: Change, commit: bool) {
        let mut state = self.state();
        if id == ControlId::PointerSpeed
            && let Change::Value(v) = change
            && let Err(e) = checked_speed(i64::from(v))
        {
            state.errors.insert(id, e.to_string());
            return;
        }
        let channel = match &id {
            ControlId::Endpoint(_) => &self.channels.audio,
            ControlId::Brightness(_) => &self.channels.display,
            _ => &self.channels.input,
        };
        let edit = state.begin(id, change, commit);
        // Sending inside the lock keeps the queue in sequence order.
        let _ = channel.send(Msg::Edit(edit));
        drop(state);
        self.notify();
    }

    pub fn set_speed(&self, speed: u8) {
        self.edit(
            ControlId::PointerSpeed,
            Change::Value(u32::from(speed)),
            true,
        );
    }

    pub fn apply_preset(&self, index: usize) {
        if let Some(p) = self.prefs().presets.get(index) {
            self.set_speed(p.speed);
        }
    }

    pub fn undo_speed(&self) {
        let undo = self.state().history.take_undo();
        if let Some(speed) = undo {
            self.set_speed(speed);
            self.state().history.forget(); // undo is one step, not a toggle
        }
    }

    /// Re-reads the settings shown on the quick panel. Never writes anything.
    pub fn refresh_controls(&self) {
        for c in [
            &self.channels.input,
            &self.channels.audio,
            &self.channels.display,
        ] {
            let _ = c.send(Msg::Refresh);
        }
    }

    pub fn refresh_input(&self) {
        let _ = self.channels.input.send(Msg::Refresh);
    }

    pub fn refresh_devices(&self) {
        let _ = self.channels.devices.send(Msg::Refresh);
    }

    pub fn refresh_displays(&self) {
        let _ = self.channels.display.send(Msg::Refresh);
    }

    pub fn audio_sender(&self) -> Sender<Msg> {
        self.channels.audio.clone()
    }

    pub fn settle(&self, edit: &Edit, outcome: Outcome) {
        self.state().settle(edit, outcome);
        self.notify();
    }

    /// Opens an allowlisted Windows Settings page without blocking the UI.
    pub fn open(self: &Arc<Self>, destination: Destination) {
        let engine = self.clone();
        std::thread::spawn(move || {
            if let Err(e) = crate::win::system::open_settings(destination) {
                engine.state().notice = Some(format!(
                    "Windows could not open {}: {e}",
                    destination.label()
                ));
                engine.notify();
            }
        });
    }

    pub fn own_thread(&self, handle: JoinHandle<()>) {
        lock(&self.threads).push(handle);
    }

    /// Stops the workers and waits for them to release their Windows resources.
    pub fn shutdown(&self) {
        let c = &self.channels;
        for tx in [&c.input, &c.audio, &c.display, &c.devices] {
            let _ = tx.send(Msg::Stop);
        }
        let threads = std::mem::take(&mut *lock(&self.threads));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        for t in threads {
            while !t.is_finished() && std::time::Instant::now() < deadline {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            if t.is_finished() {
                let _ = t.join();
            }
        }
    }

    pub fn tooltip(&self) -> String {
        let s = self.state();
        let mut text = String::from("QuickDeck");
        if let Some(v) = s.speed() {
            text += &format!("\nPointer speed {v}");
        }
        if let Some(e) = s.audio.default_endpoint(true)
            && let Some(r) = s.readings.get(&ControlId::Endpoint(e.id.clone()))
        {
            let muted = if r.muted == Some(true) {
                " (muted)"
            } else {
                ""
            };
            text += &format!("\nVolume {}%{muted}", r.value);
        }
        text
    }
}

/// Splits a burst of queued messages into the edits worth making and the rest.
pub fn drain(rx: &Receiver<Msg>) -> Option<Batch> {
    let mut batch = Batch::default();
    for msg in std::iter::once(rx.recv().ok()?).chain(rx.try_iter()) {
        match msg {
            Msg::Edit(e) => batch.edits.push(e),
            Msg::Refresh => batch.refresh = true,
            Msg::EndpointGone(id) => batch.gone.push(id),
            Msg::EndpointChanged { id, reading } => {
                batch.changed.insert(id, reading);
            }
            Msg::Stop => batch.stop = true,
        }
    }
    batch.edits = crate::edits::coalesce(batch.edits);
    Some(batch)
}

#[derive(Default)]
pub struct Batch {
    pub edits: Vec<Edit>,
    pub refresh: bool,
    pub gone: Vec<String>,
    pub changed: HashMap<String, Reading>,
    pub stop: bool,
}

impl Batch {
    /// Removes and returns edits aimed at endpoints that left in the same burst.
    pub fn cancel_gone(&mut self) -> Vec<(Edit, Outcome)> {
        let gone = std::mem::take(&mut self.gone);
        let (dropped, kept) = std::mem::take(&mut self.edits)
            .into_iter()
            .partition(|e: &Edit| matches!(&e.id, ControlId::Endpoint(id) if gone.contains(id)));
        self.edits = kept;
        dropped
            .into_iter()
            .map(|e| {
                (
                    e,
                    Outcome {
                        reading: None,
                        error: Some(ControlError::TargetGone),
                    },
                )
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ControlId::PointerSpeed;

    fn reading(value: u32) -> Reading {
        Reading { value, muted: None }
    }
    fn ep(s: &str) -> ControlId {
        ControlId::Endpoint(s.into())
    }
    fn endpoint(id: &str) -> AudioEndpoint {
        AudioEndpoint {
            id: id.into(),
            name: id.into(),
            is_output: true,
            unsupported: None,
        }
    }
    fn sent(rx: &Receiver<Msg>) -> Vec<Edit> {
        rx.try_iter()
            .filter_map(|m| if let Msg::Edit(e) = m { Some(e) } else { None })
            .collect()
    }

    #[test]
    fn starting_up_changes_nothing() {
        let (_engine, rx) = Engine::new(None);
        for r in [&rx.input, &rx.audio, &rx.display, &rx.devices] {
            assert!(r.try_recv().is_err());
        }
    }

    #[test]
    fn one_preset_click_then_undo() {
        let (engine, rx) = Engine::new(None);
        engine.state().observe(PointerSpeed, reading(11));
        engine.apply_preset(2);
        assert_eq!(engine.state().history.can_undo(), Some(11));
        let edits = sent(&rx.input);
        assert_eq!(
            (edits.len(), edits[0].change, edits[0].commit),
            (1, Change::Value(14), true)
        );
        engine.undo_speed();
        assert_eq!(sent(&rx.input)[0].change, Change::Value(11));
        assert_eq!(engine.state().history.can_undo(), None);
    }

    #[test]
    fn out_of_range_speed_is_never_sent() {
        let (engine, rx) = Engine::new(None);
        for v in [0, 21, 300] {
            engine.edit(PointerSpeed, Change::Value(v), true);
        }
        assert!(sent(&rx.input).is_empty());
        assert!(engine.state().errors.contains_key(&PointerSpeed));
    }

    #[test]
    fn late_results_do_not_move_the_slider_back() {
        let mut s = State::default();
        s.observe(PointerSpeed, reading(5));
        let first = s.begin(PointerSpeed, Change::Value(6), false);
        let last = s.begin(PointerSpeed, Change::Value(9), true);
        s.settle(
            &first,
            Outcome {
                reading: Some(reading(6)),
                error: None,
            },
        );
        s.observe(PointerSpeed, reading(6)); // delayed change notification
        assert_eq!(s.speed(), Some(9));
        s.settle(
            &last,
            Outcome {
                reading: Some(reading(9)),
                error: None,
            },
        );
        assert_eq!((s.speed(), s.history.can_undo()), (Some(9), Some(5)));
    }

    #[test]
    fn a_failed_write_restores_the_real_value_and_explains() {
        let mut s = State::default();
        s.observe(PointerSpeed, reading(10));
        let e = s.begin(PointerSpeed, Change::Value(14), true);
        s.settle(
            &e,
            Outcome {
                reading: Some(reading(10)),
                error: Some(ControlError::NotApplied),
            },
        );
        assert_eq!((s.speed(), s.history.can_undo()), (Some(10), None));
        assert!(s.errors.contains_key(&PointerSpeed));
    }

    #[test]
    fn an_external_speed_change_is_followed_and_clears_undo() {
        let mut s = State::default();
        s.observe(PointerSpeed, reading(10));
        let e = s.begin(PointerSpeed, Change::Value(14), true);
        s.settle(
            &e,
            Outcome {
                reading: Some(reading(14)),
                error: None,
            },
        );
        s.observe(PointerSpeed, reading(14));
        assert_eq!(s.history.can_undo(), Some(10));
        s.observe(PointerSpeed, reading(3));
        assert_eq!((s.speed(), s.history.can_undo()), (Some(3), None));
    }

    #[test]
    fn edits_for_a_headset_that_left_are_cancelled() {
        let (engine, rx) = Engine::new(None);
        engine.edit(ep("headset"), Change::Value(90), false);
        engine.edit(ep("speakers"), Change::Value(20), true);
        engine
            .audio_sender()
            .send(Msg::EndpointGone("headset".into()))
            .unwrap();
        let mut batch = drain(&rx.audio).unwrap();
        let cancelled = batch.cancel_gone();
        assert_eq!(cancelled.len(), 1);
        assert_eq!(cancelled[0].1.error, Some(ControlError::TargetGone));
        assert_eq!(batch.edits.len(), 1);
        assert_eq!(batch.edits[0].id, ep("speakers"));
    }

    #[test]
    fn a_departed_endpoint_leaves_no_stale_value() {
        let mut s = State::default();
        let both = Audio {
            loaded: true,
            endpoints: vec![endpoint("headset"), endpoint("speakers")],
            default_output: Some("headset".into()),
            ..Default::default()
        };
        s.set_audio(both);
        s.observe(ep("headset"), reading(80));
        s.observe(ep("speakers"), reading(30));
        let edit = s.begin(ep("headset"), Change::Value(95), false);
        s.set_audio(Audio {
            loaded: true,
            endpoints: vec![endpoint("speakers")],
            default_output: Some("speakers".into()),
            ..Default::default()
        });
        s.settle(
            &edit,
            Outcome {
                reading: None,
                error: Some(ControlError::TargetGone),
            },
        );
        assert_eq!(s.value(&ep("headset")), None);
        assert_eq!(s.value(&ep("speakers")), Some(30));
        assert_eq!(s.audio.default_endpoint(true).unwrap().id, "speakers");
    }

    #[test]
    fn closing_the_panel_mid_drag_saves_the_speed_in_effect() {
        let (engine, rx) = Engine::new(None);
        engine.state().observe(PointerSpeed, reading(10));
        engine.finish_gesture();
        assert!(sent(&rx.input).is_empty());
        engine.edit(PointerSpeed, Change::Value(13), false);
        engine.finish_gesture();
        let edits = sent(&rx.input);
        let last = edits.last().unwrap();
        assert_eq!((last.change, last.commit), (Change::Value(13), true));
        assert_eq!(engine.view().undo_speed, Some(10));
    }

    #[test]
    fn hardware_volume_keys_update_the_value() {
        let mut s = State::default();
        s.observe(
            ep("a"),
            Reading {
                value: 20,
                muted: Some(false),
            },
        );
        s.observe(
            ep("a"),
            Reading {
                value: 22,
                muted: Some(true),
            },
        );
        assert_eq!(
            s.readings[&ep("a")],
            Reading {
                value: 22,
                muted: Some(true)
            }
        );
    }
}
