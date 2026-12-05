# Handoff for AI agents

Read this before you install, debug or change Steam Controller Studio for someone. It tells you how the software
works, how to install it correctly on Windows and Linux, how to check that it works, and what not to do.
README.md has the user-facing detail; this file is the short map.

## The two projects

| Repo | What it is | Needed for |
|---|---|---|
| `steam-controller-studio` (this one) | The app: reads the 2026 Steam Controller directly, remaps it, haptics, gyro, trackpads, 3D view | Everything |
| [`scpad`](https://github.com/vanloads/scpad) | The virtual controller games see (a library plus, on Windows, a driver) | Only a virtual controller in games and game rumble |

Key and mouse remaps, the trackpad and gyro mouse, haptics, LED and the 3D view work **without** scpad's driver.
Building always needs scpad's **source** next to this repo as `../scpad`. Both are experiments, tested by few
people; say so to the person you are helping.

## How it works

```text
Steam Controller (cable 28DE:1302, Bluetooth 1303, puck 1304)
   | HID input reports                      ^ haptics, rumble, LED, settings
   v                                        |
crates/triton-hid     opens and decodes the controller
reader.rs             one thread: read a report, run every feature, send output
   |-- actions, trackpads, gyro --> crates/vpad --> keys and mouse (SendInput / uinput)
   |-- features/pad.rs ----------> gamepad.rs --> scpad-client --> driver or /dev/uhid --> game
   |       ^ rumble from the game comes back the same way and is played on the controller
   '-- events --> app/ui (plain JS, three.js; no front-end build)
```

- **Studio replaces Steam Input.** It talks to the controller itself. If Steam Input is also on for the
  controller, both act on the same presses. Turn Steam Input off for the controller (or close Steam) while
  testing Studio.
- **Desktop profiles and Game mode are separate worlds.** Desktop profiles (`profiles/<n>/`) are used when Game
  mode is off. In Game mode the game in front uses its own complete setup (`games/<id>/setup/`, or a preset
  folder). A game nobody changed uses the built-in game layout: virtual controller on, buttons as gamepad buttons,
  left pad = left stick (press L3), right pad = camera stick (press = left click), gyro off. Nothing is layered
  or inherited between the two. Game mode is turned on with **Steam + View** (or automatically, if enabled) and
  ends when the game closes.
- **Which virtual controller a game sees** (a game setup's "Controller games see"): Steam pad (SInput, full pad
  with gyro and trackpads, read through SDL 3.4+, Windows.Gaming.Input and GameInput) or Xbox (XInput, Windows
  only, Xbox buttons, sticks, triggers and rumble). Automatic picks one from the game's engine. Desktop profiles
  always use the Steam pad.
- **Settings** are JSON files in the app config folder:
  - Windows: `%APPDATA%\dev.local.steam-controller-studio\`
  - Linux: `~/.config/dev.local.steam-controller-studio/`
  A damaged file is kept as `<name>.json.bad`. The app's settings backup makes a copy; make one before changing files by
  hand, and change them only while Studio is closed.

## Install on Windows

1. Download the latest `Steam Controller Studio_<version>_x64-setup.exe` (per-user, no admin) or the `.msi` from
   this repo's Releases. Unsigned builds trigger SmartScreen: **More info > Run anyway**.
2. Start Studio, plug in the controller (cable, Bluetooth or the puck). The 3D view should move when buttons are
   pressed.
3. Only if games should see a controller: Controller page > **Install driver**. It asks for administrator rights
   once, makes a local certificate, signs and installs the scpad driver, and shows every step. **Remove driver**
   undoes it; uninstalling Studio does not. Never turn on Windows test signing.
4. Check: the line under **Virtual controller for games** on the Controller page says whether the pad is up and,
   if not, what is missing.

Windows-specific behaviour worth knowing:
- While the virtual pad is on, Studio sets per-user `SDL_GAMECONTROLLER_IGNORE_DEVICES` and
  `SDL_HIDAPI_IGNORE_DEVICES` so games see only the virtual pad. Games and Steam already running must be restarted.
  If Studio was killed, `studio.exe --cleanup-hints` removes them.
- A game running **as administrator** only sees a pad turned on later if Studio also runs as administrator
  (Windows blocks the device-change notice across that boundary).
- Client and driver check one protocol version: update Studio and the driver together.

## Install on Linux

There is no driver on Linux: the virtual pad uses the kernel's `/dev/uhid`. What is needed is permission.

1. From the Releases page take one of:
   - `.deb` (Ubuntu, Debian, Mint, Pop!_OS): `sudo apt install ./<file>.deb`
   - `.rpm` (Fedora, openSUSE): `sudo dnf install ./<file>.rpm`
   - `.AppImage` (any distro): `chmod +x <file>.AppImage`, then do step 2 by hand.
2. The `.deb`/`.rpm` install these for you. With the AppImage, copy them from this repo's `scripts/linux/`:
   ```sh
   sudo cp 70-steam-controller-studio.rules 70-scpad.rules /etc/udev/rules.d/
   sudo cp scpad-uhid.conf /etc/modules-load.d/
   sudo modprobe -a uhid uinput
   sudo udevadm control --reload && sudo udevadm trigger
   ```
   - `70-steam-controller-studio.rules`: the controller's hidraw nodes (28DE:1302/1303/1304) and `/dev/uinput`
     for the active desktop user (`uaccess`).
   - `70-scpad.rules`: `/dev/uhid` and the virtual pad's hidraw node (2E8A:10C6).
   - `scpad-uhid.conf`: loads `uhid` at boot.
   Tell the user what this allows: any program they run can create virtual input devices, keyboards included.
3. Unplug and replug the controller or puck, or log out and back in.
4. Check: `getfacl /dev/uinput /dev/uhid /dev/hidraw*` lists the user; Studio's 3D view moves; the Controller
   page's virtual controller line says the pad is available.
5. File dialogs need `zenity` or `kdialog`. Linux has no Xbox mode and no `SDL_*_IGNORE_DEVICES` handling: if a
   game shows two controllers, start it with
   `SDL_GAMECONTROLLER_IGNORE_DEVICES=0x28DE/0x1302,0x28DE/0x1303,0x28DE/0x1304,0x28DE/0x1305` and the same value
   for `SDL_HIDAPI_IGNORE_DEVICES`. SteamOS is untested.

Linux builds are less tested than Windows. Ask for the distro, desktop (X11 or Wayland), how the controller is
connected, and Studio's output when started from a terminal.

## Troubleshooting order

1. Does Studio see the controller (3D view moves)? If not: on Linux the udev rule and replug; on both, another
   program (Steam) holding it; try the cable.
2. Do keys and mouse work (desktop profile)? If not on Linux: `/dev/uinput` permission.
3. Does the game see a pad? Check the Controller page line, that Game mode is on for that game, the game's
   "Controller games see" choice, and the README's games list (many SDL2 games and DirectInput-only games do not
   work; Unreal and other XInput games need Xbox mode on Windows).
4. Two controllers in a game: the ignore-devices variables above, and Steam Input off.
5. No rumble: rumble only exists when the game sends it (Settings > Raw I/O, below, shows whether it does).

## Build and test

```sh
git clone https://github.com/vanloads/scpad
git clone https://github.com/vanloads/steam-controller-studio
cd steam-controller-studio/app && npm install && cd src-tauri && cargo build --release
cargo test --workspace && cargo clippy --workspace --all-targets
```

Linux build packages: see the `linux` job in `.github/workflows/ci.yml` (webkit2gtk-4.1, appindicator, rsvg,
xdo, ssl and udev dev packages). CI pins the scpad commit it builds against; keep the two in step. Installers
are built by `.github/workflows/release.yml` into a draft release; `smoke.yml` installs them on a clean VM.

## Developer tools (Raw I/O)

Settings > **Raw I/O** records every raw byte: controller to Studio, Studio to controller (labelled: `rumble`,
`pad haptics`, `led`, ...), Studio to game, game to Studio (rumble requests) and, on Windows in Xbox mode, the
XInput state games read. It is hidden unless a file named `developer` exists in the settings folder or
`SCS_DEVELOPER=1` is set, then Studio restarted. **Save capture** writes
`captures/<UTC time>.jsonl` in the settings folder, one JSON object per line
(`t_us, dir, kind, source, hex, decoded, err?`); sort by `t_us`. Captures may contain device
identifiers in feature replies: check before sharing.

## Rules for agents

- Explain what an install step does before running it: the Windows driver install adds a root certificate; the
  Linux rules let user programs create input devices.
- Don't enable Windows test signing, don't disable anti-cheat, and don't use Studio in games whose rules forbid
  virtual controllers or remappers (see README "Anti-cheat warning").
- Don't edit settings files while Studio is running; back them up first.
- Don't paste logs or captures publicly without removing names, serial numbers and paths.
- Report results plainly, including what was not tested.
