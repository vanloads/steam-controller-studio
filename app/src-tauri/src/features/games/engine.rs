//! Which controller interface a game reads, from its own files, so a game gets the virtual
//! controller it can see without the user knowing about it. Only Unity games are recognised: the
//! Unity player names its version in `UnityPlayer.dll` (next to the game's exe), and how it reads
//! controllers on Windows follows from that version.
//!
//! Measured from the "Using ..." line Unity's player writes to its log, on 35 Unity games:
//! - 2022.3 and newer (Unity 6 is 6000.x): "Using Windows.Gaming.Input". These games see the
//!   Steam pad (scpad maps it as an Xbox-style gamepad) and do not see the Xbox (XInput) one.
//! - 2020.3 and 2021.3: "Using XInput". These see only the Xbox one.
//!
//! 2022.1 and 2022.2 were not measured; they are treated like 2021.

use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadApi {
    /// Windows.Gaming.Input / GameInput: the Steam pad.
    Wgi,
    /// XInput only: the Xbox pad.
    XInput,
}

/// How a Unity player of version `major.minor` reads controllers on Windows.
pub fn unity_api(major: u32, minor: u32) -> PadApi {
    if major > 2022 || (major == 2022 && minor >= 3) { PadApi::Wgi } else { PadApi::XInput }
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
    if exe.is_empty() {
        return None;
    }
    unity_version(Path::new(exe)).map(|(major, minor)| unity_api(major, minor))
}
