//! Haptic audio: load an uploaded file, then stream it to the grip motors and/or play its
//! melody on the trackpads (0x83 tones).
//!
//! Owns [`AudioState`]: the decoded file of the Haptic audio tab and the one [`GripPlayer`]
//! that everything streaming to the grips goes through. Starting a new clip stops the one
//! playing (retrigger), so saved snippets fired from buttons (`features/snippets.rs`) feel
//! immediate. Playback runs on its own thread with its own HID handles (`hid_shared`) and
//! reports through the `audio-progress` and `audio-done` events.

use haptic_audio::{ChainKind, ClarityOptions, Encoding, MelodyOptions, Pcm, PrepareOptions, Routing};
use triton_hid::haptics::{Grips, PadFrame, PushKind, SampleFormat, StartGate, StreamMode, StreamOptions, StreamStats, ToneStart, ToneStats};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::ipc::{InvokeBody, Request};
use tauri::{AppHandle, Emitter, Manager, State};
use triton_hid::device::Transport;

/// Longest file we accept; keeps memory and prep time sane.
const MAX_SECONDS: f64 = 600.0;
/// Number of bars in the waveform preview.
const PEAK_BUCKETS: usize = 600;

#[derive(Default)]
pub struct AudioState {
    loaded: Mutex<Option<Arc<Pcm>>>,
    pub(crate) player: GripPlayer,
}

impl AudioState {
    /// True while a clip is streaming to the motors.
    pub fn is_playing(&self) -> bool {
        self.player.playing.load(Ordering::Relaxed)
    }

    /// The file loaded in the Haptic audio tab.
    pub(crate) fn loaded(&self) -> Option<Arc<Pcm>> {
        self.loaded.lock().unwrap().clone()
    }

    fn set_loaded(&self, pcm: Pcm) {
        *self.loaded.lock().unwrap() = Some(Arc::new(pcm));
    }

    /// Lets go of the loaded file. A playback or snippet save already running keeps its own
    /// `Arc` (taken when it started), so the samples are freed when the last of them ends.
    fn release(&self) {
        *self.loaded.lock().unwrap() = None;
    }
}

/// One stream to the motors at a time; a new one stops the old one.
///
/// Each job gets its own stop flag. [`GripPlayer::preempt`] raises the current job's flag and
/// installs a new one; the job's thread then waits for [`GripPlayer::run`] (held by whoever is
/// streaming, released within one packet of its flag going up) and gives up if it was
/// superseded meanwhile. So rapid retriggers never overlap and never queue up.
#[derive(Default)]
pub struct GripPlayer {
    current: Mutex<Arc<AtomicBool>>,
    run: Mutex<()>,
    playing: Arc<AtomicBool>,
}

impl GripPlayer {
    /// Stops whatever is playing (or about to start) and returns the stop flag for a new job.
    pub fn preempt(&self) -> Arc<AtomicBool> {
        let flag = Arc::new(AtomicBool::new(false));
        let old = std::mem::replace(&mut *self.current.lock().unwrap(), flag.clone());
        old.store(true, Ordering::SeqCst);
        flag
    }

    pub fn stop(&self) {
        self.current.lock().unwrap().store(true, Ordering::SeqCst);
    }

    /// Call from the job's thread: waits until the previous job has let go of the motors.
    /// `None` if this job was stopped or superseded while waiting.
    pub fn begin<'a>(&'a self, stop: &AtomicBool) -> Option<PlayingGuard<'a>> {
        let run = self.run.lock().unwrap_or_else(|e| e.into_inner());
        if stop.load(Ordering::SeqCst) {
            return None;
        }
        self.playing.store(true, Ordering::SeqCst);
        Some(PlayingGuard { _run: run, playing: &self.playing })
    }
}

/// Held while a job streams; clears the "playing" flag when dropped.
pub struct PlayingGuard<'a> {
    _run: std::sync::MutexGuard<'a, ()>,
    playing: &'a AtomicBool,
}

impl Drop for PlayingGuard<'_> {
    fn drop(&mut self) {
        self.playing.store(false, Ordering::SeqCst);
    }
}

/// "left" | "right" | "stereo" | anything else (both, mono) -> routing and the grips it uses.
pub(crate) fn routing_of(name: &str) -> (Routing, Grips) {
    match name {
        "left" => (Routing::Left, Grips::Left),
        "right" => (Routing::Right, Grips::Right),
        "stereo" => (Routing::Stereo, Grips::Both),
        _ => (Routing::BothMono, Grips::Both),
    }
}

/// The bass cut actually used and the DSP chain, from the UI's "Sound" and "Bass cut".
pub(crate) fn chain_of(chain: Option<&str>, bass_cut: Option<f32>, rate: u32) -> (f32, ChainKind) {
    let legacy = chain == Some("legacy");
    let bass = bass_cut.unwrap_or(if legacy { 150.0 } else { 300.0 }).clamp(0.0, 1000.0);
    let kind = if legacy {
        ChainKind::Legacy
    } else {
        // The clarity high-pass is clamped to 150..600 Hz by the chain.
        ChainKind::Clarity(ClarityOptions { hpf_hz: bass.max(150.0) as f64, ..ClarityOptions::for_rate(rate) })
    };
    (bass, kind)
}

pub(crate) fn encoding_of(mode: StreamMode) -> Encoding {
    match mode.format {
        SampleFormat::S16 => Encoding::Pcm16,
        _ => Encoding::Ulaw,
    }
}

#[derive(Serialize)]
pub struct AudioInfo {
    name: String,
    duration_secs: f64,
    channels: usize,
    rate: u32,
    /// Max |sample| per bucket, 0..1, for drawing the waveform.
    peaks: Vec<f32>,
}

/// Raw file bytes in the request body; file name (URI-encoded) in the `x-filename` header.
#[tauri::command]
pub async fn load_audio(request: Request<'_>, state: State<'_, AudioState>) -> Result<AudioInfo, String> {
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err("expected the file's bytes".into());
    };
    let name = request
        .headers()
        .get("x-filename")
        .and_then(|v| v.to_str().ok())
        .map(percent_decode)
        .unwrap_or_else(|| "audio".into());
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    let bytes = bytes.clone();
    let pcm = tauri::async_runtime::spawn_blocking(move || haptic_audio::decode(bytes, ext.as_deref()))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("{e:#}"))?;
    if pcm.duration_secs() > MAX_SECONDS {
        return Err(format!(
            "That file is {:.0} minutes long. Please use a clip under {:.0} minutes.",
            pcm.duration_secs() / 60.0,
            MAX_SECONDS / 60.0
        ));
    }
    let info = AudioInfo {
        name,
        duration_secs: pcm.duration_secs(),
        channels: pcm.channels,
        rate: pcm.rate,
        peaks: peaks(&pcm),
    };
    state.set_loaded(pcm);
    Ok(info)
}

/// Frees the decoded file (the UI calls it when the Haptic audio page is left and nothing is
/// playing or saving). The UI keeps the waveform and loads the file again when it's needed.
#[tauri::command]
pub fn unload_audio(state: State<'_, AudioState>) {
    state.release();
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayRequest {
    /// "left" | "right" | "both" | "stereo"
    routing: String,
    /// "auto" | "8000" | "4000" | "pcm16"
    quality: String,
    gain: f32,
    /// High-pass cutoff in Hz; None = default.
    bass_cut: Option<f32>,
    /// "clarity" (default) | "legacy"
    chain: Option<String>,
    /// Trackpads: "off" (default) | "melody" (two tone voices).
    pads: Option<String>,
    /// Stream PCM to the grip motors (default true).
    grips: Option<bool>,
    start_secs: f64,
    end_secs: Option<f64>,
}

#[derive(Clone, Serialize)]
struct Progress {
    /// 0..1 through the selected section.
    progress: f32,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Done {
    ok: bool,
    message: String,
    rate: u32,
    underruns: u32,
}

#[derive(Serialize)]
pub struct PlayInfo {
    /// Grip sample rate (0 when the grips are off).
    rate: u32,
    /// "16-bit" | "8-bit" | ""
    bits: &'static str,
    /// "" or " on both grips"
    grips: &'static str,
    /// True when the trackpads play the melody.
    pads: bool,
    /// Ready-made status line, e.g. "Playing at 8 kHz, 16-bit on both grips + trackpad melody…".
    status: String,
}

/// Starts playback in the background; emits `audio-progress` and finally `audio-done`.
#[tauri::command]
pub fn play_audio(
    app: AppHandle,
    req: PlayRequest,
    state: State<'_, AudioState>,
) -> Result<PlayInfo, String> {
    let pcm = state.loaded().ok_or("Load an audio file first.")?;
    let (path, transport) = crate::hid_shared::active(&app)?;
    let use_grips = req.grips.unwrap_or(true);
    let use_pads = req.pads.as_deref() == Some("melody");
    if !use_grips && !use_pads {
        return Err("Both grips and trackpads are off. Turn one of them on.".into());
    }
    let (routing, grips) = routing_of(&req.routing);
    let wired = matches!(transport, Transport::Wired);
    let both = grips == Grips::Both;
    // Measured on hardware: wired carries 16-bit 8 kHz on
    // both grips; the puck is clean at ~130 reports/s (one grip 8 kHz, two grips 4 kHz).
    let mode = match req.quality.as_str() {
        "8000" => mono_or_stereo(SampleFormat::ULaw, 8000, grips),
        "4000" => mono_or_stereo(SampleFormat::ULaw, 4000, grips),
        "pcm16" if wired => mono_or_stereo(SampleFormat::S16, 8000, grips),
        "pcm16" if both && use_grips => {
            return Err("Over the wireless puck, 16-bit fits only one grip. Pick Left grip or Right grip,                         plug in the USB cable, or use Auto."
                .into())
        }
        "pcm16" => mono_or_stereo(SampleFormat::S16, 4000, grips),
        // "auto", and anything unknown.
        _ => StreamMode::auto(transport, grips),
    };
    let (encoding, rate) = (encoding_of(mode), mode.rate);
    // Pad tone updates: 100/s wired; 50/s over the puck (~130 reports/s budget, shared with
    // the grip stream when both run).
    let hop_ms: u32 = if wired { 10 } else { 20 };
    let (bass, kind) = chain_of(req.chain.as_deref(), req.bass_cut, rate);
    let opts = PrepareOptions {
        rate,
        encoding,
        bass_cut_hz: bass,
        routing,
        gain: req.gain.clamp(0.1, 4.0),
        start_secs: req.start_secs.max(0.0),
        max_secs: req.end_secs.map(|e| (e - req.start_secs).max(0.05)),
    };
    // Stops anything already playing (a snippet fired from a button, or an earlier play).
    let stop = state.player.preempt();
    let shown_rate = if use_grips { rate } else { 0 };

    std::thread::spawn(move || {
        let audio = app.state::<AudioState>();
        let Some(_playing) = audio.player.begin(&stop) else {
            let _ = app.emit("audio-done", Done { ok: true, message: "Stopped.".into(), rate: shown_rate, underruns: 0 });
            return;
        };
        type Outcome = (Option<anyhow::Result<StreamStats>>, Option<anyhow::Result<ToneStats>>);
        let result = (|| -> anyhow::Result<Outcome> {
            let melody = use_pads.then(|| {
                let m = haptic_audio::melody::analyze(&pcm, opts.start_secs, opts.max_secs, &MelodyOptions::with_hop(hop_ms));
                m.frames.iter().map(|f| PadFrame { left: f.left, right: f.right }).collect::<Vec<_>>()
            });
            let clip = if use_grips { Some(haptic_audio::prepare_with(&pcm, &opts, &kind)?) } else { None };
            // One handle per thread: the grip stream here, the pad tones on their own.
            let grip_dev = if use_grips { Some(crate::hid_shared::open(&path)?) } else { None };
            let pad_dev = if use_pads { Some(crate::hid_shared::open(&path)?) } else { None };
            let gate = StartGate::new();
            let hop = Duration::from_millis(hop_ms as u64);
            let emit = |p: f32| {
                let _ = app.emit("audio-progress", Progress { progress: p });
            };
            Ok(std::thread::scope(|s| {
                let tones = melody.zip(pad_dev).map(|(frames, dev)| {
                    let start = if use_grips { ToneStart::Gate(gate.clone()) } else { ToneStart::Now };
                    let stop = &stop;
                    let emit = &emit;
                    s.spawn(move || {
                        super::raw_io::labeled("haptic audio pads", || {
                            triton_hid::haptics::play_tones(&dev, &frames, hop, start, stop, |p| {
                                if !use_grips {
                                    emit(p);
                                }
                            })
                        })
                    })
                });
                let grip = clip.zip(grip_dev).map(|(clip, dev)| {
                    let so = StreamOptions { start_gate: Some(gate.clone()), ..Default::default() };
                    let r = super::raw_io::labeled("haptic audio grips", || {
                        triton_hid::haptics::play_clip_with(&dev, mode, clip.left.as_deref(), clip.right.as_deref(), &so, &stop, emit)
                    });
                    if r.is_err() {
                        // Don't leave the pads playing on after the grips failed.
                        stop.store(true, Ordering::SeqCst);
                    }
                    r
                });
                // If the grips finished early (error), the tone thread stops via the gate or runs out.
                let tones = tones.map(|h| h.join().unwrap_or_else(|_| Err(anyhow::anyhow!("pad tone thread panicked"))));
                (grip, tones)
            }))
        })();
        let stopped = stop.load(Ordering::SeqCst);
        let done = match result {
            Err(e) => Done { ok: false, message: format!("{e:#}"), rate: shown_rate, underruns: 0 },
            Ok((grip, tones)) => {
                let mut ok = true;
                let mut underruns = 0;
                let mut msg = match grip {
                    None => String::new(),
                    Some(Err(e)) => {
                        ok = false;
                        format!("{e:#}")
                    }
                    Some(Ok(_)) if stopped => "Stopped.".into(),
                    Some(Ok(s)) if s.underruns == 0 => "Played cleanly.".into(),
                    Some(Ok(s)) => {
                        underruns = s.underruns;
                        format!(
                            "Played with {} short dropout{}.{}",
                            s.underruns,
                            if s.underruns == 1 { "" } else { "s" },
                            if wired { "" } else if rate == 8000 { " Try Smooth (4 kHz), or plug in the USB cable." } else { " Try moving closer to the puck, or plug in the USB cable." }
                        )
                    }
                };
                let pad_note = match tones {
                    None => String::new(),
                    Some(Err(e)) => {
                        if !use_grips {
                            ok = false;
                        }
                        format!("Trackpads: {e:#}")
                    }
                    Some(Ok(t)) if t.not_started => "Trackpads didn't start.".into(),
                    Some(Ok(_)) if !use_grips && stopped => "Stopped.".into(),
                    Some(Ok(t)) if t.write_errors > 0 => format!("Trackpad melody played with {} dropped update{}.", t.write_errors, if t.write_errors == 1 { "" } else { "s" }),
                    Some(Ok(_)) if !use_grips => "Trackpad melody played.".into(),
                    Some(Ok(_)) if stopped => String::new(),
                    Some(Ok(_)) => "Trackpad melody played too.".into(),
                };
                if !pad_note.is_empty() {
                    if !msg.is_empty() {
                        msg.push(' ');
                    }
                    msg.push_str(&pad_note);
                }
                Done { ok, message: msg, rate: shown_rate, underruns }
            }
        };
        drop(_playing);
        let _ = app.emit("audio-done", done);
    });
    let bits = if !use_grips { "" } else if encoding == Encoding::Pcm16 { "16-bit" } else { "8-bit" };
    let grips_text = if use_grips && both { " on both grips" } else { "" };
    let status = match (use_grips, use_pads) {
        (true, true) => format!("Playing at {} kHz, {bits}{grips_text} + trackpad melody…", rate as f32 / 1000.0),
        (true, false) => format!("Playing at {} kHz, {bits}{grips_text}…", rate as f32 / 1000.0),
        _ => format!("Playing the melody on the trackpads ({} updates/s)…", 1000 / hop_ms),
    };
    Ok(PlayInfo { rate: shown_rate, bits, grips: grips_text, pads: use_pads, status })
}

/// One grip: 0x87 mono push. Both grips: 0x88 stereo push on side 2.
fn mono_or_stereo(format: SampleFormat, rate: u32, grips: Grips) -> StreamMode {
    let push = if grips == Grips::Both { PushKind::Stereo } else { PushKind::Mono };
    StreamMode::new(format, rate, grips, push).expect("valid stream mode")
}

#[tauri::command]
pub fn stop_audio(state: State<'_, AudioState>) {
    state.player.stop();
}

fn peaks(pcm: &Pcm) -> Vec<f32> {
    let frames = pcm.frames();
    let per = (frames / PEAK_BUCKETS).max(1);
    let mut out: Vec<f32> = (0..frames.div_ceil(per))
        .map(|b| {
            let s = b * per * pcm.channels;
            let e = ((b + 1) * per * pcm.channels).min(pcm.samples.len());
            pcm.samples[s..e].iter().fold(0f32, |m, x| m.max(x.abs()))
        })
        .collect();
    let max = out.iter().cloned().fold(0f32, f32::max);
    if max > 0.0 {
        out.iter_mut().for_each(|v| *v /= max);
    }
    out
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pcm(frames: usize) -> Pcm {
        Pcm { samples: vec![0.25; frames * 2], channels: 2, rate: 48_000 }
    }

    #[test]
    fn release_frees_the_clip_once_nothing_uses_it() {
        let state = AudioState::default();
        assert!(state.loaded().is_none());
        state.set_loaded(pcm(1000));
        let weak = Arc::downgrade(&state.loaded().unwrap());
        state.release();
        assert!(state.loaded().is_none());
        assert!(weak.upgrade().is_none(), "no other owner: the samples are freed at once");
        state.release(); // twice is fine
        state.set_loaded(pcm(20));
        assert_eq!(state.loaded().unwrap().frames(), 20, "and a file can be loaded again");

        // Released while a job runs: the job keeps the clip.
        state.set_loaded(pcm(1000));
        // A playback / snippet save takes its own Arc when it starts.
        let job = state.loaded().unwrap();
        let weak = Arc::downgrade(&job);
        state.release();
        assert!(state.loaded().is_none(), "new plays/saves need the file loaded again");
        assert_eq!(job.frames(), 1000, "the running job still has every sample");
        drop(job);
        assert!(weak.upgrade().is_none(), "freed when the job ends");
    }

    #[test]
    fn percent_decode_handles_utf8_and_plain() {
        assert_eq!(percent_decode("my%20clip.mp3"), "my clip.mp3");
        assert_eq!(percent_decode("caf%C3%A9.wav"), "café.wav");
        assert_eq!(percent_decode("100%"), "100%");
    }
}
