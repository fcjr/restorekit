use super::media::Volumes;
use super::{
    array, check, disk, field, flag, get, info, number, only, run, Error, Result, Value, DISK,
    IOREG,
};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

/// Never cache a BSD name on its own. It can be recycled within a single USB reset.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Disk {
    ecid: u64,
    board: String,
    bdid: u8,
    name: String,
    registry: u64,
    pub(super) policy: Option<u64>,
    size: u64,
}

fn whole_media<'a>(node: &'a Value, found: &mut Vec<&'a Value>) {
    if field(node, "IOObjectClass").ok() == Some("IOMedia") && flag(node, "Whole", true) {
        found.push(node);
    }
    if let Ok(children) = array(node, "IORegistryEntryChildren") {
        for child in children {
            whole_media(child, found);
        }
    }
}

fn matches(devices: &Value, ecid: u64, bdid: u8, board: &str) -> Result<Option<Disk>> {
    let entries = devices
        .as_array()
        .ok_or_else(|| Error::T2("invalid Target Disk Mode registry".into()))?;
    let mut candidates = entries.iter().filter(|v| number(v, "ApECID") == Some(ecid));
    let Some(device) = candidates.next() else {
        return Ok(None);
    };
    check(
        candidates.next().is_none(),
        "multiple Target Disk Mode devices with the requested ECID",
    )?;
    check(
        number(device, "ApChipID") == Some(0x8012)
            && number(device, "ApBoardID") == Some(bdid.into())
            && field(device, "HardwareModel")?.eq_ignore_ascii_case(board),
        "the T2 board changed",
    )?;
    // The driver publishes the device before it finishes unlocking the disk.
    if !flag(device, "AppleTDMLocked", false) {
        return Ok(None);
    }
    let mut media = Vec::new();
    whole_media(device, &mut media);
    if media.is_empty() {
        return Ok(None);
    }
    let [m] = media.as_slice() else {
        return Err(Error::T2("ambiguous whole disk in Target Disk Mode".into()));
    };
    let Ok(name) = field(m, "BSD Name") else {
        return Ok(None);
    };
    check(
        is_disk(name) && flag(m, "Writable", true),
        "invalid or read-only Target Disk Mode media",
    )?;
    let registry =
        number(m, "IORegistryEntryID").ok_or_else(|| Error::T2("missing media identity".into()))?;
    let size = number(m, "Size").ok_or_else(|| Error::T2("missing disk size".into()))?;
    Ok(Some(Disk {
        ecid,
        bdid,
        board: board.into(),
        name: name.into(),
        registry,
        policy: number(device, "AppleSecureBootPolicy"),
        size,
    }))
}

fn is_disk(name: &str) -> bool {
    name.strip_prefix("disk")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

// ioreg writes zero bytes (exit 0) until the first TDM driver attaches.
pub(super) fn registry() -> Result<Value> {
    let raw = run(IOREG, &["-a", "-r", "-c", "AppleTDMType00", "-l", "-w0"])?;
    if raw.is_empty() {
        return Ok(Value::Array(Vec::new()));
    }
    Value::from_reader(std::io::Cursor::new(raw))
        .map_err(|e| Error::T2(format!("invalid Target Disk Mode registry: {e}")))
}

fn lookup(ecid: u64, bdid: u8, board: &str) -> Result<Option<Disk>> {
    matches(&registry()?, ecid, bdid, board)
}

impl Disk {
    pub(super) fn wait(ecid: u64, bdid: u8, board: &str) -> Result<Self> {
        let start = Instant::now();
        loop {
            if let Some(disk) = lookup(ecid, bdid, board)? {
                return Ok(disk);
            }
            check(
                start.elapsed() < Duration::from_secs(180),
                "bridgeOS finished but the selected T2 did not expose an unlocked disk",
            )?;
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    pub(super) fn recheck(&self) -> Result<Value> {
        let v = info(&self.name)?;
        check(
            field(&v, "DeviceIdentifier")? == self.name
                && flag(&v, "WholeDisk", true)
                && flag(&v, "Internal", false)
                && flag(&v, "WritableMedia", true)
                && matches!(field(&v, "BusProtocol")?, "USB" | "Thunderbolt")
                && field(&v, "MediaName")? == "Target Disk Mode"
                && number(&v, "Size") == Some(self.size)
                && lookup(self.ecid, self.bdid, &self.board)?.as_ref() == Some(self),
            "Target Disk Mode disk changed or disconnected",
        )?;
        Ok(v)
    }

    fn layout(&self) -> Result<Value> {
        let v = disk(&["list", "-plist", &self.name])?;
        let layout = only(&v, "AllDisksAndPartitions")?;
        check(
            field(layout, "DeviceIdentifier")? == self.name,
            "unexpected partition map",
        )?;
        Ok(layout.clone())
    }

    pub(super) fn partition(&self, temp: &Path) -> Result<String> {
        let label = format!("RestoreKit-{}", temp.file_name().unwrap().to_string_lossy());
        let layout = self.layout()?;
        let v = self.recheck()?;
        check(
            blank(&v, &layout),
            "the selected T2 disk is not blank, refusing to partition it",
        )?;
        run(
            DISK,
            &["partitionDisk", &self.name, "GPT", "APFS", &label, "R"],
        )?;
        Ok(label)
    }

    fn container(&self) -> Result<Value> {
        self.recheck()?;
        let layout = self.layout()?;
        let [efi, store] = array(&layout, "Partitions")? else {
            return Err(Error::T2("unexpected partition count".into()));
        };
        check(
            field(efi, "Content")? == "EFI" && field(store, "Content")? == "Apple_APFS",
            "unexpected EFI/APFS layout",
        )?;
        let node = field(store, "DeviceIdentifier")?;
        let c = super::media::container(node)?;
        check(
            field(only(&c, "PhysicalStores")?, "DiskUUID")? == field(store, "DiskUUID")?,
            "APFS physical store changed",
        )?;
        Ok(c)
    }

    pub(super) fn empty_volume(&self, label: &str) -> Result<String> {
        let c = self.container()?;
        let v = only(&c, "Volumes")?;
        let path = format!("/Volumes/{label}");
        check(
            field(v, "Name")? == label
                && array(v, "Roles")?.is_empty()
                && number(v, "CapacityInUse").is_some_and(|n| n < 100_000_000)
                && !Path::new(&path).is_symlink(),
            "unexpected APFS target",
        )?;
        let mount = info(&path)?;
        check(
            field(&mount, "DeviceIdentifier")? == field(v, "DeviceIdentifier")?
                && flag(&mount, "Internal", false)
                && field(&mount, "MountPoint")? == path
                && field(&mount, "APFSContainerReference")? == field(&c, "ContainerReference")?,
            "APFS target mount changed",
        )?;
        for entry in fs::read_dir(&path)? {
            check(
                entry?.file_name().as_encoded_bytes().starts_with(b"."),
                "unexpected files on the target",
            )?;
        }
        self.recheck()?;
        Ok(path)
    }

    pub(super) fn volumes(&self) -> Result<Volumes> {
        Volumes::open(&self.container()?, false)
    }

    pub(super) fn eject(&self) -> Result<()> {
        super::retry_unmount(|| {
            self.recheck()?;
            run(DISK, &["unmountDisk", &self.name])?;
            Ok(())
        })?;
        self.recheck()?;
        run(DISK, &["eject", &self.name])?;
        Ok(())
    }
}

fn blank(info: &Value, layout: &Value) -> bool {
    get(layout, "Partitions").is_none_or(|v| v.as_array().is_some_and(Vec::is_empty))
        && ["VolumeName", "Content", "MountPoint"]
            .iter()
            .all(|k| get(info, k).is_none_or(|v| v.as_string() == Some("")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn sample(ecid: u64, disk: &str, registry: u64) -> Value {
        plist::to_value(&json!({
            "ApECID":ecid,"ApBoardID":12,"ApChipID":0x8012,"HardwareModel":"j132ap","AppleTDMLocked":false,
            "IORegistryEntryChildren":[{"IORegistryEntryChildren":[{"IOObjectClass":"IOMedia","Whole":true,"Writable":true,
                "BSD Name":disk,"Size":500277792768u64,"IORegistryEntryID":registry}]}]
        })).unwrap()
    }
    #[test]
    fn disk_follows_the_ecid_and_registry_entry_across_concurrent_jobs() {
        let a = sample(1, "disk8", 101);
        let b = sample(2, "disk9", 102);
        let devices = Value::Array(vec![b.clone(), a.clone()]);
        let select = |v: &Value| matches(v, 2, 12, "J132AP");
        let original = select(&devices).unwrap().unwrap();
        assert_eq!(original.name, "disk9");
        assert_eq!(select(&Value::Array(vec![a])).unwrap(), None);
        assert_ne!(
            select(&Value::Array(vec![sample(2, "disk9", 103)])).unwrap(),
            Some(original)
        );
        assert!(select(&Value::Array(vec![b.clone(), b])).is_err());
        assert!(matches(&devices, 2, 13, "J132AP").is_err());
        assert!(matches(&devices, 2, 12, "j680ap").is_err());
    }
    #[test]
    fn never_select_a_slice_locked_or_ambiguous_disk() {
        let mut v = sample(1, "disk3", 101);
        v.as_dictionary_mut()
            .unwrap()
            .insert("AppleTDMLocked".into(), true.into());
        let mut ambiguous = sample(1, "disk4", 102);
        let child = array(&ambiguous, "IORegistryEntryChildren").unwrap()[0].clone();
        ambiguous.as_dictionary_mut().unwrap().insert(
            "IORegistryEntryChildren".into(),
            Value::Array(vec![child.clone(), child]),
        );
        assert_eq!(
            matches(&Value::Array(vec![v]), 1, 12, "j132ap").unwrap(),
            None
        );
        for invalid in [ambiguous, sample(1, "disk0s1", 103), sample(1, "disk", 104)] {
            assert!(matches(&Value::Array(vec![invalid]), 1, 12, "j132ap").is_err());
        }
    }
    #[test]
    fn require_blank_media_and_an_empty_partition_map() {
        let empty = Value::Dictionary(Default::default());
        assert!(blank(&empty, &empty));
        for key in ["Content", "VolumeName", "MountPoint"] {
            let mut volume = empty.clone();
            volume
                .as_dictionary_mut()
                .unwrap()
                .insert(key.into(), "occupied".into());
            assert!(!blank(&volume, &empty));
        }
        let map = plist::to_value(&json!({"Partitions":[{"Content":"Apple_APFS"}]})).unwrap();
        assert!(!blank(&empty, &map));
    }
}
