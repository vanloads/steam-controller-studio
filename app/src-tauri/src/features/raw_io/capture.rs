//! The capture itself: a global ring of raw entries, the switch, and the hooks the rest of
//! Studio calls. Every hook starts with one relaxed load of [`ON`] and returns at once while
//! capture is off.

use hidapi::{HidDevice, HidResult};
use serde::Serialize;
use std::borrow::Cow;
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

/// Entries kept; the oldest go first.
pub const CAPACITY: usize = 50_000;

static ON: AtomicBool = AtomicBool::new(false);
static RING: Mutex<Ring> = Mutex::new(Ring::new(CAPACITY));
/// Where scpad pads send their tap while capture is on ([`tap_sender`]).
static TAP_TX: Mutex<Option<Sender<scpad_client::Tap>>> = Mutex::new(None);

/// Capture is on.
#[inline]
pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// Turns capture on or off (also the controller crate's own tap).
pub fn set_on(on: bool) {
    let mut tx = TAP_TX.lock().unwrap();
    if on && tx.is_none() {
        let (t, rx) = mpsc::channel::<scpad_client::Tap>();
        // Ends when every sender is gone: capture off and each pad has dropped its tap.
        let spawned = std::thread::Builder::new().name("raw-io-tap".into()).spawn(move || {
            for tap in rx {
                // A pad drops its tap at its next report after capture stops; nothing after the stop.
                if ON.load(Ordering::Relaxed) {
                    record_tap(&tap);
                }
            }
        });
        if spawned.is_ok() {
            *tx = Some(t);
        }
    } else if !on {
        *tx = None;
    }
    triton_hid::tap::set_on(on);
    ON.store(on, Ordering::Relaxed);
}

/// A sender for `scpad_client::Pad::set_tap`, while capture is on.
pub fn tap_sender() -> Option<Sender<scpad_client::Tap>> {
    TAP_TX.lock().unwrap().clone()
}

/// Microseconds on one monotonic clock shared by every stream.
pub fn micros(at: Instant) -> u64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    let epoch = *EPOCH.get_or_init(|| Instant::now() - std::time::Duration::from_secs(1));
    at.saturating_duration_since(epoch).as_micros() as u64
}

// ---------- entries ----------

/// Which way the bytes went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Dir {
    /// HID reports read from the real controller.
    ControllerToStudio,
    /// Reports and feature requests Studio wrote to the real controller.
    StudioToController,
    /// Reports Studio's virtual pad handed to the scpad driver for games.
    StudioToGame,
    /// Raw output reports games wrote to the virtual pad (rumble, LED, ...).
    GameToStudio,
    /// What `XInputGetState` returns (Windows, the pad in Xbox mode).
    XinputReadback,
}

impl Dir {
    pub const ALL: [Dir; 5] = [Dir::ControllerToStudio, Dir::StudioToController, Dir::StudioToGame, Dir::GameToStudio, Dir::XinputReadback];
    pub fn index(self) -> usize {
        self as usize
    }
}

/// What kind of transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// HID input report.
    Input,
    /// HID output report.
    Output,
    FeatureSet,
    FeatureGet,
    /// SInput report (to games) or SInput output report (from games).
    Sinput,
    /// `XINPUT_GAMEPAD` handed to the driver, or rumble from an XInput game.
    Xinput,
    /// `XINPUT_STATE` (packet number + gamepad) as a game reads it; empty when the slot is gone.
    XinputState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Counts every entry since start, so the UI can ask for what's new.
    pub seq: u64,
    pub t_us: u64,
    pub dir: Dir,
    pub kind: Kind,
    /// Who sent or got it: "rumble", "pad haptics", "Puck slot 1", "virtual pad", "slot 0", ...
    pub source: Cow<'static, str>,
    pub bytes: Vec<u8>,
    /// The write or read failed: why.
    pub err: Option<String>,
}

/// What tells reports of one stream apart for "the latest of each": the report id, and for
/// a game's SInput output report its command byte too.
fn report_key(e: &Entry) -> u16 {
    let b = |i: usize| e.bytes.get(i).copied().unwrap_or(0) as u16;
    match e.kind {
        Kind::Input | Kind::Output | Kind::FeatureSet | Kind::FeatureGet => b(0),
        Kind::Sinput => b(0) << 8 | if e.dir == Dir::GameToStudio { b(1) } else { 0 },
        Kind::Xinput | Kind::XinputState => 0,
    }
}

type LastKey = (Dir, Kind, Cow<'static, str>, u16);

/// A fixed-size ring of entries plus the latest per (direction, kind, source, report).
pub struct Ring {
    cap: usize,
    entries: VecDeque<Entry>,
    next_seq: u64,
    counts: [u64; 5],
    last: BTreeMap<LastKey, Entry>,
}

impl Ring {
    pub const fn new(cap: usize) -> Self {
        Ring { cap, entries: VecDeque::new(), next_seq: 0, counts: [0; 5], last: BTreeMap::new() }
    }

    pub fn push(&mut self, mut e: Entry) {
        e.seq = self.next_seq;
        self.next_seq += 1;
        self.counts[e.dir.index()] += 1;
        self.last.insert((e.dir, e.kind, e.source.clone(), report_key(&e)), e.clone());
        if self.entries.len() >= self.cap {
            self.entries.pop_front();
        }
        self.entries.push_back(e);
    }

    /// Entries after `seq` (None: from the start), at most the newest `max`; and how many newer
    /// than `seq` were skipped (overwritten, or beyond `max`).
    pub fn since(&self, seq: Option<u64>, max: usize) -> (Vec<Entry>, u64) {
        let first_wanted = seq.map_or(0, |s| s + 1);
        let first_kept = self.entries.front().map_or(self.next_seq, |e| e.seq);
        let start = first_wanted.max(first_kept);
        let avail = self.next_seq.saturating_sub(start) as usize;
        let take = avail.min(max);
        let skipped = (self.next_seq - first_wanted.min(self.next_seq)) - take as u64;
        let from = self.entries.len() - take;
        (self.entries.range(from..).cloned().collect(), skipped)
    }

    pub fn all(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Entries recorded per direction since start.
    pub fn counts(&self) -> [u64; 5] {
        self.counts
    }

    pub fn latest(&self) -> impl Iterator<Item = &Entry> {
        self.last.values()
    }

    pub fn next_seq(&self) -> u64 {
        self.next_seq
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.last.clear();
    }
}

pub fn with_ring<T>(f: impl FnOnce(&mut Ring) -> T) -> T {
    f(&mut RING.lock().unwrap())
}

fn push(at: Instant, dir: Dir, kind: Kind, source: Cow<'static, str>, bytes: &[u8], err: Option<String>) {
    let e = Entry { seq: 0, t_us: micros(at), dir, kind, source, bytes: bytes.to_vec(), err };
    RING.lock().unwrap().push(e);
}

// ---------- hooks ----------

// The label for controller I/O done on this thread inside [`labeled`]. The initializer is
// already `const`; the lint misfires on it.
#[allow(clippy::missing_const_for_thread_local)]
mod label {
    use std::cell::Cell;
    thread_local! {
        pub static LABEL: Cell<&'static str> = const { Cell::new("") };
    }
}
use label::LABEL;

/// Runs `f` with `source` as the label of any controller I/O it does through `triton_hid`
/// (feature commands, haptic streams). Unlabelled I/O shows as "triton-hid".
pub fn labeled<T>(source: &'static str, f: impl FnOnce() -> T) -> T {
    let before = LABEL.with(|l| l.replace(source));
    let r = f();
    LABEL.with(|l| l.set(before));
    r
}

/// Writes an output report to the real controller. Every write Studio makes goes through here
/// (or through `triton_hid`, which reports to [`triton_hook`]), so a capture misses none.
pub fn write(dev: &HidDevice, source: &'static str, bytes: &[u8]) -> HidResult<usize> {
    let r = dev.write(bytes);
    if on() {
        push(Instant::now(), Dir::StudioToController, Kind::Output, Cow::Borrowed(source), bytes, r.as_ref().err().map(|e| e.to_string()));
    }
    r
}

/// Reader thread: one raw input report from an endpoint.
#[inline]
pub fn controller_in(transport: triton_hid::device::Transport, bytes: &[u8]) {
    if on() {
        push(Instant::now(), Dir::ControllerToStudio, Kind::Input, Cow::Owned(crate::reader::transport_name(transport)), bytes, None);
    }
}

/// `triton_hid::tap`'s hook (installed in `setup`).
pub fn triton_hook(io: triton_hid::tap::Io, bytes: &[u8], result: Result<(), &str>) {
    use triton_hid::tap::Io;
    let label = LABEL.with(|l| l.get());
    let source = Cow::Borrowed(if label.is_empty() { "triton-hid" } else { label });
    let (dir, kind) = match io {
        Io::Write => (Dir::StudioToController, Kind::Output),
        Io::FeatureSet => (Dir::StudioToController, Kind::FeatureSet),
        Io::FeatureGet => (Dir::ControllerToStudio, Kind::FeatureGet),
        Io::Read => (Dir::ControllerToStudio, Kind::Input),
    };
    push(Instant::now(), dir, kind, source, bytes, result.err().map(str::to_owned));
}

/// One report from the virtual pad's tap.
pub fn record_tap(t: &scpad_client::Tap) {
    use scpad_client::{Output, TapDirection};
    let dir = match t.direction {
        TapDirection::ToGame => Dir::StudioToGame,
        TapDirection::FromGame => Dir::GameToStudio,
    };
    // The driver answers XInput rumble with an SInput-style output report; to-game reports
    // follow the pad's mode.
    let kind = match (t.direction, t.output) {
        (TapDirection::ToGame, Output::XInput) if t.bytes.len() == 12 => Kind::Xinput,
        _ => Kind::Sinput,
    };
    push(t.at, dir, kind, Cow::Borrowed("virtual pad"), &t.bytes, None);
}

/// XInput readback: `XINPUT_STATE` bytes for a slot (empty: the slot stopped answering).
pub fn xinput_state(at: Instant, slot: u8, bytes: &[u8]) {
    const SLOTS: [&str; 4] = ["slot 0", "slot 1", "slot 2", "slot 3"];
    push(at, Dir::XinputReadback, Kind::XinputState, Cow::Borrowed(SLOTS[slot as usize & 3]), bytes, None);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(dir: Dir, source: &'static str, b: u8) -> Entry {
        Entry { seq: 0, t_us: b as u64, dir, kind: Kind::Output, source: Cow::Borrowed(source), bytes: vec![b, 0x80], err: None }
    }

    #[test]
    fn ring_drops_the_oldest_and_counts() {
        let mut r = Ring::new(3);
        for b in 0..5 {
            r.push(entry(Dir::StudioToController, "rumble", b));
        }
        assert_eq!(r.len(), 3);
        assert_eq!(r.all().map(|e| e.bytes[0]).collect::<Vec<_>>(), [2, 3, 4]);
        assert_eq!(r.all().map(|e| e.seq).collect::<Vec<_>>(), [2, 3, 4]);
        assert_eq!(r.counts()[Dir::StudioToController.index()], 5);
        assert_eq!(r.next_seq(), 5);
    }

    #[test]
    fn ring_since_returns_new_entries_and_what_was_skipped() {
        let mut r = Ring::new(4);
        for b in 0..3 {
            r.push(entry(Dir::GameToStudio, "virtual pad", b));
        }
        let (all, skipped) = r.since(None, 10);
        assert_eq!((all.len(), skipped), (3, 0));
        let (new, skipped) = r.since(Some(2), 10);
        assert!(new.is_empty() && skipped == 0);
        for b in 3..9 {
            r.push(entry(Dir::GameToStudio, "virtual pad", b));
        }
        // Seen up to seq 2; 3 and 4 were overwritten (ring of 4 holds 5..=8).
        let (new, skipped) = r.since(Some(2), 10);
        assert_eq!(new.iter().map(|e| e.seq).collect::<Vec<_>>(), [5, 6, 7, 8]);
        assert_eq!(skipped, 2);
        // At most 2: the newest two, the rest counted as skipped.
        let (new, skipped) = r.since(Some(2), 2);
        assert_eq!(new.iter().map(|e| e.seq).collect::<Vec<_>>(), [7, 8]);
        assert_eq!(skipped, 4);
    }

    #[test]
    fn ring_keeps_the_latest_of_each_kind() {
        let out = |source: &'static str, id: u8, n: u8| Entry { bytes: vec![id, n], ..entry(Dir::StudioToController, source, 0) };
        let mut r = Ring::new(2);
        r.push(out("rumble", 0x80, 1));
        r.push(out("pad haptics", 0x82, 2));
        r.push(out("pad haptics", 0x83, 3));
        r.push(out("pad haptics", 0x82, 4));
        // The rumble entry left the ring but is still the latest rumble; 0x82 and 0x83 are apart.
        let latest: Vec<_> = r.latest().map(|e| (e.source.to_string(), e.bytes[0], e.bytes[1])).collect();
        assert_eq!(latest, [("pad haptics".to_string(), 0x82, 4), ("pad haptics".to_string(), 0x83, 3), ("rumble".to_string(), 0x80, 1)]);
        // A game's rumble and its LED command are apart too.
        let game = |cmd: u8| Entry { dir: Dir::GameToStudio, kind: Kind::Sinput, bytes: vec![3, cmd, 2], ..entry(Dir::GameToStudio, "virtual pad", 0) };
        r.push(game(1));
        r.push(game(3));
        assert_eq!(r.latest().filter(|e| e.dir == Dir::GameToStudio).count(), 2);
        r.clear();
        assert_eq!((r.len(), r.latest().count()), (0, 0));
    }

    #[test]
    fn virtual_pad_taps_land_in_their_streams() {
        use scpad_client::{HostCommand, Output, Tap, TapDirection};
        let at = Instant::now();
        let tap = |direction, output, bytes: Vec<u8>, command| Tap { direction, output, bytes, at, command };
        record_tap(&tap(TapDirection::ToGame, Output::XInput, vec![0xA5; 12], None));
        record_tap(&tap(TapDirection::FromGame, Output::XInput, vec![3, 1, 2, 0xC8, 0, 0x34, 0], Some(HostCommand::Rumble { left: 0xC8, right: 0x34 })));
        with_ring(|r| {
            let find = |b: u8| r.all().find(|e| e.bytes.get(3) == Some(&b) || e.bytes[0] == b).cloned().unwrap();
            let to_game = find(0xA5);
            assert_eq!((to_game.dir, to_game.kind, &*to_game.source), (Dir::StudioToGame, Kind::Xinput, "virtual pad"));
            let rumble = find(0xC8);
            assert_eq!((rumble.dir, rumble.kind), (Dir::GameToStudio, Kind::Sinput));
            assert_eq!(rumble.t_us, micros(at));
        });
    }

    #[test]
    fn labels_nest_and_restore() {
        assert_eq!(LABEL.with(|l| l.get()), "");
        labeled("led", || {
            assert_eq!(LABEL.with(|l| l.get()), "led");
            labeled("profile led", || assert_eq!(LABEL.with(|l| l.get()), "profile led"));
            assert_eq!(LABEL.with(|l| l.get()), "led");
        });
        assert_eq!(LABEL.with(|l| l.get()), "");
    }
}
