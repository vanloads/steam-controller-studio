//! Start with Windows: the Run value format and which exe it should name (pure; the registry
//! access is in `run_key.rs`, the Linux autostart file in `run_key_linux.rs`).

use super::*;

/// The Run value for `exe`: `"C:\path\studio.exe" --minimized`.
pub fn run_command(exe: &std::path::Path) -> String {
    format!("\"{}\" {MINIMIZED_FLAG}", exe.display())
}

/// The exe a Run value starts (quoted or not, flags dropped).
pub fn run_target(value: &str) -> String {
    let v = value.trim();
    if let Some(rest) = v.strip_prefix('"') {
        rest.split('"').next().unwrap_or("").to_string()
    } else {
        v.split(" --").next().unwrap_or(v).trim().to_string()
    }
}

#[cfg(windows)]
pub(super) fn same_path(a: &str, b: &std::path::Path) -> bool {
    a.replace('/', "\\").eq_ignore_ascii_case(&b.display().to_string().replace('/', "\\"))
}

/// Linux paths are case-sensitive.
#[cfg(not(windows))]
pub(super) fn same_path(a: &str, b: &std::path::Path) -> bool {
    std::path::Path::new(a) == b
}

/// The program a start-up entry should run: this exe, or on Linux the AppImage file it was
/// started from (the running exe sits in a temporary mount that is gone after a restart).
pub(super) fn this_exe() -> std::io::Result<std::path::PathBuf> {
    #[cfg(not(windows))]
    if let Some(p) = std::env::var_os("APPIMAGE").filter(|p| !p.is_empty()) {
        return Ok(p.into());
    }
    std::env::current_exe()
}
