//! Playback and recording endpoints through Core Audio. Volume and mute only:
//! no audio stream is ever opened, so nothing is recorded or monitored.

use std::{
    collections::HashMap,
    sync::{
        Arc,
        mpsc::{Receiver, Sender},
    },
};

use windows::{
    Win32::{
        Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
        Foundation::PROPERTYKEY,
        Media::Audio::{
            AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE, DEVICE_STATE_ACTIVE, EDataFlow, ERole,
            Endpoints::{
                IAudioEndpointVolume, IAudioEndpointVolumeCallback,
                IAudioEndpointVolumeCallback_Impl,
            },
            IMMDevice, IMMDeviceEnumerator, IMMNotificationClient, IMMNotificationClient_Impl,
            MMDeviceEnumerator, eCapture, eConsole, eRender,
        },
        System::Com::{
            CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoTaskMemFree, STGM_READ,
            StructuredStorage::PropVariantToStringAlloc,
        },
    },
    core::{GUID, PCWSTR, PWSTR, implement},
};

use super::ComGuard;
use crate::{
    edits::{Backend, Change, Reading, apply},
    engine::{Audio, AudioEndpoint, Engine, Msg, drain},
    model::*,
};

/// Marks volume changes made by QuickDeck so their notifications can be skipped.
const OWN_CHANGE: GUID = GUID::from_u128(0x6f1c7c0e_52a5_4c0c_9d0b_3a5f1de0b7c4);

/// Reports endpoints coming, going and changing role. Runs on a Core Audio thread,
/// so it only queues a message and returns.
#[implement(IMMNotificationClient)]
struct Topology(Sender<Msg>);

impl Topology_Impl {
    fn gone(&self, id: &PCWSTR) {
        // SAFETY: Core Audio passes a valid string for the duration of the call.
        if let Ok(id) = unsafe { id.to_string() } {
            let _ = self.0.send(Msg::EndpointGone(id));
        }
        let _ = self.0.send(Msg::Refresh);
    }
}

impl IMMNotificationClient_Impl for Topology_Impl {
    fn OnDeviceStateChanged(&self, id: &PCWSTR, state: DEVICE_STATE) -> windows::core::Result<()> {
        if state == DEVICE_STATE_ACTIVE {
            let _ = self.0.send(Msg::Refresh);
        } else {
            self.gone(id);
        }
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> windows::core::Result<()> {
        let _ = self.0.send(Msg::Refresh);
        Ok(())
    }
    fn OnDeviceRemoved(&self, id: &PCWSTR) -> windows::core::Result<()> {
        self.gone(id);
        Ok(())
    }
    fn OnDefaultDeviceChanged(
        &self,
        _: EDataFlow,
        role: ERole,
        _: &PCWSTR,
    ) -> windows::core::Result<()> {
        if role == eConsole {
            let _ = self.0.send(Msg::Refresh);
        }
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, key: &PROPERTYKEY) -> windows::core::Result<()> {
        if *key == PKEY_Device_FriendlyName {
            let _ = self.0.send(Msg::Refresh);
        }
        Ok(())
    }
}

/// Reports volume and mute changes of one endpoint, including hardware keys.
#[implement(IAudioEndpointVolumeCallback)]
struct VolumeWatch {
    id: String,
    tx: Sender<Msg>,
}

impl IAudioEndpointVolumeCallback_Impl for VolumeWatch_Impl {
    fn OnNotify(&self, data: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows::core::Result<()> {
        // SAFETY: Core Audio passes a valid structure for the duration of the call.
        if let Some(data) = unsafe { data.as_ref() }
            && data.guidEventContext != OWN_CHANGE
        {
            let reading = Reading {
                value: u32::from(scalar_to_percent(data.fMasterVolume)),
                muted: Some(data.bMuted.as_bool()),
            };
            let _ = self.tx.send(Msg::EndpointChanged {
                id: self.id.clone(),
                reading,
            });
        }
        Ok(())
    }
}

/// One endpoint's volume interface with its registered callback.
struct Bound {
    volume: IAudioEndpointVolume,
    watch: IAudioEndpointVolumeCallback,
}

impl Bound {
    fn new(device: &IMMDevice, id: &str, tx: &Sender<Msg>) -> windows::core::Result<Self> {
        // SAFETY: plain COM calls; the callback is unregistered in Drop.
        unsafe {
            let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
            let watch: IAudioEndpointVolumeCallback = VolumeWatch {
                id: id.to_owned(),
                tx: tx.clone(),
            }
            .into();
            volume.RegisterControlChangeNotify(&watch)?;
            Ok(Self { volume, watch })
        }
    }

    fn read(&self) -> windows::core::Result<Reading> {
        // SAFETY: getters on a live COM interface.
        unsafe {
            Ok(Reading {
                value: u32::from(scalar_to_percent(self.volume.GetMasterVolumeLevelScalar()?)),
                muted: Some(self.volume.GetMute()?.as_bool()),
            })
        }
    }
}

impl Drop for Bound {
    fn drop(&mut self) {
        // SAFETY: unregisters the callback registered in `new`.
        let _ = unsafe { self.volume.UnregisterControlChangeNotify(&self.watch) };
    }
}

struct AudioBackend {
    bound: HashMap<String, Bound>,
}

impl Backend for AudioBackend {
    fn write(&mut self, id: &ControlId, change: Change, _commit: bool) -> Result<(), ControlError> {
        let ControlId::Endpoint(id) = id else {
            return Err(ControlError::TargetGone);
        };
        // Only this exact endpoint. There is deliberately no fallback to the default.
        let bound = self.bound.get(id).ok_or(ControlError::TargetGone)?;
        // SAFETY: setters on a live COM interface with a static event context.
        unsafe {
            match change {
                Change::Value(v) => {
                    let percent = u8::try_from(v)
                        .ok()
                        .filter(|v| *v <= 100)
                        .ok_or(ControlError::OutOfRange)?;
                    bound
                        .volume
                        .SetMasterVolumeLevelScalar(percent_to_scalar(percent), &OWN_CHANGE)?;
                }
                Change::Mute(m) => bound.volume.SetMute(m, &OWN_CHANGE)?,
            }
        }
        Ok(())
    }

    fn read(&mut self, id: &ControlId) -> Result<Reading, ControlError> {
        let ControlId::Endpoint(id) = id else {
            return Err(ControlError::TargetGone);
        };
        Ok(self.bound.get(id).ok_or(ControlError::TargetGone)?.read()?)
    }
}

/// Copies and frees a string allocated by COM.
fn take_string(s: PWSTR) -> String {
    // SAFETY: `s` came from a COM call that hands ownership to the caller.
    unsafe {
        let text = s.to_string().unwrap_or_default();
        CoTaskMemFree(Some(s.0.cast_const().cast()));
        text
    }
}

fn friendly_name(device: &IMMDevice) -> windows::core::Result<String> {
    // SAFETY: read-only property access; the returned string is freed by take_string.
    unsafe {
        let value = device
            .OpenPropertyStore(STGM_READ)?
            .GetValue(&PKEY_Device_FriendlyName)?;
        Ok(take_string(PropVariantToStringAlloc(&value)?))
    }
}

struct Core {
    enumerator: IMMDeviceEnumerator,
    client: IMMNotificationClient,
    backend: AudioBackend,
    tx: Sender<Msg>,
}

impl Core {
    fn new(tx: Sender<Msg>) -> windows::core::Result<Self> {
        // SAFETY: COM is initialized on this thread; Drop unregisters the client.
        unsafe {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let client: IMMNotificationClient = Topology(tx.clone()).into();
            enumerator.RegisterEndpointNotificationCallback(&client)?;
            Ok(Self {
                enumerator,
                client,
                backend: AudioBackend {
                    bound: HashMap::new(),
                },
                tx,
            })
        }
    }

    fn default_id(&self, flow: EDataFlow) -> Option<String> {
        // SAFETY: getters only. An error here means there is no default device.
        unsafe {
            let device = self
                .enumerator
                .GetDefaultAudioEndpoint(flow, eConsole)
                .ok()?;
            Some(take_string(device.GetId().ok()?))
        }
    }

    /// Lists usable endpoints, binds new ones and releases those that left.
    fn refresh(&mut self) -> windows::core::Result<(Audio, HashMap<String, Reading>)> {
        let mut audio = Audio {
            loaded: true,
            default_output: self.default_id(eRender),
            default_input: self.default_id(eCapture),
            ..Default::default()
        };
        let mut readings = HashMap::new();
        for flow in [eRender, eCapture] {
            // SAFETY: enumeration of COM objects owned by this scope.
            let devices = unsafe {
                self.enumerator
                    .EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?
            };
            for i in 0..unsafe { devices.GetCount()? } {
                // SAFETY: `i` is below the count. A device may still leave meanwhile.
                let Ok(device) = (unsafe { devices.Item(i) }) else {
                    continue;
                };
                let Ok(id) = (unsafe { device.GetId() }).map(take_string) else {
                    continue;
                };
                let result = self.bind(&device, &id);
                let unsupported = match result {
                    Ok(reading) => {
                        readings.insert(id.clone(), reading);
                        None
                    }
                    Err(e) => Some(format!(
                        "Windows offers no volume control here: {}",
                        super::describe(&e)
                    )),
                };
                audio.endpoints.push(AudioEndpoint {
                    name: friendly_name(&device).unwrap_or_else(|_| "Unknown audio device".into()),
                    id,
                    is_output: flow == eRender,
                    unsupported,
                });
            }
        }
        self.backend.bound.retain(|id, _| readings.contains_key(id));
        Ok((audio, readings))
    }

    fn bind(&mut self, device: &IMMDevice, id: &str) -> windows::core::Result<Reading> {
        if let Some(Ok(reading)) = self.backend.bound.get(id).map(Bound::read) {
            return Ok(reading);
        }
        // New, or invalidated by a quick unplug and replug.
        self.backend.bound.remove(id);
        let bound = Bound::new(device, id, &self.tx)?;
        let reading = bound.read()?;
        self.backend.bound.insert(id.to_owned(), bound);
        Ok(reading)
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        // SAFETY: unregisters the client registered in `new`.
        let _ = unsafe {
            self.enumerator
                .UnregisterEndpointNotificationCallback(&self.client)
        };
    }
}

pub fn run(engine: &Arc<Engine>, rx: &Receiver<Msg>) {
    let started = ComGuard::new(COINIT_MULTITHREADED)
        .and_then(|com| Core::new(engine.audio_sender()).map(|core| (core, com)));
    // Tuple order matters: `core` releases its interfaces before COM shuts down.
    let (mut core, _com) = match started {
        Ok(parts) => parts,
        Err(e) => {
            let error = Some(format!(
                "Windows audio is unavailable: {}",
                super::describe(&e)
            ));
            engine.state().set_audio(Audio {
                loaded: true,
                error,
                ..Default::default()
            });
            engine.notify();
            while drain(rx).is_some_and(|b| !b.stop) {}
            return;
        }
    };

    while let Some(mut batch) = drain(rx) {
        for id in &batch.gone {
            core.backend.bound.remove(id);
        }
        for (edit, outcome) in batch.cancel_gone() {
            engine.settle(&edit, outcome);
        }
        if batch.refresh {
            match core.refresh() {
                Ok((audio, readings)) => {
                    let mut state = engine.state();
                    state.set_audio(audio);
                    for (id, reading) in readings {
                        state.observe(ControlId::Endpoint(id), reading);
                    }
                }
                Err(e) => engine.state().audio.error = Some(super::describe(&e)),
            }
        }
        for (id, reading) in batch.changed.drain() {
            if !batch.refresh && core.backend.bound.contains_key(&id) {
                engine.state().observe(ControlId::Endpoint(id), reading);
            }
        }
        for edit in &batch.edits {
            let outcome = apply(&mut core.backend, edit);
            engine.settle(edit, outcome);
        }
        if batch.stop {
            return;
        }
        engine.notify();
    }
}
