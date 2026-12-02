//! The clarity chain: turns routed channels at the file's rate into limited samples at the
//! motor rate. Owns its resampler, filters and dynamics; the caller picks channels and encodes.
//!
//! Per channel, f64 throughout:
//! 1. DC block (1st-order HP at 20 Hz) at the input rate.
//! 2. Band-limited resample to the motor rate: Kaiser windowed-sinc, passband 0.45 x out
//!    rate, stopband from 0.5 x out rate, ~80 dB (two stages when the ratio is large).
//! 3. Steep high-pass (Butterworth, 6th order at 300 Hz by default) against grip rattle.
//! 4. Presence boost (+4 dB at 2 kHz; skipped when the centre is too close to Nyquist).
//! 5. 2-band compressor (LR4 split at 800 Hz / 600 Hz at 4 kHz), low band heavier.
//! 6. Loudness normalisation to a target RMS (gated, shared across channels so stereo balance
//!    survives) instead of peak normalisation.
//! 7. User gain, THEN a linked look-ahead peak limiter (3 ms, raised-cosine ramp, 60 ms
//!    release), so gain can never push past the ceiling.
//! 8. Safety soft clip that never exceeds the ceiling, 15 ms raised-cosine fades.
//! 9. Encode (mu-law or s16).

use std::f64::consts::PI;

/// One compressor band.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompBand {
    pub threshold_db: f64,
    pub ratio: f64,
    pub attack_ms: f64,
    pub release_ms: f64,
}

/// Settings for the clarity chain. Use [`ClarityOptions::for_rate`] for rate-appropriate
/// defaults; `Default` is the 8 kHz preset.
#[derive(Debug, Clone, PartialEq)]
pub struct ClarityOptions {
    /// High-pass corner, Hz. Clamped to 150..=600.
    pub hpf_hz: f64,
    /// High-pass order: 2, 4 or 6 (other values round to the nearest even order, max 8).
    pub hpf_order: usize,
    /// Peaking presence boost. Skipped when `presence_hz` >= 0.45 x motor rate.
    pub presence: bool,
    pub presence_hz: f64,
    pub presence_db: f64,
    pub presence_q: f64,
    /// 2-band compressor.
    pub compressor: bool,
    pub split_hz: f64,
    pub low: CompBand,
    pub high: CompBand,
    /// Programme loudness after compression (gated RMS, dBFS) at gain 1.0.
    pub target_rms_db: f64,
    /// Limiter ceiling, dBFS. Nothing leaves the chain above this.
    pub ceiling_db: f64,
    pub lookahead_ms: f64,
    pub limiter_release_ms: f64,
    /// Raised-cosine fade at both clip edges.
    pub fade_ms: f64,
}

impl Default for ClarityOptions {
    fn default() -> Self {
        Self::for_rate(8000)
    }
}

impl ClarityOptions {
    /// Defaults tuned for a motor rate (8000 or 4000; anything else gets the 8 kHz preset
    /// with the presence band skipped if it doesn't fit).
    pub fn for_rate(rate: u32) -> Self {
        let low_rate = rate <= 4000;
        Self {
            hpf_hz: 300.0,
            hpf_order: 6,
            presence: true,
            // 4 kHz: Nyquist is 2 kHz, so move presence down to 1.3 kHz at +3 dB.
            presence_hz: if low_rate { 1300.0 } else { 2000.0 },
            presence_db: if low_rate { 3.0 } else { 4.0 },
            presence_q: 1.0,
            compressor: true,
            split_hz: if low_rate { 600.0 } else { 800.0 },
            low: CompBand { threshold_db: -26.0, ratio: 3.0, attack_ms: 5.0, release_ms: 100.0 },
            high: CompBand { threshold_db: -22.0, ratio: 2.0, attack_ms: 3.0, release_ms: 60.0 },
            target_rms_db: -18.0,
            ceiling_db: -1.5,
            lookahead_ms: 3.0,
            limiter_release_ms: 60.0,
            fade_ms: 15.0,
        }
    }

    pub fn ceiling(&self) -> f64 {
        db_to_lin(self.ceiling_db.min(0.0))
    }
}

pub fn db_to_lin(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

pub fn lin_to_db(x: f64) -> f64 {
    20.0 * x.max(1e-12).log10()
}

// ---------------------------------------------------------------------------------------
// Chain driver
// ---------------------------------------------------------------------------------------

/// Run the clarity chain on 1 or 2 channels at `in_rate`, producing samples at `out_rate`
/// in -ceiling..=ceiling. `gain` is linear, 1.0 = `target_rms_db`.
pub fn process(chans: &[Vec<f32>], in_rate: u32, out_rate: u32, opt: &ClarityOptions, gain: f64) -> Vec<Vec<f64>> {
    let fs = out_rate as f64;
    let mut out: Vec<Vec<f64>> = chans
        .iter()
        .map(|x| {
            let mut v: Vec<f64> = x.iter().map(|&s| s as f64).collect();
            dc_block(&mut v, in_rate as f64);
            let mut y = resample(&v, in_rate as f64, fs);
            let hpf = opt.hpf_hz.clamp(150.0, 600.0);
            if hpf < 0.45 * fs {
                butterworth_highpass(&mut y, hpf, fs, opt.hpf_order);
            }
            if opt.presence && opt.presence_hz < 0.45 * fs {
                Biquad::peaking(opt.presence_hz, opt.presence_q, opt.presence_db, fs).run(&mut y);
            }
            y
        })
        .collect();

    if opt.compressor {
        // Put the programme at a known level so the thresholds mean something.
        normalize_rms(&mut out, fs, -20.0);
        for y in out.iter_mut() {
            compress_2band(y, fs, opt.split_hz.min(0.4 * fs), opt.low, opt.high);
        }
    }
    normalize_rms(&mut out, fs, opt.target_rms_db);
    let g = gain.max(0.0);
    for y in out.iter_mut() {
        y.iter_mut().for_each(|s| *s *= g);
    }
    let ceiling = opt.ceiling();
    limit(&mut out, fs, ceiling, opt.lookahead_ms, opt.limiter_release_ms);
    for y in out.iter_mut() {
        for s in y.iter_mut() {
            *s = safety_clip(*s, ceiling);
        }
        fade_edges(y, fs, opt.fade_ms);
    }
    out
}

/// 1st-order DC-blocking high-pass at 20 Hz.
pub fn dc_block(x: &mut [f64], fs: f64) {
    let r = (-2.0 * PI * 20.0 / fs).exp();
    let (mut x1, mut y1) = (0.0, 0.0);
    for s in x.iter_mut() {
        let y = *s - x1 + r * y1;
        x1 = *s;
        y1 = y;
        *s = y;
    }
}

// ---------------------------------------------------------------------------------------
// Biquads
// ---------------------------------------------------------------------------------------

/// RBJ biquad, direct form I, f64.
#[derive(Debug, Clone, Copy)]
pub struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    x1: f64,
    x2: f64,
    y1: f64,
    y2: f64,
}

impl Biquad {
    fn from_raw(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Self {
        Self { b: [b0 / a0, b1 / a0, b2 / a0], a: [a1 / a0, a2 / a0], x1: 0.0, x2: 0.0, y1: 0.0, y2: 0.0 }
    }

    pub fn highpass(f: f64, q: f64, fs: f64) -> Self {
        let w0 = 2.0 * PI * f / fs;
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * q);
        Self::from_raw((1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0, 1.0 + alpha, -2.0 * cos, 1.0 - alpha)
    }

    pub fn lowpass(f: f64, q: f64, fs: f64) -> Self {
        let w0 = 2.0 * PI * f / fs;
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * q);
        Self::from_raw((1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0, 1.0 + alpha, -2.0 * cos, 1.0 - alpha)
    }

    pub fn peaking(f: f64, q: f64, gain_db: f64, fs: f64) -> Self {
        let a = 10f64.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * f / fs;
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * q);
        Self::from_raw(1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a, 1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a)
    }

    #[inline]
    pub fn tick(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.b[1] * self.x1 + self.b[2] * self.x2 - self.a[0] * self.y1 - self.a[1] * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }

    pub fn run(mut self, x: &mut [f64]) {
        x.iter_mut().for_each(|s| *s = self.tick(*s));
    }

    /// Magnitude response at `f` Hz.
    #[cfg(test)]
    fn magnitude(&self, f: f64, fs: f64) -> f64 {
        let w = 2.0 * PI * f / fs;
        let z1 = (w.cos(), -w.sin());
        let z2 = ((2.0 * w).cos(), -(2.0 * w).sin());
        let num = (self.b[0] + self.b[1] * z1.0 + self.b[2] * z2.0, self.b[1] * z1.1 + self.b[2] * z2.1);
        let den = (1.0 + self.a[0] * z1.0 + self.a[1] * z2.0, self.a[0] * z1.1 + self.a[1] * z2.1);
        (num.0.hypot(num.1)) / (den.0.hypot(den.1))
    }
}

/// Butterworth high-pass sections (even `order`, 2..=8).
pub fn butterworth_highpass_sections(f: f64, fs: f64, order: usize) -> Vec<Biquad> {
    let n = order.clamp(2, 8).div_ceil(2) * 2;
    (1..=n / 2)
        .map(|k| {
            let q = 1.0 / (2.0 * ((2 * k - 1) as f64 * PI / (2 * n) as f64).cos());
            Biquad::highpass(f, q, fs)
        })
        .collect()
}

pub fn butterworth_highpass(x: &mut [f64], f: f64, fs: f64, order: usize) {
    for s in butterworth_highpass_sections(f, fs, order) {
        s.run(x);
    }
}

// ---------------------------------------------------------------------------------------
// Resampler: Kaiser windowed sinc
// ---------------------------------------------------------------------------------------

/// Stopband attenuation target for the resampler, dB.
const RESAMPLE_ATTEN_DB: f64 = 80.0;

/// Band-limited resample, `from` -> `to` Hz: passband 0.45 x min(from, to), stopband from
/// 0.5 x min(from, to). Large downsampling ratios go through a cheap integer pre-decimation
/// stage first (its transition band can be wide because the second stage cleans up).
pub fn resample(input: &[f64], from: f64, to: f64) -> Vec<f64> {
    if input.is_empty() || from <= 0.0 || to <= 0.0 {
        return Vec::new();
    }
    if (from - to).abs() < 1e-9 {
        return input.to_vec();
    }
    let bw = from.min(to);
    let k = (from / (2.0 * to)).floor() as usize;
    if k >= 2 {
        let r1 = from / k as f64;
        // Stage 1 must keep 0..0.5*to and kill everything that would fold into it at r1.
        let stage1 = resample_kaiser(input, from, r1, 0.5 * to, r1 - 0.5 * to, RESAMPLE_ATTEN_DB);
        return resample_kaiser(&stage1, r1, to, 0.45 * to, 0.5 * to, RESAMPLE_ATTEN_DB);
    }
    resample_kaiser(input, from, to, 0.45 * bw, 0.5 * bw, RESAMPLE_ATTEN_DB)
}

/// One Kaiser windowed-sinc resampling stage with explicit band edges (Hz).
pub fn resample_kaiser(input: &[f64], from: f64, to: f64, pass_hz: f64, stop_hz: f64, atten_db: f64) -> Vec<f64> {
    if input.is_empty() {
        return Vec::new();
    }
    let kernel = SincKernel::new(from, pass_hz, stop_hz, atten_db);
    if let Some(y) = polyphase(input, from, to, &kernel) {
        return y;
    }
    let step = from / to;
    let n_out = ((input.len() as f64) / step).floor() as usize;
    let half = kernel.half;
    let len = input.len() as isize;
    (0..n_out)
        .map(|i| {
            let t = i as f64 * step;
            let k0 = ((t - half).ceil() as isize).max(0);
            let k1 = ((t + half).floor() as isize).min(len - 1);
            let mut acc = 0.0;
            let mut k = k0;
            while k <= k1 {
                acc += input[k as usize] * kernel.at((t - k as f64).abs());
                k += 1;
            }
            acc
        })
        .collect()
}

/// Exact polyphase path for integer rates with at most 4096 phases: one coefficient row per
/// output phase, applied as a contiguous dot product. Same response as the table path.
fn polyphase(input: &[f64], from: f64, to: f64, kernel: &SincKernel) -> Option<Vec<f64>> {
    if from.fract() != 0.0 || to.fract() != 0.0 {
        return None;
    }
    let (f, t) = (from as u64, to as u64);
    let g = gcd(f, t);
    let (up, down) = (t / g, f / g); // output i sits at input position i*down/up
    if up > 4096 {
        return None;
    }
    let half = kernel.half;
    let width = (2.0 * half).ceil() as usize + 2;
    // Row p: taps for input indices base-off .. base-off+width, base = floor(i*down/up).
    let off = half.ceil() as isize;
    let rows: Vec<Vec<f64>> = (0..up)
        .map(|p| {
            let frac = p as f64 / up as f64;
            (0..width).map(|j| kernel.exact(frac - (j as isize - off) as f64)).collect()
        })
        .collect();
    let n_out = ((input.len() as f64) * to / from).floor() as usize;
    let len = input.len() as isize;
    Some(
        (0..n_out as u64)
            .map(|i| {
                let pos = i * down;
                let base = (pos / up) as isize;
                let row = &rows[(pos % up) as usize];
                let start = base - off;
                let (lo, hi) = (start.max(0), (start + width as isize).min(len));
                if lo >= hi {
                    return 0.0;
                }
                let taps = &row[(lo - start) as usize..(hi - start) as usize];
                input[lo as usize..hi as usize].iter().zip(taps).map(|(x, h)| x * h).sum()
            })
            .collect(),
    )
}

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// Tabulated windowed-sinc kernel in units of input samples.
struct SincKernel {
    /// Half-width, input samples.
    half: f64,
    fc: f64,
    beta: f64,
    table: Vec<f64>,
}

const KERNEL_OVERSAMPLE: f64 = 512.0;

impl SincKernel {
    fn new(fs: f64, pass_hz: f64, stop_hz: f64, atten_db: f64) -> Self {
        let fc = 0.5 * (pass_hz + stop_hz) / fs; // cycles per input sample
        let dw = 2.0 * PI * (stop_hz - pass_hz).max(1.0) / fs;
        let taps = ((atten_db - 7.95) / (2.285 * dw)).ceil().max(8.0);
        let half = taps / 2.0;
        let beta = kaiser_beta(atten_db);
        let i0b = bessel_i0(beta);
        let mut k = Self { half, fc, beta, table: Vec::new() };
        let n = (half * KERNEL_OVERSAMPLE).ceil() as usize + 2;
        k.table = (0..n).map(|j| k.eval(j as f64 / KERNEL_OVERSAMPLE, i0b)).collect();
        k
    }

    fn eval(&self, t: f64, i0b: f64) -> f64 {
        let t = t.abs();
        if t >= self.half {
            return 0.0;
        }
        let x = 2.0 * self.fc * t;
        let sinc = if x < 1e-12 { 1.0 } else { (PI * x).sin() / (PI * x) };
        let r = t / self.half;
        let w = bessel_i0(self.beta * (1.0 - r * r).max(0.0).sqrt()) / i0b;
        2.0 * self.fc * sinc * w
    }

    fn exact(&self, t: f64) -> f64 {
        self.eval(t, bessel_i0(self.beta))
    }

    #[inline]
    fn at(&self, t: f64) -> f64 {
        let p = t * KERNEL_OVERSAMPLE;
        let i = p as usize;
        if i + 1 >= self.table.len() {
            return 0.0;
        }
        let f = p - i as f64;
        self.table[i] + (self.table[i + 1] - self.table[i]) * f
    }
}

fn kaiser_beta(a: f64) -> f64 {
    if a > 50.0 {
        0.1102 * (a - 8.7)
    } else if a >= 21.0 {
        0.5842 * (a - 21.0).powf(0.4) + 0.07886 * (a - 21.0)
    } else {
        0.0
    }
}

fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let h = x / 2.0;
    for k in 1..64 {
        term *= (h / k as f64) * (h / k as f64);
        sum += term;
        if term < sum * 1e-17 {
            break;
        }
    }
    sum
}

// ---------------------------------------------------------------------------------------
// Dynamics
// ---------------------------------------------------------------------------------------

/// Gated RMS over 50 ms blocks (absolute gate -60 dBFS, relative gate -10 dB), all channels.
pub fn gated_rms(chans: &[Vec<f64>], fs: f64) -> f64 {
    let block = ((fs * 0.05) as usize).max(1);
    let mut powers = Vec::new();
    for x in chans {
        for b in x.chunks(block) {
            powers.push(b.iter().map(|s| s * s).sum::<f64>() / b.len() as f64);
        }
    }
    let abs_gate = db_to_lin(-60.0).powi(2);
    let loud: Vec<f64> = powers.iter().copied().filter(|&p| p > abs_gate).collect();
    if loud.is_empty() {
        return 0.0;
    }
    let mean = loud.iter().sum::<f64>() / loud.len() as f64;
    let kept: Vec<f64> = loud.into_iter().filter(|&p| p > mean * 0.1).collect();
    (kept.iter().sum::<f64>() / kept.len().max(1) as f64).sqrt()
}

/// Scale all channels by one factor so the gated RMS hits `target_db`.
pub fn normalize_rms(chans: &mut [Vec<f64>], fs: f64, target_db: f64) {
    let rms = gated_rms(chans, fs);
    if rms <= 1e-9 {
        return;
    }
    let g = db_to_lin(target_db) / rms;
    for x in chans.iter_mut() {
        x.iter_mut().for_each(|s| *s *= g);
    }
}

fn one_pole(ms: f64, fs: f64) -> f64 {
    (-1.0 / (ms.max(0.01) * 1e-3 * fs)).exp()
}

/// Feed-forward peak compressor, in place.
pub fn compress(x: &mut [f64], fs: f64, band: CompBand) {
    let (att, rel) = (one_pole(band.attack_ms, fs), one_pole(band.release_ms, fs));
    let ratio = band.ratio.max(1.0);
    let mut env = 0.0f64;
    for s in x.iter_mut() {
        let a = s.abs();
        let c = if a > env { att } else { rel };
        env = c * env + (1.0 - c) * a;
        let lvl = lin_to_db(env);
        if lvl > band.threshold_db {
            let out = band.threshold_db + (lvl - band.threshold_db) / ratio;
            *s *= db_to_lin(out - lvl);
        }
    }
}

/// LR4 split at `split_hz`, compress each band, sum.
pub fn compress_2band(x: &mut [f64], fs: f64, split_hz: f64, low: CompBand, high: CompBand) {
    let q = std::f64::consts::FRAC_1_SQRT_2;
    let mut lo = x.to_vec();
    Biquad::lowpass(split_hz, q, fs).run(&mut lo);
    Biquad::lowpass(split_hz, q, fs).run(&mut lo);
    let mut hi = x.to_vec();
    Biquad::highpass(split_hz, q, fs).run(&mut hi);
    Biquad::highpass(split_hz, q, fs).run(&mut hi);
    compress(&mut lo, fs, low);
    compress(&mut hi, fs, high);
    for (i, s) in x.iter_mut().enumerate() {
        *s = lo[i] + hi[i];
    }
}

/// Linked look-ahead peak limiter. Guarantees |y| <= ceiling for every sample: the gain at
/// sample n is a convex (raised-cosine weighted) combination of look-ahead minima that all
/// include n's own required gain, then a release recursion that can only lower it further.
pub fn limit(chans: &mut [Vec<f64>], fs: f64, ceiling: f64, lookahead_ms: f64, release_ms: f64) {
    let n = chans.iter().map(Vec::len).max().unwrap_or(0);
    if n == 0 {
        return;
    }
    let l = ((lookahead_ms * 1e-3 * fs).round() as usize).max(1);
    let req: Vec<f64> = (0..n)
        .map(|i| {
            let peak = chans.iter().filter_map(|c| c.get(i)).fold(0.0f64, |m, s| m.max(s.abs()));
            if peak > ceiling { ceiling / peak } else { 1.0 }
        })
        .collect();
    // hmin[j] = min(req[j..=j+l])
    let hmin: Vec<f64> = (0..n).map(|j| req[j..(j + l + 1).min(n)].iter().copied().fold(1.0, f64::min)).collect();
    // Raised-cosine weights over j in [i-l, i].
    let w: Vec<f64> = (0..=l).map(|k| 0.5 - 0.5 * (2.0 * PI * (k as f64 + 0.5) / (l + 1) as f64).cos()).collect();
    let rel = 1.0 - one_pole(release_ms, fs);
    let mut g_prev = 1.0f64;
    for i in 0..n {
        let (mut acc, mut wsum) = (0.0, 0.0);
        for (k, wk) in w.iter().enumerate() {
            // j = i - l + k; window [j, j+l] always contains i. Before the clip start the
            // missing samples are silence (required gain 1).
            let j = i as isize - l as isize + k as isize;
            let h = if j >= 0 { hmin[j as usize] } else { req[..=((j + l as isize) as usize).min(n - 1)].iter().copied().fold(1.0, f64::min) };
            acc += wk * h;
            wsum += wk;
        }
        let smooth = (acc / wsum).min(req[i]);
        let released = g_prev + (1.0 - g_prev) * rel;
        let g = smooth.min(released);
        g_prev = g;
        for c in chans.iter_mut() {
            if let Some(s) = c.get_mut(i) {
                *s *= g;
                // Float rounding guard; the maths above already ensures this.
                *s = s.clamp(-ceiling, ceiling);
            }
        }
    }
}

/// Identity below 95% of the ceiling, then a tanh knee that approaches but never exceeds it.
pub fn safety_clip(x: f64, ceiling: f64) -> f64 {
    let knee = 0.95 * ceiling;
    let a = x.abs();
    if a <= knee {
        x
    } else {
        let room = ceiling - knee;
        x.signum() * (knee + room * ((a - knee) / room).tanh()).min(ceiling)
    }
}

/// Raised-cosine fade in and out over `ms`.
pub fn fade_edges(x: &mut [f64], fs: f64, ms: f64) {
    let n = ((fs * ms * 1e-3) as usize).min(x.len() / 2);
    let len = x.len();
    for i in 0..n {
        let g = 0.5 - 0.5 * (PI * i as f64 / n as f64).cos();
        x[i] *= g;
        x[len - 1 - i] *= g;
    }
}

// ---------------------------------------------------------------------------------------
// Encoders
// ---------------------------------------------------------------------------------------

fn to_i16(x: f64) -> i16 {
    (x * 32767.0).round().clamp(-32768.0, 32767.0) as i16
}

/// Signed 16-bit little-endian.
pub fn encode_s16(x: &[f64]) -> Vec<u8> {
    x.iter().flat_map(|&s| to_i16(s).to_le_bytes()).collect()
}

/// G.711 mu-law.
pub fn encode_ulaw(x: &[f64]) -> Vec<u8> {
    x.iter().map(|&s| crate::linear_to_ulaw(to_i16(s))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(f: f64, fs: f64, n: usize, amp: f64) -> Vec<f64> {
        (0..n).map(|i| amp * (2.0 * PI * f * i as f64 / fs).sin()).collect()
    }

    fn rms(x: &[f64]) -> f64 {
        (x.iter().map(|s| s * s).sum::<f64>() / x.len().max(1) as f64).sqrt()
    }

    fn hpf_gain_db(f: f64, fc: f64, fs: f64, order: usize) -> f64 {
        let mut x = tone(f, fs, fs as usize * 2, 1.0);
        butterworth_highpass(&mut x, fc, fs, order);
        lin_to_db(rms(&x[fs as usize..]) / std::f64::consts::FRAC_1_SQRT_2)
    }

    #[test]
    fn hpf_attenuates_bass_and_is_flat_in_passband() {
        for fs in [8000.0, 4000.0] {
            let a100 = hpf_gain_db(100.0, 300.0, fs, 6);
            assert!(a100 <= -30.0, "100 Hz at fs {fs}: {a100:.1} dB");
            let a300 = hpf_gain_db(300.0, 300.0, fs, 6);
            assert!((a300 + 3.01).abs() < 0.3, "corner should be -3 dB, got {a300:.2}");
        }
        // Passband ripple: analytic response, 800..3500 Hz at 8 kHz within 0.1 dB.
        let secs = butterworth_highpass_sections(300.0, 8000.0, 6);
        let mut f = 800.0;
        while f <= 3500.0 {
            let g: f64 = secs.iter().map(|s| s.magnitude(f, 8000.0)).product();
            assert!(lin_to_db(g).abs() < 0.1, "{f} Hz: {:.3} dB", lin_to_db(g));
            f += 50.0;
        }
        // Monotonic Butterworth: no peaking anywhere in 300..3999 Hz.
        let mut f = 300.0;
        while f < 4000.0 {
            let g: f64 = secs.iter().map(|s| s.magnitude(f, 8000.0)).product();
            assert!(g <= 1.0 + 1e-9, "{f} Hz overshoots: {g}");
            f += 10.0;
        }
    }

    #[test]
    fn peaking_hits_requested_gain() {
        let b = Biquad::peaking(2000.0, 1.0, 4.0, 8000.0);
        assert!((lin_to_db(b.magnitude(2000.0, 8000.0)) - 4.0).abs() < 0.01);
        assert!(lin_to_db(b.magnitude(300.0, 8000.0)).abs() < 0.5);
    }

    #[test]
    fn resampler_passband_and_alias_rejection() {
        let from = 44100.0;
        let n = 44100;
        // 1 kHz passes at unity.
        let y = resample(&tone(1000.0, from, n, 0.5), from, 8000.0);
        assert!((y.len() as i64 - 8000).abs() <= 1);
        let g = lin_to_db(rms(&y[1000..7000]) / (0.5 * std::f64::consts::FRAC_1_SQRT_2));
        assert!(g.abs() < 0.05, "1 kHz gain {g:.3} dB");
        // 3.5 kHz (inside the 0.45 passband) also passes.
        let y = resample(&tone(3500.0, from, n, 0.5), from, 8000.0);
        let g = lin_to_db(rms(&y[1000..7000]) / (0.5 * std::f64::consts::FRAC_1_SQRT_2));
        assert!(g.abs() < 0.1, "3.5 kHz gain {g:.3} dB");
        // Tones above the output Nyquist must not fold back.
        for f in [4500.0, 5000.0, 7000.0, 10000.0, 15000.0] {
            let y = resample(&tone(f, from, n, 0.5), from, 8000.0);
            let a = lin_to_db(rms(&y[1000..7000]) / (0.5 * std::f64::consts::FRAC_1_SQRT_2));
            assert!(a < -70.0, "{f} Hz aliased at {a:.1} dB");
        }
        // 4 kHz output, 48 kHz input (different stage split).
        let y = resample(&tone(2600.0, 48000.0, 48000, 0.5), 48000.0, 4000.0);
        let a = lin_to_db(rms(&y[500..3500]) / (0.5 * std::f64::consts::FRAC_1_SQRT_2));
        assert!(a < -70.0, "2.6 kHz into 4 kHz aliased at {a:.1} dB");
        let y = resample(&tone(1000.0, 48000.0, 48000, 0.5), 48000.0, 4000.0);
        let g = lin_to_db(rms(&y[500..3500]) / (0.5 * std::f64::consts::FRAC_1_SQRT_2));
        assert!(g.abs() < 0.05, "1 kHz at 4k out {g:.3} dB");
    }

    #[test]
    fn resampler_upsamples_cleanly() {
        let y = resample(&tone(500.0, 4000.0, 4000, 0.5), 4000.0, 8000.0);
        assert!((y.len() as i64 - 8000).abs() <= 1);
        let g = lin_to_db(rms(&y[1000..7000]) / (0.5 * std::f64::consts::FRAC_1_SQRT_2));
        assert!(g.abs() < 0.05, "{g}");
    }

    #[test]
    fn limiter_never_exceeds_ceiling() {
        let fs = 8000.0;
        let ceiling = db_to_lin(-1.5);
        // Loud bursts, single-sample spikes, stereo with different peaks.
        let mut l: Vec<f64> = tone(700.0, fs, 16000, 3.0);
        let mut r: Vec<f64> = tone(1900.0, fs, 16000, 0.5);
        for i in (0..16000).step_by(997) {
            l[i] = 8.0;
            r[(i + 3) % 16000] = -12.0;
        }
        l[0] = 5.0; // spike at the very first sample
        r[15999] = 9.0; // and at the very last
        let mut chans = vec![l, r];
        limit(&mut chans, fs, ceiling, 3.0, 60.0);
        for c in &chans {
            let peak = c.iter().fold(0.0f64, |m, s| m.max(s.abs()));
            assert!(peak <= ceiling + 1e-12, "peak {peak} > ceiling {ceiling}");
        }
        // Quiet material is untouched.
        let mut q = vec![tone(1000.0, fs, 8000, 0.3)];
        let orig = q[0].clone();
        limit(&mut q, fs, ceiling, 3.0, 60.0);
        assert!(q[0].iter().zip(&orig).all(|(a, b)| (a - b).abs() < 1e-12));
    }

    #[test]
    fn full_chain_respects_ceiling_even_with_huge_gain() {
        let fs_in = 44100.0;
        let x: Vec<f32> = (0..44100)
            .map(|i| {
                let t = i as f64 / fs_in;
                ((2.0 * PI * 600.0 * t).sin() * 0.8 + (2.0 * PI * 80.0 * t).sin() * 0.9) as f32
            })
            .collect();
        let opt = ClarityOptions::for_rate(8000);
        let out = process(&[x.clone(), x], 44100, 8000, &opt, 4.0);
        let c = opt.ceiling();
        for ch in &out {
            assert!(ch.iter().all(|s| s.abs() <= c + 1e-12));
            assert!(ch.len().abs_diff(8000) <= 1);
        }
        // Loudness lands near target at gain 1.
        let out = process(&[(0..44100).map(|i| ((2.0 * PI * 1000.0 * i as f64 / fs_in).sin() * 0.05) as f32).collect()], 44100, 8000, &opt, 1.0);
        let lvl = lin_to_db(rms(&out[0][800..7200]));
        assert!((lvl - opt.target_rms_db).abs() < 1.5, "level {lvl:.1} dBFS");
    }

    #[test]
    fn soft_clip_is_bounded_and_transparent_below_knee() {
        let c = db_to_lin(-1.5);
        assert_eq!(safety_clip(0.5, c), 0.5);
        for x in [0.9, 1.0, 2.0, 100.0, -50.0] {
            assert!(safety_clip(x, c).abs() <= c);
        }
    }

    #[test]
    fn encoders_round_trip() {
        let x = tone(440.0, 8000.0, 800, 0.7);
        let s16 = encode_s16(&x);
        for (i, ch) in s16.chunks(2).enumerate() {
            let v = i16::from_le_bytes([ch[0], ch[1]]) as f64 / 32767.0;
            assert!((v - x[i]).abs() <= 0.5 / 32767.0 + 1e-12);
        }
        let u = encode_ulaw(&x);
        let back: Vec<f64> = u.iter().map(|&b| crate::ulaw_to_linear(b) as f64 / 32767.0).collect();
        let err = rms(&back.iter().zip(&x).map(|(a, b)| a - b).collect::<Vec<_>>());
        // mu-law SNR is ~35-38 dB.
        let snr = lin_to_db(rms(&x) / err);
        assert!(snr > 33.0, "SNR {snr:.1} dB");
        assert_eq!(encode_ulaw(&[0.0]), vec![0xFF], "silence");
    }
}
