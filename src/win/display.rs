//! Active displays, and brightness where Windows exposes a WMI interface for it.

use std::{
    collections::HashMap,
    ffi::c_void,
    sync::{Arc, mpsc::Receiver},
    time::Duration,
};

use windows::{
    Win32::{
        Devices::Display::*,
        Foundation::ERROR_SUCCESS,
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoSetProxyBlanket,
                EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, SAFEARRAY,
            },
            Ole::{
                SafeArrayAccessData, SafeArrayGetLBound, SafeArrayGetUBound, SafeArrayUnaccessData,
            },
            Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE},
            Variant::{VARIANT, VT_ARRAY, VT_BSTR, VT_I4, VT_UI1},
            Wmi::*,
        },
    },
    core::{BSTR, HSTRING, PCWSTR},
};

use super::ComGuard;
use crate::{
    edits::{Backend, Change, Reading},
    engine::{Display, Displays, Engine, Msg},
    model::{ControlError, ControlId, nearest_level},
};

/// One panel with a working brightness interface.
struct Panel {
    /// WMI object path of its `WmiMonitorBrightnessMethods` instance.
    methods: BSTR,
    levels: Vec<u8>,
}

struct Brightness {
    services: Option<IWbemServices>,
    /// By uppercase monitor device instance ID.
    panels: HashMap<String, Panel>,
}

fn connect() -> windows::core::Result<IWbemServices> {
    // SAFETY: COM is initialized on this thread; the proxy is ours to configure.
    unsafe {
        let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
        let none = BSTR::new();
        let services = locator.ConnectServer(
            &BSTR::from("ROOT\\WMI"),
            &none,
            &none,
            &none,
            0,
            &none,
            None,
        )?;
        CoSetProxyBlanket(
            &services,
            RPC_C_AUTHN_WINNT,
            RPC_C_AUTHZ_NONE,
            PCWSTR::null(),
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        )?;
        Ok(services)
    }
}

fn query(services: &IWbemServices, class: &str) -> windows::core::Result<Vec<IWbemClassObject>> {
    let wql = BSTR::from(format!("SELECT * FROM {class} WHERE Active = TRUE"));
    let mut out = Vec::new();
    // SAFETY: `row` and `count` are valid for the call; the timeout bounds the wait.
    unsafe {
        let flags = WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY;
        let rows = services.ExecQuery(&BSTR::from("WQL"), &wql, flags, None)?;
        loop {
            let (mut row, mut count) = ([None], 0);
            // Desktops without a panel answer "not supported" here.
            rows.Next(3000, &mut row, &mut count).ok()?;
            match row {
                [Some(object)] if count == 1 => out.push(object),
                _ => return Ok(out),
            }
        }
    }
}

fn property(object: &IWbemClassObject, name: &str) -> windows::core::Result<VARIANT> {
    let mut value = VARIANT::default();
    // SAFETY: `value` is a valid empty VARIANT, cleared when dropped.
    unsafe { object.Get(&HSTRING::from(name), 0, &mut value, None, None)? };
    Ok(value)
}

fn text(v: &VARIANT) -> Option<String> {
    (v.vt() == VT_BSTR)
        .then(|| BSTR::try_from(v).ok())
        .flatten()
        .map(|s| String::from_utf16_lossy(&s))
}

fn byte(v: &VARIANT) -> Option<u8> {
    // SAFETY: the type tag is checked before the matching union field is read.
    (v.vt() == VT_UI1).then(|| unsafe { v.Anonymous.Anonymous.Anonymous.bVal })
}

fn bytes(v: &VARIANT) -> Vec<u8> {
    if v.vt().0 != VT_ARRAY.0 | VT_UI1.0 {
        return Vec::new();
    }
    // SAFETY: the tag says this is a byte SAFEARRAY; it is locked while being copied.
    unsafe {
        let array: *mut SAFEARRAY = v.Anonymous.Anonymous.Anonymous.parray;
        let (Ok(low), Ok(high)) = (SafeArrayGetLBound(array, 1), SafeArrayGetUBound(array, 1))
        else {
            return Vec::new();
        };
        let mut data: *mut c_void = std::ptr::null_mut();
        if high < low || SafeArrayAccessData(array, &mut data).is_err() {
            return Vec::new();
        }
        let copy =
            std::slice::from_raw_parts(data.cast::<u8>(), (high - low + 1) as usize).to_vec();
        let _ = SafeArrayUnaccessData(array);
        copy
    }
}

/// WMI appends an instance number such as `_0` to the device instance ID.
fn instance_key(wmi_name: &str) -> String {
    let base = wmi_name
        .rsplit_once('_')
        .filter(|(_, n)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        .map_or(wmi_name, |(base, _)| base);
    base.to_uppercase()
}

/// `\\?\DISPLAY#ABC1234#4&1#{guid}` → `DISPLAY\ABC1234\4&1`.
fn instance_from_path(path: &str) -> Option<String> {
    let mut parts = path.strip_prefix(r"\\?\")?.split('#');
    let (a, b, c) = (parts.next()?, parts.next()?, parts.next()?);
    Some(format!("{a}\\{b}\\{c}").to_uppercase())
}

impl Brightness {
    /// Finds panels that report both a level and a method to change it.
    fn discover(&mut self) -> HashMap<String, u8> {
        self.panels.clear();
        let mut current = HashMap::new();
        if self.services.is_none() {
            self.services = connect().ok();
        }
        let Some(services) = &self.services else {
            return current;
        };
        let (Ok(states), Ok(methods)) = (
            query(services, "WmiMonitorBrightness"),
            query(services, "WmiMonitorBrightnessMethods"),
        ) else {
            return current;
        };
        let name = |o: &IWbemClassObject| property(o, "InstanceName").ok().and_then(|v| text(&v));
        for state in &states {
            let Some(instance) = name(state) else {
                continue;
            };
            let levels = property(state, "Level")
                .map(|v| bytes(&v))
                .unwrap_or_default();
            let level = property(state, "CurrentBrightness")
                .ok()
                .and_then(|v| byte(&v));
            let path = methods
                .iter()
                .find(|m| name(m).is_some_and(|n| n.eq_ignore_ascii_case(&instance)))
                .and_then(|m| property(m, "__PATH").ok())
                .and_then(|v| text(&v));
            if let (Some(level), Some(path), false) = (level, path, levels.is_empty()) {
                let key = instance_key(&instance);
                current.insert(key.clone(), level);
                self.panels.insert(
                    key,
                    Panel {
                        methods: BSTR::from(path),
                        levels,
                    },
                );
            }
        }
        current
    }

    fn set(&self, panel: &Panel, level: u8) -> windows::core::Result<()> {
        let services = self
            .services
            .as_ref()
            .ok_or_else(windows::core::Error::empty)?;
        let method = BSTR::from("WmiSetBrightness");
        // SAFETY: documented WMI method call; out-pointers refer to locals.
        unsafe {
            let mut class = None;
            services.GetObject(
                &BSTR::from("WmiMonitorBrightnessMethods"),
                WBEM_GENERIC_FLAG_TYPE(0),
                None,
                Some(&mut class),
                None,
            )?;
            let class = class.ok_or_else(windows::core::Error::empty)?;
            let (mut signature, mut out) = (None, None);
            class.GetMethod(&method, 0, &mut signature, &mut out)?;
            let args = signature
                .ok_or_else(windows::core::Error::empty)?
                .SpawnInstance(0)?;
            let timeout = VARIANT::from(0i32);
            debug_assert_eq!(timeout.vt(), VT_I4);
            args.Put(&HSTRING::from("Timeout"), 0, &timeout, 0)?;
            args.Put(&HSTRING::from("Brightness"), 0, &VARIANT::from(level), 0)?;
            services.ExecMethod(
                &panel.methods,
                &method,
                WBEM_GENERIC_FLAG_TYPE(0),
                None,
                &args,
                None,
                None,
            )
        }
    }

    fn current(&self, key: &str) -> Option<u8> {
        let rows = query(self.services.as_ref()?, "WmiMonitorBrightness").ok()?;
        rows.iter()
            .find(|r| {
                property(r, "InstanceName")
                    .ok()
                    .and_then(|v| text(&v))
                    .is_some_and(|n| instance_key(&n) == key)
            })
            .and_then(|r| property(r, "CurrentBrightness").ok())
            .and_then(|v| byte(&v))
    }
}

impl Backend for Brightness {
    fn write(&mut self, id: &ControlId, change: Change, _commit: bool) -> Result<(), ControlError> {
        let (ControlId::Brightness(key), Change::Value(v)) = (id, change) else {
            return Err(ControlError::OutOfRange);
        };
        let panel = self.panels.get(key).ok_or(ControlError::TargetGone)?;
        let wanted = u8::try_from(v)
            .ok()
            .filter(|v| *v <= 100)
            .ok_or(ControlError::OutOfRange)?;
        let level = nearest_level(&panel.levels, wanted).ok_or(ControlError::OutOfRange)?;
        self.set(panel, level)?;
        // Some drivers fade, so give the reported level a moment to catch up.
        for _ in 0..5 {
            if self.current(key) == Some(level) {
                break;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        Ok(())
    }

    fn read(&mut self, id: &ControlId) -> Result<Reading, ControlError> {
        let ControlId::Brightness(key) = id else {
            return Err(ControlError::TargetGone);
        };
        let level = self.current(key).ok_or(ControlError::TargetGone)?;
        Ok(Reading {
            value: u32::from(level),
            muted: None,
        })
    }
}

/// Active displays with their current mode. Brightness is filled in by the caller.
pub fn list() -> windows::core::Result<Vec<Display>> {
    let mut out: Vec<Display> = Vec::new();
    // SAFETY: buffers are sized by GetDisplayConfigBufferSizes and the counts passed
    // match; every info packet carries its own size and type in the header.
    unsafe {
        let (mut path_count, mut mode_count) = (0, 0);
        GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count)
            .ok()?;
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut path_count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            None,
        )
        .ok()?;
        modes.truncate(mode_count as usize);
        for path in paths.iter().take(path_count as usize) {
            let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
            target.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
            target.header.size = size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32;
            target.header.adapterId = path.targetInfo.adapterId;
            target.header.id = path.targetInfo.id;
            if DisplayConfigGetDeviceInfo(&mut target.header) != ERROR_SUCCESS.0 as i32 {
                continue;
            }
            let Some(key) = instance_from_path(&super::from_wide(&target.monitorDevicePath)) else {
                continue;
            };
            let source = modes
                .get(path.sourceInfo.Anonymous.modeInfoIdx as usize)
                .filter(|m| m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE)
                .map(|m| m.Anonymous.sourceMode);
            let rate = path.targetInfo.refreshRate;
            let built_in = [
                DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL,
                DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED,
                DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED,
                DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS,
            ]
            .contains(&target.outputTechnology);
            let mut name = super::from_wide(&target.monitorFriendlyDeviceName);
            if name.trim().is_empty() {
                name = match super::devices::friendly_name(&key) {
                    _ if built_in => "Built-in display".into(),
                    Some(name) => name,
                    None => "Unknown display".into(),
                };
            }
            out.push(Display {
                key,
                name,
                width: source.map_or(0, |s| s.width),
                height: source.map_or(0, |s| s.height),
                hz: (rate.Denominator != 0)
                    .then_some(rate.Numerator as f32 / rate.Denominator as f32),
                levels: None,
            });
        }
    }
    Ok(out)
}

pub fn run(engine: &Arc<Engine>, rx: &Receiver<Msg>) {
    let _com = ComGuard::new(COINIT_MULTITHREADED);
    let mut brightness = Brightness {
        services: None,
        panels: HashMap::new(),
    };
    super::serve(engine, rx, &mut brightness, |engine, brightness| {
        let mut displays = Displays {
            loaded: true,
            ..Default::default()
        };
        match list() {
            Ok(list) => displays.list = list,
            Err(e) => displays.error = Some(super::describe(&e)),
        }
        let levels = brightness.discover();
        for d in &mut displays.list {
            d.levels = brightness.panels.get(&d.key).map(|p| p.levels.clone());
        }
        // Laptops with a graphics switch can report the panel's brightness on a second
        // device that is not the active desktop path. Show it as what it is.
        for (key, panel) in &brightness.panels {
            if !displays.list.iter().any(|d| &d.key == key) {
                displays.list.push(Display {
                    key: key.clone(),
                    name: super::devices::friendly_name(key)
                        .unwrap_or_else(|| "Built-in display".into()),
                    width: 0,
                    height: 0,
                    hz: None,
                    levels: Some(panel.levels.clone()),
                });
            }
        }
        let mut state = engine.state();
        state.set_displays(displays);
        for (key, level) in levels {
            state.observe(
                ControlId::Brightness(key),
                Reading {
                    value: u32::from(level),
                    muted: None,
                },
            );
        }
    });
    // Release the WMI connection while COM is still initialized.
    drop(brightness);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wmi_and_display_paths_meet_on_the_same_key() {
        let path = r"\\?\DISPLAY#BOE0A1B#5&1a2b&0&UID256#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}";
        let key = instance_from_path(path).unwrap();
        assert_eq!(key, r"DISPLAY\BOE0A1B\5&1A2B&0&UID256");
        assert_eq!(instance_key(r"DISPLAY\BOE0A1B\5&1a2b&0&UID256_0"), key);
        assert_eq!(instance_from_path("nonsense"), None);
    }

    #[test]
    fn only_a_numeric_suffix_is_removed() {
        assert_eq!(instance_key("A_B"), "A_B");
        assert_eq!(instance_key("A_B_12"), "A_B");
    }
}
