# Sensors and sources

Every metric → where it comes from → what it needs. "User" = works as a standard user.

| Metric | Source (API) | Privilege | Notes |
|---|---|---|---|
| CPU utilisation | PDH `\Processor Information(_Total)\% Processor Utility` (fallback `% Processor Time`) | User | Same figure as Task Manager |
| Per-core load | PDH `\Processor Information(*)\% Processor Utility` | User | |
| Effective clock | PDH `Processor Frequency` × `% Processor Performance` | User | |
| Queue length, context switches | PDH `\System\*` | User | |
| CPU package temperature | none | Kernel driver | Always N/A: "Requires optional sensor driver" |
| ACPI thermal zone | PDH `\Thermal Zone Information(*)\Temperature` | User | Firmware zone, labelled as not the CPU die |
| Memory total/available/used % | `GlobalMemoryStatusEx` | User | |
| Commit, system cache | `GetPerformanceInfo` | User | |
| Standby / modified / free, pools, hard faults | PDH `\Memory\*` | User | |
| GPU utilisation (per engine, per adapter, per process) | PDH `\GPU Engine(*)\Utilization Percentage` | User | Busiest engine type per adapter (Task Manager method) |
| VRAM used | PDH `\GPU Adapter Memory(*)\Dedicated Usage` | User | Totals from DXGI `DXGI_ADAPTER_DESC1` |
| NVIDIA temperature, power, clocks, fan | NVML (`nvml.dll` from the driver) | User | Read only while the GPU is active; laptop fans not reported |
| AMD / Intel GPU temperature | none | — | Unsupported (ADLX not integrated) |
| Disk active %, read/write, queue, latency | PDH `\PhysicalDisk(*)\*` | User | |
| Volume capacity | `GetDiskFreeSpaceExW` | User | Fixed and removable only |
| Disk model, media, bus, health | WMI `root\Microsoft\Windows\Storage` `MSFT_PhysicalDisk`, `MSFT_Partition` | User | |
| SMART / wear / drive temperature | WMI `MSFT_StorageReliabilityCounter` | Admin | `permission_required` |
| BitLocker state | Shell property `System.Volume.BitLockerProtection` | User | |
| Network throughput per adapter | `GetIfTable2` | User | Physical adapters only |
| Adapter IPs, gateway, DNS, DHCP | `GetAdaptersAddresses` | User | |
| Wi-Fi SSID, signal, RSSI, band, channel | WLAN API (`WlanQueryInterface`, `WlanGetNetworkBssList`) | User + location permission for SSID | |
| Connections | `GetExtendedTcpTable` / `GetExtendedUdpTable` | User | |
| Per-process bandwidth | ETW kernel network | Admin | Not implemented; shown as "Requires administrator" |
| Battery charge, AC | `GetSystemPowerStatus` | User | |
| Battery design/full capacity, cycles, rate | WMI `root\WMI` `BatteryStaticData`, `BatteryFullChargedCapacity`, `BatteryCycleCount`, `BatteryStatus` | User | |
| Processes (CPU, memory, I/O, threads, handles) | `NtQuerySystemInformation(SystemProcessInformation)` | User | I/O counts all devices |
| Process path, user, elevation, critical flag | `OpenProcess(QUERY_LIMITED)` + token / `IsProcessCritical` | User (admin for protected/elevated processes) | |
| Command line | `NtQueryInformationProcess(ProcessCommandLineInformation)` | User (admin for elevated) | |
| Startup programs | Run keys, Startup folders, Task Scheduler (`ITaskService`), `StartupApproved` | User | Impact not measured |
| Installed apps | Uninstall registry keys + WinRT `PackageManager.FindPackagesByUserSecurityId` | User | |
| Inventory | WMI `Win32_Processor/BaseBoard/BIOS/ComputerSystem/PhysicalMemory/OperatingSystem`, DXGI, display-class registry key, `QueryDisplayConfig`, SetupDi + `Enum` registry keys | User | Avoids queries that wake a sleeping dGPU |
| Power plans | `PowerEnumerate`, `PowerGetActiveScheme`, `PowerSetActiveScheme` | User | |
| FPS / frame time | Intel PresentMon (ETW) | Performance Log Users or admin | Not integrated; N/A |
