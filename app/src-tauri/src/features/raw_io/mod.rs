//! Raw I/O: a creator-only diagnostics page that shows every raw byte between Studio, the real
//! controller and games (research notes: `docs/research/RAW_IO_DIAGNOSTICS.md` in the research
//! folder).
//!
//! Four streams plus one readback, all in one ring (capture.rs):
//! - controller to Studio: every HID input report the reader reads (`reader.rs`), feature
//!   replies and the haptic stream's feedback reads (`triton_hid::tap`);
//! - Studio to controller: every output report and feature report, each labelled with what
//!   sent it ([`write`], [`labeled`]);
//! - Studio to game and game to Studio: the virtual pad's raw reports (`scpad_client`'s tap);
//! - XInput readback (Windows, Xbox mode): `XInputGetState` as games call it ([`xinput`]).
//!
//! Hidden unless unlocked: a file named `developer` in the app's config folder, or the
//! environment variable `SCS_DEVELOPER=1`. Locked, nothing is set up (no thread, no hook), the
//! commands refuse and the page doesn't exist. Capture is off until started; off, each hook is
//! one atomic load.

mod capture;
mod decode;
mod xinput;

pub use capture::{controller_in, labeled, on, tap_sender, write};

use capture::{Dir, Entry, Kind};
use serde::Serialize;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

/// The unlock file's name, in the app's config folder (any content).
pub const UNLOCK_FILE: &str = "developer";
/// The unlock environment variable (value `1`).
pub const UNLOCK_ENV: &str = "SCS_DEVELOPER";

/// UI refresh period (~30 Hz).
const EMIT_EVERY: Duration = Duration::from_millis(33);
/// Rows per UI update at most; the rest are counted as skipped (they stay in the ring and in a
/// saved capture).
const MAX_ROWS: usize = 400;
/// Rates are measured over windows of this length.
const RATE_WINDOW: Duration = Duration::from_millis(1000);

/// Whether the developer tools are unlocked: `env` is `SCS_DEVELOPER`'s value.
pub fn unlocked(config_dir: &Path, env: Option<&OsStr>) -> bool {
    env.is_some_and(|v| v == "1") || config_dir.join(UNLOCK_FILE).is_file()
}

/// Exists only while unlocked.
pub struct RawIo {
    /// The page is open: send updates.
    active: AtomicBool,
    /// The page (re)opened: send the newest rows again from scratch.
    resync: AtomicBool,
    /// The XInput poller runs.
    polling: AtomicBool,
    captures: PathBuf,
}

const LOCKED: &str = "Developer tools are not turned on.";

fn gate(app: &AppHandle) -> Result<tauri::State<'_, RawIo>, String> {
    app.try_state::<RawIo>().ok_or_else(|| LOCKED.to_string())
}

pub fn setup(app: &AppHandle) -> anyhow::Result<()> {
    let dir = app.path().app_config_dir()?;
    if !unlocked(&dir, std::env::var_os(UNLOCK_ENV).as_deref()) {
        return Ok(());
    }
    triton_hid::tap::install(capture::triton_hook);
    app.manage(RawIo {
        active: AtomicBool::new(false),
        resync: AtomicBool::new(true),
        polling: AtomicBool::new(false),
        captures: dir.join("captures"),
    });
    let app = app.clone();
    std::thread::Builder::new().name("raw-io".into()).spawn(move || emit_loop(&app))?;
    Ok(())
}

// ---------- what the UI gets ----------

#[derive(Serialize, Clone)]
pub struct Row {
    seq: u64,
    t_us: u64,
    dir: Dir,
    kind: Kind,
    source: String,
    len: usize,
    hex: String,
    decoded: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    err: Option<String>,
}

impl From<&Entry> for Row {
    fn from(e: &Entry) -> Self {
        Row {
            seq: e.seq,
            t_us: e.t_us,
            dir: e.dir,
            kind: e.kind,
            source: e.source.to_string(),
            len: e.bytes.len(),
            hex: decode::hex(&e.bytes),
            decoded: decode::decode(e),
            err: e.err.clone(),
        }
    }
}

#[derive(Serialize, Clone)]
pub struct Batch {
    capturing: bool,
    /// The virtual pad is the Xbox one (the XInput readback runs while capturing).
    xbox: bool,
    /// New rows since the last update, oldest first.
    rows: Vec<Row>,
    /// New entries not sent as rows (more than fit in one update, or already overwritten).
    skipped: u64,
    /// Entries in the ring now.
    held: usize,
    /// Entries per second per stream, over the last second.
    rates: Vec<(Dir, f32)>,
    /// The latest entry of each (stream, kind, source, report).
    latest: Vec<Row>,
}

fn xbox(app: &AppHandle) -> bool {
    app.try_state::<super::pad::PadXInput>().is_some_and(|x| x.0.load(Ordering::Relaxed))
}

fn emit_loop(app: &AppHandle) {
    let rio = app.state::<RawIo>();
    let mut seen: Option<u64> = None;
    let mut window: Option<(Instant, [u64; 5])> = None;
    let mut rates = vec![];
    loop {
        if !rio.active.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        }
        if rio.resync.swap(false, Ordering::Relaxed) {
            seen = None;
        }
        let (entries, skipped, held, counts, latest) = capture::with_ring(|r| {
            let (e, s) = r.since(seen, MAX_ROWS);
            (e, s, r.len(), r.counts(), r.latest().cloned().collect::<Vec<_>>())
        });
        if let Some(last) = entries.last() {
            seen = Some(last.seq);
        } else if skipped > 0 {
            seen = Some(capture::with_ring(|r| r.next_seq()).saturating_sub(1));
        }
        let now = Instant::now();
        match window {
            Some((t, before)) if now - t >= RATE_WINDOW => {
                let secs = (now - t).as_secs_f32();
                rates = Dir::ALL.iter().map(|d| (*d, (counts[d.index()] - before[d.index()]) as f32 / secs)).collect();
                window = Some((now, counts));
            }
            None => window = Some((now, counts)),
            _ => {}
        }
        let batch = Batch {
            capturing: capture::on(),
            xbox: xbox(app),
            rows: entries.iter().map(Row::from).collect(),
            skipped,
            held,
            rates: if capture::on() { rates.clone() } else { vec![] },
            latest: latest.iter().map(Row::from).collect(),
        };
        let _ = app.emit("raw-io", batch);
        std::thread::sleep(EMIT_EVERY);
    }
}

// ---------- commands ----------

/// Whether the page should exist. The only command that answers while locked.
#[tauri::command]
pub fn raw_io_unlocked(app: AppHandle) -> bool {
    app.try_state::<RawIo>().is_some()
}

/// The page calls this with `true` when shown and `false` when hidden.
#[tauri::command]
pub fn raw_io_set_active(app: AppHandle, active: bool) -> Result<(), String> {
    let rio = gate(&app)?;
    if active && !rio.active.load(Ordering::Relaxed) {
        rio.resync.store(true, Ordering::Relaxed);
    }
    rio.active.store(active, Ordering::Relaxed);
    Ok(())
}

/// Starts or stops capturing. Returns whether it is on.
#[tauri::command]
pub fn raw_io_set_capture(app: AppHandle, on: bool) -> Result<bool, String> {
    let rio = gate(&app)?;
    capture::set_on(on);
    if on && !rio.polling.swap(true, Ordering::Relaxed) {
        let a = app.clone();
        let spawned = std::thread::Builder::new().name("raw-io-xinput".into()).spawn(move || {
            xinput::run(capture::on, || xbox(&a));
            a.state::<RawIo>().polling.store(false, Ordering::Relaxed);
        });
        if spawned.is_err() {
            rio.polling.store(false, Ordering::Relaxed);
        }
    }
    Ok(capture::on())
}

/// Empties the ring.
#[tauri::command]
pub fn raw_io_clear(app: AppHandle) -> Result<(), String> {
    let rio = gate(&app)?;
    capture::with_ring(|r| r.clear());
    rio.resync.store(true, Ordering::Relaxed);
    Ok(())
}

/// Writes the ring to `<config>/captures/<UTC date-time>.jsonl` and returns the path.
#[tauri::command]
pub fn raw_io_save(app: AppHandle) -> Result<String, String> {
    let rio = gate(&app)?;
    let entries: Vec<Entry> = capture::with_ring(|r| r.all().cloned().collect());
    if entries.is_empty() {
        return Err("Nothing captured yet.".into());
    }
    std::fs::create_dir_all(&rio.captures).map_err(|e| e.to_string())?;
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let path = rio.captures.join(format!("{}.jsonl", file_stamp(secs)));
    std::fs::write(&path, to_jsonl(&entries)).map_err(|e| e.to_string())?;
    Ok(path.display().to_string())
}

/// One JSON object per line: `t_us`, `dir`, `kind`, `source`, `hex`, `decoded`, and `err` when
/// the transfer failed.
pub fn to_jsonl(entries: &[Entry]) -> String {
    #[derive(Serialize)]
    struct Line<'a> {
        t_us: u64,
        dir: Dir,
        kind: Kind,
        source: &'a str,
        hex: String,
        decoded: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        err: Option<&'a str>,
    }
    let mut out = String::new();
    for e in entries {
        let line = Line { t_us: e.t_us, dir: e.dir, kind: e.kind, source: &e.source, hex: decode::hex(&e.bytes), decoded: decode::decode(e), err: e.err.as_deref() };
        if let Ok(s) = serde_json::to_string(&line) {
            out.push_str(&s);
            out.push('\n');
        }
    }
    out
}

/// "2026-12-04T15-30-12Z" for Unix seconds (UTC; no colons, so it is a valid file name).
pub fn file_stamp(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}-{:02}-{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::borrow::Cow;

    #[test]
    fn unlock_needs_the_file_or_the_variable() {
        let dir = std::env::temp_dir().join(format!("scs-rawio-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!unlocked(&dir, None));
        assert!(!unlocked(&dir, Some(OsStr::new("0"))));
        assert!(!unlocked(&dir, Some(OsStr::new(""))));
        assert!(unlocked(&dir, Some(OsStr::new("1"))));
        std::fs::write(dir.join(UNLOCK_FILE), "").unwrap();
        assert!(unlocked(&dir, None));
        // A folder of that name is not the file.
        std::fs::remove_file(dir.join(UNLOCK_FILE)).unwrap();
        std::fs::create_dir(dir.join(UNLOCK_FILE)).unwrap();
        assert!(!unlocked(&dir, None));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Every write to the controller goes through `raw_io::write` or `triton_hid` (which reports
    /// to the capture), so none is missed: no raw `dev.write` or feature report elsewhere.
    #[test]
    fn no_controller_io_bypasses_the_capture() {
        fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    out.push(p);
                }
            }
        }
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = vec![];
        walk(&src, &mut files);
        let here = Path::new("features").join("raw_io");
        let mut bad = vec![];
        for f in files.iter().filter(|f| !f.strip_prefix(&src).unwrap().starts_with(&here)) {
            for (n, line) in std::fs::read_to_string(f).unwrap().lines().enumerate() {
                if ["dev.write(", "send_feature_report(", "get_feature_report(", "write_report("].iter().any(|p| line.contains(p)) {
                    bad.push(format!("{}:{}: {}", f.display(), n + 1, line.trim()));
                }
            }
        }
        assert!(bad.is_empty(), "write through raw_io::write instead:
{}", bad.join("
"));
        assert!(files.len() > 20, "found the sources");
    }

    #[test]
    fn file_stamps() {
        assert_eq!(file_stamp(0), "1970-01-01T00-00-00Z");
        assert_eq!(file_stamp(951_782_400), "2000-02-29T00-00-00Z");
        assert_eq!(file_stamp(1_796_398_212), "2026-12-04T15-30-12Z");
    }

    #[test]
    fn jsonl_has_one_entry_per_line() {
        let e = |dir, kind, bytes: Vec<u8>, err: Option<&str>| Entry {
            seq: 0,
            t_us: 42,
            dir,
            kind,
            source: Cow::Borrowed("rumble"),
            bytes,
            err: err.map(str::to_owned),
        };
        let text = to_jsonl(&[
            e(Dir::StudioToController, Kind::Output, triton_hid::state::rumble(0, 257).to_vec(), None),
            e(Dir::StudioToController, Kind::Output, vec![0x82, 0, 1, 0], Some("write failed")),
        ]);
        let lines: Vec<serde_json::Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["t_us"], 42);
        assert_eq!(lines[0]["dir"], "studio_to_controller");
        assert_eq!(lines[0]["kind"], "output");
        assert_eq!(lines[0]["source"], "rumble");
        assert_eq!(lines[0]["hex"], "80 00 00 00 00 00 00 01 01 00");
        assert_eq!(lines[0]["decoded"], "rumble large 0 small 257 (0/1 of 255)");
        assert!(lines[0].get("err").is_none());
        assert_eq!(lines[1]["err"], "write failed");
    }
}
