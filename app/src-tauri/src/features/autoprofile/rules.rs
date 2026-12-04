//! The pure parts of automatic profiles and Game mode: the saved settings ([`AutoConfig`]),
//! path and rule matching, the [`Switcher`] decision logic, the manual toggle and the exit
//! watch. No Win32 and no app state here; unit-tested in `tests.rs`.

use super::*;

pub const POLL: Duration = Duration::from_millis(500);
/// A new foreground program must be seen this many polls in a row before it counts.
pub const STABLE_POLLS: u32 = 2;
pub const MAX_RULES: usize = 64;
/// Windows' own pop-ups that come to the front briefly (lock screen, Start, search, the
/// Alt+Tab / Task View host): treated like "nothing in front", so they never switch profiles.
pub const IGNORED: [&str; 6] = [
    "lockapp.exe",
    "startmenuexperiencehost.exe",
    "searchhost.exe",
    "shellexperiencehost.exe",
    "shellhost.exe",
    "applicationframehost.exe",
];
/// Event sent when this feature switched the profile (payload: [`LastSwitch`]).
pub const EVENT: &str = "autoprofile-switched";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    /// A program name (`RocketLeague.exe`, `.exe` optional) or a path (`D:\Games\*`); `*` and
    /// `?` are wildcards, case doesn't matter. A pattern with `\` or `/` matches the full path,
    /// otherwise only the file name.
    pub pattern: String,
    /// 0-based profile index.
    pub profile: usize,
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoConfig {
    pub enabled: bool,
    pub rules: Vec<Rule>,
    /// No rule matches the program in front: `None` = stay on the current profile,
    /// `Some(i)` = go to profile `i` (0-based).
    pub fallback: Option<usize>,
    /// Automatic Game / Desktop mode.
    pub game: GameMode,
}

/// Automatic Game mode settings (in `autoprofile.json`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GameMode {
    /// Switch automatically: poll the program in front every half second and turn Game mode
    /// on / off as games come and go. Off by default (the old `enabled` key is ignored, so
    /// earlier files start manual).
    pub auto_switch: bool,
    /// Folders the user's games are installed in. A program inside one (at any depth) is a game.
    pub folders: Vec<String>,
    /// Exe paths that are always games (outside the folders), picked by the user.
    pub always: Vec<String>,
    /// Exe paths that are never games (a launcher or tool inside a game folder).
    pub never: Vec<String>,
    /// Profile to go back to for the desktop. None = the profile in use before the game.
    pub desktop_profile: Option<usize>,
}

pub const MAX_GAME_PATHS: usize = 64;

impl GameMode {
    /// Switching automatically is on and has a game folder to go by.
    pub fn active(&self) -> bool {
        self.auto_switch && !self.folders.is_empty()
    }

    fn clean(&mut self) -> Result<(), String> {
        for list in [&mut self.folders, &mut self.always, &mut self.never] {
            for p in list.iter_mut() {
                *p = p.trim().trim_matches('"').trim().to_owned();
            }
            let mut seen = Vec::new();
            list.retain(|p| {
                let n = normalize_path(p);
                let fresh = !n.is_empty() && !seen.contains(&n);
                seen.push(n);
                fresh
            });
            if list.len() > MAX_GAME_PATHS {
                return Err(format!("at most {MAX_GAME_PATHS} entries per list"));
            }
        }
        if self.desktop_profile.is_some_and(|d| d >= SLOTS) {
            return Err("that profile doesn't exist".into());
        }
        Ok(())
    }
}

/// Lowercase, backslashes, no quotes, no `\\?\` prefix, no trailing separators (a drive root
/// becomes `d:`). "" for nothing usable.
pub fn normalize_path(p: &str) -> String {
    let mut s = p.trim().trim_matches('"').trim().replace('/', "\\").to_lowercase();
    if let Some(rest) = s.strip_prefix("\\\\?\\unc\\") {
        s = format!("\\\\{rest}");
    } else if let Some(rest) = s.strip_prefix("\\\\?\\") {
        s = rest.to_owned();
    }
    let unc = s.starts_with("\\\\");
    let trimmed = s.trim_end_matches('\\');
    if trimmed.is_empty() || (unc && trimmed.len() <= 2) {
        return String::new();
    }
    trimmed.to_owned()
}

/// True if `exe` is inside `folder` (at any depth), on whole path components:
/// `D:\Games2\x.exe` is not inside `D:\Games`. Case and trailing slashes don't matter.
pub fn in_folder(folder: &str, exe: &str) -> bool {
    let (f, e) = (normalize_path(folder), normalize_path(exe));
    // A folder must be a rooted path (drive or UNC share), never a bare name.
    let rooted = f.as_bytes().get(1) == Some(&b':') || f.starts_with("\\\\");
    rooted && !e.is_empty() && e.len() > f.len() + 1 && e.starts_with(&f) && e.as_bytes()[f.len()] == b'\\'
}

/// The ways a path can be written: as given, and with links resolved (a junction or symlink such
/// as `D:\Games` -> `H:\Games-Cold\Games`, or a mapped drive). Windows reports a running
/// program by its real path, so matching has to try both. Only touches the file system for the
/// paths it's given (the user's folders and the one program being checked).
pub fn path_forms(p: &str) -> Vec<String> {
    let mut v = vec![normalize_path(p)];
    if let Ok(real) = std::fs::canonicalize(p.trim().trim_matches('"')) {
        let r = normalize_path(&real.to_string_lossy());
        if !r.is_empty() && !v.contains(&r) {
            v.push(r);
        }
    }
    v.retain(|s| !s.is_empty());
    v
}

/// [`in_folder`] trying every form of both paths (see [`path_forms`]).
pub fn in_folder_resolved(folder: &str, exe: &str) -> bool {
    let exes = path_forms(exe);
    path_forms(folder).iter().any(|f| exes.iter().any(|e| in_folder(f, e)))
}

/// Same file, trying every form of both paths.
pub fn same_path(a: &str, b: &str) -> bool {
    let bs = path_forms(b);
    path_forms(a).iter().any(|x| bs.contains(x))
}

/// Why a program counts as a game.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "folder", rename_all = "snake_case")]
pub enum GameReason {
    /// Inside this game folder (as the user typed it).
    Folder(String),
    /// On the user's "Always a game" list.
    Always,
}

/// Is `exe` a game? "Never" beats "Always", which beats the folders. None = not a game.
pub fn classify(g: &GameMode, exe: &str) -> Option<GameReason> {
    let same = |p: &String| same_path(p, exe);
    if g.never.iter().any(same) {
        return None;
    }
    if g.always.iter().any(same) {
        return Some(GameReason::Always);
    }
    g.folders.iter().find(|f| in_folder_resolved(f, exe)).map(|f| GameReason::Folder(f.clone()))
}

impl AutoConfig {
    /// Trims patterns, drops empty ones, checks profile numbers.
    pub fn clean(mut self) -> Result<Self, String> {
        for r in &mut self.rules {
            r.pattern = r.pattern.trim().trim_matches('"').to_owned();
        }
        self.rules.retain(|r| !r.pattern.is_empty());
        if self.rules.len() > MAX_RULES {
            return Err(format!("at most {MAX_RULES} programs"));
        }
        if let Some(r) = self.rules.iter().find(|r| r.profile >= SLOTS) {
            return Err(format!("there is no profile {}", r.profile + 1));
        }
        if self.fallback.is_some_and(|f| f >= SLOTS) {
            return Err("that fallback profile doesn't exist".into());
        }
        self.game.clean()?;
        Ok(self)
    }

    /// The first enabled rule that matches `path` (an exe path).
    pub fn rule_for(&self, path: &str) -> Option<&Rule> {
        self.rules.iter().find(|r| r.enabled && matches(&r.pattern, path))
    }
}

/// Case-insensitive glob (`*`, `?`) of `pattern` against an exe `path`: the whole path if the
/// pattern has a slash, else the file name. A bare name without a dot also matches `name.exe`.
pub fn matches(pattern: &str, path: &str) -> bool {
    let norm = |s: &str| s.trim().replace('/', "\\").to_lowercase();
    let (pattern, path) = (norm(pattern), norm(path));
    if pattern.is_empty() {
        return false;
    }
    if pattern.contains('\\') {
        return glob(&pattern, &path);
    }
    let name = path.rsplit('\\').next().unwrap_or(&path);
    glob(&pattern, name) || (!pattern.contains('.') && glob(&format!("{pattern}.exe"), name))
}

pub(super) fn glob(p: &str, s: &str) -> bool {
    let (p, s): (Vec<char>, Vec<char>) = (p.chars().collect(), s.chars().collect());
    let (mut pi, mut si) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while si < s.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == s[si]) {
            pi += 1;
            si += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some((pi, si));
            pi += 1;
        } else if let Some((sp, ss)) = star {
            pi = sp + 1;
            si = ss + 1;
            star = Some((sp, ss + 1));
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}

// ---------- Decision logic ----------

/// The program that owns a window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct App {
    pub pid: u32,
    /// Full exe path.
    pub path: String,
    /// File name, e.g. `RocketLeague.exe`.
    pub name: String,
    /// The window's title (may be empty).
    pub title: String,
}

impl App {
    pub fn new(pid: u32, path: &str, title: &str) -> Self {
        let name = path.rsplit(['\\', '/']).next().unwrap_or(path).to_owned();
        Self { pid, path: path.to_owned(), name, title: title.to_owned() }
    }
}

/// The exe's name without folder and extension ("" if there is none), for messages.
pub fn exe_stem(path: &str) -> String {
    std::path::Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// `a.to_lowercase() == b.to_lowercase()`, without building the strings when both are ASCII
/// (the poll compares the path in front every time).
fn same_lower(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b) || (!(a.is_ascii() && b.is_ascii()) && a.to_lowercase() == b.to_lowercase())
}

/// Why the switcher picked a profile or game.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "detail", rename_all = "snake_case")]
pub enum Why {
    /// A per-program rule (its pattern).
    Rule(String),
    /// No rule matched: the "when no program matches" profile.
    Fallback,
    /// A game came to the front.
    Game(GameReason),
    /// A non-game came back while a game's settings were in use.
    Desktop,
}

/// What to use: a profile slot (the desktop), or a game's setup (`Game(Some(exe))` = the setup
/// of the game that program belongs to; `Game(None)` is refused, there is no game to use).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Profile(usize),
    Game(Option<String>),
}

/// Remembers the program in front and decides when to switch.
#[derive(Debug, Default)]
pub struct Switcher {
    /// The program the last decision was made for (exe path; case doesn't matter). Only the
    /// current one.
    current: Option<String>,
    /// A different program seen in front, and for how many polls in a row.
    candidate: Option<(String, u32)>,
    /// The game in front right now, for the "Detected now" line. Only ever a game; nothing is
    /// kept about other programs.
    game_now: Option<DetectedNow>,
}

impl Switcher {
    /// Forget the program in front, so the next poll decides again (rules changed, turned on).
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The game in front now, or None (desktop / not decided yet).
    pub fn game_now(&self) -> Option<&DetectedNow> {
        self.game_now.as_ref()
    }

    /// [`decide`](Self::decide) without the reason.
    #[cfg(test)]
    pub fn poll(&mut self, cfg: &AutoConfig, fg: Option<&App>, own_pid: u32, active: usize, in_game: bool) -> Option<Target> {
        self.decide(cfg, fg, own_pid, active, in_game).map(|(t, _)| t)
    }

    /// One poll. `fg` = the program in front (None = unknown, ignored), `own_pid` = the
    /// Studio (ignored), `active` = the profile in use, `in_game` = a game's settings are in
    /// use instead. Returns what to switch to, and why.
    pub fn decide(&mut self, cfg: &AutoConfig, fg: Option<&App>, own_pid: u32, active: usize, in_game: bool) -> Option<(Target, Why)> {
        let app = fg.filter(|a| a.pid != own_pid && !a.path.is_empty() && !IGNORED.iter().any(|i| same_lower(i, &a.name)))?;
        if self.current.as_deref().is_some_and(|c| same_lower(c, &app.path)) {
            self.candidate = None;
            return None; // same program: keep whatever is in use (manual switches stick)
        }
        let seen = match &self.candidate {
            Some((k, n)) if same_lower(k, &app.path) => n + 1,
            _ => 1,
        };
        if seen < STABLE_POLLS {
            self.candidate = Some((app.path.clone(), seen));
            return None;
        }
        self.candidate = None;
        self.current = Some(app.path.clone());
        self.game_now = None;
        if cfg.enabled
            && let Some(r) = cfg.rule_for(&app.path) {
                return (in_game || r.profile != active).then(|| (Target::Profile(r.profile), Why::Rule(r.pattern.clone())));
            }
        let g = &cfg.game;
        if g.active() {
            match classify(g, &app.path) {
                Some(reason) => {
                    self.game_now = Some(DetectedNow { name: app.name.clone(), path: app.path.clone(), reason: reason.clone() });
                    return Some((Target::Game(Some(app.path.clone())), Why::Game(reason)));
                }
                None if in_game => return Some((Target::Profile(g.desktop_profile.unwrap_or(active)), Why::Desktop)),
                None => {}
            }
        }
        if cfg.enabled {
            cfg.fallback.filter(|&t| in_game || t != active).map(|t| (Target::Profile(t), Why::Fallback))
        } else {
            None
        }
    }
}

// ---------- Manual Game mode (pure) ----------

/// What Steam + View does.
#[derive(Debug, Clone, PartialEq)]
pub enum Toggle {
    /// Game mode is on: turn it off.
    Off,
    /// The program in front is a game: turn on for it.
    On(App, GameReason),
    /// The program in front isn't a game from the folders (its file name, "" if unknown).
    NotAGame(String),
}

/// Steam + View. `fg` = the program in front, read once at the press (only when off).
pub fn manual_toggle(g: &GameMode, in_game: bool, fg: Option<&App>, own_pid: u32) -> Toggle {
    if in_game {
        return Toggle::Off;
    }
    let Some(app) = fg.filter(|a| a.pid != own_pid && !a.path.is_empty()) else { return Toggle::NotAGame(String::new()) };
    match classify(g, &app.path) {
        Some(r) => Toggle::On(app.clone(), r),
        None => Toggle::NotAGame(app.name.clone()),
    }
}

/// Which Game mode activation is current, so an exit noticed for an older one is ignored.
#[derive(Debug, Default)]
pub struct ExitWatch {
    round: u64,
    active: Option<u64>,
}

impl ExitWatch {
    /// Game mode turned on: a new activation to watch.
    pub fn start(&mut self) -> u64 {
        self.round += 1;
        self.active = Some(self.round);
        self.round
    }
    /// Game mode turned off by hand: stop caring about the game's exit.
    pub fn stop(&mut self) {
        self.active = None;
    }
    pub fn watching(&self, round: u64) -> bool {
        self.active == Some(round)
    }
    /// The game of activation `round` exited: true = turn Game mode off now.
    pub fn exited(&mut self, round: u64) -> bool {
        let now = self.watching(round);
        if now {
            self.active = None;
        }
        now
    }
}

/// The poll thread is needed only for per-program rules or Switch automatically.
pub fn needs_poll(cfg: &AutoConfig) -> bool {
    cfg.enabled || cfg.game.active()
}
