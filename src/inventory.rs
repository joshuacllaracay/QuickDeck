//! Turns the flat list of Plug and Play nodes into devices a person recognises.
//!
//! Grouping relies only on container IDs and parent links reported by Windows.
//! Names are never used to decide that two nodes are the same device.

use std::collections::{BTreeMap, HashMap};

use crate::destinations::Destination;

pub const UNKNOWN: &str = "Unknown";
/// Windows gives this container to everything built into the computer.
const INTERNAL_CONTAINER: &str = "00000000-0000-0000-ffff-ffffffffffff";
const NULL_CONTAINER: &str = "00000000-0000-0000-0000-000000000000";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceNode {
    pub instance_id: String,
    pub name: Option<String>,
    /// Product name reported by the hardware itself.
    pub bus_name: Option<String>,
    pub class: Option<String>,
    pub manufacturer: Option<String>,
    pub enumerator: Option<String>,
    /// Lowercase GUID without braces.
    pub container: Option<String>,
    pub parent: Option<String>,
    pub hardware_ids: Vec<String>,
    pub driver_version: Option<String>,
    pub location: Option<String>,
    pub problem: Option<u32>,
}

/// What Windows knows about a physical device as a whole.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContainerInfo {
    pub name: Option<String>,
    pub manufacturer: Option<String>,
    /// For example `Input.Mouse` or `Audio.Headset`.
    pub categories: Vec<String>,
}

/// Pairing and connection evidence from the Bluetooth stack.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BluetoothLink {
    pub paired: bool,
    /// `None` when Windows did not say.
    pub connected: Option<bool>,
}

#[derive(Clone, Debug, Default)]
pub struct Scan {
    pub nodes: Vec<DeviceNode>,
    pub containers: HashMap<String, ContainerInfo>,
    pub bluetooth: HashMap<String, BluetoothLink>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Category {
    Mouse,
    Touchpad,
    Keyboard,
    Audio,
    Display,
    Camera,
    Controller,
    Printer,
    Bluetooth,
    Storage,
    Usb,
    Network,
    Other,
    System,
}

impl Category {
    pub fn label(self) -> &'static str {
        match self {
            Self::Mouse => "Mice",
            Self::Touchpad => "Touchpads",
            Self::Keyboard => "Keyboards",
            Self::Audio => "Audio",
            Self::Display => "Displays",
            Self::Camera => "Cameras",
            Self::Controller => "Game controllers",
            Self::Printer => "Printers",
            Self::Bluetooth => "Bluetooth",
            Self::Storage => "Storage",
            Self::Usb => "USB, docks and hubs",
            Self::Network => "Network adapters",
            Self::Other => "Other devices",
            Self::System => "System and virtual",
        }
    }

    /// The Windows Settings page that covers this kind of device, if there is one.
    pub fn destination(self) -> Option<Destination> {
        Some(match self {
            Self::Mouse => Destination::Mouse,
            Self::Touchpad => Destination::Touchpad,
            Self::Keyboard => Destination::Keyboard,
            Self::Audio => Destination::Sound,
            Self::Display => Destination::Display,
            Self::Camera => Destination::Camera,
            Self::Controller => Destination::ConnectedDevices,
            Self::Printer => Destination::Printers,
            Self::Bluetooth => Destination::Bluetooth,
            Self::Storage => Destination::Storage,
            Self::Usb => Destination::Usb,
            Self::Network => Destination::Network,
            Self::Other | Self::System => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Connection {
    Bluetooth,
    Usb,
    DisplayCable,
    BuiltIn,
    Virtual,
    Unknown,
}

impl Connection {
    pub fn label(self) -> &'static str {
        match self {
            Self::Bluetooth => "Bluetooth",
            Self::Usb => "USB",
            Self::DisplayCable => "Display",
            Self::BuiltIn => "Internal",
            Self::Virtual => "Software",
            Self::Unknown => UNKNOWN,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Windows lists the device. This alone is not proof of a live wireless link.
    Present,
    /// Paired over Bluetooth, and Windows says it is not connected.
    Paired,
    /// Paired, but Windows gave no connection state.
    PairedUnknown,
    /// The Bluetooth stack reports a live connection.
    Connected,
    /// An audio endpoint or screen of this device is in use.
    Active,
    Disabled,
    Problem(u32),
}

impl Status {
    pub fn label(self) -> String {
        match self {
            Self::Present => "Present".into(),
            Self::Paired => "Paired, not connected".into(),
            Self::PairedUnknown => "Paired, connection unknown".into(),
            Self::Connected => "Connected".into(),
            Self::Active => "Active".into(),
            Self::Disabled => "Disabled".into(),
            Self::Problem(code) => format!("Problem (code {code})"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceGroup {
    /// Stable across restarts and free of serial numbers.
    pub key: String,
    pub name: String,
    pub category: Category,
    /// False for system and virtual devices, which are hidden by default.
    pub everyday: bool,
    pub manufacturer: Option<String>,
    pub connection: Connection,
    pub status: Status,
    pub nodes: Vec<DeviceNode>,
    /// Core Audio endpoint IDs that belong to this device.
    pub endpoints: Vec<String>,
}

impl DeviceGroup {
    pub fn matches(&self, query: &str) -> bool {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return true;
        }
        let hit = |s: &str| s.to_lowercase().contains(&q);
        hit(&self.name)
            || hit(self.category.label())
            || hit(self.connection.label())
            || hit(&self.status.label())
            || self.manufacturer.as_deref().is_some_and(hit)
            || self.nodes.iter().any(|n| {
                n.name.as_deref().is_some_and(hit)
                    || n.class.as_deref().is_some_and(hit)
                    || hit(&n.instance_id)
            })
    }
}

/// The Core Audio endpoint ID embedded in an endpoint's device instance ID.
pub fn endpoint_id(instance_id: &str) -> Option<String> {
    let lower = instance_id.to_lowercase();
    lower
        .strip_prefix("swd\\mmdevapi\\")
        .filter(|s| s.starts_with("{0.0."))
        .map(Into::into)
}

/// Groups a scan. `active_endpoints` are the lowercase IDs of usable audio endpoints.
pub fn group(scan: &Scan, active_endpoints: &[String]) -> Vec<DeviceGroup> {
    let by_id: HashMap<String, &DeviceNode> = scan
        .nodes
        .iter()
        .map(|n| (n.instance_id.to_uppercase(), n))
        .collect();

    let mut groups: BTreeMap<String, Vec<DeviceNode>> = BTreeMap::new();
    for node in &scan.nodes {
        groups
            .entry(group_key(node, &by_id))
            .or_default()
            .push(node.clone());
    }

    let mut out: Vec<DeviceGroup> = groups
        .into_iter()
        .map(|(key, nodes)| build(key, nodes, scan, active_endpoints))
        .collect();
    out.sort_by_cached_key(|g| (g.category, g.name.to_lowercase(), g.key.clone()));
    out
}

fn external_container(node: &DeviceNode) -> Option<&str> {
    node.container
        .as_deref()
        .filter(|c| *c != INTERNAL_CONTAINER && *c != NULL_CONTAINER)
}

fn group_key(node: &DeviceNode, by_id: &HashMap<String, &DeviceNode>) -> String {
    if let Some(container) = external_container(node) {
        return format!("container:{container}");
    }
    // Built-in parts all share one container, so only follow links that are certain:
    // a HID collection or a USB interface is a function of its parent device.
    let mut top = node;
    for _ in 0..8 {
        let id = top.instance_id.to_uppercase();
        let is_function =
            id.starts_with("HID\\") || (id.starts_with("USB\\") && id.contains("&MI_"));
        let parent = top
            .parent
            .as_ref()
            .and_then(|p| by_id.get(&p.to_uppercase()));
        match parent {
            Some(p) if is_function && external_container(p).is_none() => top = p,
            _ => break,
        }
    }
    format!("node:{:016x}", stable_hash(&top.instance_id.to_uppercase()))
}

/// FNV-1a. Instance IDs may contain serial numbers, so preferences only see this hash.
fn stable_hash(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

fn has_usage(node: &DeviceNode, usages: &[&str]) -> bool {
    node.hardware_ids.iter().any(|h| {
        let h = h.to_uppercase();
        usages.iter().any(|u| h.ends_with(u))
    })
}

fn node_category(node: &DeviceNode) -> Category {
    // Documented hardware IDs for HID top-level collections.
    if has_usage(node, &["HID_DEVICE_UP:000D_U:0005"]) {
        return Category::Touchpad;
    }
    if has_usage(
        node,
        &["HID_DEVICE_UP:0001_U:0004", "HID_DEVICE_UP:0001_U:0005"],
    ) {
        return Category::Controller;
    }
    match node
        .class
        .as_deref()
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "mouse" => Category::Mouse,
        "keyboard" => Category::Keyboard,
        "audioendpoint" | "media" => Category::Audio,
        "monitor" => Category::Display,
        "camera" | "image" => Category::Camera,
        "xnacomposite" | "xboxcomposite" => Category::Controller,
        "printqueue" | "printer" => Category::Printer,
        "bluetooth" => Category::Bluetooth,
        "diskdrive" | "cdrom" | "wpd" | "floppydisk" | "tapedrive" => Category::Storage,
        "usb" | "usbdevice" => Category::Usb,
        "net" => Category::Network,
        "hidclass" | "biometric" | "smartcardreader" | "sensor" | "battery" | "ports" | "modem" => {
            Category::Other
        }
        "" => Category::Other,
        _ => Category::System,
    }
}

fn container_category(info: &ContainerInfo) -> Option<Category> {
    info.categories.iter().find_map(|c| {
        let c = c.to_lowercase();
        let starts = |p: &str| c.starts_with(p);
        Some(match () {
            () if starts("input.mouse") => Category::Mouse,
            () if starts("input.touchpad") => Category::Touchpad,
            () if starts("input.keyboard") => Category::Keyboard,
            () if starts("input.gaming") => Category::Controller,
            () if starts("audio.") => Category::Audio,
            () if starts("display.monitor") => Category::Display,
            () if starts("imaging.") || starts("multimedia.camera") => Category::Camera,
            () if starts("printfax.") => Category::Printer,
            () if starts("storage.") => Category::Storage,
            () => return None,
        })
    })
}

/// Most specific function first: a webcam with a microphone is still a camera.
const PRIORITY: [Category; 14] = [
    Category::Printer,
    Category::Display,
    Category::Camera,
    Category::Controller,
    Category::Touchpad,
    Category::Audio,
    Category::Mouse,
    Category::Keyboard,
    Category::Storage,
    Category::Network,
    Category::Bluetooth,
    Category::Usb,
    Category::Other,
    Category::System,
];

/// Decides what a device with both mouse and keyboard functions mainly is. Windows
/// lists both categories for it, but the first interface carries the main function.
fn main_input(nodes: &[DeviceNode]) -> Category {
    let order = |n: &DeviceNode| {
        let id = n.instance_id.to_uppercase();
        let part = |tag: &str| {
            id.split_once(tag).map_or(0, |(_, rest)| {
                u32::from_str_radix(rest.get(..2).unwrap_or_default(), 16).unwrap_or(0)
            })
        };
        (part("&MI_"), part("&COL"))
    };
    let first = |c: Category| {
        nodes
            .iter()
            .filter(|n| node_category(n) == c)
            .map(order)
            .min()
    };
    match (first(Category::Mouse), first(Category::Keyboard)) {
        (Some(mouse), Some(keyboard)) if keyboard < mouse => Category::Keyboard,
        _ => Category::Mouse,
    }
}

/// Windows reports the author of the driver, which for generic drivers says nothing
/// about who made the hardware.
fn maker(nodes: &[DeviceNode]) -> Option<String> {
    let by_microsoft = nodes
        .iter()
        .any(|n| n.instance_id.to_uppercase().contains("VID_045E"));
    nodes
        .iter()
        .filter(|n| !matches!(n.class.as_deref(), Some("AudioEndpoint" | "USBDevice")))
        .filter_map(|n| n.manufacturer.as_deref())
        .find(|m| {
            !m.trim().is_empty() && !m.starts_with('(') && (by_microsoft || *m != "Microsoft")
        })
        .map(Into::into)
}

fn enumerator(node: &DeviceNode) -> String {
    node.enumerator
        .clone()
        .or_else(|| node.instance_id.split('\\').next().map(Into::into))
        .unwrap_or_default()
        .to_uppercase()
}

fn is_virtual(node: &DeviceNode) -> bool {
    match enumerator(node).as_str() {
        "ROOT" | "HTREE" => true,
        "SWD" => {
            let id = node.instance_id.to_uppercase();
            ![
                "SWD\\MMDEVAPI\\",
                "SWD\\PRINTENUM\\",
                "SWD\\WPDBUSENUM\\",
                "SWD\\DAFWSDPROVIDER\\",
            ]
            .iter()
            .any(|p| id.starts_with(p))
        }
        _ => false,
    }
}

fn connection(nodes: &[DeviceNode]) -> Connection {
    let kinds: Vec<String> = nodes.iter().map(enumerator).collect();
    let any = |names: &[&str]| kinds.iter().any(|k| names.contains(&k.as_str()));
    // "BTH" alone is the radio's own driver stack, not a wireless link.
    if any(&["BTHENUM", "BTHLE", "BTHLEDEVICE", "BTHHFENUM"]) {
        Connection::Bluetooth
    } else if any(&["USB", "USBSTOR", "USBPRINT"]) {
        Connection::Usb
    } else if any(&["DISPLAY"]) {
        Connection::DisplayCable
    } else if nodes.iter().all(is_virtual) {
        Connection::Virtual
    } else if any(&[
        "PCI",
        "ACPI",
        "HDAUDIO",
        "INTELAUDIO",
        "SCSI",
        "NVME",
        "IDE",
        "SD",
        "BTH",
        "HID",
        "UEFI",
        "STORAGE",
    ]) {
        Connection::BuiltIn
    } else {
        Connection::Unknown
    }
}

fn build(key: String, nodes: Vec<DeviceNode>, scan: &Scan, active: &[String]) -> DeviceGroup {
    let container = nodes
        .first()
        .and_then(external_container)
        .map(str::to_owned);
    let info = container.as_ref().and_then(|c| scan.containers.get(c));
    let link = container
        .as_ref()
        .and_then(|c| scan.bluetooth.get(c))
        .copied();

    let categories: Vec<Category> = nodes.iter().map(node_category).collect();
    let from_nodes = PRIORITY
        .into_iter()
        .find(|c| categories.contains(c))
        .unwrap_or(Category::Other);
    let hint = info.and_then(container_category);
    let types = [Category::Mouse, Category::Keyboard]
        .iter()
        .all(|c| categories.contains(c));
    let category = match hint {
        Some(Category::Mouse | Category::Keyboard) | None
            if types && from_nodes == Category::Mouse =>
        {
            main_input(&nodes)
        }
        Some(h) if categories.contains(&h) || from_nodes >= Category::Usb => h,
        _ => from_nodes,
    };

    let main = nodes
        .iter()
        .find(|n| node_category(n) == category)
        .or(nodes.first());
    let bus_name = nodes
        .iter()
        .find_map(|n| n.bus_name.clone())
        .filter(|_| container.is_some());
    let name = info
        .and_then(|i| i.name.clone())
        .or(bus_name)
        .or_else(|| main.and_then(|n| n.name.clone()))
        .or_else(|| nodes.iter().find_map(|n| n.name.clone()))
        .unwrap_or_else(|| "Unknown device".into());
    let manufacturer = info
        .and_then(|i| i.manufacturer.clone())
        .filter(|m| !m.starts_with('('))
        .or_else(|| maker(&nodes));

    let endpoints: Vec<String> = nodes
        .iter()
        .filter_map(|n| endpoint_id(&n.instance_id))
        .collect();
    let file_printer = info.is_some_and(|i| {
        i.categories
            .iter()
            .any(|c| c.ends_with(".File") || c.ends_with(".Virtual"))
    });
    let connection = match connection(&nodes) {
        _ if file_printer => Connection::Virtual,
        Connection::Unknown if container.is_none() => Connection::BuiltIn,
        known => known,
    };
    let status = status(
        &nodes,
        connection,
        link,
        endpoints.iter().any(|e| active.contains(e)),
    );
    let everyday = is_everyday(category, connection, container.is_some(), &nodes);
    let category = if connection == Connection::Virtual && !everyday {
        Category::System
    } else {
        category
    };

    DeviceGroup {
        key,
        name,
        category,
        everyday,
        manufacturer,
        connection,
        status,
        nodes,
        endpoints,
    }
}

fn status(
    nodes: &[DeviceNode],
    how: Connection,
    link: Option<BluetoothLink>,
    active: bool,
) -> Status {
    const CM_PROB_DISABLED: u32 = 22;
    match nodes
        .iter()
        .filter_map(|n| n.problem)
        .max_by_key(|p| *p != CM_PROB_DISABLED)
    {
        Some(CM_PROB_DISABLED) => return Status::Disabled,
        Some(code) => return Status::Problem(code),
        None => {}
    }
    if how == Connection::Bluetooth {
        return match link {
            Some(BluetoothLink {
                connected: Some(true),
                ..
            }) if active => Status::Active,
            Some(BluetoothLink {
                connected: Some(true),
                ..
            }) => Status::Connected,
            Some(BluetoothLink {
                connected: Some(false),
                ..
            }) => Status::Paired,
            _ => Status::PairedUnknown,
        };
    }
    if active {
        Status::Active
    } else {
        Status::Present
    }
}

fn is_everyday(category: Category, how: Connection, external: bool, nodes: &[DeviceNode]) -> bool {
    if how == Connection::Virtual {
        return false;
    }
    let has_class = |name: &str| {
        nodes.iter().any(|n| {
            n.class
                .as_deref()
                .is_some_and(|c| c.eq_ignore_ascii_case(name))
        })
    };
    match category {
        Category::System => false,
        // Built-in controllers, root hubs and driver-only entries are system detail.
        // So is the spooler's own root queue.
        Category::Usb | Category::Other | Category::Printer => external,
        Category::Audio => external || has_class("AudioEndpoint"),
        Category::Bluetooth => {
            how == Connection::Bluetooth || nodes.iter().any(|n| enumerator(n) == "USB")
        }
        Category::Network => nodes
            .iter()
            .any(|n| matches!(enumerator(n).as_str(), "PCI" | "USB" | "SD")),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "11111111-1111-1111-1111-111111111111";
    const B: &str = "22222222-2222-2222-2222-222222222222";

    fn node(id: &str, class: &str, name: &str, container: &str) -> DeviceNode {
        DeviceNode {
            instance_id: id.into(),
            name: (!name.is_empty()).then(|| name.into()),
            class: (!class.is_empty()).then(|| class.into()),
            container: Some(container.into()),
            ..Default::default()
        }
    }
    fn scan(nodes: Vec<DeviceNode>) -> Scan {
        Scan {
            nodes,
            ..Default::default()
        }
    }
    fn child(mut n: DeviceNode, parent: &str) -> DeviceNode {
        n.parent = Some(parent.into());
        n
    }

    #[test]
    fn two_identical_mice_stay_separate() {
        let g = group(
            &scan(vec![
                node(
                    r"HID\VID_046D&PID_C077\7&1",
                    "Mouse",
                    "HID-compliant mouse",
                    A,
                ),
                node(
                    r"HID\VID_046D&PID_C077\7&2",
                    "Mouse",
                    "HID-compliant mouse",
                    B,
                ),
            ]),
            &[],
        );
        assert_eq!(g.len(), 2);
        assert!(
            g.iter()
                .all(|d| d.category == Category::Mouse && d.everyday)
        );
        assert_ne!(g[0].key, g[1].key);
    }

    #[test]
    fn a_usb_headset_is_one_device_with_both_endpoints() {
        let s = scan(vec![
            node(
                r"USB\VID_0951&PID_16A4\SER",
                "USB",
                "USB Composite Device",
                A,
            ),
            node(r"USB\VID_0951&PID_16A4&MI_00\6&1", "MEDIA", "HyperX", A),
            node(
                r"SWD\MMDEVAPI\{0.0.0.00000000}.{AA}",
                "AudioEndpoint",
                "Headphones (HyperX)",
                A,
            ),
            node(
                r"SWD\MMDEVAPI\{0.0.1.00000000}.{BB}",
                "AudioEndpoint",
                "Microphone (HyperX)",
                A,
            ),
        ]);
        let g = group(&s, &["{0.0.0.00000000}.{aa}".into()]);
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].category, Category::Audio);
        assert_eq!(g[0].connection, Connection::Usb);
        assert_eq!(g[0].status, Status::Active);
        assert_eq!(
            g[0].endpoints,
            ["{0.0.0.00000000}.{aa}", "{0.0.1.00000000}.{bb}"]
        );
        assert_eq!(g[0].nodes.len(), 4, "child functions stay reachable");
    }

    #[test]
    fn unrelated_internal_devices_are_not_merged() {
        let g = group(
            &scan(vec![
                node(
                    r"ACPI\PNP0303\4&1",
                    "Keyboard",
                    "Standard PS/2 Keyboard",
                    INTERNAL_CONTAINER,
                ),
                node(r"PCI\VEN_8086\3&1", "Net", "Wi-Fi", INTERNAL_CONTAINER),
                node(r"PCI\VEN_10EC\4&1", "Net", "Ethernet", NULL_CONTAINER),
                node(r"ROOT\X\0000", "System", "Thing", INTERNAL_CONTAINER),
            ]),
            &[],
        );
        assert_eq!(g.len(), 4);
    }

    #[test]
    fn an_internal_touchpad_groups_with_its_own_collections_only() {
        let mut pad = child(
            node(
                r"HID\ELAN&COL02\5&2",
                "HIDClass",
                "HID-compliant touch pad",
                INTERNAL_CONTAINER,
            ),
            r"acpi\elan\4&1",
        );
        pad.hardware_ids = vec![r"HID_DEVICE_UP:000D_U:0005".into()];
        let g = group(
            &scan(vec![
                node(
                    r"ACPI\ELAN\4&1",
                    "HIDClass",
                    "I2C HID Device",
                    INTERNAL_CONTAINER,
                ),
                child(
                    node(
                        r"HID\ELAN&COL01\5&1",
                        "Mouse",
                        "HID-compliant mouse",
                        INTERNAL_CONTAINER,
                    ),
                    r"ACPI\ELAN\4&1",
                ),
                pad,
                node(
                    r"ACPI\OTHER\4&1",
                    "HIDClass",
                    "I2C HID Device",
                    INTERNAL_CONTAINER,
                ),
            ]),
            &[],
        );
        assert_eq!(g.len(), 2);
        let pad = g.iter().find(|d| d.category == Category::Touchpad).unwrap();
        assert_eq!(pad.nodes.len(), 3);
        assert_eq!(pad.name, "HID-compliant touch pad");
    }

    #[test]
    fn paired_bluetooth_is_never_shown_as_connected_without_evidence() {
        let nodes = vec![node(r"BTHENUM\DEV_00\7&1", "Bluetooth", "WH-1000XM4", A)];
        let status = |link: Option<BluetoothLink>| {
            let mut s = scan(nodes.clone());
            s.bluetooth.extend(link.map(|l| (A.to_owned(), l)));
            group(&s, &[])[0].status
        };
        assert_eq!(status(None), Status::PairedUnknown);
        assert_eq!(
            status(Some(BluetoothLink {
                paired: true,
                connected: None
            })),
            Status::PairedUnknown
        );
        assert_eq!(
            status(Some(BluetoothLink {
                paired: true,
                connected: Some(false)
            })),
            Status::Paired
        );
        assert_eq!(
            status(Some(BluetoothLink {
                paired: true,
                connected: Some(true)
            })),
            Status::Connected
        );
    }

    #[test]
    fn the_first_interface_settles_mice_that_also_type() {
        let both = |mouse: &str, keyboard: &str| {
            let mut s = scan(vec![
                node(mouse, "Mouse", "HID-compliant mouse", A),
                node(keyboard, "Keyboard", "HID Keyboard Device", A),
            ]);
            let categories = vec!["Input.Keyboard".into(), "Input.Mouse".into()];
            s.containers.insert(
                A.into(),
                ContainerInfo {
                    categories,
                    ..Default::default()
                },
            );
            group(&s, &[])[0].category
        };
        assert_eq!(
            both(r"HID\V&MI_00\1", r"HID\V&MI_01&COL01\1"),
            Category::Mouse
        );
        assert_eq!(
            both(r"HID\V&MI_01&COL04\1", r"HID\V&MI_00\1"),
            Category::Keyboard
        );
        assert_eq!(both(r"HID\V&COL02\1", r"HID\V&COL01\1"), Category::Keyboard);
    }

    #[test]
    fn driver_authors_are_not_shown_as_hardware_makers() {
        let mut n = node(r"USB\VID_1532&PID_1\1", "MEDIA", "Headset", A);
        let maker = |n: &DeviceNode| group(&scan(vec![n.clone()]), &[])[0].manufacturer.clone();
        n.manufacturer = Some("(Generic USB Audio)".into());
        assert_eq!(maker(&n), None);
        n.manufacturer = Some("Microsoft".into());
        assert_eq!(maker(&n), None);
        n.instance_id = r"USB\VID_045E&PID_1\1".into();
        assert_eq!(maker(&n).as_deref(), Some("Microsoft"));
    }

    #[test]
    fn file_printers_and_the_root_queue_are_not_everyday_devices() {
        let mut s = scan(vec![
            node(r"SWD\PRINTENUM\{1}", "PrintQueue", "Print to PDF", A),
            node(r"SWD\PRINTENUM\{2}", "PrintQueue", "LaserJet", B),
            node(
                r"SWD\PRINTENUM\PRINTQUEUES",
                "PrintQueue",
                "Root Print Queue",
                INTERNAL_CONTAINER,
            ),
        ]);
        let file = ContainerInfo {
            categories: vec!["PrintFax.Printer.File".into()],
            ..Default::default()
        };
        s.containers.insert(A.into(), file);
        let g = group(&s, &[]);
        let everyday: Vec<_> = g
            .iter()
            .filter(|d| d.everyday)
            .map(|d| d.name.as_str())
            .collect();
        assert_eq!(everyday, ["LaserJet"]);
    }

    #[test]
    fn container_names_are_preferred() {
        let mut s = scan(vec![node(r"HID\V\1", "Keyboard", "HID Keyboard Device", A)]);
        s.containers.insert(
            A.into(),
            ContainerInfo {
                name: Some("K70".into()),
                categories: vec!["Input.Keyboard".into()],
                ..Default::default()
            },
        );
        let g = group(&s, &[]);
        assert_eq!(
            (g[0].category, g[0].name.as_str()),
            (Category::Keyboard, "K70")
        );
    }

    #[test]
    fn system_and_virtual_entries_are_kept_but_not_everyday() {
        let g = group(
            &scan(vec![
                node(
                    r"ROOT\BASICDISPLAY\0000",
                    "Display",
                    "Microsoft Basic Display Driver",
                    INTERNAL_CONTAINER,
                ),
                node(
                    r"PCI\VEN_8086&DEV_A36D\3",
                    "USB",
                    "xHCI controller",
                    INTERNAL_CONTAINER,
                ),
                node(r"ACPI\WEIRD\1", "", "", INTERNAL_CONTAINER),
                node(r"USB\VID_1D50\1", "", "", A),
            ]),
            &[],
        );
        assert_eq!(g.len(), 4);
        assert_eq!(g.iter().filter(|d| d.everyday).count(), 1);
        assert!(g.iter().any(|d| d.name == "Unknown device" && d.everyday));
    }

    #[test]
    fn problems_and_disabled_devices_are_reported() {
        let mut n = node(r"USB\VID_1\1", "Camera", "Cam", A);
        n.problem = Some(22);
        assert_eq!(
            group(&scan(vec![n.clone()]), &[])[0].status,
            Status::Disabled
        );
        n.problem = Some(43);
        assert_eq!(group(&scan(vec![n]), &[])[0].status, Status::Problem(43));
    }

    #[test]
    fn keys_do_not_leak_serial_numbers_and_are_stable() {
        let n = node(r"USB\VID_1\SERIAL123", "Camera", "Cam", INTERNAL_CONTAINER);
        let key = group(&scan(vec![n.clone()]), &[])[0].key.clone();
        assert!(!key.contains("SERIAL123"));
        assert_eq!(key, group(&scan(vec![n]), &[])[0].key);
    }

    #[test]
    fn search_covers_name_maker_and_kind() {
        let mut n = node(r"USB\VID_1\1", "Camera", "Brio", A);
        n.manufacturer = Some("Logitech".into());
        let g = &group(&scan(vec![n]), &[])[0];
        for q in ["brio", "LOGI", "camera", "usb", " ", ""] {
            assert!(g.matches(q), "{q}");
        }
        assert!(!g.matches("printer"));
    }
}
