//! Start at sign-in (Linux): an XDG autostart entry, `~/.config/autostart/<name>.desktop`, whose
//! `Exec=` line holds the same command a Windows Run value would (`"<exe>" --minimized`). The
//! file is the truth, as the registry is on Windows. An entry the desktop's own settings turned
//! off (`Hidden=true`, `X-GNOME-Autostart-enabled=false`) counts as no entry.

use super::*;
use std::path::PathBuf;

const FILE: &str = "steam-controller-studio.desktop";

fn path() -> Option<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").filter(|v| !v.is_empty()).map(|h| PathBuf::from(h).join(".config")))?;
    Some(config.join("autostart").join(FILE))
}

/// The `Exec=` command of an enabled entry.
pub fn parse(text: &str) -> Option<String> {
    let mut exec = None;
    for line in text.lines().map(str::trim) {
        match line.split_once('=') {
            Some(("Exec", v)) => exec = Some(v.trim().replace("%%", "%")),
            Some(("Hidden", v)) if v.trim() == "true" => return None,
            Some(("X-GNOME-Autostart-enabled", v)) if v.trim() == "false" => return None,
            _ => {}
        }
    }
    exec.filter(|e| !e.is_empty())
}

/// The entry for `command`.
pub fn entry(command: &str) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName={RUN_VALUE}\nComment=Remaps for the Steam Controller\nExec={}\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
        command.replace('%', "%%")
    )
}

pub fn get() -> Option<String> {
    parse(&std::fs::read_to_string(path()?).ok()?)
}

pub fn set(value: Option<&str>) -> anyhow::Result<()> {
    use anyhow::Context;
    let p = path().context("no home folder to put the autostart entry in")?;
    match value {
        Some(v) => {
            if let Some(dir) = p.parent() {
                std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
            }
            std::fs::write(&p, entry(v)).with_context(|| format!("writing {}", p.display()))
        }
        None => match std::fs::remove_file(&p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e).with_context(|| format!("removing {}", p.display())),
            _ => Ok(()), // already gone is fine
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_round_trips_and_disabled_entries_count_as_none() {
        let cmd = run_command(std::path::Path::new("/opt/Studio 100%/studio"));
        let text = entry(&cmd);
        assert!(text.contains("Exec=\"/opt/Studio 100%%/studio\" --minimized\n"));
        assert_eq!(parse(&text).as_deref(), Some(cmd.as_str()));
        assert_eq!(run_target(&parse(&text).unwrap()), "/opt/Studio 100%/studio");
        assert_eq!(parse(&format!("{text}Hidden=true\n")), None);
        assert_eq!(parse(&text.replace("enabled=true", "enabled=false")), None);
        assert_eq!(parse("[Desktop Entry]\nName=x\n"), None);
    }
}
