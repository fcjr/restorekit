<script lang="ts">
  import { onMount } from "svelte";
  import { getVersion } from "@tauri-apps/api/app";
  import licensesHtml from "./lib/licenses.html?raw";
  import {
    api,
    onProgress,
    onRestoreJobUpdate,
    onRestoreJobLog,
    onDongleFwProgress,
    pickIpsw,
    pickSupervisor,
    osName,
    modeInfo,
    exportHistoryCsv,
    exportDevicesCsv,
    exportSeenCsv,
    gib,
    APPROVAL_REQUIRED,
    TRUST_PENDING,
    type Device,
    type Dongle,
    type DongleFwCheck,
    type Firmware,
    type ProgressEvent,
    type CacheInfo,
    type HistoryEntry,
    type JobView,
    type SeenDevice,
    type Mode,
  } from "./lib/api";
  import { checkForUpdates } from "./lib/updater";

  type Phase = "idle" | "resolving" | "downloading" | "done" | "error";

  const isWindows =
    typeof navigator !== "undefined" && navigator.userAgent.includes("Windows");
  const isMac =
    typeof navigator !== "undefined" && navigator.userAgent.includes("Mac");

  // ---- device / host state ----
  let devices = $state<Device[]>([]);
  let selectedKey = $state<string | null>(null); // roster row key (ECID or serial)
  // An iPhone or iPad rebooting into recovery: it drops off USB for a while,
  // so the roster keeps a placeholder row for it until it's back.
  let pendingRecovery = $state<{ ecid: string; name: string; index: number } | null>(null);
  let canTrigger = $state(false);
  let manual = $state("");
  let cache = $state<CacheInfo | null>(null);

  // ---- dongle state ----
  let dongles = $state<Dongle[]>([]);
  let dongleBusy = $state<string>(""); // serial of the dongle mid-action
  // Firmware-release checks, cached per serial for the app session.
  let fwChecks = $state<Record<string, DongleFwCheck>>({});
  let fwUpdating = $state<string>(""); // serial of the dongle mid-firmware-update
  let fwProgress = $state(0); // 0-100 while fwUpdating

  // ---- views: restore (device-centric) / list / dongles / history ----
  let tab = $state<"restore" | "list" | "dongles" | "history">("restore");
  let appVersion = $state("");
  const licenseCount = (licensesHtml.match(/class="lic-name"/g) ?? []).length;
  let showLicenses = $state(false); // third-party licenses modal (footer link)
  let devSubtab = $state<"connected" | "history">("connected"); // Devices tab mode
  let seenDevices = $state<SeenDevice[]>([]);
  let restoreView = $state<"detail" | "list">("detail"); // Restore tab layout
  let showQrInList = $state(false); // inline QR codes in the Devices list
  let qrCache = $state<Record<string, string>>({}); // value → QR svg
  let historyEnabled = $state(true); // false when the app is built without the feature
  let history = $state<HistoryEntry[]>([]);
  let confirmingClearHistory = $state(false);
  let qrSerial = $state<string | null>(null);
  let qrLabel = $state("Hardware serial");
  let qrSvg = $state("");
  let copied = $state(false);
  // Serials already logged this session (`serial|mode`), so a device sitting in
  // recovery across polls is recorded once, not every 2s.
  const recorded = new Set<string>();

  // Captured serials survive the transition into DFU (which exposes no serial):
  // remember the last serial seen for each ECID and host port.
  const serialByEcid = new Map<string, string>();
  const serialByPort = new Map<string, string>();
  const ecidByPort = new Map<string, string>(); // last known ECID per host port
  function serialFor(d: Device): string | null {
    if (d.serial_number) return d.serial_number;
    const e = ecidFor(d);
    if (e && serialByEcid.has(e)) return serialByEcid.get(e)!;
    const loc = d.port?.location;
    if (loc && serialByPort.has(loc)) return serialByPort.get(loc)!;
    // Fall back to the persisted seen-device history (survives app restarts).
    if (e) {
      const sd = seenDevices.find((s) => s.ecid === e && s.serial_number);
      if (sd?.serial_number) return sd.serial_number;
    }
    return null;
  }
  // A device's ECID, falling back to the last ECID seen on its port — during a
  // restore the device re-enumerates through modes that don't expose the ECID.
  function ecidFor(d: Device): string | null {
    if (d.ecid) return d.ecid;
    const loc = d.port?.location;
    return loc && ecidByPort.has(loc) ? ecidByPort.get(loc)! : null;
  }

  // ---- settings: auto-DFU + Apple Configurator ----
  let autoDfu = $state(false);
  let configuratorErr = $state("");
  let autoTriggering = false; // in-flight guard for auto-DFU
  const autoTriggered = new Set<string>(); // serials auto-triggered this session

  // ---- parallel restore jobs ----
  let jobs = $state<JobView[]>([]);
  let jobLogs = $state<Record<number, string[]>>({});
  let logEl = $state<HTMLElement | null>(null);
  let logFollow = $state(true); // Console.app-style: follow tail unless scrolled up
  let jobStart = $state<Record<number, number>>({});
  let jobEnd = $state<Record<number, number>>({});
  let now = $state(0); // ticks every second so elapsed times update live
  const recordedJobs = new Set<number>(); // jobs already written to history

  // ---- per-action state ----
  let phase = $state<Phase>("idle");
  let active = $state<Device | null>(null); // frozen device an action runs against
  let firmware = $state<Firmware | null>(null);
  let osVersion = $state("");
  let ipswPath = $state<string | null>(null);
  type RestoreMode = "restore" | "revive" | "obliterate";
  let restoreMode = $state<RestoreMode>("restore");
  const RESTORE_MODE_LABEL: Record<RestoreMode, string> = {
    restore: "Erase & restore",
    revive: "Revive",
    obliterate: "Obliterate",
  };
  let busy = $state(""); // short-lived status for trigger/reboot/recovery
  // Optional supervision identity for entering recovery: a device it
  // supervises pairs without the Trust prompt. Session-only, never persisted.
  let supervisorPath = $state<string | null>(null);
  let supervisorPassword = $state("");
  const supervisorNeedsPassword = $derived(!!supervisorPath && !/\.pem$/i.test(supervisorPath));
  let error = $state("");
  let confirming = $state(false);
  let confirmingClear = $state(false);
  let needsApproval = $state(false);
  let approvalNote = $state("");
  let approvalChecking = $state(false);
  let openedSettings = $state(false); // "waiting…" hint after opening Login Items
  let pendingTrigger = $state<"dfu" | "reboot" | null>(null);
  let helperState = $state(""); // "" until known; then enabled | requiresApproval | …
  let approved = $state(false); // brief success state inside the approval screen
  // Windows WinUSB driver setup (mirrors the helper approval flow).
  let settingUpDriver = $state(false);
  let driverBusy = $state(false);
  let driverDone = $state(false);
  let driverError = $state("");
  let dl = $state({ received: 0, total: 0, cached: false, verifying: false });

  // Unified roster: each connected device merged with its restore job (if any),
  // plus jobs whose device isn't currently enumerated (rebooting mid-restore, or
  // finished). Keyed by ECID so a row survives the device re-enumerating.
  interface RosterRow {
    key: string;
    ecid: string | null;
    name: string;
    device: Device | null;
    job: JobView | null;
  }
  function latestJobForEcid(e: string | null): JobView | null {
    if (!e) return null;
    let match: JobView | null = null;
    for (const j of jobs) if (j.ecid === e) match = j;
    return match;
  }
  const roster = $derived.by<RosterRow[]>(() => {
    const rows: RosterRow[] = [];
    const seen = new Set<string>();
    for (const d of devices) {
      const e = ecidFor(d);
      // On its way down to recovery the device stops identifying itself; the
      // placeholder below stands in for it until it shows up in recovery.
      if (pendingRecovery && e === pendingRecovery.ecid && d.mode !== "recovery") continue;
      // A Mac in restore mode can show up twice with one ECID (SuperSpeed and
      // Debug USB). Keep one row, on the interface that's ready to restore.
      if (e && seen.has(e)) {
        const row = rows.find((r) => r.ecid === e);
        if (row?.device && !row.device.driver_ready && d.driver_ready) row.device = d;
        continue;
      }
      // Serial is "" for USB devices without an iSerial, and keys must be
      // unique or the keyed each throws and the tab never renders.
      let key = e ?? d.serial;
      if (!key || seen.has(key)) key = `${key}#${rows.length}`;
      rows.push({ key, ecid: e, name: d.name, device: d, job: latestJobForEcid(e) });
      seen.add(key);
      if (e) seen.add(e);
    }
    for (const j of jobs) {
      if (seen.has(j.ecid)) continue;
      rows.push({ key: j.ecid, ecid: j.ecid, name: j.name, device: null, job: j });
      seen.add(j.ecid);
    }
    if (pendingRecovery && !seen.has(pendingRecovery.ecid)) {
      const { ecid, name, index } = pendingRecovery;
      rows.splice(Math.min(index, rows.length), 0, { key: ecid, ecid, name, device: null, job: null });
    }
    return rows;
  });
  const selectedRow = $derived(roster.find((r) => r.key === selectedKey) ?? roster[0] ?? null);
  const selected = $derived(selectedRow?.device ?? null);
  const selectedJob = $derived(selectedRow?.job ?? null);
  const restoring = $derived(
    selectedJob != null && (selectedJob.status === "queued" || selectedJob.status === "running"),
  );
  const dlPercent = $derived(dl.total > 0 ? (dl.received / dl.total) * 100 : 0);
  const running = $derived(phase !== "idle");

  const hostLabel = $derived(
    isWindows ? "Windows host" : canTrigger ? "DFU-capable host" : "Detect-only host",
  );

  // The helper only triggers DFU on Macs: don't nag when every connected
  // device is an iPhone or iPad.
  const showBanner = $derived(
    canTrigger &&
      helperState !== "" &&
      helperState !== "enabled" &&
      phase === "idle" &&
      (devices.length === 0 || devices.some((d) => !d.ios)),
  );

  // Which action a device gets: full restore config, WinUSB setup, DFU trigger,
  // recovery entry, or manual instructions.
  function deviceMode(d: Device): "restore" | "usb" | "dfu" | "recovery" | "ios-manual" | "manual" | "none" {
    if (d.restorable) return d.driver_ready ? "restore" : "usb";
    // An Apple accessory (keyboard, display, ...) isn't a restore target.
    if ((d.mode === "other" || d.mode === "mobile") && d.kind === "device") return "none";
    // A running iPhone or iPad reboots into recovery over USB, from any host.
    if (d.restore_via_recovery) return "recovery";
    // Any other iPhone or iPad (restore mode after an interrupted restore,
    // WTF) gets to recovery by hand. The Mac DFU trigger isn't for it.
    if (d.ios) return "ios-manual";
    // Already in DFU over Debug USB, just unreadable here:
    // re-triggering can't help.
    if (d.mode === "kis") return d.driver_ready ? "manual" : "usb";
    // A Mac behind a dongle can be put into DFU over the dongle from any host,
    // even when this host can't trigger electronically.
    return canTrigger || d.via_dongle ? "dfu" : "manual";
  }
  const mMode = $derived(selected ? deviceMode(selected) : "restore");
  // Revive and Obliterate haven't been tried on an iPhone or iPad yet.
  $effect(() => {
    if (selected && selected.ios && !running) restoreMode = "restore";
  });

  const progress = $derived.by(() => {
    if (phase === "resolving")
      return {
        title: "Resolving firmware",
        label: "Contacting Apple",
        pct: 6,
        sub: "Matching the latest signed build for this model.",
      };
    if (phase === "downloading") {
      return {
        title: dl.verifying
          ? "Verifying download"
          : dl.cached
            ? "Using cached firmware"
            : "Downloading firmware",
        label: dl.verifying ? "Verifying checksum" : "Downloading",
        pct: dl.verifying ? 100 : dlPercent,
        sub: dl.total > 0 ? `${gib(dl.received)} / ${gib(dl.total)}` : "",
      };
    }
    return { title: "", label: "", pct: 0, sub: "" };
  });

  const MODE_COLOR: Record<Mode, string> = {
    dfu: "var(--acc)",
    "port-dfu": "var(--acc)",
    kis: "var(--acc)",
    recovery: "var(--alt)",
    restore: "var(--ok)",
    wtf: "var(--danger)",
    booted: "var(--acc)",
    mobile: "var(--acc)",
    billboard: "var(--danger)",
    other: "var(--fnt)",
  };
  function firmwareLine(): string {
    if (ipswPath) return ipswPath.split("/").pop() ?? "local IPSW";
    if (firmware) return `${osName(firmware.identifier) ?? "Firmware"} ${firmware.version}, ${gib(firmware.size)}`;
    return "resolved automatically";
  }

  function handleProgress(e: ProgressEvent) {
    switch (e.event) {
      case "cache_hit":
        dl.cached = true;
        break;
      case "download_resumed":
      case "download_progress":
        dl.received = (e as any).received ?? dl.received;
        if ("total" in e) dl.total = (e as any).total;
        break;
      case "verifying":
        dl.verifying = true;
        break;
    }
  }

  async function refresh() {
    try {
      const list = await api.listDevices();
      for (const d of list) {
        if (d.ecid && d.port?.location) ecidByPort.set(d.port.location, d.ecid);
        if (!d.serial_number) continue;
        if (d.ecid) serialByEcid.set(d.ecid, d.serial_number);
        if (d.port?.location) serialByPort.set(d.port.location, d.serial_number);
      }
      devices = list;
      recordSeen(list);
    } catch {
      /* enumeration hiccups are fine */
    }
  }

  async function refreshDongles() {
    try {
      const found = await api.listDongles();
      // A Pro v2 leaves the bus while its ROM loader is flashed; keep its row
      // (and the progress in it) until the update finishes.
      const updating = dongles.find((d) => d.serial === fwUpdating);
      if (updating && !found.some((d) => d.serial === fwUpdating)) found.push(updating);
      dongles = found;
    } catch {
      /* dongle enumeration hiccups are fine */
    }
    // One release check per dongle per session (it hits the network); the
    // placeholder de-dupes re-entry from the poll loop.
    for (const dg of dongles) {
      if (dg.serial in fwChecks) continue;
      fwChecks[dg.serial] = { current: dg.fw_version, latest: null, available: false };
      api
        .dongleFwCheck(dg.serial)
        .then((c) => (fwChecks[dg.serial] = c))
        .catch(() => {
          /* offline or rate-limited; the badge just doesn't appear */
        });
    }
  }

  // Upsert connected devices (that have an ECID) into the persistent seen-device
  // history — one deduped row per Mac, enriched as it moves through modes.
  function recordSeen(list: Device[]) {
    if (!historyEnabled) return;
    const nowIso = new Date().toISOString();
    const rows: SeenDevice[] = list
      .filter((d) => d.ecid)
      .map((d) => ({
        ecid: d.ecid,
        serial_number: serialFor(d),
        model_identifier: d.identifier,
        name: d.name,
        chip: d.chip || null,
        board: d.board || null,
        mode: d.mode,
        port: d.port?.location ?? null,
        first_seen: nowIso,
        last_seen: nowIso,
      }));
    if (rows.length) api.recordSeenDevices(rows).catch(() => {});
  }
  async function loadSeen() {
    try {
      seenDevices = await api.listSeenDevices();
    } catch {
      /* seen-list hiccups are fine */
    }
  }

  // Only DFU-capable hosts use the privileged helper; elsewhere the trigger
  // isn't offered, so its approval state is irrelevant.
  async function refreshHelper() {
    if (!canTrigger) return;
    try {
      helperState = await api.helperStatus();
    } catch {
      /* leave the last known state */
    }
  }

  async function loadHistory() {
    try {
      history = await api.historyList();
    } catch {
      /* history read hiccups are fine */
    }
  }

  // Log a device to the persistent history, de-bounced per session so a Mac
  // idling in recovery isn't recorded on every poll.
  async function recordDevice(d: Device, status: string) {
    if (!historyEnabled) return;
    try {
      await api.recordCapture({
        serial_number: d.serial_number,
        ecid: d.ecid,
        model_identifier: d.identifier,
        name: d.name,
        mode: d.mode,
        status,
        timestamp_rfc3339: new Date().toISOString(),
      });
      await loadHistory();
    } catch {
      /* recording is best-effort */
    }
  }

  // Passively capture any Mac that shows up in recovery/booted with a real
  // hardware serial — the history log fills itself.
  $effect(() => {
    if (!historyEnabled) return;
    for (const d of devices) {
      if (!d.serial_number) continue;
      if (d.mode !== "recovery" && d.mode !== "booted") continue;
      const key = `${d.serial_number}|${d.mode}`;
      if (recorded.has(key)) continue;
      recorded.add(key);
      void recordDevice(d, "captured");
    }
  });

  // The best value to encode for a device: its hardware serial, else ECID, else
  // the raw USB serial string. `null` when the device exposes nothing.
  // The QR encodes the hardware serial for asset tracking; no serial, no QR
  // (an ECID QR isn't useful to scan into inventory).
  function qrOf(d: Device): { value: string; label: string } | null {
    const s = serialFor(d);
    return s ? { value: s, label: "Hardware serial" } : null;
  }

  async function showQr(value: string, label = "Hardware serial") {
    qrSerial = value;
    qrLabel = label;
    qrSvg = "";
    copied = false;
    try {
      qrSvg = await api.serialQrSvg(value);
    } catch {
      qrSvg = "";
    }
  }
  function closeQr() {
    qrSerial = null;
    qrSvg = "";
  }
  // Generate (once, cached) the QR SVG for a value shown inline in the list.
  async function ensureQr(value: string) {
    if (!value || qrCache[value] !== undefined) return;
    qrCache[value] = ""; // mark pending so we only fetch once
    try {
      qrCache[value] = await api.serialQrSvg(value);
    } catch {
      qrCache[value] = "";
    }
  }
  $effect(() => {
    if (!showQrInList) return;
    for (const d of devices) {
      const q = qrOf(d);
      if (q) ensureQr(q.value);
    }
  });
  async function copySerial() {
    if (!qrSerial) return;
    try {
      await navigator.clipboard.writeText(qrSerial);
      copied = true;
      setTimeout(() => (copied = false), 1200);
    } catch {
      /* clipboard may be unavailable */
    }
  }

  async function clearHistory() {
    confirmingClearHistory = false;
    await api.historyClear();
    await loadHistory();
  }

  async function doExportCsv() {
    try {
      await exportHistoryCsv();
    } catch {
      /* export cancelled or failed */
    }
  }

  async function doExportDevices() {
    try {
      if (devSubtab === "history") await exportSeenCsv();
      else await exportDevicesCsv();
    } catch {
      /* export cancelled or failed */
    }
  }
  // Open a connected device in the Restore pane.
  function openInRestore(d: Device) {
    selectedKey = ecidFor(d) ?? d.serial;
    logFollow = true;
    tab = "restore";
  }

  // ---- restore jobs ----
  async function loadJobs() {
    try {
      jobs = await api.listRestoreJobs();
    } catch {
      /* jobs read hiccups are fine */
    }
  }
  function upsertJob(j: JobView) {
    const i = jobs.findIndex((x) => x.id === j.id);
    if (i >= 0) jobs[i] = j;
    else jobs = [...jobs, j];
    // Track elapsed time across the job's lifecycle (reset on re-queue/restart).
    if (j.status === "queued") {
      delete jobStart[j.id];
      delete jobEnd[j.id];
    } else if (j.status === "running" && jobStart[j.id] === undefined) {
      jobStart[j.id] = Date.now();
    } else if (
      (j.status === "done" || j.status === "failed" || j.status === "canceled") &&
      jobEnd[j.id] === undefined
    ) {
      jobEnd[j.id] = Date.now();
    }
    // Log a finished restore to history once (best-effort; enrich from devices).
    // Also log a failed restore when the key was still obliterated, so a wipe
    // that completed before a later failure is captured for the refurb audit.
    const wiped = j.obliteration === "confirmed" || j.obliteration === "failed";
    const shouldRecord = j.status === "done" || (j.status === "failed" && wiped);
    if (shouldRecord && historyEnabled && !recordedJobs.has(j.id)) {
      recordedJobs.add(j.id);
      const d = devices.find((x) => x.ecid === j.ecid);
      void api
        .recordCapture({
          serial_number: d?.serial_number ?? null,
          ecid: j.ecid,
          model_identifier: d?.identifier ?? null,
          name: j.name,
          mode: d?.mode ?? "restore",
          status: j.status === "done" ? "restored" : "restore_failed",
          timestamp_rfc3339: new Date().toISOString(),
          obliteration: j.obliteration ?? null,
          checkpoints_json: j.checkpoints_json ?? null,
          checkpoints_raw: j.checkpoints_raw ?? null,
        })
        .then(loadHistory)
        .catch(() => {});
    }
  }
  function onLogScroll() {
    if (!logEl) return;
    // "At the bottom" (within a small slack) means keep following the tail.
    logFollow = logEl.scrollHeight - logEl.scrollTop - logEl.clientHeight < 24;
  }
  function jumpToLive() {
    logFollow = true;
    if (logEl) logEl.scrollTop = logEl.scrollHeight;
  }
  // Auto-scroll the inline log to the tail as new lines arrive, while following.
  $effect(() => {
    if (!selectedJob || !logEl) return;
    void (jobLogs[selectedJob.id]?.length ?? 0); // re-run when new lines land
    if (logFollow) logEl.scrollTop = logEl.scrollHeight;
  });

  function fmtElapsed(j: JobView): string {
    const start = jobStart[j.id];
    if (start === undefined) return "—";
    const end = jobEnd[j.id] ?? now;
    const secs = Math.max(0, Math.floor((end - start) / 1000));
    const m = Math.floor(secs / 60);
    const s = secs % 60;
    return `${m}:${String(s).padStart(2, "0")}`;
  }
  // ", 1:23" after a label, or nothing before the job has started.
  function elapsedSuffix(j: JobView): string {
    return jobStart[j.id] === undefined ? "" : `, ${fmtElapsed(j)}`;
  }

  // Remember a serial harvested from a restore's log, keyed by the job's ECID,
  // and persist it — this is the one path that captures a Mac only ever seen in
  // DFU (its serial shows up once restored boots the ramdisk).
  function captureRestoreSerial(jobId: number, serial: string) {
    const job = jobs.find((j) => j.id === jobId);
    if (!job?.ecid || !serial) return;
    serialByEcid.set(job.ecid, serial);
    if (!historyEnabled) return;
    const nowIso = new Date().toISOString();
    void api
      .recordSeenDevices([
        {
          ecid: job.ecid,
          serial_number: serial,
          model_identifier: null,
          name: job.name,
          chip: null,
          board: null,
          mode: "restore",
          port: null,
          first_seen: nowIso,
          last_seen: nowIso,
        },
      ])
      .catch(() => {});
  }

  async function cancelJob(id: number) {
    try {
      await api.cancelRestore(id);
    } catch {
      /* ignore */
    }
  }
  async function restartJob(id: number) {
    try {
      await api.restartRestore(id);
    } catch {
      /* ignore */
    }
  }
  // Dismiss a finished job: the row reverts to plain device state, or vanishes
  // entirely if the Mac is no longer cabled.
  async function clearJob(id: number) {
    try {
      await api.clearRestoreJob(id);
    } catch {
      return;
    }
    jobs = jobs.filter((j) => j.id !== id);
    delete jobLogs[id];
    delete jobStart[id];
    delete jobEnd[id];
  }
  async function toggleAutoDfu() {
    autoDfu = !autoDfu;
    try {
      await api.setAutoDfu(autoDfu);
    } catch {
      /* persistence best-effort */
    }
  }
  async function openConfigurator() {
    configuratorErr = "";
    try {
      await api.openAppleConfigurator();
    } catch (e) {
      configuratorErr = String(e);
    }
  }
  async function autoEnterDfu(target: Device) {
    if (autoTriggering) return;
    autoTriggering = true;
    try {
      await api.triggerDfu(target);
      await refresh();
    } catch {
      /* best-effort; user can trigger manually */
    } finally {
      autoTriggering = false;
    }
  }
  // Auto-DFU: put a freshly detected booted/recovery Mac into DFU without a
  // click (de-bounced per device). A Mac behind a dongle is triggered over the
  // dongle on any host; a directly-cabled one needs the approved host helper.
  // An iPhone or iPad in recovery is already ready to restore.
  $effect(() => {
    if (!autoDfu || running || autoTriggering) return;
    const hostReady = canTrigger && helperState === "enabled";
    const target = devices.find(
      (d) =>
        (d.mode === "booted" || d.mode === "recovery") &&
        !d.ios &&
        !autoTriggered.has(d.serial) &&
        (d.via_dongle ? true : hostReady),
    );
    if (!target) return;
    autoTriggered.add(target.serial);
    void autoEnterDfu(target);
  });

  const JOB_COLOR: Record<string, string> = {
    queued: "var(--mut)",
    running: "var(--acc)",
    done: "var(--ok)",
    failed: "var(--danger)",
    canceled: "var(--fnt)",
  };
  // The status tag for a roster row: the restore job's state takes precedence
  // over the device's USB mode.
  function rowTag(r: RosterRow): { label: string; color: string } {
    const j = r.job;
    if (j && (j.status === "running" || j.status === "queued")) return { label: "Restoring", color: JOB_COLOR.running };
    if (j && j.status === "done") return { label: "Done", color: JOB_COLOR.done };
    if (j && j.status === "failed") return { label: "Failed", color: JOB_COLOR.failed };
    if (j && j.status === "canceled") return { label: "Canceled", color: JOB_COLOR.canceled };
    if (r.device) return { label: modeInfo(r.device).label, color: MODE_COLOR[r.device.mode] };
    if (pendingRecovery && r.ecid === pendingRecovery.ecid) return { label: "Rebooting", color: "var(--alt)" };
    return { label: "—", color: "var(--mut)" };
  }
  function jobActive(j: JobView | null): boolean {
    return j != null && (j.status === "queued" || j.status === "running");
  }

  // Click-to-copy for table cells and whole rows, with a brief toast.
  let toast = $state("");
  let toastTimer: ReturnType<typeof setTimeout> | undefined;
  function copy(text: string) {
    const t = (text ?? "").trim();
    if (!t || t === "—") return;
    navigator.clipboard
      ?.writeText(t)
      .then(() => {
        toast = `Copied ${t}`;
        clearTimeout(toastTimer);
        toastTimer = setTimeout(() => (toast = ""), 1100);
      })
      .catch(() => {});
  }
  function deviceLine(d: Device): string {
    const id = d.identifier ? ` (${d.identifier})` : "";
    return [d.serial_number ?? "—", `${d.name}${id}`, d.ecid || "—", d.mode, d.port?.location ?? "—"].join("\t");
  }
  function historyLine(h: HistoryEntry): string {
    return [fmtTime(h.timestamp_rfc3339), h.serial_number ?? "—", h.model_identifier ?? h.name, h.ecid || "—", h.mode, h.status].join("\t");
  }

  function fmtTime(rfc: string): string {
    const d = new Date(rfc);
    return isNaN(d.getTime()) ? rfc : d.toLocaleString();
  }

  onMount(() => {
    api.hostCanTrigger().then((v) => {
      canTrigger = v;
      refreshHelper();
    });
    api.manualInstructions().then((v) => (manual = v));
    api.cacheInfo().then((v) => (cache = v)).catch(() => {});
    api.historyEnabled().then((v) => {
      historyEnabled = v;
      if (v) loadHistory();
      else if (tab !== "restore") tab = "restore";
    }).catch(() => {});
    api.getSettings().then((s) => (autoDfu = s.auto_dfu)).catch(() => {});
    getVersion().then((v) => (appVersion = v)).catch(() => {});
    checkForUpdates();
    refresh();
    refreshDongles();
    loadJobs();
    if (historyEnabled) loadSeen();
    now = Date.now();
    const clock = setInterval(() => (now = Date.now()), 1000);
    const poll = setInterval(() => {
      if (phase === "idle") {
        refresh();
        refreshDongles();
        refreshHelper();
      }
    }, 2000);
    const unlisten = onProgress(handleProgress);
    const unlistenFw = onDongleFwProgress((p) => {
      if (p.serial === fwUpdating) fwProgress = Math.round((p.staged / p.total) * 100);
    });
    const unlistenJob = onRestoreJobUpdate(upsertJob);
    const unlistenJobLog = onRestoreJobLog((l) => {
      const cur = jobLogs[l.id] ?? [];
      jobLogs[l.id] = [...cur.slice(-800), l.line];
      // idevicerestore logs the hardware serial mid-restore (from restored);
      // harvest it and remember it by ECID, since DFU never exposes it.
      const m = l.line.match(/device serial number is (\S+)/i);
      if (m) captureRestoreSerial(l.id, m[1]);
    });
    return () => {
      clearInterval(poll);
      clearInterval(clock);
      unlisten.then((u) => u());
      unlistenFw.then((u) => u());
      unlistenJob.then((u) => u());
      unlistenJobLog.then((u) => u());
    };
  });

  function select(key: string) {
    if (running) return;
    selectedKey = key;
    logFollow = true;
    resetAction();
  }
  function resetAction() {
    phase = "idle";
    active = null;
    firmware = null;
    error = "";
    confirming = false;
  }

  // Windows: bind WinUSB so restorekit can open the cabled Mac. Mirrors the
  // macOS helper-approval flow — a one-time setup behind a single prompt.
  function openDriverSetup() {
    driverError = "";
    driverDone = false;
    settingUpDriver = true;
  }
  async function runDriverSetup() {
    driverBusy = true;
    driverError = "";
    try {
      await api.setupDriver();
      driverDone = true;
      await refresh(); // driver_ready should now flip to true
      setTimeout(() => {
        settingUpDriver = false;
        driverDone = false;
      }, 1400);
    } catch (e) {
      driverError = String(e);
    } finally {
      driverBusy = false;
    }
  }

  async function enterDfu() {
    if (!selected) return;
    error = "";
    const dongle = selected.via_dongle;
    busy = "Triggering DFU…";
    try {
      const dfuDev = await api.triggerDfu(selected);
      await refresh();
      if (dfuDev) selectedKey = dfuDev.ecid || dfuDev.serial;
    } catch (e) {
      // The host helper needs one-time approval; the dongle path never does.
      if (!dongle && String(e).includes(APPROVAL_REQUIRED)) requestApproval("dfu");
      else error = String(e);
    } finally {
      busy = "";
    }
  }

  async function rebootTarget() {
    if (!selected) return;
    error = "";
    const dongle = selected.via_dongle;
    busy = "Rebooting…";
    try {
      await api.rebootTarget(selected);
      await refresh();
    } catch (e) {
      if (!dongle && String(e).includes(APPROVAL_REQUIRED)) requestApproval("reboot");
      else error = String(e);
    } finally {
      busy = "";
    }
  }

  // Dongle actions are plain USB — no helper/approval, works on any host OS.
  async function dongleDfu(serial: string) {
    error = "";
    dongleBusy = serial;
    try {
      await api.dongleDfu(serial);
      await refresh();
      await refreshDongles();
    } catch (e) {
      error = String(e);
    } finally {
      dongleBusy = "";
    }
  }

  async function dongleReboot(serial: string) {
    error = "";
    dongleBusy = serial;
    try {
      await api.dongleReboot(serial);
      await refresh();
      await refreshDongles();
    } catch (e) {
      error = String(e);
    } finally {
      dongleBusy = "";
    }
  }

  async function dongleReplug(serial: string) {
    error = "";
    dongleBusy = serial;
    try {
      await api.dongleReplug(serial);
      await refresh();
      await refreshDongles();
    } catch (e) {
      error = String(e);
    } finally {
      dongleBusy = "";
    }
  }

  // Stream the latest published firmware onto the dongle; it verifies,
  // reboots, and its bootloader swaps the image in (rolling back on failure).
  async function dongleFwUpdate(serial: string) {
    error = "";
    fwUpdating = serial;
    fwProgress = 0;
    try {
      await api.dongleFwUpdate(serial);
      delete fwChecks[serial]; // re-check against the new version
      await refreshDongles();
    } catch (e) {
      error = String(e);
    } finally {
      fwUpdating = "";
    }
  }

  function requestApproval(which: "dfu" | "reboot") {
    pendingTrigger = which;
    approvalNote = "";
    openedSettings = false;
    needsApproval = true;
  }

  // Open the approval screen proactively (from the setup banner), with no
  // trigger queued behind it.
  function setupHelper() {
    pendingTrigger = null;
    approvalNote = "";
    approved = false;
    openedSettings = false;
    needsApproval = true;
  }

  // While the approval screen is open, watch for the helper flipping to enabled
  // (the user toggled it in System Settings) and celebrate without them having
  // to click anything.
  $effect(() => {
    if (!needsApproval || approved) return;
    const iv = setInterval(async () => {
      let s = "";
      try {
        s = await api.helperStatus();
      } catch {
        return;
      }
      helperState = s;
      if (s === "enabled") {
        clearInterval(iv);
        onApproved();
      }
    }, 1200);
    return () => clearInterval(iv);
  });

  async function onApproved() {
    if (approved) return;
    approved = true;
    approvalNote = "";
    try {
      await api.focusApp(); // surface over System Settings
    } catch {
      /* focus is best-effort */
    }
    const which = pendingTrigger;
    pendingTrigger = null;
    // Let the success state read for a beat, then continue any queued trigger.
    setTimeout(async () => {
      needsApproval = false;
      approved = false;
      openedSettings = false;
      if (which === "dfu") await enterDfu();
      else if (which === "reboot") await rebootTarget();
    }, 1500);
  }

  async function openHelperSettings() {
    approvalNote = "";
    openedSettings = true;
    try {
      await api.approveHelper();
    } catch (e) {
      approvalNote = String(e);
    }
  }

  function closeApproval() {
    needsApproval = false;
    pendingTrigger = null;
    openedSettings = false;
  }

  async function beginRestore() {
    if (!selected) return;
    error = "";
    active = selected;
    if (ipswPath) {
      confirming = true;
      return;
    }
    if (!selected.identifier) {
      error = "This model isn't recognized, so firmware can't be resolved. Pick a local IPSW.";
      phase = "error";
      return;
    }
    phase = "resolving";
    try {
      firmware = await api.resolveFirmware(selected.identifier, osVersion);
      phase = "idle";
      confirming = true;
    } catch (e) {
      error = String(e);
      phase = "error";
    }
  }

  async function runRestore() {
    confirming = false;
    if (!active) return;
    try {
      let ipsw = ipswPath;
      if (!ipsw && firmware) {
        dl = { received: 0, total: firmware.size, cached: false, verifying: false };
        phase = "downloading";
        ipsw = await api.downloadFirmware(firmware);
      }
      if (!ipsw) throw new Error("no firmware to restore");
      // A running iPhone or iPad goes to recovery mode only now, with its
      // firmware in hand: iBoot reboots out of recovery after 15 idle minutes.
      if (active.restore_via_recovery) {
        phase = "idle";
        await takeToRecovery(active);
      }
      // Hand the restore to the parallel job queue (its own process). It shows up
      // live in the roster and detail; several can run at once.
      await api.enqueueRestore(ipsw, active.ecid, active.name, restoreMode);
      api.cacheInfo().then((v) => (cache = v)).catch(() => {});
      selectedKey = active.ecid || active.serial;
      logFollow = true;
      resetAction();
      await loadJobs();
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
      phase = "error";
    }
  }

  async function downloadOnly() {
    if (!selected?.identifier) return;
    error = "";
    active = selected;
    phase = "resolving";
    try {
      firmware = await api.resolveFirmware(selected.identifier, osVersion);
      dl = { received: 0, total: firmware.size, cached: false, verifying: false };
      phase = "downloading";
      await api.downloadFirmware(firmware);
      phase = "done";
      api.cacheInfo().then((v) => (cache = v)).catch(() => {});
    } catch (e) {
      error = String(e);
      phase = "error";
    }
  }

  async function enterRecovery() {
    if (!selected?.ecid) return;
    error = "";
    try {
      await takeToRecovery(selected);
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    }
  }

  // Ask a running iPhone or iPad to reboot into recovery, where it's ready to
  // restore. While it asks its user to trust this computer, keep asking until
  // they answer; then wait for it to show up in recovery.
  async function takeToRecovery(d: Device) {
    busy = `Asking the ${d.kind} to reboot into recovery mode…`;
    const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
    try {
      const trustDeadline = Date.now() + 120_000;
      for (;;) {
        try {
          await api.enterRecovery(d.ecid, supervisorPath, supervisorNeedsPassword ? supervisorPassword : null);
          break;
        } catch (e) {
          if (!String(e).includes(TRUST_PENDING)) throw e;
          if (Date.now() > trustDeadline) throw new Error(`The ${d.kind} didn't answer the Trust prompt. Try again.`);
          busy = `Tap Trust on the ${d.kind} and enter its passcode…`;
          await sleep(2000);
        }
      }
      pendingRecovery = {
        ecid: d.ecid,
        name: selectedRow?.name ?? d.name,
        index: Math.max(0, roster.findIndex((r) => r.ecid === d.ecid)),
      };
      selectedKey = d.ecid;
      busy = `Waiting for the ${d.kind} to show up in recovery mode…`;
      const deadline = Date.now() + 90_000;
      while (Date.now() < deadline) {
        await refresh();
        if (devices.some((x) => x.ecid === d.ecid && x.mode === "recovery")) {
          selectedKey = d.ecid;
          return;
        }
        await sleep(2000);
      }
      throw new Error(`The ${d.kind} accepted the request but didn't show up in recovery mode.`);
    } finally {
      pendingRecovery = null;
      busy = "";
    }
  }

  async function chooseSupervisor() {
    const p = await pickSupervisor();
    if (p) {
      supervisorPath = p;
      supervisorPassword = "";
    }
  }

  async function chooseIpsw() {
    const p = await pickIpsw();
    if (p) ipswPath = p;
  }

  async function clearCache() {
    confirmingClear = false;
    await api.clearCache();
    cache = await api.cacheInfo();
  }
</script>

<div class="app">
  {#snippet copyicon()}<svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="9" y="9" width="11" height="11" rx="1.5" /><path d="M5 15V5.5A1.5 1.5 0 0 1 6.5 4H16" /></svg>{/snippet}
  <!-- titlebar -->
  <div class="titlebar" data-tauri-drag-region>
    <div class="tbside" data-tauri-drag-region>
      <div class="brand">
        <svg viewBox="0 0 32 32" width="15" height="15" aria-hidden="true">
          <rect x="7" y="7" width="18" height="18" rx="3" fill="none" stroke="var(--ink)" stroke-width="1.8" />
          <path d="M4 16 H10 L12.2 11 L16 21 L19 16 H28" fill="none" stroke="var(--acc)" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" />
        </svg>
        <span class="name">restorekit</span>
      </div>
    </div>
    <span class="seg tabs">
      <button class="segbtn" class:on={tab === "restore"} onclick={() => (tab = "restore")}>Restore</button>
      <button class="segbtn" class:on={tab === "list"} onclick={() => (tab = "list")}>Devices</button>
      {#if dongles.length}
        <button class="segbtn" class:on={tab === "dongles"} onclick={() => (tab = "dongles")}>Dongles</button>
      {/if}
      {#if historyEnabled}
        <button class="segbtn" class:on={tab === "history"} onclick={() => { tab = "history"; loadHistory(); }}>History</button>
      {/if}
    </span>
    <div class="tbside right" data-tauri-drag-region>
      {#if tab === "restore"}
        <span class="seg viewseg">
          <button class="segbtn" class:on={restoreView === "detail"} onclick={() => (restoreView = "detail")}>Detail</button>
          <button class="segbtn" class:on={restoreView === "list"} onclick={() => (restoreView = "list")}>List</button>
        </span>
      {/if}
      <span class="host">
        <span class="hostdot" style="background:{canTrigger ? 'var(--acc)' : 'var(--fnt)'}"></span>
        {hostLabel}
      </span>
    </div>
  </div>

  <!-- setup banner -->
  {#if showBanner}
    <div class="banner">
      <span class="bandot"></span>
      <div class="banmsg"><b>One-time setup.</b> Approve the DFU helper so triggering works without a password.</div>
      <button class="btn primary sm" onclick={setupHelper}>Set up helper</button>
    </div>
  {/if}

  {#if tab === "restore" && restoreView === "detail"}
  <div class="body">
    <!-- roster: connected devices + restore jobs, unified -->
    <aside class="roster">
      <div class="roster-head"><span>Targets</span><span class="count">{roster.length}</span></div>
      {#if roster.length}
        {#each roster as r (r.key)}
          {@const tag = rowTag(r)}
          <button
            class="row"
            class:sel={r.key === selectedRow?.key && !running}
            onclick={() => select(r.key)}
          >
            <span class="mode" style="color:{tag.color}">{tag.label}</span>
            <span class="rowmeta">
              <span class="rowname">{r.name}</span>
              {#if jobActive(r.job)}
                <span class="minibar"><span class="minifill" style="width:{Math.max(3, Math.min(100, r.job?.progress ?? 0))}%; background:{tag.color}"></span></span>
                <span class="rowsub">{r.job?.step}{r.job ? elapsedSuffix(r.job) : ""}</span>
              {:else if r.job && r.job.status !== "queued"}
                <span class="rowsub" style="color:{tag.color}">{r.job.status}{r.job.status === "failed" && r.job.message ? `: ${r.job.message}` : ""}</span>
              {:else}
                <span class="rowsub">{r.ecid || (r.device ? r.device.serial : "—")}</span>
              {/if}
            </span>
          </button>
        {/each}
      {:else}
        <div class="roster-empty"><span class="pulse"></span><span>No devices</span></div>
      {/if}
    </aside>

    <!-- detail -->
    <section class="detail">
      {#if phase === "resolving" || phase === "downloading"}
        <div class="pane">
          <div class="eyebrow">{active?.name ?? selected?.name ?? ""}</div>
          <h2>{progress.title}</h2>
          <div class="prow">
            <span class="plabel">{progress.label}</span>
            <span class="ppct">{Math.round(progress.pct)}%</span>
          </div>
          <div class="pbar"><div class="pfill" style="width:{Math.max(2, Math.min(100, progress.pct))}%"></div></div>
          {#if progress.sub}<div class="psub">{progress.sub}</div>{/if}
        </div>
      {:else if phase === "done"}
        <div class="hero">
          <div class="eyebrow ok">Downloaded</div>
          <div class="badge ok">
            <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M5 12.5 L10 17.5 L19 6.5" /></svg>
          </div>
          <h1>Firmware ready.</h1>
          <p class="lede">The matching firmware is cached and ready to restore.</p>
          <button class="btn" onclick={resetAction}>Back to devices</button>
        </div>
      {:else if phase === "error"}
        <div class="pane">
          <div class="eyebrow danger">Failed</div>
          <pre class="log danger">{error}</pre>
          <button class="btn" onclick={resetAction}>Back</button>
        </div>
      {:else if roster.length === 0}
        <div class="hero">
          <div class="badge"><span class="pulse"></span></div>
          <div class="empty-title">No Apple devices connected</div>
          <p class="lede">Cable a Mac to this host's DFU port, or an iPhone or iPad to any port. restorekit detects it the moment it enumerates.</p>
        </div>
      {:else if selectedRow}
        <div class="pane">
          {#if selectedJob}
            <div class="eyebrow" style="color:{JOB_COLOR[selectedJob.status] ?? 'var(--acc)'}">
              {restoring ? `Restoring, ${selectedJob.step.toLowerCase()}` : selectedJob.status}
            </div>
          {:else if selected}
            <div class="eyebrow" style="color:{MODE_COLOR[selected.mode]}">
              {modeInfo(selected).label}, {modeInfo(selected).hint}
            </div>
          {:else if pendingRecovery && selectedRow.ecid === pendingRecovery.ecid}
            <div class="eyebrow" style="color:var(--alt)">Rebooting into recovery mode</div>
          {/if}
          <h1 class="dtitle">
            {selectedRow.name}
            {#if selected?.identifier}<span class="dparen">({selected.identifier})</span>{/if}
          </h1>

          {#if selected && mMode !== "none"}
            <div class="spec">
              <div class="k">Identifier</div><div class="v"><button class="cellcopy mono" onclick={() => copy(selected.identifier ?? "")}>{selected.identifier ?? "—"}</button></div>
              {#if serialFor(selected)}
                <div class="k">Serial</div><div class="v"><button class="cellcopy mono" onclick={() => copy(serialFor(selected) ?? "")}>{serialFor(selected)}</button></div>
              {/if}
              <div class="k">Chip, board</div><div class="v"><button class="cellcopy mono" onclick={() => copy(`${selected.chip} ${selected.board}`.trim())}>{selected.chip || "—"} {selected.board || "—"}</button></div>
              <div class="k">ECID</div><div class="v"><button class="cellcopy mono" onclick={() => copy(selected.ecid ?? "")}>{selected.ecid || "—"}</button></div>
              {#if selected.srtg}
                <div class="k">iBoot</div><div class="v"><button class="cellcopy mono" onclick={() => copy(selected.srtg ?? "")}>{selected.srtg}</button></div>
              {/if}
              <!-- DFU trigger routing (port, hub, dongle) is for Macs: an
                   iPhone or iPad reaches recovery over USB from any port. -->
              {#if !selected.ios}
              {#if selected.port}
                <div class="k">Port</div>
                <div class="v">
                  <button class="cellcopy" onclick={() => copy(selected.port?.location ?? "")}>{selected.port.location ?? "unknown"}</button>
                  {#if selected.host_dfu_capable}<span class="tag ok">DFU port</span>{:else if selected.via_dongle}<span class="tag ok">via dongle</span>{:else if selected.connection === "hub"}<span class="tag">via hub</span>{:else}<span class="tag">not DFU</span>{/if}
                </div>
              {/if}
              {#if selected.via_dongle}
                <div class="k">Connection</div>
                <div class="v">through dongle <button class="cellcopy" onclick={() => copy(selected.via_dongle ?? "")}>{selected.via_dongle}</button></div>
              {:else if selected.connection === "hub"}
                <div class="k">Connection</div>
                <div class="v">behind a USB hub, so this computer can't trigger DFU</div>
              {/if}
              {/if}
            </div>
          {:else if selectedRow.ecid}
            <div class="spec">
              <div class="k">ECID</div><div class="v"><button class="cellcopy mono" onclick={() => copy(selectedRow.ecid ?? "")}>{selectedRow.ecid}</button></div>
              <div class="k">State</div><div class="v">{pendingRecovery?.ecid === selectedRow.ecid ? "off USB while it reboots into recovery mode" : "disconnected (restoring or rebooting)"}</div>
            </div>
          {/if}

          {#if error}<p class="err">{error}</p>{/if}
          {#if busy}<p class="busy">{busy}</p>{/if}

          {#if selectedJob}
            <div class="block">
              <div class="prow">
                <span class="plabel">{restoring ? selectedJob.step : selectedJob.status}</span>
                <span class="ppct">{Math.round(selectedJob.progress)}%{elapsedSuffix(selectedJob)}</span>
              </div>
              <div class="pbar"><div class="pfill" style="width:{Math.max(2, Math.min(100, selectedJob.progress))}%; background:{JOB_COLOR[selectedJob.status] ?? 'var(--acc)'}"></div></div>
              {#if restoring}
                <p class="psub">Bar is the current step, not the whole restore. Don't disconnect or reboot the target.</p>
              {:else if selectedJob.status === "failed"}
                <p class="err">{selectedJob.message || "Restore failed."}</p>
              {:else if selectedJob.status === "done"}
                <p class="psub" style="color:var(--ok)">Restored. The target is booting to Setup Assistant.</p>
              {:else if selectedJob.status === "canceled"}
                <p class="psub">Canceled.</p>
              {/if}

              <div class="joblog-wrap">
                <pre class="log joblog" bind:this={logEl} onscroll={onLogScroll}>{(jobLogs[selectedJob.id] ?? []).join("\n") || "Waiting for log output…"}</pre>
                {#if !logFollow}
                  <button class="livebtn" onclick={jumpToLive}>Jump to live ↓</button>
                {/if}
              </div>

              <div class="actions">
                {#if restoring}
                  <button class="btn danger" onclick={() => cancelJob(selectedJob.id)}>Cancel restore</button>
                {:else}
                  <button class="btn primary" onclick={() => restartJob(selectedJob.id)}>Restart</button>
                  <button class="btn" onclick={() => clearJob(selectedJob.id)}>Clear</button>
                {/if}
              </div>
            </div>
          {:else if selected}
            {#snippet restoreOptions()}
            <div class="opts">
              <div class="opt">
                <span class="ok-label">{osName(selected.identifier) ?? "OS"} ver.</span>
                <input class="field" placeholder="latest signed" bind:value={osVersion} />
              </div>
              <div class="opt">
                <span class="ok-label">Local IPSW</span>
                <span class="field pick">
                  <button class="pickbtn" class:set={ipswPath} onclick={chooseIpsw}>
                    {ipswPath ? ipswPath.split("/").pop() : "— none —"}
                  </button>
                  {#if ipswPath}
                    <button class="browse" title="Use downloaded firmware instead" onclick={() => (ipswPath = null)}>clear ×</button>
                  {:else}
                    <button class="browse" onclick={chooseIpsw}>browse</button>
                  {/if}
                </span>
              </div>
              {#if !selected.ios}
              <div class="opt">
                <span class="ok-label">Mode</span>
                <span class="seg">
                  <button class="segbtn" class:on={restoreMode === "restore"} onclick={() => (restoreMode = "restore")}>Erase &amp; restore</button>
                  <button class="segbtn" class:on={restoreMode === "revive"} onclick={() => (restoreMode = "revive")}>Revive</button>
                  <button class="segbtn" class:on={restoreMode === "obliterate"} onclick={() => (restoreMode = "obliterate")}>Obliterate</button>
                </span>
              </div>
              {/if}
              {#if restoreMode === "obliterate"}
                <p class="opt-note">Destroys the encryption key and stops. The {selected.kind} is left wiped with no OS. Fast decommissioning wipe; run Erase &amp; restore afterward to make it usable.</p>
              {/if}
            </div>
            {/snippet}
            {#if mMode === "restore"}
            {@render restoreOptions()}

            <div class="actions">
              <button class="btn primary" onclick={beginRestore}>{RESTORE_MODE_LABEL[restoreMode]}</button>
              <button class="btn" onclick={downloadOnly} disabled={!selected.identifier || !!ipswPath}>Download only</button>
              <button class="btn ghost" onclick={rebootTarget} disabled={!!busy}>Reboot</button>
            </div>
          {:else if mMode === "usb"}
            <div class="notice">
              <div class="notice-body">
                restorekit needs USB access to this {selected.kind} once before it can restore. It binds the WinUSB driver behind a single Windows prompt.
              </div>
              <button class="btn primary" onclick={openDriverSetup}>Set up USB access</button>
            </div>
          {:else if mMode === "recovery"}
            <div class="block">
              <p class="lede">Restore needs recovery mode. restorekit downloads the firmware first, then asks this {selected.kind} to reboot into recovery mode over USB. If it doesn't trust this computer yet, tap Trust on it when asked.</p>
              {@render restoreOptions()}
              <div class="actions">
                <button class="btn primary" onclick={beginRestore} disabled={!!busy}>Erase &amp; restore</button>
                <button class="btn" onclick={downloadOnly} disabled={!selected.identifier || !!ipswPath || !!busy}>Download only</button>
                <button class="btn ghost" onclick={enterRecovery} disabled={!!busy}>Only enter recovery mode</button>
              </div>
              <details class="more" open={!!supervisorPath}>
                <summary>Supervised {selected.kind}? Skip the Trust prompt</summary>
                <div class="opts">
                  <div class="opt">
                    <span class="ok-label">Supervisor</span>
                    <span class="field pick">
                      <button class="pickbtn" class:set={supervisorPath} onclick={chooseSupervisor}>
                        {supervisorPath ? supervisorPath.split(/[\\/]/).pop() : "— none —"}
                      </button>
                      {#if supervisorPath}
                        <button class="browse" title="Pair without a supervision identity" onclick={() => { supervisorPath = null; supervisorPassword = ""; }}>clear ×</button>
                      {:else}
                        <button class="browse" onclick={chooseSupervisor}>browse</button>
                      {/if}
                    </span>
                  </div>
                  {#if supervisorNeedsPassword}
                    <div class="opt">
                      <span class="ok-label">Password</span>
                      <input class="field" type="password" placeholder="PKCS #12 password" bind:value={supervisorPassword} />
                    </div>
                  {/if}
                  <p class="opt-note quiet">A supervision identity (PEM, or PKCS #12 exported from Apple Configurator) pairs a device it supervises without the Trust prompt.</p>
                </div>
              </details>
            </div>
          {:else if mMode === "dfu"}
            <div class="block">
              {#if selected.via_dongle}
                <p class="lede">Restore needs DFU mode. This Mac is connected through dongle {selected.via_dongle}, so restorekit triggers DFU over the dongle. No password needed.</p>
              {:else}
                <p class="lede">Restore needs DFU mode. Put this Mac into DFU to continue. The trigger asks for permission once, and only that step runs as root.</p>
              {/if}
              <div class="actions">
                <button class="btn primary" onclick={enterDfu} disabled={!!busy}>{busy ? (selected.via_dongle ? "Triggering…" : "Authorizing…") : "Enter DFU mode"}</button>
                <button class="btn" onclick={rebootTarget} disabled={!!busy}>Reboot</button>
              </div>
            </div>
          {:else if mMode === "ios-manual"}
            <div class="block">
              {#if selected.mode === "mobile"}
                <p class="lede">The ECID for this {selected.kind} is unavailable. Reconnect it or put it into recovery mode manually.</p>
              {:else if selected.mode === "restore"}
                <p class="lede">This {selected.kind} is in restore mode. If a restore is running on it from the command line or another app, leave it until that finishes. Otherwise an interrupted restore left it here: restart it into recovery mode and it shows up ready to restore.</p>
              {:else}
                <p class="lede">This {selected.kind} is in {modeInfo(selected).label} mode, which restorekit can't restore from. Restart it into recovery mode and it shows up ready to restore.</p>
              {/if}
              <ul class="steps">
                <li>Keep it connected to this computer.</li>
                <li>Without a Home button: press and release volume up, press and release volume down, then hold the side (or top) button until the recovery screen appears.</li>
                <li>With a Home button: hold the Home button and the side (or top) button together until the recovery screen appears. On iPhone 7, hold volume down and the side button instead.</li>
              </ul>
            </div>
          {:else if selected.mode === "kis"}
            <div class="block">
              {#if isMac}
                <p class="lede">This Mac is in DFU over Debug USB, but restorekit couldn't read its identity. Usually another app has the device open (Chrome, Apple Configurator). Quit it, then reboot the Mac and put it back into DFU.</p>
              {:else}
                <p class="lede">This Mac is in DFU over Debug USB, but restorekit couldn't read its identity. Check USB access, then reboot the Mac and put it back into DFU.</p>
              {/if}
              <div class="actions">
                <button class="btn" onclick={rebootTarget} disabled={!!busy}>Reboot</button>
              </div>
            </div>
          {:else if mMode === "none"}
            <div class="block">
              <p class="lede">restorekit doesn't recognize this Apple device as a Mac, iPhone or iPad it can restore.</p>
            </div>
          {:else}
            <div class="block">
              <p class="lede">This host can't trigger DFU. Put the target into DFU by hand:</p>
              <pre class="log">{manual}</pre>
            </div>
            {/if}
          {/if}
        </div>
      {/if}
    </section>
  </div>
  {:else if tab === "restore"}
    <section class="tabview">
      <div class="tabhead"><span class="eyebrow">Targets ({roster.length})</span></div>
      {#if roster.length}
        <div class="dlist">
          {#each roster as r (r.key)}
            {@const tag = rowTag(r)}
            <div class="dcard">
              <div class="dcard-main">
                <div class="dcard-head">
                  <span class="mtag" style="color:{tag.color}">{tag.label}</span>
                  <span class="dcard-name">{r.name}</span>
                  {#if r.device?.identifier}<span class="dparen">({r.device.identifier})</span>{/if}
                </div>
                <div class="dcard-meta">
                  {#if r.device && serialFor(r.device)}<span>serial {serialFor(r.device)}</span>{/if}
                  <span>ecid {r.ecid ?? "—"}</span>
                  {#if r.device}<span>{modeInfo(r.device).label}{r.device.port?.location ? `, ${r.device.port.location}` : ""}{r.device.via_dongle ? ", via dongle" : ""}</span>{:else}<span>disconnected</span>{/if}
                </div>
                {#if r.job && jobActive(r.job)}
                  <div class="dcard-prog">
                    <span class="pbar"><span class="pfill" style="width:{Math.max(3, Math.min(100, r.job.progress))}%; background:{tag.color}"></span></span>
                    <span class="jobpct">{Math.round(r.job.progress)}%, {r.job.step}{elapsedSuffix(r.job)}</span>
                  </div>
                {:else if r.job && r.job.status !== "queued"}
                  <div class="dcard-meta"><span style="color:{tag.color}">{r.job.status}{r.job.status === "failed" && r.job.message ? `: ${r.job.message}` : ""}</span></div>
                {/if}
              </div>
              <div class="dcard-actions">
                {#if r.job && jobActive(r.job)}
                  <button class="btn danger sm" onclick={() => cancelJob(r.job!.id)}>Cancel</button>
                {:else if r.job}
                  <button class="btn sm" onclick={() => restartJob(r.job!.id)}>Restart</button>
                  <button class="btn ghost sm" onclick={() => clearJob(r.job!.id)}>Clear</button>
                {:else if r.device}
                  {@const dm = deviceMode(r.device)}
                  {#if dm === "restore"}
                    <button class="btn primary sm" disabled={!!busy} onclick={() => { selectedKey = r.key; beginRestore(); }}>Erase & restore</button>
                    <button class="btn ghost sm" disabled={!!busy} onclick={() => { selectedKey = r.key; rebootTarget(); }}>Reboot</button>
                  {:else if dm === "recovery"}
                    <button class="btn primary sm" disabled={!!busy} onclick={() => { selectedKey = r.key; beginRestore(); }}>Erase & restore</button>
                    <button class="btn ghost sm" disabled={!!busy} onclick={() => { selectedKey = r.key; enterRecovery(); }}>Enter recovery</button>
                  {:else if dm === "dfu"}
                    <button class="btn primary sm" disabled={!!busy} onclick={() => { selectedKey = r.key; enterDfu(); }}>Enter DFU</button>
                  {:else if dm === "usb"}
                    <button class="btn primary sm" onclick={() => { selectedKey = r.key; restoreView = "detail"; }}>Set up USB</button>
                  {/if}
                {/if}
                <button class="btn ghost sm" title="Full config + log" onclick={() => { select(r.key); restoreView = "detail"; }}>Open</button>
              </div>
            </div>
          {/each}
        </div>
      {:else}
        <div class="tabempty">No devices connected. Cable a Mac to this host's DFU port, or an iPhone or iPad to any port.</div>
      {/if}
    </section>
  {:else if tab === "list"}
    <section class="tabview">
      <div class="tabhead">
        <span class="seg">
          <button class="segbtn" class:on={devSubtab === "connected"} onclick={() => (devSubtab = "connected")}>Connected ({devices.length})</button>
          {#if historyEnabled}
            <button class="segbtn" class:on={devSubtab === "history"} onclick={() => { devSubtab = "history"; loadSeen(); }}>All seen ({seenDevices.length})</button>
          {/if}
        </span>
        <div class="grow"></div>
        {#if historyEnabled && devSubtab === "connected"}
          <button class="btn ghost sm" onclick={() => (showQrInList = !showQrInList)}>{showQrInList ? "Hide QR" : "Show QR"}</button>
        {/if}
        <button class="btn sm" onclick={doExportDevices} disabled={devSubtab === "history" ? !seenDevices.length : !devices.length}>Export CSV</button>
      </div>

      {#if devSubtab === "connected"}
        {#if devices.length}
          <table class="tbl">
            <thead>
              <tr><th>Serial</th><th>Model</th><th>ECID</th><th>Mode</th><th>Port</th>{#if showQrInList}<th>QR</th>{/if}<th></th></tr>
            </thead>
            <tbody>
              {#each devices as d}
                {@const s = serialFor(d)}
                {@const e = ecidFor(d)}
                {@const q = qrOf(d)}
                <tr>
                  <td><button class="cellcopy mono" onclick={() => copy(s ?? "")}>{s ?? "—"}</button></td>
                  <td>
                    <button class="cellcopy" onclick={() => copy(d.name)}>{d.name}</button>
                    {#if d.identifier}<button class="cellcopy mono cellsub" onclick={() => copy(d.identifier!)}>{d.identifier}</button>{/if}
                  </td>
                  <td><button class="cellcopy mono" onclick={() => copy(e ?? "")}>{e ?? "—"}</button></td>
                  <td><button class="cellcopy" onclick={() => copy(d.mode)}><span class="mtag" style="color:{MODE_COLOR[d.mode]}">{modeInfo(d).label}</span></button></td>
                  <td><button class="cellcopy" onclick={() => copy(d.port?.location ?? "")}>{d.port?.location ?? "—"}</button></td>
                  {#if showQrInList}
                    <td class="qrcell">{#if q && qrCache[q.value]}{@html qrCache[q.value]}{/if}</td>
                  {/if}
                  <td class="right nowrap">
                    <button class="iconbtn" title="Open in Restore" onclick={() => openInRestore(d)}>Open</button>
                    {#if historyEnabled && q}
                      <button class="iconbtn" title="Show QR" aria-label="Show QR" onclick={() => showQr(q.value, q.label)}>QR</button>
                    {/if}
                    <button class="iconbtn" title="Copy row" aria-label="Copy row" onclick={() => copy(deviceLine(d))}>{@render copyicon()}</button>
                  </td>
                </tr>
              {/each}
            </tbody>
          </table>
        {:else}
          <div class="tabempty">No devices connected.</div>
        {/if}
        <p class="tabnote">Serial capture works for a Mac, iPhone or iPad in recovery mode, and for booted Macs. DFU mode usually doesn't expose the hardware serial.</p>
      {:else if seenDevices.length}
        <table class="tbl">
          <thead>
            <tr><th>Serial</th><th>Model</th><th>ECID</th><th>Last mode</th><th>First seen</th><th>Last seen</th></tr>
          </thead>
          <tbody>
            {#each seenDevices as sd (sd.ecid)}
              <tr>
                <td><button class="cellcopy mono" onclick={() => copy(sd.serial_number ?? "")}>{sd.serial_number ?? "—"}</button></td>
                <td>
                  <button class="cellcopy" onclick={() => copy(sd.name)}>{sd.name}</button>
                  {#if sd.model_identifier}<button class="cellcopy mono cellsub" onclick={() => copy(sd.model_identifier!)}>{sd.model_identifier}</button>{/if}
                </td>
                <td><button class="cellcopy mono" onclick={() => copy(sd.ecid)}>{sd.ecid}</button></td>
                <td><span class="mtag">{sd.mode}</span></td>
                <td class="seentime">{fmtTime(sd.first_seen)}</td>
                <td class="seentime">{fmtTime(sd.last_seen)}</td>
              </tr>
            {/each}
          </tbody>
        </table>
        <p class="tabnote">Every device ever seen, deduped by ECID and enriched as it passes through modes.</p>
      {:else}
        <div class="tabempty">No devices seen yet. Connect a device and it's remembered here.</div>
      {/if}
    </section>
  {:else if tab === "dongles"}
    <section class="tabview">
      <div class="tabhead">
        <span class="eyebrow">Dongles ({dongles.length})</span>
        <div class="grow"></div>
      </div>
      {#if dongles.length}
        <table class="tbl">
          <thead>
            <tr><th>Dongle</th><th>Target</th><th>PD state</th><th>Firmware</th><th></th></tr>
          </thead>
          <tbody>
            {#each dongles as dg (dg.serial)}
              <tr>
                <td>
                  <button class="cellcopy mono" onclick={() => copy(dg.serial)}>{dg.serial}</button>
                  <button class="cellcopy cellsub" onclick={() => copy(dg.product)}>{dg.product}</button>
                </td>
                <td>
                  {#if dg.target}
                    <button class="cellcopy" onclick={() => copy(dg.target!.name)}>{dg.target.name}</button>
                    <span class="cellsub"><span class="mtag" style="color:{MODE_COLOR[dg.target.mode]}">{modeInfo(dg.target).label}</span></span>
                  {:else if dg.status?.target_attached}
                    <span class="cellsub">attached, but its USB data isn't reaching this computer</span>
                  {:else}
                    <span class="cellsub">no target</span>
                  {/if}
                </td>
                <td><span class="mtag">{dg.status?.pd_state ?? "—"}</span></td>
                <td class="nowrap">
                  {#if fwUpdating === dg.serial}
                    <span class="cellsub">updating… {fwProgress}%</span>
                  {:else if fwChecks[dg.serial]?.available}
                    <span class="mtag">{dg.fw_version ?? "?"}</span>
                    <button class="btn ghost sm" disabled={!!fwUpdating || dongleBusy === dg.serial}
                      onclick={() => dongleFwUpdate(dg.serial)}>Update to {fwChecks[dg.serial].latest}</button>
                  {:else}
                    <span class="mtag">{dg.fw_version ?? "?"}</span>
                  {/if}
                </td>
                <td class="right nowrap">
                  <button class="btn primary sm" disabled={dongleBusy === dg.serial || !dg.status?.target_attached}
                    onclick={() => dongleDfu(dg.serial)}>{dongleBusy === dg.serial ? "…" : "Enter DFU"}</button>
                  <button class="btn ghost sm" disabled={dongleBusy === dg.serial || !dg.status?.target_attached}
                    onclick={() => dongleReboot(dg.serial)}>Reboot</button>
                  <button class="btn ghost sm" disabled={!!dongleBusy || !!fwUpdating || !dg.status?.target_attached}
                    title="Cycle the target's USB connection to recover detection. Interrupts USB data. Needs Dongle-Lite/Pro firmware 0.1.3 or later (any Dongle-Pro v2 firmware)."
                    onclick={() => dongleReplug(dg.serial)}>Replug</button>
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
        {#if error}<div class="tabnote" style="color:var(--danger)">{error}</div>{/if}
        <p class="tabnote">Dongles trigger DFU over USB-PD, with no admin approval, from any OS. The target's USB data must reach this host to restore it.</p>
      {:else}
        <div class="tabempty">No RecoverKit dongles connected.</div>
      {/if}
    </section>
  {:else if tab === "history"}
    <section class="tabview">
      <div class="tabhead">
        <span class="eyebrow">History ({history.length})</span>
        <div class="grow"></div>
        <button class="btn sm" onclick={doExportCsv} disabled={!history.length}>Export CSV</button>
        <button class="btn ghost sm" onclick={() => (confirmingClearHistory = true)} disabled={!history.length}>Clear</button>
      </div>
      {#if history.length}
        <table class="tbl">
          <thead>
            <tr><th>When</th><th>Serial</th><th>Model</th><th>ECID</th><th>Mode</th><th>Status</th><th></th></tr>
          </thead>
          <tbody>
            {#each history as h, i (i)}
              <tr>
                <td><button class="cellcopy" onclick={() => copy(fmtTime(h.timestamp_rfc3339))}>{fmtTime(h.timestamp_rfc3339)}</button></td>
                <td><button class="cellcopy mono" onclick={() => copy(h.serial_number ?? "")}>{h.serial_number ?? "—"}</button></td>
                <td><button class="cellcopy mono" onclick={() => copy(h.model_identifier ?? h.name)}>{h.model_identifier ?? h.name}</button></td>
                <td><button class="cellcopy mono" onclick={() => copy(h.ecid)}>{h.ecid || "—"}</button></td>
                <td><button class="cellcopy" onclick={() => copy(h.mode)}><span class="mtag">{h.mode}</span></button></td>
                <td><button class="cellcopy" onclick={() => copy(h.status)}>{h.status}</button></td>
                <td class="right"><button class="iconbtn" title="Copy row" aria-label="Copy row" onclick={() => copy(historyLine(h))}>{@render copyicon()}</button></td>
              </tr>
            {/each}
          </tbody>
        </table>
      {:else}
        <div class="tabempty">No captures yet. Connect a Mac, iPhone or iPad in recovery mode and its serial is logged here automatically.</div>
      {/if}
    </section>
  {/if}

  <!-- footer -->
  <footer class="footer">
    <span class="footset">
      {#if canTrigger}
        <button class="linkbtn" onclick={toggleAutoDfu} title="Automatically enter DFU on a detected booted/recovery Mac">
          Auto-DFU: <b class:onval={autoDfu}>{autoDfu ? "on" : "off"}</b>
        </button>
      {/if}
      {#if isMac}
        <button class="linkbtn" onclick={openConfigurator}>Apple Configurator</button>
      {/if}
      <!-- macOS has the native About panel in the app menu; other hosts have no
           menu bar, so this modal doubles as their About. -->
      <button class="linkbtn" onclick={() => (showLicenses = true)}>{isMac ? "Licenses" : "About"}</button>
      {#if configuratorErr}<span class="faint">{configuratorErr}</span>{/if}
    </span>
    {#if cache}
      <span class="footcache">
        {cache.count} cached firmware, {gib(cache.bytes)}
        <span class="faint">{cache.path}</span>
        <button class="linkbtn" onclick={() => (confirmingClear = true)} disabled={cache.count === 0}>Clear</button>
      </span>
    {/if}
  </footer>

  <!-- ===== MODALS ===== -->
  {#if confirming && active}
    <div class="scrim">
      <div class="modal">
        <div class="eyebrow" style="color:{restoreMode === 'revive' ? 'var(--acc)' : 'var(--danger)'}">{RESTORE_MODE_LABEL[restoreMode]}</div>
        <h3>{restoreMode === "revive" ? `Revive this ${active.kind}?` : restoreMode === "obliterate" ? `Obliterate this ${active.kind}?` : `Erase & restore this ${active.kind}?`}</h3>
        <div class="spec tight">
          <div class="k">Target</div><div class="v">{active.name}</div>
          <div class="k">Firmware</div><div class="v">{firmwareLine()}</div>
        </div>
        <p class="modal-body">
          {restoreMode === "revive"
            ? "Revive reinstalls firmware and keeps existing data. Nothing is erased, and the target reboots when done."
            : restoreMode === "obliterate"
              ? `This destroys the encryption key and stops. The ${active.kind} is wiped but no OS is reinstalled, so it will be left unbootable. Run Erase & restore afterward to make it usable. It cannot be undone.`
              : `This erases all data on the target and installs a fresh copy of ${osName(firmware?.identifier ?? active.identifier) ?? "the operating system"}. It cannot be undone.`}
          {#if active.restore_via_recovery}
            Once the firmware is downloaded, the {active.kind} reboots into recovery mode and the restore starts.
          {/if}
        </p>
        <div class="modal-actions">
          <button class="btn" onclick={() => { confirming = false; active = null; }}>Cancel</button>
          <button class="btn {restoreMode === 'revive' ? 'primary' : 'danger'}" onclick={runRestore}>{restoreMode === "revive" ? "Revive target" : RESTORE_MODE_LABEL[restoreMode]}</button>
        </div>
      </div>
    </div>
  {/if}

  {#if needsApproval}
    <div class="scrim">
      <div class="modal">
        <div class="eyebrow" style="color:var(--acc)">DFU Helper</div>
        {#if approved}
          <div class="modal-success">
            <div class="badge ok"><svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M5 12.5 L10 17.5 L19 6.5" /></svg></div>
            <h3>Helper enabled</h3>
            <div class="modal-note">Triggering now works without a password.</div>
          </div>
        {:else}
          <h3>Approve the DFU helper</h3>
          <p class="modal-body">
            restorekit installs a small privileged helper so it can trigger DFU over USB-PD. Enable
            <b>restorekit</b> under Login Items, in Allow in the Background, then come back. This window notices on its own.
          </p>
          {#if approvalNote}<p class="err">{approvalNote}</p>{/if}
          <div class="modal-actions start">
            <button class="btn primary" onclick={openHelperSettings}>Open Login Items</button>
            <button class="btn ghost" onclick={closeApproval}>Not now</button>
            <div class="grow"></div>
            {#if openedSettings || approvalChecking}
              <span class="waiting"><span class="spin"></span>waiting…</span>
            {/if}
          </div>
        {/if}
      </div>
    </div>
  {/if}

  {#if settingUpDriver}
    <div class="scrim">
      <div class="modal">
        <div class="eyebrow" style="color:var(--acc)">USB Access</div>
        {#if driverDone}
          <div class="modal-success">
            <div class="badge ok"><svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M5 12.5 L10 17.5 L19 6.5" /></svg></div>
            <h3>Driver bound</h3>
            <div class="modal-note">Every Mac, iPhone or iPad in DFU or recovery mode cabled to this PC will just work.</div>
          </div>
        {:else}
          <h3>Set up USB access</h3>
          <p class="modal-body">This binds the WinUSB driver to the target behind a single Windows prompt, once per PC.</p>
          {#if driverError}<p class="err">{driverError}</p>{/if}
          <div class="modal-actions start">
            <button class="btn primary" onclick={runDriverSetup} disabled={driverBusy}>{driverBusy ? "Binding…" : "Bind WinUSB driver"}</button>
            <button class="btn ghost" onclick={() => (settingUpDriver = false)}>Cancel</button>
            <div class="grow"></div>
            {#if driverBusy}<span class="waiting"><span class="spin"></span>binding…</span>{/if}
          </div>
        {/if}
      </div>
    </div>
  {/if}

  {#if confirmingClear && cache}
    <div class="scrim">
      <div class="modal">
        <div class="eyebrow" style="color:var(--danger)">Cache</div>
        <h3>Clear firmware cache?</h3>
        <p class="modal-body">This deletes {cache.count} cached firmware ({gib(cache.bytes)}). You'll re-download it next time.</p>
        <div class="modal-actions">
          <button class="btn" onclick={() => (confirmingClear = false)}>Cancel</button>
          <button class="btn danger" onclick={clearCache}>Clear cache</button>
        </div>
      </div>
    </div>
  {/if}

  {#if showLicenses}
    <div class="scrim">
      <div class="modal licmodal">
        <div class="eyebrow" style="color:var(--acc)">restorekit{appVersion ? ` ${appVersion}` : ""}</div>
        <h3>Third-party licenses ({licenseCount})</h3>
        <p class="modal-body" style="margin-bottom:12px">
          restorekit bundles these open-source components (generated with cargo-about plus the
          vendored C libraries). The restorekit source is Apache-2.0; macOS builds link Apache,
          LGPL and BSD components, while Linux and Windows builds also bundle GPL-3.0 usbmuxd and
          are conveyed as a whole under GPL-3.0.
          <button class="cellcopy" onclick={() => copy("https://github.com/fcjr/restorekit")}>github.com/fcjr/restorekit</button>
        </p>
        <div class="licenses licscroll">{@html licensesHtml}</div>
        <div class="modal-actions" style="margin-top:16px">
          <button class="btn" onclick={() => (showLicenses = false)}>Close</button>
        </div>
      </div>
    </div>
  {/if}

  {#if qrSerial}
    <div class="scrim">
      <div class="modal">
        <div class="eyebrow" style="color:var(--acc)">Serial capture</div>
        <h3>{qrLabel}</h3>
        <div class="qrwrap">
          {#if qrSvg}{@html qrSvg}{:else}<span class="qrpending">…</span>{/if}
        </div>
        <div class="qrserial">{qrSerial}</div>
        <div class="modal-actions">
          <button class="btn" onclick={copySerial}>{copied ? "Copied" : "Copy"}</button>
          <button class="btn ghost" onclick={closeQr}>Close</button>
        </div>
      </div>
    </div>
  {/if}

  {#if confirmingClearHistory}
    <div class="scrim">
      <div class="modal">
        <div class="eyebrow" style="color:var(--danger)">History</div>
        <h3>Clear device history?</h3>
        <p class="modal-body">This permanently deletes all {history.length} logged {history.length === 1 ? "capture" : "captures"}.</p>
        <div class="modal-actions">
          <button class="btn" onclick={() => (confirmingClearHistory = false)}>Cancel</button>
          <button class="btn danger" onclick={clearHistory}>Clear history</button>
        </div>
      </div>
    </div>
  {/if}

  {#if toast}<div class="toast">{toast}</div>{/if}
</div>

<style>
  .app {
    display: flex;
    flex-direction: column;
    height: 100vh;
    background: var(--bg);
    color: var(--ink2);
  }
  .grow {
    flex: 1;
  }

  /* titlebar */
  .titlebar {
    position: relative;
    display: flex;
    align-items: center;
    gap: 13px;
    height: 42px;
    padding: 0 15px;
    background: var(--bar);
    border-bottom: 1px solid var(--line);
    flex: none;
  }
  /* Equal-weight side wrappers keep the tabs centered against the whole bar
     even when one side carries more controls (Detail/List on Restore), while
     staying in flow so nothing overlaps on narrow windows the way absolute
     centering did. */
  .tbside {
    flex: 1 1 0;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 13px;
  }
  .tbside.right {
    justify-content: flex-end;
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .name {
    font-size: 13px;
    font-weight: 600;
    letter-spacing: -0.01em;
    color: var(--ink);
    font-stretch: 125%;
  }
  .host {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 12px;
    color: var(--mut);
  }
  .hostdot {
    width: 11px;
    height: 7px;
    border-radius: 2px;
    display: block;
  }

  /* banner */
  .banner {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 10px 16px;
    background: var(--accsoft);
    border-bottom: 1px solid var(--line);
    flex: none;
  }
  .bandot {
    width: 11px;
    height: 7px;
    border-radius: 2px;
    background: var(--acc);
    display: block;
    flex: none;
  }
  .banmsg {
    flex: 1;
    font-size: 13px;
    color: var(--ink2);
  }
  .banmsg b {
    color: var(--ink);
    font-weight: 600;
  }

  /* body */
  .body {
    flex: 1;
    display: grid;
    grid-template-columns: 250px 1fr;
    min-height: 0;
  }

  /* roster */
  .roster {
    border-right: 1px solid var(--line);
    display: flex;
    flex-direction: column;
    background: var(--bar);
    overflow-y: auto;
  }
  .roster-head {
    display: flex;
    justify-content: space-between;
    padding: 15px 16px 12px;
    font-size: 11.5px;
    color: var(--fnt);
  }
  .count {
    color: var(--dim);
  }
  .row {
    border: 0;
    display: flex;
    gap: 12px;
    padding: 13px 16px 13px 14px;
    border-top: 1px solid var(--line);
    border-left: 2px solid transparent;
    background: transparent;
    text-align: left;
    color: inherit;
    font: inherit;
  }
  .row:last-child {
    border-bottom: 1px solid var(--line);
  }
  .row:hover {
    background: color-mix(in srgb, var(--acc) 4%, transparent);
  }
  .row.sel {
    border-left-color: var(--acc);
    background: var(--accsoft);
  }
  .row .mode {
    flex: none;
    width: 66px;
    font-size: 12px;
    padding-top: 1px;
  }
  .rowmeta {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
  }
  .rowname {
    font-size: 13.5px;
    color: var(--ink);
  }
  .rowsub {
    font-size: 12px;
    color: var(--dim);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-family: var(--font-mono);
  }
  .minibar {
    display: block;
    height: 4px;
    background: var(--line);
    overflow: hidden;
    margin: 1px 0 3px;
  }
  .minifill {
    display: block;
    height: 100%;
    transition: width 0.3s ease;
  }
  .roster-empty {
    border-top: 1px solid var(--line);
    padding: 34px 18px;
    text-align: center;
    display: flex;
    flex-direction: column;
    gap: 8px;
    align-items: center;
    font-size: 12.5px;
    color: var(--mut);
  }
  .pulse {
    width: 9px;
    height: 9px;
    border-radius: 50%;
    background: var(--fnt);
    animation: rk-live 1.8s ease-in-out infinite;
  }

  /* detail */
  .detail {
    padding: 24px 28px 22px;
    overflow-y: auto;
    min-height: 0;
  }
  .pane {
    max-width: 520px;
  }
  .eyebrow {
    font-size: 12px;
    color: var(--mut);
    margin-bottom: 12px;
  }
  .eyebrow.ok {
    color: var(--ok);
  }
  .eyebrow.danger {
    color: var(--danger);
  }
  h1 {
    margin: 0 0 20px;
    font-size: 23px;
    font-weight: 600;
    letter-spacing: -0.01em;
    color: var(--ink);
    font-stretch: 125%;
  }
  .dtitle {
    display: flex;
    align-items: baseline;
    gap: 9px;
    flex-wrap: wrap;
  }
  .dparen {
    color: var(--mut);
    font-weight: 400;
    font-size: 15px;
  }
  h2 {
    margin: 0 0 24px;
    font-size: 20px;
    font-weight: 600;
    letter-spacing: -0.01em;
    color: var(--ink);
    font-stretch: 125%;
  }
  h3 {
    margin: 0 0 12px;
    font-size: 17px;
    font-weight: 600;
    color: var(--ink);
    font-stretch: 125%;
  }

  /* spec table */
  .spec {
    max-width: 520px;
    border: 1px solid var(--line);
    border-radius: 8px;
    overflow: hidden;
    display: grid;
    grid-template-columns: 128px 1fr;
  }
  .spec.tight {
    grid-template-columns: 96px 1fr;
    margin-bottom: 14px;
  }
  .spec .k,
  .spec .v {
    padding: 10px 14px;
    border-top: 1px solid var(--line);
  }
  .spec .k:first-child,
  .spec .v:nth-child(2) {
    border-top: 0;
  }
  .spec .k {
    font-size: 11.5px;
    color: var(--fnt);
    border-right: 1px solid var(--line);
  }
  .spec .v {
    font-size: 13.5px;
    color: var(--ink2);
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .tag {
    font-size: 11px;
    padding: 1px 6px;
    background: var(--line2);
    color: var(--fnt);
    border-radius: 4px;
  }
  .tag.ok {
    background: var(--accsoft);
    color: var(--acc);
  }

  /* options */
  .opts {
    max-width: 520px;
    margin-top: 18px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .opt {
    display: flex;
    align-items: center;
    gap: 14px;
  }
  .opt-note {
    margin: 8px 0 0 110px;
    font-size: 13px;
    line-height: 1.45;
    color: var(--danger);
  }
  .opt-note.quiet {
    color: var(--fnt);
  }
  .more {
    margin-top: 22px;
  }
  .more summary {
    cursor: pointer;
    font-size: 12.5px;
    color: var(--mut);
  }
  .more summary:hover {
    color: var(--ink);
  }
  .ok-label {
    width: 96px;
    flex: none;
    font-size: 11.5px;
    color: var(--fnt);
  }
  .field {
    flex: 1;
    border: 1px solid var(--line2);
    border-radius: 5px;
    background: transparent;
    padding: 8px 11px;
    font-family: var(--font-mono);
    font-size: 12.5px;
    color: var(--ink2);
  }
  input.field::placeholder {
    color: var(--dim);
  }
  input.field:focus {
    outline: none;
    border-color: var(--acc);
  }
  .field.pick {
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding: 0;
  }
  .pickbtn {
    flex: 1;
    min-width: 0;
    background: transparent;
    border: 0;
    padding: 8px 11px;
    font: inherit;
    font-size: 13px;
    color: var(--dim);
    text-align: left;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .pickbtn.set {
    color: var(--ink2);
  }
  .browse {
    flex: none;
    color: var(--ink2);
    border: 1px solid var(--line2);
    background: transparent;
    padding: 2px 9px;
    margin-right: 6px;
    font: inherit;
    font-size: 12px;
    border-radius: 4px;
  }
  .browse:hover {
    border-color: var(--fnt);
  }

  /* segmented */
  .seg {
    display: inline-flex;
  }
  .segbtn {
    font-size: 12px;
    padding: 6px 13px;
    font-weight: 600;
    border: 1px solid var(--line2);
    background: transparent;
    color: var(--mut);
    font-family: inherit;
  }
  .segbtn + .segbtn {
    border-left: 0;
  }
  .segbtn:first-child {
    border-radius: 5px 0 0 5px;
  }
  .segbtn:last-child {
    border-radius: 0 5px 5px 0;
  }
  .segbtn.on {
    background: var(--acc);
    color: var(--accink);
    border-color: var(--acc);
  }

  .tabs {
    flex: none;
  }

  /* list / history table views */
  .tabview {
    flex: 1;
    padding: 20px 24px 24px;
    overflow-y: auto;
    min-height: 0;
  }
  .tabhead {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-bottom: 14px;
  }
  .tabhead .eyebrow {
    margin: 0;
  }
  .tabhead .grow {
    flex: 1;
  }
  /* Restore list view: full-width multi-line device cards */
  .dlist {
    display: flex;
    flex-direction: column;
    border: 1px solid var(--line);
    border-radius: 8px;
    overflow: hidden;
  }
  .dcard {
    display: flex;
    align-items: center;
    gap: 16px;
    padding: 14px 16px;
    border-top: 1px solid var(--line);
  }
  .dcard:first-child {
    border-top: 0;
  }
  .dcard-main {
    flex: 1;
    min-width: 0;
  }
  .dcard-head {
    display: flex;
    align-items: baseline;
    gap: 10px;
    flex-wrap: wrap;
  }
  .dcard-name {
    font-size: 14px;
    color: var(--ink);
  }
  .dcard-meta {
    display: flex;
    flex-wrap: wrap;
    gap: 6px 14px;
    margin-top: 5px;
    font-size: 12.5px;
    color: var(--mut);
  }
  .dcard-prog {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-top: 8px;
    max-width: 460px;
  }
  .dcard-prog .pbar {
    flex: 1;
    height: 6px;
  }
  .dcard-prog .pfill {
    display: block;
    height: 100%;
  }
  .dcard-actions {
    display: flex;
    align-items: center;
    gap: 8px;
    flex: none;
  }
  .qrcell {
    width: 116px;
  }
  .qrcell :global(svg) {
    width: 104px;
    height: 104px;
    display: block;
    background: #fff;
    padding: 5px;
    border: 1px solid var(--line2);
  }
  .seentime {
    font-size: 12.5px;
    color: var(--mut);
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }
  .tbl {
    width: 100%;
    border-collapse: separate;
    border-spacing: 0;
    border: 1px solid var(--line);
    border-radius: 8px;
    overflow: hidden;
    font-size: 13px;
  }
  .tbl th {
    text-align: left;
    font-size: 11.5px;
    color: var(--fnt);
    font-weight: 600;
    padding: 9px 12px;
    background: var(--bar);
    border-bottom: 1px solid var(--line);
  }
  .tbl td {
    padding: 9px 12px;
    border-bottom: 1px solid var(--line);
    color: var(--ink2);
    white-space: nowrap;
  }
  .tbl tbody tr:last-child td {
    border-bottom: 0;
  }
  .tbl tbody tr:hover td {
    background: color-mix(in srgb, var(--acc) 4%, transparent);
  }
  .tbl .right {
    text-align: right;
  }
  .nowrap {
    white-space: nowrap;
  }
  .cellcopy {
    display: block;
    max-width: 100%;
    margin: 0;
    padding: 0;
    border: 0;
    background: transparent;
    font: inherit;
    color: inherit;
    text-align: left;
    cursor: pointer;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .cellcopy:hover {
    color: var(--acc);
  }
  .cellsub {
    color: var(--dim);
    font-size: 12px;
    margin-top: 2px;
  }
  .mtag {
    font-size: 11.5px;
    color: var(--mut);
  }
  .iconbtn {
    border: 1px solid var(--line2);
    background: transparent;
    color: var(--mut);
    font: inherit;
    font-size: 11.5px;
    padding: 3px 9px;
    vertical-align: middle;
    border-radius: 4px;
  }
  .iconbtn + .iconbtn {
    margin-left: 6px;
  }
  .iconbtn:hover {
    border-color: var(--acc);
    color: var(--acc);
  }
  .toast {
    position: fixed;
    bottom: 46px;
    left: 50%;
    transform: translateX(-50%);
    background: var(--raise);
    border: 1px solid var(--line2);
    color: var(--ink);
    font-size: 12px;
    padding: 7px 13px;
    z-index: 80;
    max-width: 80vw;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    border-radius: 4px;
  }
  .tabempty {
    border: 1px solid var(--line);
    border-radius: 8px;
    padding: 44px 20px;
    text-align: center;
    color: var(--mut);
    font-size: 13.5px;
  }
  .joblog-wrap {
    position: relative;
    margin: 4px 0 16px;
  }
  .joblog {
    max-height: 360px;
    margin: 0;
    font-size: 12.5px;
    line-height: 1.5;
    /* Override the app-wide user-select:none so the log can be copied. */
    user-select: text;
    -webkit-user-select: text;
    cursor: auto;
  }
  .livebtn {
    position: absolute;
    right: 12px;
    bottom: 12px;
    border: 1px solid var(--acc);
    background: var(--raise);
    color: var(--acc);
    font: inherit;
    font-size: 12px;
    padding: 4px 10px;
    cursor: pointer;
    border-radius: 4px;
  }
  .livebtn:hover {
    background: var(--accsoft);
  }
  .tabnote {
    margin: 14px 0 0;
    font-size: 12px;
    color: var(--fnt);
  }

  /* licenses modal */
  .licmodal {
    width: 560px;
    display: flex;
    flex-direction: column;
    max-height: calc(100vh - 80px);
  }
  .licscroll {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }
  .licenses {
    border: 1px solid var(--line);
    padding: 2px 16px;
  }
  .licenses :global(.lic) {
    border-top: 1px solid var(--line);
    padding: 14px 0;
  }
  .licenses :global(.lic:first-child) {
    border-top: 0;
  }
  .licenses :global(.lic-name) {
    margin: 0 0 4px;
    font-size: 13.5px;
    font-weight: 600;
    color: var(--ink);
  }
  .licenses :global(.lic-used) {
    margin-bottom: 8px;
    font-size: 12px;
    color: var(--mut);
    word-break: break-word;
  }
  .licenses :global(.lic-text) {
    margin: 0;
    max-height: 200px;
    overflow-y: auto;
    border: 1px solid var(--line);
    background: var(--bar);
    padding: 8px 10px;
    font-size: 12px;
    line-height: 1.5;
    color: var(--fnt);
    white-space: pre-wrap;
    user-select: text;
    -webkit-user-select: text;
  }

  /* QR modal */
  .qrwrap {
    display: flex;
    align-items: center;
    justify-content: center;
    background: #fff;
    border: 1px solid var(--line2);
    padding: 16px;
    margin: 4px 0 14px;
    min-height: 180px;
  }
  .qrwrap :global(svg) {
    width: 200px;
    height: 200px;
    display: block;
  }
  .qrpending {
    color: #888;
    font-size: 20px;
  }
  .qrserial {
    text-align: center;
    font-size: 13px;
    color: var(--ink);
    word-break: break-all;
    margin-bottom: 16px;
    font-family: var(--font-mono);
  }

  .actions {
    display: flex;
    gap: 10px;
    margin-top: 22px;
    align-items: center;
    flex-wrap: wrap;
  }
  .block {
    max-width: 520px;
    margin-top: 20px;
  }

  .notice {
    max-width: 520px;
    margin-top: 20px;
    border: 1px solid var(--line);
    border-radius: 8px;
    padding: 16px 18px;
  }
  .notice-body {
    font-size: 13.5px;
    color: var(--ink2);
    line-height: 1.6;
    margin-bottom: 14px;
  }

  .lede {
    font-size: 13.5px;
    color: var(--mut);
    line-height: 1.6;
    margin: 0 0 16px;
    max-width: 46ch;
  }
  .steps {
    font-size: 13.5px;
    color: var(--mut);
    line-height: 1.6;
    margin: 0 0 16px;
    padding-left: 18px;
    max-width: 52ch;
  }
  .steps li + li {
    margin-top: 6px;
  }
  .err {
    color: var(--danger);
    font-size: 13px;
    margin: 14px 0 0;
  }
  .busy {
    color: var(--acc);
    font-size: 13px;
    margin: 12px 0 0;
  }

  /* progress */
  .prow {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    margin-bottom: 9px;
  }
  .plabel {
    font-size: 13.5px;
    color: var(--ink2);
  }
  .ppct {
    font-size: 13px;
    color: var(--mut);
  }
  .pbar {
    height: 6px;
    background: var(--line);
    border-radius: 4px;
    overflow: hidden;
  }
  .pfill {
    height: 100%;
    background: var(--acc);
    border-radius: 4px;
    transition: width 0.3s ease;
  }
  .psub {
    margin-top: 10px;
    font-size: 12.5px;
    color: var(--fnt);
  }

  /* hero (empty / done) */
  .hero {
    height: 100%;
    min-height: 380px;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    text-align: center;
    gap: 14px;
  }
  .badge {
    width: 46px;
    height: 46px;
    border: 1px solid var(--line2);
    border-radius: 9px;
    display: grid;
    place-items: center;
  }
  .badge.ok {
    border-color: var(--ok);
    border-radius: 50%;
    color: var(--ok);
  }
  .empty-title {
    font-size: 15px;
    color: var(--ink);
    font-stretch: 125%;
  }
  .hero .lede {
    max-width: 36ch;
    margin: 0;
  }

  /* log / pre */
  .log {
    margin: 0 0 16px;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--bar);
    padding: 14px 16px;
    font-size: 12.5px;
    color: var(--ink2);
    line-height: 1.9;
    white-space: pre-wrap;
    max-height: 260px;
    overflow-y: auto;
    font-family: var(--font-mono);
  }
  .log.danger {
    border-color: var(--danger);
    background: var(--dangersoft);
    color: var(--danger);
    line-height: 1.7;
  }

  /* footer */
  .footer {
    display: flex;
    align-items: center;
    justify-content: space-between;
    height: 36px;
    padding: 0 15px;
    background: var(--bar);
    border-top: 1px solid var(--line);
    font-size: 12px;
    color: var(--fnt);
    flex: none;
  }
  .footer .faint {
    color: var(--dim);
    margin-left: 8px;
  }
  .footset {
    display: flex;
    align-items: center;
    gap: 16px;
  }
  .footcache {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .footset .onval {
    color: var(--acc);
    font-weight: 600;
  }
  .linkbtn {
    border: 0;
    background: transparent;
    color: var(--mut);
    font: inherit;
    font-size: 12px;
  }
  .linkbtn:hover {
    color: var(--ink2);
  }
  .linkbtn:disabled {
    opacity: 0.4;
    cursor: default;
  }

  /* modals */
  .scrim {
    position: fixed;
    inset: 0;
    background: var(--overlay);
    display: flex;
    align-items: center;
    justify-content: center;
    z-index: 60;
    padding: 20px;
  }
  .modal {
    width: 430px;
    max-width: 100%;
    background: var(--raise);
    border: 1px solid var(--line2);
    border-radius: 8px;
    padding: 22px 24px;
  }
  .modal .eyebrow {
    margin-bottom: 12px;
  }
  .modal-body {
    font-size: 13px;
    color: var(--mut);
    line-height: 1.7;
    margin: 0 0 18px;
  }
  .modal-body b {
    color: var(--ink2);
  }
  .modal-actions {
    display: flex;
    gap: 10px;
    justify-content: flex-end;
    align-items: center;
  }
  .modal-actions.start {
    justify-content: flex-start;
  }
  .modal-actions .grow {
    flex: 1;
  }
  .modal-success {
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
    gap: 12px;
    padding: 14px 0;
  }
  .modal-note {
    font-size: 13px;
    color: var(--mut);
  }
  .waiting {
    display: flex;
    align-items: center;
    gap: 7px;
    font-size: 12px;
    color: var(--mut);
  }
  .spin {
    width: 11px;
    height: 11px;
    border: 1.6px solid var(--line2);
    border-top-color: var(--acc);
    border-radius: 50%;
    animation: rk-spin 0.7s linear infinite;
    display: block;
  }
</style>
