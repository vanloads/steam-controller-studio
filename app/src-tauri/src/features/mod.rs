//! Feature modules. Each one is self-contained:
//!
//! - `setup(app)`: registers its state (called once at start-up from `main`),
//! - `#[tauri::command]` functions: its API for the UI (listed in `main`'s handler),
//! - hooks called by the reader thread: [`on_connect`], [`on_frame`] (every state report,
//!   ~250 Hz), [`on_report`] (every other input report),
//! - a UI file in `app/ui/features/<name>.js` that adds its tab with `Studio.addTab(...)`.
//!
//! Talk to the controller with `crate::link::on_controller(&app, |dev| ...)` (from an async
//! command) or `frame.dev` (inside `on_frame`), always through `triton_hid::commands`, and write
//! output reports with [`raw_io::write`] (never `dev.write`), so the Raw I/O capture sees them.
//! Ask for device-wide modes (lizard off, IMU on) through [`DeviceNeeds`].
//! Persist settings with [`crate::store::JsonStore`].

pub mod actions;
pub mod audio;
pub mod autoprofile;
pub mod backup;
pub mod diagnostics;
pub mod driver;
pub mod games;
pub mod gyro;
pub mod haptics;
pub mod ingame;
pub mod jingles;
pub mod launches;
pub mod lighting;
pub mod overlay;
pub mod pad;
pub mod pose;
pub mod profiles;
pub mod raw_io;
pub mod remap;
pub mod shortcuts;
pub mod skins;
pub mod snippets;
pub mod steam_import;
pub mod steam_input;
pub mod system;
pub mod trackpad;
pub mod tuning;

use hidapi::HidDevice;
use std::collections::BTreeSet;
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Manager};
use triton_hid::device::Transport;
use triton_hid::state::State;

/// One controller-state report, as seen by [`on_frame`].
pub struct Frame<'a> {
    pub state: &'a State,
    /// The previous report (for edges: "just pressed").
    pub prev: &'a State,
    /// The endpoint the report came from; you may send short commands on it.
    pub dev: &'a HidDevice,
    pub transport: Transport,
    /// Time since the previous report (~4 ms).
    pub dt: Duration,
}

impl Frame<'_> {
    /// True on the report where `button` goes from up to down.
    pub fn pressed(&self, button: triton_hid::buttons::Button) -> bool {
        let m = 1u32 << button.bit();
        self.state.buttons & m != 0 && self.prev.buttons & m == 0
    }
    pub fn held(&self, button: triton_hid::buttons::Button) -> bool {
        self.state.buttons & (1u32 << button.bit()) != 0
    }
}

/// Called once at start-up.
pub fn setup_all(app: &AppHandle) -> anyhow::Result<()> {
    app.manage(DeviceNeeds::default());
    raw_io::setup(app)?; // creator-only; nothing at all unless unlocked
    profiles::setup(app)?;
    pad::setup_profile(app)?; // after profiles: the virtual pad follows the profile
    autoprofile::setup(app)?; // after profiles: switches them
    games::setup(app)?; // the default game layout and the games list
    diagnostics::setup(app)?;
    tuning::setup(app)?;
    gyro::setup(app)?;
    pose::setup(app)?;
    trackpad::setup(app)?;
    haptics::setup(app)?; // after trackpad: migrates its old click_feel
    snippets::setup(app)?; // saved haptic-audio snippets (Sound:<id> binding outputs)
    shortcuts::setup(app)?; // favourite websites for the shortcut pickers
    overlay::setup(app)?;
    ingame::setup(app); // before system: it sets the combo from the system settings
    system::setup(app)?; // last: shows the window, builds the tray (lists profiles)
    Ok(())
}

/// Called on the reader thread once per connection, after the first state report.
/// Use it to re-apply settings the controller may have forgotten.
pub fn on_connect(app: &AppHandle, dev: &HidDevice) {
    lighting::on_connect(app, dev);
    profiles::on_connect(app, dev);
    haptics::on_connect(app, dev);
}

/// Called on the reader thread for every controller-state report. Keep it fast (no blocking).
/// Returns the state the action engine and the virtual pad use: the report, minus what the open
/// radial menu holds (its button and pointer; see `overlay::on_frame`), and neutral while the
/// Studio is in front of a game for remapping (`ingame::on_frame`).
pub fn on_frame(app: &AppHandle, f: &Frame) -> State {
    profiles::on_frame(app, f);
    autoprofile::on_frame(app, f); // Steam + View: Game / Desktop mode
    diagnostics::on_frame(app, f);
    tuning::on_frame(app, f);
    // Steam + Y: remap from inside a game. While the Studio has the controller, everything after
    // this sees it neutral.
    let (now, prev) = ingame::on_frame(app, f);
    let f = &Frame { state: &now, prev: &prev, dev: f.dev, transport: f.transport, dt: f.dt };
    // The radial menu sees that report; everything after it sees what it leaves.
    let (now, prev) = overlay::on_frame(app, f);
    let g = Frame { state: &now, prev: &prev, dev: f.dev, transport: f.transport, dt: f.dt };
    gyro::on_frame(app, &g);
    pose::on_frame(app, &g);
    let pads = trackpad::on_frame(app, &g);
    haptics::on_frame(app, &g, pads); // clicks and ticks for what the pads just did
    system::on_frame(app, f);
    now
}

/// Called on the reader thread for every other input report (battery 0x43, link 0x7B, ...).
pub fn on_report(app: &AppHandle, report: &[u8]) {
    diagnostics::on_report(app, report);
    system::on_report(app, report);
}

/// Device-wide modes several features may want at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Need {
    /// Built-in mouse/keyboard emulation off (else the trackpad also moves the cursor).
    LizardOff,
    /// Raw gyro + accel in the state report (setting 48 = 0x18).
    Imu,
}

/// Who wants which [`Need`]. The reader re-sends the union every 2 s (the controller's
/// watchdog turns these modes back off otherwise).
#[derive(Default)]
pub struct DeviceNeeds(Mutex<BTreeSet<(Need, &'static str)>>);

impl DeviceNeeds {
    /// `owner` is a short feature name; `on` adds or removes its request.
    pub fn set(&self, owner: &'static str, need: Need, on: bool) {
        let mut s = self.0.lock().unwrap();
        if on {
            s.insert((need, owner));
        } else {
            s.remove(&(need, owner));
        }
    }

    fn wants(&self, need: Need) -> bool {
        self.0.lock().unwrap().iter().any(|(n, _)| *n == need)
    }

    /// Reader thread: send the current union to the controller.
    pub fn maintain(&self, dev: &HidDevice) {
        use triton_hid::commands::{set_settings, setting};
        let mut s = Vec::new();
        if self.wants(Need::LizardOff) {
            s.push((setting::LIZARD_MODE, 0));
        }
        if self.wants(Need::Imu) {
            s.push((setting::IMU_MODE, 0x18));
        }
        if !s.is_empty() {
            let _ = raw_io::labeled("device modes", || set_settings(dev, &s));
        }
    }
}
