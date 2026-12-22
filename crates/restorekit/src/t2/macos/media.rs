use super::{
    array, check, disk, field, flag, info, only, plist, run, Error, Image, Result, Value, BLESS,
    DISK, HDI, MOUNT, OPENSSL, SEAL,
};
use std::{
    ffi::{CString, OsStr},
    fs,
    path::{Path, PathBuf},
};
use tempfile::TempDir;

fn text(p: &Path) -> Result<&str> {
    p.to_str()
        .ok_or_else(|| Error::T2("non-UTF-8 mount path".into()))
}

fn unique<'a>(mut matches: impl Iterator<Item = &'a Value>, what: &str) -> Result<&'a Value> {
    let item = matches
        .next()
        .ok_or_else(|| Error::T2(format!("missing {what}")))?;
    check(matches.next().is_none(), &format!("ambiguous {what}"))?;
    Ok(item)
}

pub(super) fn container(store: &str) -> Result<Value> {
    let list = disk(&["apfs", "list", "-plist"])?;
    let c = unique(
        array(&list, "Containers")?
            .iter()
            .filter(|c| field(c, "DesignatedPhysicalStore").ok() == Some(store)),
        "APFS container",
    )?;
    check(
        field(only(c, "PhysicalStores")?, "DeviceIdentifier")? == store,
        "unexpected APFS physical store",
    )?;
    Ok(c.clone())
}

// A unique shadow isolates ASR's source-side writes. Only eject an attachment
// whose image *and shadow* still belong to this invocation.
struct Attachment {
    image: PathBuf,
    shadow: PathBuf,
    attached: bool,
    temp: TempDir,
}
impl Attachment {
    fn entities(&self) -> Result<Vec<Value>> {
        let list = plist(HDI, &["info", "-plist"])?;
        let image = unique(
            array(&list, "images")?.iter().filter(|a| {
                field(a, "image-path").is_ok_and(|p| Path::new(p) == self.image)
                    && field(a, "shadow-path").is_ok_and(|p| Path::new(p) == self.shadow)
            }),
            "private image attachment",
        )?;
        Ok(array(image, "system-entities")?.to_vec())
    }

    fn detach(&mut self) -> Result<()> {
        if !self.attached {
            return Ok(());
        }
        super::retry_unmount(|| {
            let entries = self.entities()?;
            // hdiutil info lists the backing disk first, even for a
            // rejected image without a GUID partition table.
            let whole = entries
                .first()
                .ok_or_else(|| Error::T2("missing image disk".into()))?;
            let node = field(whole, "dev-entry")?;
            let v = info(node)?;
            check(
                flag(&v, "WholeDisk", true)
                    && field(&v, "BusProtocol")? == "Disk Image"
                    && field(&v, "VirtualOrPhysical")? == "Virtual",
                "image disk changed",
            )?;
            run(DISK, &["eject", node])?;
            self.attached = false;
            Ok(())
        })
    }
}
impl Drop for Attachment {
    fn drop(&mut self) {
        if self.detach().is_err() {
            // Never unlink a live backing file if another process holds the mount.
            self.temp.disable_cleanup(true);
        }
    }
}

pub(super) struct Source {
    attachment: Attachment,
    pub(super) volumes: Volumes,
}

impl Source {
    pub(super) fn temp(&self) -> &Path {
        self.attachment.temp.path()
    }
    pub(super) fn attach(image: &Path) -> Result<Self> {
        let image = image.canonicalize()?;
        let temp = tempfile::tempdir()?;
        let shadow = temp.path().canonicalize()?.join("asr.shadow");
        let entries = plist(
            HDI,
            &[
                OsStr::new("attach"),
                "-plist".as_ref(),
                "-nomount".as_ref(),
                "-shadow".as_ref(),
                shadow.as_os_str(),
                image.as_os_str(),
            ],
        )?;
        let attachment = Attachment {
            image,
            shadow,
            attached: true,
            temp,
        };
        let store = unique(
            array(&entries, "system-entities")?
                .iter()
                .filter(|e| field(e, "content-hint").ok() == Some("Apple_APFS")),
            "APFS image partition",
        )?;
        let node = field(store, "dev-entry")?
            .strip_prefix("/dev/")
            .ok_or_else(|| Error::T2("invalid source device".into()))?;
        let c = container(node)?;
        let volumes = Volumes::open(&c, true)?;
        let source = Self {
            attachment,
            volumes,
        };
        source.validate()?;
        Ok(source)
    }

    pub(super) fn validate(&self) -> Result<()> {
        let entries = self.attachment.entities()?;
        for node in [&self.volumes.system, &self.volumes.data] {
            let dev = format!("/dev/{node}");
            check(
                entries
                    .iter()
                    .any(|e| field(e, "dev-entry").ok() == Some(&dev)),
                "source image detached",
            )?;
            let v = info(node)?;
            check(
                field(&v, "BusProtocol")? == "Disk Image"
                    && flag(&v, "WritableMedia", true)
                    && field(&v, "APFSVolumeGroupID")? == self.volumes.group,
                "source volume group changed",
            )?;
        }
        Ok(())
    }
    pub(super) fn detach(mut self) -> Result<()> {
        self.attachment.detach()
    }
}

pub(super) struct Volumes {
    group: String,
    pub(super) system: String,
    data: String,
    preboot: PathBuf,
    recovery: PathBuf,
    system_mount: PathBuf,
}

fn mount(node: &str, container: &str, group: Option<&str>, writable: bool) -> Result<PathBuf> {
    let mut v = info(node)?;
    check(
        field(&v, "APFSContainerReference")? == container && flag(&v, "Internal", false),
        "unexpected APFS volume",
    )?;
    if field(&v, "MountPoint").unwrap_or_default().is_empty() {
        if writable {
            // ASR needs a temporary snapshot of Data for its second pass.
            // Its writes go to this invocation's shadow, never the original image.
            run(DISK, &["mount", "nobrowse", node])?;
        } else {
            run(DISK, &["mount", "readOnly", "nobrowse", node])?;
        }
        v = info(node)?;
    }
    check(
        !writable || flag(&v, "WritableVolume", true),
        "ASR needs writable Data in the source image shadow",
    )?;
    let path = Path::new(field(&v, "MountPoint")?);
    check(
        path.parent() == Some(Path::new("/Volumes")) && !path.is_symlink(),
        "unexpected mount point",
    )?;
    let mounted = info(text(path)?)?;
    check(
        field(&mounted, "DeviceIdentifier")? == node
            && field(&mounted, "APFSContainerReference")? == container,
        "unexpected mounted APFS device",
    )?;
    if let Some(expected) = group {
        check(
            field(&mounted, "APFSVolumeGroupID")? == expected,
            "wrong volume group",
        )?;
    }
    Ok(path.into())
}

impl Volumes {
    pub(super) fn open(c: &Value, source: bool) -> Result<Self> {
        let reference = field(c, "ContainerReference")?;
        let role = |name: &str| -> Result<String> {
            let v = unique(
                array(c, "Volumes")?.iter().filter(|v| {
                    array(v, "Roles").is_ok_and(|r| r.iter().any(|x| x.as_string() == Some(name)))
                }),
                name,
            )?;
            let node = field(v, "DeviceIdentifier")?;
            check(
                !flag(v, "Locked", true) && !flag(v, "FileVault", true),
                "encrypted or locked volume",
            )?;
            Ok(node.into())
        };
        let system = role("System")?;
        let data = role("Data")?;
        // Two shadows of one image have the same UUIDs. listVolumeGroups
        // can report the first attachment's members for both. Resolve each
        // member from its physical store and verify the actual mounted device.
        let system_info = info(&system)?;
        let group = field(&system_info, "APFSVolumeGroupID")?;
        check(
            group.len() == 36 && group.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-'),
            "invalid group UUID",
        )?;
        mount(&data, reference, Some(group), source)?;
        Ok(Self {
            group: group.into(),
            system_mount: mount(&system, reference, Some(group), false)?,
            preboot: mount(&role("Preboot")?, reference, None, false)?,
            recovery: mount(&role("Recovery")?, reference, None, false)?,
            system,
            data,
        })
    }

    fn boot(&self) -> PathBuf {
        self.preboot
            .join(&self.group)
            .join("System/Library/CoreServices")
    }

    pub(super) fn check_board(&self, board: &str) -> Result<()> {
        check(
            self.boot().join(format!("boot.efi.{board}.im4m")).is_file(),
            "image lacks boot resources for this T2 board",
        )
    }

    pub(super) fn inspect(&self, temp: &Path, target: Option<(&str, u64)>) -> Result<Image> {
        check(
            self.boot().join("boot.efi").is_file()
                && self
                    .recovery
                    .join(&self.group)
                    .join("BaseSystem.dmg")
                    .metadata()?
                    .len()
                    > 1_000_000_000,
            "missing boot or Recovery assets",
        )?;
        let snapshots = disk(&["apfs", "listSnapshots", "-plist", &self.system])?;
        let snap = only(&snapshots, "Snapshots")?;
        let name = field(snap, "SnapshotName")?;
        let snapshot = field(snap, "SnapshotUUID")?.to_string();
        let dir = temp.canonicalize()?.join("snapshot");
        fs::create_dir(&dir)?;
        let mountpoint = text(&dir)?;
        run(
            MOUNT,
            &[
                "-o",
                "rdonly,nobrowse",
                "-s",
                name,
                text(&self.system_mount)?,
                mountpoint,
            ],
        )?;
        let result = read_snapshot(&dir);
        run(DISK, &["unmount", mountpoint])?;
        fs::remove_dir(&dir)?;
        let build = result?;
        if let Some((board, ecid)) = target {
            let bless = run(BLESS, &["--info", text(&self.system_mount)?])?;
            let bless = String::from_utf8_lossy(&bless);
            check(
                bless.contains(&snapshot)
                    && bless.contains(&format!(
                        "{}/System/Library/CoreServices/boot.efi",
                        self.group
                    )),
                "unexpected blessed snapshot or boot path",
            )?;
            self.verify_personalization(board, ecid)?;
        } else {
            run(SEAL, &["-s", name, &format!("/dev/{}", self.system)])?;
        }
        Ok(Image { build, snapshot })
    }

    fn verify_personalization(&self, board: &str, ecid: u64) -> Result<()> {
        let manifest = self.boot().join(format!("boot.efi.{board}.{ecid:X}.im4m"));
        check(
            manifest.is_file() && !manifest.is_symlink(),
            "missing destination-specific boot manifest",
        )?;
        let der = run(
            OPENSSL,
            &["asn1parse", "-inform", "DER", "-in", text(&manifest)?],
        )?;
        check(
            manifest_ecid(&String::from_utf8_lossy(&der)) == Some(ecid),
            "boot manifest does not identify the selected ECID",
        )?;
        let path = |p: &Path| {
            CString::new(p.as_os_str().as_encoded_bytes())
                .map_err(|_| Error::T2("invalid volume path".into()))
        };
        let system = path(&self.system_mount)?;
        let preboot = path(&self.preboot)?;
        check(
            restorekit_sys::volume_personalized(Some((&system, &preboot))) == Some(true),
            "macOS did not confirm destination personalization",
        )
    }
}

fn manifest_ecid(asn1: &str) -> Option<u64> {
    let mut result = None;
    let mut lines = asn1.lines();
    while let Some(line) = lines.next() {
        if line.trim_end().ends_with(":ECID") {
            let int = lines.next()?;
            if result.is_some() || !int.contains("INTEGER") {
                return None;
            }
            result = Some(u64::from_str_radix(int.rsplit_once(':')?.1.trim(), 16).ok()?);
        }
    }
    result
}

fn read_snapshot(dir: &Path) -> Result<String> {
    let mounts = run("/sbin/mount", &[] as &[&str])?;
    let prefix = format!(" on {} (", dir.display());
    check(
        String::from_utf8_lossy(&mounts).lines().any(|line| {
            line.contains(&prefix) && line.contains(", sealed,") && line.contains(", read-only,")
        }),
        "expected a sealed, read-only snapshot",
    )?;
    let version = Value::from_file(dir.join("System/Library/CoreServices/SystemVersion.plist"))
        .map_err(|e| Error::T2(format!("invalid macOS version: {e}")))?;
    Ok(field(&version, "ProductBuildVersion")?.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn read_the_single_der_identity_not_a_hex_substring() {
        let field = "prim: IA5STRING :ECID\nprim: INTEGER :001A";
        assert_eq!(manifest_ecid(field), Some(26));
        assert_eq!(manifest_ecid(&format!("{field}\n{field}")), None);
        assert_eq!(
            manifest_ecid("prim: IA5STRING :ECID\nprim: OCTET STRING :1A"),
            None
        );
        assert_eq!(manifest_ecid("prim: INTEGER :1A"), None);
    }
}
