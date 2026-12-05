//! Saved sound snippets: a section of a haptic-audio clip (up to 30 s) kept with its settings
//! (motors, sound chain, bass cut, strength), so it can be played again without the original
//! file, from the Haptic audio tab, a button binding or a radial menu choice (`Sound:<id>`).
//!
//! Owns `<config dir>/snippets/index.json` (names and settings) and one
//! `<config dir>/snippets/<id>.wav` per snippet: the source audio, downmixed to at most two
//! channels and resampled to 16 kHz, as 16-bit PCM. The motor stream is prepared at play time
//! (the clarity chain wants the transport's rate), and kept in memory per stream mode, so the
//! next press of the same button starts at once.
//!
//! Playing goes through the grip player in `audio.rs` (a new clip stops the one playing) and
//! ends with a `snippet-done` event; every change to the list sends `snippets-changed`.
//! [`play_output`] is the one entry point for `Sound:` and `Jingle:` outputs.

use super::audio::{self, AudioState};
use crate::names::{MAX_NAME, clean_name};
use crate::store::JsonStore;
use anyhow::{Context, Result, bail};
use haptic_audio::{HapticClip, Pcm, PrepareOptions};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};
use triton_hid::haptics::StreamMode;

/// Longest snippet, in seconds.
pub const MAX_SECS: f64 = 30.0;
/// Sample rate snippets are stored at (twice the fastest motor rate).
pub const RATE: u32 = 16_000;

crate::store::with_defaults! {
/// The Haptic audio settings a snippet was saved with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SnippetSettings {
    /// "left" | "right" | "both" | "stereo"
    pub routing: String = "both".into(),
    /// "clarity" | "legacy"
    pub chain: String = "clarity".into(),
    /// High-pass cutoff in Hz (0 = off).
    pub bass_cut: f32 = 300.0,
    /// Strength, 1.0 = 100 %.
    pub gain: f32 = 1.0,
}
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snippet {
    pub id: String,
    pub name: String,
    pub duration_secs: f64,
    pub channels: u16,
    #[serde(default)]
    pub settings: SnippetSettings,
    /// Name of the file it was cut from.
    #[serde(default)]
    pub source: String,
    /// Seconds since 1970 when it was saved.
    #[serde(default)]
    pub created: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Index {
    #[serde(default)]
    pub snippets: Vec<Snippet>,
}

type Prepared = Vec<(StreamMode, Arc<HapticClip>)>;

pub struct Snippets {
    dir: PathBuf,
    index: JsonStore<Index>,
    /// Prepared motor streams per snippet id, one per stream mode used so far.
    cache: Mutex<HashMap<String, Prepared>>,
}

pub fn setup(app: &AppHandle) -> Result<()> {
    app.manage(Snippets::at(app.path().app_config_dir()?.join("snippets")));
    Ok(())
}

impl Snippets {
    pub fn at(dir: PathBuf) -> Self {
        let index = JsonStore::at(dir.join("index.json"));
        Self { dir, index, cache: Mutex::new(HashMap::new()) }
    }

    pub fn list(&self) -> Vec<Snippet> {
        self.index.get().snippets
    }

    pub fn get(&self, id: &str) -> Option<Snippet> {
        self.index.with(|i| i.snippets.iter().find(|s| s.id == id).cloned())
    }

    fn wav_path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.wav"))
    }

    /// Stores `pcm` (already at [`RATE`], ≤ 2 channels, see [`to_snippet_pcm`]).
    pub fn save(&self, name: &str, settings: SnippetSettings, source: &str, pcm: &Pcm) -> Result<Snippet> {
        if pcm.rate != RATE || !(1..=2).contains(&pcm.channels) {
            bail!("snippet audio must be 1 or 2 channels at {RATE} Hz");
        }
        std::fs::create_dir_all(&self.dir)?;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        let mut n = now.as_millis() as u64;
        let id = loop {
            let id = format!("s{n:x}");
            if self.get(&id).is_none() && !self.wav_path(&id).exists() {
                break id;
            }
            n += 1;
        };
        let count = self.index.with(|i| i.snippets.len());
        let snippet = Snippet {
            id: id.clone(),
            name: clean_name(name, MAX_NAME, true).unwrap_or_else(|| format!("Snippet {}", count + 1)),
            duration_secs: pcm.duration_secs(),
            channels: pcm.channels as u16,
            settings,
            source: source.chars().take(200).collect(),
            created: now.as_secs(),
        };
        write_wav(&self.wav_path(&id), pcm)?;
        self.index.update(|i| i.snippets.push(snippet.clone()));
        Ok(snippet)
    }

    pub fn rename(&self, id: &str, name: &str) -> Result<()> {
        let name = clean_name(name, MAX_NAME, true).context("type a name")?;
        self.index.update(|i| match i.snippets.iter_mut().find(|s| s.id == id) {
            Some(s) => {
                s.name = name;
                Ok(())
            }
            None => bail!("that snippet no longer exists"),
        })
    }

    pub fn delete(&self, id: &str) {
        self.index.update(|i| i.snippets.retain(|s| s.id != id));
        self.cache.lock().unwrap().remove(id);
        if crate::features::actions::valid_sound_id(id) {
            let _ = std::fs::remove_file(self.wav_path(id));
        }
    }

    /// The motor stream for `mode`, from the cache or prepared now with the snippet's saved settings.
    fn prepared(&self, s: &Snippet, mode: StreamMode) -> Result<Arc<HapticClip>> {
        if let Some(c) = self.cache.lock().unwrap().get(&s.id).and_then(|v| v.iter().find(|(m, _)| *m == mode)) {
            return Ok(c.1.clone());
        }
        let pcm = read_wav(&self.wav_path(&s.id))?;
        let (routing, _) = audio::routing_of(&s.settings.routing);
        let (bass, kind) = audio::chain_of(Some(&s.settings.chain), Some(s.settings.bass_cut), mode.rate);
        let opts = PrepareOptions {
            rate: mode.rate,
            encoding: audio::encoding_of(mode),
            bass_cut_hz: bass,
            routing,
            gain: s.settings.gain.clamp(0.1, 4.0),
            start_secs: 0.0,
            max_secs: None,
        };
        let clip = Arc::new(haptic_audio::prepare_with(&pcm, &opts, &kind)?);
        let mut cache = self.cache.lock().unwrap();
        // Still saved? (It may have been deleted while preparing.)
        if self.get(&s.id).is_some() {
            cache.entry(s.id.clone()).or_default().push((mode, clip.clone()));
        }
        Ok(clip)
    }
}

/// Cuts `start..end` (seconds; `None` = to the end) out of `pcm`, downmixes it to at most
/// two channels and resamples it to [`RATE`]. Refuses anything longer than [`MAX_SECS`].
pub fn to_snippet_pcm(pcm: &Pcm, start: f64, end: Option<f64>) -> Result<Pcm> {
    let ch = pcm.channels.max(1);
    let frames = pcm.frames();
    let at = |t: f64| ((t.max(0.0) * pcm.rate as f64).round() as usize).min(frames);
    let (first, last) = (at(start), end.map_or(frames, at));
    if last <= first {
        bail!("the selection is empty");
    }
    let secs = (last - first) as f64 / pcm.rate as f64;
    if secs > MAX_SECS + 0.05 {
        bail!("A snippet can be up to {MAX_SECS:.0} seconds; this is {secs:.1} s. Drag across the waveform to select a shorter part.");
    }
    // Two channels or fewer are kept; more are folded into left (even) and right (odd).
    let out_ch = ch.min(2);
    let chans: Vec<Vec<f32>> = (0..out_ch)
        .map(|c| {
            let src: Vec<usize> = (0..ch).filter(|i| ch <= 2 && *i == c || ch > 2 && i % 2 == c).collect();
            let x: Vec<f32> = (first..last)
                .map(|f| src.iter().map(|&i| pcm.samples[f * ch + i]).sum::<f32>() / src.len() as f32)
                .collect();
            haptic_audio::resample(&x, pcm.rate, RATE)
        })
        .collect();
    let n = chans.iter().map(Vec::len).min().unwrap_or(0);
    let mut samples = Vec::with_capacity(n * out_ch);
    for f in 0..n {
        for c in &chans {
            samples.push(c[f]);
        }
    }
    Ok(Pcm { samples, channels: out_ch, rate: RATE })
}

/// Writes 16-bit PCM WAV.
pub fn write_wav(path: &Path, pcm: &Pcm) -> Result<()> {
    let ch = pcm.channels as u16;
    let data_len = (pcm.samples.len() * 2) as u32;
    let mut b = Vec::with_capacity(44 + data_len as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&ch.to_le_bytes());
    b.extend_from_slice(&pcm.rate.to_le_bytes());
    b.extend_from_slice(&(pcm.rate * ch as u32 * 2).to_le_bytes());
    b.extend_from_slice(&(ch * 2).to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    for s in &pcm.samples {
        b.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
    }
    std::fs::write(path, b).with_context(|| format!("writing {}", path.display()))
}

/// Reads a 16-bit PCM WAV written by [`write_wav`].
pub fn read_wav(path: &Path) -> Result<Pcm> {
    let b = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    if b.len() < 12 || &b[..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        bail!("not a WAV file");
    }
    let u16_at = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
    let u32_at = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    let (mut fmt, mut data) = (None, None);
    let mut i = 12;
    while i + 8 <= b.len() {
        let len = u32_at(i + 4) as usize;
        let body = i + 8..(i + 8 + len).min(b.len());
        match &b[i..i + 4] {
            b"fmt " if len >= 16 => fmt = Some((u16_at(i + 8), u16_at(i + 10), u32_at(i + 12), u16_at(i + 22))),
            b"data" => data = Some(body),
            _ => {}
        }
        i += 8 + len + (len & 1);
    }
    let (Some((1, channels, rate, 16)), Some(data)) = (fmt, data) else {
        bail!("only 16-bit PCM WAV is supported");
    };
    if channels == 0 || rate == 0 {
        bail!("broken WAV header");
    }
    let samples = b[data].as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c) as f32 / 32767.0).collect();
    Ok(Pcm { samples, channels: channels as usize, rate })
}

// ---------------------------------------------------------------- playing

#[derive(Clone, Serialize)]
struct SnippetDone {
    id: String,
    ok: bool,
    message: String,
}

/// Plays a saved snippet on the grip motors with its saved settings, in the background.
/// Stops whatever the grips are playing first (retrigger), so it's safe to call on every
/// button press; returns at once. Errors only for an unknown snippet or no controller; the
/// outcome of playing is sent as a `snippet-done` event.
pub fn play_snippet(app: &AppHandle, id: &str) -> Result<(), String> {
    let snips = app.state::<Snippets>();
    let meta = snips.get(id).ok_or("That sound was deleted.")?;
    let (path, transport) = crate::hid_shared::active(app)?;
    let (_, grips) = audio::routing_of(&meta.settings.routing);
    let mode = StreamMode::auto(transport, grips);
    let stop = app.state::<AudioState>().player.preempt();
    let app = app.clone();
    std::thread::spawn(move || {
        let result = (|| -> Result<bool> {
            // Prepare (or take from the cache) while the previous clip winds down.
            let clip = app.state::<Snippets>().prepared(&meta, mode)?;
            let audio = app.state::<AudioState>();
            let Some(_playing) = audio.player.begin(&stop) else {
                return Ok(false);
            };
            let dev = crate::hid_shared::open(&path)?;
            super::raw_io::labeled("sound snippet", || {
                triton_hid::haptics::play_clip(&dev, mode, clip.left.as_deref(), clip.right.as_deref(), &stop, |_| {})
            })?;
            Ok(true)
        })();
        let (ok, message) = match result {
            Ok(true) => (true, "Played.".to_string()),
            Ok(false) => (true, "Stopped.".to_string()),
            Err(e) => (false, format!("{e:#}")),
        };
        if !ok {
            eprintln!("snippets: playing {} failed: {message}", meta.id);
        }
        let _ = app.emit("snippet-done", SnippetDone { id: meta.id, ok, message });
    });
    Ok(())
}

/// Plays a `Sound:<snippet id>` or `Jingle:<id>` binding output (a button press or a radial
/// menu choice). Returns at once; anything else is ignored.
pub fn play_output(app: &AppHandle, output: &str) -> Result<(), String> {
    match output.split_once(':') {
        Some(("Sound", id)) => play_snippet(app, id),
        Some(("Jingle", id)) => super::jingles::play_jingle_by_id(app, id),
        _ => Ok(()),
    }
}

// ---------------------------------------------------------------- commands

/// Sends the list as `snippets-changed` and returns it.
fn changed(app: &AppHandle) -> Vec<Snippet> {
    let list = app.state::<Snippets>().list();
    let _ = app.emit("snippets-changed", &list);
    list
}

#[tauri::command]
pub fn list_snippets(state: State<'_, Snippets>) -> Vec<Snippet> {
    state.list()
}

/// Saves `start_secs..end_secs` (or the whole clip) of the loaded file as a snippet.
#[tauri::command]
pub async fn save_snippet(
    app: AppHandle,
    name: String,
    start_secs: f64,
    end_secs: Option<f64>,
    settings: SnippetSettings,
    source: Option<String>,
) -> Result<Snippet, String> {
    let pcm = app.state::<AudioState>().loaded().ok_or("Load an audio file first.")?;
    let app2 = app.clone();
    let saved = tauri::async_runtime::spawn_blocking(move || -> Result<Snippet> {
        let cut = to_snippet_pcm(&pcm, start_secs, end_secs)?;
        let s = app2.state::<Snippets>().save(&name, settings, source.as_deref().unwrap_or(""), &cut)?;
        // Warm the cache for the controller that's connected now, so the first press is quick.
        if let Ok((_, transport)) = crate::hid_shared::active(&app2) {
            let mode = StreamMode::auto(transport, audio::routing_of(&s.settings.routing).1);
            let _ = app2.state::<Snippets>().prepared(&s, mode);
        }
        Ok(s)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| format!("{e:#}"))?;
    changed(&app);
    Ok(saved)
}

#[tauri::command]
pub fn rename_snippet(app: AppHandle, id: String, name: String) -> Result<Vec<Snippet>, String> {
    app.state::<Snippets>().rename(&id, &name).map_err(|e| format!("{e:#}"))?;
    Ok(changed(&app))
}

#[tauri::command]
pub fn delete_snippet(app: AppHandle, id: String) -> Vec<Snippet> {
    app.state::<Snippets>().delete(&id);
    changed(&app)
}

/// The Snippets list's play button.
#[tauri::command]
pub fn snippet_play(app: AppHandle, id: String) -> Result<(), String> {
    play_snippet(&app, &id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use triton_hid::device::Transport;
    use triton_hid::haptics::Grips;

    fn tone(secs: f64, rate: u32, channels: usize) -> Pcm {
        let n = (secs * rate as f64) as usize;
        let samples = (0..n)
            .flat_map(|i| (0..channels).map(move |c| ((i as f32 * 0.05).sin() * 0.5) * if c % 2 == 0 { 1.0 } else { -1.0 }))
            .collect();
        Pcm { samples, channels, rate }
    }

    #[test]
    fn cut_downmix_resample_and_limit() {
        let p = to_snippet_pcm(&tone(3.0, 48_000, 2), 1.0, Some(2.5)).unwrap();
        assert_eq!((p.rate, p.channels), (RATE, 2));
        assert!((p.duration_secs() - 1.5).abs() < 0.01, "{}", p.duration_secs());
        let p = to_snippet_pcm(&tone(1.0, 44_100, 6), 0.0, None).unwrap();
        assert_eq!(p.channels, 2, "5.1 folds to stereo");
        let p = to_snippet_pcm(&tone(1.0, 8_000, 1), 0.0, None).unwrap();
        assert_eq!((p.rate, p.channels), (RATE, 1));
        assert!(to_snippet_pcm(&tone(31.0, 8_000, 1), 0.0, None).is_err(), "over 30 s");
        assert!(to_snippet_pcm(&tone(31.0, 8_000, 1), 1.0, Some(31.0)).is_ok(), "exactly 30 s");
        assert!(to_snippet_pcm(&tone(1.0, 8_000, 1), 0.5, Some(0.5)).is_err(), "empty");
    }

    #[test]
    fn save_load_rename_delete_round_trip() {
        let dir = crate::store::test_dir("snippets-rt").join("snippets"); // made by the first save
        let s = Snippets::at(dir.clone());
        let pcm = to_snippet_pcm(&tone(2.0, 44_100, 2), 0.0, Some(1.0)).unwrap();
        let settings = SnippetSettings { routing: "stereo".into(), chain: "legacy".into(), bass_cut: 200.0, gain: 1.5 };
        let a = s.save("  Boom!  ", settings.clone(), "boom.mp3", &pcm).unwrap();
        let b = s.save("", SnippetSettings::default(), "", &pcm).unwrap();
        assert_ne!(a.id, b.id);
        assert!(crate::features::actions::valid_sound_id(&a.id));
        assert_eq!((a.name.as_str(), b.name.as_str()), ("Boom!", "Snippet 2"));

        // A fresh store reads the same index and audio back.
        let s2 = Snippets::at(dir.clone());
        assert_eq!(s2.list(), vec![a.clone(), b.clone()]);
        assert_eq!(s2.get(&a.id).unwrap().settings, settings);
        let back = read_wav(&s2.wav_path(&a.id)).unwrap();
        assert_eq!((back.rate, back.channels, back.samples.len()), (RATE, 2, pcm.samples.len()));
        let err = back.samples.iter().zip(&pcm.samples).map(|(x, y)| (x - y).abs()).fold(0f32, f32::max);
        assert!(err < 1.0 / 16000.0, "16-bit round trip error {err}");

        // Prepared for the motors with its settings, for each transport.
        for t in [Transport::Wired, Transport::Puck { slot: 1 }] {
            let mode = StreamMode::auto(t, Grips::Both);
            let clip = s2.prepared(&a, mode).unwrap();
            assert!(clip.left.is_some() && clip.right.is_some());
            assert!((clip.duration_secs() - 1.0).abs() < 0.02);
            assert!(Arc::ptr_eq(&clip, &s2.prepared(&a, mode).unwrap()), "cached");
        }

        s2.rename(&a.id, "Kick").unwrap();
        assert!(s2.rename(&a.id, "   ").is_err());
        assert!(s2.rename("nope", "x").is_err());
        s2.delete(&a.id);
        assert!(!dir.join(format!("{}.wav", a.id)).exists());
        let s3 = Snippets::at(dir.clone());
        assert_eq!(s3.list(), vec![b]);
        assert!(s3.get(&a.id).is_none());
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }
}
