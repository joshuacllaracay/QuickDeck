//! Shared mouse and keyboard settings through `SystemParametersInfoW`.

use std::{
    collections::{HashMap, HashSet},
    ffi::c_void,
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{self, Receiver, Sender},
    },
    thread::JoinHandle,
};

use windows::Win32::UI::WindowsAndMessaging::*;

use crate::{
    edits::{Backend, Change, Reading},
    engine::{Engine, Msg},
    model::*,
};

pub const CONTROLS: [ControlId; 5] = [
    ControlId::PointerSpeed,
    ControlId::ScrollLines,
    ControlId::PrimaryButton,
    ControlId::KeyRepeatDelay,
    ControlId::KeyRepeatRate,
];

/// Takes effect at once for this session only.
const NOT_SAVED: SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0);
/// Saves to the user profile and sends WM_SETTINGCHANGE.
const PERSIST: SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS =
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(SPIF_UPDATEINIFILE.0 | SPIF_SENDCHANGE.0);

fn get(action: SYSTEM_PARAMETERS_INFO_ACTION) -> Result<u32, ControlError> {
    let mut value = 0u32;
    // SAFETY: each getter used here writes one 32-bit integer to pvParam.
    unsafe {
        SystemParametersInfoW(
            action,
            0,
            Some((&raw mut value).cast::<c_void>()),
            NOT_SAVED,
        )
    }?;
    Ok(value)
}

/// Validates a value and names the call for it: action, uiParam and pvParam.
fn setter(
    id: &ControlId,
    v: u32,
) -> Result<(SYSTEM_PARAMETERS_INFO_ACTION, u32, usize), ControlError> {
    let ui_param = |ok: bool, action| {
        if ok {
            Ok((action, v, 0))
        } else {
            Err(ControlError::OutOfRange)
        }
    };
    match id {
        // The speed itself goes through pvParam, not a pointer to it.
        ControlId::PointerSpeed => Ok((
            SPI_SETMOUSESPEED,
            0,
            usize::from(checked_speed(i64::from(v))?),
        )),
        ControlId::ScrollLines => ui_param(
            (1..=SCROLL_MAX).contains(&v) || v == SCROLL_PAGE,
            SPI_SETWHEELSCROLLLINES,
        ),
        ControlId::PrimaryButton => ui_param(v <= 1, SPI_SETMOUSEBUTTONSWAP),
        ControlId::KeyRepeatDelay => ui_param(v <= KEY_DELAY_MAX, SPI_SETKEYBOARDDELAY),
        ControlId::KeyRepeatRate => ui_param(v <= KEY_RATE_MAX, SPI_SETKEYBOARDSPEED),
        ControlId::Endpoint(_) | ControlId::Brightness(_) => Err(ControlError::TargetGone),
    }
}

fn set(
    id: &ControlId,
    v: u32,
    flags: SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
) -> Result<(), ControlError> {
    let (action, ui_param, pv_param) = setter(id, v)?;
    // SAFETY: the setters used here take plain integers; pvParam is never dereferenced.
    unsafe { SystemParametersInfoW(action, ui_param, Some(pv_param as *mut c_void), flags) }?;
    Ok(())
}

type Latest = Arc<Mutex<HashMap<ControlId, u32>>>;

/// Saves committed values to the user profile and notifies other programs.
///
/// `SPIF_SENDCHANGE` waits for every top-level window to answer, which can take
/// seconds when one of them is busy. Values are applied before they get here, so
/// that wait must not hold up the next change.
struct Saver {
    queue: Sender<ControlId>,
    thread: JoinHandle<()>,
}

impl Saver {
    fn start(engine: Arc<Engine>, latest: Latest) -> std::io::Result<Self> {
        let (queue, rx) = mpsc::channel::<ControlId>();
        let thread = std::thread::Builder::new()
            .name("quickdeck-save".into())
            .spawn(move || {
                while let Ok(first) = rx.recv() {
                    let ids: HashSet<ControlId> =
                        std::iter::once(first).chain(rx.try_iter()).collect();
                    for id in ids {
                        save(&engine, &latest, id);
                    }
                }
            })?;
        Ok(Self { queue, thread })
    }
}

fn save(engine: &Engine, latest: &Latest, id: ControlId) {
    let newest = || {
        latest
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&id)
            .copied()
    };
    let Some(value) = newest() else { return };
    let mut result = set(&id, value, PERSIST);
    // A change made at the very moment saving began wins over the saved one.
    if let Some(now) = newest().filter(|now| *now != value) {
        result = result.and(set(&id, now, NOT_SAVED));
    }
    if let Err(e) = result {
        engine
            .state()
            .errors
            .insert(id, format!("Changed for now, but not saved. {e}"));
        engine.notify();
    }
}

#[derive(Default)]
pub struct Input {
    latest: Latest,
    saver: Option<Saver>,
}

impl Input {
    fn with_saver(engine: &Arc<Engine>) -> Self {
        let latest = Latest::default();
        Self {
            saver: Saver::start(engine.clone(), latest.clone()).ok(),
            latest,
        }
    }

    fn finish(self) {
        if let Some(Saver { queue, thread }) = self.saver {
            drop(queue); // ends the thread once everything queued is saved
            let _ = thread.join();
        }
    }
}

impl Backend for Input {
    fn write(&mut self, id: &ControlId, change: Change, commit: bool) -> Result<(), ControlError> {
        let Change::Value(v) = change else {
            return Err(ControlError::OutOfRange);
        };
        setter(id, v)?;
        self.latest
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id.clone(), v);
        set(id, v, NOT_SAVED)?;
        if commit {
            match &self.saver {
                Some(saver) if saver.queue.send(id.clone()).is_ok() => {}
                _ => set(id, v, PERSIST)?,
            }
        }
        Ok(())
    }

    fn read(&mut self, id: &ControlId) -> Result<Reading, ControlError> {
        let value = match id {
            ControlId::PointerSpeed => get(SPI_GETMOUSESPEED)?,
            ControlId::ScrollLines => get(SPI_GETWHEELSCROLLLINES)?,
            // SAFETY: takes an index and returns an integer.
            ControlId::PrimaryButton => u32::from(unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0),
            ControlId::KeyRepeatDelay => get(SPI_GETKEYBOARDDELAY)?,
            ControlId::KeyRepeatRate => get(SPI_GETKEYBOARDSPEED)?,
            ControlId::Endpoint(_) | ControlId::Brightness(_) => {
                return Err(ControlError::TargetGone);
            }
        };
        Ok(Reading { value, muted: None })
    }
}

pub fn run(engine: &Arc<Engine>, rx: &Receiver<Msg>) {
    let mut input = Input::with_saver(engine);
    super::serve(engine, rx, &mut input, |engine, input| {
        for id in CONTROLS {
            match input.read(&id) {
                Ok(reading) => engine.state().observe(id, reading),
                Err(e) => {
                    engine.state().errors.insert(id, e.to_string());
                }
            }
        }
    });
    input.finish();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_values_never_reach_windows() {
        let mut input = Input::default();
        for (id, v) in [
            (ControlId::PointerSpeed, 0),
            (ControlId::PointerSpeed, 21),
            (ControlId::ScrollLines, 0),
            (ControlId::ScrollLines, 101),
            (ControlId::PrimaryButton, 2),
            (ControlId::KeyRepeatDelay, 4),
            (ControlId::KeyRepeatRate, 32),
        ] {
            assert_eq!(
                input.write(&id, Change::Value(v), true),
                Err(ControlError::OutOfRange),
                "{id:?} {v}"
            );
        }
    }

    /// Reads only; the user's settings are left as they are.
    #[test]
    fn current_settings_are_readable_and_in_range() {
        let mut input = Input::default();
        let speed = input.read(&ControlId::PointerSpeed).unwrap().value;
        assert!(checked_speed(i64::from(speed)).is_ok());
        assert!(input.read(&ControlId::KeyRepeatDelay).unwrap().value <= KEY_DELAY_MAX);
        assert!(input.read(&ControlId::KeyRepeatRate).unwrap().value <= KEY_RATE_MAX);
        input.read(&ControlId::ScrollLines).unwrap();
        input.read(&ControlId::PrimaryButton).unwrap();
    }
}
