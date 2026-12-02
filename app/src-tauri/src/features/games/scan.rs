//! Finding games in the user's game folders, and preset cycling. Reads only file names, types
//! and sizes below the folder it is given; which exe is a game's main one is decided by pure,
//! unit-tested rules ([`pick_main`], [`is_helper`], [`looks_like_download`], [`skip_dir`]).

use super::*;

/// A game found by a scan. `exe` is "" when no main exe could be told apart.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub name: String,
    pub exe: String,
    pub root: Option<String>,
}

/// Exes that are never the game: uninstallers, crash reporters, setups and redistributables,
/// updaters and helpers, bundled runtimes and interpreters.
pub fn is_helper(file_name: &str) -> bool {
    let n = file_name.to_lowercase();
    let stem = n.strip_suffix(".exe").unwrap_or(&n);
    const STARTS: [&str; 7] = ["unins", "vcredist", "vc_redist", "dxsetup", "dotnet", "ue4prereq", "python"];
    const HAS: [&str; 13] = [
        "crashhandler", "crashreport", "crashpad", "crash_reporter", "setup", "redist", "install", "updater",
        "helper", "prereq", "easyanticheat", "battleye", "cefprocess",
    ];
    const EXACT: [&str; 12] = ["update", "launcher_helper", "py", "pyw", "f2py", "pip", "numpy-config", "conda", "node", "java", "javaw", "javaws"];
    STARTS.iter().any(|p| stem.starts_with(p)) || HAS.iter().any(|p| stem.contains(p)) || EXACT.contains(&stem)
}

/// A loose exe straight in the games folder that looks like a download, not a game: an
/// installer or a versioned file name (`Tool-1.2.3-x64.exe`).
pub fn looks_like_download(file_name: &str) -> bool {
    let n = file_name.to_lowercase();
    let stem = n.strip_suffix(".exe").unwrap_or(&n);
    let b = stem.as_bytes();
    let versioned = (1..b.len().saturating_sub(1)).any(|i| b[i] == b'.' && b[i - 1].is_ascii_digit() && b[i + 1].is_ascii_digit());
    let arch = ["-x64", "_x64", "-x86", "_x86", "-win64", "-win32", "-windows", "_windows", "-amd64", "portable"].iter().any(|t| stem.contains(t));
    versioned || arch || is_helper(file_name)
}

/// Folders a scan never enters (installers, redistributables, bundled runtimes, tooling).
pub fn skip_dir(dir_name: &str) -> bool {
    let n = dir_name.to_lowercase();
    [
        "_redist", "redist", "_commonredist", "commonredist", "__installer", "installer", "directx", "dotnet", "vcredist", "support",
        "easyanticheat", "battleye", "crashreporter", "prereq", "_cleanup", "deps", "runtime", "runtimes", "tools", "python", "jre",
        "jdk", "java", "node_modules", "scripts",
    ]
    .iter()
    .any(|d| n == *d || n.starts_with(&format!("{d} ")))
        || n.ends_with("_data") && n != "_data" // Unity's data folder: no game exes inside
}

/// A candidate main exe: path relative to the game's own folder, depth (1 = directly inside)
/// and size in bytes.
#[derive(Debug, Clone)]
pub struct Candidate {
    pub path: String,
    pub depth: usize,
    pub size: u64,
}

fn simple(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

/// Picks the main exe of a game folder, without guessing: an exe named like the folder wins,
/// then an Unreal `*Shipping*` build, then the largest exe directly in the folder. Helpers are
/// left out. None = nothing clear (the page asks the user to choose the program).
pub fn pick_main(folder_name: &str, cands: &[Candidate]) -> Option<usize> {
    let want = simple(folder_name);
    let score = |c: &Candidate| {
        let file = c.path.rsplit(['\\', '/']).next().unwrap_or(&c.path);
        let stem = simple(file.strip_suffix(".exe").or_else(|| file.strip_suffix(".EXE")).unwrap_or(file));
        let name = if stem == want {
            4
        } else if !stem.is_empty() && !want.is_empty() && (want.contains(&stem) || stem.contains(&want)) {
            3
        } else if stem.contains("shipping") {
            2
        } else if c.depth == 1 {
            1
        } else {
            0
        };
        (name, std::cmp::Reverse(c.depth), c.size)
    };
    cands
        .iter()
        .enumerate()
        .filter(|(_, c)| !is_helper(c.path.rsplit(['\\', '/']).next().unwrap_or(&c.path)))
        .map(|(i, c)| (i, score(c)))
        .filter(|(_, s)| s.0 > 0)
        .max_by_key(|(_, s)| *s)
        .map(|(i, _)| i)
}

/// Finds games in `folder`: each sub-folder is one game (its main exe from [`pick_main`],
/// looked for up to [`SCAN_DEPTH`] levels down; listed without an exe when unclear); an exe
/// directly in `folder` is its own game unless it looks like a download ([`looks_like_download`]).
/// Doesn't follow links. Reads only names and sizes.
pub fn scan_folder(folder: &Path) -> Vec<Found> {
    let mut out = Vec::new();
    let mut budget = SCAN_LIMIT;
    let Ok(rd) = std::fs::read_dir(folder) else { return out };
    for e in rd.flatten() {
        if budget == 0 {
            break;
        }
        budget -= 1;
        let Ok(ft) = e.file_type() else { continue };
        let name = e.file_name().to_string_lossy().into_owned();
        let path = e.path();
        if ft.is_file() && is_program(&name, &path) && !looks_like_download(&name) {
            let stem = if name.to_lowercase().ends_with(".exe") { name[..name.len() - 4].to_owned() } else { program_stem(&name) };
            out.push(Found { name: stem, exe: path.to_string_lossy().into_owned(), root: None });
        } else if ft.is_dir() && !skip_dir(&name) {
            let mut cands = Vec::new();
            collect_exes(&path, &path, 1, &mut cands, &mut budget);
            let usable = cands.iter().any(|c| !is_helper(c.path.rsplit(['\\', '/']).next().unwrap_or(&c.path)));
            if !usable {
                continue; // no program at all: not a game folder
            }
            let exe = pick_main(&name, &cands).map(|i| path.join(&cands[i].path).to_string_lossy().into_owned()).unwrap_or_default();
            out.push(Found { name: name.clone(), exe, root: Some(path.to_string_lossy().into_owned()) });
        }
    }
    out
}

fn collect_exes(base: &Path, dir: &Path, depth: usize, out: &mut Vec<Candidate>, budget: &mut usize) {
    if depth > SCAN_DEPTH {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        if *budget == 0 {
            return;
        }
        *budget -= 1;
        let Ok(ft) = e.file_type() else { continue };
        let name = e.file_name().to_string_lossy().into_owned();
        if ft.is_file() && is_program(&name, &e.path()) {
            let rel = e.path().strip_prefix(base).map(|p| p.to_string_lossy().into_owned()).unwrap_or(name);
            out.push(Candidate { path: rel, depth, size: e.metadata().map(|m| m.len()).unwrap_or(0) });
        } else if ft.is_dir() && !skip_dir(&name) {
            collect_exes(base, &e.path(), depth + 1, out, budget);
        }
    }
}

/// A file a game can be: an `.exe` (on Linux also a native program: an executable ELF file
/// that isn't a shared library, e.g. `Game.x86_64`).
pub fn is_program(file_name: &str, _path: &Path) -> bool {
    if file_name.to_lowercase().ends_with(".exe") {
        return true;
    }
    #[cfg(not(windows))]
    {
        use std::io::Read;
        use std::os::unix::fs::PermissionsExt;
        let lib = file_name.ends_with(".so") || file_name.contains(".so.");
        let exec = std::fs::metadata(_path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0);
        let mut magic = [0u8; 4];
        return !lib && exec && std::fs::File::open(_path).and_then(|mut f| f.read_exact(&mut magic)).is_ok() && magic == [0x7f, b'E', b'L', b'F'];
    }
    #[allow(unreachable_code)]
    false
}

/// A native Linux program's name without its architecture suffix (`Game.x86_64` -> `Game`).
pub fn program_stem(file_name: &str) -> String {
    for suffix in [".x86_64", ".x86", ".amd64", ".bin", ".elf", ".sh"] {
        if let Some(s) = file_name.strip_suffix(suffix) {
            return s.to_owned();
        }
    }
    file_name.to_owned()
}

/// Cycles the active preset: None (profile + game changes) → first preset → ... → back to None.
pub fn cycle(presets: &[String], active: Option<&str>, dir: i32) -> Option<String> {
    let list: Vec<Option<&str>> = std::iter::once(None).chain(presets.iter().map(|p| Some(p.as_str()))).collect();
    let at = list.iter().position(|p| *p == active).unwrap_or(0) as i32;
    let n = list.len() as i32;
    list[((at + dir) % n + n) as usize % n as usize].map(str::to_owned)
}
