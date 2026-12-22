//! Restore Macs, iPhones and iPads over USB — the engine behind the
//! `restorekit` CLI, usable directly from Rust (e.g. to build a GUI).
//!
//! The workflow has four stages, each a module:
//!
//! - [`device`] — the [`device::Device`] primitive: every connected Apple USB
//!   device with its [`device::UsbMode`] and identity (chip/board/ECID/model).
//!   Enumerate with [`device::list`], select with [`device::find`] /
//!   [`device::wait`] and a [`device::Target`], and fill in booted Macs' ECIDs
//!   with [`device::identify`].
//! - [`dfu`] — put a cabled target into DFU mode with the USB-PD trigger
//!   ([`dfu::vdm`], Apple Silicon macOS hosts only), and catch the Mac a trigger
//!   just put *into* DFU with [`dfu::watch`] (subscribe before triggering).
//!   [`recovery`] takes a running iPhone or iPad into recovery mode instead.
//! - [`firmware`] — resolve the correct IPSW for a model, download it resumably,
//!   verify its checksum, and cache it.
//! - [`t2`] — deploy a prepared macOS image after a T2 erase on macOS hosts.
//! - [`restore`] — restore or revive the device via the statically-linked
//!   `idevicerestore` engine, from DFU or recovery mode.
//!
//! # Design
//!
//! The library never writes to stdout/stderr and never prompts. Every
//! long-running call takes a `&mut dyn FnMut(`[`Event`]`)` progress callback, so
//! a CLI can draw progress bars, a GUI can update a view, and tests can assert on
//! the event stream — all from the same code. Every fallible call returns
//! [`Result`], a [`std::result::Result`] over [`Error`].
//!
//! # Example
//!
//! Detect a Mac in DFU mode, download the right firmware, and restore it:
//!
//! ```no_run
//! use std::time::Duration;
//! use restorekit::{device, firmware, restore, Event, Mode, PostRestoreAction, Result};
//!
//! fn main() -> Result<()> {
//!     // Pick a target: the sole Mac in DFU mode (Target::Ecid picks one of
//!     // several; device::list shows everything connected, in any mode — put a
//!     // cabled target into DFU first with dfu::vdm::enter_dfu).
//!     let dev = device::find(device::Target::One)?;
//!
//!     let identifier = dev.identifier().expect("known model");
//!     let ecid = dev.ecid.expect("DFU devices always carry an ECID");
//!
//!     // Resolve and download the latest signed firmware into the cache.
//!     let fw = firmware::resolve(identifier, None)?;
//!     let cache = firmware::default_cache_dir()?;
//!     let ipsw = firmware::download(&cache, &fw, &mut |event| {
//!         if let Event::DownloadProgress { received, total } = event {
//!             eprintln!("{received}/{total}");
//!         }
//!     })?;
//!
//!     // Erase-restore the device, printing each step.
//!     restore::restore(
//!         &ipsw,
//!         ecid,
//!         Some(&cache),
//!         Mode::Erase,
//!         PostRestoreAction::Reboot,
//!         false,
//!         &mut |event| {
//!             if let Event::RestoreStep { name, progress, .. } = event {
//!                 eprintln!("{name}: {:.0}%", progress * 100.0);
//!             }
//!         },
//!     )?;
//!     Ok(())
//! }
//! ```

pub mod device;
pub mod dfu;
pub mod dongle;
#[cfg(target_os = "windows")]
pub mod driver;
pub mod error;
pub mod firmware;
#[cfg(feature = "history")]
pub mod history;
#[doc(hidden)]
pub mod kis;
mod lock;
pub mod progress;
pub mod recovery;
pub mod restore;
pub mod t2;
mod usb3_peer;
#[cfg(any(target_os = "linux", target_os = "windows"))]
pub mod usbmuxd;
mod wch_isp;

pub use device::{Device, Port, Target, UsbMode};
pub use dfu::{
    host_can_trigger_dfu, manual_dfu_instructions, trigger_dfu, DfuOutcome, DfuTarget, DfuVia,
    HostPortInfo, SerialConsole,
};
pub use dongle::{Connection, Dongle, DongleHandle, DongleStatus, DongleTarget, PdState};
pub use error::{Error, Result};
pub use firmware::Firmware;
pub use progress::Event;
pub use restore::{DeviceStatus, Mode, Obliteration, PostRestoreAction};

/// Re-exported for [`device::from_usb`] and [`device::forget_absent`], which
/// take its types.
pub use nusb;

/// A shared embedded usbmuxd the parent process holds while it spawns per-device
/// restore workers. Child `restore` processes detect it (via the
/// `RESTOREKIT_SHARED_USBMUXD` env var, inherited from the parent) and reuse it
/// rather than each starting their own conflicting instance.
///
/// On Windows it also binds WinUSB to each Mac in restore mode, once for all
/// of those restores. A process that serves usbmuxd itself and sets
/// `RESTOREKIT_SHARED_USBMUXD` for its restores does the same with
/// `driver::spawn_restore_mode_watcher`.
///
/// A no-op on macOS, where the system usbmuxd is always available, on
/// Windows when Apple's own usbmuxd already serves the port, and on Linux
/// when the system usbmuxd runs. One from [`serve_usbmuxd`] always serves.
pub struct SharedUsbmuxd {
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    _guard: Option<usbmuxd::UsbmuxdGuard>,
}

impl Drop for SharedUsbmuxd {
    fn drop(&mut self) {
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        if self._guard.is_some() {
            unsafe { std::env::remove_var("RESTOREKIT_SHARED_USBMUXD") };
        }
    }
}

/// Start a [`SharedUsbmuxd`] the parent holds for the lifetime of its restore
/// jobs. Enables true process-per-device parallelism (see [`SharedUsbmuxd`]).
pub fn start_shared_usbmuxd(progress: progress::ProgressFn) -> Result<SharedUsbmuxd> {
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    {
        // Settle who serves the port before the watcher's UAC prompt. With
        // Apple's usbmuxd there, each restore uses it directly.
        #[cfg(target_os = "windows")]
        if restore::windows_mux_check()? {
            return Ok(SharedUsbmuxd { _guard: None });
        }
        // With the system usbmuxd there, each restore uses it directly.
        #[cfg(target_os = "linux")]
        if usbmuxd::system_running() {
            return Ok(SharedUsbmuxd { _guard: None });
        }
        let guard = usbmuxd::UsbmuxdGuard::start(progress)?;
        unsafe { std::env::set_var("RESTOREKIT_SHARED_USBMUXD", std::process::id().to_string()) };
        Ok(SharedUsbmuxd {
            _guard: Some(guard),
        })
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        let _ = progress;
        Ok(SharedUsbmuxd {})
    }
}

/// Serve usbmuxd for the devices `eligible` admits until the
/// [`SharedUsbmuxd`] drops, as a standalone usbmuxd does: the running iPhones
/// and iPads among them are switched to their highest mux configuration when
/// they appear. The server never opens any other device, so a system usbmuxd
/// can serve those, and it serves even while one runs.
///
/// `eligible` is asked once per device, when it appears, on the server's
/// thread. A device it turns down is left alone until it's unplugged. Restore
/// workers this process spawns use the server, and so do this process's
/// [`recovery`] calls and restores. The server stops, and its filter with it,
/// once the [`SharedUsbmuxd`] and every restore in this process using it are
/// done; then it can serve again.
///
/// Fails while this process already runs an embedded usbmuxd, such as a
/// restore's or one from [`start_shared_usbmuxd`]: it may have opened any
/// device. This sets the process environment, so call it before starting
/// other threads.
#[cfg(target_os = "linux")]
pub fn serve_usbmuxd(
    eligible: impl Fn(&nusb::DeviceInfo) -> bool + Send + Sync + 'static,
) -> Result<SharedUsbmuxd> {
    let guard = usbmuxd::UsbmuxdGuard::serve(std::sync::Arc::new(eligible))?;
    unsafe { std::env::set_var("RESTOREKIT_SHARED_USBMUXD", std::process::id().to_string()) };
    Ok(SharedUsbmuxd {
        _guard: Some(guard),
    })
}
