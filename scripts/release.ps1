<#
.SYNOPSIS
  Bumps the Steam Controller Studio version, commits, tags vX.Y.Z and pushes the tag
  (which starts .github/workflows/release.yml).

.EXAMPLE
  ./scripts/release.ps1 0.2.0            # bump, commit, tag, push branch + tag
  ./scripts/release.ps1 0.2.0 -NoPush    # bump, commit, tag locally only
  ./scripts/release.ps1 0.2.0 -DryRun    # show what would change, touch nothing

  Sets the version in:
    Cargo.toml                       [workspace.package] version (all crates inherit it)
    app/src-tauri/tauri.conf.json    "version"
    app/package.json (+ lock)        "version"
    Cargo.lock                       the workspace crates' entries
#>
[CmdletBinding()]
param(
  [Parameter(Mandatory = $true, Position = 0)][string]$Version,
  [string]$Remote = 'origin',
  [switch]$NoPush,
  [switch]$DryRun,
  [switch]$AllowDirty
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$Version = $Version.TrimStart('v')
# MSI (WiX) needs a plain numeric version: major.minor.patch, each part <= 255/255/65535.
if ($Version -notmatch '^(\d+)\.(\d+)\.(\d+)$') { throw "Version must look like 1.2.3 (got '$Version'). Pre-release suffixes break the .msi build." }
if ([int]$Matches[1] -gt 255 -or [int]$Matches[2] -gt 255 -or [int]$Matches[3] -gt 65535) { throw "MSI limits: major/minor <= 255, patch <= 65535." }
$tag = "v$Version"

function Invoke-Git { git @args; if ($LASTEXITCODE -ne 0) { throw "git $args failed" } }

if (-not $AllowDirty -and -not $DryRun) {
  $dirty = git status --porcelain
  if ($dirty) { throw "Working tree has uncommitted changes. Commit or stash them first (or pass -AllowDirty to include them in the release commit)." }
}
if (git tag --list $tag) { throw "Tag $tag already exists." }

$utf8 = New-Object System.Text.UTF8Encoding $false
function Set-FileText($path, $text) { [IO.File]::WriteAllText((Join-Path $root $path), $text, $utf8) }
function Get-FileText($path) { [IO.File]::ReadAllText((Join-Path $root $path)) }

# Cargo.toml: the version line inside [workspace.package]
$cargo = Get-FileText 'Cargo.toml'
$rx = [regex]'(?ms)(^\[workspace\.package\][^\[]*?^version\s*=\s*")([^"]+)(")'
$m = $rx.Match($cargo)
if (-not $m.Success) { throw 'No version in [workspace.package] of Cargo.toml' }
$old = $m.Groups[2].Value
$cargo = $rx.Replace($cargo, "`${1}$Version`${3}", 1)

# tauri.conf.json: the top-level "version" (first occurrence)
$conf = Get-FileText 'app/src-tauri/tauri.conf.json'
$crx = [regex]'("version"\s*:\s*")([^"]+)(")'
if (-not $crx.IsMatch($conf)) { throw 'No "version" in tauri.conf.json' }
$conf = $crx.Replace($conf, "`${1}$Version`${3}", 1)

Write-Host "Version $old -> $Version (tag $tag)"
if ($DryRun) { Write-Host 'Dry run: nothing changed.'; return }

Set-FileText 'Cargo.toml' $cargo
Set-FileText 'app/src-tauri/tauri.conf.json' $conf

# package.json + package-lock.json (no git tag from npm, we tag below)
Push-Location app
try {
  npm version $Version --no-git-tag-version --allow-same-version | Out-Null
  if ($LASTEXITCODE -ne 0) { throw 'npm version failed' }
} finally { Pop-Location }

# Refresh the workspace crates' versions in Cargo.lock (no dependency upgrades).
cargo update --workspace --offline
if ($LASTEXITCODE -ne 0) { cargo update --workspace; if ($LASTEXITCODE -ne 0) { throw 'cargo update --workspace failed' } }

Invoke-Git add Cargo.toml Cargo.lock app/src-tauri/tauri.conf.json app/package.json app/package-lock.json
if ($AllowDirty) { Invoke-Git add -A }
Invoke-Git commit -m "Release $tag"
Invoke-Git tag -a $tag -m "Steam Controller Studio $tag"

if ($NoPush) {
  Write-Host "Tagged $tag locally. Push with: git push $Remote HEAD; git push $Remote $tag"
  return
}
Invoke-Git push $Remote HEAD
Invoke-Git push $Remote $tag
Write-Host "Pushed $tag. The Release workflow is building; the installers appear on a DRAFT release under Releases."
