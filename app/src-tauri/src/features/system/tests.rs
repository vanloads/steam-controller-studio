//! Tests of the pure parts: the Run value, the notice watches, the tooltip, the defaults.

use super::*;

#[test]
#[cfg(windows)] // Windows paths; the Linux autostart entry has its own test (run_key_linux.rs)
fn run_value_round_trip() {
    let exe = std::path::Path::new(r"C:\Program Files\Steam Controller Studio\studio.exe");
    let v = run_command(exe);
    assert_eq!(v, r#""C:\Program Files\Steam Controller Studio\studio.exe" --minimized"#);
    assert_eq!(run_target(&v), r"C:\Program Files\Steam Controller Studio\studio.exe");
    assert!(same_path(&run_target(&v), exe));
    assert!(same_path(r"c:/program files/steam controller studio/STUDIO.exe", exe));
    assert_eq!(run_target(r"D:\x\studio.exe --minimized"), r"D:\x\studio.exe");
    assert!(!same_path(&run_target(r#""D:\other\studio.exe""#), exe));
}

#[test]
fn battery_notices_once_per_level_and_rearm() {
    let mut w = BatteryWatch::default();
    assert_eq!(w.update(80, false), None);
    assert_eq!(w.update(21, false), None);
    assert_eq!(w.update(20, false), Some(20));
    assert_eq!(w.update(19, false), None, "once per level");
    assert_eq!(w.update(22, false), None, "small bounce doesn't re-arm");
    assert_eq!(w.update(20, false), None);
    assert_eq!(w.update(10, false), Some(10));
    assert_eq!(w.update(5, false), None);
    // Charging re-arms both; no notices while charging.
    assert_eq!(w.update(8, true), None);
    assert_eq!(w.update(9, false), Some(10), "lowest level crossed wins");
    assert_eq!(w.update(15, false), None);
    // Starting low: one notice, for the lowest level.
    let mut w = BatteryWatch::default();
    assert_eq!(w.update(7, false), Some(10));
    assert_eq!(w.update(19, false), None, "20 counts as shown");
    // Climbing well above re-arms.
    assert_eq!(w.update(30, false), None);
    assert_eq!(w.update(18, false), Some(20));
}

#[test]
fn link_notices_are_debounced() {
    let t0 = Instant::now();
    let s = |ms: u64| t0 + Duration::from_millis(ms);
    let mut c = CableWatch::default();
    let puck = Some(Transport::Puck { slot: 0 });
    assert!(!c.update(false, puck), "not charging");
    assert!(c.update(true, puck), "plugged in while on the puck: tell once");
    assert!(!c.update(true, puck), "only once");
    assert!(!c.update(true, Some(Transport::Wired)), "now on the cable");
    assert!(c.update(true, Some(Transport::Bluetooth)), "wireless again while charging: tell again");
    assert!(!c.update(false, puck));
    assert!(c.update(true, puck), "plugged in again");

    let mut w = LinkWatch::default();
    // Never connected: nothing.
    assert_eq!(w.update(s(0), false), None);
    assert_eq!(w.update(s(10_000), false), None);
    // First connect: no notice.
    assert_eq!(w.update(s(10_250), true), None);
    assert_eq!(w.update(s(13_000), true), None);
    // A 1 s blip: nothing at all.
    assert_eq!(w.update(s(14_000), false), None);
    assert_eq!(w.update(s(15_000), true), None);
    assert_eq!(w.update(s(18_000), true), None);
    // Real loss: "lost" once after 4 s, then "back" after 2 s connected.
    assert_eq!(w.update(s(20_000), false), None);
    assert_eq!(w.update(s(23_750), false), None);
    assert_eq!(w.update(s(24_000), false), Some(LinkNotice::Lost));
    assert_eq!(w.update(s(30_000), false), None);
    assert_eq!(w.update(s(31_000), true), None);
    assert_eq!(w.update(s(32_500), true), None);
    assert_eq!(w.update(s(33_000), true), Some(LinkNotice::Back));
    assert_eq!(w.update(s(40_000), true), None);
    // Lost again within 30 s of the last "lost": suppressed, and no "back" either.
    assert_eq!(w.update(s(41_000), false), None);
    assert_eq!(w.update(s(46_000), false), None);
    assert_eq!(w.update(s(47_000), true), None);
    assert_eq!(w.update(s(50_000), true), None);
    // Later losses notify again.
    assert_eq!(w.update(s(90_000), false), None);
    assert_eq!(w.update(s(94_000), false), Some(LinkNotice::Lost));
}

#[test]
fn tooltips() {
    assert_eq!(tooltip(false, Some((50, false)), false), "Steam Controller Studio\nController not connected");
    assert_eq!(tooltip(true, Some((76, false)), false), "Steam Controller Studio\nBattery 76%");
    assert_eq!(tooltip(true, Some((40, true)), true), "Steam Controller Studio\nBattery 40%, charging\nRemaps paused");
    assert!(tooltip(true, None, true).len() < 128);
}

#[test]
fn default_settings() {
    let s: SystemSettings = serde_json::from_str("{}").unwrap();
    assert!(s.close_to_tray && s.start_minimized && s.notices);
}
