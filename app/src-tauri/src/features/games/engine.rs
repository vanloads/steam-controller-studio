//! Which controller interface a game reads, from its own files, so a game gets the virtual
//! controller it can see without the user knowing about it.
//!
//! What is looked at, and nothing else: whether a few engine files or folders with fixed names
//! exist next to the game's exe (or in Unreal's standard layout one to four folders up), and the
//! version number in the Windows version resource of three of them (`UnityPlayer.dll`,
//! `SDL3.dll`, `nw.dll`). No file is opened for its contents, no folder is searched beyond one
//! bounded listing of a `Content` folder (XNA), and nothing leaves the PC.
//!
//! The two virtual controllers (current scpad driver):
//! - Steam pad (HID): a gamepad to SDL 3.4+ (full features), Windows.Gaming.Input `Gamepad` and
//!   GameInput (scpad installs the registry mapping). [`PadApi::Wgi`].
//! - Xbox pad (XInput only, no HID): a gamepad to XInput callers only. [`PadApi::XInput`].
//!   SDL3 before 3.4 sees the Steam pad as an unmapped DirectInput joystick, so games on it get
//!   this one. SDL2 is the exception: measured in scpad CI (api-matrix, SDL 2.32.10), it does
//!   not list the Xbox pad at all, but reads the Steam pad as one correctly mapped gamepad with
//!   the layout line Studio puts in `SDL_GAMECONTROLLERCONFIG` (`pad_hints`), and never twice.
//!
//! Rules, first match wins (most specific first). Sources: `scpad/research/engine-input-compat.md`.
//!
//! | Engine | Marker | Pad |
//! |---|---|---|
//! | Unity 2022.3+ / Unity 6 | `UnityPlayer.dll` version | Steam |
//! | Unity before 2022.3 | `UnityPlayer.dll` version | Xbox |
//! | Unreal Engine 3/4/5 | `*-Win64-Shipping.exe`, `Engine\` beside the launcher, or exe in `Binaries\Win64` under a folder with `Engine\` | Xbox |
//! | Godot | `<exe name>.pck` | Xbox |
//! | GameMaker | `data.win` | Xbox |
//! | Defold | `game.arcd` / `game.projectc` | Xbox |
//! | Adobe AIR | `Adobe AIR\` or `META-INF\AIR\` | Xbox |
//! | NW.js 0.80+ (Chromium 117+) | `nw.dll` version | Steam |
//! | NW.js before 0.80, RPG Maker MV/MZ | `nw.dll` version, `package.nw`, `www\js\rpg_core.js`, `js\rmmz_core.js` | Xbox |
//! | FNA / MonoGame DesktopGL | `FNA.dll` / `MonoGame.Framework.dll`, then the SDL rule | SDL rule |
//! | MonoGame WindowsDX | `MonoGame.Framework.dll` + `SharpDX.XInput.dll` | Xbox |
//! | XNA | `Microsoft.Xna.Framework*.dll`, `_CommonRedist\XNA\`, or `.xnb` files in `Content\` | Xbox |
//! | SDL 3.4+ | `SDL3.dll` version | Steam |
//! | SDL 3 before 3.4 | `SDL3.dll` version | Xbox |
//! | SDL2 | `SDL2.dll` | Steam (with Studio's layout line) |
//! | anything else | | Steam (not decided here) |

use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadApi {
    /// Windows.Gaming.Input / GameInput / SDL 3.4+: the Steam pad.
    Wgi,
    /// XInput only: the Xbox pad.
    XInput,
}

/// What was recognised for a game: shown on its page and used by Automatic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Engine name, e.g. "Unreal Engine".
    pub engine: &'static str,
    /// Engine (or input library) version read from a file, "" when not known.
    pub version: String,
    /// The file or folder that told, e.g. "UnityPlayer.dll".
    pub file: &'static str,
    /// How the game reads controllers, in words.
    pub reads: &'static str,
    pub api: PadApi,
}

/// How a Unity player of version `major.minor` reads controllers on Windows.
///
/// Measured from the "Using ..." line Unity's player writes to its log, on 35 Unity games:
/// - 2022.3 and newer (Unity 6 is 6000.x): "Using Windows.Gaming.Input". These games see the
///   Steam pad (scpad maps it as an Xbox-style gamepad) and do not see the Xbox (XInput) one.
/// - 2020.3 and 2021.3: "Using XInput". These see only the Xbox one.
///
/// 2022.1 and 2022.2 were not measured; they are treated like 2021.
pub fn unity_api(major: u32, minor: u32) -> PadApi {
    if major > 2022 || (major == 2022 && minor >= 3) { PadApi::Wgi } else { PadApi::XInput }
}

/// How a game on SDL3 `major.minor` (from `SDL3.dll`) reads controllers. SDL 3.4.0 added the
/// HIDAPI SInput driver, which makes the Steam pad a full gamepad; 3.2.x reads it only as an
/// unmapped DirectInput joystick, and its XInput backend sees the Xbox pad.
pub fn sdl3_api(major: u32, minor: u32) -> PadApi {
    if major > 3 || (major == 3 && minor >= 4) { PadApi::Wgi } else { PadApi::XInput }
}

/// How an NW.js game reads controllers, from the NW.js version in `nw.dll`'s version resource
/// (NW.js writes its own version there, not Chromium's: `chrome/app/chrome_version.rc.version`
/// in nwjs/chromium.src uses `NW_MAJOR_VERSION, NW_MINOR_VERSION`, e.g. 0.48).
///
/// Chromium turned its Windows.Gaming.Input gamepad fetcher on by default in Chromium 117:
/// commit aeb76145fe766a359f2e2b7432c207cc135113b6 "[Gamepad] Enable WGI by default"
/// (2023-07-29, `device/gamepad/public/cpp/gamepad_features.cc`; still disabled in the
/// 116.0.5845.187 tag, enabled in 117.0.5938.149). Before that its Gamepad API read XInput.
/// NW.js 0.80.0 is the first on Chromium 117 (nwjs.io/versions.json). So 0.80 and newer read
/// WGI (Steam pad), older ones XInput (Xbox pad; RPG Maker MZ 1.6.1+ ships NW.js 0.48.4).
pub fn nwjs_api(major: u32, minor: u32) -> PadApi {
    if major > 0 || minor >= 80 { PadApi::Wgi } else { PadApi::XInput }
}

/// The Unity version (major, minor) of the game whose main exe is `exe`, or None (not Unity, or
/// a Unity older than 2017, which has no `UnityPlayer.dll`).
pub fn unity_version(exe: &Path) -> Option<(u32, u32)> {
    let dll = exe.parent()?.join("UnityPlayer.dll");
    if !dll.is_file() {
        return None;
    }
    super::win::file_version(&dll.to_string_lossy())
}

/// What the game with main exe `exe` reads, when it can be told from its files.
pub fn detect(exe: &str) -> Option<PadApi> {
    identify(exe).map(|f| f.api)
}

/// The engine of the game with main exe `exe`, when one is recognised (rules: module docs).
pub fn identify(exe: &str) -> Option<Found> {
    if exe.is_empty() {
        return None;
    }
    let exe = Path::new(exe);
    let dir = exe.parent()?;
    let version = |file: &str| super::win::file_version(&dir.join(file).to_string_lossy());
    let ver = |v: Option<(u32, u32)>| v.map(|(a, b)| format!("{a}.{b}")).unwrap_or_default();
    let found = |engine, version, file, reads, api| Some(Found { engine, version, file, reads, api });
    let xinput = |engine, file| found(engine, String::new(), file, "XInput", PadApi::XInput);

    // Unity: unchanged from the first version of Automatic.
    if let Some((major, minor)) = unity_version(exe) {
        let api = unity_api(major, minor);
        let reads = if api == PadApi::Wgi { "Windows.Gaming.Input" } else { "XInput" };
        return found("Unity", format!("{major}.{minor}"), "UnityPlayer.dll", reads, api);
    }
    // Unreal (stock XInputInterface). Checked before SDL: Unreal games often ship SDL2.dll or
    // SDL3.dll in plugins next to the exe without reading controllers through them.
    if let Some(file) = unreal(exe, dir) {
        return xinput("Unreal Engine", file);
    }
    // Godot: the export writes the game's data as `<exe name>.pck` next to it (unless embedded
    // in the exe, which this can't see). Godot 3.x–4.4 read XInput + DirectInput, 4.5–4.7 bundle
    // SDL 3.2.x (XInput backend). Only a Godot built on SDL 3.4+ would see the Steam pad, and
    // its version is not in any file's version resource, so all Godot games get the Xbox pad
    // (which every Godot version reads).
    if exe.with_extension("pck").is_file() {
        return xinput("Godot", "<game>.pck");
    }
    // GameMaker: `data.win` holds the game (VM and YYC exports alike; YYC moves only the code
    // into the exe). Slots 0–3 are XInput. A single-exe export embeds it and isn't recognised.
    if dir.join("data.win").is_file() {
        return xinput("GameMaker", "data.win");
    }
    // Defold: the bundle's archive and compiled project file. Docs: "On Windows, only XBox 360
    // controllers are currently supported".
    for file in ["game.arcd", "game.projectc"] {
        if dir.join(file).is_file() {
            return xinput("Defold", file);
        }
    }
    // Adobe AIR captive runtime (flash.ui.GameInput; generic pads lose buttons, XInput works).
    if dir.join("Adobe AIR").is_dir() {
        return xinput("Adobe AIR", "Adobe AIR folder");
    }
    if dir.join("META-INF").join("AIR").is_dir() {
        return xinput("Adobe AIR", "META-INF\\AIR folder");
    }
    // NW.js (RPG Maker MV/MZ, Construct and other HTML5 games).
    let rpg = if dir.join("js").join("rmmz_core.js").is_file() {
        Some("RPG Maker MZ")
    } else if dir.join("www").join("js").join("rpg_core.js").is_file() {
        Some("RPG Maker MV")
    } else {
        None
    };
    if dir.join("nw.dll").is_file() {
        let v = version("nw.dll");
        // Unknown version: the XInput fetcher of the NW.js that RPG Maker ships.
        let api = v.map_or(PadApi::XInput, |(a, b)| nwjs_api(a, b));
        let reads = if api == PadApi::Wgi { "Windows.Gaming.Input (Chromium 117+)" } else { "XInput (Chromium before 117)" };
        let version = v.map(|(a, b)| format!("(NW.js {a}.{b})")).unwrap_or_default();
        return found(rpg.unwrap_or("NW.js"), version, "nw.dll", reads, api);
    }
    if let Some(engine) = rpg {
        let file = if engine == "RPG Maker MZ" { "js\\rmmz_core.js" } else { "www\\js\\rpg_core.js" };
        return xinput(engine, file);
    }
    if dir.join("package.nw").exists() {
        return xinput("NW.js", "package.nw");
    }
    // The XNA family. FNA and MonoGame DesktopGL read controllers through the SDL next to them.
    let sdl = || -> Option<(String, &'static str, &'static str, PadApi)> {
        if dir.join("SDL3.dll").is_file() {
            let v = version("SDL3.dll");
            // Unknown version: treated as 3.2 (Xbox pad), the conservative choice.
            let api = v.map_or(PadApi::XInput, |(a, b)| sdl3_api(a, b));
            let reads = if api == PadApi::Wgi { "SDL 3.4+ (Steam controller support)" } else { "SDL 3 before 3.4 (XInput)" };
            return Some((ver(v), "SDL3.dll", reads, api));
        }
        if dir.join("SDL2.dll").is_file() {
            // SDL2 can't see the Xbox pad (measured); the Steam pad with Studio's layout line works.
            return Some((String::new(), "SDL2.dll", "SDL2 (Steam controller with Studio's button layout)", PadApi::Wgi));
        }
        None
    };
    if dir.join("FNA.dll").is_file() {
        let (version, _, reads, api) = sdl().unwrap_or((String::new(), "", "SDL (XInput)", PadApi::XInput));
        return found("FNA", version, "FNA.dll", reads, api);
    }
    if dir.join("MonoGame.Framework.dll").is_file() {
        if dir.join("SharpDX.XInput.dll").is_file() {
            return xinput("MonoGame (DirectX)", "MonoGame.Framework.dll");
        }
        let (version, _, reads, api) = sdl().unwrap_or((String::new(), "", "XInput", PadApi::XInput));
        return found("MonoGame", version, "MonoGame.Framework.dll", reads, api);
    }
    for file in ["Microsoft.Xna.Framework.dll", "Microsoft.Xna.Framework.Game.dll"] {
        if dir.join(file).is_file() {
            return xinput("XNA", file);
        }
    }
    // XNA games that use the installed XNA redistributable ship no framework DLL: Steam's
    // `_CommonRedist\XNA`, or the compiled `.xnb` assets in `Content\` (one bounded listing).
    if dir.join("_CommonRedist").join("XNA").is_dir() {
        return xinput("XNA", "_CommonRedist\\XNA folder");
    }
    if has_xnb(&dir.join("Content")) {
        return xinput("XNA", "Content\\*.xnb");
    }
    // Any other game on SDL.
    if let Some((version, file, reads, api)) = sdl() {
        return found("SDL", version, file, reads, api);
    }
    None
}

/// Unreal Engine 3/4/5, from its standard layout; the marker that told.
fn unreal(exe: &Path, dir: &Path) -> Option<&'static str> {
    let stem = exe.file_stem()?.to_string_lossy().to_lowercase();
    if ["-win64-shipping", "-wingdk-shipping", "-win32-shipping"].iter().any(|s| stem.ends_with(s)) {
        return Some("<game>-Win64-Shipping.exe");
    }
    // The small launcher in the game's root: `Engine\` next to it, with one of the engine's
    // standard folders (shipped games keep only some of them, e.g. just `Programs`).
    let engine = |d: &Path| {
        let e = d.join("Engine");
        ["Binaries", "Config", "Content", "Plugins", "Programs"].iter().any(|s| e.join(s).is_dir())
    };
    if engine(dir) {
        return Some("Engine folder");
    }
    // The real exe in `<Project>\Binaries\Win64` (UE4/5) or `Binaries\Win64` (UE3), with
    // `Engine\` at the root of the game.
    let up = |n: usize| dir.ancestors().nth(n);
    let in_binaries = up(1).and_then(|b| b.file_name()).is_some_and(|n| n.eq_ignore_ascii_case("Binaries"));
    if in_binaries && (up(2).is_some_and(engine) || up(3).is_some_and(engine)) {
        return Some("Binaries\\Win64 + Engine folder");
    }
    None
}

/// Whether `content` holds `.xnb` files, looking at no more than its first 256 entries.
fn has_xnb(content: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(content) else { return false };
    entries.take(256).flatten().any(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("xnb")))
}
