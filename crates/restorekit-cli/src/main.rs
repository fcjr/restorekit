use std::path::PathBuf;

use clap::{Parser, Subcommand};

mod commands;

#[derive(Parser)]
#[command(
    name = "restorekit",
    version,
    about = "Restore Macs, iPhones and iPads over USB"
)]
struct Cli {
    /// Emit machine-readable JSON lines instead of human output.
    #[arg(long, global = true)]
    json: bool,

    /// Firmware cache directory (default: $XDG_CONFIG_HOME/restorekit/firmwares).
    #[arg(long, global = true)]
    cache_dir: Option<PathBuf>,

    /// Verbose output (streams idevicerestore's detailed restore log).
    #[arg(short, long, global = true)]
    verbose: bool,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// List every connected Apple device, with its mode and ECID.
    List {
        /// Re-render every 2 seconds until interrupted (NDJSON when --json).
        #[arg(long, short)]
        watch: bool,
    },
    /// Put the cabled target Mac into DFU mode — via a dongle (any host) or the
    /// host's own port (Apple Silicon macOS, root). See `--dongle` / `--ecid`.
    Dfu(TargetArgs),
    /// Reboot the cabled target back into normal mode (dongle or host). A Mac,
    /// iPhone or iPad in recovery mode is booted out of it over USB instead.
    Reboot(TargetArgs),
    /// Put a running iPhone or iPad into recovery mode. Not for Macs: put a Mac
    /// in DFU mode with `dfu`.
    ///
    /// Pairs with the device first if it needs it (iOS 14.5 and later), which
    /// asks its user to trust this computer unless --supervisor is given.
    Recovery {
        /// The device's ECID (hex like 0x1a2b3c4d5e6f, or decimal). Defaults to
        /// the sole running iPhone or iPad.
        #[arg(value_parser = parse_ecid)]
        ecid: Option<u64>,
        /// Pair as this supervision identity, so a device it supervises skips
        /// the trust prompt: a PEM file with the certificate and unencrypted
        /// key, or a PKCS #12 archive whose password is in
        /// RESTOREKIT_SUPERVISOR_PASSWORD.
        #[arg(long)]
        supervisor: Option<PathBuf>,
    },
    /// Stream the target Mac's debug serial console (Apple Silicon macOS host +
    /// SuperSpeed USB-C cable). Muxes the UART onto the SBU pins like macvdmtool.
    Serial(TargetArgs),
    /// Probe which host USB-C ports can accept DFU/VDM commands by entering and
    /// leaving each port controller's debug mode (Apple Silicon macOS, root).
    /// Diagnostic — sends no DFU action. Hidden.
    #[command(hide = true)]
    ProbePorts,
    /// Dump what restorekit reads from Debug USB (KIS, 05ac:1881) devices: the
    /// raw GET_INFO reply and, on macOS, what deviceinterfaced reports.
    /// Diagnostic. Hidden.
    #[command(hide = true)]
    KisProbe,
    /// Send one raw USB-PD VDM to the partner on a host DFU port and print the
    /// reply (Apple Silicon macOS, root). Diagnostic. Hidden.
    #[command(hide = true)]
    Vdm {
        /// VDM words in hex, header first (e.g. 0x05ac8010).
        #[arg(required = true, value_parser = parse_hex_u32)]
        words: Vec<u32>,
        /// Host DFU-capable port RID (defaults to the DFU port).
        #[arg(long)]
        port: Option<i32>,
    },
    /// Resolve and download firmware for the detected (or specified) device.
    Download {
        /// Model identifier (e.g. iPhone16,1 or MacBookPro17,1). Defaults to
        /// the connected device's: one ready to restore, else a running iPhone
        /// or iPad.
        #[arg(long)]
        identifier: Option<String>,
        /// Pin an OS version (e.g. 26.5.2). Defaults to the latest signed build.
        #[arg(long)]
        os_version: Option<String>,
        /// Detect the model from a specific device by ECID (hex like
        /// 0xc60a812345678, or decimal) when several are connected. See
        /// `restorekit list`.
        #[arg(long, value_parser = parse_ecid)]
        ecid: Option<u64>,
    },
    /// Restore the target device: puts a Mac into DFU mode, or a running iPhone
    /// or iPad into recovery mode, if needed, then downloads firmware and
    /// restores. This wipes all data on the target.
    Restore(RestoreArgs),
    /// Revive the target device: reinstall firmware without erasing user data —
    /// use this to recover a device bricked by a failed update. Macs only for
    /// now.
    Revive(ReviveArgs),
    /// Obliterate the target device's encryption key and stop, without
    /// reinstalling the OS: destroys the effaceable media key (cryptographically
    /// shredding all data) then halts, leaving the device wiped and OS-less.
    /// Fast decommissioning wipe; run `restore` afterward to make it usable
    /// again. Macs only for now.
    Obliterate(ObliterateArgs),
    /// Show or manage the firmware cache.
    Cache {
        /// Delete all cached firmware.
        #[arg(long)]
        clear: bool,
        /// Print only the cache directory path.
        #[arg(long)]
        path: bool,
    },
    /// Inspect and manage RecoverKit dongles (list, serial console, firmware
    /// updates). Use the top-level `dfu` / `reboot` with `--dongle` or
    /// `--ecid` to act on the cabled Mac.
    #[command(arg_required_else_help = true)]
    Dongle {
        #[command(subcommand)]
        action: DongleAction,
    },
    /// Show, export, or clear the capture/restore history.
    #[cfg(feature = "history")]
    History {
        #[command(subcommand)]
        action: HistoryAction,
    },
    /// Generate shell completions on stdout (e.g. `restorekit completions
    /// zsh > "${fpath[1]}/_restorekit"`). Hidden: the packaged installs
    /// (brew, tarball) ship these pre-generated.
    #[command(hide = true)]
    Completions {
        /// The shell to generate completions for.
        shell: clap_complete::Shell,
    },
    /// Bind the WinUSB driver so restorekit can reach the cabled Mac (elevates).
    #[cfg(target_os = "windows")]
    SetupDriver {
        /// Internal: this copy was relaunched already elevated.
        #[arg(long, hide = true)]
        elevated: bool,
        /// Internal: file the elevated copy writes its outcome to.
        #[arg(long, hide = true)]
        result_file: Option<PathBuf>,
    },
}

/// Which target `dfu` / `reboot` should act on, and how to reach it. With no
/// flags: a connected dongle is used if one is present, otherwise the host's
/// own sole DFU-capable port.
#[derive(clap::Args)]
struct TargetArgs {
    /// Trigger via a specific dongle by its id (USB serial, e.g. DL-1A2B3C4D)
    /// or any unambiguous fragment of it. See `restorekit dongle list`.
    #[arg(long, conflicts_with_all = ["ecid", "port"])]
    dongle: Option<String>,
    /// Target the device with this ECID (hex like 0xc60a812345678, or
    /// decimal). A Mac auto-routes through the dongle it's cabled to, else the
    /// host DFU port; an iPhone or iPad in recovery mode reboots over USB.
    #[arg(long, value_parser = parse_ecid, conflicts_with = "port")]
    ecid: Option<u64>,
    /// Target a specific host DFU-capable port by its RID (host trigger only).
    #[arg(long)]
    port: Option<i32>,
}

#[derive(Subcommand)]
enum DongleAction {
    /// List connected dongles: firmware, PD state, and what each has cabled
    /// to it. Name one (id or --ecid) to show just that dongle.
    #[command(alias = "status")]
    List(DongleSelect),
    /// Print the dongle's serial-console tty paths (control console and the
    /// target's UART bridge).
    Console(DongleSelect),
    /// Cycle the target's USB connection (VBUS and CC) to recover enumeration.
    /// Interrupts target USB data. Needs Dongle-Lite/Pro firmware 0.1.3 or later
    /// (any Dongle-Pro v2 firmware).
    Replug(DongleSelect),
    /// Reboot a dongle into its RP2040 bootrom for a factory reflash. Hidden:
    /// normal updates go through `dongle update`, which needs no bootloader
    /// mode; this is the recovery path (`just fw-flash-full`).
    #[command(hide = true)]
    Bootsel(DongleSelect),
    /// Update a dongle's firmware over USB (no bootloader mode, no drive).
    ///
    /// The image is staged to the dongle's spare flash slot, verified, and
    /// swapped in by its bootloader; an image that fails to boot is rolled
    /// back. With no --file, the latest published firmware release is
    /// fetched and installed if it's newer than what the dongle runs.
    Update {
        /// A raw firmware image (.bin) to install, instead of the latest
        /// published release.
        #[arg(long, short)]
        file: Option<std::path::PathBuf>,
        /// Only report whether an update is available; don't install it.
        #[arg(long, conflicts_with = "file")]
        check: bool,
        #[command(flatten)]
        select: DongleSelect,
    },
}

/// Which dongle to act on. With no selector, the sole connected dongle is used.
#[derive(clap::Args)]
struct DongleSelect {
    /// The dongle's id (USB serial, e.g. DL-1A2B3C4D) or any unambiguous
    /// fragment of it (e.g. 1a2b). See `restorekit dongle list`.
    id: Option<String>,
    /// Target the dongle the Mac with this ECID is cabled to (hex like
    /// 0xc60a812345678, or decimal), resolved by USB topology.
    #[arg(long, value_parser = parse_ecid, conflicts_with = "id")]
    ecid: Option<u64>,
}

impl DongleSelect {
    fn into_target(self) -> restorekit::DongleTarget {
        match (self.id, self.ecid) {
            (Some(id), _) => restorekit::DongleTarget::Id(id),
            (_, Some(e)) => restorekit::DongleTarget::Ecid(e),
            _ => restorekit::DongleTarget::Auto,
        }
    }
}

#[cfg(feature = "history")]
#[derive(Subcommand)]
enum HistoryAction {
    /// List logged devices, newest first.
    List,
    /// Export the whole history to a CSV file.
    Export {
        /// Destination CSV path.
        path: PathBuf,
    },
    /// Delete all logged history.
    Clear,
}

/// Firmware selection and target arguments shared by `restore` and `revive`.
#[derive(clap::Args)]
struct FirmwareArgs {
    /// Restore from a local IPSW instead of downloading.
    #[arg(long)]
    ipsw: Option<PathBuf>,
    /// Pin an OS version (e.g. 26.5.2).
    #[arg(long)]
    os_version: Option<String>,
    /// Override the detected model identifier.
    #[arg(long)]
    identifier: Option<String>,
    /// Target a specific device by ECID (hex like 0xc60a812345678, or decimal)
    /// when several are connected. See `restorekit list`.
    #[arg(long, value_parser = parse_ecid)]
    ecid: Option<u64>,
    /// Trigger DFU entry via a specific dongle by its id (USB serial, or any
    /// unambiguous fragment). Lets you restore from any host OS. See
    /// `restorekit dongle list`.
    #[arg(long)]
    dongle: Option<String>,
    /// Pair as this supervision identity when taking a running iPhone or iPad
    /// to recovery, so a device it supervises skips the trust prompt (see
    /// `restorekit recovery --help`).
    #[arg(long)]
    supervisor: Option<PathBuf>,
}

#[derive(clap::Args)]
struct RestoreArgs {
    #[command(flatten)]
    firmware: FirmwareArgs,
    /// Skip the erase confirmation prompt.
    #[arg(long)]
    yes: bool,
    /// Shut the device down when the restore finishes, instead of starting
    /// the restored system.
    #[arg(long)]
    shutdown: bool,
    /// Ask a T2 Mac in DFU to enter Target Disk Mode after erasing it.
    #[arg(long, requires = "ecid", conflicts_with_all = ["shutdown", "dongle"])]
    target_disk_mode: bool,
    /// Install a prepared macOS disk image on an erased T2 Mac (macOS hosts only).
    #[arg(
        long,
        requires = "ecid",
        conflicts_with_all = ["target_disk_mode", "shutdown", "dongle"],
        value_name = "PATH"
    )]
    macos_image: Option<PathBuf>,
}

#[derive(clap::Args)]
struct ReviveArgs {
    #[command(flatten)]
    firmware: FirmwareArgs,
}

#[derive(clap::Args)]
struct ObliterateArgs {
    #[command(flatten)]
    firmware: FirmwareArgs,
    /// Skip the erase confirmation prompt.
    #[arg(long)]
    yes: bool,
}

/// Parse an ECID: `0x`-prefixed or bare hex, or decimal.
fn parse_hex_u32(s: &str) -> Result<u32, String> {
    let hex = s.trim().trim_start_matches("0x").trim_start_matches("0X");
    u32::from_str_radix(hex, 16).map_err(|e| format!("invalid hex word {s:?}: {e}"))
}

fn parse_ecid(s: &str) -> Result<u64, String> {
    let s = s.trim();
    let parsed = if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16)
    } else if s.bytes().all(|b| b.is_ascii_digit()) {
        s.parse()
    } else {
        u64::from_str_radix(s, 16)
    };
    parsed.map_err(|_| format!("invalid ECID '{s}': expected hex (0x…) or decimal"))
}

impl FirmwareArgs {
    fn into_opts(
        self,
        mode: restorekit::restore::Mode,
        after: restorekit::PostRestoreAction,
        yes: bool,
        cache_dir: Option<PathBuf>,
        json: bool,
        verbose: bool,
    ) -> commands::restore::Opts {
        commands::restore::Opts {
            mode,
            macos_image: None,
            ipsw: self.ipsw,
            os_version: self.os_version,
            identifier: self.identifier,
            ecid: self.ecid,
            dongle: self.dongle,
            supervisor: self.supervisor,
            after,
            yes,
            cache_dir,
            json,
            verbose,
        }
    }
}

fn main() {
    // Die quietly when a pipe closes (`restorekit list --json | head`), like
    // any other unix tool, instead of panicking on EPIPE.
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }

    // Internal: this copy was relaunched elevated to run the restore-mode driver
    // watcher (see restorekit::driver). Handle it before clap and exit.
    #[cfg(target_os = "windows")]
    {
        let args: Vec<String> = std::env::args().collect();
        if let Some(i) = args
            .iter()
            .position(|a| a == restorekit::driver::RESTORE_WATCH_ARG)
        {
            if let Some(liveness) = args.get(i + 1) {
                restorekit::driver::run_restore_mode_watch_worker(std::path::Path::new(liveness));
            }
            return;
        }
    }

    let cli = Cli::parse();
    let result = match cli.command {
        Command::List { watch } => commands::list::run(cli.json, watch),
        Command::Dfu(t) => commands::dfu::enter(cli.json, t.dongle, t.ecid, t.port),
        Command::Reboot(t) => commands::dfu::reboot(cli.json, t.dongle, t.ecid, t.port),
        Command::Recovery { ecid, supervisor } => {
            commands::recovery::enter(cli.json, ecid, supervisor.as_deref())
        }
        Command::Serial(t) => commands::dfu::serial(cli.json, t.dongle, t.ecid, t.port),
        Command::ProbePorts => commands::dfu::probe_ports(cli.json),
        Command::KisProbe => {
            print!("{}", restorekit::kis::probe());
            Ok(())
        }
        Command::Vdm { words, port } => commands::dfu::raw_vdm(cli.json, &words, port),
        Command::Download {
            identifier,
            os_version,
            ecid,
        } => commands::download::run(identifier, os_version, ecid, cli.cache_dir, cli.json),
        Command::Restore(args) => {
            let after = if args.target_disk_mode || args.macos_image.is_some() {
                restorekit::PostRestoreAction::TargetDiskMode
            } else if args.shutdown {
                restorekit::PostRestoreAction::Shutdown
            } else {
                restorekit::PostRestoreAction::Reboot
            };
            let mut opts = args.firmware.into_opts(
                restorekit::Mode::Erase,
                after,
                args.yes,
                cli.cache_dir,
                cli.json,
                cli.verbose,
            );
            opts.macos_image = args.macos_image;
            commands::restore::run(opts)
        }
        Command::Revive(args) => commands::restore::run(args.firmware.into_opts(
            restorekit::restore::Mode::Revive,
            restorekit::PostRestoreAction::Reboot,
            false,
            cli.cache_dir,
            cli.json,
            cli.verbose,
        )),
        Command::Obliterate(args) => commands::restore::run(args.firmware.into_opts(
            restorekit::restore::Mode::Obliterate,
            restorekit::PostRestoreAction::Reboot,
            args.yes,
            cli.cache_dir,
            cli.json,
            cli.verbose,
        )),
        Command::Completions { shell } => {
            use clap::CommandFactory;
            clap_complete::generate(
                shell,
                &mut Cli::command(),
                "restorekit",
                &mut std::io::stdout(),
            );
            Ok(())
        }
        Command::Cache { clear, path } => commands::cache::run(cli.cache_dir, clear, path),
        Command::Dongle { action } => match action {
            DongleAction::List(s) => {
                // No selector lists every dongle rather than the sole one.
                let target = (s.id.is_some() || s.ecid.is_some()).then(|| s.into_target());
                commands::dongle::list(cli.json, target)
            }
            DongleAction::Console(s) => commands::dongle::console(cli.json, s.into_target()),
            DongleAction::Replug(s) => commands::dongle::replug(cli.json, s.into_target()),
            DongleAction::Bootsel(s) => commands::dongle::bootsel(cli.json, s.into_target()),
            DongleAction::Update {
                file,
                check,
                select,
            } => commands::dongle::update(cli.json, select.into_target(), file.as_deref(), check),
        },
        #[cfg(feature = "history")]
        Command::History { action } => match action {
            HistoryAction::List => commands::history::list(cli.json),
            HistoryAction::Export { path } => commands::history::export(path),
            HistoryAction::Clear => commands::history::clear(),
        },
        #[cfg(target_os = "windows")]
        Command::SetupDriver {
            elevated,
            result_file,
        } => commands::setup_driver::run(cli.json, elevated, result_file),
    };

    if let Err(e) = result {
        if cli.json {
            println!(
                "{}",
                serde_json::json!({ "event": "error", "message": e.to_string() })
            );
        } else {
            eprintln!("error: {e}");
        }
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_ecid, Cli};
    use clap::Parser;

    #[test]
    fn target_disk_mode_is_an_explicit_t2_erase_request() {
        let parse = |args: &[&str]| {
            Cli::try_parse_from(["restorekit"].into_iter().chain(args.iter().copied()))
        };
        assert!(parse(&["restore", "--ecid", "12", "--target-disk-mode"]).is_ok());
        assert!(parse(&["restore", "--target-disk-mode"]).is_err());
        assert!(parse(&["restore", "--ecid", "12", "--macos-image", "mac.dmg"]).is_ok());
        assert!(parse(&["restore", "--macos-image", "mac.dmg"]).is_err());
        assert!(parse(&[
            "restore",
            "--ecid",
            "12",
            "--target-disk-mode",
            "--macos-image",
            "mac.dmg"
        ])
        .is_err());
        assert!(parse(&[
            "restore",
            "--ecid",
            "12",
            "--shutdown",
            "--target-disk-mode"
        ])
        .is_err());
        assert!(parse(&[
            "restore",
            "--ecid",
            "12",
            "--shutdown",
            "--macos-image",
            "mac.dmg"
        ])
        .is_err());
        for args in [&["--target-disk-mode"][..], &["--macos-image", "mac.dmg"]] {
            for op in ["revive", "obliterate"] {
                assert!(parse(&[&[op, "--ecid", "12"][..], args].concat()).is_err());
            }
            assert!(
                parse(&[&["restore", "--ecid", "12", "--dongle", "id"][..], args].concat())
                    .is_err()
            );
        }
    }

    #[test]
    fn parses_ecid_forms() {
        assert_eq!(parse_ecid("0xC60A812345678").unwrap(), 0xc60a812345678);
        assert_eq!(parse_ecid("0Xc60a812345678").unwrap(), 0xc60a812345678);
        assert_eq!(parse_ecid("12345").unwrap(), 12345);
        assert_eq!(parse_ecid("c60a812345678").unwrap(), 0xc60a812345678);
        assert!(parse_ecid("nope!").is_err());
        assert!(parse_ecid("").is_err());
    }
}
