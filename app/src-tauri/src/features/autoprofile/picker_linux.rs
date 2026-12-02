//! The desktop's own folder / program / JSON file dialog on Linux, through the dialog tool that
//! ships with it: `kdialog` on KDE, `zenity` elsewhere (each tried in turn). No toolkit code is
//! linked for this.

use super::Pick;
use std::process::Command;

/// Shows an Open / Save dialog and returns the chosen path (None if cancelled or no dialog
/// tool is installed). Blocks; run it on its own thread. `_owner` is the Windows window handle.
pub fn pick(kind: &Pick, _owner: isize) -> Option<String> {
    let kde = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.to_uppercase().contains("KDE"));
    let tools: [fn(&Pick) -> Command; 2] = if kde { [kdialog, zenity] } else { [zenity, kdialog] };
    for tool in tools {
        let mut cmd = tool(kind);
        match cmd.output() {
            Ok(out) => {
                let path = String::from_utf8_lossy(&out.stdout).trim_end_matches(['\n', '\r']).to_string();
                if !out.status.success() || path.is_empty() {
                    return None; // cancelled
                }
                return Some(match kind {
                    Pick::SaveJson(_) if !path.to_lowercase().ends_with(".json") => format!("{path}.json"),
                    _ => path,
                });
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                eprintln!("file dialog: {e}");
                return None;
            }
        }
    }
    eprintln!("file dialog: neither zenity nor kdialog is installed");
    None
}

fn title(kind: &Pick) -> &'static str {
    match kind {
        Pick::Folder => "Choose a folder your games are installed in",
        Pick::Exe => "Choose a game's program",
        Pick::OpenJson => "Import a preset",
        Pick::SaveJson(_) => "Export the preset",
    }
}

/// Where the folder dialog starts: the first Steam library's games folder, else home.
fn start_dir() -> String {
    let steam = crate::features::steam_import::steam_libraries().into_iter().map(|l| l.join("steamapps").join("common")).find(|d| d.is_dir());
    let dir = steam.or_else(|| std::env::var_os("HOME").map(Into::into)).unwrap_or_default();
    format!("{}/", dir.display())
}

fn zenity(kind: &Pick) -> Command {
    let mut c = Command::new("zenity");
    c.args(["--file-selection", "--title", title(kind)]);
    match kind {
        Pick::Folder => {
            c.args(["--directory", "--filename", &start_dir()]);
        }
        Pick::Exe => {
            c.args(["--filename", &start_dir()]);
        }
        Pick::OpenJson => {
            c.args(["--file-filter", "Studio preset (*.json) | *.json"]);
        }
        Pick::SaveJson(name) => {
            c.args(["--save", "--confirm-overwrite", "--filename", name, "--file-filter", "Studio preset (*.json) | *.json"]);
        }
    }
    c
}

fn kdialog(kind: &Pick) -> Command {
    let mut c = Command::new("kdialog");
    match kind {
        Pick::Folder => c.args(["--getexistingdirectory", &start_dir()]),
        Pick::Exe => c.args(["--getopenfilename", &start_dir()]),
        Pick::OpenJson => c.args(["--getopenfilename", ".", "*.json|Studio preset (*.json)"]),
        Pick::SaveJson(name) => c.args(["--getsavefilename", name, "*.json|Studio preset (*.json)"]),
    };
    c.args(["--title", title(kind)]);
    c
}
