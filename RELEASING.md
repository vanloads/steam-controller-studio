# Releasing

Steam Controller Studio ships for **Windows 10/11 (x64)** as two installers, built by GitHub
Actions and attached to a **draft** GitHub Release:

| File | What it is |
| --- | --- |
| `Steam Controller Studio_X.Y.Z_x64-setup.exe` | NSIS installer. Per-user (no admin prompt), installs to `%LOCALAPPDATA%`, adds a Start-menu shortcut and an uninstaller. Recommended. |
| `Steam Controller Studio_X.Y.Z_x64_en-US.msi` | MSI for people who want one (per-machine, asks for admin). |

The release workflow also builds Linux packages (.deb, .rpm, AppImage), which are less tested. There is no macOS build.

## Cut a release

1. Make sure `main` is committed, and CI (`.github/workflows/ci.yml`) is green.
2. Run the bump script from the repo root (PowerShell):

   ```powershell
   ./scripts/release.ps1 0.2.0
   ```

   It sets the version in `Cargo.toml` (`[workspace.package]`), `app/src-tauri/tauri.conf.json`,
   `app/package.json` (+ lock) and `Cargo.lock`, commits `Release v0.2.0`, tags `v0.2.0` and pushes
   the branch and the tag. Use `-DryRun` to preview, `-NoPush` to tag locally only.
   Versions must be plain `X.Y.Z` (the MSI format doesn't allow `-beta` suffixes).
3. The tag starts `.github/workflows/release.yml` (Actions tab, ~10-15 min). It checks that the
   tag matches the app version, builds both installers and uploads them to a **draft** release
   named `Steam Controller Studio vX.Y.Z`, with release notes generated from the merged PRs/commits.
4. Open **Releases** on GitHub, check the draft (try the installer), edit the notes, and press
   **Publish release**. Nothing is public before that.

After the build, `.github/workflows/smoke.yml` installs both installers on a fresh GitHub
Windows VM, starts the app, screenshots it and uninstalls (see **Install smoke test** below).

You can also run the workflow by hand: **Actions > Release > Run workflow**. It builds the
version currently in `tauri.conf.json` and uploads to the draft `vX.Y.Z` (the tag is created
when you publish). The installers are also attached to the run as workflow artifacts.

Re-running for a tag whose release is already **published** fails on purpose; delete the
release (or bump the version) first.

## What users see on first launch

- **SmartScreen ("Windows protected your PC")**: unsigned installers from a new publisher get
  this warning. Users click **More info > Run anyway**. Signing (below) removes the "unknown
  publisher" text; the warning itself fades as a signed publisher builds reputation.
- **WebView2**: Windows 10/11 normally has it. If not, the installer downloads Microsoft's
  bootstrapper (needs internet).
- **scpad driver (virtual controller, beta)**: the release build compiles the driver package from the pinned scpad commit
  and puts it in the installers (`app/src-tauri/tauri.driver.conf.json`). It is installed only when the user presses
  **Install driver** on the Controller page. Builds without that config have no button. On Linux, the .deb / .rpm
  install scpad's udev rule and load `uhid`; nothing else is needed.
- **Building**: scpad-client comes from the `vanloads/scpad` repo, checked out next to this one as
  `../scpad`. CI and release jobs check it out at a pinned commit.
- **Steam**: Steam Input can also be reading the controller. The Studio opens it in shared mode,
  so both work; turn off Steam Input for the game if you get double input.

## Upgrades and uninstall

- Installing a newer `-setup.exe` over an older one upgrades in place; settings are kept in
  `%APPDATA%\dev.local.steam-controller-studio` (the app's `identifier`). **Don't change the
  `identifier`** in `tauri.conf.json`: a new one means a new, empty settings folder. Keep the
  `productName` too: the MSI upgrade code is derived from it, so renaming would install side by
  side instead of upgrading.
- If the Studio is running (it lives in the tray), the installer asks to close it.
- "Start with Windows" writes `HKCU\...\Run`; the NSIS uninstaller removes it (the MSI is unchecked).
- The NSIS uninstaller also runs `studio.exe --cleanup-hints` (`nsis-hooks.nsh`), which removes the SDL variables a killed
  Studio may have left. The MSI does not.

## Code signing (optional, off until secrets exist)

Signing is not required to publish. It replaces "Unknown publisher" with your verified name in
the installer's UAC/SmartScreen dialog; the SmartScreen warning itself only fades as downloads
build reputation (this applies to every certificate type since 2024, EV included).

### Recommendation (checked November 2026)

| Option | Cost | Fits this project? |
| --- | --- | --- |
| **Azure Artifact Signing** (formerly Trusted Signing), Basic plan | **USD 9.99 / month** (5,000 signatures/month; overage USD 0.005 each). Needs a **paid** Azure subscription (pay-as-you-go; free/trial/sponsored are refused), so budget about USD 120/year. | Only if the publisher's legal name may be public. Individuals: US and Canada only (organizations in the EU, UK, AU, NZ, JP, KR, SG, CH, NO, IL also qualify). Identity check: government ID + selfie through Microsoft Authenticator "Verified ID", 1-30 business days. |
| **SignPath Foundation** | Free | Requires a **public** repository with an OSI license; the certificate names "SignPath Foundation" as publisher. Apply at signpath.org. |
| Classic OV certificate (Sectigo, DigiCert, SSL.com ...) | roughly USD 200-450 / year | Works anywhere, but since 2023 the key lives on a hardware token or cloud HSM, so CI signing needs the CA's cloud-signing add-on or a self-hosted runner. More work than Azure. |

**The name on the certificate is public.** An individual Azure or classic OV certificate shows the holder's verified legal
name in every signed file and in Windows' prompts. SignPath Foundation's shows "SignPath Foundation" instead.

Pick **SignPath Foundation** and check its current terms first. Use Azure or an OV certificate only if a legal name on every
download is acceptable. Until then releases ship unsigned (the release notes already say so).

### Set up Azure Artifact Signing (one time, about an hour plus the wait)

1. Create a Microsoft account / Azure subscription and upgrade it to **pay-as-you-go**. In the
   billing account set **Account type: Individual**, with legal name and address exactly as on
   your government ID (the service copies them from there).
2. Azure portal > Subscriptions > your subscription > Resource providers > register
   `Microsoft.CodeSigning`.
3. Create an **Artifact Signing account** (search "Artifact Signing Accounts"): pick a region
   (note its endpoint, e.g. East US = `https://eus.codesigning.azure.net`), SKU **Basic**.
   Give yourself the **Artifact Signing Identity Verifier** role on it (Access control (IAM)).
4. Account > **Identity validations** > New identity > Individual > Public. Finish the Verified
   ID check with your phone (Microsoft Authenticator + government ID + selfie). Wait for status
   **Completed** (1-30 business days).
5. Account > **Certificate profiles** > Create > **Public Trust**, pick the validated identity.
   Note the profile name.
6. Microsoft Entra ID > App registrations > New registration (e.g. `scs-release-signing`).
   Create a **client secret** (certificates & secrets). Note the tenant ID, client (application)
   ID and the secret value.
7. On the Artifact Signing account > Access control (IAM) > add role assignment
   **Artifact Signing Certificate Profile Signer** to that app registration.
8. GitHub: repository **Settings > Secrets and variables > Actions > New repository secret**,
   create all six:

| Secret | Value |
| --- | --- |
| `AZURE_TENANT_ID` | Entra tenant (directory) ID |
| `AZURE_CLIENT_ID` | App registration client ID |
| `AZURE_CLIENT_SECRET` | The client secret value (it expires, 6-24 months: set a calendar reminder) |
| `ARTIFACT_SIGNING_ENDPOINT` | Region endpoint, e.g. `https://eus.codesigning.azure.net` (must match the account's region) |
| `ARTIFACT_SIGNING_ACCOUNT` | Artifact Signing account name |
| `ARTIFACT_SIGNING_PROFILE` | Certificate profile name |

With all six present, `release.yml` downloads the signing client, writes a Tauri config
override (`bundle.windows.signCommand` = `scripts/sign-windows.ps1 %1`) and Tauri signs the app
exe, the uninstaller, the NSIS setup and the MSI through `signtool` + the Artifact Signing dlib
(SHA-256, Microsoft timestamp; the 3-day certificates stay valid because of the timestamp). The
script verifies each signature and fails the build if one is bad. Missing any secret means the
step is skipped and the build is unsigned, exactly as before. Check the result in the run log
("Signing with Azure Artifact Signing") and with `Get-AuthenticodeSignature` on the download.
First signed run: use **Actions > Release > Run workflow** and inspect the draft before tagging.

### Alternative: a classic .pfx certificate

If you buy an OV/EV certificate that you can export as a `.pfx`, add these secrets instead
(Azure takes precedence when both exist):

| Secret | Value |
| --- | --- |
| `WINDOWS_CERTIFICATE` | The certificate as base64: `[Convert]::ToBase64String([IO.File]::ReadAllBytes('cert.pfx')) \| Set-Clipboard` |
| `WINDOWS_CERTIFICATE_PASSWORD` | The `.pfx` password |

The workflow imports it and passes its thumbprint to Tauri (`signtool`, SHA-256, DigiCert
timestamp from `tauri.conf.json` > `bundle.windows`).

### Auto-updater (not set up yet)

The workflow already passes `TAURI_SIGNING_PRIVATE_KEY` / `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`
through. To add in-app updates later: add `tauri-plugin-updater`, generate keys with
`npx tauri signer generate`, put the public key and the
`https://github.com/vanloads/steam-controller-studio/releases/latest/download/latest.json`
endpoint in `tauri.conf.json` (`plugins.updater`), set `bundle.createUpdaterArtifacts: true`, add
the two secrets, and set `uploadUpdaterJson: true` on the tauri-action step. Note that the
endpoint only works once the repository (or its releases) is public.

## Install smoke test (clean VM)

The clean-machine check runs on GitHub's fresh `windows-latest`
runners. `smoke.yml` (also called by `release.yml` after the build) installs the NSIS setup
silently per user, checks the install folder, Start-menu shortcut and uninstaller, launches the
app, waits 20 s, checks the process and main window, saves a screenshot and the settings-folder
listing, closes it, uninstalls and checks everything is gone; then installs and removes the MSI.
No controller and no scpad driver exist there, and the app must start anyway. Run it by hand with
**Actions > Install smoke test > Run workflow** (empty run id = build first, or the id of a
Release run to test its installers). The step summary shows a PASS/FAIL table; screenshots and
logs are in the `smoke-results` artifact.

## Build installers locally

```powershell
cd app
npm install
npx tauri build              # -> target/release/bundle/nsis/*.exe and bundle/msi/*.msi
```

Tauri downloads NSIS and WiX on first use. If `target/release/studio.exe` is running, build
elsewhere: `$env:CARGO_TARGET_DIR = "$PWD\..\target-verify"; npx tauri build`.
