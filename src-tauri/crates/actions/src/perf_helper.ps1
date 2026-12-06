# Maroon's Personal - performance helper.
#
# Installed only with your permission (one administrator prompt) into
# Program Files, where only administrators can change it. It is registered as
# a scheduled task with NO triggers: it never starts by itself, only when the
# app asks, and it exits when the request is done (or, while the Performance
# modes page is open, within seconds of the page closing).
#
# It can only do these things on a Lenovo Legion (GameZone WMI interface):
#   status    read the thermal mode, fan speeds and CPU/GPU temperatures
#   set_mode  switch the thermal mode to Quiet (1), Balanced (2) or Performance (3)
#   watch     keep writing status every 2 s while the app's heartbeat is fresh
# Anything else is refused. Remove it from the app (Performance modes page).

$ErrorActionPreference = 'Stop'
$dir    = Join-Path $env:ProgramData 'MaroonsPersonal\helper'
$req    = Join-Path $dir 'request.json'
$resp   = Join-Path $dir 'response.json'
$status = Join-Path $dir 'status.json'
$beat   = Join-Path $dir 'heartbeat'

function Write-Json($path, $obj) {
  $tmp = "$path.tmp"
  [IO.File]::WriteAllText($tmp, ($obj | ConvertTo-Json -Compress -Depth 4))
  Move-Item -LiteralPath $tmp -Destination $path -Force
}

function Read-U($gz, $method) {
  try { [int](Invoke-CimMethod -InputObject $gz -MethodName $method).Data } catch { $null }
}

# Newer Legions report live fan speeds through LENOVO_OTHER_METHOD (read only).
$script:other = $null
try { $script:other = Get-CimInstance -Namespace root\WMI -ClassName LENOVO_OTHER_METHOD -ErrorAction Stop | Select-Object -First 1 } catch { }

function Read-Feature([uint32]$id) {
  if (-not $script:other) { return $null }
  try { [int](Invoke-CimMethod -InputObject $script:other -MethodName GetFeatureValue -Arguments @{ IDs = $id }).value } catch { $null }
}

function Get-Fans($gz) {
  $f1 = Read-Feature 0x04030001
  $f2 = Read-Feature 0x04030002
  if ($null -ne $f1 -or $null -ne $f2) { return @($f1, $f2, 'feature') }
  # Older models: GameZone, but only when it says it has fans (0 means "not reported").
  if ((Read-U $gz 'GetFanCount') -gt 0) { return @((Read-U $gz 'GetFan1Speed'), (Read-U $gz 'GetFan2Speed'), 'gamezone') }
  @($null, $null, $null)
}

function Get-Status($gz) {
  $fans = Get-Fans $gz
  [ordered]@{
    mode     = Read-U $gz 'GetSmartFanMode'
    fanCount = Read-U $gz 'GetFanCount'
    fan1     = $fans[0]
    fan2     = $fans[1]
    fanSource = $fans[2]
    cpuTemp  = Read-U $gz 'GetCPUTemp'
    gpuTemp  = Read-U $gz 'GetGPUTemp'
    at       = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
  }
}

function Invoke-Request($gz, $r) {
  $id = [string]$r.id
  if ($id -notmatch '^[A-Za-z0-9-]{1,64}$') { return }
  try {
    switch ([string]$r.cmd) {
      'status' { Write-Json $resp @{ id = $id; ok = $true; data = (Get-Status $gz) } }
      'set_mode' {
        $m = [int]$r.mode
        if ($m -notin 1, 2, 3) { throw "Thermal mode $m is not allowed" }
        Invoke-CimMethod -InputObject $gz -MethodName SetSmartFanMode -Arguments @{ Data = [uint32]$m } | Out-Null
        Start-Sleep -Milliseconds 300
        Write-Json $resp @{ id = $id; ok = $true; data = (Get-Status $gz) }
      }
      'watch' { }
      default { throw 'Unknown request' }
    }
  } catch {
    Write-Json $resp @{ id = $id; ok = $false; error = $_.Exception.Message }
  }
}

function Read-Request {
  try { Get-Content -LiteralPath $req -Raw | ConvertFrom-Json } catch { $null }
}

$r = Read-Request
if (-not $r) { exit 0 }
try {
  $gz = Get-CimInstance -Namespace root\WMI -ClassName LENOVO_GAMEZONE_DATA | Select-Object -First 1
  if (-not $gz) { throw 'This PC has no Lenovo Legion GameZone interface' }
} catch {
  Write-Json $resp @{ id = [string]$r.id; ok = $false; error = $_.Exception.Message }
  exit 0
}

Invoke-Request $gz $r
if ([string]$r.cmd -ne 'watch') { exit 0 }

# Watch: stream status while the app's heartbeat is fresh (at most 30 min),
# and answer new requests that arrive meanwhile.
$handled = [string]$r.id
$until = (Get-Date).AddMinutes(30)
while ((Get-Date) -lt $until) {
  if (-not (Test-Path -LiteralPath $beat)) { break }
  if (((Get-Date) - (Get-Item -LiteralPath $beat).LastWriteTime).TotalSeconds -gt 8) { break }
  Write-Json $status (Get-Status $gz)
  $n = Read-Request
  if ($n -and [string]$n.id -ne $handled) {
    $handled = [string]$n.id
    Invoke-Request $gz $n
  }
  Start-Sleep -Seconds 2
}
