//! The action engine: turns the raw button field plus time into the outputs held right now.
//! Pure (no I/O, no clock), so tests drive it with simulated timelines.
//!
//! Each button passes a chord gate ([`Gate`]) and then a gesture machine ([`Phase`]). What
//! fires becomes an [`Instance`] (held, pulsed or turbo), a toggle or a [`MacroRun`]. The
//! reader thread calls [`Engine::update`] every loop (~4 ms), so the outputs are only worked
//! out again when something fired, ended or runs on a timer, and are kept parsed for
//! [`Engine::pc_targets`] and [`Engine::pad_buttons`].

use super::model::*;
use triton_hid::buttons::Button;

const NBITS: usize = Button::ALL.len();

/// The button bits set in `mask`.
fn bits(mask: u32) -> impl Iterator<Item = usize> {
    (0..NBITS).filter(move |b| mask & (1 << b) != 0)
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Phase {
    #[default]
    Idle,
    /// Down, but it could still become a long press or a double tap.
    Pending { down_at: u64 },
    /// First tap let go; waiting to see if a second one comes (double tap).
    WaitSecond { up_at: u64 },
    /// Decided; the gesture's activators are running until the button is let go.
    Active { gesture: When },
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Gate {
    /// Not pressed.
    #[default]
    Up,
    /// Pressed and fed to the gesture machine.
    Open,
    /// Pressed, but part of a chord: held back for the chord window.
    Waiting,
    /// Used up by a chord; ignored until let go.
    Consumed,
}

#[derive(Debug, Clone, Default)]
struct Btn {
    gate: Gate,
    down_at: u64,
    phase: Phase,
    /// Binding latched when the press sequence began (layer changes don't strand outputs).
    acts: Vec<Activator>,
    /// The layer that binding was saved on (part of its toggle / macro key).
    layer: u8,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Owner {
    Button(usize),
    Chord(u32),
    /// A latched output: held until this layer turns off.
    Layer(u8),
}

#[derive(Debug, Clone)]
struct Instance {
    owner: Owner,
    outputs: Vec<String>,
    start: u64,
    /// When the owner was let go (None while held).
    end: Option<u64>,
    /// Turbo period in ms (None = held).
    period: Option<u64>,
}

impl Instance {
    fn on(&self, now: u64) -> bool {
        match self.period {
            None => self.end.is_none_or(|e| now < e.max(self.start + TAP_MS)),
            Some(p) => self.end.is_none_or(|e| now < e) && (now.saturating_sub(self.start)) % p < p / 2,
        }
    }
    fn finished(&self, now: u64) -> bool {
        self.end.is_some_and(|e| now >= e.max(self.start + TAP_MS))
    }
}

#[derive(Debug, Clone)]
struct MacroRun {
    key: String,
    /// (from, to, output), from <= t < to means held. Sorted by start, then step order.
    spans: Vec<(u64, u64, String)>,
    done_at: u64,
}

impl MacroRun {
    fn new(key: String, steps: &[Step], start: u64) -> Self {
        let mut t = start;
        // (from, step index, output) of keys pressed with `down` and not yet let go.
        let mut open: Vec<(u64, usize, String)> = Vec::new();
        let mut spans: Vec<(u64, usize, u64, String)> = Vec::new();
        for (seq, s) in steps.iter().enumerate() {
            match s {
                Step::Down(o) => {
                    if !open.iter().any(|(_, _, x)| x == o) {
                        open.push((t, seq, o.clone()));
                    }
                }
                Step::Up(o) => {
                    if let Some(i) = open.iter().position(|(_, _, x)| x == o) {
                        let (from, seq, o) = open.remove(i);
                        spans.push((from, seq, t.max(from + MACRO_TAP_MS), o));
                    }
                }
                Step::Tap(o) => {
                    spans.push((t, seq, t + MACRO_TAP_MS, o.clone()));
                    t += MACRO_TAP_MS;
                }
                Step::Wait(ms) => t += *ms as u64,
            }
        }
        for (from, seq, o) in open {
            spans.push((from, seq, t.max(from + MACRO_TAP_MS), o));
        }
        // By start time, then step order, so a modifier pressed first is sent first.
        spans.sort_by_key(|s| (s.0, s.1));
        let done_at = spans.iter().map(|s| s.2).max().unwrap_or(start).max(t);
        Self { key, spans: spans.into_iter().map(|(a, _, b, o)| (a, b, o)).collect(), done_at }
    }
}

/// Result of one [`Engine::update`].
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Tick {
    /// "Switch to profile n" fired this tick (0-based).
    pub profile: Option<usize>,
    /// The active layer changed this tick (0 = base).
    pub layer_changed: Option<u8>,
    /// `Sound:<id>` / `Jingle:<id>` outputs whose activator fired this tick, in firing order
    /// (one entry per firing: a held button never repeats it; a toggle fires only when
    /// switched on).
    pub sounds: Vec<String>,
    /// `Sys:` / `Url:` / `Run:` outputs whose activator fired this tick (fired like sounds).
    pub shortcuts: Vec<String>,
}

/// Runs the bindings. Feed it every loop (~4 ms) with the raw button field and a monotonic
/// time in ms; read [`Engine::pc_targets`] and [`Engine::pad_buttons`] for what should be
/// pressed now. The default engine has no bindings and nothing held (and allocates nothing).
#[derive(Debug, Clone, Default)]
pub struct Engine {
    set: ActionSet,
    /// Per chord of `set`: its buttons as a mask, and whether it can fire (every button known).
    chord_bits: Vec<(u32, bool)>,
    /// Per layer: the buttons with a binding saved on it.
    bound: [u32; MAX_LAYER as usize + 1],
    btns: [Btn; NBITS],
    instances: Vec<Instance>,
    /// (key, outputs) of activators toggled on.
    toggles: Vec<(String, Vec<String>)>,
    macros: Vec<MacroRun>,
    layer: u8,
    prev_field: u32,
    /// Every output on now, in press order (modifiers first), layer and profile signals included.
    all: Vec<String>,
    /// The keyboard and mouse outputs among `all`, in the same order.
    pc: Vec<vpad::Target>,
    /// The controller-button outputs among `all`, as a button mask.
    pad: u32,
    /// Something fired or ended since `all` was worked out.
    stale: bool,
    /// `all` changes with time alone (turbo, a pulse running out, a macro).
    timed: bool,
    last_now: u64,
    /// Sounds fired since the last [`Engine::update`] returned.
    sounds: Vec<String>,
    /// Shortcuts fired since the last [`Engine::update`] returned.
    shortcuts: Vec<String>,
}

fn act_key(from: &str, layer: u8, i: usize) -> String {
    format!("{from}/{layer}/{i}")
}

fn chord_key(c: &Chord) -> String {
    format!("chord:{}/{}", c.buttons.join("+"), c.layer)
}

impl Engine {
    #[cfg(test)]
    pub fn new(set: ActionSet) -> Self {
        let mut e = Self::default();
        e.set_actions(set);
        e
    }

    /// Works out `chord_bits` and `bound` for the current bindings.
    fn index(&mut self) {
        let bit = |id: &String| button_by_id(id).map(|b| 1u32 << b.bit());
        self.chord_bits = self
            .set
            .chords
            .iter()
            .map(|c| (c.buttons.iter().filter_map(bit).fold(0, |m, b| m | b), !c.buttons.is_empty() && c.buttons.iter().all(|id| bit(id).is_some())))
            .collect();
        self.bound = [0; MAX_LAYER as usize + 1];
        for b in &self.set.bindings {
            if let (Some(m), Some(layer)) = (bit(&b.from), self.bound.get_mut(b.layer as usize)) {
                *layer |= m;
            }
        }
    }

    /// Swaps in new bindings (edited, or another profile). Buttons already down keep the
    /// binding they started with until let go; toggles whose activator is gone are dropped.
    pub fn set_actions(&mut self, set: ActionSet) {
        let mut keys: Vec<(String, Vec<String>)> = Vec::new();
        for b in &set.bindings {
            for (i, a) in b.activators.iter().enumerate() {
                keys.push((act_key(&b.from, b.layer, i), a.outputs.clone()));
            }
        }
        for c in &set.chords {
            keys.push((chord_key(c), c.action.outputs.clone()));
        }
        self.toggles.retain(|t| keys.contains(t));
        self.set = set;
        self.index();
        self.recompute(self.last_now);
    }

    /// Lets go of everything (controller lost, or output turned off): no stuck keys, no
    /// toggles or layers left on, macros stopped. The reader calls this every loop while the
    /// controller is quiet, so it allocates nothing.
    pub fn reset(&mut self) {
        let (set, chord_bits, bound) = (std::mem::take(&mut self.set), std::mem::take(&mut self.chord_bits), self.bound);
        *self = Self { set, chord_bits, bound, ..Default::default() };
    }

    /// Keyboard, mouse and pad outputs that should be held right now, in press order
    /// (modifiers first). Layer and profile signals are not included.
    #[cfg(test)]
    fn held(&self) -> Vec<String> {
        self.all.iter().filter(|o| matches!(classify(o), Some(Output::Pad(_) | Output::Pc(_)))).cloned().collect()
    }

    /// The analog trigger passes through to the pad unless its click (`b`) is bound on the
    /// current layer (or the base layer).
    pub fn analog_passthrough(&self, b: Button) -> bool {
        (self.bound[0] | self.bound[self.layer as usize]) & (1 << b.bit()) == 0
    }

    /// Keyboard and mouse outputs to hold right now, in press order (modifiers first).
    pub fn pc_targets(&self) -> &[vpad::Target] {
        &self.pc
    }

    /// Controller-button outputs to hold right now (for the virtual pad), as a mask of
    /// `Button::bit` bits.
    pub fn pad_buttons(&self) -> u32 {
        self.pad
    }

    /// The activators a press of `bit` uses now (the binding on the current layer, else the
    /// base one), and the layer they were saved on. Unbound buttons act as themselves; a
    /// binding with no press or release action keeps the button's own meaning for a normal press.
    fn resolve(&self, bit: usize) -> (Vec<Activator>, u8) {
        let (id, layer) = (button_id(bit), self.layer);
        let own = Activator::press(vec![id.to_owned()]);
        let Some(b) = (layer != 0).then(|| self.set.binding(id, layer)).flatten().or_else(|| self.set.binding(id, 0)) else {
            return (vec![own], 0);
        };
        let mut acts = b.activators.clone();
        if !acts.iter().any(|a| matches!(a.on, When::Press | When::Release)) {
            acts.push(own);
        }
        (acts, b.layer)
    }

    fn active_chords(&self) -> impl Iterator<Item = (usize, &Chord)> {
        let layer = self.layer;
        self.set.chords.iter().enumerate().filter(move |(_, c)| c.layer == 0 || c.layer == layer)
    }

    /// Longest chord window among active chords that include `bit` (None = not a member).
    fn chord_window(&self, bit: usize) -> Option<u64> {
        self.active_chords()
            .filter(|(i, _)| self.chord_bits[*i].0 & (1 << bit) != 0)
            .map(|(_, c)| c.window_ms.unwrap_or(DEFAULT_CHORD_MS) as u64)
            .max()
    }

    /// Fires one activator: starts held/turbo outputs, flips a toggle, starts a macro.
    /// `layer` is the layer the binding or chord was saved on (for latched outputs).
    fn fire(&mut self, owner: Owner, key: String, a: &Activator, now: u64, held: bool, layer: u8) {
        self.stale = true;
        let toggled_off = a.style == Style::Toggle && self.toggles.iter().any(|(k, _)| *k == key);
        if !toggled_off {
            for o in &a.outputs {
                match classify(o) {
                    Some(c) if c.is_sound() => self.sounds.push(o.clone()),
                    Some(Output::Shortcut(_)) => self.shortcuts.push(o.clone()),
                    _ => {}
                }
            }
        }
        if !a.outputs.is_empty() {
            match a.style {
                Style::Latch if layer > 0 => {
                    let latched = self.instances.iter().any(|i| {
                        i.owner == Owner::Layer(layer) && i.end.is_none() && i.outputs == a.outputs
                    });
                    if !latched {
                        self.instances.push(Instance { owner: Owner::Layer(layer), outputs: a.outputs.clone(), start: now, end: None, period: None });
                    }
                }
                Style::Toggle => {
                    if let Some(i) = self.toggles.iter().position(|(k, _)| *k == key) {
                        self.toggles.remove(i);
                    } else {
                        self.toggles.push((key.clone(), a.outputs.clone()));
                    }
                }
                Style::Turbo if held => {
                    let hz = a.hz.unwrap_or(DEFAULT_TURBO_HZ).clamp(1.0, 30.0);
                    let period = ((1000.0 / hz).round() as u64).max(2);
                    self.instances.push(Instance { owner, outputs: a.outputs.clone(), start: now, end: None, period: Some(period) });
                }
                Style::Hold | Style::Turbo | Style::Latch => {
                    let end = if held { None } else { Some(now) };
                    self.instances.push(Instance { owner, outputs: a.outputs.clone(), start: now, end, period: None });
                }
            }
        }
        if !a.steps.is_empty() && !self.macros.iter().any(|m| m.key == key) {
            self.macros.push(MacroRun::new(key, &a.steps, now));
        }
    }

    fn start_gesture(&mut self, bit: usize, gesture: When, now: u64, held: bool) {
        let b = &self.btns[bit];
        let (from, layer) = (button_id(bit), b.layer);
        let acts: Vec<(usize, Activator)> =
            b.acts.iter().cloned().enumerate().filter(|(_, a)| a.on == gesture).collect();
        for (i, a) in acts {
            self.fire(Owner::Button(bit), act_key(from, layer, i), &a, now, held, layer);
        }
    }

    fn end_owned(&mut self, owner: Owner, now: u64) {
        for inst in &mut self.instances {
            if inst.owner == owner && inst.end.is_none() {
                inst.end = Some(now);
                self.stale = true;
            }
        }
    }

    fn has(&self, bit: usize, w: When) -> bool {
        self.btns[bit].acts.iter().any(|a| a.on == w)
    }

    fn ms_of(&self, bit: usize, w: When, default: u32) -> u64 {
        self.btns[bit].acts.iter().find(|a| a.on == w).and_then(|a| a.ms).unwrap_or(default) as u64
    }

    fn feed_press(&mut self, bit: usize, at: u64) {
        match self.btns[bit].phase {
            Phase::Idle => {
                (self.btns[bit].acts, self.btns[bit].layer) = self.resolve(bit);
                if self.has(bit, When::Long) || self.has(bit, When::Double) {
                    self.btns[bit].phase = Phase::Pending { down_at: at };
                } else {
                    self.btns[bit].phase = Phase::Active { gesture: When::Press };
                    self.start_gesture(bit, When::Press, at, true);
                }
            }
            Phase::WaitSecond { .. } => {
                self.btns[bit].phase = Phase::Active { gesture: When::Double };
                self.start_gesture(bit, When::Double, at, true);
            }
            Phase::Pending { .. } | Phase::Active { .. } => {}
        }
    }

    /// A normal press that was only decided after it was let go: pulse + release actions.
    fn short_tap(&mut self, bit: usize, at: u64) {
        self.start_gesture(bit, When::Press, at, false);
        self.start_gesture(bit, When::Release, at, false);
        self.btns[bit].phase = Phase::Idle;
    }

    fn feed_release(&mut self, bit: usize, at: u64) {
        match self.btns[bit].phase {
            Phase::Pending { .. } => {
                if self.has(bit, When::Double) {
                    self.btns[bit].phase = Phase::WaitSecond { up_at: at };
                } else {
                    self.short_tap(bit, at);
                }
            }
            Phase::Active { gesture } => {
                self.end_owned(Owner::Button(bit), at);
                if gesture == When::Press {
                    self.start_gesture(bit, When::Release, at, false);
                }
                self.btns[bit].phase = Phase::Idle;
            }
            Phase::Idle | Phase::WaitSecond { .. } => {}
        }
    }

    /// Time-outs: long press reached, double-tap window over.
    fn feed_tick(&mut self, bit: usize, now: u64) {
        match self.btns[bit].phase {
            Phase::Pending { down_at } => {
                let has_long = self.has(bit, When::Long);
                if has_long && now >= down_at + self.ms_of(bit, When::Long, DEFAULT_LONG_MS) {
                    self.btns[bit].phase = Phase::Active { gesture: When::Long };
                    self.start_gesture(bit, When::Long, now, true);
                } else if !has_long && now >= down_at + self.ms_of(bit, When::Double, DEFAULT_DOUBLE_MS) {
                    // Held too long to be the first tap of a double tap: a normal press.
                    self.btns[bit].phase = Phase::Active { gesture: When::Press };
                    self.start_gesture(bit, When::Press, now, true);
                }
            }
            Phase::WaitSecond { up_at }
                if now > up_at + self.ms_of(bit, When::Double, DEFAULT_DOUBLE_MS) => {
                    self.short_tap(bit, now);
                }
            _ => {}
        }
    }

    /// Advances to time `now` (ms, monotonic) with the controller's raw button field.
    pub fn update(&mut self, field: u32, now: u64) -> Tick {
        let now = now.max(self.last_now);
        let layer_before = self.layer;
        let prev = std::mem::replace(&mut self.prev_field, field);

        // 1. Edges.
        for bit in bits(prev ^ field) {
            if field & (1 << bit) != 0 {
                self.btns[bit].down_at = now;
                if self.chord_window(bit).is_some() {
                    self.btns[bit].gate = Gate::Waiting;
                } else {
                    self.btns[bit].gate = Gate::Open;
                    self.feed_tick(bit, now);
                    self.feed_press(bit, now);
                }
            } else {
                match self.btns[bit].gate {
                    Gate::Open => {
                        self.feed_tick(bit, now);
                        self.feed_release(bit, now);
                    }
                    Gate::Waiting => {
                        // A quick tap of a chord member on its own.
                        let at = self.btns[bit].down_at;
                        self.feed_tick(bit, at);
                        self.feed_press(bit, at);
                        self.feed_tick(bit, now);
                        self.feed_release(bit, now);
                    }
                    Gate::Consumed => {
                        for ci in 0..self.chord_bits.len() {
                            if self.chord_bits[ci].0 & (1 << bit) != 0 {
                                self.end_owned(Owner::Chord(ci as u32), now);
                            }
                        }
                    }
                    Gate::Up => {}
                }
                self.btns[bit].gate = Gate::Up;
            }
        }

        let waiting = (0..NBITS).filter(|&b| self.btns[b].gate == Gate::Waiting).fold(0u32, |m, b| m | 1 << b);
        if waiting != 0 {
            // 2. Chords: every member held back and pressed within the window.
            let mut fired: Vec<(usize, u32)> = Vec::new();
            for (ci, c) in self.active_chords() {
                let (mask, known) = self.chord_bits[ci];
                if !known || mask & waiting != mask {
                    continue;
                }
                let first = bits(mask).map(|b| self.btns[b].down_at).min().unwrap_or(now);
                let last = bits(mask).map(|b| self.btns[b].down_at).max().unwrap_or(now);
                if last - first <= c.window_ms.unwrap_or(DEFAULT_CHORD_MS) as u64 {
                    fired.push((ci, mask));
                }
            }
            for (ci, mask) in fired {
                if bits(mask).any(|b| self.btns[b].gate != Gate::Waiting) {
                    continue; // overlapping chord already took a member
                }
                for b in bits(mask) {
                    self.btns[b].gate = Gate::Consumed;
                }
                let c = &self.set.chords[ci];
                let (key, action, layer) = (chord_key(c), c.action.clone(), c.layer);
                self.fire(Owner::Chord(ci as u32), key, &action, now, true, layer);
            }

            // 3. Chord windows that ran out: the press goes ahead on its own, timed from when it began.
            for bit in bits(waiting) {
                if self.btns[bit].gate == Gate::Waiting {
                    let window = self.chord_window(bit).unwrap_or(0);
                    if now >= self.btns[bit].down_at + window {
                        let at = self.btns[bit].down_at;
                        self.btns[bit].gate = Gate::Open;
                        self.feed_tick(bit, at);
                        self.feed_press(bit, at);
                    }
                }
            }
        }

        // 4. Time-outs.
        for bit in 0..NBITS {
            self.feed_tick(bit, now);
        }

        // 5. Outputs, layer, profile edges.
        let mut profile = None;
        if self.stale || self.timed {
            let before = std::mem::take(&mut self.all);
            self.recompute(now);
            profile = self.all.iter().find_map(|o| match classify(o) {
                Some(Output::Profile(p)) if !before.contains(o) => Some(p),
                _ => None,
            });
        }
        self.last_now = now;
        Tick { profile, layer_changed: (self.layer != layer_before).then_some(self.layer), sounds: std::mem::take(&mut self.sounds), shortcuts: std::mem::take(&mut self.shortcuts) }
    }

    fn recompute(&mut self, now: u64) {
        self.compute(now);
        // Latched outputs end when their layer is no longer the one on.
        let layer = self.layer;
        let mut ended = false;
        for i in &mut self.instances {
            if let Owner::Layer(n) = i.owner
                && n != layer && i.end.is_none() {
                    i.end = Some(now);
                    ended = true;
                }
        }
        if ended {
            self.compute(now);
        }
    }

    fn compute(&mut self, now: u64) {
        let mut all: Vec<String> = Vec::new();
        let mut push = |o: &String| {
            if !all.contains(o) {
                all.push(o.clone());
            }
        };
        for (_, outs) in &self.toggles {
            outs.iter().for_each(&mut push);
        }
        for i in &self.instances {
            if i.on(now) {
                i.outputs.iter().for_each(&mut push);
            }
        }
        for m in &self.macros {
            for (from, to, o) in &m.spans {
                if (*from..*to).contains(&now) {
                    push(o);
                }
            }
        }
        self.instances.retain(|i| !i.finished(now));
        self.macros.retain(|m| now < m.done_at);
        self.stale = false;
        self.timed = !self.macros.is_empty() || self.instances.iter().any(|i| i.period.is_some() || i.end.is_some());
        (self.layer, self.pad) = (0, 0);
        self.pc.clear();
        for o in &all {
            match classify(o) {
                Some(Output::Layer(n)) => self.layer = self.layer.max(n),
                Some(Output::Pc(t)) => self.pc.push(t),
                Some(Output::Pad(b)) => self.pad |= 1 << b.bit(),
                _ => {}
            }
        }
        self.all = all;
    }
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    fn bit(id: &str) -> u32 {
        1 << button_by_id(id).unwrap().bit()
    }

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    fn act(on: When, style: Style, outs: &[&str]) -> Activator {
        Activator { on, style, outputs: s(outs), ..Default::default() }
    }

    fn set(bindings: Vec<ButtonBinding>, chords: Vec<Chord>) -> ActionSet {
        let mut set = ActionSet { version: VERSION, bindings, chords };
        set.normalize();
        set
    }

    fn engine(bindings: Vec<ButtonBinding>, chords: Vec<Chord>) -> Engine {
        Engine::new(set(bindings, chords))
    }

    fn bind(from: &str, layer: u8, acts: Vec<Activator>) -> ButtonBinding {
        ButtonBinding { from: from.into(), layer, activators: acts }
    }

    /// Runs the engine every 4 ms from `t0` to `t1` (inclusive of t0, exclusive of t1)
    /// with `field` held, returning the held outputs at each tick.
    fn run(e: &mut Engine, field: u32, t0: u64, t1: u64) -> Vec<(u64, Vec<String>)> {
        let mut out = Vec::new();
        let mut t = t0;
        while t < t1 {
            e.update(field, t);
            out.push((t, e.held()));
            t += 4;
        }
        out
    }

    /// One report at `t`: what is held after it.
    fn at(e: &mut Engine, field: u32, t: u64) -> Vec<String> {
        e.update(field, t);
        e.held()
    }

    fn ever(trace: &[(u64, Vec<String>)], o: &str) -> bool {
        trace.iter().any(|(_, h)| h.iter().any(|x| x == o))
    }

    #[test]
    fn legacy_file_loads_as_plain_presses() {
        let set = ActionSet::parse(r#"[{"from":"R4","to":"Key:Space"},{"from":"L4","to":"X"}]"#).unwrap();
        assert_eq!(set.version, VERSION);
        assert_eq!(set.bindings.len(), 2);
        assert_eq!(set.bindings[0].from, "L4"); // sorted
        assert_eq!(set.bindings[0].activators, vec![Activator::press(s(&["X"]))]);
        // Round trip through version 2.
        let text = serde_json::to_string(&set).unwrap();
        assert!(text.contains("\"version\":2"));
        assert_eq!(ActionSet::parse(&text).unwrap(), set);
        assert!(ActionSet::parse(r#"{"version":99}"#).is_err());
    }

    #[test]
    fn v2_json_shape() {
        let text = r#"{"version":2,"bindings":[{"from":"L4","activators":[
            {"on":"long","ms":500,"outputs":["Key:ControlLeft","Key:KeyZ"]},
            {"style":"turbo","hz":12,"outputs":["A"]},
            {"on":"double","macro":[{"down":"Key:ShiftLeft"},{"tap":"Key:KeyA"},{"wait":20},{"up":"Key:ShiftLeft"}]}]}],
            "chords":[{"buttons":["R4","L4"],"action":{"outputs":["Profile:2"]}}]}"#;
        let set = ActionSet::parse(text).unwrap();
        let b = &set.bindings[0];
        assert_eq!(b.layer, 0);
        assert_eq!(b.activators[0].on, When::Long);
        assert_eq!(b.activators[1].style, Style::Turbo);
        assert_eq!(b.activators[2].steps.len(), 4);
        assert_eq!(set.chords[0].buttons, s(&["L4", "R4"]));
        for b in &set.bindings {
            check_binding(b).unwrap();
        }
        check_chord(&set.chords[0]).unwrap();
    }

    #[test]
    fn validation() {
        assert!(check_binding(&bind("Nope", 0, vec![act(When::Press, Style::Hold, &["A"])])).is_err());
        assert!(check_binding(&bind("L4", 0, vec![act(When::Press, Style::Hold, &["Key:Nope"])])).is_err());
        assert!(check_binding(&bind("L4", 0, vec![act(When::Press, Style::Hold, &["A", "B", "X", "Y", "Lb"])])).is_err());
        assert!(check_binding(&bind("L4", 9, vec![act(When::Press, Style::Hold, &["A"])])).is_err());
        assert!(check_binding(&bind("L4", 0, vec![act(When::Press, Style::Hold, &["Layer:4"])])).is_err());
        assert!(check_binding(&bind("L4", 0, vec![act(When::Press, Style::Hold, &["Profile:5"])])).is_err());
        assert!(check_binding(&bind("L4", 0, vec![act(When::Long, Style::Hold, &["A"]), act(When::Long, Style::Hold, &["B"])])).is_err());
        check_binding(&bind("L4", 1, vec![act(When::Press, Style::Toggle, &["Layer:2", "Mouse:WheelUp"])])).unwrap();
        let c = |b: &[&str]| Chord { buttons: s(b), layer: 0, window_ms: None, action: act(When::Press, Style::Hold, &["A"]) };
        assert!(check_chord(&c(&["L4"])).is_err());
        assert!(check_chord(&c(&["L4", "L4"])).is_err());
        assert!(check_chord(&c(&["L4", "LeftPadTouch"])).is_err());
        check_chord(&c(&["L4", "R4", "A"])).unwrap();
    }

    #[test]
    fn unbound_buttons_pass_through_and_plain_press_is_immediate() {
        let mut e = engine(vec![bind("L4", 0, vec![act(When::Press, Style::Hold, &["Key:Space"])])], vec![]);
        assert_eq!(at(&mut e, bit("A") | bit("L4"), 0), s(&["A", "Key:Space"]));
        assert_eq!(e.pad_buttons(), bit("A"));
        assert_eq!(e.pc_targets(), vec![vpad::Target::parse("Key:Space").unwrap()]);
        assert_eq!(at(&mut e, bit("A"), 100), s(&["A"]));
    }

    #[test]
    fn very_short_press_still_lasts_tap_ms() {
        let mut e = engine(vec![], vec![]);
        e.update(bit("A"), 0);
        assert_eq!(at(&mut e, 0, 4), s(&["A"]));
        assert!(at(&mut e, 0, TAP_MS).is_empty());
    }

    #[test]
    fn long_vs_short_press() {
        let b = bind("L4", 0, vec![
            act(When::Press, Style::Hold, &["Key:KeyZ"]),
            Activator { ms: Some(400), ..act(When::Long, Style::Hold, &["Key:ControlLeft", "Key:KeyZ"]) },
        ]);
        // Short: nothing while held, a TAP_MS pulse of Z on release.
        let mut e = engine(vec![b.clone()], vec![]);
        let held = run(&mut e, bit("L4"), 0, 200);
        assert!(held.iter().all(|(_, h)| h.is_empty()));
        let after = run(&mut e, 0, 200, 300);
        assert_eq!(after[0].1, s(&["Key:KeyZ"]));
        assert!(after.iter().filter(|(t, _)| *t >= 200 + TAP_MS).all(|(_, h)| h.is_empty()));

        // Long: Ctrl+Z from 400 ms until let go, never plain Z.
        let mut e = engine(vec![b], vec![]);
        let tr = run(&mut e, bit("L4"), 0, 1000);
        assert!(tr.iter().filter(|(t, _)| *t < 400).all(|(_, h)| h.is_empty()));
        assert_eq!(tr.iter().find(|(t, _)| *t == 400).unwrap().1, s(&["Key:ControlLeft", "Key:KeyZ"]));
        let rel = run(&mut e, 0, 1000, 1100);
        assert!(rel.iter().all(|(_, h)| h.is_empty()), "let go: everything released, no release pulse");
    }

    #[test]
    fn long_press_alone_keeps_button_identity_on_tap() {
        let mut e = engine(vec![bind("A", 0, vec![act(When::Long, Style::Hold, &["Key:Escape"])])], vec![]);
        run(&mut e, bit("A"), 0, 100);
        let tr = run(&mut e, 0, 100, 200);
        assert_eq!(tr[0].1, s(&["A"]));
        let tr = run(&mut e, bit("A"), 200, 700);
        assert!(ever(&tr, "Key:Escape") && !ever(&tr, "A"));
    }

    #[test]
    fn double_tap_and_its_ambiguity() {
        let b = bind("R4", 0, vec![
            act(When::Press, Style::Hold, &["Key:KeyR"]),
            Activator { ms: Some(250), ..act(When::Double, Style::Hold, &["Key:F5"]) },
        ]);
        // Two quick taps: F5 held during the second press, no R at all.
        let mut e = engine(vec![b.clone()], vec![]);
        let mut tr = run(&mut e, bit("R4"), 0, 80);
        tr.extend(run(&mut e, 0, 80, 200)); // gap 120 ms < 250
        tr.extend(run(&mut e, bit("R4"), 200, 400));
        assert!(!ever(&tr, "Key:KeyR"));
        assert_eq!(tr.iter().find(|(t, _)| *t == 200).unwrap().1, s(&["Key:F5"]));
        let tail = run(&mut e, 0, 400, 1000);
        assert!(tail.iter().filter(|(t, _)| *t >= 400 + TAP_MS).all(|(_, h)| h.is_empty()));

        // One tap: R only after the window runs out, as a pulse.
        let mut e = engine(vec![b.clone()], vec![]);
        let mut tr = run(&mut e, bit("R4"), 0, 80);
        tr.extend(run(&mut e, 0, 80, 600));
        let first_r = tr.iter().find(|(_, h)| h.contains(&"Key:KeyR".to_string())).unwrap().0;
        assert!((80 + 250..80 + 250 + 8).contains(&first_r), "R at {first_r}");
        assert!(!ever(&tr, "Key:F5"));

        // Second tap too late: two separate R taps.
        let mut e = engine(vec![b.clone()], vec![]);
        run(&mut e, bit("R4"), 0, 80);
        run(&mut e, 0, 80, 400);
        let tr = run(&mut e, bit("R4"), 400, 480);
        assert!(!ever(&tr, "Key:F5"));

        // Held first press: becomes a normal (held) press once the window has passed.
        let mut e = engine(vec![b], vec![]);
        let tr = run(&mut e, bit("R4"), 0, 600);
        assert!(tr.iter().filter(|(t, _)| *t < 250).all(|(_, h)| h.is_empty()));
        assert!(tr.iter().filter(|(t, _)| *t >= 250).all(|(_, h)| h == &s(&["Key:KeyR"])));
    }

    #[test]
    fn release_timing_fires_on_let_go() {
        let mut e = engine(vec![bind("L5", 0, vec![act(When::Release, Style::Hold, &["Key:KeyQ"])])], vec![]);
        let tr = run(&mut e, bit("L5"), 0, 300);
        assert!(!ever(&tr, "Key:KeyQ") && !ever(&tr, "L5"));
        let tr = run(&mut e, 0, 300, 400);
        assert_eq!(tr[0].1, s(&["Key:KeyQ"]));
        assert!(tr.iter().filter(|(t, _)| *t >= 300 + TAP_MS).all(|(_, h)| h.is_empty()));
    }

    #[test]
    fn toggle_holds_until_pressed_again() {
        let mut e = engine(vec![bind("L3", 0, vec![act(When::Press, Style::Toggle, &["Key:ShiftLeft"])])], vec![]);
        run(&mut e, bit("L3"), 0, 50);
        let tr = run(&mut e, 0, 50, 500);
        assert!(tr.iter().all(|(_, h)| h == &s(&["Key:ShiftLeft"])));
        run(&mut e, bit("L3"), 500, 550);
        let tr = run(&mut e, 0, 550, 600);
        assert!(tr.iter().all(|(_, h)| h.is_empty()));
    }

    #[test]
    fn turbo_timing() {
        let mut e = engine(
            vec![bind("R5", 0, vec![Activator { hz: Some(10.0), ..act(When::Press, Style::Turbo, &["A"]) }])],
            vec![],
        );
        // 1 ms steps for exact edges: 100 ms period, on for the first 50 ms of each.
        let mut ons = Vec::new();
        let mut last = false;
        for t in 0..1000u64 {
            e.update(bit("R5"), t);
            let on = e.held().contains(&"A".to_string());
            if on && !last {
                ons.push(t);
            }
            if on {
                assert!(t % 100 < 50, "on at {t}");
            }
            last = on;
        }
        assert_eq!(ons, vec![0, 100, 200, 300, 400, 500, 600, 700, 800, 900]);
        e.update(0, 1020); // let go mid-period: off at once
        assert!(e.held().is_empty());
    }

    #[test]
    fn chord_detection_window() {
        let chord = Chord { buttons: s(&["L4", "R4"]), layer: 0, window_ms: Some(60), action: act(When::Press, Style::Hold, &["Key:F9"]) };
        let binds = vec![bind("L4", 0, vec![act(When::Press, Style::Hold, &["Key:KeyA"])])];

        // Both within 40 ms: chord, and neither button's own action.
        let mut e = engine(binds.clone(), vec![chord.clone()]);
        let mut tr = run(&mut e, bit("L4"), 0, 40);
        tr.extend(run(&mut e, bit("L4") | bit("R4"), 40, 300));
        assert!(!ever(&tr, "Key:KeyA") && !ever(&tr, "R4"));
        assert!(tr.iter().filter(|(t, _)| *t >= 40).all(|(_, h)| h == &s(&["Key:F9"])));
        // Let go of one: chord ends; the other, still held, stays silent.
        let tr = run(&mut e, bit("R4"), 300, 500);
        assert!(tr.iter().filter(|(t, _)| *t >= 300 + TAP_MS).all(|(_, h)| h.is_empty()));
        run(&mut e, 0, 500, 520);

        // Second button too late (100 ms > 60): each acts alone; L4 started after its window.
        let mut e = engine(binds.clone(), vec![chord.clone()]);
        let tr = run(&mut e, bit("L4"), 0, 100);
        assert!(tr.iter().filter(|(t, _)| *t < 60).all(|(_, h)| h.is_empty()));
        assert!(tr.iter().filter(|(t, _)| *t >= 60).all(|(_, h)| h == &s(&["Key:KeyA"])));
        let tr = run(&mut e, bit("L4") | bit("R4"), 100, 300);
        assert!(!ever(&tr, "Key:F9"));
        assert_eq!(tr.last().unwrap().1, s(&["Key:KeyA", "R4"]));

        // Quick tap of one member alone still works.
        let mut e = engine(binds, vec![chord]);
        run(&mut e, bit("L4"), 0, 20);
        let tr = run(&mut e, 0, 20, 30);
        assert_eq!(tr[0].1, s(&["Key:KeyA"]));
    }

    #[test]
    fn layer_hold_and_toggle() {
        let binds = vec![
            bind("L5", 0, vec![act(When::Press, Style::Hold, &["Layer:1"])]),
            bind("Qam", 0, vec![act(When::Press, Style::Toggle, &["Layer:2"])]),
            bind("A", 1, vec![act(When::Press, Style::Hold, &["Key:Digit1"])]),
            bind("A", 2, vec![act(When::Press, Style::Hold, &["Key:Digit2"])]),
            bind("B", 0, vec![act(When::Press, Style::Hold, &["Key:KeyB"])]),
        ];
        let mut e = engine(binds, vec![]);
        // Hold L5: layer 1. A is remapped there, B falls through to the base layer.
        let t = e.update(bit("L5"), 0);
        assert_eq!(t.layer_changed, Some(1));
        assert!(e.held().is_empty(), "layer outputs are not sent anywhere: {:?}", e.held());
        assert_eq!(at(&mut e, bit("L5") | bit("A") | bit("B"), 10), s(&["Key:Digit1", "Key:KeyB"]));
        // Let go of L5 while A is still down: A keeps its layer-1 output until let go.
        assert_eq!(at(&mut e, bit("A"), 100), s(&["Key:Digit1"]));
        assert_eq!(e.layer, 0);
        e.update(0, 200);
        assert_eq!(at(&mut e, bit("A"), 300), s(&["A"]));
        e.update(0, 400);
        // Toggle layer 2 with QAM.
        e.update(bit("Qam"), 500);
        e.update(0, 560);
        assert_eq!(e.layer, 2);
        assert_eq!(at(&mut e, bit("A"), 600), s(&["Key:Digit2"]));
        e.update(0, 700);
        e.update(bit("Qam"), 800);
        e.update(0, 860);
        assert_eq!(e.layer, 0);
    }

    #[test]
    fn macro_sequencing() {
        let steps = vec![
            Step::Down("Key:ControlLeft".into()),
            Step::Tap("Key:KeyC".into()),
            Step::Up("Key:ControlLeft".into()),
            Step::Wait(100),
            Step::Tap("Key:KeyV".into()),
        ];
        let a = Activator { steps, ..Default::default() };
        let mut e = engine(vec![bind("R4", 0, vec![a])], vec![]);
        let mut tr = run(&mut e, bit("R4"), 0, 8); // short press; the macro runs on regardless
        tr.extend(run(&mut e, 0, 8, 400));
        let at = |t: u64| tr.iter().find(|(x, _)| *x == t).unwrap().1.clone();
        assert_eq!(at(0), s(&["Key:ControlLeft", "Key:KeyC"]));
        assert_eq!(at(28), s(&["Key:ControlLeft", "Key:KeyC"]));
        assert!(at(32).is_empty());
        assert!(at(128).is_empty());
        assert_eq!(at(132), s(&["Key:KeyV"]));
        assert!(at(160).is_empty());
        assert!(!ever(&tr, "R4"));
        assert!(e.macros.is_empty());
    }

    #[test]
    fn macro_not_restarted_while_running() {
        let a = Activator { steps: vec![Step::Tap("Key:KeyX".into()), Step::Wait(200)], ..Default::default() };
        let mut e = engine(vec![bind("R4", 0, vec![a])], vec![]);
        e.update(bit("R4"), 0);
        e.update(0, 10);
        e.update(bit("R4"), 50);
        e.update(0, 60);
        assert_eq!(e.macros.len(), 1);
        e.update(0, 240);
        assert_eq!(at(&mut e, bit("R4"), 250), s(&["Key:KeyX"]));
        assert_eq!(e.macros.len(), 1);
    }

    #[test]
    fn profile_switch_fires_once() {
        let mut e = engine(vec![bind("L4", 0, vec![act(When::Long, Style::Hold, &["Profile:3"])])], vec![]);
        let mut fired = Vec::new();
        for t in (0..1000).step_by(4) {
            if let Some(p) = e.update(bit("L4"), t).profile {
                fired.push((t, p));
            }
        }
        assert_eq!(fired, vec![(400, 2)]);
        assert!(e.pc_targets().is_empty() && e.pad_buttons() == 0);
    }

    #[test]
    fn reset_releases_everything() {
        let binds = vec![
            bind("L3", 0, vec![act(When::Press, Style::Toggle, &["Key:ShiftLeft", "Layer:1"])]),
            bind("R5", 0, vec![act(When::Press, Style::Turbo, &["A"])]),
            bind("R4", 0, vec![Activator { steps: vec![Step::Down("Key:KeyW".into()), Step::Wait(5000)], ..Default::default() }]),
        ];
        let mut e = engine(binds, vec![]);
        e.update(bit("L3"), 0);
        e.update(bit("R5") | bit("R4") | bit("X"), 100);
        assert!(!e.held().is_empty());
        assert_eq!(e.layer, 1);
        e.reset();
        assert!(e.held().is_empty());
        assert_eq!(e.layer, 0);
        // Buttons still held after reset are treated as new presses, toggles start off.
        assert!(at(&mut e, 0, 200).is_empty());
        assert_eq!(at(&mut e, bit("X"), 300), s(&["X"]));
    }

    #[test]
    fn editing_bindings_while_held_does_not_strand_outputs() {
        let mut e = engine(vec![bind("L4", 0, vec![act(When::Press, Style::Hold, &["Key:KeyA"])])], vec![]);
        assert_eq!(at(&mut e, bit("L4"), 0), s(&["Key:KeyA"]));
        e.set_actions(ActionSet::default());
        assert_eq!(e.held(), s(&["Key:KeyA"]));
        assert!(at(&mut e, 0, 100).is_empty());
        assert_eq!(at(&mut e, bit("L4"), 200), s(&["L4"]));
    }

    #[test]
    fn analog_trigger_passthrough_follows_layer() {
        let binds = vec![
            bind("L5", 0, vec![act(When::Press, Style::Hold, &["Layer:1"])]),
            bind("LeftTriggerClick", 1, vec![act(When::Press, Style::Hold, &["Mouse:Right"])]),
        ];
        let mut e = engine(binds, vec![]);
        e.update(0, 0);
        assert!(e.analog_passthrough(Button::LeftTriggerClick));
        e.update(bit("L5"), 10);
        assert!(!e.analog_passthrough(Button::LeftTriggerClick));
        assert!(e.analog_passthrough(Button::RightTriggerClick));
        // A reset drops the layer but keeps the bindings.
        e.reset();
        assert!(e.analog_passthrough(Button::LeftTriggerClick));
        e.update(bit("L5"), 20);
        assert!(!e.analog_passthrough(Button::LeftTriggerClick));
    }

    // ---------- Latch + "Window control" preset ----------

    #[test]
    fn latch_validation_and_base_layer_behaviour() {
        let latch = |outs: &[&str]| act(When::Press, Style::Latch, outs);
        assert!(check_binding(&bind("A", 1, vec![latch(&["Layer:2"])])).is_err());
        assert!(check_binding(&bind("A", 1, vec![latch(&["Profile:2"])])).is_err());
        check_binding(&bind("A", 1, vec![latch(&["Key:AltLeft"]), act(When::Press, Style::Hold, &["Key:Tab"])])).unwrap();
        assert_eq!(serde_json::to_value(Style::Latch).unwrap(), "latch");
        // On the base layer a latch is a plain hold.
        let mut e = engine(vec![bind("A", 0, vec![latch(&["Key:AltLeft"])])], vec![]);
        assert_eq!(at(&mut e, bit("A"), 0), s(&["Key:AltLeft"]));
        assert!(at(&mut e, 0, 100).is_empty());
    }

    #[test]
    fn window_preset_bindings_validate() {
        for (hold, side) in WINDOW_HOLD_BUTTONS {
            for layer in 1..=MAX_LAYER {
                let p = window_preset(hold, layer).unwrap();
                assert_eq!(p.hold, hold);
                for b in &p.bindings {
                    check_binding(b).unwrap_or_else(|e| panic!("{hold}/{layer} {}: {e}", b.from));
                    assert_eq!(b.layer, if b.from == hold { 0 } else { layer }, "{}", b.from);
                    for a in &b.activators {
                        for o in a.outputs.iter().filter(|o| o.starts_with("Key:")) {
                            assert!(vpad::Target::parse(o).is_some(), "{o} must be sendable");
                        }
                    }
                }
                // One binding per button, every bound button has a row, and the side paddle moves windows.
                let mut froms: Vec<&str> = p.bindings.iter().map(|b| b.from.as_str()).collect();
                froms.sort();
                let n = froms.len();
                froms.dedup();
                assert_eq!(froms.len(), n);
                for b in &p.bindings {
                    assert!(p.rows.iter().any(|r| r.button == b.from), "{} has no row", b.from);
                }
                assert!(p.rows.iter().any(|r| r.button == side && r.keys == "Win+Shift+Right"));
                let mut set = ActionSet::default();
                set.apply_preset(&p);
                assert_eq!(ActionSet::parse(&serde_json::to_string(&set).unwrap()).unwrap(), set);
            }
        }
        // The Win key is the extended scan code E0 5B (what a real keyboard sends).
        assert_eq!(vpad::kbm::Key::from_code("MetaLeft"), Some(vpad::kbm::Key::Scan { code: 0x5B, extended: true }));
        assert!(window_preset("A", 1).is_err());
        assert!(window_preset("L4", 0).is_err());
        assert!(window_preset("L4", 4).is_err());
    }

    #[test]
    fn window_preset_runs_in_the_engine() {
        let p = window_preset("L4", 1).unwrap();
        let mut set = ActionSet::default();
        set.apply_preset(&p);
        let mut e = Engine::new(set);
        let l4 = bit("L4");

        // Not held: the D-pad is the D-pad.
        assert_eq!(at(&mut e, bit("DpadLeft"), 0), s(&["DpadLeft"]));
        e.update(0, 100);
        // Held: snap left, Win pressed first.
        e.update(l4, 200);
        assert_eq!(e.layer, 1);
        assert_eq!(at(&mut e, l4 | bit("DpadLeft"), 210), s(&["Key:MetaLeft", "Key:ArrowLeft"]));
        assert!(at(&mut e, l4, 300).is_empty());
        assert_eq!(at(&mut e, l4 | bit("Rb"), 310), s(&["Key:MetaLeft", "Key:ControlLeft", "Key:ArrowRight"]));
        e.update(l4, 400);

        // Alt+Tab: Alt goes down with the first Tab and stays down across taps of A and B.
        assert_eq!(at(&mut e, l4 | bit("A"), 500), s(&["Key:AltLeft", "Key:Tab"]));
        assert_eq!(at(&mut e, l4, 600), s(&["Key:AltLeft"]));
        assert_eq!(at(&mut e, l4 | bit("A"), 700), s(&["Key:AltLeft", "Key:Tab"]));
        e.update(l4, 800);
        assert_eq!(at(&mut e, l4 | bit("B"), 900), s(&["Key:AltLeft", "Key:ShiftLeft", "Key:Tab"]));
        assert_eq!(at(&mut e, l4, 1000), s(&["Key:AltLeft"]));
        // Letting go of L4 lets go of Alt (which picks the window) and leaves the layer.
        assert!(at(&mut e, 0, 1100).is_empty());
        assert_eq!(e.layer, 0);
        assert_eq!(at(&mut e, bit("A"), 1200), s(&["A"]), "A is A again");
        e.update(0, 1300);

        // View: a long press shows the desktop; a short press is still View.
        let mut tr = run(&mut e, l4, 1400, 1420);
        tr.extend(run(&mut e, l4 | bit("View"), 1420, 1900));
        assert!(ever(&tr, "Key:KeyD") && ever(&tr, "Key:MetaLeft") && !ever(&tr, "View"));
        run(&mut e, l4, 1900, 2000);
        run(&mut e, l4 | bit("View"), 2000, 2100);
        let tr = run(&mut e, l4, 2100, 2200);
        assert!(ever(&tr, "View") && !ever(&tr, "Key:KeyD"));
    }

    #[test]
    fn applying_a_preset_replaces_only_its_layer_and_hold_button() {
        let mut set = set(
            vec![
                bind("L4", 0, vec![act(When::Press, Style::Hold, &["Key:Space"])]),
                bind("R4", 0, vec![act(When::Press, Style::Hold, &["Key:KeyE"])]),
                bind("Steam", 1, vec![act(When::Press, Style::Hold, &["Key:F1"])]),
                bind("A", 2, vec![act(When::Press, Style::Hold, &["Key:F2"])]),
            ],
            vec![
                Chord { buttons: s(&["L4", "R4"]), layer: 0, window_ms: None, action: act(When::Press, Style::Hold, &["Key:F3"]) },
                Chord { buttons: s(&["A", "B"]), layer: 1, window_ms: None, action: act(When::Press, Style::Hold, &["Key:F4"]) },
            ],
        );
        let p = window_preset("L4", 1).unwrap();
        let (binds, chords) = set.preset_conflicts(&p);
        assert_eq!(binds.iter().map(|b| (b.from.as_str(), b.layer)).collect::<Vec<_>>(), vec![("L4", 0), ("Steam", 1)]);
        assert_eq!(chords.len(), 1);
        set.apply_preset(&p);
        assert_eq!(set.binding("L4", 0).unwrap().activators[0].outputs, s(&["Layer:1"]));
        assert!(set.binding("R4", 0).is_some() && set.binding("A", 2).is_some());
        assert!(set.binding("Steam", 1).is_none());
        assert_eq!(set.chords.len(), 1, "base chord kept, layer-1 chord replaced");
        assert_eq!(set.bindings.len(), 2 + p.bindings.len());
    }

    // ------------------------------------------------------------ sound outputs

    /// Runs `steps` of (field, from, to) and returns (time, id) for every sound (without its
    /// `Sound:` prefix) and shortcut fired.
    fn sounds(e: &mut Engine, steps: &[(u32, u64, u64)]) -> Vec<(u64, String)> {
        let mut out = Vec::new();
        for &(field, t0, t1) in steps {
            let mut t = t0;
            while t < t1 {
                let tick = e.update(field, t);
                out.extend(tick.sounds.iter().chain(&tick.shortcuts).map(|o| (t, o.strip_prefix("Sound:").unwrap_or(o).to_string())));
                t += 4;
            }
        }
        out
    }

    #[test]
    fn sound_targets_parse_serialize_and_validate() {
        let text = r#"{"version":2,"bindings":[{"from":"A","activators":[{"outputs":["Sound:s18f2a-1"]}]}],
            "chords":[{"buttons":["R4","L4"],"window_ms":120,"action":{"outputs":["Sound:boom_2"]}}]}"#;
        let set = ActionSet::parse(text).unwrap();
        assert!(check_binding(&set.bindings[0]).is_ok());
        assert!(check_chord(&set.chords[0]).is_ok());

        assert_eq!(classify("Sound:abc"), Some(Output::Sound("abc")));
        assert_eq!(classify("Jingle:low_battery"), Some(Output::Jingle("low_battery")));
        for bad in ["Sound:", "Sound:../x", "Sound:a b", "Sound:a/b", "Jingle:", "Jingle:a.b"] {
            assert_eq!(classify(bad), None, "{bad}");
        }
        let bad = |a: Activator| check_binding(&bind("A", 0, vec![a])).is_err();
        assert!(bad(act(When::Press, Style::Turbo, &["Sound:x"])), "no turbo sounds");
        assert!(bad(act(When::Press, Style::Turbo, &["Jingle:ping"])), "no turbo jingles");
        assert!(bad(act(When::Press, Style::Latch, &["Sound:x"])), "no latched sounds");
        let mut m = act(When::Press, Style::Hold, &[]);
        m.steps = vec![Step::Tap("Sound:x".into())];
        assert!(bad(m), "no sounds in macros");
        // A sound is never sent as a key or pad button.
        let mut e = engine(vec![bind("A", 0, vec![act(When::Press, Style::Hold, &["Sound:x"])])], vec![]);
        let tr = run(&mut e, bit("A"), 0, 100);
        assert!(tr.iter().all(|(_, h)| h.is_empty()), "A is consumed, nothing held");
    }

    #[test]
    fn sound_fires_once_per_press_not_while_held_or_on_release() {
        let mut e = engine(vec![bind("A", 0, vec![act(When::Press, Style::Hold, &["Sound:x"])])], vec![]);
        let fired = sounds(&mut e, &[(bit("A"), 0, 1000), (0, 1000, 1100), (bit("A"), 1100, 1200), (0, 1200, 1300)]);
        assert_eq!(fired, vec![(0, "x".to_string()), (1100, "x".to_string())]);
        // Rapid presses each retrigger (even inside the 50 ms minimum pulse).
        let mut e = engine(vec![bind("A", 0, vec![act(When::Press, Style::Hold, &["Sound:x"])])], vec![]);
        let fired = sounds(&mut e, &[(bit("A"), 0, 8), (0, 8, 16), (bit("A"), 16, 24), (0, 24, 32)]);
        assert_eq!(fired.len(), 2);
        // Toggle: only when switched on.
        let mut e = engine(vec![bind("A", 0, vec![act(When::Press, Style::Toggle, &["Sound:x"])])], vec![]);
        let fired = sounds(&mut e, &[(bit("A"), 0, 20), (0, 20, 100), (bit("A"), 100, 120), (0, 120, 200)]);
        assert_eq!(fired, vec![(0, "x".to_string())]);
        // Long press: only after the hold time, once.
        let mut e = engine(vec![bind("A", 0, vec![act(When::Long, Style::Hold, &["Sound:y"])])], vec![]);
        let fired = sounds(&mut e, &[(bit("A"), 0, 1000), (0, 1000, 1100)]);
        assert_eq!(fired, vec![(400, "y".to_string())]);
        // Jingles fire the same way, with their prefix.
        let mut e = engine(vec![bind("B", 0, vec![act(When::Press, Style::Hold, &["Jingle:ping"])])], vec![]);
        let fired = sounds(&mut e, &[(bit("B"), 0, 500), (0, 500, 600)]);
        assert_eq!(fired, vec![(0, "Jingle:ping".to_string())]);
    }

    #[test]
    fn sound_on_a_chord_any_order_no_double_fire() {
        let chord = Chord { buttons: s(&["L4", "R4"]), layer: 0, window_ms: Some(100), action: act(When::Press, Style::Hold, &["Sound:boom"]) };
        let binds = vec![bind("L4", 0, vec![act(When::Press, Style::Hold, &["Sound:l4"])])];
        let one = |t| vec![(t, "boom".to_string())];
        for (first, second) in [("L4", "R4"), ("R4", "L4")] {
            let mut e = engine(binds.clone(), vec![chord.clone()]);
            let fired = sounds(&mut e, &[
                (bit(first), 0, 40),
                (bit(first) | bit(second), 40, 800), // held: no repeats
                (bit(first), 800, 900),             // let go of one: nothing
                (0, 900, 1000),                     // let go of both: nothing
            ]);
            assert_eq!(fired, one(40), "{first} then {second}");
        }
        // Simultaneous press.
        let mut e = engine(binds.clone(), vec![chord.clone()]);
        assert_eq!(sounds(&mut e, &[(bit("L4") | bit("R4"), 0, 300), (0, 300, 400)]), one(0));
        // Chord consumes L4: its own sound never plays, also not on release.
        let mut e = engine(binds.clone(), vec![chord.clone()]);
        let fired = sounds(&mut e, &[(bit("L4"), 0, 20), (bit("L4") | bit("R4"), 20, 200), (bit("R4"), 200, 300), (0, 300, 400)]);
        assert!(fired.iter().all(|(_, id)| id == "boom") && fired.len() == 1);
        // Pressing again fires again.
        let fired = sounds(&mut e, &[(bit("L4") | bit("R4"), 400, 500), (0, 500, 600)]);
        assert_eq!(fired, one(400));
        // Too far apart: L4 alone plays its own sound once, no chord.
        let mut e = engine(binds.clone(), vec![chord.clone()]);
        let fired = sounds(&mut e, &[(bit("L4"), 0, 200), (bit("L4") | bit("R4"), 200, 400), (0, 400, 500)]);
        assert_eq!(fired, vec![(100, "l4".to_string())], "L4's press goes ahead when its window runs out");
        // A quick tap of L4 alone still plays its sound.
        let mut e = engine(binds, vec![chord]);
        let fired = sounds(&mut e, &[(bit("L4"), 0, 20), (0, 20, 200)]);
        assert_eq!(fired, vec![(20, "l4".to_string())]);
    }

    #[test]
    fn sound_on_a_layer_combo() {
        // Hold L4 (layer 1) then press A: A's layer-1 sound; A alone does its base thing.
        let binds = vec![
            bind("L4", 0, vec![act(When::Press, Style::Hold, &["Layer:1"])]),
            bind("A", 1, vec![act(When::Press, Style::Hold, &["Sound:combo"])]),
        ];
        let mut e = engine(binds, vec![]);
        let fired = sounds(&mut e, &[(bit("A"), 0, 50), (0, 50, 100), (bit("L4"), 100, 200), (bit("L4") | bit("A"), 200, 400), (bit("L4"), 400, 500), (0, 500, 600)]);
        assert_eq!(fired, vec![(200, "combo".to_string())]);
    }

    // ------------------------------------------------------------ OS shortcuts

    #[test]
    fn shortcuts_fire_once_and_are_never_held() {
        assert_eq!(classify("Sys:SnapLeft"), Some(Output::Shortcut("Sys:SnapLeft")));
        assert_eq!(classify("Url:https://example.com"), Some(Output::Shortcut("Url:https://example.com")));
        assert_eq!(classify(r#"Run:["/usr/bin/foot","-e","htop"]"#), Some(Output::Shortcut(r#"Run:["/usr/bin/foot","-e","htop"]"#)));
        for bad in ["Sys:Nope", "Url:ftp://x.y", "Url:example.com", "Run:", "Run:[]"] {
            assert_eq!(classify(bad), None, "{bad}");
        }
        let bad = |a: Activator| check_binding(&bind("A", 0, vec![a])).is_err();
        assert!(bad(act(When::Press, Style::Turbo, &["Sys:VolumeUp"])), "no turbo shortcuts");
        assert!(bad(act(When::Press, Style::Latch, &["Url:https://a.b"])), "no latched shortcuts");
        let mut m = act(When::Press, Style::Hold, &[]);
        m.steps = vec![Step::Tap("Sys:Lock".into())];
        assert!(bad(m), "no shortcuts in macros");
        assert!(!bad(act(When::Long, Style::Hold, &["Sys:SnapLeft"])));
        // Held for a second: fires once at the press, nothing is held, nothing on release.
        let mut e = engine(vec![bind("A", 0, vec![act(When::Press, Style::Hold, &["Sys:SnapLeft"])])], vec![]);
        let steps = [(bit("A"), 0, 1000), (0, 1000, 1100), (bit("A"), 1100, 1200), (0, 1200, 1300)];
        assert_eq!(sounds(&mut e, &steps), vec![(0, "Sys:SnapLeft".to_string()), (1100, "Sys:SnapLeft".to_string())]);
        e.reset();
        assert!(steps.iter().all(|&(field, t0, t1)| run(&mut e, field, t0, t1).iter().all(|(_, h)| h.is_empty())));
    }

    #[test]
    fn a_games_bindings_layer_over_the_profile() {
        let p = |o: &str| Activator::press(s(&[o]));
        let profile = set(
            vec![bind("A", 0, vec![p("Key:Space")]), bind("B", 0, vec![p("Key:KeyE")]), bind("B", 1, vec![p("Key:KeyQ")])],
            vec![Chord { buttons: s(&["A", "B"]), layer: 0, window_ms: None, action: p("Key:Tab") }],
        );
        // The game changes A (override wins), sets X (new), and leaves B alone (falls through).
        let game = vec![bind("A", 0, vec![p("Key:KeyF")]), bind("X", 0, vec![p("Mouse:Left")]), bind("Y", 0, vec![])];
        let merged = profile.layered(&game);
        assert_eq!(merged.binding("A", 0).unwrap().activators, vec![p("Key:KeyF")], "the game's binding wins");
        assert_eq!(merged.binding("B", 0).unwrap().activators, vec![p("Key:KeyE")], "unset buttons fall through");
        assert_eq!(merged.binding("B", 1).unwrap().activators, vec![p("Key:KeyQ")], "other layers stay the profile's");
        assert_eq!(merged.binding("X", 0).unwrap().activators, vec![p("Mouse:Left")]);
        assert!(merged.binding("Y", 0).is_none(), "an empty game binding changes nothing");
        assert_eq!(merged.chords, profile.chords, "chords stay the profile's");
        assert_eq!(profile.binding("A", 0).unwrap().activators, vec![p("Key:Space")], "the profile itself is unchanged");
        // Resetting (removing the game's binding) gives the profile's back.
        let reset = profile.layered(&game[1..]);
        assert_eq!(reset.binding("A", 0).unwrap().activators, vec![p("Key:Space")]);
        assert_eq!(profile.layered(&[]), profile);
        // The engine runs the merged set: A now presses F (without the chord, which would hold A back).
        let mut e = Engine::new(ActionSet { chords: Vec::new(), ..merged });
        e.update(bit("A"), 0);
        assert_eq!(e.held(), s(&["Key:KeyF"]));
    }
}
