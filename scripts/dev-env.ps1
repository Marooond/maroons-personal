# Dev environment for Maroon's Personal: puts cargo and the MinGW toolchain on PATH for this shell.
# Usage:  . .\scripts\dev-env.ps1
# Works with the GNU Rust host + WinLibs (installed per user, no admin) or, if those aren't found, whatever
# cargo/gcc/MSVC is already on PATH.
$cargoBin = Join-Path $env:USERPROFILE ".cargo\bin"
if (Test-Path $cargoBin) { $env:Path = "$cargoBin;" + $env:Path }

$winlibs = Get-ChildItem (Join-Path $env:LOCALAPPDATA "Microsoft\WinGet\Packages") -Directory -Filter "BrechtSanders.WinLibs*" -ErrorAction SilentlyContinue |
  ForEach-Object { Join-Path $_.FullName "mingw64\bin" } | Where-Object { Test-Path $_ } | Select-Object -First 1
if ($winlibs) { $env:Path = "$winlibs;" + $env:Path }
