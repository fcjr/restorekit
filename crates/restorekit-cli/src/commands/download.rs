use std::path::PathBuf;

use indicatif::ProgressBar;
use restorekit::progress::Event;
use restorekit::{firmware, Device, Error, Result};

use super::render;

/// Resolve and download firmware. With no `identifier`, detects the device (one
/// ready to restore, else a running iPhone or iPad) and resolves firmware for
/// it automatically.
pub fn run(
    identifier: Option<String>,
    os_version: Option<String>,
    ecid: Option<u64>,
    cache_dir: Option<PathBuf>,
    json: bool,
) -> Result<()> {
    let identifier = match identifier {
        Some(id) => id,
        None => {
            let device = super::dfu::select_device(ecid, json)?;
            let id = firmware_identifier(&device)?.to_owned();
            if !json {
                println!(
                    "Detected {} in {} mode.",
                    device.display_name(),
                    device.mode_label()
                );
            }
            id
        }
    };

    if !json {
        println!("Resolving firmware for {identifier}...");
    }
    let fw = firmware::resolve(&identifier, os_version.as_deref())?;

    if json {
        render::emit_json(&Event::FirmwareResolved {
            identifier: fw.identifier.clone(),
            version: fw.version.clone(),
            build: fw.build.clone(),
            size: fw.size,
            url: fw.url.clone(),
        });
    } else {
        println!(
            "  {} {} (build {}), {:.1} GB",
            fw.os_name(),
            fw.version,
            fw.build,
            fw.size as f64 / 1e9
        );
    }

    let cache = match cache_dir {
        Some(d) => d,
        None => firmware::default_cache_dir()?,
    };

    let bar = ProgressBar::hidden();
    let path = firmware::download(&cache, &fw, &mut |event| {
        render::download(&bar, event, json)
    })?;
    bar.finish_and_clear();

    if !json {
        println!("Firmware ready: {}", path.display());
    }
    Ok(())
}

/// The firmware mapping for an enumerated device, when the user hasn't supplied one.
pub(super) fn firmware_identifier(device: &Device) -> Result<&str> {
    device.identifier().ok_or_else(|| match &device.identity {
        Some(i) => Error::UnknownModel {
            cpid: i.cpid,
            bdid: i.bdid,
        },
        None => Error::FirmwareResolution("device model unavailable; pass --identifier".into()),
    })
}
