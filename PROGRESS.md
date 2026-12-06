# PROGRESS — Maroon's Personal

Each milestone lists what was built, how it was verified, and on which machine.
"Verified" means the check was actually run and observed. "Pending" means it was not run.

Reference machine for on-device checks ("Maroon's PC"): Windows 11 Home 10.0.26300,
AMD Ryzen 7 7840HS (Radeon 780M iGPU) + NVIDIA GeForce RTX 4060 Laptop GPU, 15.2 GB RAM,
standard (non-elevated) user in the Administrators group, UAC prompts on the secure desktop.

---

## M0 — Environment check and scaffold ✅

### Environment found
| Tool | State |
|---|---|
| Windows 11 Home 26300 | present |
| Node.js | v24.13.0, npm 11.6.2 |
| Git | 2.56.0 |
| WebView2 Runtime | 158.0.4370.45 |
| Rust | **missing** → installed |
| MSVC C++ Build Tools | **missing** → not installed (see decision) |
| GitHub CLI | missing (not needed; no remote configured) |

### Decisions
- **Toolchain: Rust GNU host (`stable-x86_64-pc-windows-gnu`, rustc 1.100.0) + WinLibs MinGW-w64 GCC 16.2 (MSVCRT, POSIX threads), both per-user.**
  The MSVC Build Tools installer needs elevation, and UAC on this PC prompts on the secure desktop,
  which would have blocked an unattended install. The GNU route needs no admin. `scripts/dev-env.ps1`
  puts both on `PATH` for a shell; they were also added to the user `PATH`.
- The app library crate is built as `rlib` only. A `cdylib` (only needed for mobile targets) exceeds the
  MinGW linker's 65,535-export limit ("export ordinal too large").
- CI (`.github/workflows/ci.yml`) uses the MSVC toolchain on `windows-latest`, so both toolchains are exercised.
- Tauri **2.x** is pinned (crates.io's newest is a 3.0 alpha, which is not used). Front-end versions are pinned exactly in `package.json`; `package-lock.json` and `Cargo.lock` are committed.
- TypeScript 5.9 is used rather than TypeScript 7 (native preview), for tooling stability.
- The repo root is `c:\controlcentre` (it plays the role of `maroons-personal/` in the spec).

### Verified
- `cargo build` succeeds (GNU toolchain).
- `cargo test -p mp-core`: 6 passed.
- `npx tauri dev` opened a window titled "Maroon's Personal" (Rust process working set 43 MB).

### Pending
- The CI workflow has not run: there is no GitHub remote. It runs on the first push.

---

## M1 — Shell, design system, data layer ✅

### Built
- **Rust**: `mp-core` (`Reading<T>`, `DataStatus`, `AppError`, units), `mp-collectors` (`Collector` trait, `Scheduler` with per-tier intervals,
  error isolation via `catch_unwind`, exponential back-off capped at 60 s, background mode that slows down and pauses UI-only collectors),
  `mp-store` (SQLite WAL, versioned migrations via `user_version`, kv settings, event log, 10-minute ring buffer, 5 s aggregator,
  1 min / 1 h rollups, retention pruning, conditional VACUUM, online backup/restore with schema check).
- **App**: one telemetry thread pushes one batched `telemetry` event per tick (no IPC polling from React); history writes are batched every 5 s;
  1 min rollup every minute; 1 h rollup + prune + VACUUM check hourly. Window visibility is checked every second and switches the scheduler to
  background intervals when hidden/minimised. Tray icon with live tooltip, Open, Quit. Close-to-tray, start minimised, single instance, autostart plugin.
- **Logging**: `tracing` daily rolling files in `%LOCALAPPDATA%\MaroonsPersonal\logs` (14 kept); frontend errors forwarded via `log_frontend`;
  panic hook writes a crash marker so the next start knows; React error boundaries (app-level crash screen with Restart + Open log folder,
  plus a page-level boundary that keeps the shell alive).
- **Frontend**: Tailwind v4 tokens via CSS variables, dark (default) / light / follow-Windows themes, accent presets each checked for WCAG AA on
  both themes' panels (the Maroon preset keeps `#B3263E` as the fill; dark-theme text uses `#E25A72` because `#B3263E` is only 2.9:1 on `#0F1520`),
  custom accent auto-adjusted to AA with an explanation, density, text size, reduce motion (plus OS reduce-motion), collapsible sidebar,
  status bar (CPU, GPU, RAM, temps, net ↑↓, alert bell placeholder, elevation indicator), hash router with all 12 nav items, command palette (Ctrl+K)
  with a registry pages can extend, Ctrl+1…9 / Ctrl+, / Ctrl+F / Ctrl+Shift+R, toasts, skeleton/empty/error states, provenance chips + "How is this
  measured?" popovers, uPlot live charts that redraw from a local ring without React re-renders, with an accessible summary and a table fallback.
- Pages for milestones not yet built show an honest "arrives in M#" state with no controls. Settings controls whose engines are not built are
  disabled with a "Coming in M#" tooltip.

### Verified (on Maroon's PC, 2026-11-27)
- `cargo test --workspace`: core 6, collectors 11, settings 3, store 10, all pass. `npx vitest run`: 37 pass. `tsc --noEmit`: clean.
  (Settings logic moved into `crates/settings` because the app crate's own test harness cannot start: it links the dialog plugin's
  `TaskDialogIndirect`, which needs the Common Controls v6 manifest that only the real binary embeds → `STATUS_ENTRYPOINT_NOT_FOUND`.
  The app crate now has `test = false`; all logic is tested in `crates/*`.)
- All 12 nav items route: pages 1–9 opened with Ctrl+1…Ctrl+9 and AI Assistant / Reports / Settings via the command palette, each screenshot checked.
- Theme persists: switched to light via the palette, killed and relaunched the app, it came back light (screenshot checked).
- Logs written: `maroons-personal.2026-11-27.log` contains startup, migration and capability-discovery lines.

---

## M2 — Overview + Hardware Monitor ✅ (thresholds moved to M6, see below)

### Built
- Collectors: CPU (PDH `% Processor Utility`, per-core, effective clock = base × `% Processor Performance`, queue, context switches, ACPI thermal
  zones labelled as *not* the CPU die), memory (GlobalMemoryStatusEx, GetPerformanceInfo, PDH standby/modified/free/pools/hard faults), network
  (GetIfTable2, physical adapters only, counter-reset safe), disk (PDH PhysicalDisk + volumes via GetDiskFreeSpaceExW), GPU (DXGI adapters,
  PDH GPU Engine per engine type → Task-Manager-style utilisation, per-process GPU map, VRAM via PDH, NVML temperature/power/clocks/fan),
  power (GetSystemPowerStatus + WMI battery design/full-charge capacity, cycle count, charge rate), system (uptime, processes, threads, handles, elevation).
- Inventory on demand: CPU, board/BIOS, RAM modules, storage (MSFT_PhysicalDisk; SMART counters `permission_required` without admin), GPUs with
  driver version/date, displays with resolution/refresh/HDR/bit depth/connection (QueryDisplayConfig), PnP devices grouped by class with problem flags, OS.
- Overview: 10 widgets with provenance chips, transparent health summary (each check shows its rule and evidence; no score), react-grid-layout
  edit mode (drag by title, resize, add/remove), named layouts saved in SQLite, reset to default, battery tile hidden on desktops.
- Hardware: Sensors, Inventory, Sensor Availability (per-sensor status + source + reason; NVML rows update to what the GPU actually reported once
  it has been read awake), History (1 h / 24 h / 7 d / 30 d from the 5 s / 1 min / 1 h tiers, average + peak).

### Findings on this PC that shaped the design
- **Querying a sleeping Optimus dGPU wakes it.** `Win32_VideoController` took 13.6 s and `Win32_PnPEntity` 15 s; SetupDi property reads took
  5.2 s on the RTX 4060's devnode. Fix: GPU driver details come from the display-class registry key, device names from each device's `Enum`
  registry key. Inventory dropped from **31 s to 117 ms** and no longer wakes the GPU.
- For the same reason NVML is only queried while the NVIDIA GPU shows engine activity (last 10 s); otherwise its sensors read
  `unavailable` with "GPU idle/asleep…". DXGI enumeration (14 ms) does not wake it.
- Laptop RTX 4060: NVML fan speed is not reported (EC-controlled fans) → shown as `unsupported` with that reason.
- AMD Radeon 780M: no documented user-mode temperature/power API integrated (ADLX not bundled) → `unsupported` with reason.
- CPU package temperature → `unsupported`, "Requires optional sensor driver" (acceptance check met: not 0 °C, not blank).

### Verified (on Maroon's PC)
- Screenshots of Overview, Hardware → Sensors and Sensor Availability show live values with chips: CPU ~10 %, RTX 4060 48 °C / 5.3 W via NVML,
  battery wear 4 % (76.8 of 80.0 Wh), commit 84 %, C: 58 % full.
- `examples/probe.rs` run: 32 capabilities discovered, 26 live, 5 unsupported, 1 needs admin (per-process network).

### Decisions
- Per-sensor warning thresholds with hysteresis and minimum duration are implemented once, in the alerts engine (M6), and surfaced on the
  Hardware page there. M2 shows a note pointing to it rather than a second, separate threshold system.

### Pending verification
- "Unplugging the network or a USB drive updates tiles within 2 refresh cycles": the code paths are 1 s (network) and 2 s (volumes) and the
  disconnected state is unit-tested, but the physical unplug was not performed (needs Maroon at the PC).
- Layout persistence across restarts was exercised for the settings document; a custom layout round-trip after restart was not separately screenshot.

---

## M3 — Processes + Performance ✅

### Built
- `crates/actions`: single-use confirmation tokens (128-bit, 2-minute expiry, cancel on dismiss); process end/end-tree/priority with PID
  re-verification by creation time on a fresh snapshot *and* on the opened handle; protection rules re-checked at execution; power plans via
  PowerEnumerate / PowerGetActiveScheme / PowerSetActiveScheme with read-back; allow-listed Windows Settings / tool hand-offs.
- Process collector: one `NtQuerySystemInformation(SystemProcessInformation)` call per sample (layout asserted at 0x100 bytes); per-process
  path/user/elevation/critical cached by (PID, creation time); window owners for the Apps filter; per-process GPU shared from the GPU collector.
  On-demand: runs only while a page asks (`demand_collector`), via scheduler demand counting.
- Protected processes: System, Registry, smss, csrss, wininit, winlogon, services, lsass, dwm, MsMpEng (+ Defender core, VBS processes,
  Memory Compression), svchost only when `IsProcessCritical`, any critical process, PID 0/4, and the app itself. Lock icon + reason in the UI.
- Processes page: virtualised grid (renders only visible rows), sort, search (Ctrl+F), All/Apps/Background/Windows/Mine filters with counts,
  PID-reuse-safe tree view, keyboard (↑↓, Delete = End task, ←→ collapse), details panel (description, version, path, command line, priority
  change, open file location), command-palette entries for every process. Selection is keyed by PID+creation time and survives refreshes.
- Performance page: CPU per-core heat strip, memory pressure (in use / standby / commit / hard faults), GPU engines, disk throughput and
  latency, top consumers; profiles (Balanced / Performance / Quiet + custom with priority rules) with before/after diff → confirm → apply →
  read-back verification → stored revert point → Revert; startup programs (Run keys incl. 32-bit, both Startup folders, at-logon scheduled
  tasks via ITaskService) with enabled state from StartupApproved, impact "Not measured", and hand-offs to Settings → Startup apps / Task Scheduler.
- Every executed action is written to the event log with its inputs and result.

### Verified (on Maroon's PC)
- `cargo test -p mp-actions`: 13 pass, three consecutive parallel runs. Includes golden tests: every spec-listed protected name is refused;
  the real `csrss.exe` is refused and still running afterwards; a stale creation time is refused; an end-tree on a `cmd.exe` this test spawned
  ends it and its `ping.exe` child; priority set + read-back on a spawned child; realtime refused.
- `cargo test -p mp-collectors`: 18 pass (incl. a real snapshot containing this process and PID 4).
- Probe: 382 processes in 10 ms (warm) / 22 ms (first sample with handle lookups); 49 startup items (16 non-Microsoft) with correct on/off states.
- UI, end to end: started a PowerShell test process, found it via the palette, pressed Delete → dialog showed name, PID, full path and the
  unsaved-work warning with focus on Cancel → confirmed → process gone (`Get-Process` confirms) → "Ended powershell.exe" toast.
- Profile: palette → Apply profile: Quiet → diff showed the Power saver plan as *not available* (this PC only has Balanced) and monitoring
  Normal → Battery saver → applied → Settings showed Battery saver on → Revert → diff → confirmed → "Reverted: 1 of 1 changes verified", Battery saver off.
- `npx vitest run`: 46 pass (process filters/sort/tree incl. PID-reuse case; confirmation dialog preview, cancel and nothing-to-change).

### Pending verification
- "300+ processes scroll at 60 fps": the grid is virtualised (≈40 rows in the DOM at any time) but frame rate was not measured with a profiler.

### Fixed along the way
- End tree on `cmd /c …`: ending the child makes the parent exit by itself; that is now reported as exited, not as an error.
- Windows PowerShell 5.1 had double-encoded 7 files (°, →, …) during scripted edits; repaired with a cp1252 round-trip script and all
  files are now BOM-free UTF-8.
---

## M4 — Storage + Network ✅ (two physical checks pending)

### Built
- Storage → **Drives**: volumes joined to physical disks (MSFT_Partition → MSFT_PhysicalDisk) with model, media, bus, Windows health;
  SMART/wear `permission_required` without admin; BitLocker state from the Shell property `System.Volume.BitLockerProtection` (no admin).
- **Space analyser**: background, cancellable scan with live progress; reparse points not followed; cloud placeholders never opened
  (counted separately); access-denied folders counted; squarified treemap + largest-folders table (accessible alternative) + 200 largest
  files; drill-down rescans the chosen folder.
- **Duplicates**: size → partial BLAKE3 (first+last 64 KiB) → full BLAKE3; hard links recognised by file ID and ignored; Windows /
  Program Files / ProgramData always excluded, AppData unless opted in; nothing pre-selected; "Keep oldest/newest" only tick boxes;
  deleting every copy of a group is blocked; Recycle Bin by default, permanent delete is a separate button with its own wording.
- **Clean up**: categories (your temp >24 h, Windows temp where readable, Chrome/Edge/Brave/Firefox caches only while closed, DirectX/
  NVIDIA/AMD shader caches, thumbnail cache, crash dumps/WER) with size, count, "what you lose", file lists; executes only the exact
  previewed list; every path re-validated; Recycle Bin by default; run log lists every removed file with size, estimated bytes and the
  measured free-space change; Recycle Bin size + confirmed empty.
- `crates/actions/paths.rs`: the single delete gate (canonicalise, refuse links/junctions, drive roots, page/hibernation/swap files,
  Windows, Program Files, ProgramData, WinSxS, System32, DriverStore; cleanup can never touch Documents/Desktop/Pictures/Music/Videos/Downloads).
- Network → adapters (IPv4/IPv6, gateway, DNS, DHCP, MAC, link speed) via GetAdaptersAddresses; Wi-Fi SSID / signal / RSSI / exact band
  from the BSS centre frequency / channel / PHY / rates via the WLAN API (SSID shown as `permission_required` if Windows' location gate
  hides it); step-by-step diagnostics (adapter → IP → router → internet → DNS → TCP 443) naming the failure point with an explanation;
  ping ×10 with jitter/loss; ICMP traceroute; per-adapter usage history (hourly 24 h, daily 30 d, today, this month) integrated from
  recorded throughput; active TCP/UDP connections with owning process.

### Verified (on Maroon's PC)
- `cargo test -p mp-collectors` 27 pass (duplicate acceptance: 2 exact groups found and a same-size, same-first/last-64 KiB decoy
  rejected → zero false positives; hard link ignored; our own TCP listener found with our PID).
- `cargo test -p mp-actions` 27 pass + 1 deliberately ignored. Golden "never" tests: System32, WinSxS, DriverStore, Windows, Program
  Files (both), ProgramData, pagefile/hiberfil/swapfile, drive roots refused for cleanup *and* user-selected deletes; Documents/Desktop/
  Pictures refused for cleanup; `..` escapes and links refused. Cleanup run test: removes exactly the previewed files, reports them with
  sizes, refuses a smuggled outside path, leaves a file created after the preview.
- The ignored Recycle Bin test was run once by hand: the file appeared in the Recycle Bin (then that one test item was removed again).
- UI: Drives tab shows the Samsung NVMe as Healthy, SMART "ADMIN", BitLocker "Off or not available on this edition" (Windows 11 Home).
- UI: Clean up preview found 11.0 GB in 7,274 files; Chrome cache blocked because Chrome was running; Windows Temp marked as needing
  admin; confirmation dialog listed every category with counts and what you lose → **Cancel** → temp file count 4,441 before and after,
  Recycle Bin 88 items before and after, no history entry.
- UI: Space analyser on the user profile folder: 425,055 files, 105 GB in 15.3 s; treemap and table rendered; 115 links skipped; 0 placeholders opened.
- UI: Diagnostics against example.com: all six steps passed (router 2 ms, 1.1.1.1 12 ms, jitter 2.0 ms, DNS 50 ms, TCP 12 ms). Found and
  fixed a bug where the IP step showed a VirtualBox host-only adapter; it now uses the adapter with a gateway ("Wi-Fi: 192.168.0.160/24").
- UI: Connections lists 25 established connections with owning programs.

### Not done on purpose
- I did **not** run a real cleanup of Maroon's own temp/cache files; the execution path is covered by the end-to-end test above against a
  throwaway folder. The first real run is Maroon's decision.

### Pending verification (needs Maroon at the PC)
- "Disabling Wi-Fi shows a disconnected state within 2 s": the collector runs every 1 s and the disconnected state is unit-tested, but Wi-Fi
  was not switched off here (it would also cut this session's connection).
- "Unplugging a USB drive updates the tiles within 2 refresh cycles" (no USB drive was attached).
---

## M5 — Applications + Game Centre ✅

### Built
- Applications: Uninstall keys (HKLM 64/32-bit, HKCU) filtered like Settings (SystemComponent, ParentKeyName, updates hidden) + the user's
  MSIX/Store packages via WinRT PackageManager (frameworks/resources hidden, Windows built-ins marked), deduplicated (richest entry wins);
  name, version, publisher, install date, location, size (if reported), source, "runs at startup" badge; search/sort/source filter; palette
  entries; open install folder; desktop shortcut via IShellLink (never overwrites); **uninstall hand-off only**: the registry UninstallString
  is re-read at execution and launched unchanged via ShellExecute (vendor UI, UAC if the vendor needs it); Store apps open Settings → Installed apps.
- Game Centre: Steam (libraryfolders.vdf + appmanifest .acf, local cover art cache), Epic (.item manifests), GOG and Ubisoft (registry),
  Riot (default folders, launched via Riot Client), Xbox/GDK (MSIX with MicrosoftGame.config), manual add; EA app and Battle.net reported as
  not detectable. Launch via allow-listed store protocols, the exe, or the Store app id. Session tracking thread (5 s): processes running from a
  game's folder (manual games: exact exe) → play time, CPU/GPU avg+peak, GPU temp peak, RAM, game memory peak → `game_sessions`; per-game
  profile switched on start and reverted on exit (logged); per-game "track sessions" switch. Overlay: separate transparent, click-through,
  always-on-top window with chosen metrics; opt-in global hotkey (Ctrl+Shift+O by default, off). FPS: PresentMon detection only → N/A.

### Verified (on Maroon's PC)
- Probe: 128 apps (50 Store) in 0.85 s; 7 games (Steam 4 incl. cover art, Riot 2, Xbox 1). A duplicate 32/64-bit entry ("A Way Out") was found and fixed.
- `cargo test --workspace`: 78 pass, incl. golden test "cannot uninstall silently" (the quiet uninstall registry value is never read in either
  source file; parameters are passed through unchanged).
- UI: added a test game (a copy of PING.EXE) through the Add form via UI Automation, launched it with its Launch button → "● Playing" →
  after it exited a session was saved (25 s, CPU 7/10 %, GPU 7/9 %, GPU peak 49 °C, 6 MB, FPS N/A). The test game and its session were removed afterwards.
- UI: Store uninstall hand-off for Apple Music: dialog explained the hand-off → Settings opened on Installed apps → event log
  `apps.uninstall_handoff ok=true`. Apple Music was not uninstalled.
- UI: overlay showed live CPU/GPU/GPU °C/RAM over the desktop; window styles confirmed WS_EX_TRANSPARENT (click-through), layered, topmost.
  Fixed on the way: creating it from a synchronous command left it invisible and undecorated settings unapplied; the command is now async.

### Not done on purpose / pending
- A registry (vendor) uninstaller was not launched: it would start removing a real program. The path is the same ShellExecute call with the
  unchanged string; covered by unit tests only.
- A real Steam game was not launched; the store-protocol launch path is unverified on device.
- FPS/frame time: PresentMon not installed → N/A (Maroon's account is in Performance Log Users, so it would not need admin).
---

## M6 — Automation Studio + Alerts engine + tray ✅

### Built
- `crates/alerts`: threshold rules with hysteresis (separate reset value), minimum duration, de-duplication (fires on transition only),
  snooze; six defaults (CPU, RAM, commit, GPU temperature, C: full, battery low). Evaluated on every telemetry frame; history in
  `alert_history` with resolve times; Windows toasts via the notification plugin respecting enabled/toasts/quiet hours/per-kind mutes
  (critical alerts still toast in quiet hours); in-app bell with count + popover; critical alerts announced through an `aria-live` region.
- `crates/automation`: When/If/Then rules. Triggers: schedule (5-field cron + simple time/weekday UI), interval, app start, program
  started/stopped, folder changed (debounced watcher, own changes ignored), metric for N s, battery below, network (dis)connected, alert
  fired, manual. Conditions: time window (across midnight), on AC/battery, program running, metric, days of week. Actions: notify, open
  link (http/https only), start program, switch profile, organise files (by type / month / pattern; move or copy; skip in-progress
  downloads, hidden/system files, links and cloud placeholders; never overwrite), end program (only ever a pending confirmation),
  log entry; "generate report" is shown disabled until M7. No "run command" action exists.
- Safety: file-touching rules dry-run until Maroon approves that exact action set (hash); editing the action needs a new approval; per-rule
  rate limit (runs/hour), loop detection (auto-pause after >4 triggers in 10 s), per-rule pause, global kill switch (also in the tray).
- History in `automation_runs` (time, trigger, dry run, result, duration, files, error) with filters; undo by log (moves back only if the
  file is still where the rule put it and the original name is free; empty folders the run created are removed).
- Tray: Open, Switch profile… (opens the app's diff dialog), Pause automations (check item), Quit; live tooltip.
- Settings → Notifications is now functional; Settings → Shortcuts has the opt-in global show/hide hotkey.

### Verified (on Maroon's PC, in a throwaway folder; Maroon's real folders were not touched)
- `cargo test -p mp-automation` 13 pass (cron parse/match/reject, rate limit, loop detection, kill switch, metric duration/re-arm,
  time windows, approval hash, organiser plan→run→undo incl. never-overwrite and in-progress skip); `mp-alerts` 5 pass (duration, timer
  reset on dip, dedup + hysteresis, snooze, below-rules).
- UI end to end: template "Downloads → sort by type" pointed at a test folder → saved ("DRY RUN UNTIL APPROVED") → Run now → nothing moved,
  "would move 5 file(s)" waiting item (the `.crdownload` excluded), bell showed 1 → Review & approve → dialog listed the plan → files sorted into
  Archives/Documents/Images/Installers/Music → History showed both runs → Undo → all 5 files back.
- Kill switch on → new file in the watched folder was not touched; kill switch off → the folder trigger fired and sorted it. Rule paused →
  new file not touched.
- The test rule, its 4 runs and the test folder were removed afterwards.

### Pending / not verified
- Windows toast appearance was not screenshot (toasts render outside the app window).
- Tray menu items were not clicked by automation (the tray is outside the app's UI tree); the code paths are shared with the in-app controls.
- Rules run while the app is open or in the tray; surviving a restart relies on "Launch at login" (Task Scheduler registration not implemented).
---

## M7 — Reports + Settings completion + backup/restore ✅

### Built
- `crates/reports`: one report model (key/value, table, chart, note blocks) → in-app preview, CSV and PDF. CSV is one tidy schema
  `section,item,timestamp,label,value,unit` (UTF-8 BOM, CRLF, ISO-8601 timestamps with offset, RFC 4180 quoting, spreadsheet formula
  injection neutralised); see docs/REPORTS.md. PDF is written by a small built-in PDF 1.4 writer: Helvetica (WinAnsi), tables that continue
  across pages, **vector** line charts with legends and gaps where the app was not running, header with machine name (redactable) and range, page footer.
- Seven reports from stored data: performance (summary + charts), hardware summary, storage (drives + cleanup runs), network usage (daily
  traffic + throughput), game sessions, automation history, system health (evidence list, alerts in range, sensor availability).
- Export via the Windows save dialog (path validated; never inside Windows/Program Files); scheduled reports via the automation action
  "Generate a report (PDF)" into Documents\Maroon's Personal Reports.
- Settings → Data: back up now (SQLite online backup), restore (confirmation, automatic safety copy first, schema check), export/import
  settings JSON (settings, profiles, rules, alert rules, manual games, layouts; never secrets), clear all history (confirmation).
- Demo Mode is not built; Settings says so (every number is real).

### Verified (on Maroon's PC)
- `cargo test -p mp-reports` 2 pass: CSV round trip (constant column count, quotes, BOM, CRLF, formula neutralised) and a multi-page PDF
  with a correct xref offset, WinAnsi degree sign and escaped parentheses.
- UI: Performance report previewed with real recorded data; exported PDF via the save dialog and opened it with an independent PDF reader:
  2 pages, vector charts, tables and redacted machine name all render. A first export showed legends overlapping headings and an orphaned
  heading; both fixed and re-verified.
- UI: exported CSV re-imported with PowerShell `Import-Csv` (an RFC 4180 parser like Excel's): 644 rows, 6 consistent columns.
- Backup/restore round trip: Back up now (1.7 MB) → switched to light theme → Restore → confirmation dialog → app returned to the backed-up
  dark theme; the safety copy was written (then removed, as it came from this test).

### Pending
- Rendering at 200 % DPI was not separately captured; the charts are vector paths, so they scale without resampling.
- Excel itself is not installed for testing; compatibility rests on the RFC 4180 + BOM format and the `Import-Csv` check.
- Import settings and Clear all history were not run on Maroon's data.
---

## M8 — AI Assistant ✅

### Built
- `crates/ai`: redaction (user name, home paths and any `C:\Users\<name>`, PC name, IPv4, IPv6 incl. compressed forms (validated by parsing so
  times like 12:30:45 survive), MACs, known serials; each kind switchable, all on by default), prompts for four intents (summarise health,
  explain a metric, interpret Event Log errors, troubleshoot), exact request bodies for Ollama (local only: 127.0.0.1/localhost), Anthropic and
  OpenAI-compatible (https only), reply parsing, and suggestions restricted to an allow-list of in-app destinations.
- App: status with a clear "Not configured" state (off / Ollama unreachable / no key / no model); API keys in Windows Credential Manager
  (`keyring`, never in SQLite, files, previews or logs); context from live telemetry, top memory users, recent alerts, or System/Application
  error events read locally with `wevtutil`; preview dialog shows the exact URL, headers (key masked) and JSON body; previews are single-use;
  Send transmits exactly the previewed body; replies show suggestion buttons that only navigate. The assistant cannot run anything.
  Requests are logged (provider, URL, size only).

### Verified (on Maroon's PC)
- `cargo test -p mp-ai` 8 pass, incl. golden "no identifying details survive redaction" and "fixed prompt carries no personal name".
- Acceptance: Ollama is not installed here → turning the assistant on shows "Not configured: Ollama is not reachable at http://127.0.0.1:11434…";
  the rest of the app kept working.
- Payload preview: with a temporary dummy Anthropic key, the "Summarise health" preview contained no user name, home path or IP. It did
  contain "Maroon's Personal" in the fixed system prompt, which matches this PC's name; the prompt was made name-free and a golden test added.
  The request was cancelled (nothing sent); the dummy key was deleted from Credential Manager (`cmdkey /list` shows none) and the assistant
  set back to off/Ollama.

### Pending
- No real answer was fetched: there is no Ollama install and no real API key on this PC. Response parsing is unit-tested per provider.
- "Network disconnected" was not physically tested (disconnecting would cut this session); the not-configured path is the same code.

---

## M9 — Hardening and release ✅

### Built
- Tauri ACL: `build.rs` generates the command list from `src/lib.rs` into `permissions/main-window.toml`; the main window gets every app
  command, the overlay window only `get_latest`, `get_settings` and event listening.
- One explicit Windows manifest (`src-tauri/app.manifest`): asInvoker, Windows 10/11 `supportedOS`, Common Controls v6. Verified in the
  release exe's RT_MANIFEST resource (single entry). MinGW's linker still prints ".rsrc merge failure: multiple non-default manifests"
  because GCC always links its own `default-manifest.o`; the linker drops that one, so the message is harmless (MSVC builds do not show it).
- Release build fixes: Vite 8 minifies with Oxc (the `minify: "esbuild"` setting needed a separate esbuild install); `productName` uses a
  typographic apostrophe (Maroon’s Personal) because Tauri's NSIS `NSISCOMCALL` macro single-quotes paths and an ASCII apostrophe split them.
- Docs: README (features, install, build, shortcuts, troubleshooting, signing), docs/ARCHITECTURE.md, docs/SENSORS.md, docs/PRIVACY.md
  (every network destination), docs/REPORTS.md (CSV schema and averaging).

### Verified (on Maroon's PC, release build)
- Installers: NSIS `Maroon’s Personal_0.1.0_x64-setup.exe` (4.1 MB) and MSI (5.5 MB) built with LTO. NSIS silent install as a standard user:
  exit 0, Apps & features entry, Start menu shortcut, app launched from `%LOCALAPPDATA%\Maroon’s Personal`. Silent uninstall: exit 0,
  program files, entry and shortcut removed; user data in `%LOCALAPPDATA%\MaroonsPersonal` kept. MSI opened with the Windows Installer API:
  correct name/version, per-machine (`ALLUSERS=1`, so it needs admin to install; not installed here).
- Section 11 sweep: no `Math.random`, placeholder or fake values in app code; the only RNG is the confirmation token; the mock collectors are
  `#[cfg(test)]`; nothing emits the `simulated` status. All icon-only buttons have accessible names; no `<img>` without `alt`.
- Tests: `tsc` clean, Vitest 48/48, `cargo test --workspace` 106 passed (1 ignored: the real Recycle Bin test).

### Performance budget (release build, 16 logical CPUs; CPU is % of the whole machine)
| Scenario | Target | Measured |
|---|---|---|
| Idle in tray, default intervals (5 min) | ≤ 0.5 % | **0.05 %** (backend 0.04 %) |
| Overview open, 1 s refresh (60 s) | ≤ 2 % | **0.25 %** (backend 0.15 %) |
| Rust backend memory | ≤ 60 MB | **19 MB private**, 59 MB working set |
| Total incl. WebView2 | ≤ 250 MB | **114 MB private working set** (97 MB in tray); 435 MB if every process's full working set is summed |
| Cold start to interactive | ≤ 2.5 s | Window 0.1–0.25 s; first live value on screen **≈ 1.0 s** (3 runs, warm disk cache) |
| Live chart rendering | 60 fps | Not measured with a frame counter (see Pending) |

The summed working set counts shared WebView2/Edge DLL pages once per process (7 processes), so it overstates real use; the private working
set is the figure Task Manager shows. Measured with `scratchpad/perf.ps1` and `ttc.ps1` (process tree CPU time and UI Automation).

### Pending
- 60 fps chart rendering and a cold start straight after a reboot were not measured.
- End-to-end WebdriverIO tests are not set up (see LIMITATIONS).
- The MSI was not installed (needs admin).

---

## M10 — Power Toolkit: Right Now, Memory, Quick Actions ✅

### Built
- **Right Now** (`/right-now`): processes grouped into apps (same name, helper processes, windowless children in the app's folder),
  a plain-language headline written from live numbers by fixed templates, top CPU / memory / disk / GPU cards with Open location,
  Lower priority, End… and Ask AI, a sortable app table with expandable processes, "what changed in the last 60 s" and Leak watch.
- **Memory** (`/memory`): a pressure verdict (Enough / Getting tight / Short) from available memory, commit charge, hard faults and the
  compression store, each shown as evidence; a breakdown bar (in use, compressed, modified, standby, free) with explanations; the top
  12 apps with 1 h / 24 h trends (recorded once a minute, kept 2 days); honest "what helps" tips; trim one app's working set (advanced);
  the standby list is handed off to Microsoft's RAMMap rather than cleared by the app.
- **Leak watch**: a background sampler (once a minute, also in the tray) flags a process only after 30+ minutes of steady growth
  (≥ 64 MB and ≥ 10 %, R² ≥ 0.85). It never acts on its own.
- **Quick Actions** on Overview, in the tray menu and in the command palette: clean safe junk, empty Recycle Bin, close the heaviest app,
  restart Explorer, flush DNS, switch profile. Every one goes through the usual preview → confirm flow.
- The Overview health summary now uses the Memory page's pressure verdict, so the two pages never disagree.

### Verified (on Maroon's PC, dev build, ~89 % RAM in use)
- Right Now grouped 376 processes into 127 apps (e.g. Visual Studio Code ×32, Service Host ×92); the hotspot cards and the headline
  matched Task Manager's order.
- Memory showed "Getting tight" at 11–12 % available with 70 % commit, which is correct under the rules; trends appeared for all 12 apps
  after two samples.
- Quick action Clean: the scan → preview dialog listed 5 safe categories (11.7 GB); cancelled, so nothing was removed.
- Quick action Flush DNS: found that this Windows build (26300) refuses `ipconfig /flushdns` without administrator, and that the dnsapi
  and `Clear-DnsClientCache` equivalents report success without clearing anything (checked with `Resolve-DnsName -CacheOnly`). The
  action now falls back to a UAC prompt for that one command.
- Bugs found by running it and then fixed: the Clean quick action read the wrong result field; the trend table had 12 rows but only
  8 histories; the table columns ran together; there was a duplicate command-palette key.
- Leak watch: a test process growing 4 MB every 30 s was flagged after 33 minutes (66.8 MB → 334 MB, ≈ 485 MB/hour, R² 1.00); no other
  process was flagged. "Close app…" is now offered only for apps with a window (the test process had none).
- Tests: `tsc` clean, Vitest 55/55, `cargo test --workspace` 124 passed (1 ignored).

### Pending
- Flush DNS UAC path (accept and decline) and Restart Explorer / Close heaviest app, which need someone at the PC.

---

## Dual GPU page ✅
- `/gpus`: both GPUs with live load and memory, which screen each is wired to (`QueryDisplayConfig`), whether game frames reach each
  screen directly or are copied through the other GPU (hybrid mode), the apps using each GPU now (PDH GPU Engine split per adapter),
  one-click "free up the RTX" for everyday apps on the dedicated GPU, and the per-app GPU preference (`HKCU\…\UserGpuPreferences`,
  the Windows Settings → Graphics setting; only the `GpuPreference` token is changed, other tokens are kept).
- "Power saving" / "High performance" GPUs come from DXGI `EnumAdapterByGpuPreference`, the mapping Windows itself applies.
- Verified on Maroon's PC: built-in screen → Radeon 780M (hybrid), AOC monitor → RTX 4060 (direct); Wallpaper Engine was found using
  15 % of the RTX and offered for moving; the existing game preferences (League, Warframe, Fallout 76, Minecraft) were read correctly.
  No preference was changed during testing.
- Tests: Rust `gpu_pref` (4) and per-adapter split (1); Vitest `gpu/model` (3).

## Zero footprint when not running ✅
- Audit on the reference PC: after the app stopped, 0 of its processes (incl. 6 WebView2 helpers), 0 services, 0 scheduled tasks,
  0 Run-key / Startup-folder entries, 0 drivers. Launch at login is off by default; FPS uses an already-installed PresentMon only (the
  `PresentMon_x64` seen in process lists is started by NVIDIA's FrameView service, not this app).
- Closing with X hides to the tray (default); the first time, a notification explains that it is still running and how to Quit. Settings →
  Startup states what remains after quitting. The notification was not visible in the dev build (Windows only shows toasts for an
  installed app's ID); to be checked with the installed build.

---

## Performance modes and fan control ✅
### Built
- `/modes`: Quiet / Balanced / Performance switch the Windows power mode (powrprof overlay, no admin) and, on Lenovo Legion, the firmware
  thermal/fan mode (GameZone `SetSmartFanMode` 1/2/3, the same as Fn+Q). Live panel: CPU load and clock, CPU temperature, CPU and GPU
  fan speeds (from the Legion firmware), GPU load/temperature/power/clock (NVML).
- Fan speeds come from `LENOVO_OTHER_METHOD.GetFeatureValue` (0x04030001 CPU fan, 0x04030002 GPU fan) on newer Legions. GameZone
  `GetFan1Speed` is only used when `GetFanCount` > 0: on the 16APH8 it reports 0 fans and 0 RPM while the fans spin at 4,300 RPM, so
  it is not trusted. When neither source answers, the page says "Not reported by this laptop" instead of showing 0.
- Optional helper for the admin-only Legion calls: a readable PowerShell script installed with one UAC prompt into Program Files
  (admin-only writable; its SHA-256 is checked before copying), registered as a scheduled task with **no triggers** (S4U, highest
  privileges, startable only by the user). It handles `status`, `set_mode` (1–3 only) and `watch` (live readings while the page is open,
  exiting ~8 s after the page closes). Removable from the page; an outdated copy is flagged with a Reinstall button.
- Zero lasting effect: the state before the first switch is saved; quitting restores it; after a crash or shutdown it is restored at
  the next start.
- Profiles (Performance page and per-game "Profile while playing") now include a performance mode. The built-in Quiet / Balanced /
  Performance profiles use the Balanced plan plus the matching mode, because on this PC only the Balanced plan exists, so the old
  High performance / Power saver plans changed nothing. A game with the Performance profile switches the laptop to Performance mode
  while it runs and back afterwards.
- Fixed: an applied profile (power plan, priorities) used to outlast the app. It is now reverted on quit and, after an unclean
  exit, at the next start, the same as performance modes.
### Verified on Maroon's PC (Legion Slim 5 16APH8)
- Power mode round trip without admin: Best performance → Balanced (read back) → Best performance (`power_mode_round_trip`).
- Helper installed through the UAC prompt (twice: first install and the update to the newer fan source). The task exists with no
  triggers and state Ready, and no helper process remained after each request or watch.
- `status`: mode 3, CPU 76–78 °C, GPU 44 °C, fans 4,300 RPM. `set_mode` Performance → Balanced (read back 2) → Performance (read back 3).
  `watch`: 6 readings in 14 s with fans falling 4,300 → 3,300 RPM as the CPU cooled (`helper_end_to_end`).
- Tests: Rust `perf` (5 + 3 ignored live checks), Vitest `perf/model` (3).
### Not yet verified
- Applying a profile with a performance mode from the page or by starting a game (compiles; the mode functions it calls were
  verified above).
- Restore on quit from the tray, and removing the helper from the page (both need clicks in the app; the functions they call were
  verified above).

---

## M11 — Clean Up (in progress, branch `feature/m11-cleanup`)
### Built
- **Undo** for every recycled removal (temp cleanup and duplicate deletion): Storage → Clean up → history → *Undo…* puts each file
  back from the Recycle Bin (via `IFileOperation` restore). Each file is matched by its original path and deletion time; existing
  files are never overwritten. Each removal can be undone once; permanent deletions are not offered.
- **Safety Net**: files the Recycle Bin cannot take are moved to a hidden `.MaroonsPersonal-SafetyNet` folder on the same drive
  instead. Those are files bigger than the bin's per-drive `MaxCapacity`, files on a bin set to `NukeOnDelete`, and files on drives
  without a bin. The move is a rename, so it is instant and byte-identical. Each run has a `manifest.jsonl`. The panel offers
  *Put back…* and *Empty…*; runs older than 7 days are emptied at the next start and logged.
- Fixed: such files used to be reported as "in use or locked" after the bin refused them.
- History now includes duplicate deletions (`files.delete`), not only cleanups.
- **Review tier**: old installers, disk images and archives in Downloads (30 days to 1 year unchanged; Downloads found through its
  known-folder ID, so a moved Downloads folder works). Nothing is pre-selected; selected files go to the Recycle Bin and can be undone.
  Cloud placeholders are skipped.
### Verified
- Rust `safetynet` tests: move in → listed → collision refused → restored byte-identical (100 kB pattern), purge deletes only
  listed files and refuses `../` run ids, bin limits read for the system drive. Live (ignored) test: a file recycled to the real
  Recycle Bin and put back with identical bytes.
- Vitest `storage/undo` (which history entries offer Undo). Rust `old_downloads` test: only old installers and archives are listed.
### Not yet verified
- The Undo and Safety Net buttons in the running app (need clicks; the functions they call are tested above).
### Not built yet (rest of M11)
- Near-duplicate photos (perceptual hash), "what grew this week" snapshots, and the Advanced tier (component store, hibernation file,
  restore points, compression), which needs administrator.
