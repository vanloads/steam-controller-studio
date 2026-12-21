## Steam Controller Studio v0.1.0

First public release. An unofficial, open-source PC companion app for the 2026 Steam Controller. Not affiliated with Valve.

**This is an experiment in active development, not a finished product.** Expect bugs. It is free, non-commercial, started by one person and tested on very little hardware. Bugs will be fixed as fast as possible, with no promised time. Read the README's [games list](https://github.com/vanloads/steam-controller-studio#games) and anti-cheat warning before using the virtual controller.

### What it does

- **Live 3D controller** built from Valve's CAD, with every input moving as you press it and a camera that follows the gyro.
- **Works without Steam.** It talks to the controller directly, so remapping, the trackpad mouse and window shortcuts work with Steam closed.
- **Remapping** to keys, mouse and a virtual controller for games (a full Steam Controller with back buttons, trackpads and gyro): long press, double tap, turbo, toggles, macros, chords and layers, plus a ready-made window-management layout.
- **Profiles:** four slots, switched automatically per game.
- **Game mode:** every game gets its own complete setup, separate from your desktop profiles. Toggle with Steam + View; switch a game's presets with Steam + RB / LB.
- **Remap from inside a game:** press Steam + Y, change a button on the 3D controller, and press Steam + Y again to go back.
- **Automatic controller choice (Windows):** Studio recognises common game engines from their files and gives the game the Steam or Xbox (XInput) controller. You can pick one yourself instead.
- **Trackpads** in mouse, scroll, D-pad, key-grid and joystick modes, with pressure-based clicks.
- **Haptics:** Steam-style clicks and ticks, adjustable per pad.
- **Gyro mouse, stick and trigger tuning, LED colour, diagnostics.**
- **Designs and decals** for the 3D model, and a **Skin Maker** that exports a print-shop PDF and cut files for 3M vinyl skins. **Not tested on a physical controller:** the shapes come from Valve's CAD model, the same one the 3D view uses.
- **System:** tray icon, start with Windows, settings backup, battery and connection notices.

### Requirements

- Windows 10 or 11, 64-bit (x64).
- Microsoft Edge WebView2 runtime. Windows 10/11 normally has it; if not, the installer downloads it (needs internet).
- Optional (beta): the scpad driver for the virtual controller. Use **Install driver** on the Controller page; it explains what it changes on your PC first. Key and mouse remapping work without it.

### Install

Download `Steam Controller Studio_0.1.0_x64-setup.exe` (per-user, no admin prompt, recommended) or the `.msi` (per-machine, asks for admin), and run it.

**Linux (x64):** the `.deb` (Ubuntu, Debian, Mint, Pop!_OS), the `.rpm` (Fedora, openSUSE) or the `.AppImage` (any distro). The .deb and .rpm install the udev rules. With the AppImage, copy `70-steam-controller-studio.rules` and `70-scpad.rules` to `/etc/udev/rules.d/` and `scpad-uhid.conf` to `/etc/modules-load.d/` (all in the repo's `scripts/linux/`), then restart.

### Known issues

- **SmartScreen warning.** This build is not code-signed yet, so Windows shows "Windows protected your PC". Click **More info**, then **Run anyway**.
- **Haptic audio is experimental.** Playing your own sound clips through the grip motors is an experiment and may change or misbehave.
- **Games running as administrator.** Windows blocks input from a normal program into an elevated one. If a game runs as administrator, run the Studio as administrator too, or run the game without elevation.
- **Double input with Steam.** If Steam Input is also reading the controller, a game can see both. Turn off Steam Input for that game or close Steam. The Studio opens the controller in shared mode, so both can run.
- **The virtual controller does not work in every game.** Few games have been tested by hand. Games that use Windows.Gaming.Input, including many recent Unity games, only see the Steam controller, not the Xbox one; Automatic picks it for Unity 2022.3 and newer.
- **Generic controller name on Windows.** Programs can show the virtual controller as "HID VHF Driver" by Microsoft. A second driver used to give it a name, but Windows kept reporting that driver as crashed in tests, so it was removed. **Install driver** also removes it from PCs that have it.
- **Backups** leave out the games library, game presets and saved sounds.
- **Imported presets and backups can contain macros,** which can press any keys. Studio warns before importing one; only import files from people you trust.
- Linux builds are less tested than Windows. There is no macOS build.

### Notes

Settings are kept in `%APPDATA%\dev.local.steam-controller-studio`. Uninstalling keeps them. Source and issues: https://github.com/vanloads/steam-controller-studio
