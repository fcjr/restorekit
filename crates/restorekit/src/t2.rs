//! Erase a T2 Mac and install a prepared macOS volume group through Target Disk Mode.
//!
//! The firmware restore runs on the selected DFU device. Only a blank disk exposed by
//! that same ECID may be partitioned. The host needs macOS, root access and a trusted
//! image. ASR copies the Data volume too, including accounts and files.

use crate::{progress::ProgressFn, Error, Obliteration, Result};
use serde::Serialize;
use std::path::Path;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub(crate) use macos::ensure_disks_free;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    InspectingImage,
    RestoringFirmware,
    WaitingForDisk,
    PreparingDisk,
    Replicating,
    Verifying,
    Ejecting,
    ReadyToBoot,
    BootRequested,
}

/// A restart request does not confirm that macOS booted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Boot {
    Manual,
    Requested,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Image {
    pub build: String,
    pub snapshot: String,
}

#[derive(Debug)]
pub struct Outcome {
    pub wipe: Obliteration,
    pub image: Image,
    pub boot: Boot,
    /// ASR exited 1 while embedding the EFI driver after both replications.
    /// The independent destination checks still had to pass.
    pub efi_driver_warning: bool,
}

/// Resolved firmware and macOS inputs for one device in DFU.
pub struct Request<'a> {
    pub ecid: u64,
    pub ipsw: &'a Path,
    pub image: &'a Path,
    pub cache_dir: Option<&'a Path>,
    pub verbose: bool,
}

/// Check the host before a frontend changes the target's boot mode.
pub fn preflight() -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        macos::preflight()
    }
    #[cfg(not(target_os = "macos"))]
    Err(Error::T2RequiresMacOS)
}

/// Inspect the prepared image without selecting or changing any target.
pub fn inspect_image(image: &Path) -> Result<Image> {
    #[cfg(target_os = "macos")]
    {
        macos::inspect(image)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = image;
        Err(Error::T2RequiresMacOS)
    }
}

/// Erase and deploy. After verification and eject, request a restart if
/// the Mac is still on an identifiable control path. For [`Boot::Manual`],
/// the caller can restart the Mac itself or ask the operator to do so.
pub fn restore(request: Request<'_>, progress: ProgressFn) -> Result<Outcome> {
    if request.ecid == 0 {
        return Err(Error::MissingEcid);
    }
    preflight()?;
    #[cfg(target_os = "macos")]
    {
        macos::deploy(request, progress)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = progress;
        Err(Error::T2RequiresMacOS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refuses_an_unspecified_device_before_any_operation() {
        let req = Request {
            ecid: 0,
            ipsw: Path::new("firmware"),
            image: Path::new("image"),
            cache_dir: None,
            verbose: false,
        };
        assert!(matches!(
            restore(req, &mut |_| panic!("started")),
            Err(Error::MissingEcid)
        ));
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn unsupported_hosts_stop_before_dfu() {
        assert!(matches!(preflight(), Err(Error::T2RequiresMacOS)));
    }
}
