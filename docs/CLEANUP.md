# Clean up: what is removed, from where, and what you lose

Every cleanup is **Scan → Preview → Confirm → Verify → Undo**. Scanning only reads. Nothing is removed until you confirm the exact
list, and files go to the **Recycle Bin** unless you tick "Delete permanently".

## Safe tier (Storage → Clean up)

| Category | Exact location | Rule | What you lose |
|---|---|---|---|
| Your temporary files | `%TEMP%` | older than 24 h; files in use are skipped | nothing you need |
| Windows temporary files | `C:\Windows\Temp` | older than 24 h; usually needs administrator to read | nothing you need |
| Chrome / Edge / Brave cache | `…\User Data\<profile>\Cache\Cache_Data`, `Code Cache`, `GPUCache` | only while that browser is closed | sites load a little slower once |
| Firefox cache | `%LOCALAPPDATA%\Mozilla\Firefox\Profiles\*\cache2` | only while Firefox is closed | sites load a little slower once |
| DirectX and GPU shader caches | `%LOCALAPPDATA%\D3DSCache`, `NVIDIA\DXCache`, `NVIDIA\GLCache`, `AMD\DxCache`, `AMD\DxcCache`, `AMD\VkCache` | all files | games may stutter briefly while shaders rebuild |
| Thumbnail cache | `%LOCALAPPDATA%\Microsoft\Windows\Explorer` | only `thumbcache_*` and `iconcache_*` | thumbnails are regenerated as you browse |
| Crash dumps and error reports | `%LOCALAPPDATA%\CrashDumps`, `…\WER\ReportArchive`, `…\WER\ReportQueue` | all files | old crash data for developers |
| Recycle Bin | all drives | emptied only on its own confirmation | everything in it, permanently |

Cookies, passwords and browsing history are never touched. Cookie and password files are never deleted.

## Review tier (nothing pre-selected)

| Finding | Where | Rule | What you lose |
|---|---|---|---|
| Old installers and archives | your Downloads folder (wherever it is) | `.exe .msi .msix .appx` installers, `.iso .img` images, `.zip .7z .rar .tar .gz .xz .bz2` archives not changed for the chosen time | the file; re-download it if you need it again |

You tick each file. They go to the Recycle Bin and can be undone.

## Never touched

Registry "cleaning", `C:\Windows` (except `C:\Windows\Temp`), `System32`, `SysWOW64`, `WinSxS`, the driver store, `servicing`,
`Program Files`, `ProgramData`, the page, swap and hibernation files, boot files, drive roots, and links or junctions. Automatic
categories never touch Documents, Desktop, Pictures, Music, Videos or Downloads. Files there are only removed when you pick them
one by one (for example a duplicate copy). Golden tests in `crates/actions/src/paths.rs` prove these paths are refused.

## Undo and the Safety Net

- **Undo** (history → *Undo…*) puts recycled files back from the Recycle Bin to where they were. It never overwrites a file that
  now has the same name. Files already emptied from the bin cannot come back, and the result says how many.
- **Safety Net**: a file the Recycle Bin cannot take (bigger than the bin allows, a bin set to delete immediately, or a drive with
  no bin) is moved to a hidden `.MaroonsPersonal-SafetyNet` folder on the **same drive**. The move is instant and uses no extra space.
  The space is only freed once the Safety Net is emptied, and the page says so. Put back or empty each run by hand; runs older
  than 7 days are emptied the next time the app starts.
- **Measured, not guessed**: every run records the estimate and the drive's actual free-space change.