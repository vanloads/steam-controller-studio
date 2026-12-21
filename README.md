<p align="center"><img src="app/ui/brand/logo-app-icon.svg" width="112" alt="Steam Controller Studio logo"></p>

# Steam Controller Studio

An open-source PC companion app for the 2026 Steam Controller (Rust workspace + Tauri 2): remapping,
haptics, gyro, trackpads, a live 3D controller built from Valve's CAD, and printable vinyl skins.

**Unofficial fan project, not affiliated with Valve** (see [Unofficial](#unofficial)).

<p align="center">
  <img src="media/demo.gif" width="860" alt="Steam Controller Studio demo: live 3D controller, button presses, back paddles, remapping with Steam closed, designs and the Skin Maker"><br>
  <sub>Scripted 3D render of the app's own controller view. The button presses are animated, not recorded from hardware.</sub>
</p>

<p align="center">
  <a href="https://github.com/vanloads/steam-controller-studio/releases">Download</a> &nbsp;|&nbsp;
  <a href="#quick-start">Quick start</a> &nbsp;|&nbsp;
  <a href="#games">Games</a> &nbsp;|&nbsp;
  <a href="#anti-cheat-warning">Anti-cheat</a> &nbsp;|&nbsp;
  <a href="https://github.com/vanloads/scpad">scpad driver</a> &nbsp;|&nbsp;
  <a href="https://github.com/vanloads/steam-controller-studio/issues">Report a result or bug</a>
</p>

> [!WARNING]
> **This is an experiment in active development, not a finished product.** It has been tested by very few people on
> very little hardware. Expect bugs, missing features and breaking changes between revisions. Keep another way to
> control your PC within reach, and back up your settings before updating.

## Quick start

1. Download the `-setup.exe` (Windows) or the `.deb`, `.rpm` or `.AppImage` (Linux) from
   [Releases](https://github.com/vanloads/steam-controller-studio/releases). Windows warns about unsigned apps: see
   [Install](#install-windows). Linux needs device permissions: see [Linux](#linux).
2. Connect the controller by cable, Bluetooth or puck, and start Studio. The 3D controller should move with yours.
3. Remap keys and mouse, the trackpads, gyro and haptics. **None of that needs a driver.**
4. Only if you want games to see a controller on Windows: read [what Install driver does](#do-i-need-studio-scpad-or-both),
   then press **Install driver** on the Controller page.
5. Check the [games list](#games) and the [anti-cheat warning](#anti-cheat-warning) before you play.

## What this project is, and is not

- **An experiment.** It exists to find out whether the idea would work at all.
- **Not a way to make money.** Nothing here is sold, there are no paid features, and it is not a business.
- **Unfinished.** This is the first public revision of code that is still changing.
- **Started by one person.** Bug reports are welcome and bugs will be fixed as fast as possible, but there is no support
  team and no promised time. It is open source, so fixes from others are welcome too.
- **No warranty**, as the licence says. You run it at your own risk.

### Have an AI model check the code

Please don't take this code on trust. Before you install it, point an AI coding model at the source, and use one again
if something misbehaves on your PC. Good things to ask:

1. "Read this repository. What does it read, write, install and connect to on my PC?"
2. "Review crates/triton-hid, app/src-tauri/src/reader.rs and app/src-tauri/src/features for bugs and security problems."
3. "Here is my error and my Windows or Linux version. What is going wrong, and how do I undo it?"

Agents: start with [AGENTS.md](AGENTS.md) (how it works, how to install it, how to check it).

An AI review is a useful second look, not a guarantee: models miss bugs and invent problems. Check what it says, and
remove names, serial numbers and tokens from logs before pasting them anywhere.

## Features

- **Live 3D controller:** Valve's CAD with every input moving as you press it, Valve-accurate button
  legends, a smart camera that follows the gyro (flip it to see the back paddles), and a fluid-dust
  effect on the trackpads that follows your thumb and its pressure.
- **No Steam needed:** talks to the controller directly, so remapping, the trackpad mouse and
  window shortcuts work with Steam closed (it replaces Steam Input rather than sitting on top of it).
- **Remapping:** keys, mouse and a virtual controller for games (a full Steam Controller: back buttons, trackpads, gyro); long press, double tap, turbo, toggles,
  macros, chords and layers; a ready-made window-management layout.
- **Profiles:** four slots, switched automatically per game.
- **Game mode:** every game gets its own complete setup, separate from your desktop profiles. A game
  you never changed plays with the standard game layout (virtual controller on, trackpads as sticks);
  switched by the game folders you choose or with Steam + View; per-game presets.
- **Remap from inside a game:** in Game mode, press **Steam + Y** and the Studio comes to the front
  on the 3D Controller page with that game's setup ("Game: <name>"). Press the button you want to
  change (or click it on the model), pick what it should do with the D-pad and A, then press
  Steam + Y again to go back. The change is for that game only; your desktop profiles never change.
  **Edit controls** on a game's card opens the same setup. The game gets no input while the Studio is
  in front, and games in exclusive fullscreen minimise until you go back.
- **Trackpads:** mouse, scroll, D-pad, key-grid and joystick modes, with pressure-based clicks.
- **Haptics:** Steam-style clicks and ticks (a "Stock" preset), adjustable per pad.
- **Haptic audio (experimental):** play your own sound clips through the two grip motors. An
  experiment, still in development.
- **Gyro mouse, stick and trigger tuning, LED colour, diagnostics.**
- **Designs and decals:** 20+ looks (retro, Miami noir, GT1 livery and more), your own colours,
  and pictures or text you can drag onto the model.
- **Skin Maker (untested on a real controller):** bake any look onto a 3M vinyl skin kit and export a print-shop PDF,
  PNG and SVG/DXF cut files. **Nobody has cut one and put it on a physical controller yet.** The shapes come from the
  same Valve CAD model as the 3D view, so check the 1:1 paper test page before you pay for vinyl.
- **On-screen overlay:** a radial menu and profile toast drawn over games.
- **Steam layout import:** bring a Steam Input layout's button bindings into a profile.
- **Emulator server:** an optional local DSU server (off by default) that shares the controller's motion and pads with emulators.
- **System:** tray icon, start with Windows, settings backup, battery and connection notices.

## How it works

```text
 Steam Controller (cable, Bluetooth or puck)
        |  HID input reports                         ^  haptics, rumble, LED, settings
        v                                            |
 crates/triton-hid      finds, opens and decodes the controller
        v
 reader.rs              one thread: read, run the features, send output
        |-- actions, trackpads, gyro --> crates/vpad ---> keyboard and mouse
        |-- pad.rs + tuning ----------> gamepad.rs ----> scpad-client --> scpad driver --> game
        |-- scpad-dsu (opt-in) -------> 127.0.0.1:26760 --> emulator
        '-- events -------------------> app/ui (3D view and settings)
```

### Reading the controller
- `triton-hid` looks for Valve's USB id `28DE` with product ids `1302` (cable), `1303` (Bluetooth) and `1304` (puck),
  and prefers the cable when several are present. Input reports become buttons, sticks, triggers, pads and motion.
- Feature commands go through an allow-list of four opcodes (read and write settings, read and write the LED).
  Factory reset, bootloader, power and calibration commands are not reachable through that module.
- Protocol details come from SDL and community reverse engineering. Comments marked UNVERIFIED mean exactly that.

### The reader thread
- `reader.rs` owns the main connection. While one controller is connected it waits for each report, with a 4 ms limit, so
  long presses, turbo and macros keep time. With none connected it waits for a device-arrival notification.
- Each feature in `app/src-tauri/src/features` gets every state report through `on_frame`. Short commands from the UI
  are queued through `link.rs` and run on the same thread; haptic audio opens its own handle.
- The controller's built-in mouse and keyboard emulation ("lizard mode") is switched off only while a feature needs that, and
  the command is repeated because the controller turns it back on.

### From button to output
- `features/actions` is a deterministic engine: button states plus time go in, held outputs come out. It handles
  press, release, long press, double tap, toggle, turbo, macros, chords and layers.
- Key and mouse outputs go to `crates/vpad` (`SendInput` on Windows, `uinput` on Linux). **They need no driver.**
- Gyro mouse: subtract the calibrated drift, convert to degrees per second, apply a dead band and smoothing, then
  turn it into pixels. Trackpads have mouse, scroll, D-pad, key-grid and joystick modes.

### The scpad driver: what depends on it
[**scpad**](https://github.com/vanloads/scpad) is a separate project that provides the virtual controller. Studio
decides *what* the pad reports; scpad makes the operating system show that pad to games.

| | Without the scpad driver | With it |
|---|---|---|
| Live 3D view, profiles, designs, Skin Maker | Yes | Yes |
| Key and mouse remaps, trackpad mouse, gyro mouse | Yes | Yes |
| Haptics, LED, diagnostics | Yes | Yes |
| Virtual controller in games, including Game mode's joysticks | **No** | Yes |
| Xbox (XInput) mode per game | **No** | Windows only |
| Game rumble on the real controller | **No** | Yes |
| Local DSU server for emulators | **No** | Yes, opt-in |

- **Building always needs scpad's source.** `Cargo.toml` points at `../scpad/crates/scpad-client` and `scpad-dsu`, so the
  two repos must sit side by side. The *driver* is needed only when you run the virtual controller.
- **Plugging in:** `gamepad.rs` calls `Pad::create` with a fixed, made-up serial, never your controller's real one. If
  that fails, `probe()` supplies the plain-words reason shown on the Controller page.
- **Every loop:** `features/pad.rs` builds a `PadState` from the real state, your remaps, stick and trigger tuning and
  trackpad joysticks, then sends it. Rumble from the game comes back and is played on the controller's motors.
- **Which controller games see:** each game's setup has *Controller games see: Automatic, Steam controller or Xbox
  controller* (Controller page, under the virtual controller switch, while the game's setup is open). Desktop profiles
  always use the Steam controller. The Xbox one is an XInput pad: Studio unplugs the Steam pad and plugs it in, so
  there is only one at a time.
- **What Automatic (the default) looks at:** when Game mode starts for a game in your list, or you open its page, Studio
  checks whether engine files and folders with fixed names exist by the game's exe (for Unreal, up to four folders above it),
  and reads the version number of three of them: `UnityPlayer.dll`, `SDL3.dll` and `nw.dll`. It does not read their
  contents, and nothing is sent anywhere. The game's page and the Game mode pop-up say what was picked and why. The full
  rules are at the top of [`engine.rs`](app/src-tauri/src/features/games/engine.rs). In short:

  | Gets the Steam controller | Gets the Xbox controller |
  |---|---|
  | Unity 2022.3 and newer (Unity 6 included), SDL 3.4 and newer, SDL2, NW.js 0.80 and newer, anything not recognised | Older Unity, Unreal Engine, Godot, GameMaker, XNA, Defold, Adobe AIR, SDL3 before 3.4, older NW.js and RPG Maker MV/MZ |

- **One controller per game (Windows):** while the pad is on, Studio sets two per-user SDL variables that tell games to ignore
  the real controller. While it is the Steam controller, a third, `SDL_GAMECONTROLLERCONFIG`, tells older SDL games its button
  layout. They are removed when the pad is turned off, Studio quits or the setup.exe version is uninstalled. If
  Studio was killed and never started again, run `studio.exe --cleanup-hints`, or delete the `0x28DE/...` entries from
  `SDL_GAMECONTROLLER_IGNORE_DEVICES` and `SDL_HIDAPI_IGNORE_DEVICES`, and the line it added to `SDL_GAMECONTROLLERCONFIG`, in
  your user environment variables.
- **Versions must match.** Client and driver both check a protocol version. Update the app and driver together.
  CI builds against one pinned scpad commit (see `.github/workflows/ci.yml`).
- **On Linux** there is no driver to install: scpad uses the kernel's `/dev/uhid`, plus a udev rule for permission.

### Interface and storage
- The UI is plain JavaScript in a Tauri 2 window. three.js draws the controller, and there is no front-end build step.
- Settings are JSON files in the app's config folder (`%APPDATA%\dev.local.steam-controller-studio` on Windows), with
  separate files per profile. Imported presets and backups have program and website launches removed unless you keep them.
  Macros are kept and can type anything, so only import files you trust. A damaged file is kept as `<name>.json.bad`.
- Settings backups do not include the games library, game presets or saved sounds yet.
- Studio reads Steam's settings to warn about Steam Input conflicts, and never writes them.

## Games

The virtual controller in this section is scpad's. Key and mouse remaps work separately from it.

These lists describe the code in this revision. "Tested" means one person, on one Windows 11 PC, with one
controller. Please open an issue with your own results, good or bad.

### Tested by hand

| Game | Setup | Result |
|---|---|---|
| **Rocket League** (Steam) | XInput mode on, Steam Input off | **Works** |
| **Counter-Strike 2** | Steam Input off | **The virtual pad does not work as a controller.** It was set up with a keyboard and mouse layout made in the controller app instead |
| **MeowFactory** (Unity 6) | Steam pad | **Works in play.** Menus could not be navigated with the controller when tested |
| **Clair Obscur: Expedition 33** (Unreal Engine 5) | XInput mode on | **Input reaches the game** once Windows announces the pad. The driver now sends that notice itself; see [scpad's list](https://github.com/vanloads/scpad#tested-by-hand) for what was checked |
| **Aksun Demo** (Unity 6) | Steam pad and XInput mode, Steam Input off | **Did not work with an earlier driver.** The driver has since gained the Windows.Gaming.Input mapping this game needs. No result with it is recorded yet |

Automated checks also cover the pad through SDL3, the XInput DLLs and Linux `uhid`. They are not games.

### Should work, not tested

Expected from how each engine reads controllers. Nobody has confirmed these games yet.

| Kind of game | Mode | Examples |
|---|---|---|
| Programs that ship **SDL 3.4 or newer** | Steam pad (default), with gyro and trackpads | Recent DuckStation builds |
| **Unreal Engine** games on classic XInput | XInput | Bright Memory |
| **GameMaker** games | XInput | Undertale |
| **XNA** games | XInput | Terraria |
| **Godot 4** games | XInput | Buckshot Roulette |
| Other games that call the **XInput DLLs** directly | XInput | Trackmania |

XInput mode is Windows only and carries only what an Xbox pad has: no gyro, trackpads or separate back buttons.

### Does not work, or is not expected to

- **Games that find pads through Windows.Gaming.Input or GameInput** (many recent Unity games, Xbox app / Game Pass PC
  titles) see the Steam pad as an Xbox-style gamepad once the driver is installed from this revision: its installer writes
  the mapping Windows needs. An automated check covers it; by-hand game results are still to come. They never see the
  Xbox (XInput) one.
- **Some SDL2 games and older SDL3 games.** The Steam pad needs an SDL mapping there. Studio provides it on Windows to
  games started while the pad is on, but few have been tried. SDL2's default settings can miss the XInput-mode pad.
- **DirectInput-only games in XInput mode.** They may see the Steam pad as a generic, unmapped joystick.
- **Browser and cloud gaming** (for example Xbox Cloud Gaming). Not expected to work.
- **Keyboard and mouse games with no controller support.** Use key and mouse remaps instead.
- **Games that force Steam Input on.** Steam may take over the virtual pad.

### Anti-cheat warning

**Do not use a virtual controller or remapper in a game whose rules forbid it.** You use this at your own risk, and
your account is your responsibility.

- **Battlefield 6 and other EA Javelin games, and Call of Duty (Ricochet): do not use it.** EA's policy bans remappers that
  use virtual devices, and Ricochet targets input devices of this kind.
- **Other anti-cheats (Easy Anti-Cheat, BattlEye, Vanguard, FACEIT, Roblox Hyperion):** no promise of any kind. One
  game working for one person does not mean it is allowed.
- The driver never needs Windows **test signing**. Leave that off: several anti-cheats refuse to start with it on.
- This project will not add anti-recoil, aim assistance or any way around anti-cheat.

**Toy Shire** (non-Steam) worked with an earlier build that used a different virtual controller driver. It has not been
retested with scpad.

## Install (Windows)

Download the latest `-setup.exe` (per-user, no admin) or `.msi` from
[Releases](https://github.com/vanloads/steam-controller-studio/releases) and run it.

- Unsigned builds trigger SmartScreen: click **More info > Run anyway**.

### Do I need Studio, scpad or both?

| You want | Install |
|---|---|
| Key and mouse remaps, trackpad and gyro mouse, haptics, designs, Skin Maker | Studio only |
| A virtual controller in games, Xbox (XInput) mode, game rumble | Studio, then **Install driver** on its Controller page |
| To write your own controller app | [scpad](https://github.com/vanloads/scpad) on its own (it does nothing by itself) |

**Install driver** (Windows, beta) is optional. The installer contains the scpad driver, built from a fixed scpad commit, but
nothing is installed until you press the button. Know what it does first:

- It asks for administrator rights once and shows each step in a window.
- The driver is not signed by a company yet. So a certificate is made on your PC, used to sign the driver and then **added to
  your PC's trusted root certificates**. Its private key is deleted and checked first; if that fails, nothing is trusted or installed.
- It signs the files that came with the installer, so it does not prove who made them. Download Studio only from this repo's Releases.
- **Remove driver** takes out the driver, the certificate and the files. Uninstalling Studio does **not** remove the driver. If
  Studio is already gone, run `C:\ProgramData\scpad\uninstall.ps1` as administrator.

### Linux

scpad is included on Linux too. There is no driver to install, because it uses the kernel's own `/dev/uhid`. What it needs is
permission, which the packages set up:

On Linux, the `.deb` / `.rpm` install the udev rules for the controller and the virtual controller
(`70-steam-controller-studio.rules`, `70-scpad.rules`) and load `uhid` at boot
(`/usr/lib/modules-load.d/scpad-uhid.conf`). With the AppImage, copy those three files from
`scripts/linux/` by hand (rules into `/etc/udev/rules.d/`, the `.conf` into `/etc/modules-load.d/`), then restart. File dialogs need `zenity`
or `kdialog`. SteamOS is untested.

Know what the `uhid` rule allows: any program you run can then create virtual input devices, keyboards included.

Windows 10/11 x64 is the main target. Linux builds are less tested, and there is no macOS build. Maintainers: see [RELEASING.md](RELEASING.md).

## Using the controller in games without Steam

1. Windows: install the scpad driver (see Install). Games then see the Studio's virtual
   controller, a Steam Controller with your remaps, both trackpads, gyro and rumble.
2. Open **Library > Games** and click **Add a game folder**: choose the folder your games are
   installed in. The Studio lists the games in it (only when you add a folder or press Rescan).
3. Open a game from that folder and press **Steam + View**: the game's own setup is used instead of
   your desktop profile. Nothing from a desktop profile is used in a game. A game you never changed
   plays with the **standard game layout**: the virtual controller on, buttons as gamepad buttons,
   the left trackpad as the left stick (press = L3), the right trackpad as a camera stick
   (press = left mouse click), gyro off. Change it with **Edit controls** on the game's card or
   **Steam + Y** in the game; **Reset to the game layout** brings the standard layout back, and
   **Copy setup from...** copies another game's setup or a desktop profile once.
   Press **Steam + View** again to switch back; Game mode also ends when the game closes. Mark
   exceptions with **Not a game**, or add a program by hand. **Switch automatically** (off by
   default) does this for you by checking every half second which program is in front.
4. Optional: give a game more **presets** (more complete setups) and pick the one it uses.
   Setups and presets can be exported and imported as `.json` files.
5. While Game mode is on, **Steam + RB / LB** picks the game's next / previous preset. The tray
   menu's **Game mode** turns it off, or on again for the last game while it still runs.

The Studio looks at the program in front only when you press Steam + View, or every half second
if you turn on Switch automatically. While Game mode is on, it only watches whether that game is
still running. It keeps no history.

If a game still sees no controller, check the line under **Virtual controller for games** on the
Controller page (it says what's missing) and that it is ticked while the game's setup is shown.

While the virtual controller is on, Studio owns the real controller: games and Steam started from
then on are told to ignore it (`SDL_GAMECONTROLLER_IGNORE_DEVICES` / `SDL_HIDAPI_IGNORE_DEVICES`
for the user), so each game sees one controller. Restart a game, or Steam, that was already open.
On Linux Studio can't do this: if a game shows two controllers, start it with
`SDL_GAMECONTROLLER_IGNORE_DEVICES=0x28DE/0x1302,0x28DE/0x1303,0x28DE/0x1304,0x28DE/0x1305` and the same value for
`SDL_HIDAPI_IGNORE_DEVICES`. On Windows, turning the virtual controller off, or quitting
Studio, removes it again.

## Build

Windows 10/11 or Linux, Rust (stable), Node.js. On Linux you also need the Tauri / hidapi
dev packages (see the `linux` job in `.github/workflows/ci.yml`).

```
git clone https://github.com/vanloads/scpad
git clone https://github.com/vanloads/steam-controller-studio
cd steam-controller-studio
cd app && npm install                # installs the Tauri CLI
cd src-tauri && cargo build --release
..\..\target\release\studio.exe
```

The virtual controller comes from scpad (`scpad-client`, `scpad-dsu`), a separate repo that the
workspace expects next to this one as `../scpad`; it does not build without it.
Run the checks with `cargo test --workspace` and `cargo clippy --workspace --all-targets`.
After changing the app icons, run `cargo clean -p studio --release` before building so the new
icon is embedded. To build the installers, run `npx tauri build` in `app/` (see RELEASING.md).

## Workspace layout

- `crates/triton-hid` - HID protocol for the controller
- `crates/vpad` - virtual keyboard / mouse output (the virtual controller itself is scpad)
- `crates/haptic-audio` - audio-driven haptics
- `app/src-tauri` - Tauri backend (`studio`)
- `app/ui` - front-end (plain JS, three.js for the 3D view; no build step)
- `scripts/` - release, signing and smoke-test scripts, Linux udev rules

## License

- **Code:** GPL-3.0-only (see `LICENSE`; the `license` field of every `Cargo.toml` and the installer say the same).
- **Valve-derived assets:** the 3D model, button legends, skin-kit outlines and logo silhouette are adapted from
  Valve's Steam Controller CAD and stay under **CC BY-NC-SA 4.0** (attribution, non-commercial, share-alike). They are
  not GPL, which is why this project is, and must stay, free and non-commercial. Details and a list of changes:
  [THIRD_PARTY_NOTICES.md](app/ui/legal/THIRD_PARTY_NOTICES.md#1-valve-material-cc-by-nc-sa-40).
- **Third-party components** (Rust crates, three.js, fonts, icons) keep their own licenses, listed with full
  texts in [THIRD_PARTY_NOTICES.md](app/ui/legal/THIRD_PARTY_NOTICES.md). The same text is in the app under
  Settings > General > About > Licenses and credits.

## Third-party assets

- 3D model: derived from Valve's Steam Controller CAD, (c) 2026 Valve Corporation, licensed CC BY-NC-SA 4.0 (non-commercial, share-alike). See `app/ui/models/LICENSE-valve-cad.txt`. Raw CAD downloads are not included in this repository.
- Button legends (ABXY, Steam logo, View/Menu/QAM, paddle letters): traced from Valve's reference drawing and CAD in the same package (CC BY-NC-SA 4.0); see `app/ui/designs/legends/SOURCES.md`.
- Skin-kit outlines (`app/ui/skinkit/kit.json`) are flattened from the same CAD and share its licence: skins made from them are for personal, non-commercial use unless Valve agrees otherwise.
- three.js (MIT), including the vendored addons in `app/ui/vendor/addons/` (RectAreaLightUniformsLib / RectAreaLightTexturesLib for the 3D view's softbox key light, r169)
- Roboto / Roboto Flex (SIL OFL / Apache 2.0)
- Material Symbols (Apache 2.0)
- material-color-utilities (Apache 2.0)

## Unofficial

Steam Controller Studio is an unofficial, open-source fan project. It is not affiliated with,
endorsed or sponsored by Valve Corporation. Steam, the Steam logo, Steam Deck and Steam Controller
are trademarks and/or registered trademarks of Valve Corporation, used here only to describe and
depict Valve's own hardware. The SteamOS-style look is a homage drawn from scratch; no Valve fonts
or UI artwork are included.

