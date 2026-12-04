//! Tests of the scan rules, the library (ids, merge, migration), what a game uses, preset
//! export / import and the icon encoder. Files go in `store::test_dir` folders.

use super::*;

fn games_at(d: &Path) -> Games {
    Games { dir: d.to_owned(), lib: JsonStore::at(d.join("library.json")) }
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
    lib.games.iter_mut().find(|g| g.name == "Toy Shire").unwrap().presets.push(PresetMeta { id: "p1".into(), name: "Camera fast".into(), color: None });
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
fn cycle_goes_through_the_setup_and_presets() {
    let p = vec!["a".to_string(), "b".to_string()];
    assert_eq!(cycle(&p, None, 1), Some("a".into()));
    assert_eq!(cycle(&p, Some("a"), 1), Some("b".into()));
    assert_eq!(cycle(&p, Some("b"), 1), None, "wraps to the game's own setup");
    assert_eq!(cycle(&p, None, -1), Some("b".into()));
    assert_eq!(cycle(&p, Some("a"), -1), None);
    assert_eq!(cycle(&p, Some("gone"), 1), Some("a".into()), "unknown counts as none");
    assert_eq!(cycle(&[], None, 1), None);
}

#[test]
fn export_import_round_trip() {
    let d = crate::store::test_dir("games-export");
    let (a, b) = (d.join("a"), d.join("b"));
    std::fs::create_dir_all(&a).unwrap();
    let mut s = crate::features::remap::BindingStore::load(a.join("bindings.json")).unwrap();
    s.set("L4", "A").unwrap();
    std::fs::write(a.join("trackpad.json"), "{\"left\":{\"mode\":\"joystick\"}}").unwrap();
    let names = ["bindings", "trackpad", "gyro", "tuning", "haptics", "xbox_pad"];
    let color = Some(Rgbw { r: 10, g: 20, b: 30, w: 0 });
    let text = serde_json::to_string(&pack(&a, "Toy Shire - Camera fast", color, &names)).unwrap();
    let (name, c) = unpack(&text, &b, &names, false).unwrap();
    assert_eq!((name.as_str(), c), ("Toy Shire - Camera fast", color));
    for n in ["bindings", "trackpad"] {
        let read = |d: &Path| serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(d.join(format!("{n}.json"))).unwrap()).unwrap();
        assert_eq!(read(&a), read(&b), "{n}");
    }
    assert!(!b.join("tuning.json").exists(), "settings the preset didn't have aren't invented");
    // Refused: not a preset, unknown setting names (no writing outside the folder), broken values.
    assert!(unpack("{}", &d.join("c"), &names, false).is_err());
    assert!(unpack(r#"{"studio_preset":1,"files":{"../evil":{}}}"#, &d.join("c"), &names, false).is_err());
    assert!(unpack(r#"{"studio_preset":1,"files":{"gyro":5}}"#, &d.join("c"), &names, false).is_err());
    // A preset of the older layered kind (game changes over a profile) is refused, nothing written.
    let old = r#"{"studio_preset":1,"files":{"overrides":{"virtual_pad":true}}}"#;
    assert!(unpack(old, &d.join("c"), &names, false).unwrap_err().to_string().contains("older version"));
    assert!(!d.join("c").exists());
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
fn png_and_base64() {
    let png = png_rgba(2, 1, &[255, 0, 0, 255, 0, 255, 0, 128]);
    assert_eq!(&png[1..4], b"PNG");
    assert_eq!(base64(b"Man"), "TWFu");
    assert_eq!(base64(b"Ma"), "TWE=");
    assert_eq!(base64(b"M"), "TQ==");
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


// ---------- Game setups ----------

fn toy(g: &Games) -> Game {
    let game = Game { id: "g1".into(), name: "Toy Shire".into(), exe: r"D:\Games\Toy Shire\Toy Shire.exe".into(), ..Default::default() };
    g.lib.update(|l| l.games.push(game.clone()));
    game
}

#[test]
fn a_game_with_no_folder_uses_the_built_in_layout() {
    let d = crate::store::test_dir("games-builtin");
    let g = games_at(&d);
    let game = toy(&g);
    assert!(is_standard(&g.setup_dir("g1")), "no folder yet: the standard layout");
    let c = g.context_for(&game, None).unwrap();
    assert_eq!((c.dir.clone(), c.preset_id.clone(), c.preset_name.as_str()), (g.setup_dir("g1"), None, SETUP_NAME));
    assert!(g.lib.get().game("g1").unwrap().has_setup);
    // The folder holds the built-in layout, and nothing from any profile.
    let tp: crate::features::trackpad::TrackpadSettings = JsonStore::read(&c.dir.join("trackpad.json"));
    assert_eq!((tp.left.mode, tp.left.stick, tp.left.stick_style, tp.left.stick_press.as_str()), (Mode::Joystick, StickSide::Left, StickStyle::Absolute, "L3"));
    assert_eq!((tp.right.mode, tp.right.stick, tp.right.stick_style, tp.right.stick_press.as_str()), (Mode::Joystick, StickSide::Right, StickStyle::Camera, "Mouse:Left"));
    let pad: crate::features::pad::PadProfile = JsonStore::read(&c.dir.join("xbox_pad.json"));
    assert_eq!((pad.enabled, pad.controller), (Some(true), Some(PadChoice::Auto)));
    assert!(!c.dir.join("bindings.json").exists(), "no remaps: buttons are their own gamepad buttons");
    assert!(!c.dir.join("gyro.json").exists(), "gyro: its default (off)");
    assert!(!crate::features::gyro::GyroSettings::default().enabled);
    assert!(is_standard(&c.dir));
    assert_eq!(setup::controller_of(&c.dir), PadChoice::Auto);
    // A deleted preset falls back to the game's own setup too.
    assert_eq!(g.context_for(&game, Some("gone")).unwrap().dir, g.setup_dir("g1"));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_changed_setup_is_no_longer_standard_and_a_reset_brings_the_layout_back() {
    let d = crate::store::test_dir("games-reset");
    let g = games_at(&d);
    toy(&g);
    let dir = g.ensure_setup("g1").unwrap();
    // Saved again the way the features save (pretty, other order): still standard.
    let tp: crate::features::trackpad::TrackpadSettings = JsonStore::read(&dir.join("trackpad.json"));
    JsonStore::<crate::features::trackpad::TrackpadSettings>::at(dir.join("trackpad.json")).update(|v| *v = tp.clone());
    let mut empty = crate::features::remap::BindingStore::load(dir.join("bindings.json")).unwrap();
    empty.set("A", "B").unwrap();
    empty.remove_button("A", 0).unwrap();
    assert!(is_standard(&dir), "an empty bindings file counts as none");
    // A remap, a pad or a new setting file: its own setup now.
    empty.set("A", "Key:Space").unwrap();
    assert!(!is_standard(&dir));
    setup::write_builtin(&dir).unwrap();
    assert!(is_standard(&dir), "reset: the built-in layout again");
    assert!(!dir.join("bindings.json").exists());
    std::fs::write(dir.join("gyro.json"), r#"{"enabled":true}"#).unwrap();
    assert!(!is_standard(&dir));
    setup::write_builtin(&dir).unwrap();
    let mut tp2 = tp;
    tp2.right.camera_speed = 2.0;
    JsonStore::<crate::features::trackpad::TrackpadSettings>::at(dir.join("trackpad.json")).update(|v| *v = tp2.clone());
    assert!(!is_standard(&dir));
    setup::write_builtin(&dir).unwrap();
    assert!(is_standard(&dir) && !dir.join("gyro.json").exists());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn copying_a_profile_into_a_game_is_a_one_time_copy() {
    let d = crate::store::test_dir("games-copy");
    let g = games_at(&d);
    toy(&g);
    let prof = d.join("profiles").join("1");
    std::fs::create_dir_all(&prof).unwrap();
    let mut p = crate::features::remap::BindingStore::load(prof.join("bindings.json")).unwrap();
    p.set("L4", "X").unwrap();
    std::fs::write(prof.join("gyro.json"), r#"{"enabled":true}"#).unwrap();
    let names = ["bindings", "gyro", "trackpad", "xbox_pad"];
    let dir = g.setup_dir("g1");
    setup::copy_setup(&prof, &dir, &names, true).unwrap();
    assert_eq!(crate::features::remap::BindingStore::load(dir.join("bindings.json")).unwrap().all(), [("L4", "X")]);
    // The profile left the virtual controller to the old app-wide switch: the copy says it.
    let pad: crate::features::pad::PadProfile = JsonStore::read(&dir.join("xbox_pad.json"));
    assert_eq!((pad.enabled, pad.controller), (Some(true), Some(PadChoice::Auto)));
    // Later profile changes don't follow.
    p.set("R4", "A").unwrap();
    assert_eq!(crate::features::remap::BindingStore::load(dir.join("bindings.json")).unwrap().len(), 1);
    assert!(!is_standard(&dir));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn migration_moves_the_old_game_files_aside() {
    let d = crate::store::test_dir("games-migrate-old");
    let text = r#"{"version":2,"games":[{"id":"g1","name":"Toy Shire","exe":"x.exe","active_preset":"ov",
        "presets":[{"id":"ov","name":"This game's buttons","kind":"overlay"},{"id":"full","name":"Camera fast","kind":"full"}]}]}"#;
    std::fs::write(d.join("library.json"), text).unwrap();
    std::fs::write(d.join("overrides.json"), r#"{"virtual_pad":true}"#).unwrap();
    std::fs::write(d.join("radial.json"), r#"{"slices":[]}"#).unwrap();
    std::fs::create_dir_all(d.join("default")).unwrap();
    std::fs::write(d.join("default").join("trackpad.json"), "{}").unwrap();
    for p in ["ov", "full"] {
        std::fs::create_dir_all(d.join("g1").join("presets").join(p)).unwrap();
    }
    std::fs::write(d.join("g1").join("presets").join("ov").join("overrides.json"), r#"{"bindings":[]}"#).unwrap();
    std::fs::write(d.join("g1").join("presets").join("full").join("bindings.json"), "{}").unwrap();

    let mut lib: Library = JsonStore::read(&d.join("library.json"));
    assert!(setup::migrate_old(&d, &mut lib, text, "2026-12-04").unwrap());
    let old = d.join("old-2026-12-04");
    for f in ["overrides.json", "radial.json", "default/trackpad.json", "g1/presets/ov/overrides.json", "presets.json"] {
        assert!(old.join(f).exists(), "{f} kept in old-<date>");
    }
    for f in ["overrides.json", "radial.json", "default", "g1/presets/ov"] {
        assert!(!d.join(f).exists(), "{f} no longer in use");
    }
    let game = lib.game("g1").unwrap();
    assert_eq!(game.presets.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["full"], "full presets stay");
    assert!(d.join("g1").join("presets").join("full").join("bindings.json").exists());
    assert_eq!(game.active_preset, None, "it used a removed one: back to its own setup");
    assert_eq!(lib.version, LIBRARY_VERSION);
    // Once only.
    assert!(!setup::migrate_old(&d, &mut lib, text, "2026-12-05").unwrap());
    assert!(!d.join("old-2026-12-05").exists());
    // A fresh install: nothing to move, no old-<date> folder.
    let fresh = crate::store::test_dir("games-migrate-fresh");
    let mut lib = Library::default();
    assert!(setup::migrate_old(&fresh, &mut lib, "", "2026-12-04").unwrap());
    assert!(!fresh.join("old-2026-12-04").exists());
    assert_eq!(setup::today().len(), 10);
    let _ = std::fs::remove_dir_all(&d);
    let _ = std::fs::remove_dir_all(&fresh);
}

#[test]
fn a_game_with_a_setup_survives_a_rescan_that_misses_it() {
    let mut lib = Library::default();
    let toy = Found { name: "Toy Shire".into(), exe: r"D:\Games\Toy Shire\Toy Shire.exe".into(), root: Some(r"D:\Games\Toy Shire".into()) };
    lib.merge(r"D:\Games", vec![toy]);
    lib.games[0].has_setup = true;
    lib.merge(r"D:\Games", vec![]);
    assert!(lib.games[0].missing, "kept, marked missing");
}
