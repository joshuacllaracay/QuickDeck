//! Read-only device inventory: SetupAPI for every present node, plus the device
//! container and Bluetooth facts Windows exposes through `DeviceInformation`.

use std::{
    collections::HashMap,
    sync::{Arc, mpsc::Receiver},
};

use windows::{
    Devices::{
        Bluetooth::{BluetoothDevice, BluetoothLEDevice},
        Enumeration::{DeviceInformation, DeviceInformationKind},
    },
    Foundation::IPropertyValue,
    Win32::{
        Devices::{DeviceAndDriverInstallation::*, Properties::*},
        Foundation::DEVPROPKEY,
        System::Com::COINIT_MULTITHREADED,
    },
    core::{Array, GUID, HSTRING, Interface, PCWSTR},
};

use super::ComGuard;
use crate::{
    engine::{Engine, Msg, drain},
    inventory::{BluetoothLink, ContainerInfo, DeviceNode, Scan},
};

/// Frees a device information set.
struct DeviceSet(HDEVINFO);

impl Drop for DeviceSet {
    fn drop(&mut self) {
        // SAFETY: created by SetupDiGetClassDevsW and destroyed once.
        let _ = unsafe { SetupDiDestroyDeviceInfoList(self.0) };
    }
}

impl DeviceSet {
    fn present() -> windows::core::Result<Self> {
        // SAFETY: no class, enumerator or window is needed with DIGCF_ALLCLASSES.
        unsafe {
            SetupDiGetClassDevsW(None, PCWSTR::null(), None, DIGCF_PRESENT | DIGCF_ALLCLASSES)
                .map(Self)
        }
    }

    fn raw(&self, data: &SP_DEVINFO_DATA, key: &DEVPROPKEY) -> Option<(DEVPROPTYPE, Vec<u8>)> {
        let (mut kind, mut size) = (DEVPROPTYPE::default(), 0u32);
        // SAFETY: the first call only asks for the size; the second gets a buffer of it.
        unsafe {
            let _ =
                SetupDiGetDevicePropertyW(self.0, data, key, &mut kind, None, Some(&mut size), 0);
            if size == 0 {
                return None;
            }
            let mut buffer = vec![0u8; size as usize];
            SetupDiGetDevicePropertyW(self.0, data, key, &mut kind, Some(&mut buffer), None, 0)
                .ok()?;
            Some((kind, buffer))
        }
    }

    fn strings(&self, data: &SP_DEVINFO_DATA, key: &DEVPROPKEY) -> Vec<String> {
        let Some((kind, bytes)) = self.raw(data, key) else {
            return Vec::new();
        };
        if kind != DEVPROP_TYPE_STRING && kind != DEVPROP_TYPE_STRING_LIST {
            return Vec::new();
        }
        let units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        units
            .split(|c| *c == 0)
            .map(|s| String::from_utf16_lossy(s).trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect()
    }

    fn string(&self, data: &SP_DEVINFO_DATA, key: &DEVPROPKEY) -> Option<String> {
        self.strings(data, key).into_iter().next()
    }

    fn container(&self, data: &SP_DEVINFO_DATA) -> Option<String> {
        let (kind, bytes) = self.raw(data, &DEVPKEY_Device_ContainerId)?;
        if kind != DEVPROP_TYPE_GUID {
            return None;
        }
        let b: [u8; 16] = bytes.try_into().ok()?;
        Some(guid_text(&GUID::from_values(
            u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            u16::from_le_bytes([b[4], b[5]]),
            u16::from_le_bytes([b[6], b[7]]),
            [b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]],
        )))
    }

    fn node(&self, data: &SP_DEVINFO_DATA) -> Option<DeviceNode> {
        let mut id = [0u16; MAX_DEVICE_ID_LEN as usize + 1];
        // SAFETY: the buffer has the documented maximum length.
        unsafe { SetupDiGetDeviceInstanceIdW(self.0, data, Some(&mut id), None).ok()? };
        let get = |key| self.string(data, key);
        Some(DeviceNode {
            instance_id: super::from_wide(&id),
            name: get(&DEVPKEY_Device_FriendlyName).or_else(|| get(&DEVPKEY_Device_DeviceDesc)),
            bus_name: get(&DEVPKEY_Device_BusReportedDeviceDesc),
            class: get(&DEVPKEY_Device_Class),
            manufacturer: get(&DEVPKEY_Device_Manufacturer),
            enumerator: get(&DEVPKEY_Device_EnumeratorName),
            container: self.container(data),
            parent: get(&DEVPKEY_Device_Parent),
            hardware_ids: self.strings(data, &DEVPKEY_Device_HardwareIds),
            driver_version: get(&DEVPKEY_Device_DriverVersion),
            location: get(&DEVPKEY_Device_LocationInfo),
            problem: problem(data.DevInst),
        })
    }
}

fn problem(devinst: u32) -> Option<u32> {
    let (mut status, mut code) = (CM_DEVNODE_STATUS_FLAGS(0), CM_PROB(0));
    // SAFETY: both out-pointers refer to locals.
    let result = unsafe { CM_Get_DevNode_Status(&mut status, &mut code, devinst, 0) };
    (result == CR_SUCCESS && status.0 & DN_HAS_PROBLEM.0 != 0).then_some(code.0)
}

fn guid_text(guid: &GUID) -> String {
    format!("{guid:?}").to_lowercase()
}

/// The name Windows shows for one device, by instance ID.
pub fn friendly_name(instance_id: &str) -> Option<String> {
    let id = HSTRING::from(instance_id);
    [&DEVPKEY_Device_FriendlyName, &DEVPKEY_Device_DeviceDesc]
        .into_iter()
        .find_map(|key| {
            let mut node = 0;
            let mut kind = DEVPROPTYPE::default();
            let mut text = [0u16; 256];
            let mut size = size_of_val(&text) as u32;
            // SAFETY: every pointer refers to a local, and `size` is the buffer's byte size.
            let result = unsafe {
                if CM_Locate_DevNodeW(&mut node, &id, CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS {
                    return None;
                }
                CM_Get_DevNode_PropertyW(
                    node,
                    key,
                    &mut kind,
                    Some(text.as_mut_ptr().cast()),
                    &mut size,
                    0,
                )
            };
            (result == CR_SUCCESS && kind == DEVPROP_TYPE_STRING).then(|| super::from_wide(&text))
        })
}

/// Every device node Windows reports as present.
pub fn present_nodes() -> windows::core::Result<Vec<DeviceNode>> {
    let set = DeviceSet::present()?;
    let mut nodes = Vec::new();
    for index in 0.. {
        let mut data = SP_DEVINFO_DATA {
            cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
            ..Default::default()
        };
        // SAFETY: `data` declares its size. The call fails once the index passes the end.
        if unsafe { SetupDiEnumDeviceInfo(set.0, index, &mut data) }.is_err() {
            break;
        }
        // A node can disappear between the two calls; skip just that one.
        nodes.extend(set.node(&data));
    }
    Ok(nodes)
}

fn value(info: &DeviceInformation, key: &str) -> Option<IPropertyValue> {
    let map = info.Properties().ok()?;
    map.Lookup(&HSTRING::from(key)).ok()?.cast().ok()
}

fn find(
    aqs: &HSTRING,
    keys: &[&str],
    kind: DeviceInformationKind,
) -> windows::core::Result<Vec<DeviceInformation>> {
    let keys: Vec<HSTRING> = keys.iter().map(|k| HSTRING::from(*k)).collect();
    let keys: windows::Foundation::Collections::IIterable<HSTRING> = keys.into();
    let found =
        DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(aqs, &keys, kind)?
            .join()?;
    Ok(found.into_iter().collect())
}

/// Names and categories Windows assigns to whole devices.
fn containers() -> windows::core::Result<HashMap<String, ContainerInfo>> {
    const MAKER: &str = "System.Devices.Manufacturer";
    const KINDS: &str = "System.Devices.CategoryIds";
    let found = find(
        &HSTRING::new(),
        &[MAKER, KINDS],
        DeviceInformationKind::DeviceContainer,
    )?;
    let clean = |s: HSTRING| Some(s.to_string_lossy()).filter(|s| !s.trim().is_empty());
    Ok(found
        .iter()
        .filter_map(|info| {
            let id = info.Id().ok()?.to_string_lossy();
            let mut kinds = Array::<HSTRING>::new();
            if let Some(v) = value(info, KINDS) {
                let _ = v.GetStringArray(&mut kinds);
            }
            Some((
                id.trim_matches(['{', '}']).to_lowercase(),
                ContainerInfo {
                    name: info.Name().ok().and_then(clean),
                    manufacturer: value(info, MAKER)
                        .and_then(|v| v.GetString().ok())
                        .and_then(clean),
                    categories: kinds.iter().map(HSTRING::to_string_lossy).collect(),
                },
            ))
        })
        .collect())
}

/// Connection state of paired devices, without scanning for new ones.
fn bluetooth() -> HashMap<String, BluetoothLink> {
    const CONTAINER: &str = "System.Devices.Aep.ContainerId";
    const CONNECTED: &str = "System.Devices.Aep.IsConnected";
    let selectors = [
        BluetoothDevice::GetDeviceSelectorFromPairingState(true),
        BluetoothLEDevice::GetDeviceSelectorFromPairingState(true),
    ];
    let mut links: HashMap<String, BluetoothLink> = HashMap::new();
    for selector in selectors.into_iter().flatten() {
        let found = find(
            &selector,
            &[CONTAINER, CONNECTED],
            DeviceInformationKind::AssociationEndpoint,
        );
        for info in found.unwrap_or_default() {
            let Some(id) = value(&info, CONTAINER).and_then(|v| v.GetGuid().ok()) else {
                continue;
            };
            let connected = value(&info, CONNECTED).and_then(|v| v.GetBoolean().ok());
            // A device can be paired both ways; one live link is enough.
            let link = links.entry(guid_text(&id)).or_default();
            link.paired = true;
            link.connected = match (link.connected, connected) {
                (Some(true), _) | (_, Some(true)) => Some(true),
                (a, b) => a.or(b),
            };
        }
    }
    links
}

/// A complete scan. Reads only.
pub fn scan() -> windows::core::Result<Scan> {
    Ok(Scan {
        nodes: present_nodes()?,
        containers: containers().unwrap_or_default(),
        bluetooth: bluetooth(),
    })
}

pub fn run(engine: &Arc<Engine>, rx: &Receiver<Msg>) {
    let _com = ComGuard::new(COINIT_MULTITHREADED);
    while let Some(batch) = drain(rx) {
        if batch.stop {
            return;
        }
        let first = {
            let mut state = engine.state();
            state.scanning = true;
            !state.devices_loaded
        };
        engine.notify();
        // Show the plain list at once on startup, then refine names and links.
        if first && let Ok(nodes) = present_nodes() {
            engine.state().set_scan(Scan {
                nodes,
                ..Default::default()
            });
            engine.notify();
        }
        let result = scan();
        let mut state = engine.state();
        match result {
            Ok(scan) => state.set_scan(scan),
            Err(e) => state.devices_error = Some(super::describe(&e)),
        }
        state.scanning = false;
        drop(state);
        engine.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Read-only check against the machine running the tests.
    #[test]
    fn this_computer_reports_devices() {
        let nodes = present_nodes().unwrap();
        assert!(nodes.len() > 10);
        assert!(nodes.iter().all(|n| !n.instance_id.is_empty()));
        assert!(nodes.iter().any(|n| n.container.is_some()));
    }
}
