use std::ffi::{c_void, CStr, CString};
use std::path::Path;
use std::sync::{Arc, Mutex};

use restorekit_sys as sys;

use crate::error::{Error, Result};
use crate::progress::{Event, ProgressFn};

/// How to restore the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Full restore, erasing all data (`FLAG_ERASE`).
    Erase,
    /// Update-style restore that preserves user data ("revive").
    Revive,
    /// Destroy the encryption (media) key and stop — the effaceable wipe runs
    /// but the OS is not reinstalled, leaving the Mac wiped and OS-less. Fast
    /// key destruction for decommissioning; requires a later restore to be
    /// usable again (`FLAG_ERASE | FLAG_OBLITERATE_ONLY`).
    Obliterate,
}

/// Outcome of the encryption-key obliteration check for an erase restore.
///
/// On Apple Silicon and T2 the media key that encrypts all user data lives in
/// effaceable storage managed by the SEP; an erase restore reformats that
/// region, destroying the key and cryptographically shredding the old data. The
/// key itself is never readable, so the strongest signal available is the
/// device's own report in the restore log — we scan for it and classify here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Obliteration {
    /// Revive restore — no erase requested, so nothing is obliterated.
    NotApplicable,
    /// The device reported the effaceable storage was formatted (media key
    /// destroyed). `evidence` is the log line that confirmed it.
    Confirmed { evidence: String },
    /// The device reported the effaceable format failed. `evidence` is the log
    /// line. The old key may still be present — treat the wipe as unproven.
    Failed { evidence: String },
    /// The erase restore itself succeeded but no obliteration signal appeared in
    /// the device log. The signal may simply not cross to the host on this
    /// model/OS; re-run with `--verbose` to inspect the full device log.
    Unconfirmed,
}

impl Obliteration {
    /// Machine-readable status tag (matches [`Event::Obliteration`]).
    pub fn status(&self) -> &'static str {
        match self {
            Obliteration::NotApplicable => "not_applicable",
            Obliteration::Confirmed { .. } => "confirmed",
            Obliteration::Failed { .. } => "failed",
            Obliteration::Unconfirmed => "unconfirmed",
        }
    }

    /// The device log line that produced this verdict, if any.
    pub fn evidence(&self) -> Option<&str> {
        match self {
            Obliteration::Confirmed { evidence } | Obliteration::Failed { evidence } => {
                Some(evidence)
            }
            _ => None,
        }
    }
}

/// The final status the restore OS sends. 0 means the restore finished.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceStatus(pub u64);

impl DeviceStatus {
    /// idevicerestore's name for the failure, where it has one.
    pub fn name(self) -> Option<&'static str> {
        Some(match self.0 {
            u64::MAX => "Verification Error",
            6 => "Disk Failure",
            14 => "Fail",
            27 => "Failed to mount filesystems",
            50 | 51 => "Failed to load SEP Firmware",
            53 => "Failed to recover FDR data",
            1015 => "X-Gold Baseband Update Failed",
            _ => return None,
        })
    }
}

impl std::fmt::Display for DeviceStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Apple's codes are signed: 0xFFFFFFFFFFFFFFFF is -1.
        let code = self.0 as i64;
        match self.name() {
            Some(name) => write!(f, "{name} ({code})"),
            None => write!(f, "status {code}"),
        }
    }
}

/// What the restore OS does once it has sent its final status.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PostRestoreAction {
    /// Start the restored system, as the restore OS does unless told
    /// otherwise.
    #[default]
    Reboot,
    /// Power off.
    Shutdown,
    /// Ask bridgeOS to start a T2 Mac in Target Disk Mode after an erase.
    /// Firmware completion doesn't establish that the disk has arrived.
    TargetDiskMode,
}

impl PostRestoreAction {
    /// Check support before a frontend changes the device's boot mode.
    pub fn check(self, mode: Mode, ecid: u64) -> Result<()> {
        self.flags(mode, ecid).map(|_| ())
    }

    fn flags(self, mode: Mode, ecid: u64) -> Result<i32> {
        if self == Self::TargetDiskMode {
            if mode != Mode::Erase {
                return Err(Error::TargetDiskModeRequiresT2);
            }
            if ecid == 0 {
                return Err(Error::MissingEcid);
            }
            return Ok(sys::FLAG_ERASE | sys::FLAG_T2_TARGET_DISK_MODE);
        }
        Ok(match mode {
            Mode::Erase => sys::FLAG_ERASE,
            Mode::Revive => 0,
            Mode::Obliterate => sys::FLAG_ERASE | sys::FLAG_OBLITERATE_ONLY,
        })
    }
}

/// Accumulates obliteration signals seen in the restore log stream. Failure
/// dominates success; the first line of each kind is kept as evidence.
#[derive(Default)]
struct ObliterationScan {
    confirmed: Option<String>,
    failed: Option<String>,
}

impl ObliterationScan {
    fn observe(&mut self, line: &str) {
        // idevicerestore delivers the entire previous restore log in one callback.
        // Only a standalone message can attest to the current wipe.
        if line.contains(['\r', '\n']) {
            return;
        }
        // Primary signal, verified on a real M1 (MacBookPro17,1) erase restore:
        // the device forwards its effaceable-media-key wipe to the host as a
        // restore checkpoint, e.g.
        //   Checkpoint completed id: 0x61F (format_effaceable_storage) result=0
        // `result=0` is success; any non-zero code is a failed wipe. The
        // "started" line has no `result=` and is ignored. This crosses the USB
        // link; `restored_update`'s on-device syslog string does not.
        if let Some(checkpoint) = line.strip_prefix("Checkpoint completed id: ") {
            if let Some(code) = checkpoint
                .split_once(" (format_effaceable_storage) result=")
                .and_then(|(_, result)| result.parse::<i64>().ok())
            {
                if code == 0 {
                    self.confirmed.get_or_insert_with(|| line.to_string());
                } else {
                    self.failed.get_or_insert_with(|| line.to_string());
                }
            }
            return;
        }
        // Fallback: `restored_update`'s textual report, in case some model/OS
        // surfaces it to the host instead of (or before) the checkpoint.
        const FAIL: &[&str] = &[
            "failed to format effaceable storage",
            "error formatting effaceable storage",
        ];
        const OK: &[&str] = &["effaceable storage formatted successfully"];
        let l = line.to_ascii_lowercase();
        if self.failed.is_none() && FAIL.iter().any(|m| l.contains(m)) {
            self.failed = Some(line.to_string());
        } else if self.confirmed.is_none() && OK.iter().any(|m| l.contains(m)) {
            self.confirmed = Some(line.to_string());
        }
    }

    fn result(&self) -> Obliteration {
        if let Some(e) = &self.failed {
            Obliteration::Failed {
                evidence: e.clone(),
            }
        } else if let Some(e) = &self.confirmed {
            Obliteration::Confirmed {
                evidence: e.clone(),
            }
        } else {
            Obliteration::Unconfirmed
        }
    }
}

/// The `RestoreStep` of the filesystem streaming to the device: progress 0
/// when the stream starts, 1 once the last chunk is out.
pub const FILESYSTEM_STREAM_STEP: u32 = sys::RESTORE_STEP_SEND_FS as u32;

/// Human name for an idevicerestore progress step.
fn step_name(step: i32) -> &'static str {
    match step {
        sys::RESTORE_STEP_DETECT => "detecting device",
        sys::RESTORE_STEP_PREPARE => "preparing",
        sys::RESTORE_STEP_UPLOAD_FS | sys::RESTORE_STEP_SEND_FS => "uploading filesystem",
        sys::RESTORE_STEP_VERIFY_FS => "verifying filesystem",
        sys::RESTORE_STEP_FLASH_FW => "flashing firmware",
        sys::RESTORE_STEP_FLASH_BB => "flashing baseband",
        sys::RESTORE_STEP_FUD => "flashing firmware updater",
        sys::RESTORE_STEP_UPLOAD_IMG => "uploading image",
        _ => "restoring",
    }
}

/// "Updating baseband" -> "updating baseband", leaving "NAND" or "SE" be.
fn lowercase_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => c.to_lowercase().chain(chars).collect(),
        None => String::new(),
    }
}

static RESTORE_LOCK: Mutex<()> = Mutex::new(());

/// The ECID using the native restore stack in this process.
static RESTORING: Mutex<Option<u64>> = Mutex::new(None);

fn restoring_lock(ecid: u64) -> String {
    format!("restore-{ecid:016x}")
}

/// Fail if another process on this host is restoring the device with this
/// ECID. A restore checks for itself when it starts; this is for a caller to
/// find out before it downloads firmware, or puts the device into DFU or
/// recovery mode, which would break the restore under way.
pub fn ensure_free(ecid: u64) -> Result<()> {
    let own = *RESTORING.lock().unwrap() == Some(ecid);
    if !own && crate::lock::held(&restoring_lock(ecid)).is_some() {
        return Err(Error::RestoreInProgress(ecid));
    }
    Ok(())
}

/// Marks the device with this ECID as under restore by this process until
/// dropped.
struct Restoring;

impl Restoring {
    fn begin(ecid: u64) -> Result<(Restoring, std::fs::File)> {
        match crate::lock::take(&restoring_lock(ecid))? {
            crate::lock::Lock::Taken(file) => {
                *RESTORING.lock().unwrap() = Some(ecid);
                Ok((Restoring, file))
            }
            crate::lock::Lock::Held(_) => Err(Error::RestoreInProgress(ecid)),
        }
    }
}

impl Drop for Restoring {
    fn drop(&mut self) {
        *RESTORING.lock().unwrap() = None;
    }
}

/// idevicerestore's restore path is stack-hungry (big local buffers, deep call
/// chains). That fits comfortably in the 8 MB main-thread stack on macOS/Linux
/// but overflows Windows' ~1 MB default, so we always run it on a thread with a
/// generous stack — and the same on every platform for consistency.
const RESTORE_STACK: usize = 64 * 1024 * 1024;

/// Bridges the C progress callback to a channel back to the caller's thread.
/// libidevicerestore runs on the restore worker thread; the caller's `progress`
/// closure (which may not be `Send`) stays on the calling thread.
unsafe extern "C" fn progress_trampoline(step: i32, step_progress: f64, userdata: *mut c_void) {
    if userdata.is_null() {
        return;
    }
    let tx = &*(userdata as *const std::sync::mpsc::Sender<Event>);
    if step >= sys::RESTORE_STEP_OPERATION {
        let code = (step - sys::RESTORE_STEP_OPERATION) as u32;
        let name = CStr::from_ptr(sys::restore_progress_string(code)).to_string_lossy();
        if name != "Unknown operation" {
            let _ = tx.send(Event::DeviceOperation {
                code,
                name: lowercase_first(&name),
            });
        }
        return;
    }
    let _ = tx.send(Event::RestoreStep {
        step: step.max(0) as u32,
        name: step_name(step).to_string(),
        progress: step_progress as f32,
    });
}

/// Total attempts for a restore that fails on a transient transport error (a
/// dropped USB write/read mid-transfer). Non-transport failures never retry.
/// A flaky USB-2 link can fully drop the device off the bus mid-ASR; each
/// attempt restarts from device detection, so allow a few of them.
pub(crate) const RESTORE_ATTEMPTS: u32 = 5;

/// Pause between attempts, giving the target time to settle back into a
/// re-detectable state (recovery/DFU) after a failed restore. A full mid-ASR
/// disconnect reboots the Mac, which then falls back to DFU; 5s was too short
/// for that cycle, leaving the retry to fail with "Unable to discover device
/// mode" before the device reappeared.
const RESTORE_RETRY_DELAY: std::time::Duration = std::time::Duration::from_secs(20);

/// The ASR filesystem push dropping mid-transfer (flaky USB) is transient, but
/// its signature gets buried: the device emits dozens of trailing errors (the
/// per-chunk send retries, then "Unable to discover device mode") that push
/// the real marker out of the short display tail. So [`failure_log_tail`]
/// carries the ASR-drop line into `log_tail` from the attempt's whole captured
/// log. These are specific to the transport push and never appear in a genuine
/// restore-operation failure, so they won't cause those to retry.
const TRANSPORT_MARKERS: &[&str] = &["Unable to send data to ASR", "Unable to send filesystem"];

/// A failed attempt's `log_tail`: its last error lines (`tail`), led by the
/// first ASR-drop line in its whole captured `log` when the tail no longer
/// shows one, so the failure can be classified from the error alone.
fn failure_log_tail(tail: String, log: &str) -> String {
    let shows = |s: &str| TRANSPORT_MARKERS.iter().any(|m| s.contains(m));
    if shows(&tail) {
        return tail;
    }
    match log.lines().find(|line| shows(line)) {
        Some(drop) => format!("{drop}\n...\n{tail}"),
        None => tail,
    }
}

impl Error {
    /// Whether another attempt can recover from this failed restore: the
    /// device connection dropped mid-transfer rather than the restore itself
    /// failing (bad firmware, TSS rejection, ...). Decided from the error
    /// alone, so it can be asked anywhere, any time after the attempt.
    ///
    /// False for [`Error::FirmwareInterrupted`]: see [`Error::needs_fresh_dfu`].
    pub fn is_transient_restore_failure(&self) -> bool {
        const MARKERS: &[&str] = &[
            // libimobiledevice property-list-service short write (e.g. -256).
            "Failed to send data",
            // restored read side dropped.
            "Could not read data",
            "Unable to receive message from FDR",
            "usb_bulk_transfer",
            // The target dropped off USB during the DFU→recovery reboot while the
            // stage-1 (iBEC/RestoreDCP) components were going over — almost always
            // recovers on another attempt once the device settles.
            "Unable to place device into recovery mode from DFU mode",
            "Unable to send iBoot stage 1 components",
        ];
        let Error::RestoreFailed { log_tail, .. } = self else {
            return false;
        };
        // A previous upload can have recovered. Its diagnostics don't make
        // a later iBoot command safe to send again.
        if log_tail.contains("Unable to execute ")
            && log_tail.contains("Unable to send components supposed to be loaded by iBoot")
        {
            return false;
        }
        MARKERS
            .iter()
            .chain(TRANSPORT_MARKERS)
            .any(|m| log_tail.contains(m))
    }

    /// Whether another attempt can only start once the Mac is back in DFU
    /// mode. Retrying from device detection would pick up the same iBoot,
    /// which may already have run the interrupted firmware command.
    pub fn needs_fresh_dfu(&self) -> bool {
        matches!(self, Error::FirmwareInterrupted { .. })
    }
}

/// Appended to a restore that failed loading iBoot's stage-1 firmware even
/// after every retry. The target falling off USB as RestoreDCP/RestoreANS go
/// over, the same way on every host and cable, is what a target too flat to
/// power its display and storage controllers looks like.
const LOW_POWER_HINT: &str = "The target dropped off USB while loading its startup firmware. \
That's usually a flat battery: plug the target into a charger on one of its other USB-C ports, \
give it a few minutes, then try again. If it still fails at the same spot, try a different cable.";

/// Add [`LOW_POWER_HINT`] to a final failure that died in the stage-1 sends.
fn with_failure_hint(err: Error) -> Error {
    match err {
        Error::RestoreFailed { status, log_tail }
            if log_tail.contains("Unable to send iBoot stage 1 components") =>
        {
            Error::RestoreFailed {
                status,
                log_tail: format!("{log_tail}\n\n{LOW_POWER_HINT}"),
            }
        }
        e => e,
    }
}

/// Decide who serves restore mode on Windows before the restore starts, so a
/// setup that can't reach it fails now rather than after the uploads. Returns
/// whether Apple's usbmuxd is the one to use (no UAC prompt then).
#[cfg(target_os = "windows")]
pub fn windows_mux_check() -> Result<bool> {
    use crate::usbmuxd::MuxPort;
    match crate::usbmuxd::mux_port() {
        MuxPort::Apple => Ok(true),
        MuxPort::Other { pid, name } => Err(Error::UsbmuxdFailed(format!(
            "another program ({}) is listening on 127.0.0.1:27015, the port restorekit's \
             USB mux uses. If it's another restorekit restore, wait for it to finish; \
             otherwise close it and retry",
            name.unwrap_or_else(|| format!("pid {pid}"))
        ))),
        MuxPort::Free => Ok(false),
    }
}

/// Whether a parent shares its usbmuxd with this process. The marker holds the
/// parent's pid; an embedding app may set another value, such as the old `1`
/// (never a Windows pid), which is taken as is. On Windows that parent must
/// still hold the port, or a restore would trust whatever took it over.
fn shared_usbmuxd() -> Result<bool> {
    let Some(marker) = std::env::var_os("RESTOREKIT_SHARED_USBMUXD") else {
        return Ok(false);
    };
    #[cfg(target_os = "windows")]
    if let Some(parent) = marker
        .to_str()
        .and_then(|m| m.parse::<u32>().ok())
        .filter(|&p| p != 1)
    {
        use crate::usbmuxd::MuxPort;
        if !matches!(crate::usbmuxd::mux_port(), MuxPort::Other { pid, .. } if pid == parent) {
            return Err(Error::UsbmuxdFailed(format!(
                "the shared USB mux from restorekit (pid {parent}) is gone: it no longer \
                 listens on 127.0.0.1:27015. Restart the restore from its parent"
            )));
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = marker;
    Ok(true)
}

/// Check that a restore can get the USB mux it needs, so a setup that can't
/// fails before the Mac is put into DFU and the firmware downloaded. Each
/// restore process serves its own embedded usbmuxd on Linux and Windows unless
/// a parent shares one ([`crate::start_shared_usbmuxd`]); two of those at once
/// fight over every Mac in restore mode (Linux) or the one mux port (Windows).
pub fn preflight() -> Result<()> {
    if shared_usbmuxd()? {
        return Ok(());
    }
    #[cfg(target_os = "windows")]
    windows_mux_check()?;
    #[cfg(target_os = "linux")]
    if let Some(pid) = crate::usbmuxd::other_embedded_server() {
        return Err(Error::UsbmuxdFailed(format!(
            "another restorekit restore (pid {pid}) is running its own USB mux, which would \
             fight this one for each Mac in restore mode. Wait for it to finish, or run \
             several restores from one process (the desktop app shares one mux)"
        )));
    }
    Ok(())
}

/// Run a restore against the device with the given ECID, streaming progress.
///
/// The engine takes the device in DFU or recovery mode. A Mac restores from
/// DFU ([`crate::dfu`]); [`crate::recovery::enter`] takes a running iPhone or
/// iPad to recovery mode.
///
/// This links libidevicerestore statically; there is no external binary.
/// Transient transport failures (dropped USB writes) are retried a bounded
/// number of times, re-running the restore from device detection. A failure
/// the device reports is not retried.
pub fn restore(
    ipsw: &Path,
    ecid: u64,
    cache_dir: Option<&Path>,
    mode: Mode,
    after: PostRestoreAction,
    verbose: bool,
    progress: ProgressFn,
) -> Result<Obliteration> {
    run(
        ipsw,
        ecid,
        cache_dir,
        mode,
        after,
        verbose,
        progress,
        RESTORE_ATTEMPTS,
    )
    .map(|(wipe, _)| wipe)
}

/// [`restore`] without the retry: a failure is returned after one pass, for a
/// caller that supervises its own restore processes and decides what a
/// failure means.
pub fn restore_attempt(
    ipsw: &Path,
    ecid: u64,
    cache_dir: Option<&Path>,
    mode: Mode,
    after: PostRestoreAction,
    verbose: bool,
    progress: ProgressFn,
) -> Result<Obliteration> {
    run(ipsw, ecid, cache_dir, mode, after, verbose, progress, 1).map(|(wipe, _)| wipe)
}

/// Hold the restore lock and what the platform needs around a restore, then
/// make up to `attempts` passes.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run(
    ipsw: &Path,
    ecid: u64,
    cache_dir: Option<&Path>,
    mode: Mode,
    after: PostRestoreAction,
    verbose: bool,
    progress: ProgressFn,
    attempts: u32,
) -> Result<(Obliteration, std::fs::File)> {
    after.check(mode, ecid)?;
    let _guard = RESTORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (_restoring, lock) = Restoring::begin(ecid)?;
    // Keep other restores on this host off a Mac in DFU over Debug USB, and
    // this one off theirs.
    #[cfg(target_os = "macos")]
    let _claim = crate::kis::claim::hold(ecid, progress)?;

    // On Linux and Windows, start the embedded usbmuxd server so idevicerestore
    // can reach USB devices (restore mode) without an external daemon — unless a
    // parent process already started a shared one (parallel restores), which we
    // then reuse via the inherited USBMUXD_SOCKET_ADDRESS.
    //
    // On Windows, Apple's own usbmuxd may already hold that port. It drives the
    // restore-mode interface through Apple's driver, so use it as-is: no
    // embedded server and no WinUSB binding.
    //
    // On Linux, a running system usbmuxd claims each device in restore mode
    // before an embedded server can open it, so use it as-is too.
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    let shared = shared_usbmuxd()?;
    #[cfg(target_os = "windows")]
    let host_usbmuxd = !shared && windows_mux_check()?;
    #[cfg(target_os = "linux")]
    let host_usbmuxd = {
        preflight()?;
        crate::usbmuxd::system_running()
    };
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    let _usbmuxd = if host_usbmuxd || shared {
        None
    } else {
        Some(crate::usbmuxd::UsbmuxdGuard::start(progress)?)
    };

    let mut attempt = 1;
    loop {
        match run_once(ipsw, ecid, cache_dir, mode, after, verbose, progress) {
            Ok(obliteration) => {
                // The worker already emitted the Obliteration event (it fires on
                // failure too); just close out the successful run.
                progress(Event::Done);
                // T2 deployment keeps this ECID locked through disk eject without
                // holding the process-wide native restore lock during ASR.
                return Ok((obliteration, lock));
            }
            Err(e) if attempt < attempts && e.is_transient_restore_failure() => {
                progress(Event::RestoreRetrying {
                    attempt,
                    max_attempts: attempts,
                    message: e.to_string(),
                });
                std::thread::sleep(RESTORE_RETRY_DELAY);
                attempt += 1;
            }
            Err(e) => return Err(with_failure_hint(e)),
        }
    }
}

/// Why a pass failed: the failure the device reported, if any, or else
/// idevicerestore's own error.
fn failure(rc: i32, device: Option<DeviceStatus>, interrupted: bool, log_tail: String) -> Error {
    match device {
        Some(status) if status != DeviceStatus(0) => {
            Error::DeviceReportedFailure { status, log_tail }
        }
        None if interrupted => Error::FirmwareInterrupted { log_tail },
        _ => Error::RestoreFailed {
            status: rc,
            log_tail,
        },
    }
}

/// One full pass of the restore: spawn the worker, pump progress, join.
fn run_once(
    ipsw: &Path,
    ecid: u64,
    cache_dir: Option<&Path>,
    mode: Mode,
    after: PostRestoreAction,
    verbose: bool,
    progress: ProgressFn,
) -> Result<Obliteration> {
    // Route idevicerestore's logging through our capture sink (rather than its
    // default stdout dump) so it doesn't stomp on the progress UI and so we can
    // surface the real error text on failure. `verbose` also echoes to stderr.
    //
    // Capture at VERBOSE even when the user didn't ask for verbose output: the
    // effaceable-wipe confirmation we scan for (the `format_effaceable_storage`
    // checkpoint) is logged by idevicerestore at LL_VERBOSE, so a WARNING-level
    // threshold would drop it and every obliteration would read as unconfirmed
    // (fatal for `obliterate`). Echo to stderr stays gated on `verbose`, so
    // non-verbose runs still look quiet — they just capture more internally.
    let flags = after.flags(mode, ecid)?;
    sys::install_log_capture(verbose);
    sys::set_log_level(if verbose {
        sys::LL_DEBUG
    } else {
        sys::LL_VERBOSE
    });

    // Initialize idevicerestore's global progress mutex up front — some of its
    // progress functions lock it without a lazy-init guard, which crashes on
    // Windows (a CRITICAL_SECTION) if hit before the first `set_progress`.
    sys::init_progress();

    // libtatsu only says why Apple refused a TSS request (status 94: not
    // signing this build for this device) at debug level 1, straight to stderr.
    // Without it a refusal reads as a bare "Unable to send TSS request".
    unsafe { sys::tss_set_debug_level(if verbose { 1 } else { 0 }) };

    // idevicerestore's tagged progress bars (the "Uploading [====]" bars from
    // dfu.c/recovery.c) print straight to stdout unless we override their sink.
    // That raw output corrupts --json and interleaves with our progress UI, so
    // discard them; step-level progress still comes through the step callback.
    sys::suppress_tagged_progress();

    // Owned copies to hand to the worker thread.
    let ipsw = ipsw.to_path_buf();
    let cache_dir = cache_dir.map(Path::to_path_buf);
    let (tx, rx) = std::sync::mpsc::channel::<Event>();

    let worker = std::thread::Builder::new()
        .name("restore".into())
        .stack_size(RESTORE_STACK)
        .spawn(move || -> Result<Obliteration> {
            // The C libraries open these through the C runtime, which can't
            // take a verbatim (`\\?\`) path such as `canonicalize` returns on
            // Windows.
            let c_path = |path: &Path| {
                CString::new(
                    dunce::simplified(path)
                        .as_os_str()
                        .to_string_lossy()
                        .as_bytes(),
                )
            };
            let ipsw_c = c_path(&ipsw)
                .map_err(|_| Error::Download("ipsw path contains a NUL byte".into()))?;
            let cache_c = cache_dir
                .as_deref()
                .map(c_path)
                .transpose()
                .map_err(|_| Error::Download("cache path contains a NUL byte".into()))?;

            unsafe {
                let client = sys::idevicerestore_client_new();
                if client.is_null() {
                    return Err(Error::RestoreFailed {
                        status: -1,
                        log_tail: "idevicerestore_client_new returned null".into(),
                    });
                }
                // Ensure the client is always freed, even on early return.
                #[allow(clippy::redundant_closure_call)]
                let result = (|| {
                    sys::idevicerestore_set_ecid(client, ecid);
                    sys::idevicerestore_set_flags(client, flags);
                    sys::idevicerestore_set_ipsw(client, ipsw_c.as_ptr());
                    if after == PostRestoreAction::Shutdown {
                        sys::idevicerestore_set_post_restore_action(client, c"Shutdown".as_ptr());
                    }
                    if let Some(cache) = &cache_c {
                        sys::idevicerestore_set_cache_path(client, cache.as_ptr());
                    }
                    sys::idevicerestore_set_progress_callback(
                        client,
                        Some(progress_trampoline),
                        &tx as *const std::sync::mpsc::Sender<Event> as *mut c_void,
                    );

                    // Stream each log line as an event for a live log window, and
                    // scan it for the device's effaceable-obliteration signals. The
                    // sink is cleared before the worker's own sender drops, so the
                    // caller's `rx` loop still terminates.
                    let tx_log = tx.clone();
                    let scan = Arc::new(Mutex::new(ObliterationScan::default()));
                    let scan_sink = Arc::clone(&scan);
                    // Full checkpoint messages the device reports, captured for the
                    // history audit trail (emitted by idevicerestore patch 0004):
                    // `CHECKPOINT_JSON <compact json>` and `CHECKPOINT_RAW <xml>`
                    // (the exact, lossless plist). Kept out of the evictable sys
                    // capture buffer so none are lost to log volume.
                    let ckpt_json = Arc::new(Mutex::new(Vec::<String>::new()));
                    let ckpt_raw = Arc::new(Mutex::new(Vec::<String>::new()));
                    let ckpt_json_sink = Arc::clone(&ckpt_json);
                    let ckpt_raw_sink = Arc::clone(&ckpt_raw);
                    sys::set_log_sink(Some(Box::new(move |level, line| {
                        scan_sink
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .observe(line);
                        if let Some(pos) = line.find("CHECKPOINT_JSON ") {
                            ckpt_json_sink
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .push(line[pos + "CHECKPOINT_JSON ".len()..].to_string());
                        } else if let Some(pos) = line.find("CHECKPOINT_RAW ") {
                            ckpt_raw_sink
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .push(line[pos + "CHECKPOINT_RAW ".len()..].to_string());
                        }
                        let _ = tx_log.send(Event::LogLine {
                            level,
                            line: line.to_string(),
                        });
                    })));
                    let rc = sys::idevicerestore_start(client);
                    sys::set_log_sink(None);
                    let obliteration = match mode {
                        Mode::Revive => Obliteration::NotApplicable,
                        Mode::Erase | Mode::Obliterate => {
                            scan.lock().unwrap_or_else(|e| e.into_inner()).result()
                        }
                    };
                    // Report the wipe verdict for BOTH outcomes: an erase can
                    // destroy the media key early and still fail later (e.g. the
                    // OS-image upload drops), and a refurb audit must capture
                    // that the key is gone regardless. Skip the noise event for a
                    // revive, which never obliterates.
                    if !matches!(obliteration, Obliteration::NotApplicable) {
                        let _ = tx.send(Event::Obliteration {
                            status: obliteration.status().to_string(),
                            detail: obliteration.evidence().unwrap_or_default().to_string(),
                        });
                    }
                    // Hand off the full checkpoint messages (device self-reported;
                    // not Apple-signed) for the history record, on success or
                    // failure alike.
                    let json =
                        std::mem::take(&mut *ckpt_json.lock().unwrap_or_else(|e| e.into_inner()));
                    let raw =
                        std::mem::take(&mut *ckpt_raw.lock().unwrap_or_else(|e| e.into_inner()));
                    if !json.is_empty() || !raw.is_empty() {
                        let _ = tx.send(Event::Checkpoints { json, raw });
                    }
                    if rc == 0 {
                        Ok(obliteration)
                    } else {
                        let tail = sys::error_tail(20);
                        let log_tail = if tail.is_empty() {
                            format!("idevicerestore_start returned {rc}")
                        } else {
                            failure_log_tail(tail, &sys::error_tail(500))
                        };
                        let mut status = 0;
                        let device = (sys::idevicerestore_get_final_status(client, &mut status)
                            == 0)
                            .then_some(DeviceStatus(status));
                        let interrupted = sys::idevicerestore_firmware_interrupted(client) != 0;
                        Err(failure(rc, device, interrupted, log_tail))
                    }
                })();

                sys::idevicerestore_client_free(client);
                result
            }
        })
        .map_err(|e| Error::RestoreFailed {
            status: -1,
            log_tail: format!("failed to spawn restore thread: {e}"),
        })?;

    // Pump progress events on the calling thread until the worker drops its
    // sender (i.e. the restore has finished).
    for event in rx {
        progress(event);
    }

    worker.join().unwrap_or_else(|_| {
        Err(Error::RestoreFailed {
            status: -1,
            log_tail: "restore thread panicked".into(),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_explicit_erase_may_request_target_disk_mode() {
        use PostRestoreAction::{Reboot, Shutdown, TargetDiskMode};
        for mode in [Mode::Revive, Mode::Obliterate] {
            assert!(matches!(
                TargetDiskMode.check(mode, 1),
                Err(Error::TargetDiskModeRequiresT2)
            ));
        }
        assert!(matches!(
            TargetDiskMode.check(Mode::Erase, 0),
            Err(Error::MissingEcid)
        ));
        assert_eq!(
            TargetDiskMode.flags(Mode::Erase, 1).unwrap(),
            sys::FLAG_ERASE | sys::FLAG_T2_TARGET_DISK_MODE
        );
        for action in [Reboot, Shutdown] {
            assert_eq!(action.flags(Mode::Erase, 1).unwrap(), sys::FLAG_ERASE);
            assert_eq!(action.flags(Mode::Revive, 1).unwrap(), 0);
            assert_eq!(
                action.flags(Mode::Obliterate, 1).unwrap(),
                sys::FLAG_ERASE | sys::FLAG_OBLITERATE_ONLY
            );
        }
    }

    #[test]
    fn step_names_have_fallback() {
        assert_eq!(
            step_name(sys::RESTORE_STEP_UPLOAD_FS),
            "uploading filesystem"
        );
        assert_eq!(step_name(999), "restoring");
    }

    #[test]
    fn device_operation_names_keep_their_acronyms() {
        assert_eq!(lowercase_first("Waiting for NAND"), "waiting for NAND");
        assert_eq!(lowercase_first(""), "");
    }

    #[test]
    fn prior_restore_logs_cannot_supply_erase_evidence() {
        let mut scan = ObliterationScan::default();
        scan.observe(
            "Previous Restore Log Received:\n\
             unrelated operation: result=0\n\
             CHECKPOINT BEGIN: RESTORED:[0x061F] format_effaceable_storage",
        );
        assert_eq!(scan.result(), Obliteration::Unconfirmed);
        scan.observe("Previous Restore Log Received:\nfailed to format effaceable storage");
        assert_eq!(scan.result(), Obliteration::Unconfirmed);

        let current = "Checkpoint completed id: 0x61F (format_effaceable_storage) result=0";
        scan.observe(current);
        assert_eq!(
            scan.result(),
            Obliteration::Confirmed {
                evidence: current.into()
            }
        );
    }

    #[test]
    fn a_wipe_needs_its_own_completed_checkpoint_result() {
        let mut scan = ObliterationScan::default();
        scan.observe("Checkpoint started   id: 0x61F (format_effaceable_storage) result=0");
        scan.observe("Checkpoint completed id: 0x123 (other) result=0: format_effaceable_storage");
        scan.observe("Checkpoint completed id: 0x61F (format_effaceable_storage) result=unknown");
        assert_eq!(scan.result(), Obliteration::Unconfirmed);
        scan.observe("Checkpoint completed id: 0x61F (format_effaceable_storage) result=-1");
        assert!(matches!(scan.result(), Obliteration::Failed { .. }));
    }

    #[test]
    fn obliteration_scan_classifies_signals() {
        // The real host-visible signal (verified on an M1 erase restore): a
        // restore checkpoint with a result code. The "started" line is not a
        // verdict; only the "completed … result=" line is.
        let mut s = ObliterationScan::default();
        s.observe("Checkpoint started   id: 0x61F (format_effaceable_storage)");
        assert_eq!(s.result(), Obliteration::Unconfirmed);
        s.observe("Checkpoint completed id: 0x61F (format_effaceable_storage) result=0");
        assert!(matches!(s.result(), Obliteration::Confirmed { .. }));

        // A non-zero checkpoint result is a failed wipe.
        let mut s = ObliterationScan::default();
        s.observe("Checkpoint completed id: 0x61F (format_effaceable_storage) result=5");
        assert!(matches!(s.result(), Obliteration::Failed { .. }));

        // Unrelated lines and the ambiguous "nothing to do" leave it unconfirmed.
        let mut s = ObliterationScan::default();
        s.observe("preparing NAND");
        s.observe("restored_update: effaceable storage is formatted, nothing to do");
        assert_eq!(s.result(), Obliteration::Unconfirmed);

        // Textual fallback still works; failure dominates a prior success.
        let mut s = ObliterationScan::default();
        s.observe("effaceable storage formatted successfully");
        assert!(matches!(s.result(), Obliteration::Confirmed { .. }));
        s.observe("failed to format effaceable storage");
        assert!(matches!(s.result(), Obliteration::Failed { .. }));
    }

    #[test]
    fn a_mac_firmware_interruption_requires_fresh_dfu() {
        let tail = || {
            "Unable to execute Ap,RestoreDCP2\n\
             Unable to send components supposed to be loaded by iBoot\n\
             Unable to place device into restore mode"
                .to_owned()
        };
        let lost_reply = failure(-2, None, false, tail());
        assert!(!lost_reply.is_transient_restore_failure());
        let earlier_drop = failure(-2, None, false, format!("usb_bulk_transfer\n{}", tail()));
        assert!(!earlier_drop.is_transient_restore_failure());
        let interrupted = failure(-2, None, true, tail());
        assert!(interrupted.needs_fresh_dfu());
        assert!(!interrupted.is_transient_restore_failure());
        assert!(interrupted.to_string().contains("DFU mode"));
        let rejected = failure(-2, Some(DeviceStatus(6)), true, tail());
        assert!(matches!(rejected, Error::DeviceReportedFailure { .. }));
        assert!(!rejected.is_transient_restore_failure());
        assert!(!rejected.needs_fresh_dfu());
    }

    #[test]
    fn a_failure_the_device_reports_is_not_retried() {
        let tail = || "Could not read data (-2). Aborting.".to_string();
        let reported = failure(-11, Some(DeviceStatus(6)), false, tail());
        assert!(reported.to_string().contains("Disk Failure (6)"));
        assert!(!reported.is_transient_restore_failure());
        // The connection dropped before the device reported anything.
        assert!(failure(-11, None, false, tail()).is_transient_restore_failure());
        // The device finished, then a request on the host failed.
        assert!(matches!(
            failure(-14, Some(DeviceStatus(0)), false, tail()),
            Error::RestoreFailed { status: -14, .. }
        ));
    }

    #[test]
    fn device_statuses_use_idevicerestore_names() {
        assert_eq!(
            DeviceStatus(u64::MAX).to_string(),
            "Verification Error (-1)"
        );
        assert_eq!(DeviceStatus(1234).to_string(), "status 1234");
    }

    #[test]
    fn transient_failures_are_classified() {
        let transport = Error::RestoreFailed {
            status: -11,
            log_tail: "_restore_send_file_data: Failed to send data (-256)\n\
                       ipsw_extract_send: send failed"
                .into(),
        };
        assert!(transport.is_transient_restore_failure());

        let real = Error::RestoreFailed {
            status: -1,
            log_tail: "unable to get SHSH blobs for this device".into(),
        };
        assert!(!real.is_transient_restore_failure());

        assert!(!Error::WaitTimeout.is_transient_restore_failure());
    }

    #[test]
    fn a_buried_asr_drop_is_carried_into_the_error() {
        let tail = "Unable to discover device mode".to_string();
        let log = "Sending filesystem now...\n\
                   Unable to send data to ASR (-1)\n\
                   ERROR: Unable to send data to ASR (-1)\n\
                   Unable to discover device mode";
        let log_tail = failure_log_tail(tail.clone(), log);
        assert_eq!(
            log_tail,
            "Unable to send data to ASR (-1)\n...\nUnable to discover device mode"
        );
        let failed = |log_tail| Error::RestoreFailed {
            status: -1,
            log_tail,
        };
        assert!(failed(log_tail).is_transient_restore_failure());

        // No ASR drop anywhere: the tail stays as it was, and isn't transient.
        let plain = failure_log_tail(
            tail.clone(),
            "unable to get SHSH blobs\nUnable to discover device mode",
        );
        assert_eq!(plain, tail);
        assert!(!failed(plain).is_transient_restore_failure());

        // Already in the tail: not repeated.
        let shown = "Unable to send filesystem".to_string();
        assert_eq!(failure_log_tail(shown.clone(), &shown), shown);
    }

    #[test]
    fn stage1_failure_gets_power_hint() {
        // The tail from #28: the target drops off USB during RestoreDCP.
        let stage1 = Error::RestoreFailed {
            status: -1,
            log_tail: "Unable to send RestoreDCP component: Unknown error\n\
                       Unable to send iBoot stage 1 components to device\n\
                       Unable to place device into recovery mode from DFU mode"
                .into(),
        };
        assert!(with_failure_hint(stage1)
            .to_string()
            .contains("flat battery"));

        let other = Error::RestoreFailed {
            status: -1,
            log_tail: "unable to get SHSH blobs for this device".into(),
        };
        assert!(!with_failure_hint(other)
            .to_string()
            .contains("flat battery"));
    }
}
