# LIMITATIONS — Maroon's Personal

What is partial, needs administrator rights, needs a driver, or is unsupported, with the reason and the fallback the app offers.

## Build and toolchain
| Item | Reason | Fallback |
|---|---|---|
| Local builds use the Rust GNU toolchain, not MSVC | MSVC Build Tools need an elevated install | CI builds with MSVC; installing VS Build Tools later needs no code changes |
| Installers are unsigned | No code-signing certificate | Windows SmartScreen shows "Windows protected your PC" → *More info* → *Run anyway*. See README "Signing" |

## Processes and performance
| Item | Reason | Fallback |
|---|---|---|
| Path, user, command line of elevated/service processes | Windows denies a limited handle to non-admins | Shown as "Requires administrator"; the row still shows CPU/memory/I/O |
| Ending elevated or service processes | `TerminateProcess` is denied without admin | Error says "Requires administrator"; nothing is half-done |
| Per-process "I/O" column | Process transfer counters cover all devices (disk, network, other), not disk only | Labelled "I/O (all devices)" with a tooltip; disk-only per process needs ETW/admin |
| Signer/publisher verification | Not implemented yet | Publisher from the version resource is shown and labelled as *not* a signature (M5) |
| Realtime priority | Can starve the whole system | Not offered; highest is High |
| Profiles on this PC: only the Balanced plan exists | Laptop ships one plan; Windows 11 power mode slider has no documented API | Diff marks the plan "not available"; "Open power settings" hands off to Windows |
| Startup impact | Windows measures it with boot tracing this app does not run | Shown as "Not measured" |
| Enabling/disabling startup items | StartupApproved writes are undocumented | Read-only list; "Change in Windows Settings" / Task Scheduler hand-offs |
| Frame rate of the process grid | Not profiled | Virtualised rendering; to be measured in M9 |
## Sensors (M2)
| Item | Reason | Fallback |
|---|---|---|
| CPU package temperature, fans, voltages | No user-mode Windows API; needs a kernel driver | Shown as N/A "Requires optional sensor driver". On Lenovo Legion, CPU temperature and both fans come from the firmware through the performance helper (Performance modes page). Optional LibreHardwareMonitor/PawnIO sidecar only with consent (not installed; WinRing0 never) |
| ACPI thermal zone | Firmware sensor, often not the CPU die | Shown separately and labelled "not the CPU die" |
| AMD Radeon 780M temperature/power/clock | ADLX not integrated | `unsupported` with reason; utilisation and VRAM still shown (PDH) |
| NVIDIA sensors while the dGPU sleeps | Querying NVML wakes an Optimus GPU and drains the battery | Read only while the GPU is active; otherwise `unavailable` "GPU idle/asleep" |
| Laptop GPU fan speed | Fans are controlled by the embedded controller; NVML reports nothing | `unsupported` with reason |
| SMART / wear / drive temperature | MSFT_StorageReliabilityCounter needs admin | `permission_required` |
| Network drives in capacity tiles | A disconnected share can block for seconds | Not polled; fixed and removable volumes only |

## Storage and network (M4)
| Item | Reason | Fallback |
|---|---|---|
| Per-process network bandwidth | Needs ETW kernel network events (admin) | "Requires administrator"; Connections shows which programs have connections, without estimates |
| Wi-Fi SSID on recent Windows 11 builds | Windows hides it unless location access is allowed for desktop apps | `permission_required` with the Settings path |
| Windows Temp cleanup | Users usually cannot read C:\Windows\Temp | Category shows "Requires administrator" |
| Recycled files and free space | Recycled files still occupy the disk | The run log reports estimate and measured change separately; permanent delete is a separate, clearly worded option |
| Files larger than the Recycle Bin can hold | The bin refuses them (and some drives have no bin at all) | Moved to the Safety Net: a hidden folder on the same drive, restorable from Storage → Clean up, emptied after 7 days. The bin's limit is read from its per-drive setting; when unknown, files over 1 GB go to the Safety Net |
| Undo after the Recycle Bin was emptied | Emptied files are gone for good | Undo says how many files are no longer in the bin; permanent deletion is never undoable and is labelled so |
| Ping / traceroute | ICMP via IcmpSendEcho is IPv4 only | IPv6 hosts are reported as having no IPv4 address |
| DNS timing | Uses the system resolver, which caches | Result says "(may be cached)" |
| Bandwidth history | Integrated from throughput recorded while the app runs | Labelled "recorded while Maroon's Personal was running" |
| BitLocker on Windows Home | Home edition has Device Encryption, not BitLocker; the Shell reports code 0 | Shown as "Off or not available on this edition" |
## Applications and games (M5)
| Item | Reason | Fallback |
|---|---|---|
| App sizes | Many installers do not write EstimatedSize; Store packages report none | Shown as "—" (not guessed) |
| Differences from Settings → Installed apps | Settings also lists some per-machine Store provisioned packages and hides a few entries by internal rules | Same filters as Settings for registry entries; Windows built-in Store apps are labelled and cannot be uninstalled here |
| Uninstall | Hand-off only, by design | Vendor uninstaller or Windows Settings; never a quiet/silent command |
| EA app, Battle.net games | No documented local game list | Add manually (exe + arguments) |
| Ubisoft / Riot / Xbox detection | Best effort (folder names, default paths, MicrosoftGame.config) | Add manually if missed |
| Steam tools counted as games (e.g. Wallpaper Engine) | Steam lists them as apps | Per-game "Track play sessions" switch |
| FPS / frame time | Needs Intel PresentMon (ETW) | N/A until PresentMon is installed |
| Overlay over exclusive fullscreen | Windows does not composite other windows over exclusive fullscreen | Works over windowed and borderless games |
| Signature verification of executables | Not implemented | Publisher from version info is labelled as not a signature |
## Automation and alerts (M6)
| Item | Reason | Fallback |
|---|---|---|
| Rules when the app is closed | Rules run inside the app (window or tray) | Turn on Launch at login; a Task Scheduler task is not registered |
| "Run command" action | Deliberately not implemented | Use "Start a program" with a specific executable |
| "End a program" action | Ending processes always needs a human | The rule creates a pending item; you end it from Processes |
| Folder trigger | Watches the folder itself, not sub-folders | Point the rule at the folder you want watched |
## Reports, AI and release (M7–M9)
| Item | Reason | Fallback |
|---|---|---|
| Demo Mode | Not built; the `simulated` status exists in the data model but nothing emits it | Every value on screen is real or labelled N/A |
| AI replies | Not tested end-to-end (no Ollama install or API key on the reference PC) | Request bodies and reply parsing are unit-tested per provider |
| Code signing | No certificate | Unsigned builds; SmartScreen "More info → Run anyway"; see README → Signing |
| Automatic updates | Deliberately absent (no network calls the user did not start) | Install a newer build over the old one |
| End-to-end UI tests | WebdriverIO + tauri-driver not set up (needs msedgedriver matching WebView2) | Verified by hand with UI Automation scripts; logic covered by Rust and Vitest tests |
| Excel | Not installed on the reference PC | CSV checked with an RFC 4180 parser (`Import-Csv`) |
| MSI installer | Tauri's WiX template installs per-machine (needs admin) | Use the NSIS installer: per-user, no admin |
| Memory figure | The spec's 250 MB total is met as private working set (114 MB); summing each process's full working set gives ≈ 435 MB because WebView2's 7 processes share DLL pages | Both figures are in PROGRESS.md |
| Linker message on MinGW builds | GCC always links its own default manifest; ld drops it in favour of the app's | Harmless; MSVC (CI) builds don't print it |

## Power Toolkit: Right Now, Memory, Quick Actions (M10)
| Item | Reason | Fallback |
|---|---|---|
| Per-app network use | Needs kernel network tracing (ETW), which needs administrator | Column shows N/A with a "Requires administrator" chip; the Network page shows totals and per-connection owners |
| Clearing standby memory | Not built on purpose: standby is a cache Windows hands out instantly, and clearing it slows the next app launch | The Memory page explains this and links to Microsoft's RAMMap for anyone who still wants to |
| "Free RAM" / RAM booster | Not built on purpose: it only moves pages to the page file and they come straight back | Close or restart the app that is using the memory |
| Registry cleaner | Not built on purpose: no measurable benefit, real risk of breaking apps | None needed |
| Driver updater | Not built on purpose: drivers come from Windows Update or the device maker | Windows Update; the maker's support page |
| Memory leak watch | Only flags steady growth over 30+ minutes while the app is running; can't tell a leak from a legitimately growing cache | Flags say "possible memory leak" and note it may be a normal growing cache; restart the app if it keeps climbing |
| App grouping | Heuristic (same name, helper names, child in the parent's folder); a few apps may show as two rows | Expand a row to see every process; Processes page lists them individually |
| Restart app | Starts the program fresh, without the files or arguments it was opened with | Reopen your files after the restart |
| App memory history | Kept for 2 days, top 20 apps, one point a minute | Charts show "not enough history yet" until data exists |

## Dual GPU
| Item | Reason | Fallback |
|---|---|---|
| Both GPUs rendering one game | Mixed AMD + NVIDIA multi-GPU only works if the game implements DirectX 12 multi-adapter (almost none do); it can't be enabled from outside | Keep the game alone on the dedicated GPU and move everyday apps to the integrated one |
| Switching the laptop's GPU mode (MUX / hybrid ↔ discrete) | Vendor firmware setting; on Lenovo it needs administrator WMI and a restart, and a wrong value can leave the screen blank | The page explains the FPS difference; switch it in the maker's app (Lenovo Legion Space/Vantage) |
| Per-app GPU preference | Applies the next time the app starts; a few apps pick their GPU themselves and ignore it | Restart the app; check its own graphics settings |

## Performance modes and fans
| Item | Reason | Fallback |
|---|---|---|
| Fan and thermal control | Only Lenovo Legion (GameZone WMI) is supported, and it needs administrator | One-time helper (one UAC prompt); other laptops: the maker's app |
| Fan speeds on older Legions | GameZone fan readings are only trusted when the firmware reports a fan count above 0 | "Not reported by this laptop" instead of a fake 0 RPM |
| Custom fan curves / fixed fan speed | Writing fan tables to firmware can overheat the laptop if wrong; not offered | Quiet / Balanced / Performance modes (the same as Fn+Q) |
| Windows power mode | Windows applies it only on the Balanced power plan | The page warns when another plan is active |
| Restore after Windows shuts down with the app open | Windows may end the app without a clean exit | The original settings are put back the next time the app starts |
