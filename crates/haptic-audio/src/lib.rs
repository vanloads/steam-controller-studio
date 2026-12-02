//! Audio file -> haptic sample streams, one per grip motor, and trackpad tones ([`melody`]).
//!
//! [`decode`] reads a file into [`Pcm`]; [`prepare_with`] trims, routes, filters, levels and
//! encodes it (mu-law or 16-bit PCM) with one of two chains (see [`ChainKind`]): the legacy
//! one in this file or the clarity chain in [`chain`].
//!
//! Why the filtering: the grip motors are small resonant actuators. Bass below ~150 Hz makes
//! them hit their travel limits and rattle (the main "distorted" sound), and driving them at
//! full scale saturates the driver, so both chains cut bass and leave headroom.
//! Bandwidth over the puck is ~8 KB/s: mu-law 8 kHz or 16-bit 4 kHz for one motor.

use anyhow::{Context, Result, bail};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, DecoderOptions};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

pub mod chain;
pub mod melody;
pub use chain::{ClarityOptions, CompBand};
pub use melody::{Melody, MelodyOptions, ToneFrame};

/// Decoded audio: interleaved f32 samples in -1..1.
pub struct Pcm {
    pub samples: Vec<f32>,
    pub channels: usize,
    pub rate: u32,
}

impl Pcm {
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels.max(1)
    }
    pub fn duration_secs(&self) -> f64 {
        self.frames() as f64 / self.rate as f64
    }

    /// Mono mix of the frames from `start_secs`, at most `max_secs` long.
    fn mono(&self, start_secs: f64, max_secs: Option<f64>) -> Vec<f32> {
        let ch = self.channels.max(1);
        self.selection(start_secs, max_secs).map(|f| self.samples[f * ch..f * ch + ch].iter().sum::<f32>() / ch as f32).collect()
    }

    /// Frame range of a selection, clamped to the clip.
    fn selection(&self, start_secs: f64, max_secs: Option<f64>) -> std::ops::Range<usize> {
        let frames = self.frames();
        let first = ((start_secs.max(0.0) * self.rate as f64) as usize).min(frames);
        let last = max_secs.map_or(frames, |m| (first + (m.max(0.0) * self.rate as f64) as usize).min(frames));
        first..last
    }
}

/// Decode a whole file from memory. `ext` (e.g. "mp3") is a hint; content sniffing still runs.
pub fn decode(bytes: Vec<u8>, ext: Option<&str>) -> Result<Pcm> {
    let mss = MediaSourceStream::new(Box::new(std::io::Cursor::new(bytes)), Default::default());
    let mut hint = Hint::new();
    if let Some(e) = ext {
        hint.with_extension(e);
    }
    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())
        .context("unrecognized audio format")?;
    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .context("file has no audio track")?;
    let track_id = track.id;
    let mut rate = track.codec_params.sample_rate.unwrap_or(0);
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .context("unsupported audio codec")?;

    let mut samples = Vec::new();
    let mut channels = 0;
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(SymError::ResetRequired) => break,
            Err(e) => return Err(e).context("reading audio"),
        };
        if packet.track_id() != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(buf) => {
                let spec = *buf.spec();
                channels = spec.channels.count();
                rate = spec.rate;
                let mut sb = SampleBuffer::<f32>::new(buf.capacity() as u64, spec);
                sb.copy_interleaved_ref(buf);
                samples.extend_from_slice(sb.samples());
            }
            // A corrupt frame: skip it, as players do.
            Err(SymError::DecodeError(_)) => continue,
            Err(e) => return Err(e).context("decoding audio"),
        }
    }
    if samples.is_empty() || channels == 0 || rate == 0 {
        bail!("no audio could be decoded from the file");
    }
    Ok(Pcm { samples, channels, rate })
}

/// Which motors get which audio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Routing {
    /// Mono mix to the left grip only.
    Left,
    /// Mono mix to the right grip only.
    Right,
    /// Same mono mix on both grips (feels centered).
    BothMono,
    /// Left channel -> left grip, right channel -> right grip.
    Stereo,
}

/// How samples are packed for the motors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    /// G.711 mu-law, 1 byte per sample (8000 or 4000 Hz).
    Ulaw,
    /// Signed 16-bit little-endian, 2 bytes per sample (8000/4000/2000/1000 Hz). No
    /// companding noise, but twice the data. Packing verified by ear 2026-11-21 (a 400 Hz tone
    /// was clean as signed LE, rough as unsigned or big-endian; mu-law and A-law both clean).
    Pcm16,
}

/// Peak level after normalization at gain 1.0 (about -4 dB), leaving the motor driver headroom.
pub const DEFAULT_PEAK: f32 = 0.63;

pub struct PrepareOptions {
    /// Motor sample rate (see [`Encoding`]).
    pub rate: u32,
    pub encoding: Encoding,
    pub routing: Routing,
    /// Linear gain after peak normalization (1.0 = peak at [`DEFAULT_PEAK`]). Values that push
    /// peaks past 0.9 clip softly.
    pub gain: f32,
    /// High-pass cutoff in Hz (0 = off). Removes bass the motors can't reproduce.
    pub bass_cut_hz: f32,
    /// Optional trim, in seconds.
    pub start_secs: f64,
    pub max_secs: Option<f64>,
}

/// Encoded streams ready to push: `left` and/or `right`.
pub struct HapticClip {
    pub rate: u32,
    pub encoding: Encoding,
    pub left: Option<Vec<u8>>,
    pub right: Option<Vec<u8>>,
}

impl HapticClip {
    pub fn duration_secs(&self) -> f64 {
        let n = self.left.as_ref().or(self.right.as_ref()).map_or(0, Vec::len);
        let per = if self.encoding == Encoding::Pcm16 { 2 } else { 1 };
        (n / per) as f64 / self.rate as f64
    }
}

/// Which DSP chain [`prepare_with`] runs.
#[derive(Debug, Clone, PartialEq)]
pub enum ChainKind {
    /// FIR + linear-interp resample, 4th-order HPF at `bass_cut_hz`, whole-clip peak
    /// normalisation to [`DEFAULT_PEAK`] x gain, soft clip, 5 ms fades.
    Legacy,
    /// The clarity chain (see [`chain`]). `PrepareOptions::bass_cut_hz` is ignored; the HPF
    /// corner is `ClarityOptions::hpf_hz`. `gain` is linear on top of the target loudness and
    /// is applied before the limiter, so it can never exceed the ceiling.
    Clarity(ClarityOptions),
}

/// Trim, route, process with `kind` and encode `pcm` for the motors.
pub fn prepare_with(pcm: &Pcm, opt: &PrepareOptions, kind: &ChainKind) -> Result<HapticClip> {
    check_rate(opt)?;
    let (l, r) = route(pcm, opt);
    let (left, right) = match kind {
        ChainKind::Legacy => legacy(l, r, pcm.rate, opt),
        ChainKind::Clarity(c) => {
            let chans: Vec<Vec<f32>> = l.iter().chain(r.iter()).cloned().collect();
            let mut out = chain::process(&chans, pcm.rate, opt.rate, c, opt.gain as f64).into_iter();
            let enc = |v: Vec<f64>| match opt.encoding {
                Encoding::Ulaw => chain::encode_ulaw(&v),
                Encoding::Pcm16 => chain::encode_s16(&v),
            };
            let l = l.map(|_| enc(out.next().unwrap_or_default()));
            (l, r.map(|_| enc(out.next().unwrap_or_default())))
        }
    };
    Ok(HapticClip { rate: opt.rate, encoding: opt.encoding, left, right })
}

fn check_rate(opt: &PrepareOptions) -> Result<()> {
    let rates: &[u32] = match opt.encoding {
        Encoding::Ulaw => &[8000, 4000],
        Encoding::Pcm16 => &[8000, 4000, 2000, 1000],
    };
    if !rates.contains(&opt.rate) {
        bail!("motor rate {} Hz isn't supported for {:?}", opt.rate, opt.encoding);
    }
    Ok(())
}

/// Trim and route to (left, right) motor signals at the input rate.
fn route(pcm: &Pcm, opt: &PrepareOptions) -> (Option<Vec<f32>>, Option<Vec<f32>>) {
    let ch = pcm.channels;
    let mono = || pcm.mono(opt.start_secs, opt.max_secs);
    let channel = |c: usize| -> Vec<f32> { pcm.selection(opt.start_secs, opt.max_secs).map(|f| pcm.samples[f * ch + c.min(ch - 1)]).collect() };
    match opt.routing {
        Routing::Left => (Some(mono()), None),
        Routing::Right => (None, Some(mono())),
        Routing::BothMono => {
            let m = mono();
            (Some(m.clone()), Some(m))
        }
        Routing::Stereo => (Some(channel(0)), Some(channel(1))),
    }
}

/// The legacy chain on routed signals at `in_rate`; returns the encoded streams.
fn legacy(l: Option<Vec<f32>>, r: Option<Vec<f32>>, in_rate: u32, opt: &PrepareOptions) -> (Option<Vec<u8>>, Option<Vec<u8>>) {
    let cut = opt.bass_cut_hz;
    let process = |x: Vec<f32>| {
        let mut y = resample(&x, in_rate, opt.rate);
        if cut > 0.0 && cut < opt.rate as f32 * 0.45 {
            highpass(&mut y, cut, opt.rate as f32);
        }
        fade_edges(&mut y, opt.rate);
        y
    };
    // The same mono mix on both grips is processed once.
    let same = l.is_some() && l == r;
    let l = l.map(process);
    let r = if same { l.clone() } else { r.map(process) };

    // Normalize both channels by the same peak so stereo balance survives.
    let peak = l.iter().chain(r.iter()).flatten().fold(0f32, |m, s| m.max(s.abs()));
    let scale = if peak > 1e-6 { DEFAULT_PEAK / peak * opt.gain } else { 0.0 };
    let enc = |v: Vec<f32>| -> Vec<u8> {
        let s16 = v.into_iter().map(|s| (soft_clip(s * scale) * 32767.0) as i16);
        match opt.encoding {
            Encoding::Ulaw => s16.map(linear_to_ulaw).collect(),
            Encoding::Pcm16 => s16.flat_map(i16::to_le_bytes).collect(),
        }
    };
    (l.map(enc), r.map(enc))
}

/// 4th-order Butterworth high-pass (two cascaded biquads), in place.
fn highpass(x: &mut [f32], cutoff_hz: f32, rate: f32) {
    // Q values for a 4th-order Butterworth split into two 2nd-order sections.
    for q in [0.541_196_1f32, 1.306_563] {
        let w0 = 2.0 * std::f32::consts::PI * cutoff_hz / rate;
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * q);
        let a0 = 1.0 + alpha;
        let b0 = (1.0 + cos) / 2.0 / a0;
        let b1 = -(1.0 + cos) / a0;
        let b2 = b0;
        let a1 = -2.0 * cos / a0;
        let a2 = (1.0 - alpha) / a0;
        let (mut x1, mut x2, mut y1, mut y2) = (0f32, 0f32, 0f32, 0f32);
        for s in x.iter_mut() {
            let x0 = *s;
            let y0 = b0 * x0 + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2;
            x2 = x1;
            x1 = x0;
            y2 = y1;
            y1 = y0;
            *s = y0;
        }
    }
}

/// 5 ms fade in/out so a selection that starts or ends mid-waveform doesn't click.
fn fade_edges(x: &mut [f32], rate: u32) {
    let n = ((rate as usize) / 200).min(x.len() / 2);
    let len = x.len();
    for i in 0..n {
        let g = i as f32 / n as f32;
        x[i] *= g;
        x[len - 1 - i] *= g;
    }
}

/// tanh-style soft clip so gain >1 saturates instead of wrapping.
fn soft_clip(x: f32) -> f32 {
    if x.abs() <= 0.9 { x } else { x.signum() * (0.9 + 0.1 * ((x.abs() - 0.9) / 0.1).tanh()) }
}

/// Windowed-sinc low-pass at 0.45 x target rate, then linear interpolation to the target rate.
/// Plenty for 8 kHz motors; avoids aliasing harsh highs down into the buzz range.
pub fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if input.is_empty() {
        return Vec::new();
    }
    let filtered = if to < from { lowpass(input, 0.45 * to as f32 / from as f32) } else { input.to_vec() };
    let ratio = from as f64 / to as f64;
    let n_out = ((input.len() as f64) / ratio).floor() as usize;
    (0..n_out)
        .map(|i| {
            let pos = i as f64 * ratio;
            let k = pos as usize;
            let frac = (pos - k as f64) as f32;
            let a = filtered[k];
            let b = *filtered.get(k + 1).unwrap_or(&a);
            a + (b - a) * frac
        })
        .collect()
}

/// FIR low-pass; `cutoff` is a fraction of the input sample rate (0..0.5).
fn lowpass(x: &[f32], cutoff: f32) -> Vec<f32> {
    let h = lowpass_kernel(127, cutoff);
    (0..x.len()).map(|i| fir_at(x, &h, i)).collect()
}

/// Blackman-windowed sinc low-pass taps (odd `taps`, unity DC gain); `cutoff` is a fraction
/// of the sample rate.
fn lowpass_kernel(taps: usize, cutoff: f32) -> Vec<f32> {
    use std::f32::consts::PI;
    let m = (taps - 1) as f32;
    let mut h: Vec<f32> = (0..taps)
        .map(|n| {
            let t = n as f32 - m / 2.0;
            let sinc = if t == 0.0 { 2.0 * cutoff } else { (2.0 * PI * cutoff * t).sin() / (PI * t) };
            // Blackman window
            let w = 0.42 - 0.5 * (2.0 * PI * n as f32 / m).cos() + 0.08 * (4.0 * PI * n as f32 / m).cos();
            sinc * w
        })
        .collect();
    let sum: f32 = h.iter().sum();
    h.iter_mut().for_each(|v| *v /= sum);
    h
}

/// The kernel `h` centred on `x[centre]` (samples outside `x` count as zero).
fn fir_at(x: &[f32], h: &[f32], centre: usize) -> f32 {
    let half = (h.len() / 2) as isize;
    let mut acc = 0.0;
    for (j, hj) in h.iter().enumerate() {
        let idx = centre as isize + j as isize - half;
        if idx >= 0 && (idx as usize) < x.len() {
            acc += x[idx as usize] * hj;
        }
    }
    acc
}

/// G.711 mu-law encoder.
pub fn linear_to_ulaw(sample: i16) -> u8 {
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

#[cfg(test)]
fn ulaw_to_linear(u: u8) -> i16 {
    let u = !u;
    let sign = u & 0x80;
    let exponent = (u >> 4) & 0x07;
    let mantissa = u & 0x0F;
    let mag = ((((mantissa as i32) << 3) + 0x84) << exponent) - 0x84;
    (if sign != 0 { -mag } else { mag }) as i16
}

#[cfg(test)]
mod tests {
    #[test]
    fn highpass_kills_bass_keeps_mids() {
        let rate = 8000.0;
        let tone = |f: f32| -> Vec<f32> { (0..8000).map(|i| (2.0 * std::f32::consts::PI * f * i as f32 / rate).sin()).collect() };
        let rms = |x: &[f32]| (x[2000..].iter().map(|s| s * s).sum::<f32>() / (x.len() - 2000) as f32).sqrt();
        let mut low = tone(50.0);
        super::highpass(&mut low, 150.0, rate);
        let mut mid = tone(800.0);
        super::highpass(&mut mid, 150.0, rate);
        assert!(rms(&low) < 0.02, "50 Hz should be cut, rms {}", rms(&low));
        assert!(rms(&mid) > 0.68, "800 Hz should pass, rms {}", rms(&mid));
    }

    use super::*;

    #[test]
    fn ulaw_roundtrip_is_close() {
        assert_eq!(linear_to_ulaw(0), 0xFF, "silence");
        for s in [-32000i16, -1000, -1, 0, 1, 500, 12345, 32000] {
            let back = ulaw_to_linear(linear_to_ulaw(s)) as i32;
            let err = (back - s as i32).abs();
            assert!(err <= (s as i32).abs() / 16 + 8, "{s} -> {back}");
        }
    }

    #[test]
    fn resample_keeps_low_tone_and_length() {
        let from = 44100;
        let tone: Vec<f32> = (0..from).map(|i| (2.0 * std::f32::consts::PI * 200.0 * i as f32 / from as f32).sin()).collect();
        let out = resample(&tone, from as u32, 8000);
        assert!((out.len() as i32 - 8000).abs() <= 1);
        let peak = out[1000..7000].iter().fold(0f32, |m, s| m.max(s.abs()));
        assert!(peak > 0.9 && peak < 1.05, "peak {peak}");
    }

    #[test]
    fn resample_removes_tone_above_nyquist() {
        let from = 44100;
        let tone: Vec<f32> = (0..from).map(|i| (2.0 * std::f32::consts::PI * 10000.0 * i as f32 / from as f32).sin()).collect();
        let out = resample(&tone, from as u32, 8000);
        let peak = out[1000..7000].iter().fold(0f32, |m, s| m.max(s.abs()));
        assert!(peak < 0.05, "aliased peak {peak}");
    }

    #[test]
    fn decodes_wav_and_prepares_stereo() {
        // Minimal 16-bit stereo WAV, 0.5 s at 22050 Hz, left = 150 Hz tone, right = silence.
        let rate = 22050u32;
        let frames = rate / 2;
        let mut data = Vec::new();
        for i in 0..frames {
            let l = ((2.0 * std::f32::consts::PI * 150.0 * i as f32 / rate as f32).sin() * 20000.0) as i16;
            data.extend_from_slice(&l.to_le_bytes());
            data.extend_from_slice(&0i16.to_le_bytes());
        }
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&rate.to_le_bytes());
        wav.extend_from_slice(&(rate * 4).to_le_bytes());
        wav.extend_from_slice(&4u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&(data.len() as u32).to_le_bytes());
        wav.extend_from_slice(&data);

        let pcm = decode(wav, Some("wav")).unwrap();
        assert_eq!((pcm.channels, pcm.rate), (2, rate));
        let clip = prepare_with(&pcm, &PrepareOptions { rate: 8000, encoding: Encoding::Ulaw, routing: Routing::Stereo, gain: 1.0, bass_cut_hz: 0.0, start_secs: 0.0, max_secs: None }, &ChainKind::Legacy).unwrap();
        let (l, r) = (clip.left.unwrap(), clip.right.unwrap());
        assert!((l.len() as i32 - 4000).abs() <= 2);
        assert!(r.iter().all(|&b| ulaw_to_linear(b).abs() < 64), "right channel should be silent");
        let target = (DEFAULT_PEAK * 32767.0) as i16;
        assert!(l.iter().any(|&b| (ulaw_to_linear(b).abs() - target).abs() < 1500), "left should peak at the default headroom level");

        // Same input through the clarity chain: right stays silent, left is under the ceiling.
        for enc in [Encoding::Ulaw, Encoding::Pcm16] {
            let opts = PrepareOptions { rate: 8000, encoding: enc, routing: Routing::Stereo, gain: 4.0, bass_cut_hz: 0.0, start_secs: 0.0, max_secs: None };
            let clip = prepare_with(&pcm, &opts, &ChainKind::Clarity(ClarityOptions::default())).unwrap();
            let dec = |v: &[u8]| -> Vec<i16> {
                match enc {
                    Encoding::Ulaw => v.iter().map(|&b| ulaw_to_linear(b)).collect(),
                    Encoding::Pcm16 => v.chunks(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect(),
                }
            };
            let (l, r) = (dec(clip.left.as_ref().unwrap()), dec(clip.right.as_ref().unwrap()));
            assert!(l.len().abs_diff(4000) <= 2);
            assert!(r.iter().all(|s| s.abs() < 64));
            let ceiling = (ClarityOptions::default().ceiling() * 32767.0) as i32;
            // mu-law quantisation can round up by one step (~3% at the top segment).
            let slack = if enc == Encoding::Ulaw { ceiling / 30 } else { 1 };
            assert!(l.iter().all(|&s| (s as i32).abs() <= ceiling + slack));
        }
    }

    /// Every format the audio page accepts (index.html: MP3, WAV, FLAC, OGG, M4A/AAC) still
    /// decodes with the symphonia features listed in Cargo.toml. Fixtures: 0.25 s of a 440 Hz
    /// tone, mono 16 kHz, made with ffmpeg (tests/fixtures).
    #[test]
    fn decodes_every_accepted_format() {
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        for (file, ext) in [
            ("tone.mp3", "mp3"),
            ("tone.flac", "flac"),
            ("tone.ogg", "ogg"),
            ("tone.m4a", "m4a"),
            ("tone-alac.m4a", "m4a"),
            ("tone-adpcm.wav", "wav"),
        ] {
            let bytes = std::fs::read(fixtures.join(file)).unwrap();
            let pcm = decode(bytes, Some(ext)).unwrap_or_else(|e| panic!("{file}: {e:#}"));
            assert_eq!((pcm.channels, pcm.rate), (1, 16000), "{file}");
            // ~0.25 s (codec priming/padding may add or trim a frame).
            assert!((0.2..0.35).contains(&pcm.duration_secs()), "{file}: {} s", pcm.duration_secs());
            let peak = pcm.samples.iter().fold(0f32, |m, s| m.max(s.abs()));
            assert!(peak > 0.05, "{file}: silent (peak {peak})");
        }
    }

    #[test]
    #[ignore = "timing only: cargo test -p haptic-audio --release -- --ignored --nocapture"]
    fn clarity_speed_10min_stereo() {
        let rate = 44100u32;
        let n = rate as usize * 600;
        let samples: Vec<f32> = (0..n * 2).map(|i| (i as f32 * 0.0137).sin() * 0.5).collect();
        let pcm = Pcm { samples, channels: 2, rate };
        let t = std::time::Instant::now();
        let opts = PrepareOptions { rate: 8000, encoding: Encoding::Pcm16, routing: Routing::Stereo, gain: 1.0, bass_cut_hz: 0.0, start_secs: 0.0, max_secs: None };
        prepare_with(&pcm, &opts, &ChainKind::Clarity(ClarityOptions::default())).unwrap();
        eprintln!("10 min stereo 44.1k -> 8k s16: {:?}", t.elapsed());
    }
}
