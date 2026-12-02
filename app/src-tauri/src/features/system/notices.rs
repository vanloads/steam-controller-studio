//! When to show the low-battery, connection and charging-cable notices, and the tray tooltip
//! text. Pure and unit-tested: each watch is fed the current state and says when to tell.

use super::*;

/// Battery levels that get a notice, highest first.
pub const BATTERY_LEVELS: [u8; 2] = [20, 10];
/// A level re-arms once the battery is this much above it (or charging).
const REARM_MARGIN: u8 = 5;

#[derive(Default)]
pub struct BatteryWatch {
    fired: [bool; 2],
}

impl BatteryWatch {
    /// Returns the level whose notice to show now, if any.
    pub fn update(&mut self, percent: u8, charging: bool) -> Option<u8> {
        // Lowest level crossed wins; the ones above it count as shown too.
        let mut show = None;
        for (i, &lvl) in BATTERY_LEVELS.iter().enumerate() {
            if charging || percent >= lvl + REARM_MARGIN {
                self.fired[i] = false;
            } else if percent <= lvl && !std::mem::replace(&mut self.fired[i], true) {
                show = Some(lvl);
            }
        }
        show
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LinkNotice {
    Lost,
    Back,
}

/// Debounces connection changes: "lost" only after it stays lost [`LinkWatch::LOST_AFTER`]
/// (wireless blips and quick replugs say nothing), at most one per [`LinkWatch::MIN_GAP`];
/// "back" only after a "lost" was shown and the link has held for [`LinkWatch::BACK_AFTER`].
#[derive(Default)]
pub struct LinkWatch {
    connected: bool,
    since: Option<Instant>,
    ever_connected: bool,
    lost_shown: bool,
    last_lost: Option<Instant>,
}

impl LinkWatch {
    pub const LOST_AFTER: Duration = Duration::from_secs(4);
    pub const BACK_AFTER: Duration = Duration::from_secs(2);
    pub const MIN_GAP: Duration = Duration::from_secs(30);

    pub fn update(&mut self, now: Instant, connected: bool) -> Option<LinkNotice> {
        if connected != self.connected || self.since.is_none() {
            self.connected = connected;
            self.since = Some(now);
        }
        let held = now - self.since.unwrap_or(now);
        if connected {
            self.ever_connected = true;
            if self.lost_shown && held >= Self::BACK_AFTER {
                self.lost_shown = false;
                return Some(LinkNotice::Back);
            }
        } else if self.ever_connected && !self.lost_shown && held >= Self::LOST_AFTER {
            // Mark it handled either way, so a suppressed "lost" isn't shown late.
            self.ever_connected = false;
            if self.last_lost.is_none_or(|t| now - t >= Self::MIN_GAP) {
                self.lost_shown = true;
                self.last_lost = Some(now);
                return Some(LinkNotice::Lost);
            }
        }
        None
    }
}

/// The controller charges from a cable but still talks over the puck or Bluetooth: its firmware
/// only switches to the cable when it starts up plugged in. One notice per plug-in (shown again
/// only after it stops charging or goes wired).
#[derive(Default)]
pub struct CableWatch {
    shown: bool,
}

impl CableWatch {
    pub const TEXT: &str = "The controller is charging but still connected wirelessly. To use the cable instead, turn the controller off, then on again while it's plugged into this PC.";

    pub fn update(&mut self, charging: bool, transport: Option<Transport>) -> bool {
        let wireless_on_cable = charging && matches!(transport, Some(Transport::Puck { .. } | Transport::Bluetooth));
        let show = wireless_on_cable && !self.shown;
        self.shown = wireless_on_cable;
        show
    }
}

/// For the middle of a sentence ("reconnected (cable)"); headings use `reader::transport_name`.
pub(super) fn transport_name(t: Transport) -> String {
    match t {
        Transport::Wired => "cable".into(),
        Transport::Bluetooth => "Bluetooth".into(),
        Transport::Puck { slot } => format!("puck slot {slot}"),
    }
}

/// Tray tooltip text (Windows shows at most 127 characters).
pub fn tooltip(connected: bool, battery: Option<(u8, bool)>, paused: bool) -> String {
    let mut t = String::from("Steam Controller Studio");
    match (connected, battery) {
        (false, _) => t.push_str("\nController not connected"),
        (true, Some((p, true))) => t.push_str(&format!("\nBattery {p}%, charging")),
        (true, Some((p, false))) => t.push_str(&format!("\nBattery {p}%")),
        (true, None) => t.push_str("\nController connected"),
    }
    if paused {
        t.push_str("\nRemaps paused");
    }
    t
}
