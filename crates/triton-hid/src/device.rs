//! Finding and opening controller collections, wired or through the puck.

use crate::*;
use anyhow::{Context, Result};
use hidapi::{HidApi, HidDevice};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    Wired,
    Bluetooth,
    /// Puck radio slot 0..=3.
    Puck { slot: u8 },
}

#[derive(Debug, Clone)]
pub struct Endpoint {
    pub transport: Transport,
    pub path: std::ffi::CString,
    pub serial: Option<String>,
}

/// The vendor (usage page 0xFF00, usage 1) collections that carry controller state
/// and accept haptic output reports.
pub fn controller_endpoints(api: &HidApi) -> Vec<Endpoint> {
    let mut out: Vec<Endpoint> = api
        .device_list()
        .filter(|d| {
            d.vendor_id() == VALVE_VID
                && d.usage_page() == VENDOR_USAGE_PAGE
                && d.usage() == SLOT_USAGE
        })
        .filter_map(|d| {
            let transport = match d.product_id() {
                PID_CONTROLLER_WIRED => Transport::Wired,
                PID_CONTROLLER_BT => Transport::Bluetooth,
                // Slots 0..3 live on interfaces 2..5.
                PID_PUCK => Transport::Puck { slot: (d.interface_number() - 2).clamp(0, 3) as u8 },
                _ => return None,
            };
            Some(Endpoint {
                transport,
                path: d.path().to_owned(),
                serial: d.serial_number().map(str::to_owned),
            })
        })
        .collect();
    // Prefer a cable over the radio when both are present.
    out.sort_by_key(|e| match e.transport {
        Transport::Wired => (0, 0),
        Transport::Bluetooth => (1, 0),
        Transport::Puck { slot } => (2, slot),
    });
    out
}

pub fn open(api: &HidApi, ep: &Endpoint) -> Result<HidDevice> {
    api.open_path(&ep.path)
        .with_context(|| format!("opening {:?} ({:?})", ep.transport, ep.path))
}
