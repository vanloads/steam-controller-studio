//! Install / Remove driver buttons (Windows): runs scpad's own `install-beta.ps1` / `uninstall.ps1`
//! from the installer's `scpad-driver` folder, elevated (one UAC prompt, in a visible window).
//! The release build compiles that package from the pinned scpad commit (`tauri.driver.conf.json`);
//! a developer build has no such folder and the page says where to get the driver.
//! The page explains the certificate before anything runs (ui/features/driver.js).

use serde::Serialize;
use tauri::{AppHandle, Manager};

#[derive(Serialize)]
pub struct DriverInfo {
    /// Only Windows has a driver to install.
    pub windows: bool,
    /// This build came with the driver package.
    pub bundled: bool,
    /// Some version of the driver is installed.
    pub installed: bool,
}

const FILES: [&str; 8] =
    ["install-beta.ps1", "uninstall.ps1", "scpad.dll", "scpad.inf", "scpad.cat", "scpadpad.dll", "scpadpad.inf", "scpadpad.cat"];

fn package(app: &AppHandle) -> Option<std::path::PathBuf> {
    let dir = app.path().resource_dir().ok()?.join("scpad-driver");
    FILES.iter().all(|f| dir.join(f).is_file()).then_some(dir)
}

#[tauri::command]
pub fn get_driver_info(app: AppHandle) -> DriverInfo {
    DriverInfo {
        windows: cfg!(windows),
        bundled: cfg!(windows) && package(&app).is_some(),
        installed: !matches!(crate::gamepad::probe(), crate::gamepad::Probe::NotInstalled),
    }
}

/// Installs (or updates) the driver. Ok(true): Windows wants a restart.
#[tauri::command]
pub async fn install_driver(app: AppHandle) -> Result<bool, String> {
    run(app, "install-beta.ps1").await
}

/// Removes the driver, its certificate and its files.
#[tauri::command]
pub async fn remove_driver(app: AppHandle) -> Result<bool, String> {
    run(app, "uninstall.ps1").await
}

async fn run(app: AppHandle, script: &'static str) -> Result<bool, String> {
    let path = package(&app).ok_or("This build doesn't include the scpad driver.")?.join(script);
    tauri::async_runtime::spawn_blocking(move || {
        // Windows waits for open pads before it replaces or removes the driver.
        super::pad::pause(&app);
        let r = os::run_elevated(&path);
        super::pad::resume(&app);
        r
    })
    .await
    .map_err(|e| e.to_string())?
}

/// What the script's exit code means.
#[cfg_attr(not(windows), allow(dead_code))]
fn outcome(code: u32) -> Result<bool, String> {
    match code {
        0 => Ok(false),
        3010 => Ok(true),
        c => Err(format!("The script stopped with an error (code {c}). Its window showed the reason.")),
    }
}

#[cfg(windows)]
mod os {
    use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
    use windows::Win32::UI::Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, PCWSTR, w};

    /// PowerShell's arguments. The path is ours (install folder), in single quotes for PowerShell.
    /// On an error the window stays open so the reason can be read.
    pub fn arguments(script: &std::path::Path) -> String {
        // Resource paths can carry the \\?\ prefix, which PowerShell 5.1 doesn't take everywhere.
        let p = script.to_string_lossy().trim_start_matches(r"\\?\").replace('\'', "''");
        format!(
            "-NoProfile -ExecutionPolicy Bypass -Command \"$ErrorActionPreference = 'Stop'; try {{ $global:LASTEXITCODE = 0; & '{p}'; if ($LASTEXITCODE -eq 3010) {{ exit 3010 }}; exit 0 }} \
             catch {{ Write-Host $_ -ForegroundColor Red; Read-Host 'Nothing more was done. Press Enter to close'; exit 1 }}\""
        )
    }

    pub fn run_elevated(script: &std::path::Path) -> Result<bool, String> {
        // The system's own PowerShell by full path, never one found on PATH.
        let sys = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        let exe = HSTRING::from(format!(r"{sys}\System32\WindowsPowerShell\v1.0\powershell.exe"));
        let args = HSTRING::from(arguments(script));
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
            lpVerb: w!("runas"),
            lpFile: PCWSTR(exe.as_ptr()),
            lpParameters: PCWSTR(args.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        // SAFETY: `info` and the strings it points to live until the call returns; the process
        // handle is ours to wait on and close.
        unsafe {
            if let Err(e) = ShellExecuteExW(&mut info) {
                return Err(if e.code() == ERROR_CANCELLED.to_hresult() {
                    "Cancelled at the Windows prompt. Nothing was changed.".into()
                } else {
                    format!("Couldn't start the script: {e}")
                });
            }
            let mut code = 1;
            let waited = WaitForSingleObject(info.hProcess, INFINITE) == WAIT_OBJECT_0;
            let got = GetExitCodeProcess(info.hProcess, &mut code);
            let _ = CloseHandle(info.hProcess);
            if !waited || got.is_err() {
                return Err("Couldn't tell whether the script finished.".into());
            }
            super::outcome(code)
        }
    }
}

#[cfg(not(windows))]
mod os {
    pub fn run_elevated(_: &std::path::Path) -> Result<bool, String> {
        Err("Only Windows needs a driver.".into())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn exit_codes() {
        assert_eq!(super::outcome(0), Ok(false));
        assert_eq!(super::outcome(3010), Ok(true));
        assert!(super::outcome(1).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn script_path_is_quoted_for_powershell() {
        let a = super::os::arguments(std::path::Path::new(r"\\?\C:\Users\O'Neil X\scpad-driver\uninstall.ps1"));
        assert!(a.contains(r"& 'C:\Users\O''Neil X\scpad-driver\uninstall.ps1'"), "{a}");
    }

    /// Linux packages ship scpad's udev rule and module list; Studio's copies must not drift.
    #[test]
    fn linux_files_match_scpad() {
        let same = |a: &str, b: &str| assert_eq!(a.replace("\r\n", "\n"), b.replace("\r\n", "\n"), "copy scpad/driver/linux to scripts/linux");
        same(include_str!("../../../../scripts/linux/70-scpad.rules"), include_str!("../../../../../scpad/driver/linux/70-scpad.rules"));
        same(include_str!("../../../../scripts/linux/scpad-uhid.conf"), include_str!("../../../../../scpad/driver/linux/scpad-uhid.conf"));
    }
}
