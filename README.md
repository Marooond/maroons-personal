# Maroon's Personal

A local-first Windows 11 control centre: see what the PC is doing, understand why it is slow, hot or full, and safely let it look after itself.
Every number comes from a real Windows API on this PC, or is labelled N/A with the reason. Nothing is uploaded.

## What's in it

| Page | What it does |
|---|---|
| Overview | Live tiles with provenance chips, a transparent health summary (rules + evidence, no score), customisable layouts |
| Hardware | Live sensors, inventory (CPU, GPU, board/BIOS, RAM modules, disks, displays, devices), sensor availability with reasons, history (1 h–30 d) |
| Performance | Per-core CPU, memory pressure, GPU engines, disks, top consumers, startup programs, profiles with diff → apply → verify → revert |
| Processes | Every process (virtualised), tree view, details, priority, End task / End tree with confirmation; critical processes are locked |
| Storage | Drives and health, space analyser (treemap), exact duplicate finder, safe cleanup to the Recycle Bin with a run log |
| Network | Per-adapter traffic, Wi-Fi details, step-by-step diagnostics, traceroute, usage history, connections |
| Applications | Installed apps (registry + Store); uninstall always hands off to the app's own uninstaller or Windows Settings |
| Automation | When / If / Then rules, dry-run previews, first-run approval for file moves, history with undo, alerts and thresholds |
| Game Centre | Steam/Epic/GOG/Ubisoft/Riot/Xbox detection, launch, session stats, per-game profile, overlay |
| AI Assistant | Optional (off by default); Ollama (local) or a cloud provider; shows the exact redacted request before sending |
| Reports | Performance, hardware, storage, network, games, automation, health → preview, CSV, PDF |
| Settings | Theme/accent, startup, refresh rates, notifications, privacy, sensors, data (backup, restore, export, clear) |

Screenshots: run the app; the PROGRESS.md log describes what each page shows on the reference PC.

## Requirements

- Windows 10 or 11 (x64). Developed and verified on Windows 11 Home 26300.
- Microsoft Edge WebView2 Runtime (preinstalled on Windows 11; the installer fetches it if missing).
- No administrator rights needed. Features that need admin say so (shield / "ADMIN" chip).

## Install

Run `Maroon’s Personal_0.1.0_x64-setup.exe` (NSIS, per-user, no admin) or `Maroon’s Personal_0.1.0_x64_en-US.msi`
(the file names use a typographic apostrophe because the NSIS scripts cannot quote a plain one). The builds are **unsigned**, so Windows SmartScreen may say
"Windows protected your PC": choose **More info → Run anyway**. See *Signing* below.

## Build from source

```powershell
# Toolchain used on Maroon's PC (no admin): Rust GNU host + WinLibs MinGW-w64.
# Install once: rustup (default host x86_64-pc-windows-gnu) and `winget install BrechtSanders.WinLibs.POSIX.MSVCRT --scope user`.
. .\scripts\dev-env.ps1          # puts cargo and gcc on PATH for this shell
npm ci
npx tauri dev                    # run in development
npx tauri build                  # release exe + NSIS + MSI in src-tauri\target\release\bundle
```

The MSVC toolchain also works (CI uses it). Tests: `npm test`, `npx tsc --noEmit`, `cd src-tauri; cargo test --workspace`.

## Usage tips and shortcuts

| Keys | Action |
|---|---|
| Ctrl+K | Command palette: pages, processes, apps, settings, actions |
| Ctrl+1 … Ctrl+9 | First nine pages |
| Ctrl+, | Settings |
| Ctrl+F | Search on the current page |
| Ctrl+Shift+R | Reports |
| Esc | Close dialogs |
| Ctrl+Shift+O | Toggle the game overlay (only after you enable it in Game Centre) |

Closing the window keeps the app in the tray (change in Settings → Startup). Tray menu: open, switch profile, pause automations, quit.

## Troubleshooting

- **A value shows N/A**: hover the chip for the reason and source; Hardware → Sensor availability lists everything this PC can and cannot report.
- **Something says "Requires administrator"**: that data is only available elevated; the rest of the app is unaffected.
- **Logs**: Settings → About → Open log folder (`%LOCALAPPDATA%\MaroonsPersonal\logs`). Data lives in `%LOCALAPPDATA%\MaroonsPersonal\data`.
- **Start over**: quit from the tray and delete `%LOCALAPPDATA%\MaroonsPersonal` (back up first from Settings → Data if you want your history).

## Signing

Builds are unsigned. To sign, obtain a code-signing certificate and set `bundle.windows.certificateThumbprint` (and `digestAlgorithm`,
`timestampUrl`) in `src-tauri/tauri.conf.json`, or sign the produced `.exe`/`.msi` with `signtool sign /fd SHA256 /tr <timestamp-url> /td SHA256`.

## Documentation

`docs/ARCHITECTURE.md` · `docs/SENSORS.md` · `docs/PRIVACY.md` · `docs/REPORTS.md` · `PROGRESS.md` (what was built and verified) · `LIMITATIONS.md` (what is partial and why).
