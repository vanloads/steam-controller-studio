//! Haptic output reports (interrupt OUT on the controller collection): trackpad clicks and
//! tones, and PCM streaming to the grip motors.
//!
//! Report layouts come from SDL's `controller_structs.h` ("Triton Output Report Haptic
//! Messages"): 0x80 rumble (in `state`), 0x81 pulse, 0x82 command, 0x83 LFO tone, 0x84 log
//! sweep, 0x85 script. Only 0x82, 0x83 and the stream reports 0x86-0x88 are built here; the
//! destructive feature commands (bootloader 0x90, reboot 0x95, factory reset 0x86, turn off
//! 0x9F) are deliberately absent.
//!
//! Sides for 0x82: VERIFIED by feel 2026-11-21, 0 = left trackpad, 1 = right trackpad.
//!
//! Streaming, VERIFIED on hardware 2026-11-22:
//! - 0x86 `[0x86, op, side, param]`: op 2 = configure (answered by 0x44 status 0x20 "config
//!   accepted"), op 1 = stop. Sides 0 = left grip, 1 = right grip, 2 = both; 3-5 are refused.
//! - 0x87 mono push: t=0 left, t=4 right, 62 sample bytes. 0x88 stereo push on side 2:
//!   [1]=len, left at [2..2+len), right at [33..33+len); len 31 for 8-bit, 30 for s16.
//! - 0x44 feedback status bits: 0x01 overrun, 0x02 underrun, 0x04 low, 0x08 high (buffer
//!   full), 0x20 config accepted.
//! - Wired: s16 8 kHz on both grips via 0x88 is clean (533 reports/s) but runs into the
//!   "high" flag with naive wall-clock pacing, so the engine trims its clock and backs off.
//! - Puck: ~130 reports/s clean, ~260/s marginal. Best: one grip u-law 8k, two grips u-law 4k.
//!
//! Bluetooth throughput is UNMEASURED; it is treated like the puck.

use crate::device::Transport;
use hidapi::HidDevice;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Left trackpad actuator (0x82/0x83 side byte). VERIFIED by feel.
pub const SIDE_LEFT_PAD: u8 = 0;
/// Right trackpad actuator. VERIFIED by feel.
pub const SIDE_RIGHT_PAD: u8 = 1;

/// 0x83 HAPTIC_LFO_TONE: a sine tone on one actuator.
pub fn lfo_tone(side: u8, gain_db: i8, freq_hz: u16, duration_ms: u16, lfo_hz: u16, lfo_depth: u8) -> Vec<u8> {
    let mut r = vec![0x83, side, gain_db as u8];
    r.extend_from_slice(&freq_hz.to_le_bytes());
    r.extend_from_slice(&duration_ms.to_le_bytes());
    r.extend_from_slice(&lfo_hz.to_le_bytes());
    r.push(lfo_depth);
    r
}

/// Built-in waveforms of 0x82 HAPTIC_COMMAND (SDL `haptic_type_t`: 0 off, 1 tick, 2 click,
/// 3 tone, 4 rumble, 5 noise, 6 script, 7 log sweep). Only the two short ones are exposed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Waveform {
    /// Command 1. VERIFIED to be felt as a crisp click.
    #[default]
    Tick,
    /// Command 2. Named "click" by Valve; UNTESTED on hardware.
    Click,
}

/// 0x82 HAPTIC_COMMAND: one built-in waveform on one actuator, at `gain_db`.
pub fn command(side: u8, wave: Waveform, gain_db: i8) -> Vec<u8> {
    let cmd = match wave {
        Waveform::Tick => 1,
        Waveform::Click => 2,
    };
    vec![0x82, side, cmd, gain_db as u8]
}

/// 0x82 HAPTIC_COMMAND with command 1 (Valve calls it TICK): one short click. VERIFIED felt.
pub fn click(side: u8, gain_db: i8) -> Vec<u8> {
    command(side, Waveform::Tick, gain_db)
}

/// 0x86 side bytes and 0x87 push targets for the grip motors.
const CFG_LEFT: u8 = 0;
const CFG_RIGHT: u8 = 1;
const CFG_BOTH: u8 = 2;
const PUSH_LEFT: u8 = 0;
const PUSH_RIGHT: u8 = 4;
const ULAW_SILENCE: u8 = 0xFF;

/// 0x86 STREAM_CONFIGURE, op 1 (stop).
fn stream_stop(side: u8) -> [u8; 4] {
    [0x86, 1, side, 0]
}

#[derive(Debug, Default, Clone, serde::Serialize)]
pub struct StreamStats {
    pub reports_sent: u32,
    pub write_errors: u32,
    pub underruns: u32,
    pub overruns: u32,
    pub config_accepted: bool,
    /// 0x44 status 0x08 ("high", buffer full) events.
    pub high: u32,
    /// 0x44 status 0x04 ("low") events.
    pub low: u32,
    /// Packets delayed by one period in response to "high" or overrun.
    pub backoffs: u32,
    /// Packets that carried a decay tail because the source had no data (or the clip ended).
    pub concealed: u32,
    /// Times the send clock fell so far behind it was reset (a host stall).
    pub resyncs: u32,
    /// Worst lateness of a packet against its due time after pre-roll, ms.
    pub max_lateness_ms: f64,
    /// Clock-trim factor at the end (1.0 = nominal; >1 = we were sending slower).
    pub final_trim: f64,
}

/// Sample format on the wire (0x86 param = 4 x format index + rate index).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SampleFormat {
    /// Signed 16-bit little-endian.
    S16,
    /// Signed 8-bit.
    S8,
    /// G.711 mu-law.
    ULaw,
}

impl SampleFormat {
    pub fn bytes_per_sample(self) -> usize {
        match self {
            SampleFormat::S16 => 2,
            _ => 1,
        }
    }

    /// Byte value that decodes to silence (padding).
    pub fn silence(self) -> u8 {
        match self {
            SampleFormat::ULaw => ULAW_SILENCE,
            _ => 0,
        }
    }

    /// Encode one sample into `out` (`bytes_per_sample` bytes).
    pub fn put(self, s: i16, out: &mut [u8]) {
        match self {
            SampleFormat::S16 => out[..2].copy_from_slice(&s.to_le_bytes()),
            SampleFormat::S8 => out[0] = (s >> 8) as i8 as u8,
            SampleFormat::ULaw => out[0] = ulaw_encode(s),
        }
    }

    /// Decode a byte stream in this format to samples.
    pub fn decode(self, bytes: &[u8]) -> Vec<i16> {
        match self {
            SampleFormat::S16 => bytes.as_chunks::<2>().0.iter().map(|&c| i16::from_le_bytes(c)).collect(),
            SampleFormat::S8 => bytes.iter().map(|&b| ((b as i8) as i16) << 8).collect(),
            SampleFormat::ULaw => bytes.iter().map(|&b| ulaw_decode(b)).collect(),
        }
    }
}

/// Which grip motors play.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Grips {
    Left,
    Right,
    Both,
}

/// Which push report carries the samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PushKind {
    /// One 0x87 per packet (one grip).
    Mono,
    /// Two 0x87 per packet, t=0 then t=4 (both grips, side 2).
    MonoPair,
    /// One 0x88 per packet carrying both grips (side 2).
    Stereo,
}

/// A complete stream configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StreamMode {
    pub format: SampleFormat,
    /// 8000, 4000, 2000 or 1000.
    pub rate: u32,
    pub grips: Grips,
    pub push: PushKind,
}

impl StreamMode {
    pub fn new(format: SampleFormat, rate: u32, grips: Grips, push: PushKind) -> anyhow::Result<Self> {
        if ![8000, 4000, 2000, 1000].contains(&rate) {
            anyhow::bail!("stream rate must be 8000, 4000, 2000 or 1000 Hz, not {rate}");
        }
        match (grips, push) {
            (Grips::Left | Grips::Right, PushKind::Mono) | (Grips::Both, PushKind::MonoPair | PushKind::Stereo) => {}
            _ => anyhow::bail!("{push:?} push can't drive {grips:?}"),
        }
        Ok(Self { format, rate, grips, push })
    }

    /// Best verified mode for a link: wired -> s16 8 kHz (0x88 for both grips, 0x87 for
    /// one); puck/Bluetooth -> u-law 8 kHz on one grip (0x87) or u-law 4 kHz on both (0x88).
    pub fn auto(transport: Transport, grips: Grips) -> Self {
        let push = if grips == Grips::Both { PushKind::Stereo } else { PushKind::Mono };
        let (format, rate) = match (transport, grips) {
            (Transport::Wired, _) => (SampleFormat::S16, 8000),
            (_, Grips::Both) => (SampleFormat::ULaw, 4000),
            _ => (SampleFormat::ULaw, 8000),
        };
        Self { format, rate, grips, push }
    }

    /// 0x86 param byte: 0-3 s16, 4-7 s8, 8-11 u-law at 8/4/2/1 kHz.
    pub fn param(&self) -> u8 {
        let r = match self.rate {
            8000 => 0,
            4000 => 1,
            2000 => 2,
            _ => 3,
        };
        let f = match self.format {
            SampleFormat::S16 => 0,
            SampleFormat::S8 => 4,
            SampleFormat::ULaw => 8,
        };
        f + r
    }

    /// 0x86 side byte.
    pub fn config_side(&self) -> u8 {
        match self.grips {
            Grips::Left => CFG_LEFT,
            Grips::Right => CFG_RIGHT,
            Grips::Both => CFG_BOTH,
        }
    }

    /// Samples per grip carried by one packet.
    pub fn samples_per_packet(&self) -> usize {
        let bps = self.format.bytes_per_sample();
        match self.push {
            PushKind::Mono | PushKind::MonoPair => 62 / bps,
            PushKind::Stereo => stereo_len(self.format) / bps,
        }
    }

    /// Nominal time between packets.
    pub fn packet_period(&self) -> Duration {
        Duration::from_secs_f64(self.samples_per_packet() as f64 / self.rate as f64)
    }

    /// The HID reports of one packet (MonoPair: left then right; otherwise one).
    fn pack(&self, l: &[i16], r: &[i16]) -> ([u8; 64], Option<[u8; 64]>) {
        match (self.push, self.grips) {
            (PushKind::Stereo, _) => (pack_stereo(self.format, l, r), None),
            (PushKind::MonoPair, _) => (pack_mono(PUSH_LEFT, self.format, l), Some(pack_mono(PUSH_RIGHT, self.format, r))),
            (PushKind::Mono, Grips::Right) => (pack_mono(PUSH_RIGHT, self.format, r), None),
            (PushKind::Mono, _) => (pack_mono(PUSH_LEFT, self.format, l), None),
        }
    }
}

/// Per-side byte count of a 0x88 report: 31 for 8-bit formats, 30 (15 samples) for s16.
fn stereo_len(fmt: SampleFormat) -> usize {
    if fmt == SampleFormat::S16 { 30 } else { 31 }
}

/// 0x87 report: `[0x87, target, 62 sample bytes]`. Short input is padded with silence.
pub fn pack_mono(target: u8, fmt: SampleFormat, samples: &[i16]) -> [u8; 64] {
    let bps = fmt.bytes_per_sample();
    assert!(samples.len() * bps <= 62, "0x87 carries at most 62 sample bytes");
    let mut r = [fmt.silence(); 64];
    r[0] = 0x87;
    r[1] = target;
    for (i, &s) in samples.iter().enumerate() {
        fmt.put(s, &mut r[2 + i * bps..]);
    }
    r
}

/// 0x88 report: `[0x88, len, left (len bytes) @2, right (len bytes) @33]`, len = 31 (8-bit)
/// or 30 (s16, 15 samples per side). Short input is padded with silence; len is always the
/// full per-format value (the verified layout).
pub fn pack_stereo(fmt: SampleFormat, left: &[i16], right: &[i16]) -> [u8; 64] {
    let bps = fmt.bytes_per_sample();
    let len = stereo_len(fmt);
    assert!(left.len() * bps <= len && right.len() * bps <= len, "0x88 side overflow");
    let mut r = [fmt.silence(); 64];
    r[0] = 0x88;
    r[1] = len as u8;
    for (i, &s) in left.iter().enumerate() {
        fmt.put(s, &mut r[2 + i * bps..]);
    }
    for (i, &s) in right.iter().enumerate() {
        fmt.put(s, &mut r[33 + i * bps..]);
    }
    r
}

/// G.711 mu-law encoder.
fn ulaw_encode(sample: i16) -> u8 {
    const BIAS: i32 = 0x84;
    const CLIP: i32 = 32635;
    let mut s = sample as i32;
    let sign = if s < 0 {
        s = -s;
        0x80
    } else {
        0
    };
    s = s.min(CLIP) + BIAS;
    let exponent = (7 - (s.leading_zeros() as i32 - 17)).clamp(0, 7);
    let mantissa = (s >> (exponent + 3)) & 0x0F;
    !(sign | (exponent << 4) | mantissa) as u8
}

fn ulaw_decode(u: u8) -> i16 {
    let u = !u;
    let exponent = (u >> 4) & 0x07;
    let mag = (((((u & 0x0F) as i32) << 3) + 0x84) << exponent) - 0x84;
    (if u & 0x80 != 0 { -mag } else { mag }) as i16
}

/// LiveHaptics-style decay: continue from `last`, `x -= x/32` per sample.
pub fn decay_tail(last: i16, out: &mut [i16]) -> i16 {
    let mut x = last as f32;
    for s in out.iter_mut() {
        x -= x / 32.0;
        x = x.trunc();
        *s = x as i16;
    }
    x as i16
}

/// Crossfade the first (up to) 8 samples of `block` from a decay tail continuing `last`.
pub fn crossfade_in(last: i16, block: &mut [i16]) {
    let n = block.len().min(8);
    let mut tail = [0i16; 8];
    decay_tail(last, &mut tail[..n]);
    for i in 0..n {
        let w = (i + 1) as f32 / 9.0;
        block[i] = (tail[i] as f32 * (1.0 - w) + block[i] as f32 * w).round() as i16;
    }
}

/// Supplies samples to [`stream`].
pub trait PcmSource {
    /// Fill up to `left.len()` (== `right.len()`) frames. Single-grip modes read only that
    /// grip's buffer. `Some(n)` with `n` short of the length means "starved" (the engine
    /// conceals the gap); `None` means the stream is over.
    fn pull(&mut self, left: &mut [i16], right: &mut [i16]) -> Option<usize>;
    /// 0..=1 for progress reporting.
    fn progress(&self) -> f32 {
        0.0
    }
}

/// A whole clip in memory.
pub struct ClipSource {
    left: Vec<i16>,
    right: Vec<i16>,
    pos: usize,
}

impl ClipSource {
    /// From sample vectors; a missing side mirrors the other.
    pub fn new(left: Option<Vec<i16>>, right: Option<Vec<i16>>) -> Self {
        let (left, right) = match (left, right) {
            (Some(l), Some(r)) => (l, r),
            (Some(l), None) => (l.clone(), l),
            (None, Some(r)) => (r.clone(), r),
            (None, None) => (Vec::new(), Vec::new()),
        };
        Self { left, right, pos: 0 }
    }

    /// From pre-encoded bytes (as produced by `haptic_audio::prepare*`) in `fmt`.
    pub fn from_encoded(fmt: SampleFormat, left: Option<&[u8]>, right: Option<&[u8]>) -> Self {
        Self::new(left.map(|b| fmt.decode(b)), right.map(|b| fmt.decode(b)))
    }

    pub fn len(&self) -> usize {
        self.left.len().max(self.right.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl PcmSource for ClipSource {
    fn pull(&mut self, left: &mut [i16], right: &mut [i16]) -> Option<usize> {
        if self.pos >= self.len() {
            return None;
        }
        let n = left.len().min(self.len() - self.pos);
        for i in 0..n {
            left[i] = *self.left.get(self.pos + i).unwrap_or(&0);
            right[i] = *self.right.get(self.pos + i).unwrap_or(&0);
        }
        self.pos += n;
        Some(n)
    }

    fn progress(&self) -> f32 {
        if self.is_empty() { 1.0 } else { self.pos as f32 / self.len() as f32 }
    }
}

/// Packets sent back-to-back before pacing starts. Measured clean on hardware.
const PREROLL_PACKETS: u64 = 4;
/// Clock-trim bounds (LiveHaptics: 0.994..1.006). >1 = slower than nominal.
const TRIM_MIN: f64 = 0.994;
const TRIM_MAX: f64 = 1.006;
/// After a "high"/overrun back-off, ignore further "high" flags for this many packets.
const BACKOFF_HOLDOFF_PACKETS: u64 = 16;

/// Per-stream engine options.
#[derive(Debug, Clone)]
pub struct StreamOptions {
    /// How long to wait for the 0x20 "config accepted" feedback.
    pub accept_timeout: Duration,
    /// Opened with the instant the first samples should be audible (stream clock start plus
    /// the pre-roll latency), so [`play_tones`] on another thread can start in sync. Cancelled
    /// if the stream fails before starting.
    pub start_gate: Option<Arc<StartGate>>,
}

impl Default for StreamOptions {
    fn default() -> Self {
        Self { accept_timeout: Duration::from_millis(300), start_gate: None }
    }
}

/// Minimal HID I/O the engine needs; implemented for `HidDevice` (and mocks in tests).
pub trait HidLink {
    /// Called once before streaming (the `HidDevice` impl switches to non-blocking reads).
    fn begin(&self) -> anyhow::Result<()> {
        Ok(())
    }
    fn write_report(&self, report: &[u8]) -> anyhow::Result<usize>;
    /// Non-blocking read; Ok(0) when nothing is pending.
    fn read_report(&self, buf: &mut [u8]) -> anyhow::Result<usize>;
}

impl HidLink for HidDevice {
    fn begin(&self) -> anyhow::Result<()> {
        Ok(self.set_blocking_mode(false)?)
    }
    fn write_report(&self, report: &[u8]) -> anyhow::Result<usize> {
        Ok(crate::tap::write(self, report)?)
    }
    fn read_report(&self, buf: &mut [u8]) -> anyhow::Result<usize> {
        Ok(crate::tap::read(self, buf)?)
    }
}

/// Feedback flags collected since the last check.
#[derive(Default)]
struct Flags {
    accepted: bool,
    overrun: u32,
    underrun: u32,
    low: u32,
    high: u32,
}

fn poll_feedback<L: HidLink + ?Sized>(dev: &L, f: &mut Flags) {
    let mut buf = [0u8; 65];
    while let Ok(n) = dev.read_report(&mut buf) {
        if n == 0 {
            break;
        }
        if buf[0] != crate::report::AUDIO_FEEDBACK || n < 3 {
            continue;
        }
        let s = buf[2];
        f.accepted |= s & 0x20 != 0;
        f.overrun += (s & 0x01 != 0) as u32;
        f.underrun += (s & 0x02 != 0) as u32;
        f.low += (s & 0x04 != 0) as u32;
        f.high += (s & 0x08 != 0) as u32;
    }
}

/// Disables the stream when dropped, so every exit path (error, stop, panic) tears down.
struct Teardown<'a, L: HidLink + ?Sized> {
    dev: &'a L,
    side: u8,
}

impl<L: HidLink + ?Sized> Drop for Teardown<'_, L> {
    fn drop(&mut self) {
        let _ = self.dev.write_report(&stream_stop(self.side));
    }
}

/// Stream a clip of pre-encoded bytes (in `mode.format` at `mode.rate`). For one grip, pass
/// that grip's buffer (the other side is ignored; a missing side mirrors the given one).
/// Blocks until done or `stop`; `progress` gets 0..=1.
pub fn play_clip(
    dev: &HidDevice,
    mode: StreamMode,
    left: Option<&[u8]>,
    right: Option<&[u8]>,
    stop: &AtomicBool,
    progress: impl FnMut(f32),
) -> anyhow::Result<StreamStats> {
    play_clip_with(dev, mode, left, right, &StreamOptions::default(), stop, progress)
}

/// [`play_clip`] with explicit engine options (e.g. a [`StartGate`] to sync [`play_tones`]).
pub fn play_clip_with(
    dev: &HidDevice,
    mode: StreamMode,
    left: Option<&[u8]>,
    right: Option<&[u8]>,
    opts: &StreamOptions,
    stop: &AtomicBool,
    progress: impl FnMut(f32),
) -> anyhow::Result<StreamStats> {
    let _gate = GateGuard(opts.start_gate.as_deref());
    if left.is_none() && right.is_none() {
        anyhow::bail!("nothing to play");
    }
    let mut src = ClipSource::from_encoded(mode.format, left, right);
    stream(dev, mode, &mut src, opts, stop, progress)
}

/// The streaming engine: configure (disable, 10 ms, enable, wait for 0x20), pre-roll,
/// then busy-wait pacing on `Instant` with feedback-driven clock trim, one-packet back-off on
/// "high"/overrun, decay-tail concealment when the source starves, and a clean teardown.
pub fn stream<L: HidLink + ?Sized>(
    dev: &L,
    mode: StreamMode,
    source: &mut dyn PcmSource,
    opts: &StreamOptions,
    stop: &AtomicBool,
    mut progress: impl FnMut(f32),
) -> anyhow::Result<StreamStats> {
    let _gate = GateGuard(opts.start_gate.as_deref());
    let mode = StreamMode::new(mode.format, mode.rate, mode.grips, mode.push)?;
    let side = mode.config_side();
    let mut stats = StreamStats { final_trim: 1.0, ..Default::default() };
    let mut flags = Flags::default();

    dev.begin()?;
    poll_feedback(dev, &mut flags);
    dev.write_report(&stream_stop(side))?;
    std::thread::sleep(Duration::from_millis(10));
    poll_feedback(dev, &mut flags);
    flags = Flags::default();
    dev.write_report(&[0x86, 2, side, mode.param()])?;
    let teardown = Teardown { dev, side };
    let deadline = Instant::now() + opts.accept_timeout;
    while !flags.accepted && Instant::now() < deadline {
        poll_feedback(dev, &mut flags);
        std::thread::sleep(Duration::from_millis(1));
    }
    if !flags.accepted {
        anyhow::bail!("controller did not accept the audio stream (is it on and connected?)");
    }
    stats.config_accepted = true;
    flags = Flags::default();

    let spp = mode.samples_per_packet();
    let period = mode.packet_period().as_secs_f64();
    let preroll = PREROLL_PACKETS;
    // Underrun flags right after start (and around stop) are baseline noise on hardware.
    let grace_packets = preroll + (0.1 / period).ceil() as u64;
    let holdoff = BACKOFF_HOLDOFF_PACKETS;
    let mut trim = 1.0f64;
    let (mut l, mut r) = (vec![0i16; spp], vec![0i16; spp]);
    let mut last = [0i16; 2];
    let mut xfade = false;
    let mut sent: u64 = 0;
    let mut next_backoff_ok: u64 = 0;
    let mut consecutive_errors = 0u32;
    let mut last_progress = -1.0f32;
    let mut stopped = false;
    let t0 = Instant::now();
    let mut due = 0.0f64; // seconds after t0
    if let Some(g) = &opts.start_gate {
        // The controller starts playing once the pre-roll is buffered.
        g.open(t0 + Duration::from_secs_f64(preroll as f64 * period));
    }

    // React to feedback; returns extra delay (s) to add to `due`.
    let react = |flags: &mut Flags, stats: &mut StreamStats, trim: &mut f64, sent: u64, next_ok: &mut u64, ending: bool| -> f64 {
        let mut delay = 0.0;
        stats.high += flags.high;
        stats.low += flags.low;
        stats.overruns += flags.overrun;
        if flags.overrun > 0 {
            *trim += 0.001;
            delay = period;
            *next_ok = sent + holdoff / 2;
        }
        if flags.high > 0 {
            *trim += 0.0002;
            if sent >= *next_ok && delay == 0.0 {
                delay = period;
                *next_ok = sent + holdoff;
            }
        }
        if flags.low > 0 {
            *trim -= 0.0002;
        }
        if flags.underrun > 0 && sent > grace_packets && !ending {
            stats.underruns += flags.underrun;
            *trim -= 0.001;
        }
        *trim = trim.clamp(TRIM_MIN, TRIM_MAX);
        if delay > 0.0 {
            stats.backoffs += 1;
        }
        *flags = Flags::default();
        delay
    };

    loop {
        if stop.load(Ordering::Relaxed) {
            stopped = true;
            break;
        }
        // 1. Build the next packet.
        let Some(n) = source.pull(&mut l, &mut r) else { break };
        let n = n.min(spp);
        if n > 0 && xfade {
            crossfade_in(last[0], &mut l[..n]);
            crossfade_in(last[1], &mut r[..n]);
        }
        xfade = false;
        if n < spp {
            // Starved (or the final partial packet): continue with a decay tail.
            let from = if n > 0 { [l[n - 1], r[n - 1]] } else { last };
            decay_tail(from[0], &mut l[n..]);
            decay_tail(from[1], &mut r[n..]);
            stats.concealed += 1;
            xfade = true;
        }
        last = [l[spp - 1], r[spp - 1]];

        // 2. Pace: busy-wait until due (pre-roll packets go out immediately).
        if sent >= preroll {
            let now = t0.elapsed().as_secs_f64();
            if now > due {
                let late = now - due;
                stats.max_lateness_ms = stats.max_lateness_ms.max(late * 1000.0);
                if late > preroll as f64 * period {
                    // A host stall drained the controller; restart the clock and re-prime.
                    due = now - (preroll - 1) as f64 * period;
                    stats.resyncs += 1;
                    xfade = true;
                }
            }
            loop {
                poll_feedback(dev, &mut flags);
                due += react(&mut flags, &mut stats, &mut trim, sent, &mut next_backoff_ok, false);
                let left = due - t0.elapsed().as_secs_f64();
                if left <= 0.0 || stop.load(Ordering::Relaxed) {
                    break;
                }
                if left > 0.0015 {
                    std::thread::yield_now();
                } else {
                    std::hint::spin_loop();
                }
            }
        } else {
            poll_feedback(dev, &mut flags);
            due += react(&mut flags, &mut stats, &mut trim, sent, &mut next_backoff_ok, false);
        }

        // 3. Send.
        let (first, second) = mode.pack(&l, &r);
        for rep in std::iter::once(&first).chain(&second) {
            match dev.write_report(rep) {
                Ok(_) => {
                    stats.reports_sent += 1;
                    consecutive_errors = 0;
                }
                Err(e) => {
                    stats.write_errors += 1;
                    consecutive_errors += 1;
                    if consecutive_errors >= 25 {
                        return Err(e.context("controller stopped accepting audio (disconnected?)"));
                    }
                }
            }
        }
        sent += 1;
        // Leak the trim back toward nominal so one burst of flags doesn't bias it forever.
        trim += (1.0 - trim) * 0.002;
        due += period * trim;

        let p = source.progress();
        if p - last_progress >= 0.01 {
            progress(p);
            last_progress = p;
        }
    }

    // Fade out instead of stepping to silence, if the last sample wasn't already ~0.
    if last.iter().any(|v| v.unsigned_abs() > 64) {
        decay_tail(last[0], &mut l);
        decay_tail(last[1], &mut r);
        let (first, second) = mode.pack(&l, &r);
        for rep in std::iter::once(&first).chain(&second) {
            if dev.write_report(rep).is_ok() {
                stats.reports_sent += 1;
            }
        }
        stats.concealed += 1;
    }
    if !stopped {
        // Let the controller play out what it has buffered (we run up to `preroll` ahead).
        let until = due.max(t0.elapsed().as_secs_f64()) + preroll as f64 * period + 0.03;
        while t0.elapsed().as_secs_f64() < until && !stop.load(Ordering::Relaxed) {
            poll_feedback(dev, &mut flags);
            react(&mut flags, &mut stats, &mut trim, sent, &mut next_backoff_ok, true);
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    stats.final_trim = trim;
    drop(teardown);
    progress(1.0);
    Ok(stats)
}

// ---------------------------------------------------------------------------------------
// Trackpad tone player (0x83)
// ---------------------------------------------------------------------------------------

/// Start signal shared between the grip stream and the pad tone player: the stream opens it
/// with the instant its audio starts; a failed stream cancels it.
#[derive(Debug, Default)]
pub struct StartGate {
    /// None = pending, Some(Some(t)) = opened, Some(None) = cancelled.
    state: Mutex<Option<Option<Instant>>>,
    cv: Condvar,
}

impl StartGate {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }
    /// Set the start instant (first call wins).
    pub fn open(&self, at: Instant) {
        let mut s = self.state.lock().unwrap();
        if s.is_none() {
            *s = Some(Some(at));
            self.cv.notify_all();
        }
    }
    /// Release waiters without a start instant (no-op once opened).
    pub fn cancel(&self) {
        let mut s = self.state.lock().unwrap();
        if s.is_none() {
            *s = Some(None);
            self.cv.notify_all();
        }
    }
    /// Wait for `open`/`cancel`, `stop`, or `timeout`. Some(start) only if opened.
    pub fn wait(&self, stop: &AtomicBool, timeout: Duration) -> Option<Instant> {
        let deadline = Instant::now() + timeout;
        let mut s = self.state.lock().unwrap();
        loop {
            if let Some(v) = *s {
                return v;
            }
            let now = Instant::now();
            if now >= deadline || stop.load(Ordering::Relaxed) {
                return None;
            }
            s = self.cv.wait_timeout(s, (deadline - now).min(Duration::from_millis(20))).unwrap().0;
        }
    }
}

/// Cancels the gate on drop (after a successful `open`, cancel is a no-op).
struct GateGuard<'a>(Option<&'a StartGate>);

impl Drop for GateGuard<'_> {
    fn drop(&mut self) {
        if let Some(g) = self.0 {
            g.cancel();
        }
    }
}

/// One hop of pad output: (frequency Hz, gain dB) per trackpad, None = silent.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PadFrame {
    pub left: Option<(f32, i8)>,
    pub right: Option<(f32, i8)>,
}

/// When [`play_tones`] starts.
#[derive(Debug, Clone)]
pub enum ToneStart {
    Now,
    /// At a given instant (e.g. shared with another thread).
    At(Instant),
    /// When the gate opens (grip stream started); gives up if it's cancelled, `stop` is set,
    /// or it doesn't open within 2 s.
    Gate(Arc<StartGate>),
}

#[derive(Debug, Default, Clone, serde::Serialize)]
pub struct ToneStats {
    pub frames: u32,
    pub reports_sent: u32,
    pub write_errors: u32,
    pub max_lateness_ms: f64,
    /// True if a gate start was cancelled or timed out (nothing played).
    pub not_started: bool,
}

/// Silences both pads on drop, so every exit path (error, stop, panic) stops the tones.
struct PadSilence<'a, L: HidLink + ?Sized>(&'a L);

impl<L: HidLink + ?Sized> Drop for PadSilence<'_, L> {
    fn drop(&mut self) {
        for side in [SIDE_LEFT_PAD, SIDE_RIGHT_PAD] {
            let _ = self.0.write_report(&lfo_tone(side, -128, 0, 0, 0, 0));
        }
    }
}

/// Play trackpad tones: frame `i` is due at `start + i * hop`, paced on a busy-wait clock.
/// Each tone is sent with a duration of 4 x hop, so one dropped report doesn't cut the note;
/// an unchanged tone (same gain, pitch within 0.5%) is not resent until 2 x hop have passed.
/// Silence sends an explicit stop (gain -128), and both pads are stopped on every exit path.
/// Only writes (never reads), so it can run on its own `HidDevice` handle beside
/// [`play_clip_with`] on another thread. `progress` gets 0..=1.
pub fn play_tones<L: HidLink + ?Sized>(
    dev: &L,
    frames: &[PadFrame],
    hop: Duration,
    start: ToneStart,
    stop: &AtomicBool,
    mut progress: impl FnMut(f32),
) -> anyhow::Result<ToneStats> {
    let mut stats = ToneStats::default();
    let hop = hop.max(Duration::from_millis(1));
    let t0 = match start {
        ToneStart::Now => Instant::now(),
        ToneStart::At(t) => t,
        ToneStart::Gate(g) => match g.wait(stop, Duration::from_secs(2)) {
            Some(t) => t,
            None => {
                stats.not_started = true;
                return Ok(stats);
            }
        },
    };
    let silence = PadSilence(dev);
    let dur_ms = (hop.as_millis() as u64 * 4).min(u16::MAX as u64) as u16;
    let refresh = hop * 2;
    // Per pad: last tone sent and when.
    let mut last: [Option<((f32, i8), Instant)>; 2] = [None, None];
    let mut consecutive_errors = 0u32;
    let mut last_progress = -1.0f32;
    for (i, fr) in frames.iter().enumerate() {
        let due = t0 + hop * i as u32;
        loop {
            if stop.load(Ordering::Relaxed) {
                drop(silence);
                return Ok(stats);
            }
            let now = Instant::now();
            if now >= due {
                stats.max_lateness_ms = stats.max_lateness_ms.max((now - due).as_secs_f64() * 1000.0);
                break;
            }
            if due - now > Duration::from_micros(1500) {
                std::thread::yield_now();
            } else {
                std::hint::spin_loop();
            }
        }
        let now = Instant::now();
        for (side, want) in [(SIDE_LEFT_PAD, fr.left), (SIDE_RIGHT_PAD, fr.right)] {
            let slot = &mut last[side as usize];
            let report = match (want, *slot) {
                (None, None) => None,
                (None, Some(_)) => Some(lfo_tone(side, -128, 0, 0, 0, 0)),
                (Some((hz, g)), prev) => {
                    let same = prev.is_some_and(|((ph, pg), at)| pg == g && (hz / ph - 1.0).abs() < 0.005 && now - at < refresh);
                    (!same).then(|| lfo_tone(side, g.max(-127), hz.round().clamp(1.0, 65535.0) as u16, dur_ms, 0, 0))
                }
            };
            let Some(report) = report else { continue };
            match dev.write_report(&report) {
                Ok(_) => {
                    stats.reports_sent += 1;
                    consecutive_errors = 0;
                    *slot = want.map(|t| (t, now));
                }
                Err(e) => {
                    stats.write_errors += 1;
                    consecutive_errors += 1;
                    if consecutive_errors >= 25 {
                        return Err(e.context("controller stopped accepting pad tones (disconnected?)"));
                    }
                }
            }
        }
        stats.frames += 1;
        let p = (i + 1) as f32 / frames.len() as f32;
        if p - last_progress >= 0.01 {
            progress(p);
            last_progress = p;
        }
    }
    // Let the last frame sound for its hop, then stop both pads.
    let end = t0 + hop * frames.len() as u32;
    while Instant::now() < end && !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(1));
    }
    drop(silence);
    progress(1.0);
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_layouts_match_sdl_sizes() {
        assert_eq!(click(1, -3), vec![0x82, 1, 1, 0xFD]);
        assert_eq!(command(0, Waveform::Click, 0), vec![0x82, 0, 2, 0]);
        // HID_HAPTIC_COMMAND_REPORT_BYTES = 4.
        // HID_HAPTIC_LFO_TONE_REPORT_BYTES = 10.
        assert_eq!(lfo_tone(3, -6, 200, 100, 0x0102, 7), vec![0x83, 3, 0xFA, 200, 0, 100, 0, 0x02, 0x01, 7]);
    }

    #[test]
    fn pack_stereo_s16_is_byte_exact() {
        let l: Vec<i16> = (0..15).map(|i| 0x0100 * i + 1).collect(); // 0x0001, 0x0101, ...
        let r: Vec<i16> = (0..15).map(|i| -(i + 1)).collect();
        let p = pack_stereo(SampleFormat::S16, &l, &r);
        let mut want = [0u8; 64];
        want[0] = 0x88;
        want[1] = 30;
        for i in 0..15 {
            want[2 + 2 * i..4 + 2 * i].copy_from_slice(&l[i].to_le_bytes());
            want[33 + 2 * i..35 + 2 * i].copy_from_slice(&r[i].to_le_bytes());
        }
        assert_eq!(p, want);
        assert_eq!(&p[2..4], &[0x01, 0x00]);
        assert_eq!(&p[4..6], &[0x01, 0x01]);
        assert_eq!(&p[33..35], &[0xFF, 0xFF]); // -1
        assert_eq!((p[32], p[63]), (0, 0)); // the unused byte of each half
    }

    #[test]
    fn pack_stereo_8bit_is_byte_exact() {
        let l: Vec<i16> = (0..31).map(|i| (i as i16) << 8).collect();
        let r: Vec<i16> = (0..31).map(|i| -((i as i16) << 8)).collect();
        let p = pack_stereo(SampleFormat::S8, &l, &r);
        assert_eq!((p[0], p[1]), (0x88, 31));
        for i in 0..31 {
            assert_eq!(p[2 + i], i as u8);
            assert_eq!(p[33 + i], (-(i as i8)) as u8);
        }
        // mu-law: silence is 0xFF and short input pads with it; len stays 31.
        let p = pack_stereo(SampleFormat::ULaw, &[0, 32767, -32768], &[1000]);
        assert_eq!((p[0], p[1]), (0x88, 31));
        assert_eq!(&p[2..5], &[0xFF, 0x80, 0x00]);
        assert!(p[5..33].iter().all(|&b| b == 0xFF));
        assert_eq!(p[33], ulaw_encode(1000));
        assert!(p[34..].iter().all(|&b| b == 0xFF));
    }

    #[test]
    fn pack_mono_is_byte_exact() {
        let p = pack_mono(4, SampleFormat::S16, &[0x1234, -2]);
        assert_eq!(&p[..6], &[0x87, 4, 0x34, 0x12, 0xFE, 0xFF]);
        assert!(p[6..].iter().all(|&b| b == 0));
        let s: Vec<i16> = (0..62).map(|i| i * 256).collect();
        let p = pack_mono(0, SampleFormat::S8, &s);
        assert_eq!((p[0], p[1]), (0x87, 0));
        assert!((0..62).all(|i| p[2 + i] == i as u8));
        // mu-law bytes survive decode + pack (0x7F and 0xFF both decode to 0 and re-encode as
        // 0xFF); short input pads with mu-law silence.
        let u: Vec<u8> = (0..50u8).map(|i| i.wrapping_mul(37)).collect();
        let p = pack_mono(0, SampleFormat::ULaw, &SampleFormat::ULaw.decode(&u));
        assert_eq!((p[0], p[1]), (0x87, 0));
        assert!((0..50).all(|i| p[2 + i] == u[i] || (u[i] == 0x7F && p[2 + i] == 0xFF)));
        assert!(p[52..].iter().all(|&b| b == 0xFF));
    }

    #[test]
    fn ulaw_and_s16_decode_round_trip() {
        for b in 0..=255u8 {
            let e = ulaw_encode(ulaw_decode(b));
            assert!(e == b || (b == 0x7F && e == 0xFF), "{b:#x}");
        }
        let x = [0i16, 1, -1, 32767, -32768, 1234];
        let mut bytes = Vec::new();
        x.iter().for_each(|s| bytes.extend_from_slice(&s.to_le_bytes()));
        assert_eq!(SampleFormat::S16.decode(&bytes), x);
    }

    fn reports_per_sec(m: StreamMode) -> f64 {
        let per_packet = if m.push == PushKind::MonoPair { 2.0 } else { 1.0 };
        per_packet / m.packet_period().as_secs_f64()
    }

    #[test]
    fn auto_mode_matches_measured_best() {
        let wired = StreamMode::auto(Transport::Wired, Grips::Both);
        assert_eq!((wired.format, wired.rate, wired.push, wired.param(), wired.config_side()), (SampleFormat::S16, 8000, PushKind::Stereo, 0, 2));
        assert_eq!(wired.samples_per_packet(), 15);
        assert!((reports_per_sec(wired) - 533.33).abs() < 0.1);
        let puck1 = StreamMode::auto(Transport::Puck { slot: 0 }, Grips::Right);
        assert_eq!((puck1.format, puck1.rate, puck1.push, puck1.param(), puck1.config_side()), (SampleFormat::ULaw, 8000, PushKind::Mono, 8, 1));
        assert!((reports_per_sec(puck1) - 129.0).abs() < 0.1);
        let puck2 = StreamMode::auto(Transport::Puck { slot: 1 }, Grips::Both);
        assert_eq!((puck2.format, puck2.rate, puck2.push, puck2.param(), puck2.config_side()), (SampleFormat::ULaw, 4000, PushKind::Stereo, 9, 2));
        assert!((reports_per_sec(puck2) - 129.0).abs() < 0.1);
        assert!(StreamMode::new(SampleFormat::S16, 8000, Grips::Left, PushKind::Stereo).is_err());
        assert!(StreamMode::new(SampleFormat::S16, 3000, Grips::Both, PushKind::Stereo).is_err());
        assert_eq!(StreamMode::new(SampleFormat::S8, 2000, Grips::Both, PushKind::MonoPair).unwrap().param(), 6);
    }

    #[test]
    fn decay_and_crossfade() {
        let mut t = [0i16; 31];
        let end = decay_tail(10000, &mut t);
        assert_eq!(t[0], 9687);
        assert!(t.windows(2).all(|w| w[1].abs() <= w[0].abs()));
        assert_eq!(end, t[30]);
        let mut z = [0i16; 300];
        decay_tail(-20000, &mut z);
        assert_eq!(z[299], 0);
        let mut b = [5000i16; 10];
        crossfade_in(-5000, &mut b);
        assert!(b[0] < 0 && b[7] > 4000 && b[8] == 5000 && b[9] == 5000);
    }

    use std::cell::RefCell;
    use std::collections::VecDeque;

    struct MockLink {
        writes: RefCell<Vec<(Instant, Vec<u8>)>>,
        inbox: RefCell<VecDeque<Vec<u8>>>,
        accept: bool,
        /// Raise "high" after every Nth push report.
        high_every: Option<usize>,
        pushes: RefCell<usize>,
    }

    impl MockLink {
        fn new(accept: bool, high_every: Option<usize>) -> Self {
            Self { writes: RefCell::new(Vec::new()), inbox: RefCell::new(VecDeque::new()), accept, high_every, pushes: RefCell::new(0) }
        }
    }

    impl HidLink for MockLink {
        fn write_report(&self, r: &[u8]) -> anyhow::Result<usize> {
            self.writes.borrow_mut().push((Instant::now(), r.to_vec()));
            if r[0] == 0x86 && r[1] == 2 && self.accept {
                self.inbox.borrow_mut().push_back(vec![0x44, 0, 0x20]);
            }
            if r[0] == 0x87 || r[0] == 0x88 {
                let mut n = self.pushes.borrow_mut();
                *n += 1;
                if self.high_every.is_some_and(|k| n.is_multiple_of(k)) {
                    self.inbox.borrow_mut().push_back(vec![0x44, 0, 0x08]);
                }
            }
            Ok(r.len())
        }
        fn read_report(&self, buf: &mut [u8]) -> anyhow::Result<usize> {
            match self.inbox.borrow_mut().pop_front() {
                Some(m) => {
                    buf[..m.len()].copy_from_slice(&m);
                    Ok(m.len())
                }
                None => Ok(0),
            }
        }
    }

    #[test]
    fn engine_configures_paces_and_tears_down() {
        let mode = StreamMode::auto(Transport::Puck { slot: 0 }, Grips::Both); // u-law 4k, 0x88
        let samples: Vec<i16> = (0..1000).map(|i| ((i as f32 * 0.3).sin() * 8000.0) as i16).collect();
        let mut src = ClipSource::new(Some(samples.clone()), None);
        let link = MockLink::new(true, None);
        let stop = AtomicBool::new(false);
        let mut last_p = 0.0;
        let t = Instant::now();
        let stats = stream(&link, mode, &mut src, &StreamOptions::default(), &stop, |p| last_p = p).unwrap();
        let el = t.elapsed().as_secs_f64();
        let w = link.writes.borrow();
        assert_eq!(w[0].1, vec![0x86, 1, 2, 0]);
        assert_eq!(w[1].1, vec![0x86, 2, 2, 9]);
        assert!(w[1].0 - w[0].0 >= Duration::from_millis(10));
        assert_eq!(w.last().unwrap().1, vec![0x86, 1, 2, 0]);
        let pushes: Vec<&Vec<u8>> = w.iter().map(|x| &x.1).filter(|r| r[0] == 0x88).collect();
        // 1000 samples / 31 per packet = 33 packets (last one partial + decay tail).
        assert!(pushes.len() == 33 || pushes.len() == 34, "{} pushes", pushes.len());
        assert_eq!(stats.reports_sent as usize, pushes.len());
        // Mirrored mono: both halves identical; first packet is the clip's first 31 samples.
        assert_eq!(&pushes[0][2..33], &pushes[0][33..64]);
        assert_eq!(pushes[0][2], ulaw_encode(samples[0]));
        // Paced at ~7.75 ms per packet after a 4-packet pre-roll: ~225 ms of sending.
        let first = w.iter().find(|x| x.1[0] == 0x88).unwrap().0;
        let last = w.iter().rev().find(|x| x.1[0] == 0x88).unwrap().0;
        let span = (last - first).as_secs_f64();
        assert!(span > 0.20 && span < 0.40, "push span {span}");
        assert!(el < 1.0);
        assert_eq!(last_p, 1.0);
        assert_eq!((stats.underruns, stats.overruns, stats.backoffs), (0, 0, 0));
        assert!(stats.concealed >= 1);
    }

    #[test]
    fn engine_backs_off_on_high_and_stops_cleanly() {
        let mode = StreamMode::auto(Transport::Wired, Grips::Both); // s16 8k 0x88, 1.875 ms
        let mut src = ClipSource::new(Some(vec![1000; 15 * 200]), Some(vec![-1000; 15 * 200]));
        let link = MockLink::new(true, Some(3));
        let stop = AtomicBool::new(false);
        let stats = stream(&link, mode, &mut src, &StreamOptions::default(), &stop, |_| {}).unwrap();
        assert!(stats.high >= 60, "high {}", stats.high);
        // Back-offs are rate-limited by the hold-off (16 packets): about 200 / 17.
        assert!(stats.backoffs >= 5 && stats.backoffs <= 14, "backoffs {}", stats.backoffs);
        assert!(stats.final_trim > 1.0 && stats.final_trim <= 1.006);
        assert_eq!(link.writes.borrow().last().unwrap().1, vec![0x86, 1, 2, 0]);

        // Stop flag set up front: configure, no pushes, teardown.
        let link = MockLink::new(true, None);
        let stop = AtomicBool::new(true);
        let mut src = ClipSource::new(Some(vec![0; 100]), None);
        stream(&link, mode, &mut src, &StreamOptions::default(), &stop, |_| {}).unwrap();
        let w = link.writes.borrow();
        assert!(w.iter().all(|x| x.1[0] == 0x86));
        assert_eq!(w.last().unwrap().1, vec![0x86, 1, 2, 0]);
    }

    #[test]
    fn engine_reports_refused_config_and_still_disables() {
        let link = MockLink::new(false, None);
        let mut src = ClipSource::new(Some(vec![0; 100]), None);
        let opts = StreamOptions { accept_timeout: Duration::from_millis(30), ..Default::default() };
        let mode = StreamMode::auto(Transport::Puck { slot: 0 }, Grips::Left);
        let err = stream(&link, mode, &mut src, &opts, &AtomicBool::new(false), |_| {}).unwrap_err();
        assert!(err.to_string().contains("did not accept"));
        assert_eq!(link.writes.borrow().last().unwrap().1, vec![0x86, 1, 0, 0]);
    }

    /// Source that starves for two packets in the middle.
    struct Gappy {
        n: usize,
    }
    impl PcmSource for Gappy {
        fn pull(&mut self, l: &mut [i16], r: &mut [i16]) -> Option<usize> {
            self.n += 1;
            match self.n {
                1..=5 | 8..=10 => {
                    l.fill(16000);
                    r.fill(16000);
                    Some(l.len())
                }
                6 | 7 => Some(0),
                _ => None,
            }
        }
    }

    #[test]
    fn engine_conceals_starvation() {
        let mode = StreamMode::new(SampleFormat::S16, 8000, Grips::Left, PushKind::Mono).unwrap();
        let link = MockLink::new(true, None);
        let stats = stream(&link, mode, &mut Gappy { n: 0 }, &StreamOptions::default(), &AtomicBool::new(false), |_| {}).unwrap();
        let w = link.writes.borrow();
        let pushes: Vec<Vec<i16>> = w.iter().filter(|x| x.1[0] == 0x87).map(|x| SampleFormat::S16.decode(&x.1[2..64])).collect();
        assert_eq!(pushes.len(), 11); // 10 pulls + final decay packet
        // Packet 6 continues from 16000 with a decay, not a jump to 0.
        assert_eq!(pushes[5][0], 15500);
        assert!(pushes[5].windows(2).all(|p| p[1] <= p[0]));
        assert!(pushes[6][0] < pushes[5][30] && pushes[6][0] > 0);
        // Packet 8 crossfades back in.
        assert!(pushes[7][0] < 16000 && pushes[7][0] > pushes[6][30]);
        assert_eq!(pushes[7][8], 16000);
        assert_eq!(stats.concealed, 3);
        assert_eq!(w.last().unwrap().1, vec![0x86, 1, 0, 0]);
    }

    #[test]
    fn push_targets_per_mode_are_byte_exact() {
        let run = |format, grips, push| {
            let mode = StreamMode::new(format, 8000, grips, push).unwrap();
            let link = MockLink::new(true, None);
            let mut src = ClipSource::new(Some(vec![0x1100; 62]), Some(vec![0x2200; 62]));
            stream(&link, mode, &mut src, &StreamOptions::default(), &AtomicBool::new(false), |_| {}).unwrap();
            let w: Vec<Vec<u8>> = link.writes.borrow().iter().map(|x| x.1.clone()).collect();
            w
        };
        let full = |target: u8, v: u8| [vec![0x87, target], vec![v; 62]].concat();
        // Both grips as two 0x87: left (t=0) then right (t=4), then the fade-out pair.
        let w = run(SampleFormat::S8, Grips::Both, PushKind::MonoPair);
        assert_eq!(w[..4], [vec![0x86, 1, 2, 0], vec![0x86, 2, 2, 4], full(0, 0x11), full(4, 0x22)]);
        assert_eq!((w.len(), &w[4][..3], &w[5][..3]), (7, &[0x87, 0, 0x10][..], &[0x87, 4, 0x20][..]));
        assert_eq!(w[6], vec![0x86, 1, 2, 0]);
        // One grip: only that grip's samples, on its own target.
        let w = run(SampleFormat::S8, Grips::Right, PushKind::Mono);
        assert_eq!(w[..3], [vec![0x86, 1, 1, 0], vec![0x86, 2, 1, 4], full(4, 0x22)]);
        assert_eq!((w.len(), &w[3][..3]), (5, &[0x87, 4, 0x20][..]));
        let w = run(SampleFormat::S8, Grips::Left, PushKind::Mono);
        assert_eq!(w[..3], [vec![0x86, 1, 0, 0], vec![0x86, 2, 0, 4], full(0, 0x11)]);
        assert_eq!((w.len(), &w[3][..3]), (5, &[0x87, 0, 0x10][..]));
        // 0x88: 31 bytes per side, so 62 samples take two packets plus the fade-out.
        let w = run(SampleFormat::S8, Grips::Both, PushKind::Stereo);
        assert_eq!(w[2], [vec![0x88, 31], vec![0x11; 31], vec![0x22; 31]].concat());
        assert_eq!((w.len(), w[3] == w[2], &w[4][..3], w[4][33]), (6, true, &[0x88, 31, 0x10][..], 0x20));
    }

    #[test]
    fn tones_pace_skip_unchanged_and_stop() {
        let link = MockLink::new(true, None);
        let a = Some((440.0, -6i8));
        let b = Some((660.0, -3i8));
        // 0..4: left a; 4..6: left a + right b; 6..8: silence; 8: left b.
        let mut frames = vec![PadFrame { left: a, right: None }; 4];
        frames.extend(vec![PadFrame { left: a, right: b }; 2]);
        frames.extend(vec![PadFrame::default(); 2]);
        frames.push(PadFrame { left: b, right: None });
        let stop = AtomicBool::new(false);
        let t = Instant::now();
        let stats = play_tones(&link, &frames, Duration::from_millis(10), ToneStart::Now, &stop, |_| {}).unwrap();
        let el = t.elapsed();
        assert!(el >= Duration::from_millis(89) && el < Duration::from_millis(400), "{el:?}");
        let w: Vec<Vec<u8>> = link.writes.borrow().iter().map(|x| x.1.clone()).collect();
        let tone = |side, g: i8, hz: u16| lfo_tone(side, g, hz, 40, 0, 0);
        let (stop_l, stop_r) = (lfo_tone(0, -128, 0, 0, 0, 0), lfo_tone(1, -128, 0, 0, 0, 0));
        assert_eq!(w[0], tone(0, -6, 440));
        // Held note: resent only every 2 hops (frames 0, 2, 4), not every frame.
        let left_a = w.iter().filter(|r| **r == tone(0, -6, 440)).count();
        assert!((2..=4).contains(&left_a), "left refreshes {left_a}");
        assert_eq!(w.iter().filter(|r| **r == tone(1, -3, 660)).count(), 1);
        let i_b = w.iter().position(|r| *r == tone(0, -3, 660)).unwrap();
        let i_stop_l = w.iter().position(|r| *r == stop_l).unwrap();
        let i_stop_r = w.iter().position(|r| *r == stop_r).unwrap();
        assert!(i_stop_l < i_b && i_stop_r < i_b, "silence stops both pads before the next note");
        assert_eq!(&w[w.len() - 2..], &[stop_l, stop_r], "ends with both pads stopped");
        assert_eq!(stats.frames, 9);
        assert_eq!(stats.reports_sent as usize, w.len() - 2);
    }

    #[test]
    fn tones_stop_flag_silences_pads() {
        let link = MockLink::new(true, None);
        let stop = AtomicBool::new(true);
        let frames = vec![PadFrame { left: Some((300.0, 0)), right: Some((400.0, 0)) }; 50];
        let stats = play_tones(&link, &frames, Duration::from_millis(10), ToneStart::Now, &stop, |_| {}).unwrap();
        assert_eq!(stats.frames, 0);
        let w: Vec<Vec<u8>> = link.writes.borrow().iter().map(|x| x.1.clone()).collect();
        assert_eq!(w, vec![lfo_tone(0, -128, 0, 0, 0, 0), lfo_tone(1, -128, 0, 0, 0, 0)]);
    }

    #[test]
    fn tones_wait_for_gate_and_give_up_if_cancelled() {
        let link = MockLink::new(true, None);
        let stop = AtomicBool::new(false);
        let frames = vec![PadFrame { left: Some((300.0, 0)), right: None }; 3];
        let gate = StartGate::new();
        let g2 = gate.clone();
        let t = Instant::now();
        let h = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            g2.open(Instant::now() + Duration::from_millis(10));
        });
        let stats = play_tones(&link, &frames, Duration::from_millis(10), ToneStart::Gate(gate), &stop, |_| {}).unwrap();
        h.join().unwrap();
        assert!(!stats.not_started);
        let first = link.writes.borrow()[0].0;
        assert!(first - t >= Duration::from_millis(39), "started {:?} after", first - t);

        let gate = StartGate::new();
        gate.cancel();
        let link = MockLink::new(true, None);
        let stats = play_tones(&link, &frames, Duration::from_millis(10), ToneStart::Gate(gate), &stop, |_| {}).unwrap();
        assert!(stats.not_started);
        assert!(link.writes.borrow().is_empty());
    }

    #[test]
    fn stream_opens_gate_or_cancels_on_failure() {
        let mode = StreamMode::auto(Transport::Wired, Grips::Both);
        let stop = AtomicBool::new(false);
        let gate = StartGate::new();
        let opts = StreamOptions { start_gate: Some(gate.clone()), ..Default::default() };
        let mut src = ClipSource::new(Some(vec![0i16; 100]), None);
        let t = Instant::now();
        stream(&MockLink::new(true, None), mode, &mut src, &opts, &stop, |_| {}).unwrap();
        let at = gate.wait(&stop, Duration::ZERO).expect("opened");
        assert!(at > t);

        let gate = StartGate::new();
        let opts = StreamOptions { start_gate: Some(gate.clone()), accept_timeout: Duration::from_millis(20) };
        let mut src = ClipSource::new(Some(vec![0i16; 100]), None);
        assert!(stream(&MockLink::new(false, None), mode, &mut src, &opts, &stop, |_| {}).is_err());
        assert_eq!(*gate.state.lock().unwrap(), Some(None), "cancelled");
        assert_eq!(gate.wait(&stop, Duration::from_millis(100)), None);
    }
}
