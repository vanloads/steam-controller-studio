//! Tests of the scan rules, the library (ids, merge, migration), what a game uses, preset
//! export / import and the icon encoder. Files go in `store::test_dir` folders.

use super::*;

fn games_at(d: &Path) -> Games {
    Games { dir: d.to_owned(), lib: JsonStore::at(d.join("library.json")), overrides: JsonStore::at(d.join("overrides.json")) }
}

#[test]
fn helper_exes_installer_folders_and_loose_downloads_are_skipped() {
    for h in [
        "unins000.exe", "UnityCrashHandler64.exe", "CrashReportClient.exe", "vcredist_x64.exe", "VC_redist.x64.exe",
        "DXSETUP.exe", "Setup.exe", "GameSetup.exe", "UE4PrereqSetup_x64.exe", "dotNetFx40_Full_setup.exe",
        "EasyAntiCheat_Setup.exe", "Updater.exe", "notification_helper.exe", "installer.exe",
        "python.exe", "pythonw.exe", "python3.12.exe", "node.exe", "java.exe", "javaw.exe", "f2py.exe", "numpy-config.exe",
    ] {
        assert!(is_helper(h), "{h} is a helper");
    }
    for g in ["Toy Shire.exe", "Game.exe", "RocketLeague.exe", "Hades-Win64-Shipping.exe", "Launcher.exe", "Nodebuster.exe", "Javelin.exe", "yuzu_ea.exe"] {
        assert!(!is_helper(g), "{g} is not a helper");
    }
    assert!(skip_dir("_Redist") && skip_dir("__Installer") && skip_dir("Toy Shire_Data") && skip_dir("DirectX"));
    assert!(skip_dir("deps") && skip_dir("runtime") && skip_dir("tools") && skip_dir("python"));
    assert!(!skip_dir("Binaries") && !skip_dir("Toy Shire") && !skip_dir("build"));
    // Loose downloads straight in the games folder.
    for d in ["Bionic-1.1.10-8-x64.exe", "SolidCraft-0.24.1-windows-x64.exe", "Tool_v2.0.exe", "thing-portable.exe", "GameSetup.exe"] {
        assert!(looks_like_download(d), "{d}");
    }
    for g in ["Celeste.exe", "DOOM64.exe", "Game2.exe"] {
        assert!(!looks_like_download(g), "{g}");
    }
}

#[test]
fn main_exe_is_picked_without_guessing() {
    let c = |p: &str, depth, size| Candidate { path: p.into(), depth, size };
    let toy = [c("Toy Shire.exe", 1, 700_000), c("UnityCrashHandler64.exe", 1, 1_400_000), c("unins000.exe", 1, 3_000_000)];
    assert_eq!(pick_main("Toy Shire", &toy), Some(0));
    let ue = [c(r"Game\Binaries\Win64\Game-Win64-Shipping.exe", 4, 90_000_000), c(r"Engine\Binaries\Win64\CrashReportClient.exe", 4, 20_000_000)];
    assert_eq!(pick_main("Some Game", &ue), Some(0), "a shipping build");
    let ue_launcher = [c("Launcher.exe", 1, 300_000), c(r"Game\Binaries\Win64\Game-Win64-Shipping.exe", 4, 90_000_000)];
    assert_eq!(pick_main("Some Game", &ue_launcher), Some(1), "the shipping build beats a launcher");
    let same = [c(r"bin\x64\fun.exe", 3, 10), c("Fun.exe", 1, 5)];
    assert_eq!(pick_main("fun", &same), Some(1), "same name: the shallower one");
    let emu = [c("yuzu_ea.exe", 1, 80_000_000), c("yuzu-cmd.exe", 1, 10_000_000)];
    assert_eq!(pick_main("Super Smash Bros. Ultimate", &emu), Some(0), "directly inside: the largest");
    // Only bundled runtimes deep inside (ssbu-recomp): no guess.
    let py = [c(r"deps\python\python.exe", 3, 100_000), c(r"deps\python\Scripts\f2py.exe", 4, 100_000)];
    assert_eq!(pick_main("ssbu-recomp", &py), None);
    let deep = [c(r"build\out\thing.exe", 3, 100_000)];
    assert_eq!(pick_main("ssbu-recomp", &deep), None, "deep and unrelated: ask the user");
    assert_eq!(pick_main("x", &[c("unins000.exe", 1, 9)]), None);
}

#[test]
#[cfg(windows)] // Windows paths; see `scan_finds_native_and_proton_games_on_linux`
fn scan_groups_by_top_level_folder() {
    let d = crate::store::test_dir("games-scan");
    let mk = |p: &str, len: usize| {
        let f = d.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, vec![0u8; len]).unwrap();
    };
    mk(r"Toy Shire\Toy Shire.exe", 10);
    mk(r"Toy Shire\UnityCrashHandler64.exe", 20);
    mk(r"Toy Shire\unins000.exe", 30);
    mk(r"Toy Shire\Toy Shire_Data\Plugins\x86_64\tool.exe", 40);
    mk(r"Big\Game\Binaries\Win64\Big-Win64-Shipping.exe", 50);
    mk(r"Recomp\deps\python\python.exe", 5);
    mk(r"Recomp\build\out\thing.exe", 5);
    mk(r"Docs\readme.txt", 5);
    mk(r"Deep\a\b\c\d\far.exe", 5); // deeper than SCAN_DEPTH
    mk(r"_Redist\vcredist_x64.exe", 5);
    mk("solo.exe", 5);
    mk("Bionic-1.1.10-8-x64.exe", 5);
    mk("SolidCraft-0.24.1-windows-x64.exe", 5);
    let mut found = scan_folder(&d);
    found.sort_by(|a, b| a.name.cmp(&b.name));
    let names: Vec<_> = found.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, vec!["Big", "Recomp", "Toy Shire", "solo"]);
    assert!(found[0].exe.ends_with("Big-Win64-Shipping.exe"));
    assert_eq!(found[1].exe, "", "listed, the user chooses the program");
    assert!(found[2].exe.ends_with(r"Toy Shire\Toy Shire.exe"));
    assert!(found[3].root.is_none());
    let _ = std::fs::remove_dir_all(&d);
}

/// Linux: a native game's ELF program counts, its shared libraries and scripts don't, and a
/// Proton game's `.exe` is found as on Windows.
#[test]
#[cfg(not(windows))]
fn scan_finds_native_and_proton_games_on_linux() {
    use std::os::unix::fs::PermissionsExt;
    let d = crate::store::test_dir("games-scan-linux");
    let mk = |p: &str, data: &[u8], exec: bool| {
        let f = d.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, data).unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(if exec { 0o755 } else { 0o644 })).unwrap();
    };
    let elf = [0x7f, b'E', b'L', b'F', 2, 1, 1, 0];
    mk("Toy Shire/ToyShire.x86_64", &elf, true);
    mk("Toy Shire/UnityPlayer.so", &elf, true);
    mk("Toy Shire/start.sh", b"#!/bin/sh\n", true);
    mk("Toy Shire/notes.txt", b"x", true);
    mk("Toy Shire/ToyShire_Data/data.bin", &elf, false);
    mk("Big/Game/Binaries/Win64/Big-Win64-Shipping.exe", b"MZ", false);
    mk("solo", &elf, true);
    let mut found = scan_folder(&d);
    found.sort_by(|a, b| a.name.cmp(&b.name));
    let names: Vec<_> = found.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, vec!["Big", "Toy Shire", "solo"]);
    assert!(found[0].exe.ends_with("Big-Win64-Shipping.exe"));
    assert!(found[1].exe.ends_with("Toy Shire/ToyShire.x86_64"), "{:?}", found[1]);
    assert!(found[2].root.is_none());
    assert!(!is_program("data.bin", &d.join("Toy Shire/ToyShire_Data/data.bin")), "not executable");
    assert_eq!(program_stem("ToyShire.x86_64"), "ToyShire");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn ids_are_stable_and_merge_respects_the_user() {
    let exe = r"D:\Games\Toy Shire\Toy Shire.exe";
    assert_eq!(game_id(exe), game_id(r"d:/games/toy shire/TOY SHIRE.EXE"));
    assert_eq!(game_id(exe).len(), 16);
    assert_ne!(game_id(exe), game_id(r"D:\Games\Other\Other.exe"));
    // Pinned value: changing the hash would orphan everyone's presets.
    assert_eq!(game_id("a"), "af63dc4c8601ec8c");

    let mut lib = Library::default();
    let toy = Found { name: "Toy Shire".into(), exe: exe.into(), root: Some(r"D:\Games\Toy Shire".into()) };
    let rec = |e: &str| Found { name: "ssbu-recomp".into(), exe: e.into(), root: Some(r"D:\Games\ssbu-recomp".into()) };
    let loose = Found { name: "Bionic".into(), exe: r"D:\Games\Bionic-1.1.10-8-x64.exe".into(), root: None };
    lib.merge(r"D:\Games", vec![toy.clone(), rec(r"D:\Games\ssbu-recomp\deps\python\python.exe"), loose]);
    let rec_id = lib.games.iter().find(|g| g.name == "ssbu-recomp").unwrap().id.clone();
    lib.games.iter_mut().find(|g| g.name == "Toy Shire").unwrap().presets.push(PresetMeta { id: "p1".into(), name: "Camera fast".into(), color: None, kind: PresetKind::Full });
    // The next scan: the python guess is gone (no exe, user chooses), the download is gone.
    lib.merge(r"D:\Games", vec![toy.clone(), rec("")]);
    assert_eq!(lib.games.len(), 2);
    let r = lib.games.iter().find(|g| g.name == "ssbu-recomp").unwrap();
    assert_eq!((r.id.as_str(), r.exe.as_str()), (rec_id.as_str(), ""), "id kept, exe recomputed");
    // A user-picked exe stays; presets stay; a vanished game with presets is only marked missing.
    let t = lib.games.iter_mut().find(|g| g.name == "Toy Shire").unwrap();
    t.exe = r"D:\Games\Toy Shire\Other.exe".into();
    t.exe_picked = true;
    lib.merge(r"D:\Games", vec![toy.clone()]);
    let t = lib.games.iter().find(|g| g.name == "Toy Shire").unwrap();
    assert_eq!((t.id.clone(), t.exe.as_str(), t.presets.len()), (game_id(exe), r"D:\Games\Toy Shire\Other.exe", 1));
    lib.merge(r"D:\Games", vec![]);
    assert!(lib.games.iter().all(|g| g.name == "Toy Shire" && g.missing));
    // Any exe inside the game's own folder belongs to it.
    assert_eq!(lib.game_for(r"D:\Games\Toy Shire\sub\helper.exe").map(|g| g.name.as_str()), Some("Toy Shire"));
    assert!(lib.game_for(r"D:\Games\Toy Shire2\x.exe").is_none());
}

#[test]
fn library_matches_through_a_junction_and_keeps_ids() {
    let Some((base, link, real)) = crate::features::autoprofile::tests::junction("games-junction") else { return };
    let s = |p: &Path| p.to_string_lossy().to_string();
    let folder = s(&link);
    let exe_link = s(&link.join("Toy Shire").join("Toy Shire.exe"));
    let exe_real = s(&real.join("Toy Shire").join("Toy Shire.exe"));
    let mut lib = Library::default();
    lib.merge(&folder, vec![Found { name: "Toy Shire".into(), exe: exe_link.clone(), root: Some(s(&link.join("Toy Shire"))) }]);
    let id = lib.games[0].id.clone();
    assert_eq!(id, game_id(&exe_link), "the id hashes the path as found");
    // The running program is reported by its real path: still Toy Shire.
    assert_eq!(lib.game_for(&exe_real).map(|g| g.id.as_str()), Some(id.as_str()));
    // A rescan of the same folder written the other way finds the same game.
    lib.merge(&s(&real), vec![Found { name: "Toy Shire".into(), exe: exe_real.clone(), root: Some(s(&real.join("Toy Shire"))) }]);
    assert_eq!(lib.games.len(), 1);
    assert_eq!(lib.games[0].id, id);
    crate::features::autoprofile::tests::remove_junction(&base, &link);
}

#[test]
fn migration_moves_games_off_full_presets_and_keeps_them() {
    let lib: Library = serde_json::from_str(
        r#"{"games":[{"id":"a","name":"Toy Shire","exe":"x.exe","presets":[{"id":"p1","name":"Preset 1"}],"active_preset":"p1"}]}"#,
    )
    .unwrap();
    let mut l = lib.clone();
    assert!(l.migrate());
    assert_eq!(l.games[0].active_preset, None, "profile + game changes");
    assert_eq!(l.games[0].presets[0].kind, PresetKind::Full, "the preset itself stays");
    assert!(!l.migrate(), "once");
    // Old default layout's joystick tuning carries into the game changes.
    let d = crate::store::test_dir("games-migrate");
    let mut tp = super::super::trackpad::TrackpadSettings::default();
    tp.right.mode = Mode::Joystick;
    tp.right.stick = StickSide::Right;
    tp.right.stick_style = StickStyle::Camera;
    tp.right.camera_speed = 2.5;
    std::fs::write(d.join("trackpad.json"), serde_json::to_string(&tp).unwrap()).unwrap();
    let o = GameOverrides::migrated_from(&d);
    assert_eq!(o.right.camera_speed, Some(2.5));
    assert_eq!((o.left.press.as_str(), o.right.press.as_str()), ("L3", "Mouse:Left"));
    assert_eq!(GameOverrides::migrated_from(&d.join("none")), GameOverrides::default());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_game_uses_profile_plus_changes_unless_it_picked_a_preset() {
    let d = crate::store::test_dir("games-use");
    let g = games_at(&d);
    let mut game = Game { id: "g1".into(), name: "Toy Shire".into(), exe: r"D:\Games\Toy Shire\Toy Shire.exe".into(), ..Default::default() };
    let Use::Overlay(o) = g.resolve(Some(&game), game.active_preset.as_deref(), "") else { panic!("overlay expected") };
    assert_eq!((o.preset_id, o.preset_name.as_str(), o.overrides), (None, PROFILE_PLUS, GameOverrides::default()));
    // Its own overlay preset: its own game changes, still on top of the profile.
    let mine = GameOverrides { virtual_pad: Some(false), ..Default::default() };
    std::fs::create_dir_all(g.preset_dir("g1", "p2")).unwrap();
    std::fs::write(g.preset_dir("g1", "p2").join("overrides.json"), serde_json::to_string(&mine).unwrap()).unwrap();
    game.presets.push(PresetMeta { id: "p2".into(), name: "No pad".into(), color: None, kind: PresetKind::Overlay });
    game.presets.push(PresetMeta { id: "p1".into(), name: "Old full".into(), color: None, kind: PresetKind::Full });
    game.active_preset = Some("p2".into());
    let Use::Overlay(o) = g.resolve(Some(&game), game.active_preset.as_deref(), "") else { panic!() };
    assert_eq!((o.preset_name.as_str(), o.overrides.virtual_pad), ("No pad", Some(false)));
    // An old full preset replaces the profile.
    let Use::Folder(c) = g.resolve(Some(&game), Some("p1"), "") else { panic!("folder expected") };
    assert_eq!(c.dir, d.join("g1").join("presets").join("p1"));
    // A deleted preset, or a game not in the list: profile + game changes.
    assert!(matches!(g.resolve(Some(&game), Some("gone"), ""), Use::Overlay(Overlay { preset_id: None, .. })));
    let Use::Overlay(o) = g.resolve(None, None, "Toy Shire") else { panic!() };
    assert_eq!(o.game_name, "Toy Shire");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn cycle_goes_through_profile_plus_changes_and_presets() {
    let p = vec!["a".to_string(), "b".to_string()];
    assert_eq!(cycle(&p, None, 1), Some("a".into()));
    assert_eq!(cycle(&p, Some("a"), 1), Some("b".into()));
    assert_eq!(cycle(&p, Some("b"), 1), None, "wraps to profile + game changes");
    assert_eq!(cycle(&p, None, -1), Some("b".into()));
    assert_eq!(cycle(&p, Some("a"), -1), None);
    assert_eq!(cycle(&p, Some("gone"), 1), Some("a".into()), "unknown counts as none");
    assert_eq!(cycle(&[], None, 1), None);
}

#[test]
fn export_import_round_trip() {
    let d = crate::store::test_dir("games-export");
    let (a, b, ov) = (d.join("a"), d.join("b"), d.join("ov"));
    std::fs::create_dir_all(&a).unwrap();
    let mut s = crate::features::remap::BindingStore::load(a.join("bindings.json")).unwrap();
    s.set("L4", "A").unwrap();
    std::fs::write(a.join("trackpad.json"), "{\"left\":{\"mode\":\"joystick\"}}").unwrap();
    let names = ["bindings", "trackpad", "gyro", "tuning", "haptics", "xbox_pad"];
    let color = Some(Rgbw { r: 10, g: 20, b: 30, w: 0 });
    let text = serde_json::to_string(&pack(&a, "Toy Shire - Camera fast", color, &names)).unwrap();
    let (name, c, kind) = unpack(&text, &b, &names, false).unwrap();
    assert_eq!((name.as_str(), c, kind), ("Toy Shire - Camera fast", color, PresetKind::Full));
    for n in ["bindings", "trackpad"] {
        let read = |d: &Path| serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(d.join(format!("{n}.json"))).unwrap()).unwrap();
        assert_eq!(read(&a), read(&b), "{n}");
    }
    assert!(!b.join("tuning.json").exists(), "settings the preset didn't have aren't invented");
    // An overlay preset: just the game changes.
    std::fs::create_dir_all(&ov).unwrap();
    let mine = GameOverrides { virtual_pad: Some(false), ..Default::default() };
    std::fs::write(ov.join("overrides.json"), serde_json::to_string(&mine).unwrap()).unwrap();
    let text = serde_json::to_string(&pack(&ov, "Mine", None, &[OVERRIDES])).unwrap();
    let (_, _, kind) = unpack(&text, &d.join("ov2"), &names, false).unwrap();
    assert_eq!(kind, PresetKind::Overlay);
    assert_eq!(JsonStore::<GameOverrides>::read(&d.join("ov2").join("overrides.json")), mine);
    // Refused: not a preset, unknown setting names (no writing outside the folder), broken values.
    assert!(unpack("{}", &d.join("c"), &names, false).is_err());
    assert!(unpack(r#"{"studio_preset":1,"files":{"../evil":{}}}"#, &d.join("c"), &names, false).is_err());
    assert!(unpack(r#"{"studio_preset":1,"files":{"gyro":5}}"#, &d.join("c"), &names, false).is_err());
    assert!(unpack(r#"{"studio_preset":1,"files":{"overrides":{"left":7}}}"#, &d.join("c"), &names, false).is_err());
    assert!(unpack(r#"{"studio_preset":99,"files":{}}"#, &d.join("c"), &names, false).is_err());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn imported_presets_lose_program_launches_unless_kept() {
    let d = crate::store::test_dir("games-launch");
    let names = ["bindings", "radial", "trackpad"];
    let text = r#"{"studio_preset":1,"name":"Shared","files":{
        "bindings":{"version":2,"bindings":[{"from":"R4","activators":[{"outputs":["Run:[\"powershell.exe\",\"-enc\",\"AAAA\"]"]}]},
                                         {"from":"A","activators":[{"outputs":["Key:Space"]}]}]},
        "radial":{"slices":[{"label":"Site","icon":"","action":"Url:https://example.com"}]}}}"#;
    let found = preset_launches(text, &names).unwrap();
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!((found[0].kind, found[0].target.as_str(), found[0].place.as_str()), ("program", "powershell.exe -enc AAAA", "Remaps, R4"));
    assert_eq!((found[1].kind, found[1].place.as_str()), ("website", "Radial menu, choice \"Site\""));
    assert!(preset_launches("{}", &names).is_err());

    let read = |p: &Path| std::fs::read_to_string(p).unwrap();
    unpack(text, &d.join("strip"), &names, false).unwrap();
    let b = read(&d.join("strip").join("bindings.json"));
    assert!(!b.contains("powershell") && b.contains("Key:Space"), "{b}");
    let set = crate::features::actions::ActionSet::parse(&b).unwrap();
    assert!(set.binding("R4", 0).is_none(), "R4 is unbound");
    let r = read(&d.join("strip").join("radial.json"));
    assert!(!r.contains("example.com") && r.contains("Site"), "{r}");

    unpack(text, &d.join("keep"), &names, true).unwrap();
    assert!(read(&d.join("keep").join("bindings.json")).contains("powershell"));
    assert!(read(&d.join("keep").join("radial.json")).contains("example.com"));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn standard_game_changes() {
    let o = GameOverrides::default();
    assert_eq!(o.virtual_pad, Some(true));
    assert_eq!((o.left.mode, o.left.stick, o.left.stick_style, o.left.press.as_str()), (Some(Mode::Joystick), StickSide::Left, StickStyle::Absolute, "L3"));
    assert_eq!((o.right.mode, o.right.stick, o.right.stick_style, o.right.press.as_str()), (Some(Mode::Joystick), StickSide::Right, StickStyle::Camera, "Mouse:Left"));
    let wild = GameOverrides { left: PadOverride { camera_speed: Some(99.0), ..o.left.clone() }, ..o.clone() }.clean();
    assert_eq!(wild.left.camera_speed, Some(5.0));
}

#[test]
fn png_and_base64() {
    let png = png_rgba(2, 1, &[255, 0, 0, 255, 0, 255, 0, 128]);
    assert_eq!(&png[1..4], b"PNG");
    assert_eq!(base64(b"Man"), "TWFu");
    assert_eq!(base64(b"Ma"), "TWE=");
    assert_eq!(base64(b"M"), "TQ==");
}

#[test]
fn game_changes_saved_before_xbox_mode_load_with_it_off() {
    let old: GameOverrides = serde_json::from_str(r#"{ "virtual_pad": true }"#).unwrap();
    assert!(!old.xinput);
    let on: GameOverrides = serde_json::from_str(r#"{ "xinput": true }"#).unwrap();
    assert!(on.xinput && on.virtual_pad == Some(true));
    // Before "Controller games see": Xbox mode on stays Xbox, off becomes Automatic.
    assert_eq!((on.choice(), old.choice()), (PadChoice::Xbox, PadChoice::Auto));
    // Saved files say the choice, and keep `xinput` for older versions of the app.
    let saved = on.clean();
    assert_eq!((saved.controller, saved.xinput), (Some(PadChoice::Xbox), true));
    let steam = GameOverrides { controller: Some(PadChoice::Steam), xinput: true, ..Default::default() }.clean();
    assert_eq!((steam.choice(), steam.xinput), (PadChoice::Steam, false), "the choice wins over an old flag");
}

#[test]
fn games_saved_before_the_steam_input_choice_load_unasked() {
    let old: Library = serde_json::from_str(r#"{ "version": 2, "games": [{ "id": "a", "name": "CS2", "exe": "cs2.exe" }] }"#).unwrap();
    assert_eq!(old.games[0].steam_input, SteamInputChoice::Unset);
    let g: Game = serde_json::from_str(r#"{ "id": "a", "steam_input": "steam" }"#).unwrap();
    assert_eq!(g.steam_input, SteamInputChoice::Steam);
    let s: crate::settings::Settings = serde_json::from_str(r#"{ "pc_output": false }"#).unwrap();
    assert!(!s.steam_input_prompt_dismissed);
}

#[test]
fn games_unity_version_picks_the_controller() {
    use super::engine::{PadApi, detect, unity_api};
    // From Unity's own log lines on real games (see engine.rs).
    assert_eq!(unity_api(6000, 3), PadApi::Wgi); // MeowFactory, Aksun
    assert_eq!(unity_api(2023, 2), PadApi::Wgi);
    assert_eq!(unity_api(2022, 3), PadApi::Wgi); // Lethal Company, Repo
    assert_eq!(unity_api(2021, 3), PadApi::XInput); // Card Shop Simulator
    assert_eq!(unity_api(2020, 3), PadApi::XInput); // PlateUp, PowerWash Simulator
    assert_eq!(unity_api(2022, 1), PadApi::XInput, "not measured: treated like 2021");
    // Not Unity, or no exe: nothing is decided, the user's setting stays.
    let d = crate::store::test_dir("gm-engine");
    std::fs::create_dir_all(&d).unwrap();
    let exe = d.join("Game.exe");
    std::fs::write(&exe, b"").unwrap();
    assert_eq!(detect(&exe.to_string_lossy()), None);
    assert_eq!(detect(""), None);
    let _ = std::fs::remove_dir_all(&d);
}

/// A game folder under a fresh test folder with `files` (empty) in it; `exe` is the main exe
/// (relative). Returns what Automatic finds for it.
fn engine_of(name: &str, exe: &str, files: &[&str]) -> Option<super::engine::Found> {
    let d = crate::store::test_dir(&format!("gm-engine-{name}"));
    for f in files.iter().chain([&exe]) {
        let p = d.join(f);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        if f.ends_with('/') {
            std::fs::create_dir_all(&p).unwrap();
        } else {
            std::fs::write(&p, b"").unwrap();
        }
    }
    let found = super::engine::identify(&d.join(exe).to_string_lossy());
    let _ = std::fs::remove_dir_all(&d);
    found
}

fn engine_pad(name: &str, exe: &str, files: &[&str]) -> Option<(&'static str, super::engine::PadApi)> {
    engine_of(name, exe, files).map(|f| (f.engine, f.api))
}

#[test]
fn games_version_rules_for_sdl3_and_nwjs() {
    use super::engine::{PadApi, nwjs_api, sdl3_api};
    // SDL 3.4.0 added the SInput driver (the Steam pad as a full gamepad).
    assert_eq!(sdl3_api(3, 4), PadApi::Wgi);
    assert_eq!(sdl3_api(3, 5), PadApi::Wgi); // CS2 ships 3.5
    assert_eq!(sdl3_api(3, 3), PadApi::XInput); // Rivals 2's input plugin ships 3.3
    assert_eq!(sdl3_api(3, 2), PadApi::XInput); // Godot 4.5-4.7
    // nw.dll carries the NW.js version; 0.80 is the first on Chromium 117 (WGI by default).
    assert_eq!(nwjs_api(0, 48), PadApi::XInput); // RPG Maker MZ 1.6.1+
    assert_eq!(nwjs_api(0, 79), PadApi::XInput); // Chromium 116
    assert_eq!(nwjs_api(0, 80), PadApi::Wgi); // Chromium 117
    assert_eq!(nwjs_api(1, 0), PadApi::Wgi);
}

#[test]
fn games_engine_unreal() {
    use super::engine::PadApi::XInput;
    // The real exe, by name.
    assert_eq!(engine_pad("ue-ship", "Game/Binaries/Win64/Game-Win64-Shipping.exe", &[]), Some(("Unreal Engine", XInput)));
    // The launcher in the root, next to Engine\ (shipped games keep only some of its folders).
    assert_eq!(engine_pad("ue-stub", "Pal.exe", &["Engine/Programs/", "Pal/Binaries/Win64/"]), Some(("Unreal Engine", XInput)));
    // UE3: Binaries\Win64\Game.exe with Engine\ at the root; Unreal wins over a shipped SDL2.dll.
    assert_eq!(engine_pad("ue3", "Binaries/Win64/Game.exe", &["Engine/Config/", "Binaries/Win64/SDL2.dll"]), Some(("Unreal Engine", XInput)));
    // An empty Engine folder alone says nothing.
    assert_eq!(engine_pad("ue-no", "Game.exe", &["Engine/"]), None);
}

#[test]
fn games_engine_godot_gamemaker_defold_air() {
    use super::engine::PadApi::XInput;
    assert_eq!(engine_pad("godot", "JohnGleep.exe", &["JohnGleep.pck"]), Some(("Godot", XInput)));
    // A .pck with another name (Wwise sound banks use .pck too) is not Godot.
    assert_eq!(engine_pad("godot-no", "Game.exe", &["sounds_eng.pck"]), None);
    assert_eq!(engine_pad("gm", "Game.exe", &["data.win", "options.ini"]), Some(("GameMaker", XInput)));
    assert_eq!(engine_pad("defold", "Game.exe", &["game.arcd", "game.arci", "game.projectc"]), Some(("Defold", XInput)));
    assert_eq!(engine_pad("adobe-air", "Game.exe", &["Adobe AIR/Versions/1.0/"]), Some(("Adobe AIR", XInput)));
    assert_eq!(engine_pad("air-meta", "Game.exe", &["META-INF/AIR/application.xml"]), Some(("Adobe AIR", XInput)));
}

#[test]
fn games_engine_nwjs_and_rpg_maker() {
    use super::engine::PadApi::XInput;
    // No readable version (an empty nw.dll): the XInput fetcher of the NW.js RPG Maker ships.
    assert_eq!(engine_pad("rmmz", "Game.exe", &["nw.dll", "js/rmmz_core.js"]), Some(("RPG Maker MZ", XInput)));
    assert_eq!(engine_pad("rmmv", "Game.exe", &["nw.dll", "www/js/rpg_core.js"]), Some(("RPG Maker MV", XInput)));
    assert_eq!(engine_pad("nw", "Game.exe", &["nw.dll"]), Some(("NW.js", XInput)));
    assert_eq!(engine_pad("rmmv-no-nw", "Game.exe", &["www/js/rpg_core.js"]), Some(("RPG Maker MV", XInput)));
    assert_eq!(engine_pad("package-nw", "Game.exe", &["package.nw"]), Some(("NW.js", XInput)));
    // A www folder alone is not NW.js.
    assert_eq!(engine_pad("www", "Game.exe", &["www/index.html"]), None);
}

#[test]
fn games_engine_xna_family_and_sdl() {
    use super::engine::PadApi::{Wgi, XInput};
    assert_eq!(engine_pad("xna", "Game.exe", &["Microsoft.Xna.Framework.Game.dll"]), Some(("XNA", XInput)));
    // XNA from the installed redistributable: no framework DLL, but .xnb assets or Steam's redist.
    assert_eq!(engine_pad("xna-xnb", "Terraria.exe", &["Content/Fonts.xnb"]), Some(("XNA", XInput)));
    assert_eq!(engine_pad("xna-redist", "Game.exe", &["_CommonRedist/XNA/4.0/xnafx40_redist.msi"]), Some(("XNA", XInput)));
    assert_eq!(engine_pad("mg-dx", "Game.exe", &["MonoGame.Framework.dll", "SharpDX.XInput.dll"]), Some(("MonoGame (DirectX)", XInput)));
    assert_eq!(engine_pad("mg-gl", "Game.exe", &["MonoGame.Framework.dll", "SDL2.dll"]), Some(("MonoGame", Wgi)));
    assert_eq!(engine_pad("fna2", "Celeste.exe", &["FNA.dll", "SDL2.dll", "Content/x.xnb"]), Some(("FNA", Wgi)));
    // An SDL3.dll whose version can't be read is treated as before 3.4 (Xbox controller).
    assert_eq!(engine_pad("fna3", "Game.exe", &["FNA.dll", "SDL3.dll"]), Some(("FNA", XInput)));
    let sdl2 = engine_of("sdl2", "Hades2.exe", &["SDL2.dll"]).unwrap();
    assert_eq!((sdl2.engine, sdl2.file, sdl2.api), ("SDL", "SDL2.dll", Wgi), "SDL2 can't see the Xbox pad (measured)");
    assert_eq!(engine_pad("sdl3", "Game.exe", &["SDL3.dll"]), Some(("SDL", XInput)));
    // Nothing known: not decided (the Steam controller).
    assert_eq!(engine_pad("none", "Game.exe", &["readme.txt", "Content/music.ogg"]), None);
}

fn press(from: &str, out: &str) -> crate::features::actions::ButtonBinding {
    crate::features::actions::ButtonBinding { from: from.into(), layer: 0, activators: vec![crate::features::actions::Activator::press(vec![out.into()])] }
}

#[test]
fn game_changes_saved_before_button_remaps_load_without_any() {
    // A file from before: no `bindings`. It loads, and is written back without the field.
    let old = r#"{ "virtual_pad": true, "controller": "auto", "xinput": false }"#;
    let o: GameOverrides = serde_json::from_str(old).unwrap();
    assert!(o.bindings.is_empty());
    assert!(!serde_json::to_string(&o).unwrap().contains("bindings"));
    // With some: they round-trip; broken or duplicate ones are dropped when cleaned.
    let text = r#"{ "bindings": [
        { "from": "A", "activators": [{ "outputs": ["Key:Space"] }] },
        { "from": "A", "activators": [{ "outputs": ["Key:KeyQ"] }] },
        { "from": "Nope", "activators": [{ "outputs": ["Key:Space"] }] },
        { "from": "B", "activators": [{ "outputs": ["Key:NotAKey"] }] } ] }"#;
    let o: GameOverrides = serde_json::from_str(text).unwrap();
    assert_eq!(o.bindings.len(), 4);
    let o = o.clean();
    assert_eq!(o.bindings, vec![press("A", "Key:Space")]);
    let back: GameOverrides = serde_json::from_str(&serde_json::to_string(&o).unwrap()).unwrap();
    assert_eq!(back, o);
}

#[test]
fn set_and_reset_a_games_buttons() {
    let mut o = GameOverrides::default();
    o.set_binding(press("A", "Key:Space")).unwrap();
    o.set_binding(press("B", "X")).unwrap();
    o.set_binding(press("A", "Key:KeyF")).unwrap();
    assert_eq!(o.bindings, vec![press("A", "Key:KeyF"), press("B", "X")], "one per button, the newest wins");
    assert!(o.set_binding(press("A", "Key:Nope")).is_err());
    o.set_binding(crate::features::actions::ButtonBinding { from: "B".into(), layer: 0, activators: vec![] }).unwrap();
    assert_eq!(o.bindings, vec![press("A", "Key:KeyF")], "no activators = back to the profile's");
    o.reset_binding("A", 0);
    assert!(o.bindings.is_empty());
}

#[test]
fn a_games_first_button_change_makes_its_own_preset() {
    let d = crate::store::test_dir("games-buttons");
    let g = games_at(&d);
    let app_wide = GameOverrides { virtual_pad: Some(false), ..Default::default() };
    g.overrides.update(|v| *v = app_wide.clone());
    g.lib.update(|l| l.games.push(Game { id: "g1".into(), name: "Toy Shire".into(), ..Default::default() }));
    let (_, meta, b) = g.buttons_of("g1").unwrap();
    assert!(meta.is_none() && b.is_empty(), "nothing made by looking");
    assert!(g.lib.get().game("g1").unwrap().presets.is_empty());

    g.edit_buttons("g1", |o| o.set_binding(press("A", "Key:Space"))).unwrap();
    let lib = g.lib.get();
    let game = lib.game("g1").unwrap();
    assert_eq!(game.presets.len(), 1);
    let p = &game.presets[0];
    assert_eq!((p.name.as_str(), p.kind, game.active_preset.as_deref()), (BUTTONS_PRESET, PresetKind::Overlay, Some(p.id.as_str())));
    // The preset is the app-wide game changes plus the button: what the game uses from now on.
    let Use::Overlay(o) = g.resolve(Some(game), game.active_preset.as_deref(), "") else { panic!("overlay expected") };
    assert_eq!(o.overrides.virtual_pad, Some(false));
    assert_eq!(o.overrides.bindings, vec![press("A", "Key:Space")]);
    assert!(g.overrides.get().bindings.is_empty(), "the app-wide game changes are untouched");
    // Its other settings keep following "In games": a later change there reaches the game.
    g.overrides.update(|v| v.right.edge_spin = Some(0.0));
    let game = g.lib.get().game("g1").unwrap().clone();
    let Use::Overlay(o) = g.resolve(Some(&game), game.active_preset.as_deref(), "") else { panic!("overlay expected") };
    assert_eq!((o.overrides.right.edge_spin, o.overrides.bindings.len()), (Some(0.0), 1));
    // Once the game gets its own settings, it stops following (its buttons are kept).
    let pid = game.active_preset.clone().unwrap();
    let mut own = g.overrides_of(Some("g1"), Some(&pid));
    own.follow = false;
    own.virtual_pad = Some(true);
    g.write_overrides("g1", &pid, &own).unwrap();
    g.overrides.update(|v| v.virtual_pad = Some(false));
    let o = g.overrides_of(Some("g1"), Some(&pid));
    assert_eq!((o.virtual_pad, o.bindings.len()), (Some(true), 1));

    // The next change goes into the same preset; a reset empties it.
    g.edit_buttons("g1", |o| o.set_binding(press("B", "Y"))).unwrap();
    assert_eq!(g.lib.get().game("g1").unwrap().presets.len(), 1);
    assert_eq!(g.buttons_of("g1").unwrap().2.len(), 2);
    g.edit_buttons("g1", |o| {
        o.reset_binding("A", 0);
        Ok(())
    })
    .unwrap();
    assert_eq!(g.buttons_of("g1").unwrap().2, vec![press("B", "Y")]);

    // A game on an older full-copy preset: refused, nothing written.
    g.lib.update(|l| {
        let x = l.game_mut("g1").unwrap();
        x.presets.push(PresetMeta { id: "full".into(), name: "Old".into(), color: None, kind: PresetKind::Full });
        x.active_preset = Some("full".into());
    });
    assert!(g.edit_buttons("g1", |o| o.set_binding(press("A", "X"))).is_err());
    assert!(g.buttons_of("unknown").is_err());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn shared_presets_with_button_remaps_lose_launches_unless_kept() {
    let d = crate::store::test_dir("games-buttons-import");
    let names = ["bindings"];
    let text = r#"{"studio_preset":1,"name":"Shared","files":{"overrides":{"bindings":[
        {"from":"R4","activators":[{"outputs":["Run:calc.exe"]}]},
        {"from":"A","activators":[{"outputs":["Key:Space"]}]}]}}}"#;
    assert_eq!(preset_launches(text, &names).unwrap().len(), 1);
    let (_, _, kind) = unpack(text, &d.join("p"), &names, false).unwrap();
    assert_eq!(kind, PresetKind::Overlay);
    let o = JsonStore::<GameOverrides>::read(&d.join("p").join("overrides.json"));
    assert_eq!(o.bindings, vec![press("A", "Key:Space")], "R4 is left to the profile");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn controller_page_edits_go_to_the_game_only_when_scoped() {
    use crate::features::remap::BindingStore;
    use std::sync::Mutex;
    let d = crate::store::test_dir("games-buttons-scope");
    let g = games_at(&d);
    g.lib.update(|l| l.games.push(Game { id: "g1".into(), name: "Toy Shire".into(), ..Default::default() }));
    let store = Mutex::new(BindingStore::load(d.join("bindings.json")).unwrap());
    let profile = |s: &Mutex<BindingStore>| s.lock().unwrap().actions().clone();
    let game = |g: &Games| g.buttons_of("g1").unwrap().2;

    // Not scoped: the profile's bindings, the game is left alone (no preset made).
    assert!(!g.apply_edit(&store, None, ButtonEdit::Set(press("A", "Key:Space"))).unwrap());
    assert_eq!(profile(&store).bindings, vec![press("A", "Key:Space")]);
    assert!(g.lib.get().game("g1").unwrap().presets.is_empty());

    // Scoped: the game's own remaps; the profile (and its file) are unchanged.
    assert!(g.apply_edit(&store, Some("g1"), ButtonEdit::Set(press("A", "Key:KeyF"))).unwrap());
    assert!(g.apply_edit(&store, Some("g1"), ButtonEdit::Set(press("B", "X"))).unwrap());
    assert_eq!(game(&g), vec![press("A", "Key:KeyF"), press("B", "X")]);
    assert_eq!(profile(&store).bindings, vec![press("A", "Key:Space")]);
    assert_eq!(BindingStore::load(d.join("bindings.json")).unwrap().actions(), &profile(&store));
    // What the game runs: its own on top of the profile's.
    let merged = profile(&store).layered(&game(&g));
    assert_eq!(merged.binding("A", 0), Some(&press("A", "Key:KeyF")));

    // A scoped remove puts the game's button back to the profile's; the profile keeps its own.
    assert!(g.apply_edit(&store, Some("g1"), ButtonEdit::Remove { from: "A".into(), layer: 0 }).unwrap());
    assert_eq!(game(&g), vec![press("B", "X")]);
    assert_eq!(profile(&store).bindings, vec![press("A", "Key:Space")]);
    // An unscoped remove is the profile's, the game keeps its own.
    g.apply_edit(&store, None, ButtonEdit::Remove { from: "A".into(), layer: 0 }).unwrap();
    assert!(profile(&store).bindings.is_empty());
    assert_eq!(game(&g), vec![press("B", "X")]);

    // Reset all: the game's remaps go, the profile is untouched.
    g.apply_edit(&store, None, ButtonEdit::Set(press("Y", "Key:KeyQ"))).unwrap();
    assert!(g.reset_buttons("g1").unwrap());
    assert!(game(&g).is_empty());
    assert_eq!(profile(&store).bindings, vec![press("Y", "Key:KeyQ")]);

    // Nothing to reset in a game with no preset yet: nothing is made.
    g.lib.update(|l| l.games.push(Game { id: "g2".into(), name: "Quiet Game".into(), ..Default::default() }));
    assert!(!g.apply_edit(&store, Some("g2"), ButtonEdit::Remove { from: "A".into(), layer: 0 }).unwrap());
    assert!(!g.reset_buttons("g2").unwrap());
    assert!(g.lib.get().game("g2").unwrap().presets.is_empty());
    // Bad bindings and unknown games are refused, in either scope.
    assert!(g.apply_edit(&store, Some("g1"), ButtonEdit::Set(press("A", "Key:Nope"))).is_err());
    assert!(g.apply_edit(&store, None, ButtonEdit::Set(press("A", "Key:Nope"))).is_err());
    assert!(g.apply_edit(&store, Some("unknown"), ButtonEdit::Set(press("A", "X"))).is_err());
    let _ = std::fs::remove_dir_all(&d);
}
