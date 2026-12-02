<#
.SYNOPSIS
  Signs one file with Azure Artifact Signing (formerly Trusted Signing) through signtool + the
  Artifact Signing dlib. Called by Tauri as bundle.windows.signCommand for every exe/installer.
  Used only by .github/workflows/release.yml when the Azure signing secrets exist.

  Needs: ARTIFACT_SIGNING_DLIB (path to Azure.CodeSigning.Dlib.dll), ARTIFACT_SIGNING_METADATA
  (path to metadata.json with Endpoint / CodeSigningAccountName / CertificateProfileName) and the
  AZURE_TENANT_ID / AZURE_CLIENT_ID / AZURE_CLIENT_SECRET environment variables.
#>
param([Parameter(Mandatory = $true)][string]$File)
$ErrorActionPreference = 'Stop'
foreach ($n in 'ARTIFACT_SIGNING_DLIB', 'ARTIFACT_SIGNING_METADATA') {
  if (-not (Get-Item "env:$n" -ErrorAction SilentlyContinue)) { throw "$n is not set" }
}
$signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin" -Recurse -Filter signtool.exe -ErrorAction SilentlyContinue |
  Where-Object { $_.FullName -like '*\10.0.*\x64\signtool.exe' } |
  Sort-Object FullName -Descending | Select-Object -First 1
if (-not $signtool) { throw 'signtool.exe (Windows 10/11 SDK, x64) not found' }

& $signtool.FullName sign /v /fd SHA256 /tr 'http://timestamp.acs.microsoft.com' /td SHA256 `
  /dlib $env:ARTIFACT_SIGNING_DLIB /dmdf $env:ARTIFACT_SIGNING_METADATA $File
if ($LASTEXITCODE -ne 0) { throw "signtool sign failed ($LASTEXITCODE) for $File" }
& $signtool.FullName verify /pa $File
if ($LASTEXITCODE -ne 0) { throw "signtool verify failed ($LASTEXITCODE) for $File" }
