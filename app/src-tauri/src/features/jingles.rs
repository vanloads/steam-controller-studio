//! Trackpad jingles: short designed sine-tone melodies on the two trackpad actuators.
//!
//! Owns the built-in jingles ([`presets`]) and their player. [`play_jingle_by_id`] (the
//! `play_jingle` command and `Jingle:<id>` binding outputs) plays on a background thread with
//! its own HID handle and returns at once; a new jingle replaces the one playing.
//!
//! Hardware facts (verified by ear): 0x83 sine tones, loudest near 280 Hz, clean 250-1100 Hz,
//! gain -30..+6 dB, re-sending every 10 ms is click-free. Envelopes are made by re-sending the
//! tone with a stepped gain every 10 ms: 2-step attack, exponential decay, then stop (-128).

use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::AppHandle;
use triton_hid::haptics::{lfo_tone, SIDE_LEFT_PAD, SIDE_RIGHT_PAD};

pub const STEP_MS: u32 = 10;
pub const MAX_GAIN_DB: i8 = 6;
const MIN_GAIN_DB: i8 = -30;
const STOP_GAIN: i8 = -128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pad {
    Left,
    Right,
    Both,
}

#[derive(Debug, Clone, Copy)]
pub struct Note {
    pub pad: Pad,
    pub freq_hz: u16,
    pub start_ms: u32,
    pub dur_ms: u32,
    /// Peak gain; the renderer clamps to [-30, +6].
    pub gain_db: i8,
}

#[derive(Debug, Clone)]
pub struct Jingle {
    pub id: &'static str,
    pub name: &'static str,
    pub notes: Vec<Note>,
}

impl Jingle {
    pub fn duration_ms(&self) -> u32 {
        self.notes.iter().map(|n| n.start_ms + n.dur_ms).max().unwrap_or(0)
    }
}

/// One 0x83 write at `t_ms`. `gain_db == -128` means stop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Event {
    pub t_ms: u32,
    pub side: u8,
    pub gain_db: i8,
    pub freq_hz: u16,
}

/// Loudness compensation: the pads are loudest near 280 Hz, so notes above ~330 Hz get
/// +2..+4 dB (more the higher they are).
fn comp(freq_hz: u16) -> i8 {
    if freq_hz <= 330 {
        return 0;
    }
    let oct = (freq_hz as f32 / 280.0).log2();
    (2.0 + 2.0 * oct).clamp(2.0, 4.0).round() as i8
}

fn note(pad: Pad, freq_hz: u16, start_ms: u32, dur_ms: u32) -> Note {
    Note { pad, freq_hz, start_ms, dur_ms, gain_db: comp(freq_hz) }
}

fn sides(p: Pad) -> &'static [u8] {
    match p {
        Pad::Left => &[SIDE_LEFT_PAD],
        Pad::Right => &[SIDE_RIGHT_PAD],
        Pad::Both => &[SIDE_LEFT_PAD, SIDE_RIGHT_PAD],
    }
}

/// Render to a time-sorted list of writes: 2-step attack (-10 dB, then peak), exponential decay
/// (tau 80-150 ms), stop at the end of the note.
pub fn render(j: &Jingle) -> Vec<Event> {
    let mut ev = Vec::new();
    for n in &j.notes {
        let peak = n.gain_db.clamp(MIN_GAIN_DB, MAX_GAIN_DB) as f32;
        let tau = (n.dur_ms as f32 * 0.6).clamp(80.0, 150.0);
        let steps = (n.dur_ms / STEP_MS).max(1);
        for &side in sides(n.pad) {
            for i in 0..steps {
                let g = if i == 0 { peak - 10.0 } else { peak - 8.686 * ((i - 1) * STEP_MS) as f32 / tau };
                let g = g.round().clamp(MIN_GAIN_DB as f32, peak) as i8;
                ev.push(Event { t_ms: n.start_ms + i * STEP_MS, side, gain_db: g, freq_hz: n.freq_hz });
            }
            ev.push(Event { t_ms: n.start_ms + steps * STEP_MS, side, gain_db: STOP_GAIN, freq_hz: n.freq_hz });
        }
    }
    ev.sort_by_key(|e| (e.t_ms, e.gain_db != STOP_GAIN)); // stops before starts at equal time
    ev
}

use Pad::{Both as B, Left as L, Right as R};

pub fn presets() -> Vec<Jingle> {
    let n = note;
    vec![
        // C4 G4 C5 rising on the left, C6 octave on the right, then both pads on C5.
        Jingle { id: "startup", name: "Startup", notes: vec![
            n(L, 262, 0, 130), n(L, 392, 140, 130), n(L, 523, 280, 130), n(R, 1047, 280, 130),
            n(B, 523, 430, 450)] },
        Jingle { id: "shutdown", name: "Shutdown", notes: vec![
            n(L, 523, 0, 130), n(L, 392, 140, 130), n(L, 262, 280, 150), n(R, 523, 280, 150),
            n(B, 262, 450, 400)] },
        Jingle { id: "connected", name: "Connected", notes: vec![
            n(L, 392, 0, 110), n(R, 587, 120, 300)] },
        Jingle { id: "ping", name: "Ping", notes: vec![n(B, 784, 0, 200)] },
        Jingle { id: "success", name: "Success", notes: vec![
            n(L, 523, 0, 100), n(R, 659, 100, 100), n(L, 784, 200, 100), n(B, 1047, 300, 420)] },
        Jingle { id: "error", name: "Error", notes: vec![
            n(B, 349, 0, 160), n(B, 262, 190, 420)] },
        Jingle { id: "low_battery", name: "Low battery", notes: vec![
            n(B, 440, 0, 120), n(B, 349, 160, 120), n(B, 262, 320, 340)] },
        Jingle { id: "notification", name: "Notification", notes: vec![
            n(L, 659, 0, 100), n(R, 880, 110, 280)] },
        // Short pulse-train character: quick notes with gaps, own melody (D major cell).
        Jingle { id: "valve_style", name: "Valve-style pulses", notes: vec![
            n(L, 587, 0, 70), n(R, 740, 110, 70), n(L, 880, 220, 70), n(R, 740, 330, 70),
            n(L, 880, 440, 70), n(R, 1175 - 125, 550, 300)] },
        // C4 to C6 major scale, alternating pads, loudness-compensated by comp().
        Jingle { id: "clarity_scale", name: "Clarity scale (C4-C6)", notes: {
            let f = [262u16, 294, 330, 349, 392, 440, 494, 523, 587, 659, 698, 784, 880, 988, 1047];
            f.iter().enumerate().map(|(i, &fr)| {
                let last = i == f.len() - 1;
                n(if i % 2 == 0 { L } else { R }, fr, i as u32 * 220, if last { 450 } else { 200 })
            }).collect() } },
    ]
}

// ---- player ----

static CURRENT: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);

fn spin_until(t: Instant, stop: &AtomicBool) {
    loop {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let now = Instant::now();
        if now >= t {
            return;
        }
        let left = t - now;
        if left > Duration::from_millis(4) {
            std::thread::sleep(left - Duration::from_millis(3));
        } else {
            std::hint::spin_loop();
        }
    }
}

fn run(path: std::ffi::CString, events: Vec<Event>, stop: Arc<AtomicBool>) {
    let Ok(dev) = crate::hid_shared::open(&path) else { return };
    let t0 = Instant::now();
    for e in events {
        spin_until(t0 + Duration::from_millis(e.t_ms as u64), &stop);
        if stop.load(Ordering::Relaxed) {
            break;
        }
        // Tone length 40 ms: if we die mid-note the pad falls silent by itself.
        let dur = if e.gain_db == STOP_GAIN { 0 } else { 40 };
        let _ = super::raw_io::write(&dev, "jingle", &lfo_tone(e.side, e.gain_db, e.freq_hz, dur, 0, 0));
    }
    for side in [SIDE_LEFT_PAD, SIDE_RIGHT_PAD] {
        let _ = super::raw_io::write(&dev, "jingle", &lfo_tone(side, STOP_GAIN, 440, 0, 0, 0));
    }
}

/// Play a jingle by id on the active controller (background thread, returns immediately).
pub fn play_jingle_by_id(app: &AppHandle, id: &str) -> Result<(), String> {
    let j = presets().into_iter().find(|j| j.id == id).ok_or_else(|| format!("Unknown jingle '{id}'."))?;
    let (path, _) = crate::hid_shared::active(app)?;
    let stop = Arc::new(AtomicBool::new(false));
    if let Some(old) = CURRENT.lock().unwrap().replace(stop.clone()) {
        old.store(true, Ordering::Relaxed);
    }
    let events = render(&j);
    std::thread::spawn(move || run(path, events, stop));
    Ok(())
}

#[derive(Serialize)]
pub struct JingleInfo {
    id: &'static str,
    name: &'static str,
    duration_ms: u32,
}

#[tauri::command]
pub fn list_jingles() -> Vec<JingleInfo> {
    presets().iter().map(|j| JingleInfo { id: j.id, name: j.name, duration_ms: j.duration_ms() }).collect()
}

#[tauri::command]
pub fn play_jingle(app: AppHandle, id: String) -> Result<(), String> {
    play_jingle_by_id(&app, &id)
}

/// Stops the jingle that is playing (its thread silences both pads on the way out).
#[tauri::command]
pub fn stop_jingle() {
    if let Some(s) = CURRENT.lock().unwrap().take() {
        s.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gains_bounded_and_ids_unique() {
        let ps = presets();
        assert!(ps.len() >= 9);
        for (i, j) in ps.iter().enumerate() {
            assert!(ps.iter().skip(i + 1).all(|k| k.id != j.id));
            for e in render(j) {
                assert!(e.gain_db == STOP_GAIN || (MIN_GAIN_DB..=MAX_GAIN_DB).contains(&e.gain_db), "{}", j.id);
            }
            for n in &j.notes {
                assert!((262..=1050).contains(&n.freq_hz), "{} {}", j.id, n.freq_hz);
            }
        }
    }

    #[test]
    fn every_note_ends_with_stop_and_pads_never_overlap() {
        for j in presets() {
            let ev = render(&j);
            for side in [0u8, 1] {
                let mut on = false;
                for e in ev.iter().filter(|e| e.side == side) {
                    if e.gain_db == STOP_GAIN {
                        assert!(on, "{}: stop without note", j.id);
                        on = false;
                    } else {
                        on = true;
                    }
                }
                assert!(!on, "{}: pad {side} left sounding", j.id);
            }
            for (a, n) in j.notes.iter().enumerate() {
                for m in j.notes.iter().skip(a + 1) {
                    if sides(n.pad).iter().any(|s| sides(m.pad).contains(s)) {
                        assert!(n.start_ms + n.dur_ms <= m.start_ms || m.start_ms + m.dur_ms <= n.start_ms, "{} overlap", j.id);
                    }
                }
            }
        }
    }

    #[test]
    fn timing_and_envelope() {
        let j = Jingle { id: "t", name: "t", notes: vec![Note { pad: Pad::Left, freq_hz: 440, start_ms: 50, dur_ms: 200, gain_db: 4 }] };
        let ev = render(&j);
        assert_eq!(ev.first().unwrap().t_ms, 50);
        assert_eq!(ev.last().unwrap().t_ms, 250);
        assert_eq!(ev.last().unwrap().gain_db, STOP_GAIN);
        assert_eq!(ev.len(), 21);
        assert!(ev[0].gain_db < ev[1].gain_db); // attack
        assert!(ev[19].gain_db < ev[1].gain_db); // decay
        assert!(ev.windows(2).all(|w| w[0].t_ms <= w[1].t_ms));
        let hot = Jingle { id: "h", name: "h", notes: vec![Note { pad: Pad::Both, freq_hz: 800, start_ms: 0, dur_ms: 100, gain_db: 20 }] };
        assert!(render(&hot).iter().all(|e| e.gain_db <= 6));
    }
}
