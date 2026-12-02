//! App-wide preferences: `<config dir>/settings.json`, held in memory as a
//! [`SettingsFile`] and written on every change.

use serde::{Deserialize, Serialize};

crate::store::with_defaults! {
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Send key/mouse remaps to Windows.
    pub pc_output: bool = true,
    /// Plug in the virtual controller (needs the scpad driver on Windows, /dev/uhid access on Linux).
    pub virtual_pad: bool = false,
    /// LED colour/brightness re-applied on connect.
    pub lighting: crate::features::lighting::Lighting = Default::default(),
    /// Serve the virtual controller's trackpads and motion to emulators (DSU on 127.0.0.1:26760).
    /// Off unless the user turns it on: it opens a local network port.
    pub emulator_server: bool = false,
    /// "Got it" on the prompt to turn off Steam Input for generic controllers (`steam_input`).
    pub steam_input_prompt_dismissed: bool = false,
}
}

pub type SettingsFile = crate::store::JsonStore<Settings>;
