//! Trackpad melody: offline analysis of a clip into two tone voices for the trackpad
//! actuators, which can't take PCM but play clean, clickless 0x83 sine tones. The left pad
//! gets the melody; the right pad gets the next strongest distinct note, or doubles the
//! melody when there is none.
//!
//! Pipeline:
//! mono mix of the selection -> decimate to ~16-22 kHz -> STFT (Hann, ~46 ms, zero-padded,
//! one frame per `hop_ms`) -> peak picking with parabolic interpolation -> light spectral
//! whitening -> harmonic-sum salience (candidates are spectral peaks in the band; each scores
//! its harmonic series, with a penalty when a strong peak sits an octave below it) -> Viterbi
//! tracking (penalises jumps, extra for octave jumps) for voice 1 -> remove voice 1's harmonic
//! series, track voice 2 the same way -> gate, drop blips, hold through brief dips,
//! median-smooth pitch, fold into the pad range with hysteresis -> map level to pad gain with
//! a loudness tilt for the pad response.

use crate::Pcm;

/// Analysis parameters. Defaults are tuned on synthetic signals and the by-ear pad
/// measurements (loudest ~280 Hz, faint above a few kHz, gains -30..+6 dB clean).
#[derive(Debug, Clone)]
pub struct MelodyOptions {
    /// Frame hop: 10 ms wired, 20 ms over the puck.
    pub hop_ms: u32,
    /// STFT window length (Hann), zero-padded to at least 2x the next power of two.
    pub window_ms: f32,
    /// Band where the melody (voice fundamentals) is searched.
    pub band_lo_hz: f32,
    pub band_hi_hz: f32,
    /// Spectral whitening exponent (0 = off, 1 = full): peak / local-mean^w. Light whitening
    /// keeps a loud bass or one dominant partial from swamping the lead.
    pub whitening: f32,
    /// Half-width of the whitening envelope (Hz).
    pub whitening_width_hz: f32,
    /// Harmonics summed per candidate, and the weight decay per harmonic.
    pub harmonics: usize,
    pub harmonic_decay: f32,
    /// Relative frequency tolerance for matching a peak to a harmonic (0.03 = 3%, ~half a
    /// semitone).
    pub tolerance: f32,
    /// Salience factor when a peak at f/2 is at least half as strong (f is probably an overtone).
    pub subharmonic_penalty: f32,
    /// Candidates kept per frame for the tracker.
    pub max_candidates: usize,
    /// Tracker costs. Observation cost is -ln(salience / best salience in the frame).
    pub jump_cost_per_octave: f32,
    /// Extra cost for a jump of (about) one or two octaves: suppresses octave flicker.
    pub octave_jump_cost: f32,
    /// Cost of starting or ending a note.
    pub voicing_cost: f32,
    /// Cost of choosing silence while candidates exist.
    pub silence_cost: f32,
    /// Notes shorter than this are dropped (blips).
    pub min_note_ms: u32,
    /// Gaps up to this long inside a note are bridged (holds a note through brief dips).
    pub hold_ms: u32,
    /// Median filter length (frames, odd) on log pitch within a note.
    pub median_frames: usize,
    /// Output pitch range; pitches outside are moved by octaves (with hysteresis).
    pub fold_lo_hz: f32,
    pub fold_hi_hz: f32,
    /// Silence gate, relative to the running reference level (dB below it).
    pub gate_db: f32,
    /// Absolute floor (dBFS of the voice's harmonic energy): below is silence.
    pub floor_dbfs: f32,
    /// Running max release, dB/s.
    pub release_db_per_s: f32,
    /// The reference never drops more than this below the whole-clip max, so quiet passages
    /// stay quieter than loud ones.
    pub global_window_db: f32,
    /// Pad gain range: the reference level maps to `gain_max_db`, `range_db` below it to
    /// `gain_min_db`.
    pub gain_min_db: f32,
    pub gain_max_db: f32,
    pub range_db: f32,
    /// Loudness compensation for the pad response: +`tilt_db_per_octave` above
    /// `tilt_start_hz`, at most `tilt_max_db`.
    pub tilt_start_hz: f32,
    pub tilt_db_per_octave: f32,
    pub tilt_max_db: f32,
    /// Hard ceiling after the tilt (measured clean up to +6 dB).
    pub gain_ceiling_db: f32,
    /// Voice 2 must be at least this far from voice 1 (semitones, after octave folding the
    /// voices may still coincide; that's allowed).
    pub second_min_semitones: f32,
}

impl Default for MelodyOptions {
    fn default() -> Self {
        Self {
            hop_ms: 10,
            window_ms: 46.0,
            band_lo_hz: 180.0,
            band_hi_hz: 2000.0,
            whitening: 0.5,
            whitening_width_hz: 150.0,
            harmonics: 8,
            harmonic_decay: 0.8,
            tolerance: 0.03,
            subharmonic_penalty: 0.6,
            max_candidates: 6,
            jump_cost_per_octave: 3.0,
            octave_jump_cost: 1.5,
            voicing_cost: 0.5,
            silence_cost: 3.0,
            min_note_ms: 30,
            hold_ms: 50,
            median_frames: 5,
            fold_lo_hz: 220.0,
            fold_hi_hz: 1600.0,
            gate_db: 36.0,
            floor_dbfs: -60.0,
            release_db_per_s: 6.0,
            global_window_db: 24.0,
            gain_min_db: -30.0,
            gain_max_db: 3.0,
            range_db: 30.0,
            tilt_start_hz: 600.0,
            tilt_db_per_octave: 4.0,
            tilt_max_db: 6.0,
            gain_ceiling_db: 6.0,
            second_min_semitones: 1.0,
        }
    }
}

impl MelodyOptions {
    pub fn with_hop(hop_ms: u32) -> Self {
        Self { hop_ms: hop_ms.max(1), ..Self::default() }
    }
}

/// One hop of pad output: (frequency Hz, pad gain dB) per pad, None = silent.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ToneFrame {
    pub left: Option<(f32, i8)>,
    pub right: Option<(f32, i8)>,
}

/// Analysis result: frame `i` starts at `i * hop_ms` from the start of the selection.
#[derive(Debug, Clone)]
pub struct Melody {
    pub hop_ms: u32,
    pub frames: Vec<ToneFrame>,
}

impl Melody {
    pub fn duration_secs(&self) -> f64 {
        self.frames.len() as f64 * self.hop_ms as f64 / 1000.0
    }
}

/// Analyse `pcm` (from `start_secs`, at most `max_secs`) into two pad voices.
pub fn analyze(pcm: &Pcm, start_secs: f64, max_secs: Option<f64>, o: &MelodyOptions) -> Melody {
    let hop_ms = o.hop_ms.max(1);
    let (x, sr) = mono_decimated(pcm, start_secs, max_secs);
    let hop = sr as f64 * hop_ms as f64 / 1000.0;
    let n_frames = if x.is_empty() { 0 } else { (x.len() as f64 / hop).ceil() as usize };
    if n_frames == 0 {
        return Melody { hop_ms, frames: Vec::new() };
    }

    // 1. STFT + peaks.
    let win = ((o.window_ms / 1000.0 * sr as f32) as usize).max(64);
    let nfft = (win.next_power_of_two() * 2).max(2048);
    let fft = Fft::new(nfft);
    let hann: Vec<f32> = (0..win).map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / win as f32).cos()).collect();
    let norm = 2.0 / hann.iter().sum::<f32>();
    let bin_hz = sr as f32 / nfft as f32;
    let (mut re, mut im) = (vec![0f32; nfft], vec![0f32; nfft]);
    let mut mag = vec![0f32; nfft / 2 + 1];
    let mut prefix = vec![0f64; nfft / 2 + 2];
    let peak_hi = (o.band_hi_hz * o.harmonics as f32).min(sr as f32 * 0.45).min(6000.0);
    let wbins = (o.whitening_width_hz / bin_hz).round().max(1.0) as usize;
    let mut peaks: Vec<Vec<Peak>> = Vec::with_capacity(n_frames);
    for t in 0..n_frames {
        let centre = (t as f64 * hop + hop / 2.0) as isize;
        let start = centre - win as isize / 2;
        re.fill(0.0);
        im.fill(0.0);
        for i in 0..win {
            let j = start + i as isize;
            if j >= 0 && (j as usize) < x.len() {
                re[i] = x[j as usize] * hann[i];
            }
        }
        fft.run(&mut re, &mut im);
        for k in 0..mag.len() {
            mag[k] = (re[k] * re[k] + im[k] * im[k]).sqrt() * norm;
        }
        for k in 0..mag.len() {
            prefix[k + 1] = prefix[k] + mag[k] as f64;
        }
        peaks.push(pick_peaks(&mag, &prefix, bin_hz, wbins, peak_hi, o));
    }

    // 2. Voice 1: harmonic-sum candidates, tracked.
    let c1: Vec<Vec<Cand>> = peaks.iter().map(|p| candidates(p, None, o)).collect();
    let v1 = viterbi(&c1, o);
    // 3. Voice 2: the strongest series left after removing voice 1's.
    let c2: Vec<Vec<Cand>> = peaks.iter().zip(&v1).map(|(p, v)| candidates(p, v.map(|c| c.f), o)).collect();
    let v2 = viterbi(&c2, o);

    // 4. Shared level reference (from voice 1, the louder line).
    let hop_s = hop_ms as f32 / 1000.0;
    let global = v1.iter().chain(&v2).flatten().map(|c| c.level_db).fold(f32::NEG_INFINITY, f32::max);
    let mut reference = Vec::with_capacity(n_frames);
    let mut run = f32::NEG_INFINITY;
    for t in 0..n_frames {
        let lvl = [v1[t], v2[t]].iter().flatten().map(|c| c.level_db).fold(f32::NEG_INFINITY, f32::max);
        run = lvl.max(run - o.release_db_per_s * hop_s);
        reference.push(run.max(global - o.global_window_db));
    }

    let frames_of = |ms: u32| (ms as f32 / hop_ms as f32).round() as usize;
    let post = |v: Vec<Option<Cand>>| -> Vec<Option<(f32, f32)>> {
        // Gate: relative to the reference, and an absolute floor.
        let mut v: Vec<Option<(f32, f32)>> = v
            .iter()
            .zip(&reference)
            .map(|(c, r)| c.filter(|c| c.level_db >= o.floor_dbfs && c.level_db >= r - o.gate_db).map(|c| (c.f, c.level_db - r)))
            .collect();
        drop_short(&mut v, frames_of(o.min_note_ms).max(1));
        bridge_gaps(&mut v, frames_of(o.hold_ms));
        median_pitch(&mut v, o.median_frames);
        fold(&mut v, o);
        v
    };
    let p1 = post(v1);
    let p2 = post(v2);
    let to_pad = |v: Option<(f32, f32)>| v.map(|(f, rel)| (f, pad_gain(f, rel, o)));
    // With no second note the right pad doubles the melody.
    let frames = p1.iter().zip(&p2).map(|(&a, &b)| ToneFrame { left: to_pad(a), right: to_pad(b.or(a)) }).collect();
    Melody { hop_ms, frames }
}

/// Level relative to the reference (dB, <= ~0) -> pad gain dB, with the loudness tilt.
pub fn pad_gain(hz: f32, rel_db: f32, o: &MelodyOptions) -> i8 {
    let span = o.gain_max_db - o.gain_min_db;
    let g = o.gain_max_db + (rel_db.min(0.0) / o.range_db.max(1.0)) * span;
    let g = g.max(o.gain_min_db) + tilt_db(hz, o);
    g.clamp(o.gain_min_db, o.gain_ceiling_db).round() as i8
}

/// Loudness compensation for the pad's response (rolls off above ~1 kHz).
pub fn tilt_db(hz: f32, o: &MelodyOptions) -> f32 {
    if hz <= o.tilt_start_hz {
        0.0
    } else {
        ((hz / o.tilt_start_hz).log2() * o.tilt_db_per_octave).min(o.tilt_max_db)
    }
}

const PI: f32 = std::f32::consts::PI;

#[derive(Debug, Clone, Copy)]
struct Peak {
    f: f32,
    /// Linear amplitude (full-scale sine = 1).
    m: f32,
    /// Whitened amplitude, used for salience.
    a: f32,
}

#[derive(Debug, Clone, Copy)]
struct Cand {
    f: f32,
    sal: f32,
    level_db: f32,
}

/// Mono mix of the selection, low-passed and decimated by an integer factor to >= 16 kHz.
fn mono_decimated(pcm: &Pcm, start_secs: f64, max_secs: Option<f64>) -> (Vec<f32>, u32) {
    let mono = pcm.mono(start_secs, max_secs);
    let d = (pcm.rate / 16000).max(1) as usize;
    if d == 1 {
        return (mono, pcm.rate);
    }
    // Windowed-sinc low-pass at 0.45/d, evaluated only at the kept samples.
    let h = crate::lowpass_kernel(32 * d + 1, 0.45 / d as f32);
    let out = (0..mono.len() / d).map(|i| crate::fir_at(&mono, &h, i * d)).collect();
    (out, pcm.rate / d as u32)
}

/// Local maxima from 80 Hz to `hi`, parabolic interpolation on log magnitude, top 24.
fn pick_peaks(mag: &[f32], prefix: &[f64], bin_hz: f32, wbins: usize, hi: f32, o: &MelodyOptions) -> Vec<Peak> {
    let k_lo = ((80.0 / bin_hz) as usize).max(2);
    let k_hi = ((hi / bin_hz) as usize).min(mag.len() - 2);
    if k_lo >= k_hi {
        return Vec::new();
    }
    let max = mag[k_lo..=k_hi].iter().cloned().fold(0f32, f32::max);
    let floor = (max * 10f32.powf(-50.0 / 20.0)).max(10f32.powf((o.floor_dbfs - 20.0) / 20.0));
    let mut out = Vec::new();
    for k in k_lo..=k_hi {
        let b = mag[k];
        if b < floor || b <= mag[k - 1] || b < mag[k + 1] {
            continue;
        }
        let (la, lb, lc) = (mag[k - 1].max(1e-12).ln(), b.ln(), mag[k + 1].max(1e-12).ln());
        let den = la - 2.0 * lb + lc;
        let delta = if den.abs() > 1e-12 { (0.5 * (la - lc) / den).clamp(-0.5, 0.5) } else { 0.0 };
        let m = (lb - 0.25 * (la - lc) * delta).exp();
        let (s, e) = (k.saturating_sub(wbins), (k + wbins + 1).min(mag.len()));
        let env = ((prefix[e] - prefix[s]) / (e - s) as f64) as f32;
        let a = m / env.max(1e-9).powf(o.whitening);
        out.push(Peak { f: (k as f32 + delta) * bin_hz, m, a });
    }
    out.sort_by(|x, y| y.m.total_cmp(&x.m));
    out.truncate(24);
    out
}

fn near(f: f32, target: f32, tol: f32) -> bool {
    (f / target - 1.0).abs() < tol
}

/// Harmonic-sum score of the series on `f`: (salience, energy, refined f0).
fn series(f: f32, peaks: &[Peak], o: &MelodyOptions) -> (f32, f32, f32) {
    let (mut sal, mut energy, mut fw, mut ww) = (0f32, 0f32, 0f32, 0f32);
    let mut w = 1.0;
    for h in 1..=o.harmonics {
        let target = f * h as f32;
        if let Some(q) = peaks.iter().filter(|q| near(q.f, target, o.tolerance)).max_by(|a, b| a.a.total_cmp(&b.a)) {
            sal += w * q.a;
            energy += q.m * q.m;
            fw += w * q.a * q.f / h as f32;
            ww += w * q.a;
        }
        w *= o.harmonic_decay;
    }
    (sal, energy, if ww > 0.0 { fw / ww } else { f })
}

/// Cancel the harmonic series on `f` (estimate-and-cancel with spectral smoothness): the
/// fundamental is removed; a harmonic peak is removed unless it is clearly stronger than the
/// mean of its neighbouring harmonics, in which case only that expected share is subtracted
/// (another note shares the bin, e.g. a melody note that is the bass's 6th harmonic).
fn remove_series(peaks: &mut Vec<Peak>, f: f32, o: &MelodyOptions) {
    let idx: Vec<Option<usize>> = (1..=o.harmonics)
        .map(|h| {
            let target = f * h as f32;
            (0..peaks.len()).filter(|&i| near(peaks[i].f, target, o.tolerance)).max_by(|&a, &b| peaks[a].m.total_cmp(&peaks[b].m))
        })
        .collect();
    let amp = |h: usize| idx.get(h).copied().flatten().map(|i| peaks[i].m);
    let mut kill = vec![false; peaks.len()];
    let mut scale = vec![1f32; peaks.len()];
    for (h, i) in idx.iter().enumerate() {
        let Some(i) = *i else { continue };
        // Mean of the neighbouring harmonics that were found.
        let expected = match (h.checked_sub(1).and_then(amp), amp(h + 1)) {
            (Some(a), Some(b)) => Some((a + b) / 2.0),
            (a, b) => a.or(b),
        };
        let m = peaks[i].m;
        let Some(expected) = expected.filter(|_| h != 0) else {
            kill[i] = true;
            continue;
        };
        if m > 1.5 * expected {
            scale[i] = scale[i].min((m - expected) / m);
        } else {
            kill[i] = true;
        }
    }
    let mut k = 0;
    peaks.retain_mut(|p| {
        let keep = !kill[k];
        p.m *= scale[k];
        p.a *= scale[k];
        k += 1;
        keep
    });
}

/// Harmonic-sum candidates from the in-band peaks. With `exclude = Some(f1)`, the peaks of
/// f1's harmonic series are removed first and candidates too close to f1 are dropped.
/// Bass is explained away first: while the most salient series (over all peaks down to
/// 80 Hz) has its fundamental below the band, its harmonics are removed so they can't pose
/// as an in-band melody.
fn candidates(peaks: &[Peak], exclude: Option<f32>, o: &MelodyOptions) -> Vec<Cand> {
    let mut usable = peaks.to_vec();
    if let Some(f1) = exclude {
        remove_series(&mut usable, f1, o);
    }
    for _ in 0..3 {
        let best = usable.iter().map(|p| (p.f, series(p.f, &usable, o).0)).max_by(|a, b| a.1.total_cmp(&b.1));
        match best {
            Some((f, _)) if f < o.band_lo_hz => remove_series(&mut usable, f, o),
            _ => break,
        }
    }
    let min_ratio = 2f32.powf(o.second_min_semitones / 12.0);
    let mut cands: Vec<Cand> = Vec::new();
    for p in usable.iter().filter(|p| p.f >= o.band_lo_hz && p.f <= o.band_hi_hz) {
        if let Some(f1) = exclude {
            let r = if p.f > f1 { p.f / f1 } else { f1 / p.f };
            if r < min_ratio {
                continue;
            }
        }
        let (mut sal, energy, f) = series(p.f, &usable, o);
        if usable.iter().any(|q| near(q.f, p.f / 2.0, o.tolerance) && q.a >= 0.5 * p.a) {
            sal *= o.subharmonic_penalty;
        }
        cands.push(Cand { f, sal, level_db: 10.0 * energy.max(1e-12).log10() });
    }
    cands.sort_by(|a, b| b.sal.total_cmp(&a.sal));
    let mut kept: Vec<Cand> = Vec::new();
    for c in cands {
        if kept.len() >= o.max_candidates {
            break;
        }
        if !kept.iter().any(|k| near(c.f, k.f, o.tolerance)) {
            kept.push(c);
        }
    }
    kept
}

fn jump_cost(a: f32, b: f32, o: &MelodyOptions) -> f32 {
    let st = (12.0 * (b / a).log2()).abs();
    let mut c = o.jump_cost_per_octave * st.min(36.0) / 12.0;
    if (st - 12.0).abs() < 0.75 || (st - 24.0).abs() < 0.75 {
        c += o.octave_jump_cost;
    }
    c
}

/// Best path through the candidates (state 0 = silence).
fn viterbi(cands: &[Vec<Cand>], o: &MelodyOptions) -> Vec<Option<Cand>> {
    let n = cands.len();
    let mut cost = vec![0f32];
    let mut back: Vec<Vec<usize>> = Vec::with_capacity(n);
    let mut prev: &[Cand] = &[];
    for c in cands {
        let best = c.iter().map(|x| x.sal).fold(0f32, f32::max).max(1e-12);
        let mut ncost = Vec::with_capacity(c.len() + 1);
        let mut nback = Vec::with_capacity(c.len() + 1);
        for s in 0..=c.len() {
            let obs = if s == 0 {
                if c.is_empty() { 0.0 } else { o.silence_cost }
            } else {
                -(c[s - 1].sal / best).max(1e-3).ln()
            };
            let mut arg = (f32::INFINITY, 0usize);
            for (p, &pc) in cost.iter().enumerate() {
                let tr = match (p == 0, s == 0) {
                    (true, true) => 0.0,
                    (true, false) | (false, true) => o.voicing_cost,
                    (false, false) => jump_cost(prev[p - 1].f, c[s - 1].f, o),
                };
                if pc + tr < arg.0 {
                    arg = (pc + tr, p);
                }
            }
            ncost.push(arg.0 + obs);
            nback.push(arg.1);
        }
        cost = ncost;
        back.push(nback);
        prev = c;
    }
    let mut s = cost.iter().enumerate().min_by(|a, b| a.1.total_cmp(b.1)).map_or(0, |x| x.0);
    let mut out = vec![None; n];
    for t in (0..n).rev() {
        out[t] = if s == 0 { None } else { Some(cands[t][s - 1]) };
        s = back[t][s];
    }
    out
}

/// Voiced runs as (start, end) index pairs.
fn runs(v: &[Option<(f32, f32)>]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < v.len() {
        if v[i].is_some() {
            let s = i;
            while i < v.len() && v[i].is_some() {
                i += 1;
            }
            out.push((s, i));
        } else {
            i += 1;
        }
    }
    out
}

fn drop_short(v: &mut [Option<(f32, f32)>], min: usize) {
    for (s, e) in runs(v) {
        if e - s < min {
            v[s..e].fill(None);
        }
    }
}

/// Fill gaps of at most `max` frames between voiced frames by holding the previous note,
/// fading 3 dB per frame (holds a note through brief analysis dips).
fn bridge_gaps(v: &mut [Option<(f32, f32)>], max: usize) {
    if max == 0 {
        return;
    }
    let r = runs(v);
    for w in r.windows(2) {
        let (gap_s, gap_e) = (w[0].1, w[1].0);
        if gap_e - gap_s > max {
            continue;
        }
        let (f, lvl) = v[gap_s - 1].unwrap();
        for (k, slot) in v[gap_s..gap_e].iter_mut().enumerate() {
            *slot = Some((f, lvl - 3.0 * (k + 1) as f32));
        }
    }
}

/// Median of log pitch over `len` frames within each voiced run.
fn median_pitch(v: &mut [Option<(f32, f32)>], len: usize) {
    let half = len.max(1) / 2;
    if half == 0 {
        return;
    }
    let (mut src, mut w) = (Vec::new(), Vec::new());
    for (s, e) in runs(v) {
        src.clear();
        src.extend(v[s..e].iter().map(|x| x.unwrap().0));
        for i in 0..src.len() {
            let a = i.saturating_sub(half);
            let b = (i + half + 1).min(src.len());
            w.clear();
            w.extend_from_slice(&src[a..b]);
            w.sort_by(f32::total_cmp);
            let lvl = v[s + i].unwrap().1;
            v[s + i] = Some((w[w.len() / 2], lvl));
        }
    }
}

/// Octave-fold into [fold_lo, fold_hi]; keep the previous frame's shift while it still lands
/// within ~1 semitone of the range, so a line hovering at the edge doesn't flip octaves.
fn fold(v: &mut [Option<(f32, f32)>], o: &MelodyOptions) {
    let (lo, hi) = (o.fold_lo_hz, o.fold_hi_hz.max(o.fold_lo_hz * 2.0));
    let slack = 1.06;
    let mut shift: Option<i32> = None;
    for slot in v.iter_mut() {
        let Some((f, lvl)) = *slot else {
            shift = None;
            continue;
        };
        let fits = |k: i32| {
            let g = f * 2f32.powi(k);
            g >= lo / slack && g <= hi * slack
        };
        let k = match shift {
            Some(k) if fits(k) => k,
            _ => {
                let mut k = 0;
                while f * 2f32.powi(k) < lo && k < 8 {
                    k += 1;
                }
                while f * 2f32.powi(k) > hi && k > -8 {
                    k -= 1;
                }
                k
            }
        };
        shift = Some(k);
        *slot = Some((f * 2f32.powi(k), lvl));
    }
}

/// Iterative radix-2 complex FFT.
struct Fft {
    n: usize,
    rev: Vec<usize>,
    tw: Vec<(f32, f32)>,
}

impl Fft {
    fn new(n: usize) -> Self {
        assert!(n.is_power_of_two());
        let bits = n.trailing_zeros();
        let rev = (0..n).map(|i| if bits == 0 { 0 } else { i.reverse_bits() >> (usize::BITS - bits) }).collect();
        let tw = (0..n / 2).map(|k| {
            let a = -2.0 * std::f64::consts::PI * k as f64 / n as f64;
            (a.cos() as f32, a.sin() as f32)
        });
        Self { n, rev, tw: tw.collect() }
    }

    fn run(&self, re: &mut [f32], im: &mut [f32]) {
        let n = self.n;
        for i in 0..n {
            let j = self.rev[i];
            if j > i {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let mut len = 2;
        while len <= n {
            let step = n / len;
            for s in (0..n).step_by(len) {
                for k in 0..len / 2 {
                    let (wr, wi) = self.tw[k * step];
                    let (a, b) = (s + k, s + k + len / 2);
                    let (xr, xi) = (re[b] * wr - im[b] * wi, re[b] * wi + im[b] * wr);
                    re[b] = re[a] - xr;
                    im[b] = im[a] - xi;
                    re[a] += xr;
                    im[a] += xi;
                }
            }
            len *= 2;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: u32 = 22050;

    /// Notes as (freq, secs); freq 0 = silence. `harmonics` 1 = sine, else sawtooth-like 1/h.
    fn synth(notes: &[(f32, f32)], harmonics: usize, amp: f32) -> Vec<f32> {
        let mut out = Vec::new();
        let mut phase = 0f64;
        for &(f, secs) in notes {
            let n = (secs * SR as f32) as usize;
            for _ in 0..n {
                let mut s = 0f64;
                if f > 0.0 {
                    for h in 1..=harmonics {
                        if f as f64 * h as f64 >= SR as f64 / 2.0 {
                            break;
                        }
                        s += (phase * h as f64).sin() / h as f64;
                    }
                    phase += 2.0 * std::f64::consts::PI * f as f64 / SR as f64;
                }
                out.push(s as f32 * amp);
            }
        }
        out
    }

    fn pcm(samples: Vec<f32>) -> Pcm {
        Pcm { samples, channels: 1, rate: SR }
    }

    /// Frames well inside each note (skip 80 ms at each edge).
    fn inner(m: &Melody, notes: &[(f32, f32)]) -> Vec<(f32, Vec<ToneFrame>)> {
        let mut t = 0.0;
        let mut out = Vec::new();
        for &(f, secs) in notes {
            let a = ((t + 0.08) * 1000.0 / m.hop_ms as f32) as usize;
            let b = ((t + secs - 0.08) * 1000.0 / m.hop_ms as f32) as usize;
            out.push((f, m.frames[a..b.min(m.frames.len())].to_vec()));
            t += secs;
        }
        out
    }

    fn close(a: f32, b: f32) -> bool {
        (a / b - 1.0).abs() < 0.01
    }

    #[test]
    fn sine_melody_is_tracked_and_gated() {
        let notes = [(440.0, 0.4), (523.25, 0.4), (0.0, 0.3), (659.26, 0.4), (392.0, 0.4)];
        for hop in [10, 20] {
            let m = analyze(&pcm(synth(&notes, 1, 0.5)), 0.0, None, &MelodyOptions::with_hop(hop));
            assert!((m.duration_secs() - 1.9).abs() < 0.03);
            for (f, frames) in inner(&m, &notes) {
                for fr in frames {
                    match fr.left {
                        None => assert_eq!(f, 0.0, "hop {hop}: silent inside {f} Hz"),
                        Some((hz, g)) => {
                            assert!(f > 0.0, "hop {hop}: tone {hz} in a rest");
                            assert!(close(hz, f), "hop {hop}: {hz} for {f}");
                            assert!((-30..=6).contains(&g));
                        }
                    }
                    if f == 0.0 {
                        assert!(fr.right.is_none());
                    }
                }
            }
        }
    }

    #[test]
    fn sawtooth_melody_tracks_the_fundamental() {
        let notes = [(261.63, 0.4), (329.63, 0.4), (392.0, 0.4), (246.94, 0.4), (440.0, 0.4)];
        let m = analyze(&pcm(synth(&notes, 30, 0.3)), 0.0, None, &MelodyOptions::default());
        for (f, frames) in inner(&m, &notes) {
            for fr in frames {
                let (hz, _) = fr.left.expect("voiced");
                assert!(close(hz, f), "tracked {hz} for fundamental {f}");
            }
        }
    }

    #[test]
    fn lead_wins_over_louder_bass() {
        let notes = [(523.25, 0.4), (659.26, 0.4), (587.33, 0.4), (783.99, 0.4)];
        let lead = synth(&notes, 6, 0.2);
        let bass = synth(&[(110.0, 0.8), (98.0, 0.8)], 20, 0.4);
        let x: Vec<f32> = lead.iter().zip(&bass).map(|(p, q)| p + q).collect();
        let m = analyze(&pcm(x), 0.0, None, &MelodyOptions::default());
        let mut hits = 0;
        let mut total = 0;
        for (f, frames) in inner(&m, &notes) {
            for fr in frames {
                total += 1;
                hits += fr.left.is_some_and(|(hz, _)| close(hz, f)) as usize;
            }
        }
        assert!(hits * 10 >= total * 9, "lead tracked in {hits}/{total} frames");
    }

    #[test]
    fn chord_gives_two_voices() {
        let a = synth(&[(440.0, 1.0)], 1, 0.5);
        let b = synth(&[(659.26, 1.0)], 1, 0.3);
        let x: Vec<f32> = a.iter().zip(&b).map(|(p, q)| p + q).collect();
        let m = analyze(&pcm(x), 0.0, None, &MelodyOptions::default());
        for fr in &m.frames[10..90] {
            let (l, lg) = fr.left.unwrap();
            let (r, rg) = fr.right.unwrap();
            assert!(close(l, 440.0), "left {l}");
            assert!(close(r, 659.26), "right {r}");
            assert!(rg < lg + 2, "weaker note should not be much louder ({lg} vs {rg})");
        }
    }

    #[test]
    fn folding_and_tilt() {
        let o = MelodyOptions::default();
        let mut v: Vec<Option<(f32, f32)>> = [100.0, 1500.0, 1650.0, 1700.0, 3000.0].iter().map(|&f| Some((f, 0.0))).collect();
        fold(&mut v, &o);
        let f: Vec<f32> = v.iter().map(|x| x.unwrap().0).collect();
        // 1650 stays (hysteresis), 1700 is past the slack and drops an octave, then 3000 keeps that shift.
        assert_eq!(f, vec![400.0, 1500.0, 1650.0, 850.0, 1500.0]);
        assert_eq!(tilt_db(280.0, &o), 0.0);
        assert!((tilt_db(1200.0, &o) - 4.0).abs() < 1e-4);
        assert_eq!(tilt_db(20000.0, &o), 6.0);
        assert_eq!(pad_gain(300.0, 0.0, &o), 3);
        assert_eq!(pad_gain(300.0, -60.0, &o), -30);
        assert_eq!(pad_gain(4000.0, 0.0, &o), 6);
    }

    #[test]
    fn fft_matches_dft() {
        let n = 16;
        let x: Vec<f32> = (0..n).map(|i| ((i * 7 % 5) as f32) - 2.0).collect();
        let (mut re, mut im) = (x.clone(), vec![0.0; n]);
        Fft::new(n).run(&mut re, &mut im);
        for k in 0..n {
            let (mut r, mut i) = (0f32, 0f32);
            for (t, v) in x.iter().enumerate() {
                let a = -2.0 * PI * (k * t) as f32 / n as f32;
                r += v * a.cos();
                i += v * a.sin();
            }
            assert!((r - re[k]).abs() < 1e-3 && (i - im[k]).abs() < 1e-3);
        }
    }

    #[test]
    #[ignore = "timing only: cargo test -p haptic-audio --release -- --ignored --nocapture"]
    fn melody_speed_10min() {
        let n = 44100usize * 600;
        let samples: Vec<f32> = (0..n * 2).map(|i| (i as f32 * 0.0137).sin() * 0.5).collect();
        let t = std::time::Instant::now();
        let m = analyze(&Pcm { samples, channels: 2, rate: 44100 }, 0.0, None, &MelodyOptions::default());
        eprintln!("10 min stereo melody, {} frames: {:?}", m.frames.len(), t.elapsed());
    }
}
