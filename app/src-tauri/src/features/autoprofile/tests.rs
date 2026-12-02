//! Tests of the pure parts (rules, switcher, manual toggle, exit watch) and read-only checks
//! of the platform lookups.

use super::*;

const OWN: u32 = 1;

fn prof(t: Option<Target>) -> Option<usize> {
    match t {
        Some(Target::Profile(p)) => Some(p),
        _ => None,
    }
}

fn rule(p: &str, profile: usize) -> Rule {
    Rule { pattern: p.into(), profile, enabled: true }
}

fn app(pid: u32, path: &str) -> App {
    App::new(pid, path, "")
}

/// The profile for `path`: the first enabled rule that matches, else the fallback.
fn target(cfg: &AutoConfig, path: &str) -> Option<usize> {
    cfg.rule_for(path).map(|r| r.profile).or(cfg.fallback)
}

/// Rules on, `game.exe` -> profile 3, anything else -> profile 1.
fn game_rule_cfg() -> AutoConfig {
    AutoConfig { enabled: true, rules: vec![rule("game.exe", 2)], fallback: Some(0), ..Default::default() }
}

#[test]
fn rule_matching() {
    let p = r"C:\Program Files\Epic Games\rocketleague\Binaries\Win64\RocketLeague.exe";
    assert!(matches("RocketLeague.exe", p));
    assert!(matches("rocketleague.EXE", p));
    assert!(matches("rocketleague", p), "no extension: .exe implied");
    assert!(matches("rocket*", p));
    assert!(matches("R?cketLeague.exe", p));
    assert!(!matches("League.exe", p), "whole file name, not a substring");
    assert!(!matches("rocketleague.ex", p));
    assert!(matches(r"C:\Program Files\Epic Games\*", p));
    assert!(matches("c:/program files/epic games/*/rocketleague.exe", p), "forward slashes work");
    assert!(!matches(r"D:\Games\*", p));
    assert!(!matches("", p));
    assert!(!matches("Binaries", p), "folder names don't match without a path pattern");
    assert!(glob("*", "") && glob("a*b*c", "aXbYc") && !glob("a*b", "ab c"));
}

#[test]
fn first_enabled_rule_wins_then_fallback() {
    let mut cfg = AutoConfig {
        enabled: true,
        rules: vec![rule("game.exe", 1), rule(r"D:\Games\*", 2), rule("*", 3)],
        fallback: None,
        ..Default::default()
    };
    assert_eq!(target(&cfg, r"D:\Games\game.exe"), Some(1));
    assert_eq!(target(&cfg, r"D:\Games\other.exe"), Some(2));
    assert_eq!(target(&cfg, r"C:\x\notepad.exe"), Some(3));
    cfg.rules[2].enabled = false;
    assert_eq!(target(&cfg, r"C:\x\notepad.exe"), None);
    cfg.fallback = Some(0);
    assert_eq!(target(&cfg, r"C:\x\notepad.exe"), Some(0));
    assert_eq!(cfg.rule_for(r"C:\x\notepad.exe"), None);
}

#[test]
fn config_is_cleaned_and_checked() {
    let cfg = AutoConfig { enabled: true, rules: vec![rule("  \"game.exe\" ", 0), rule("   ", 1)], fallback: None, ..Default::default() };
    let c = cfg.clean().unwrap();
    assert_eq!(c.rules, vec![rule("game.exe", 0)]);
    assert!(AutoConfig { rules: vec![rule("a", SLOTS)], ..Default::default() }.clean().is_err());
    assert!(AutoConfig { fallback: Some(SLOTS), ..Default::default() }.clean().is_err());
    // Old / partial files load with defaults.
    let c: AutoConfig = serde_json::from_str(r#"{"rules":[{"pattern":"x.exe","profile":2}]}"#).unwrap();
    assert!(!c.enabled && c.rules[0].enabled && c.fallback.is_none());
    let old: AutoConfig = serde_json::from_str(r#"{"enabled":true,"rules":[],"game":{"game_profile":3}}"#).unwrap();
    assert!(!old.game.auto_switch && old.game.folders.is_empty() && old.game.desktop_profile.is_none());
    // Game mode's lists: trimmed, empty and repeated entries dropped.
    let c = game_cfg(&[r" D:\Games\ ", r"d:\games", "", r"E:\More"]).clean().unwrap();
    assert_eq!(c.game.folders, vec![r"D:\Games\".to_string(), r"E:\More".to_string()]);
    assert!(AutoConfig { game: GameMode { desktop_profile: Some(SLOTS), ..GameMode::default() }, ..AutoConfig::default() }.clean().is_err());
}

/// Runs the switcher over a script (the program in front at each poll); `active` follows its
/// decisions unless `manual` sets it at a poll index. Returns the decisions.
fn simulate(cfg: &AutoConfig, script: Vec<Option<App>>, manual: &[(usize, usize)]) -> Vec<Option<usize>> {
    let mut sw = Switcher::default();
    let mut active = 0;
    let mut out = Vec::new();
    for (i, fg) in script.iter().enumerate() {
        if let Some(&(_, p)) = manual.iter().find(|(at, _)| *at == i) {
            active = p;
        }
        let d = prof(sw.poll(cfg, fg.as_ref(), OWN, active, false));
        if let Some(p) = d {
            active = p;
        }
        out.push(d);
    }
    out
}

#[test]
fn switches_once_a_new_program_settles_and_keeps_a_manual_switch() {
    let cfg = game_rule_cfg();
    let game = Some(app(10, r"D:\game.exe"));
    let other = Some(app(11, r"C:\browser.exe"));
    let d = simulate(&cfg, vec![other.clone(), other.clone(), game.clone(), game.clone(), game.clone(), other.clone(), other.clone()], &[]);
    // Browser settles: fallback is profile 1 = already active, nothing. Game settles on its 2nd poll.
    assert_eq!(d, vec![None, None, None, Some(2), None, None, Some(0)]);

    let shell = Some(app(12, r"C:\Windows\explorer.exe"));
    let d = simulate(&cfg, vec![game.clone(), game.clone(), shell, game.clone(), game.clone()], &[]);
    assert_eq!(d, vec![None, Some(2), None, None, None], "one poll of Alt+Tab's window is ignored");
    let lock = Some(app(13, r"C:\Windows\SystemApps\LockApp.exe"));
    let d = simulate(&cfg, vec![game.clone(), game.clone(), lock.clone(), lock.clone(), lock, game.clone()], &[]);
    assert_eq!(d, vec![None, Some(2), None, None, None, None], "the lock screen never counts");

    // A manual switch is kept until the program in front changes.
    let studio = Some(app(OWN, r"C:\studio.exe"));
    let script = vec![
        game.clone(), game.clone(), // -> profile 3
        game.clone(), game.clone(), // user picks profile 2 at poll 2: kept
        studio.clone(), studio, // the Studio in front: ignored
        None, None, // nothing readable: ignored
        game.clone(), // same game again: still kept
        other.clone(), other, // another program: fallback profile 1
        game.clone(), game, // back to the game: profile 3 again
    ];
    let d = simulate(&cfg, script, &[(2, 1)]);
    assert_eq!(d, vec![None, Some(2), None, None, None, None, None, None, None, None, Some(0), None, Some(2)]);
}

#[test]
fn stay_fallback_and_reset() {
    let cfg = AutoConfig { enabled: true, rules: vec![rule("game.exe", 3)], fallback: None, ..Default::default() };
    let game = app(10, r"D:\game.exe");
    let other = app(11, r"C:\chat.exe");
    let mut sw = Switcher::default();
    assert_eq!(prof(sw.poll(&cfg, Some(&game), OWN, 0, false)), None);
    assert_eq!(prof(sw.poll(&cfg, Some(&game), OWN, 0, false)), Some(3));
    for _ in 0..STABLE_POLLS {
        assert_eq!(sw.decide(&cfg, Some(&app(10, r"d:\GAME.EXE")), OWN, 0, false), None, "the same program, whatever the case of its path");
    }
    prof(sw.poll(&cfg, Some(&other), OWN, 3, false));
    assert_eq!(prof(sw.poll(&cfg, Some(&other), OWN, 3, false)), None, "no rule, stay");
    // Rules edited: the program in front is decided again.
    sw.reset();
    let cfg2 = AutoConfig { rules: vec![rule("chat", 1)], ..cfg };
    prof(sw.poll(&cfg2, Some(&other), OWN, 3, false));
    assert_eq!(prof(sw.poll(&cfg2, Some(&other), OWN, 3, false)), Some(1));
}

const TOY_SHIRE: &str = r"D:\Games\Toy Shire\Toy Shire.exe";

fn game_cfg(folders: &[&str]) -> AutoConfig {
    // Switch automatically on (these tests are about the poll); Steam + View tests use `manual`.
    AutoConfig { game: GameMode { auto_switch: true, folders: folders.iter().map(|f| f.to_string()).collect(), ..GameMode::default() }, ..AutoConfig::default() }
}

fn in_game(path: &str) -> Option<Target> {
    Some(Target::Game(Some(path.into())))
}

#[test]
fn game_folder_matching_is_on_path_boundaries() {
    assert!(in_folder(r"D:\Games", TOY_SHIRE));
    assert!(in_folder(r"d:\games\", TOY_SHIRE), "case and trailing slash don't matter");
    assert!(in_folder("D:/Games/", TOY_SHIRE), "forward slashes work");
    assert!(in_folder(r"D:\Games\Toy Shire", TOY_SHIRE));
    assert!(!in_folder(r"D:\Games", r"D:\Games2\x\game.exe"), "Games2 is another folder");
    assert!(!in_folder(r"D:\Gam", TOY_SHIRE));
    assert!(!in_folder(TOY_SHIRE, TOY_SHIRE), "a file is not inside itself");
    assert!(!in_folder(r"D:\Games", r"D:\Games"));
    assert!(in_folder(r"D:\", TOY_SHIRE), "a drive root holds everything on it");
    assert!(in_folder("D:", TOY_SHIRE));
    assert!(!in_folder(r"E:\", TOY_SHIRE));
    assert!(in_folder(r"\\nas\games", r"\\NAS\Games\Indie\play.exe"), "UNC shares");
    assert!(!in_folder(r"\\nas\games", r"\\nas\games2\play.exe"));
    assert!(in_folder(r"\\nas\games", r"\\?\UNC\nas\games\play.exe"));
    assert!(in_folder(r"D:\Games", r"\\?\D:\Games\play.exe"));
    assert!(!in_folder("", TOY_SHIRE) && !in_folder(r"\\", TOY_SHIRE) && !in_folder("Games", TOY_SHIRE), "no relative or empty folders");
    assert_eq!(normalize_path(r#" "D:\Games\\" "#), r"d:\games");
}

#[test]
fn no_folders_no_switching() {
    let mut cfg = game_cfg(&[]);
    cfg.game.always.push(TOY_SHIRE.into());
    assert!(!cfg.game.active());
    let game = Some(App::new(10, TOY_SHIRE, ""));
    let mut sw = Switcher::default();
    for _ in 0..4 {
        assert_eq!(sw.decide(&cfg, game.as_ref(), OWN, 0, false), None);
    }
    assert!(sw.game_now().is_none());
    // Folders but Game mode switched off: nothing either.
    let mut off = game_cfg(&[r"D:\Games"]);
    off.game.auto_switch = false;
    let mut sw = Switcher::default();
    sw.decide(&off, game.as_ref(), OWN, 0, false);
    assert_eq!(sw.decide(&off, game.as_ref(), OWN, 0, false), None);
}

#[test]
fn a_game_in_the_folder_then_desktop_returns_to_the_profile_before() {
    let cfg = game_cfg(&[r"D:\Games"]);
    let folder = GameReason::Folder(r"D:\Games".into());
    assert_eq!(classify(&cfg.game, TOY_SHIRE), Some(folder.clone()));
    assert_eq!(classify(&cfg.game, r"C:\Windows\explorer.exe"), None);
    let game = Some(app(10, TOY_SHIRE));
    let other = Some(app(11, r"C:\Apps\editor.exe"));
    let third = Some(app(12, r"C:\Apps\chat.exe"));
    // On profile 2 (index 1): the game's settings, then back to profile 2. Desktop programs after that change nothing.
    let mut sw = Switcher::default();
    let mut game_on = false;
    let mut out = Vec::new();
    for fg in [&game, &game, &other, &other, &third, &third] {
        let d = sw.decide(&cfg, fg.as_ref(), OWN, 1, game_on);
        match &d {
            Some((Target::Game(_), _)) => game_on = true,
            Some((Target::Profile(_), _)) => game_on = false,
            None => {}
        }
        assert_eq!(sw.game_now().map(|g| g.name.as_str()), game_on.then_some("Toy Shire.exe"), "only a game is remembered");
        out.push(d);
    }
    assert_eq!(out, vec![None, in_game(TOY_SHIRE).zip(Some(Why::Game(folder))), None, Some((Target::Profile(1), Why::Desktop)), None, None]);
    assert!(sw.game_now().is_none(), "nothing kept about the desktop program");
    // A set Desktop profile wins over "the one before".
    let mut cfg2 = cfg.clone();
    cfg2.game.desktop_profile = Some(0);
    let mut sw = Switcher::default();
    sw.poll(&cfg2, game.as_ref(), OWN, 2, false);
    assert_eq!(sw.poll(&cfg2, game.as_ref(), OWN, 2, false), in_game(TOY_SHIRE));
    sw.poll(&cfg2, other.as_ref(), OWN, 2, true);
    assert_eq!(sw.poll(&cfg2, other.as_ref(), OWN, 2, true), Some(Target::Profile(0)));
    // A program rule still comes first.
    let mut cfg3 = cfg.clone();
    cfg3.enabled = true;
    cfg3.rules.push(rule("toy shire", 2));
    let mut sw = Switcher::default();
    sw.poll(&cfg3, game.as_ref(), OWN, 0, false);
    assert_eq!(sw.decide(&cfg3, game.as_ref(), OWN, 0, false), Some((Target::Profile(2), Why::Rule("toy shire".into()))));
}

#[test]
fn steam_view_turns_on_only_for_games_and_off_again() {
    let mut g = GameMode { folders: vec![r"D:\Games".into()], ..GameMode::default() };
    assert!(!g.auto_switch, "manual by default");
    let game = app(10, TOY_SHIRE);
    let browser = app(11, r"C:\Program Files\Browser\browser.exe");
    // A game in front: on for it.
    assert_eq!(manual_toggle(&g, false, Some(&game), OWN), Toggle::On(game.clone(), GameReason::Folder(r"D:\Games".into())));
    // Not a game: not turned on; the toast may name the exe the user just pressed on.
    assert_eq!(manual_toggle(&g, false, Some(&browser), OWN), Toggle::NotAGame("browser.exe".into()));
    // The Studio itself or nothing readable in front.
    assert_eq!(manual_toggle(&g, false, Some(&app(OWN, r"C:\studio.exe")), OWN), Toggle::NotAGame(String::new()));
    assert_eq!(manual_toggle(&g, false, None, OWN), Toggle::NotAGame(String::new()));
    // Never a game wins over the folder (however the path is written).
    g.never.push("d:/games/toy shire/TOY SHIRE.exe".into());
    assert_eq!(manual_toggle(&g, false, Some(&game), OWN), Toggle::NotAGame("Toy Shire.exe".into()));
    // Always a game works without folders; Never beats Always.
    let mut solo = GameMode { always: vec![r"E:\Emu\emu.exe".into()], ..GameMode::default() };
    let emu = app(12, r"E:\Emu\emu.exe");
    assert_eq!(manual_toggle(&solo, false, Some(&emu), OWN), Toggle::On(emu.clone(), GameReason::Always));
    solo.never.push(emu.path.clone());
    assert_eq!(classify(&solo, &emu.path), None);
    // On already: off, whatever is in front.
    assert_eq!(manual_toggle(&g, true, Some(&browser), OWN), Toggle::Off);
    assert_eq!(manual_toggle(&g, true, None, OWN), Toggle::Off);
}

/// The two callbacks the app hands to `win::wait_exit` for one activation: "still wanted?" and
/// "the game exited" (true = Game mode goes off now). The test decides when the game exits.
#[test]
fn game_mode_turns_off_when_the_game_exits() {
    let mut watch = ExitWatch::default();
    // On for a game, the game exits: off once.
    let a = watch.start();
    assert!(watch.watching(a));
    assert!(watch.exited(a));
    assert!(!watch.exited(a), "only once");
    // On, then off by hand, then the old game exits: nothing happens.
    let b = watch.start();
    watch.stop();
    assert!(!watch.watching(b), "the wait is given up");
    assert!(!watch.exited(b));
    // On for game A, then on again for game B: A's exit is stale, B's counts.
    let (a, b) = (watch.start(), watch.start());
    assert!(!watch.watching(a) && !watch.exited(a));
    assert!(watch.exited(b));
}

#[test]
fn no_polling_unless_switch_automatically_or_rules_are_on() {
    assert!(!needs_poll(&AutoConfig::default()), "the default polls nothing");
    let mut cfg = AutoConfig { game: GameMode { folders: vec![r"D:\Games".into()], ..GameMode::default() }, ..AutoConfig::default() };
    assert!(!needs_poll(&cfg), "folders alone don't poll");
    cfg.game.auto_switch = true;
    assert!(needs_poll(&cfg));
    cfg.game.folders.clear();
    assert!(!needs_poll(&cfg), "nothing to switch for");
    cfg.enabled = true;
    assert!(needs_poll(&cfg), "per-program rules use the poll");
    // The user's earlier file ("enabled": true for automatic Game mode) starts manual.
    let old: AutoConfig = serde_json::from_str(r#"{"enabled":false,"game":{"enabled":true,"folders":["D:\\Games"],"desktop_profile":0}}"#).unwrap();
    assert!(!old.game.auto_switch && old.game.folders.len() == 1 && old.game.desktop_profile == Some(0));
    assert!(!needs_poll(&old));
}

/// A test folder with the game `Cold/Toy Shire/Toy Shire.exe` and a directory junction `Games`
/// to `Cold` (`mklink /J`). Returns (the folder, the junction, `Cold`); None if Windows refuses.
pub(crate) fn junction(name: &str) -> Option<(std::path::PathBuf, std::path::PathBuf, std::path::PathBuf)> {
    let base = crate::store::test_dir(name);
    let (link, real) = (base.join("Games"), base.join("Cold"));
    std::fs::create_dir_all(real.join("Toy Shire")).unwrap();
    std::fs::write(real.join("Toy Shire").join("Toy Shire.exe"), b"x").unwrap();
    let made = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&link).arg(&real).output().is_ok_and(|o| o.status.success());
    if !(made && link.exists()) {
        eprintln!("skipped: couldn't create a junction here");
        let _ = std::fs::remove_dir_all(&base);
        return None;
    }
    Some((base, link, real))
}

/// Removes the junction itself (not what it points to), then the test folder.
pub(crate) fn remove_junction(base: &std::path::Path, link: &std::path::Path) {
    let _ = std::process::Command::new("cmd").args(["/C", "rmdir"]).arg(link).output();
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn games_behind_a_junction_still_count() {
    let Some((base, link, real)) = junction("autoprofile-junction") else { return };
    let folder = link.to_string_lossy().to_string();
    let exe_real = real.join("Toy Shire").join("Toy Shire.exe").to_string_lossy().to_string();
    let exe_link = link.join("Toy Shire").join("Toy Shire.exe").to_string_lossy().to_string();
    // Windows reports the running program by its real path; the user chose the junction.
    assert!(!in_folder(&folder, &exe_real), "plain text compare can't see through the link");
    assert!(in_folder_resolved(&folder, &exe_real));
    assert!(in_folder_resolved(&folder, &exe_link));
    assert!(same_path(&exe_link, &exe_real));
    let g = GameMode { folders: vec![folder.clone()], ..GameMode::default() };
    assert_eq!(classify(&g, &exe_real), Some(GameReason::Folder(folder.clone())));
    let game = App::new(10, &exe_real, "");
    assert!(matches!(manual_toggle(&g, false, Some(&game), OWN), Toggle::On(..)));
    // Never / Always written with the junction path still apply to the real path.
    let never = GameMode { never: vec![exe_link.clone()], ..g.clone() };
    assert_eq!(classify(&never, &exe_real), None);
    let always = GameMode { folders: vec![], always: vec![exe_link.clone()], ..GameMode::default() };
    assert_eq!(classify(&always, &exe_real), Some(GameReason::Always));
    // A sibling folder isn't matched through the link either.
    assert!(!in_folder_resolved(&folder, &base.join("Other.exe").to_string_lossy()));
    remove_junction(&base, &link);
}

/// Read-only: the elevation flag of our own process can be read (the game check uses the same call).
#[test]
#[cfg(windows)] // Linux has no elevation flag (`is_elevated` is always None there)
fn elevation_of_a_process_can_be_read() {
    assert!(win::is_elevated(std::process::id()).is_some());
    assert_eq!(win::is_elevated(0), None, "no such process");
}

#[test]
fn path_forms_without_links() {
    assert_eq!(path_forms(r"Z:\Nope\Not\There.exe"), vec![r"z:\nope\not\there.exe".to_string()], "missing paths: text only");
    assert!(same_path(r"Z:\Nope\X.exe", "z:/nope/x.EXE"));
    assert!(!same_path(r"Z:\Nope\X.exe", r"Z:\Nope\Y.exe"));
    assert!(path_forms("").is_empty());
}

/// Read-only Win32 check: listing windows and reading the foreground program work (no input sent).
#[test]
fn win32_lookup_reads_programs() {
    let apps = win::windowed_apps();
    for a in &apps {
        assert!(!a.path.is_empty() && a.path.ends_with(&a.name), "{a:?}");
    }
    if let Some(f) = win::foreground() {
        assert!(f.pid != 0 && !f.name.is_empty());
    }
    eprintln!("{} windowed programs, foreground: {:?}", apps.len(), win::foreground().map(|a| a.name));
}

/// Leak check (soak): starting and abandoning the real process waiter over and over (Game mode
/// toggled on/off) must end every waiter thread and close every process handle. The process
/// waited on is the test process itself, which never exits, so only `still_wanted() == false`
/// can end a wait.
#[test]
#[cfg(windows)] // counts Win32 process handles
fn process_waiter_start_stop_does_not_leak_threads_or_handles() {
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
    let handles = || unsafe {
        let mut n = 0u32;
        GetProcessHandleCount(GetCurrentProcess(), &mut n).unwrap();
        n
    };
    const N: usize = 40;
    let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    let pid = std::process::id();
    // Every waiter's "still wanted?" callback holds a clone until its thread ends.
    let alive = Arc::new(());
    let running = || Arc::strong_count(&alive) - 1;
    let before = handles();
    for _ in 0..N {
        let wanted = Arc::new(AtomicBool::new(true));
        let (w, held) = (wanted.clone(), alive.clone());
        win::wait_exit(pid, &exe, Box::new(move || { let _keep = &held; w.load(Ordering::SeqCst) }), Box::new(|| panic!("done must not run: the process is alive")));
        std::thread::sleep(std::time::Duration::from_millis(20));
        wanted.store(false, Ordering::SeqCst); // Game mode turned off by hand
    }
    // every waiter notices within its 1 s poll
    let t0 = std::time::Instant::now();
    while running() > 0 && t0.elapsed() < std::time::Duration::from_secs(5) {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let after = handles();
    eprintln!("waiters still running: {}/{N}, handles {before} -> {after}", running());
    assert_eq!(running(), 0, "waiter threads still running");
    // Other tests run in parallel and open handles of their own, so allow some noise. A real
    // leak here costs at least one handle per waiter (N = 40), far above this bound.
    assert!(after < before + (N as u32) / 2, "process handles leaked: {before} -> {after}");
}
