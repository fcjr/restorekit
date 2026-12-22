//! macOS Apple Silicon USB-C port topology.
//!
//! Two questions, answered from read-only IORegistry (no root):
//!
//! - **Which port controller(s) can send DFU VDMs?** Apple's device tree
//!   declares this in `uart-hpm-rids` — a bitmask of the HPM `RID`s that carry
//!   the debug harness (UART/SWD/DFU), which all ride the same USB-PD VDM path.
//!   [`vdm`](super::vdm) sends the trigger to one of these controllers.
//! - **Which physical port is a given USB device on, and is it a DFU port?**
//!   The DFU controller's `port-number` matches a `usb-drd` USB controller,
//!   whose `locationID` is the base every device on that port enumerates under.

use nusb::MaybeFuture;
use std::ffi::{c_char, c_void, CStr, CString};

type IoObject = u32;
type CfTypeRef = *const c_void;

const UTF8: u32 = 0x0800_0100;
const CF_NUMBER_SINT64: isize = 4;
// IORegistryEntrySearchCFProperty options.
const ITERATE_RECURSIVELY: u32 = 0x1;
const ITERATE_PARENTS: u32 = 0x2;

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOServiceMatching(name: *const c_char) -> CfTypeRef;
    fn IOServiceGetMatchingServices(port: u32, matching: CfTypeRef, iter: *mut IoObject) -> i32;
    fn IOIteratorNext(iter: IoObject) -> IoObject;
    fn IOObjectRelease(obj: IoObject) -> i32;
    fn IORegistryGetRootEntry(port: u32) -> IoObject;
    fn IORegistryEntryGetRegistryEntryID(entry: IoObject, id: *mut u64) -> i32;
    fn IORegistryEntryCreateCFProperty(
        entry: IoObject,
        key: CfTypeRef,
        allocator: CfTypeRef,
        options: u32,
    ) -> CfTypeRef;
    fn IORegistryEntrySearchCFProperty(
        entry: IoObject,
        plane: *const c_char,
        key: CfTypeRef,
        allocator: CfTypeRef,
        options: u32,
    ) -> CfTypeRef;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(cf: CfTypeRef);
    fn CFGetTypeID(cf: CfTypeRef) -> usize;
    fn CFStringCreateWithCString(alloc: CfTypeRef, s: *const c_char, enc: u32) -> CfTypeRef;
    fn CFStringGetTypeID() -> usize;
    fn CFStringGetCString(s: CfTypeRef, buf: *mut c_char, size: isize, enc: u32) -> bool;
    fn CFNumberGetValue(n: CfTypeRef, ty: isize, val: *mut c_void) -> bool;
    fn CFDataGetTypeID() -> usize;
    fn CFDataGetLength(d: CfTypeRef) -> isize;
    fn CFDataGetBytePtr(d: CfTypeRef) -> *const u8;
}

fn cfstr(s: &str) -> CfTypeRef {
    let c = CString::new(s).unwrap();
    unsafe { CFStringCreateWithCString(std::ptr::null(), c.as_ptr(), UTF8) }
}

/// Interpret a CF value as a little-endian `u32`: a `CFData` blob (device-tree
/// properties like `port-number` / `uart-hpm-rids`) or a `CFNumber`.
unsafe fn as_u32(value: CfTypeRef) -> Option<u32> {
    if value.is_null() {
        return None;
    }
    let id = CFGetTypeID(value);
    if id == CFDataGetTypeID() {
        let len = CFDataGetLength(value);
        let ptr = CFDataGetBytePtr(value);
        (len >= 4 && !ptr.is_null())
            .then(|| u32::from_le_bytes([*ptr, *ptr.add(1), *ptr.add(2), *ptr.add(3)]))
    } else {
        let mut v: i64 = 0;
        CFNumberGetValue(value, CF_NUMBER_SINT64, &mut v as *mut i64 as *mut c_void)
            .then_some(v as u32)
    }
}

/// Interpret a CF value as a string: either a `CFString` or a `CFData` blob
/// holding text (how the device tree stores `port-location`).
unsafe fn as_string(value: CfTypeRef) -> Option<String> {
    if value.is_null() {
        return None;
    }
    let id = CFGetTypeID(value);
    if id == CFDataGetTypeID() {
        let len = CFDataGetLength(value).max(0) as usize;
        let ptr = CFDataGetBytePtr(value);
        if ptr.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(ptr, len);
        let end = bytes.iter().position(|&b| b == 0).unwrap_or(len);
        std::str::from_utf8(&bytes[..end]).ok().map(str::to_string)
    } else if id == CFStringGetTypeID() {
        let mut buf = [0i8; 128];
        CFStringGetCString(value, buf.as_mut_ptr(), buf.len() as isize, UTF8)
            .then(|| CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned())
    } else {
        None
    }
}

/// Read a property directly off an entry, as a `u32`.
unsafe fn prop_u32(entry: IoObject, key: &str) -> Option<u32> {
    let k = cfstr(key);
    let v = IORegistryEntryCreateCFProperty(entry, k, std::ptr::null(), 0);
    CFRelease(k);
    let out = as_u32(v);
    if !v.is_null() {
        CFRelease(v);
    }
    out
}

/// Search an entry and its ancestors (IOService plane) for a property.
unsafe fn search_u32(entry: IoObject, key: &str) -> Option<u32> {
    let (k, plane) = (cfstr(key), CString::new("IOService").unwrap());
    let v = IORegistryEntrySearchCFProperty(
        entry,
        plane.as_ptr(),
        k,
        std::ptr::null(),
        ITERATE_RECURSIVELY | ITERATE_PARENTS,
    );
    CFRelease(k);
    let out = as_u32(v);
    if !v.is_null() {
        CFRelease(v);
    }
    out
}

unsafe fn search_string(entry: IoObject, key: &str) -> Option<String> {
    let (k, plane) = (cfstr(key), CString::new("IOService").unwrap());
    let v = IORegistryEntrySearchCFProperty(
        entry,
        plane.as_ptr(),
        k,
        std::ptr::null(),
        ITERATE_RECURSIVELY | ITERATE_PARENTS,
    );
    CFRelease(k);
    let out = as_string(v);
    if !v.is_null() {
        CFRelease(v);
    }
    out
}

/// Run `f` for each service matching `class`, releasing each node after.
unsafe fn for_each_service(class: &str, mut f: impl FnMut(IoObject)) {
    let matching = IOServiceMatching(CString::new(class).unwrap().as_ptr());
    if matching.is_null() {
        return;
    }
    let mut iter: IoObject = 0;
    if IOServiceGetMatchingServices(0, matching, &mut iter) != 0 {
        return;
    }
    loop {
        let node = IOIteratorNext(iter);
        if node == 0 {
            break;
        }
        f(node);
        IOObjectRelease(node);
    }
    IOObjectRelease(iter);
}

/// The **default** port RID(s) to drive when no `--port`/`--ecid` pins one, from
/// `uart-hpm-rids` (a bitmask). *Every* data port can trigger DFU (see
/// [`HostPort::dfu`]); this is just the sensible default — the UART/debug-harness
/// port the tool historically used. Falls back to `[0]` when the property is
/// absent (the RID `vdm` hardcoded).
pub(crate) fn default_dfu_rids() -> Vec<i32> {
    read_uart_hpm_rids().unwrap_or_else(|| vec![0])
}

fn read_uart_hpm_rids() -> Option<Vec<i32>> {
    unsafe {
        let root = IORegistryGetRootEntry(0);
        if root == 0 {
            return None;
        }
        let k = cfstr("uart-hpm-rids");
        let plane = CString::new("IODeviceTree").unwrap();
        let v = IORegistryEntrySearchCFProperty(
            root,
            plane.as_ptr(),
            k,
            std::ptr::null(),
            ITERATE_RECURSIVELY,
        );
        CFRelease(k);
        IOObjectRelease(root);
        let mask = as_u32(v);
        if !v.is_null() {
            CFRelease(v);
        }
        let mask = mask?;
        (mask != 0).then(|| (0..32).filter(|b| mask & (1 << b) != 0).collect())
    }
}

/// One host USB-C port: the `locationID` base (top byte) every device on it
/// enumerates under, its firmware location name, and whether it's DFU-capable.
/// A USB device is on this port iff `device_location & 0xff00_0000 == base`.
struct HostPort {
    base: u32,
    location: Option<String>,
    /// Whether DFU/VDM can be triggered on this port. Every Type-C **data** port
    /// can — the DFU trigger is a USB-PD Vendor Defined Message and any port's
    /// HPM controller sends it (verified by DBMa-probing each RID). This is
    /// always true for `host_ports`, which are exactly the HPM controllers backed
    /// by a USB data controller; power-only PD controllers (e.g. MagSafe) have no
    /// USB controller, so they never make it into this list. (`uart-hpm-rids`,
    /// which older code gated on here, is only the serial/UART-harness subset.)
    dfu: bool,
    /// The AppleHPM `RID` that drives this port's DFU/debug VDMs.
    rid: i32,
}

/// Every USB-C port on this host. Cached — host topology is invariant.
fn host_ports() -> &'static [HostPort] {
    use std::sync::OnceLock;
    static PORTS: OnceLock<Vec<HostPort>> = OnceLock::new();
    PORTS.get_or_init(resolve_host_ports)
}

fn resolve_host_ports() -> Vec<HostPort> {
    unsafe {
        // Each Type-C controller → (port-number, location, is-dfu, rid). Every
        // controller that reaches here is later matched to a USB data controller
        // (below), and every such data port can trigger DFU — so `dfu` is always
        // true. (Power-only PD controllers like MagSafe have no USB controller
        // and get dropped in the match, never appearing as a port.)
        let mut controllers: Vec<(u32, Option<String>, bool, i32)> = Vec::new();
        for_each_service("AppleHPM", |hpm| {
            if let (Some(rid), Some(pn)) = (prop_u32(hpm, "RID"), search_u32(hpm, "port-number")) {
                let location = search_string(hpm, "port-location");
                controllers.push((pn, location, true, rid as i32));
            }
        });
        // Match each to the USB controller with the same port-number → its
        // locationID base.
        let mut ports = Vec::new();
        for_each_service("AppleUSBHostController", |ctrl| {
            let (Some(loc), Some(pn)) = (
                prop_u32(ctrl, "locationID"),
                search_u32(ctrl, "port-number"),
            ) else {
                return;
            };
            if let Some((_, location, dfu, rid)) = controllers.iter().find(|(w, ..)| *w == pn) {
                ports.push(HostPort {
                    base: loc & 0xff00_0000,
                    location: location.clone(),
                    dfu: *dfu,
                    rid: *rid,
                });
            }
        });
        ports
    }
}

/// Every USB-C port on this host, DFU-capable or not, for `restorekit list`.
pub(crate) fn all_ports() -> Vec<super::HostPortInfo> {
    host_ports()
        .iter()
        .map(|p| super::HostPortInfo {
            rid: p.rid,
            location: p.location.clone(),
            dfu: p.dfu,
        })
        .collect()
}

/// Every `AppleHPM` controller as `(RID, port-location)`, unfiltered by the
/// `uart-hpm-rids` UART-harness mask — the full set of port controllers the VDM
/// probe can open and test for the debug/DFU path.
pub(crate) fn all_hpm_ports() -> Vec<(i32, Option<String>)> {
    let mut out = Vec::new();
    unsafe {
        for_each_service("AppleHPM", |hpm| {
            if let Some(rid) = prop_u32(hpm, "RID") {
                out.push((rid as i32, search_string(hpm, "port-location")));
            }
        });
    }
    out.sort_by_key(|&(rid, _)| rid);
    out
}

/// The RID of the DFU-capable port `dev` is cabled to, or `None` if it's on
/// another port, isn't enumerated, or the topology couldn't be read.
pub(crate) fn dfu_rid_for(dev: &crate::device::Device) -> Option<i32> {
    let base = location_of(dev, &usb_devices())? & 0xff00_0000;
    host_ports()
        .iter()
        .find(|p| p.base == base && p.dfu)
        .map(|p| p.rid)
}

/// Direct Thunderbolt Target Disk Mode has no USB device to match. Trace
/// the selected TDM service to the host controller. Only the root router
/// (route zero) is safe to control over the host's USB-C port.
pub(crate) fn thunderbolt_tdm_rid(entry_id: u64) -> Option<i32> {
    let mut rid = None;
    unsafe {
        for_each_service("AppleTDMType00", |service| {
            let mut id = 0;
            if IORegistryEntryGetRegistryEntryID(service, &mut id) == 0
                && id == entry_id
                && search_string(service, "Service Key").as_deref() == Some("targetdm")
                && search_u32(service, "Route String") == Some(0)
            {
                rid = search_u32(service, "rid").and_then(|n| i32::try_from(n).ok());
            }
        });
    }
    rid.filter(|id| host_ports().iter().any(|p| p.dfu && p.rid == *id))
}

/// Physical location of the host's DFU-capable port, e.g. "left-back".
pub(crate) fn dfu_port_location() -> Option<String> {
    host_ports()
        .iter()
        .find(|p| p.dfu)
        .and_then(|p| p.location.clone())
}

fn usb_devices() -> Vec<nusb::DeviceInfo> {
    nusb::list_devices()
        .wait()
        .map(|it| it.collect())
        .unwrap_or_default()
}

/// `dev`'s IOKit `locationID`, found by its bus entry rather than its serial,
/// which in KIS mode is the identity read over KIS.
fn location_of(dev: &crate::device::Device, infos: &[nusb::DeviceInfo]) -> Option<u32> {
    infos
        .iter()
        .find(|i| dev.is_usb(i))
        .map(|i| i.location_id())
}

/// Set each device's [`Port`](crate::device::Port) from its `locationID`.
pub(crate) fn mark_ports(devices: &mut [super::super::device::Device]) {
    use crate::device::Port;
    let ports = host_ports();
    if ports.is_empty() {
        return; // couldn't resolve topology — leave unknown
    }
    let infos = usb_devices();
    for d in devices.iter_mut() {
        if let Some(loc) = location_of(d, &infos) {
            if let Some(p) = ports.iter().find(|p| loc & 0xff00_0000 == p.base) {
                d.port = Some(Port {
                    dfu: p.dfu,
                    location: p.location.clone(),
                    rid: p.rid,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    /// Prints the host's USB-C port topology — no target needed.
    /// `cargo test -p restorekit port_topology -- --ignored --nocapture`
    #[test]
    #[ignore = "reads live host IORegistry"]
    fn port_topology() {
        eprintln!("default_dfu_rids: {:?}", super::default_dfu_rids());
        for p in super::host_ports() {
            eprintln!(
                "port: base={:#010x} location={:?} dfu={}",
                p.base, p.location, p.dfu
            );
        }
    }
}
