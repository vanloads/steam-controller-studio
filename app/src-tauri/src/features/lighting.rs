//! Lighting: the controller's RGBW status LED colour and brightness.
//!
//! Colour goes through SET_LED_COLOR (0xC5, `[r, g, b, w]`, 0..=200 per channel) and only
//! shows while setting 37 (RGBW override) is 1; brightness is setting 45 (0..=100). The chosen look is saved and re-applied on every connect, since
//! the controller may revert after sleep or power-off.

use super::raw_io::labeled;
use crate::link::on_controller;
use crate::settings::SettingsFile;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};
use triton_hid::commands::{self, Rgbw, setting};

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq)]
pub struct Lighting {
    /// None = leave the controller's own colour alone.
    pub color: Option<Rgbw>,
    /// None = leave the controller's own brightness alone.
    pub brightness: Option<u8>,
}

#[derive(Serialize)]
pub struct LightingState {
    /// What the controller reports right now (None if it isn't connected).
    current: Option<Rgbw>,
    brightness: Option<u8>,
    /// What the Studio has saved and re-applies.
    saved: Lighting,
    channel_max: u8,
}

pub fn on_connect(app: &AppHandle, dev: &hidapi::HidDevice) {
    let saved = app.state::<SettingsFile>().with(|s| s.lighting);
    labeled("led", || {
        if let Some(c) = saved.color {
            let _ = commands::show_led_color(dev, c);
        }
        if let Some(b) = saved.brightness {
            let _ = commands::set_settings(dev, &[(setting::LED_USER_BRIGHTNESS, b as u16)]);
        }
    });
}

/// Reader thread, every 2 s: re-sends the colour override flag and the saved brightness. The
/// controller sometimes drops both back to its own look without the link going quiet (seen
/// 2026-12-04 over the puck: override 1 -> 0 and brightness 29 -> 50 -> 100 while the stored
/// colour stayed), and nothing else would notice until the next reconnect. Settings only (one
/// small report, no reply): the colour itself survived, and it is re-sent on every connect and
/// change. Nothing is sent when Studio leaves the LED to the controller.
pub fn keep(app: &AppHandle, dev: &hidapi::HidDevice) {
    let brightness = app.state::<SettingsFile>().with(|s| s.lighting.brightness);
    let show = crate::features::profiles::led_color(app).is_some();
    let mut s = Vec::with_capacity(2);
    if show {
        s.push((setting::RGBW_LED_OVERRIDE, 1));
    }
    if let Some(b) = brightness {
        s.push((setting::LED_USER_BRIGHTNESS, b.min(100) as u16));
    }
    if !s.is_empty() {
        let _ = labeled("led keep-alive", || commands::set_settings(dev, &s));
    }
}

#[tauri::command]
pub async fn get_lighting(app: AppHandle) -> Result<LightingState, String> {
    let saved = app.state::<SettingsFile>().with(|s| s.lighting);
    let live = on_controller(&app, |dev| {
        labeled("led", || {
            let c = commands::get_led(dev)?;
            let b = commands::get_setting(dev, setting::LED_USER_BRIGHTNESS).ok().map(|v| v.min(100) as u8);
            Ok((c, b))
        })
    })
    .await;
    let (current, brightness) = match live {
        Ok((c, b)) => (Some(c), b),
        Err(_) => (None, None),
    };
    Ok(LightingState { current, brightness, saved, channel_max: commands::LED_CHANNEL_MAX })
}

/// Sets and saves the default colour (profiles without their own use it). Shown right away
/// unless the active profile has its own colour, which stays on the LED. Returns what the
/// controller reports afterwards.
///
/// The readback (0xE9) only ever reports 0, 100 or 200 per channel (seen 2026-11-21), so the
/// requested colour is what gets saved, not the readback.
#[tauri::command]
pub async fn set_led_color(app: AppHandle, color: Rgbw) -> Result<Rgbw, String> {
    let show = crate::features::profiles::own_color(&app).is_none();
    let now = on_controller(&app, move |dev| {
        labeled("led", || {
            if show {
                commands::show_led_color(dev, color)?;
            }
            commands::get_led(dev)
        })
    })
    .await?;
    app.state::<SettingsFile>().update(|s| s.lighting.color = Some(color));
    Ok(now)
}

#[tauri::command]
pub async fn set_led_brightness(app: AppHandle, brightness: u8) -> Result<(), String> {
    let b = brightness.min(100);
    on_controller(&app, move |dev| labeled("led", || commands::set_settings(dev, &[(setting::LED_USER_BRIGHTNESS, b as u16)]))).await?;
    app.state::<SettingsFile>().update(|s| s.lighting.brightness = Some(b));
    Ok(())
}

/// Back to the controller's own look: override off, colour cleared, brightness 100, and
/// nothing re-applied on connect.
#[tauri::command]
pub async fn reset_lighting(app: AppHandle, files: State<'_, SettingsFile>) -> Result<(), String> {
    files.update(|s| s.lighting = Lighting::default());
    on_controller(&app, |dev| {
        labeled("led", || {
            commands::release_led_color(dev)?;
            commands::set_led(dev, Rgbw::default())?;
            commands::set_settings(dev, &[(setting::LED_USER_BRIGHTNESS, 100)])
        })
    })
    .await
}
