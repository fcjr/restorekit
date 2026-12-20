use std::ffi::c_ulong;
use std::sync::Mutex;

pub(crate) fn arrival(info: &nusb::DeviceInfo) -> Option<(u32, u64)> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        CM_Locate_DevNodeW, CM_LOCATE_DEVNODE_NORMAL, CR_SUCCESS,
    };

    let id: Vec<u16> = info.instance_id().encode_wide().chain([0]).collect();
    unsafe {
        let mut dev = 0;
        if CM_Locate_DevNodeW(&mut dev, id.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS {
            return None;
        }
        Some((dev, last_arrival(dev)?))
    }
}

/// The FILETIME recorded by PnP. Windows can reuse a DEVINST and even a
/// USB address for a different device on the same port.
fn last_arrival(dev: u32) -> Option<u64> {
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        CM_Get_DevNode_PropertyW, CR_SUCCESS,
    };
    use windows_sys::Win32::Devices::Properties::{
        DEVPKEY_Device_LastArrivalDate, DEVPROP_TYPE_FILETIME,
    };

    unsafe {
        let mut kind = 0;
        let mut buf = [0u8; 8];
        let mut size = buf.len() as u32;
        let ok = CM_Get_DevNode_PropertyW(
            dev,
            &DEVPKEY_Device_LastArrivalDate,
            &mut kind,
            buf.as_mut_ptr(),
            &mut size,
            0,
        ) == CR_SUCCESS;
        (ok && kind == DEVPROP_TYPE_FILETIME && size == 8)
            .then(|| u64::from_le_bytes(buf))
            .filter(|time| *time != 0)
    }
}

/// True if `node` is a restore-mode Mac. libusb's session data should name
/// its composite node, but nothing on the C side checks that.
fn is_restore_node(node: u32) -> bool {
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        CM_Get_Device_IDW, CR_SUCCESS, MAX_DEVICE_ID_LEN,
    };

    let mut id = [0u16; MAX_DEVICE_ID_LEN as usize + 1];
    if unsafe { CM_Get_Device_IDW(node, id.as_mut_ptr(), id.len() as u32, 0) } != CR_SUCCESS {
        return false;
    }
    let len = id.iter().position(|&c| c == 0).unwrap_or(id.len());
    String::from_utf16_lossy(&id[..len])
        .to_ascii_uppercase()
        .contains("VID_05AC&PID_12AC")
}

// One outstanding read per composite node. A token belongs to one open,
// even if the server reopens the same arrival.
struct Read {
    token: u64,
    node: u32,
    arrived: u64,
    serial: Option<String>,
}

#[derive(Default)]
struct Reads {
    version: u64,
    open: Vec<Read>,
}

impl Reads {
    fn begin(&mut self, node: u32, arrived: u64) -> u64 {
        self.open.retain(|read| read.node != node);
        self.version += 1;
        self.open.push(Read {
            token: self.version,
            node,
            arrived,
            serial: None,
        });
        self.version
    }

    fn report(
        &mut self,
        token: u64,
        descriptor: Option<&[u8]>,
        current: impl FnOnce(u32) -> Option<u64>,
    ) {
        let Some(index) = self.open.iter().position(|read| read.token == token) else {
            return;
        };
        self.version += 1;
        let read = &mut self.open[index];
        if let Some(data) = descriptor {
            if current(read.node) == Some(read.arrived) {
                read.serial = decode(data);
                return;
            }
        }
        self.open.swap_remove(index);
    }

    fn node(&self, token: u64) -> Option<u32> {
        Some(self.open.iter().find(|read| read.token == token)?.node)
    }

    fn serial(&self, node: u32, arrived: u64) -> Option<&str> {
        self.open
            .iter()
            .find(|read| read.node == node && read.arrived == arrived)?
            .serial
            .as_deref()
    }
}

fn decode(data: &[u8]) -> Option<String> {
    if data.len() < 2
        || data.len() != usize::from(data[0])
        || data[1] != 3
        || !data.len().is_multiple_of(2)
    {
        return None;
    }
    let units = data[2..]
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]));
    let mut serial = char::decode_utf16(units)
        .collect::<Result<String, _>>()
        .ok()?;
    serial.truncate(serial.trim_end_matches('\0').len());
    if serial.len() != 25 || serial.as_bytes()[8] != b'-' {
        return None;
    }
    super::describe(super::APPLE_VID, 0x12ac, &serial).ecid?;
    Some(serial)
}

static READS: Mutex<Reads> = Mutex::new(Reads {
    version: 0,
    open: Vec::new(),
});

fn reads() -> std::sync::MutexGuard<'static, Reads> {
    READS.lock().unwrap_or_else(|err| err.into_inner())
}

pub(super) fn version() -> u64 {
    reads().version
}

/// Drop every read when the embedded server stops. It skips usb_shutdown,
/// so the devices it had open never report closing.
pub(crate) fn forget_serials() {
    let mut reads = reads();
    reads.open.clear();
    reads.version += 1;
}

extern "C" fn begin(node: c_ulong) -> u64 {
    if !is_restore_node(node) {
        return 0;
    }
    last_arrival(node).map_or(0, |arrived| reads().begin(node, arrived))
}

unsafe extern "C" fn report(token: u64, data: *const u8, len: i32) {
    // The server borrows the completed transfer buffer for this call only.
    // A null pointer closes this particular open, including a failed open.
    let data = (!data.is_null() && (2..=255).contains(&len))
        .then(|| unsafe { std::slice::from_raw_parts(data, len as usize) });
    // Ask PnP outside the lock.
    let current = data
        .and_then(|_| reads().node(token))
        .and_then(last_arrival);
    reads().report(token, data, |_| current);
}

pub(crate) fn observe_serials() {
    // Called under the server lock before the event loop starts.
    unsafe { restorekit_sys::restorekit_usbmuxd_observe_serials(begin, report) }
}

pub(super) fn serial(info: &nusb::DeviceInfo) -> Option<String> {
    let here = arrival(info);
    let reads = reads();
    let observed = here.and_then(|(node, arrived)| reads.serial(node, arrived));
    reconcile(info.serial_number(), observed)
}

fn reconcile(cached: Option<&str>, observed: Option<&str>) -> Option<String> {
    let cached = cached
        .map(|s| s.trim_end_matches('\0'))
        .filter(|s| !s.is_empty());
    match (cached, observed) {
        (Some(a), Some(b)) if a != b => None,
        _ => cached.or(observed).map(str::to_owned),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "00008140-0000123456789ABC";
    const B: &str = "00008101-0000ABCDEF123456";

    fn descriptor(serial: &str) -> Vec<u8> {
        let mut data = vec![0, 3];
        data.extend(serial.encode_utf16().flat_map(u16::to_le_bytes));
        data[0] = data.len() as u8;
        data
    }

    #[test]
    fn only_a_complete_restore_serial_can_fill_a_missing_descriptor() {
        let padded = format!("{A}{}", "\0".repeat(15));
        let mut raw = descriptor(&padded);
        let value = decode(&raw);
        assert_eq!(value.as_deref(), Some(A));
        assert_eq!(reconcile(None, value.as_deref()), value);
        assert_eq!(reconcile(Some(&padded), Some(A)), value);
        assert_eq!(reconcile(Some(B), Some(A)), None);
        assert_eq!(reconcile(Some(&padded), None), value);
        assert_eq!(decode(&raw[..52]), None);
        raw[1] = 2;
        assert_eq!(decode(&raw), None);
        for invalid in [
            "",
            "00008140-0000000000000000",
            "00008140-0000123456789AB?",
            "000081400000123456789ABC",
            &format!("{A}\0X"),
        ] {
            assert_eq!(decode(&descriptor(invalid)), None);
        }
    }

    #[test]
    fn the_reply_belongs_to_one_open_of_one_arrival() {
        let mut reads = Reads::default();
        let direct = reads.begin(1, 10);
        let tunnel = reads.begin(2, 20);
        let raw = descriptor(A);
        let pending = reads.version;
        reads.report(tunnel, Some(&raw), |_| Some(20));
        assert_ne!(reads.version, pending);
        assert_eq!(reads.serial(1, 10), None);
        assert_eq!(reads.serial(2, 20), Some(A));
        assert_eq!(reads.serial(2, 21), None);
        // The device left during the read.
        reads.report(direct, Some(&raw), |_| None);
        assert_eq!(reads.serial(1, 10), None);
        let delayed = reads.begin(1, 10);
        reads.report(delayed, Some(&raw), |_| Some(11));
        assert_eq!(reads.serial(1, 10), None);
        assert_eq!(reads.serial(1, 11), None);
        // The same DEVINST now names a replacement. Neither a late
        // completion nor its close may affect the new open.
        let new = reads.begin(2, 21);
        reads.report(new, Some(&descriptor(B)), |_| Some(21));
        reads.report(tunnel, Some(&raw), |_| Some(21));
        reads.report(tunnel, None, |_| None);
        assert_eq!(reads.serial(2, 21), Some(B));
        let attached = reads.version;
        reads.report(new, None, |_| None);
        assert_ne!(reads.version, attached);
        reads.report(new, Some(&raw), |_| Some(21));
        assert_eq!(reads.serial(2, 21), None);
    }
}
