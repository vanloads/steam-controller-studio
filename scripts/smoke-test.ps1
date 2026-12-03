<#
.SYNOPSIS
  Install smoke test for the Windows installers. Meant for a FRESH machine (the GitHub Actions
  windows runner, see .github/workflows/smoke.yml). Do not run it on a PC you use: it installs,
  launches, kills and uninstalls the app, and it ends the process it launched.

.DESCRIPTION
  NSIS: silent per-user install, check folder / Start-menu shortcut / uninstaller, launch, wait,
  check the process and main window, screenshot, list the settings folders, close, uninstall, check removal.
  MSI:  silent install, check, short launch, uninstall, check removal.
  Every launch: the app's own sockets must be loopback-only (no listening on the network, no remote connections).
  -DriverDir (the `scpad-driver` artifact from smoke.yml): first install the scpad driver with its beta
  installer, check the device, run scpad's virtual-pad round trip and check the DSU server binds 127.0.0.1 only;
  launch the app with the virtual controller and emulator server switched on (it must start and stay up);
  at the end uninstall the driver and check nothing is left.
  Results go to $OutDir (logs, screenshots) and, on Actions, to the step summary.
  Exit code 1 if any check failed.
#>
[CmdletBinding()]
param(
  [Parameter(Mandatory = $true)][string]$InstallerDir,
  [Parameter(Mandatory = $true)][string]$OutDir,
  [int]$WaitSeconds = 20,
  [string]$DriverDir = ''
)

$ErrorActionPreference = 'Stop'
$ProductName = 'Steam Controller Studio'
$Identifier = 'dev.local.steam-controller-studio'
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path $OutDir).Path
$results = New-Object System.Collections.Generic.List[object]
$transcript = Join-Path $OutDir 'smoke.log'
Start-Transcript -Path $transcript -Force | Out-Null

function Add-Result([string]$Name, [bool]$Ok, [string]$Detail = '') {
  $results.Add([pscustomobject]@{ Name = $Name; Ok = $Ok; Detail = $Detail })
  if ($Ok) { Write-Host "PASS  $Name  $Detail" }
  else { Write-Host "FAIL  $Name  $Detail"; Write-Host "::error title=Smoke test failed::$Name $Detail" }
}

# Runs a check; any exception becomes a FAIL result instead of stopping the whole run.
function Invoke-Check([string]$Name, [scriptblock]$Body) {
  try {
    $detail = & $Body
    Add-Result $Name $true ([string]($detail -join ' '))
  } catch {
    Add-Result $Name $false $_.Exception.Message
  }
}

function Find-Uninstall([string[]]$Hives) {
  foreach ($h in $Hives) {
    if (-not (Test-Path $h)) { continue }
    foreach ($k in Get-ChildItem $h -ErrorAction SilentlyContinue) {
      $p = Get-ItemProperty $k.PSPath -ErrorAction SilentlyContinue
      if ($p.DisplayName -and $p.DisplayName -like "*$ProductName*") { return $p }
    }
  }
  return $null
}

$userHives = @('HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall')
$machineHives = @('HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall', 'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall')

function Save-Screenshot([string]$Name) {
  try {
    Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    $b = [System.Windows.Forms.SystemInformation]::VirtualScreen
    $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($b.Left, $b.Top, 0, 0, $bmp.Size)
    $path = Join-Path $OutDir $Name
    $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
    return "$($b.Width)x$($b.Height)"
  } catch { return "screenshot failed: $($_.Exception.Message)" }
}

function Save-AppFolders([string]$Tag) {
  $lines = New-Object System.Collections.Generic.List[string]
  foreach ($root in @($env:APPDATA, $env:LOCALAPPDATA)) {
    $d = Join-Path $root $Identifier
    $lines.Add("== $d")
    if (Test-Path $d) {
      Get-ChildItem $d -Recurse -Force -ErrorAction SilentlyContinue |
        ForEach-Object { $lines.Add(('{0,10}  {1}' -f $(if ($_.PSIsContainer) { '<dir>' } else { $_.Length }), $_.FullName.Substring($d.Length))) }
    } else { $lines.Add('(does not exist)') }
  }
  $lines | Set-Content (Join-Path $OutDir "appdata-$Tag.txt") -Encoding utf8
  # Small text files (settings, logs) are worth keeping; the WebView2 cache is not.
  $cfg = Join-Path $env:APPDATA $Identifier
  if (Test-Path $cfg) {
    Get-ChildItem $cfg -Recurse -File -Include *.json, *.log, *.txt -ErrorAction SilentlyContinue |
      Where-Object { $_.Length -lt 1MB } |
      ForEach-Object { Copy-Item $_.FullName (Join-Path $OutDir "appdata-$Tag-$($_.Name)") -ErrorAction SilentlyContinue }
  }
}

function Save-CrashEvents([string]$Tag) {
  try {
    $ev = Get-WinEvent -FilterHashtable @{ LogName = 'Application'; StartTime = (Get-Date).AddMinutes(-15) } -ErrorAction SilentlyContinue |
      Where-Object { $_.ProviderName -in 'Application Error', 'Windows Error Reporting', '.NET Runtime' -and $_.Message -match 'studio' }
    if ($ev) { $ev | Format-List TimeCreated, ProviderName, Message | Out-String | Set-Content (Join-Path $OutDir "crash-events-$Tag.txt") -Encoding utf8 }
    return [bool]$ev
  } catch { return $false }
}

# Launches the app, checks it lives and has a main window, screenshots, closes it. Returns nothing; records results.
function Test-Launch([string]$Tag, [string]$Exe, [int]$Seconds) {
  $proc = $null
  if ($DriverDir) {
    # Virtual controller and emulator server on, as a user would set them (the rest stays default).
    $cfg = Join-Path $env:APPDATA $Identifier
    New-Item -ItemType Directory -Force -Path $cfg | Out-Null
    '{ "virtual_pad": true, "emulator_server": true }' | Set-Content (Join-Path $cfg 'settings.json') -Encoding ascii
  }
  try {
    $proc = Start-Process -FilePath $Exe -PassThru
    Write-Host "Launched $Exe as PID $($proc.Id); waiting $Seconds s"
    Start-Sleep -Seconds $Seconds

    Invoke-Check "${Tag}: process alive after $Seconds s" {
      $proc.Refresh()
      if ($proc.HasExited) { throw "studio.exe exited with code $($proc.ExitCode) (crashed or closed itself)" }
      "PID $($proc.Id)"
    }
    Invoke-Check "${Tag}: main window exists" {
      $proc.Refresh()
      if ($proc.MainWindowHandle -eq 0) { throw 'no main window handle (window never shown, or the process has no window)' }
      "title '$($proc.MainWindowTitle)'"
    }
    Invoke-Check "${Tag}: WebView2 content process running" {
      $wv = @(Get-Process -Name msedgewebview2 -ErrorAction SilentlyContinue).Count
      if ($wv -eq 0) { throw 'no msedgewebview2 process: WebView2 runtime missing or failed to start' }
      "$wv msedgewebview2 processes"
    }
    Invoke-Check "${Tag}: app sockets are loopback-only (nothing reachable from the network)" { Test-LocalOnly $proc.Id $Tag }
    $shot = Save-Screenshot "screenshot-$Tag.png"
    Add-Result "${Tag}: screenshot" ($shot -notlike 'screenshot failed*') $shot
    Save-AppFolders $Tag
    Add-Result "${Tag}: no crash events in Windows event log" (-not (Save-CrashEvents $Tag)) ''

    # Graceful close. With "close to tray" on (the default) the window hides and the process
    # stays alive; that is expected. We then end only the process we started, by PID.
    $proc.Refresh()
    if (-not $proc.HasExited) {
      [void]$proc.CloseMainWindow()
      Start-Sleep -Seconds 5
      $proc.Refresh()
      $how = if ($proc.HasExited) { 'exited on close' } else { 'hid to tray (close-to-tray default), ended by PID' }
      Add-Result "${Tag}: close request handled" $true $how
    }
  } finally {
    if ($proc -and -not $proc.HasExited) { Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue; $proc.WaitForExit(10000) | Out-Null }
  }
}

# The app's own TCP/UDP sockets (by PID): none may listen on a non-loopback address or talk to a remote host.
# WebView2's sockets are listed for information.
function Test-LocalOnly([int]$ProcessId, [string]$Tag) {
  $loop = { param($a) $a -in '127.0.0.1', '::1' }
  $tcp = @(Get-NetTCPConnection -OwningProcess $ProcessId -ErrorAction SilentlyContinue)
  $udp = @(Get-NetUDPEndpoint -OwningProcess $ProcessId -ErrorAction SilentlyContinue)
  $wv = @(@(Get-Process msedgewebview2 -ErrorAction SilentlyContinue).Id | ForEach-Object { Get-NetTCPConnection -OwningProcess $_ -ErrorAction SilentlyContinue })
  @('studio.exe TCP:', ($tcp | Format-Table -AutoSize LocalAddress, LocalPort, RemoteAddress, RemotePort, State | Out-String),
    'studio.exe UDP:', ($udp | Format-Table -AutoSize LocalAddress, LocalPort | Out-String),
    'WebView2 TCP (information):', ($wv | Format-Table -AutoSize LocalAddress, LocalPort, RemoteAddress, RemotePort, State | Out-String)) |
    Set-Content (Join-Path $OutDir "sockets-$Tag.txt") -Encoding utf8
  $bad = @($tcp | Where-Object { -not (& $loop $_.LocalAddress) -or ($_.State -ne 'Listen' -and -not (& $loop $_.RemoteAddress)) }) +
         @($udp | Where-Object { -not (& $loop $_.LocalAddress) })
  if ($bad.Count) { throw "non-local sockets: $(($bad | ForEach-Object { "$($_.LocalAddress):$($_.LocalPort)->$($_.RemoteAddress)" }) -join ', ')" }
  "$($tcp.Count) TCP / $($udp.Count) UDP, all loopback (see sockets-$Tag.txt)"
}

function Wait-Gone([string]$Path, [int]$TimeoutSeconds = 60) {
  $end = (Get-Date).AddSeconds($TimeoutSeconds)
  while ((Test-Path $Path) -and (Get-Date) -lt $end) { Start-Sleep -Seconds 2 }
  return -not (Test-Path $Path)
}

$setup = Get-ChildItem $InstallerDir -Filter '*-setup.exe' -Recurse | Select-Object -First 1
$msi = Get-ChildItem $InstallerDir -Filter '*.msi' -Recurse | Select-Object -First 1
Add-Result 'installers present' ([bool]($setup -and $msi)) "setup=$($setup.Name) msi=$($msi.Name)"
if ($setup) { "$($setup.Name)  $([math]::Round($setup.Length / 1MB, 1)) MB" | Add-Content (Join-Path $OutDir 'installer-sizes.txt') }
if ($msi) { "$($msi.Name)  $([math]::Round($msi.Length / 1MB, 1)) MB" | Add-Content (Join-Path $OutDir 'installer-sizes.txt') }

# ---------------- scpad driver (only with -DriverDir) ----------------
$pkg = $null
if ($DriverDir) {
  $DriverDir = (Resolve-Path $DriverDir).Path
  $pkg = Join-Path $DriverDir 'package'
  Invoke-Check 'Driver: beta installer (install-beta.ps1) succeeds' {
    $log = Join-Path $OutDir 'driver-install.log'
    & powershell.exe -NoProfile -ExecutionPolicy Bypass -File (Join-Path $pkg 'install-beta.ps1') *> $log
    if ($LASTEXITCODE) { throw "exit $LASTEXITCODE (see driver-install.log)" }
    'ok'
  }
  Invoke-Check 'Driver: scpad device present and started' {
    $d = @(Get-PnpDevice -FriendlyName '*scpad*' -PresentOnly -ErrorAction SilentlyContinue)
    $d | Format-Table -AutoSize Status, Class, FriendlyName, InstanceId | Out-String | Set-Content (Join-Path $OutDir 'driver-devices.txt')
    if (-not ($d | Where-Object Status -eq 'OK')) { throw "no scpad device with status OK ($($d.Count) found)" }
    ($d | ForEach-Object { "$($_.FriendlyName) [$($_.Status)]" }) -join '; '
  }
  Invoke-Check 'Driver: its certificate is trusted on this machine only (LocalMachine Root)' {
    $c = Get-ChildItem Cert:\LocalMachine\Root | Where-Object Subject -like '*scpad*'
    if (-not $c) { throw 'no scpad certificate in LocalMachine Root' }
    if ($c | Where-Object HasPrivateKey) { throw 'private key was left on the machine' }
    "$($c.Subject) (no private key)"
  }
  Invoke-Check 'Driver: virtual pad round trip (create, I/O, rumble, unplug)' {
    $log = Join-Path $OutDir 'pad-roundtrip.log'
    & (Join-Path $DriverDir 'windows_roundtrip.exe') --nocapture --test-threads=1 *> $log
    $code = $LASTEXITCODE
    foreach ($want in 'pad removed', 'two pads removed') {
      if (-not (Select-String -Path $log -Pattern $want -SimpleMatch -Quiet)) { throw "no '$want' (exit $code; see pad-roundtrip.log)" }
    }
    if ($code) { throw "exit $code" }
    (Select-String -Path $log -Pattern 'latency us: ' -SimpleMatch | Select-Object -First 1).Line
  }
  Invoke-Check 'DSU server: listens on 127.0.0.1 only, not reachable from the network' {
    $demo = Start-Process -FilePath (Join-Path $DriverDir 'dsu_demo.exe') -PassThru -WindowStyle Hidden -RedirectStandardOutput (Join-Path $OutDir 'dsu-demo.log')
    try {
      Start-Sleep -Seconds 3
      $ep = @(Get-NetUDPEndpoint -LocalPort 26760 -ErrorAction SilentlyContinue)
      if (-not $ep) { throw 'nothing bound on UDP 26760' }
      $open = @($ep | Where-Object { $_.LocalAddress -notin '127.0.0.1', '::1' })
      if ($open) { throw "bound on $($open.LocalAddress -join ', ')" }
      # Knock on the machine's network address: nothing may answer there.
      $lan = (Get-NetIPAddress -AddressFamily IPv4 | Where-Object { $_.IPAddress -notlike '127.*' -and $_.IPAddress -notlike '169.254.*' } | Select-Object -First 1).IPAddress
      $u = [System.Net.Sockets.UdpClient]::new(); $u.Client.ReceiveTimeout = 2000
      [void]$u.Send([byte[]](1..32), 32, $lan, 26760)
      $from = [System.Net.IPEndPoint]::new([System.Net.IPAddress]::Any, 0); $answered = $true
      try { [void]$u.Receive([ref]$from) } catch { $answered = $false }
      $u.Dispose()
      if ($answered) { throw "something answered on ${lan}:26760" }
      "bound on $($ep.LocalAddress -join ', '):26760; no answer on ${lan}:26760"
    } finally { Stop-Process -Id $demo.Id -Force -ErrorAction SilentlyContinue }
  }
}

# ---------------- NSIS (per-user) ----------------
if ($setup) {
  $nsisDir = $null; $nsisExe = $null; $uninst = $null
  Invoke-Check 'NSIS: silent install (/S) exits 0' {
    $p = Start-Process -FilePath $setup.FullName -ArgumentList '/S' -Wait -PassThru
    if ($p.ExitCode -ne 0) { throw "installer exit code $($p.ExitCode)" }
    "exit 0"
  }
  Invoke-Check 'NSIS: install folder and exe' {
    $reg = Find-Uninstall $userHives
    ${script:nsisDir} = if ($reg -and $reg.InstallLocation) { ([string]$reg.InstallLocation).Trim('"') } else { Join-Path $env:LOCALAPPDATA $ProductName }
    if (-not (Test-Path ${script:nsisDir})) { throw "install folder not found: ${script:nsisDir}" }
    ${script:nsisExe} = Get-ChildItem ${script:nsisDir} -Filter '*.exe' | Where-Object { $_.Name -notmatch 'uninstall' } | Select-Object -First 1
    if (-not ${script:nsisExe}) { throw "no app exe in ${script:nsisDir}" }
    "$(${script:nsisExe}.FullName) ($([math]::Round(${script:nsisExe}.Length / 1MB, 1)) MB)"
  }
  Invoke-Check 'NSIS: installed per-user (under LocalAppData, no admin entry)' {
    if (-not ${script:nsisDir}) { throw 'no install folder' }
    if (-not ${script:nsisDir}.StartsWith($env:LOCALAPPDATA, [StringComparison]::OrdinalIgnoreCase)) { throw "installed to ${script:nsisDir}, expected under $env:LOCALAPPDATA" }
    if (Find-Uninstall $machineHives) { throw 'found a machine-wide uninstall entry' }
    'ok'
  }
  Invoke-Check 'NSIS: Start-menu shortcut' {
    $roots = @("$env:APPDATA\Microsoft\Windows\Start Menu\Programs", "$env:ProgramData\Microsoft\Windows\Start Menu\Programs")
    $lnk = $roots | Where-Object { Test-Path $_ } | ForEach-Object { Get-ChildItem $_ -Recurse -Filter '*.lnk' -ErrorAction SilentlyContinue } | Where-Object { $_.Name -like "*$ProductName*" } | Select-Object -First 1
    if (-not $lnk) { throw 'no Start-menu .lnk for the app' }
    $lnk.FullName
  }
  Invoke-Check 'NSIS: uninstaller and uninstall registry entry' {
    ${script:uninst} = Join-Path ${script:nsisDir} 'uninstall.exe'
    if (-not (Test-Path ${script:uninst})) { throw "missing ${script:uninst}" }
    $reg = Find-Uninstall $userHives
    if (-not $reg) { throw 'no HKCU uninstall entry (Settings > Apps would not list it)' }
    "DisplayName '$($reg.DisplayName)' version $($reg.DisplayVersion) publisher '$($reg.Publisher)'"
  }
  # What the Install driver / Remove driver buttons run, from the installed folder.
  Invoke-Check 'NSIS: the scpad driver package is in the install folder' {
    $script:drv = Join-Path ${script:nsisDir} 'scpad-driver'
    $miss = 'install-beta.ps1', 'uninstall.ps1', 'scpad.dll', 'scpad.inf', 'scpad.cat', 'scpadpad.dll', 'scpadpad.inf', 'scpadpad.cat' |
      Where-Object { -not (Test-Path (Join-Path $script:drv $_)) }
    if ($miss) { throw "missing: $($miss -join ', ')" }
    'all 8 files'
  }
  if (-not $DriverDir) {
    Invoke-Check 'NSIS: the bundled driver installs and its device starts' {
      & powershell.exe -NoProfile -ExecutionPolicy Bypass -File (Join-Path $script:drv 'install-beta.ps1') *> (Join-Path $OutDir 'bundled-driver-install.log')
      if ($LASTEXITCODE) { throw "exit $LASTEXITCODE (see bundled-driver-install.log)" }
      $d = @(Get-PnpDevice -FriendlyName '*scpad*' -PresentOnly -ErrorAction SilentlyContinue | Where-Object Status -eq 'OK')
      if (-not $d) { throw 'no scpad device with status OK' }
      $d[0].FriendlyName
    }
    Invoke-Check 'NSIS: the bundled driver is removed again, with its certificate' {
      & powershell.exe -NoProfile -ExecutionPolicy Bypass -File (Join-Path $script:drv 'uninstall.ps1') *> (Join-Path $OutDir 'bundled-driver-uninstall.log')
      $left = @(Get-PnpDevice -ErrorAction SilentlyContinue | Where-Object FriendlyName -like '*scpad*') +
              @(Get-ChildItem Cert:\LocalMachine\Root, Cert:\LocalMachine\TrustedPublisher | Where-Object Subject -like '*scpad*')
      if ($left.Count -or (Test-Path "$env:ProgramData\scpad")) { throw "left behind: $($left -join '; ')" }
      'nothing left'
    }
  }
  if ($nsisExe) { Test-Launch 'NSIS' $nsisExe.FullName $WaitSeconds }
  Invoke-Check 'NSIS: silent uninstall removes the app' {
    if (-not ${script:uninst}) { throw 'no uninstaller' }
    # As if Studio had been killed with the virtual controller on: its SDL entries must go, others stay.
    Set-ItemProperty HKCU:\Environment SDL_HIDAPI_IGNORE_DEVICES '0x045E/0x028E,0x28DE/0x1302,0x28DE/0x1303'
    # The NSIS uninstaller copies itself to %TEMP% and returns at once, so poll for the folder.
    Start-Process -FilePath ${script:uninst} -ArgumentList '/S' -Wait | Out-Null
    if (-not (Wait-Gone ${script:nsisDir} 90)) { throw "install folder still present: ${script:nsisDir} : $((Get-ChildItem ${script:nsisDir} -Force | Select-Object -Expand Name) -join ', ')" }
    if (Find-Uninstall $userHives) { throw 'uninstall registry entry still present' }
    $lnk = Get-ChildItem "$env:APPDATA\Microsoft\Windows\Start Menu\Programs" -Recurse -Filter '*.lnk' -ErrorAction SilentlyContinue | Where-Object { $_.Name -like "*$ProductName*" }
    if ($lnk) { throw "shortcut still present: $($lnk.FullName)" }
    $sdl = (Get-ItemProperty HKCU:\Environment).SDL_HIDAPI_IGNORE_DEVICES
    Remove-ItemProperty HKCU:\Environment SDL_HIDAPI_IGNORE_DEVICES -ErrorAction SilentlyContinue
    if ($sdl -ne '0x045E/0x028E') { throw "SDL variable not cleaned up: '$sdl'" }
    'folder, registry entry, shortcut and SDL entries removed'
  }
  Save-AppFolders 'after-nsis-uninstall'
}

# ---------------- MSI (per-machine) ----------------
if ($msi) {
  $msiDir = $null; $msiExe = $null
  Invoke-Check 'MSI: silent install exits 0' {
    $p = Start-Process msiexec.exe -ArgumentList @('/i', "`"$($msi.FullName)`"", '/qn', '/norestart', '/L*v', "`"$OutDir\msi-install.log`"") -Wait -PassThru
    if ($p.ExitCode -notin 0, 3010) { throw "msiexec exit code $($p.ExitCode) (see msi-install.log)" }
    "exit $($p.ExitCode)"
  }
  Invoke-Check 'MSI: install folder, exe and uninstall entry' {
    $reg = Find-Uninstall $machineHives
    if (-not $reg) { throw 'no HKLM uninstall entry' }
    $cands = @(([string]$reg.InstallLocation).Trim('"'), (Join-Path $env:ProgramFiles $ProductName), (Join-Path $env:LOCALAPPDATA $ProductName)) | Where-Object { $_ -and (Test-Path $_) }
    ${script:msiDir} = $cands | Select-Object -First 1
    if (-not ${script:msiDir}) { throw 'install folder not found' }
    ${script:msiExe} = Get-ChildItem ${script:msiDir} -Filter '*.exe' -Recurse | Where-Object { $_.Name -notmatch 'uninstall' } | Select-Object -First 1
    if (-not ${script:msiExe}) { throw "no app exe in ${script:msiDir}" }
    "$(${script:msiExe}.FullName); DisplayName '$($reg.DisplayName)' version $($reg.DisplayVersion)"
  }
  if ($msiExe) { Test-Launch 'MSI' $msiExe.FullName ([math]::Min($WaitSeconds, 10)) }
  Invoke-Check 'MSI: silent uninstall removes the app' {
    $p = Start-Process msiexec.exe -ArgumentList @('/x', "`"$($msi.FullName)`"", '/qn', '/norestart', '/L*v', "`"$OutDir\msi-uninstall.log`"") -Wait -PassThru
    if ($p.ExitCode -notin 0, 3010) { throw "msiexec exit code $($p.ExitCode) (see msi-uninstall.log)" }
    if (${script:msiDir} -and -not (Wait-Gone ${script:msiDir} 30)) { throw "install folder still present: ${script:msiDir}" }
    if (Find-Uninstall $machineHives) { throw 'uninstall registry entry still present' }
    'folder and registry entry removed'
  }
}

# ---------------- scpad driver uninstall ----------------
if ($pkg) {
  Invoke-Check 'Driver: uninstall.ps1 leaves nothing behind' {
    & powershell.exe -NoProfile -ExecutionPolicy Bypass -File (Join-Path $pkg 'uninstall.ps1') *> (Join-Path $OutDir 'driver-uninstall.log')
    $left = @()
    $left += Get-PnpDevice -ErrorAction SilentlyContinue | Where-Object { $_.FriendlyName -like '*scpad*' -or ($_.HardwareID -join ';') -like '*SCPAD*' }
    $left += Get-WindowsDriver -Online | Where-Object { (Split-Path $_.OriginalFileName -Leaf) -in 'scpad.inf', 'scpadpad.inf' }
    $left += Get-ChildItem Cert:\LocalMachine\Root, Cert:\LocalMachine\TrustedPublisher | Where-Object Subject -like '*scpad*'
    if ($left.Count) { throw "left behind: $(($left | ForEach-Object { "$_" }) -join '; ')" }
    'no device, driver package or certificate left'
  }
}

# ---------------- Summary ----------------
Stop-Transcript | Out-Null
$failed = @($results | Where-Object { -not $_.Ok })
$md = New-Object System.Collections.Generic.List[string]
$md.Add($(if ($failed.Count) { "## Install smoke test: FAILED ($($failed.Count) of $($results.Count) checks)" } else { "## Install smoke test: all $($results.Count) checks passed" }))
$md.Add('')
$md.Add('| Result | Check | Detail |')
$md.Add('| --- | --- | --- |')
foreach ($r in $results) {
  $detail = ($r.Detail -replace '\|', '/' -replace "[\r\n]+", ' ')
  $md.Add("| $(if ($r.Ok) { 'PASS' } else { '**FAIL**' }) | $($r.Name) | $detail |")
}
$md.Add('')
$md.Add($(if ($DriverDir) { 'Screenshots, socket listings, driver and install logs are in the `smoke-results` artifact. The scpad driver was installed on this fresh runner; there is no physical controller.' }
  else { 'Screenshots, the app-data listing and install logs are in the `smoke-results` artifact. No controller and no scpad driver are present on the runner: the app must start and stay up without them.' }))
$md | Set-Content (Join-Path $OutDir 'summary.md') -Encoding utf8
if ($env:GITHUB_STEP_SUMMARY) { $md | Add-Content $env:GITHUB_STEP_SUMMARY -Encoding utf8 }
$md | ForEach-Object { Write-Host $_ }
if ($failed.Count) { exit 1 }
