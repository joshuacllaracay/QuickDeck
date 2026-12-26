//! Everything that calls Windows. Each worker runs on its own thread and only
//! touches the settings its module names.

pub mod audio;
pub mod devices;
pub mod display;
pub mod input;
pub mod screen;
pub mod shell;
pub mod startup;
pub mod system;

use std::sync::{Arc, mpsc::Receiver};

use windows::Win32::System::Com::{COINIT, CoInitializeEx, CoUninitialize};

use crate::{
    edits::{Backend, apply},
    engine::{Engine, Msg, Receivers, drain},
    model::ControlError,
};

/// Balances COM initialization on the thread that created it.
pub struct ComGuard(std::marker::PhantomData<*const ()>);

impl ComGuard {
    pub fn new(model: COINIT) -> windows::core::Result<Self> {
        // SAFETY: paired with CoUninitialize in Drop. The raw pointer marker keeps
        // the guard on this thread.
        unsafe { CoInitializeEx(None, model) }.ok()?;
        Ok(Self(std::marker::PhantomData))
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        // SAFETY: only constructed after a successful CoInitializeEx on this thread.
        unsafe { CoUninitialize() }
    }
}

impl From<windows::core::Error> for ControlError {
    fn from(e: windows::core::Error) -> Self {
        Self::Os(describe(&e))
    }
}

pub fn describe(e: &windows::core::Error) -> String {
    let text = e.message();
    let text = text.trim().trim_end_matches('.');
    if text.is_empty() {
        format!("error {:#010x}", e.code().0)
    } else {
        text.to_owned()
    }
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Text up to the first NUL.
pub fn from_wide(s: &[u16]) -> String {
    let end = s.iter().position(|c| *c == 0).unwrap_or(s.len());
    String::from_utf16_lossy(&s[..end])
}

/// Starts the workers. They read the current settings and write nothing.
pub fn start_workers(engine: &Arc<Engine>, rx: Receivers) {
    spawn(engine, "input", rx.input, input::run);
    spawn(engine, "audio", rx.audio, audio::run);
    spawn(engine, "display", rx.display, display::run);
    spawn(engine, "devices", rx.devices, devices::run);
    engine.refresh_controls();
    engine.refresh_devices();
}

fn spawn(
    engine: &Arc<Engine>,
    name: &str,
    rx: Receiver<Msg>,
    run: impl FnOnce(&Arc<Engine>, &Receiver<Msg>) + Send + 'static,
) {
    let for_thread = engine.clone();
    let thread = std::thread::Builder::new()
        .name(format!("quickdeck-{name}"))
        .spawn(move || run(&for_thread, &rx));
    match thread {
        Ok(handle) => engine.own_thread(handle),
        Err(e) => engine.state().notice = Some(format!("Part of QuickDeck could not start: {e}")),
    }
}

/// Worker loop for settings that only need edits and refreshes.
fn serve<B: Backend>(
    engine: &Engine,
    rx: &Receiver<Msg>,
    backend: &mut B,
    mut refresh: impl FnMut(&Engine, &mut B),
) {
    while let Some(batch) = drain(rx) {
        for edit in &batch.edits {
            let outcome = apply(backend, edit);
            engine.settle(edit, outcome);
        }
        if batch.stop {
            return;
        }
        if batch.refresh {
            refresh(engine, backend);
            engine.notify();
        }
    }
}
