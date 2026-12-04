// Controller page, Buttons tab: the live 3D controller, the remap list and the remap flow. Also
// owns the status chip in the top bar and the PC output / virtual controller switches.
// The "What kind of press?" panel, the layer picker, the ready-made layouts and the sentences
// come from features/actions.js (window.ActionsUI, loaded after this file).
// Rust side: features/remap.rs (bindings), pad.rs (virtual controller), reader.rs ("controller").
//
// Game scope: the page can be scoped to one game, by Steam + Y in a game with Game mode on
// (features/ingame.rs: the Studio comes to the front holding the game's controller) or by "Edit
// this game's buttons" on the Games page. Then every remap made here is that game's only: the
// edit commands get the game and Rust saves it in the game's own remaps (games/buttons.rs), never
// the profile. The model and the list show what the buttons do in the game (its own changes on
// top of the profile's), game changes tinted on the model and marked "This game" in the list.
// Chords and ready-made layouts stay the profile's, so they are left out. Controller only: the
// next press is the button to change, then the outputs are picked with the D-pad and A
// (controller navigation is on while scoped, whatever the setting), B cancels, and B again (or
// the combo) goes back to the game.
const { invoke, listen, $, toast, esc } = Studio;

const pane = $("remap-view");
let UI = null;             // window.ActionsUI, once actions.js has run
let catalog = {};          // id -> { label, touch }
let actionSet = { version: 2, bindings: [], chords: [] };
let held = new Set();      // buttons and touch sensors held right now
let buttonHeld = false;    // at least one of them is a button
let lastState = null;      // the last "controller" event
let stale = false;         // the list or the 3D states changed while the page was hidden
let padActive = false;     // virtual controller plugged in
let editLayer = 0;         // layer new remaps are saved on (0 = base)
let liveLayer = 0;         // layer the engine is on right now

// Remap flow:
//   idle -> pickSource -> (release) -> pickTarget -> idle
//   (chord kind: pickTarget takes the partner button first, then the target)
// "waitRelease" makes sure the source press isn't also taken as the target.
let mode = "idle";
let source = null;
let waitRelease = false;
let panel = null;          // ActionsUI panel ("What kind of press?")
let layerPicker = null;
let presets = null;        // "Ready-made layouts" (Window control preset)
let pendingMods = [];      // modifier keys held while picking a key target

// Game scope (see the top). null = the profile, as usual. Otherwise
//   { id, name, remote, data, mode }  data: GameButtons from Rust (null = not in the games list)
//   mode "game": edits go to the game's own remaps; "full": the game is on with a full copy of a
//   profile, which is what the page edits anyway; "none": nothing can be changed for it here.
let scope = null;
let combo = "Y";           // Steam + this button (Settings), null = off

const label = (id) => catalog[id]?.label ?? id;
// "L4 (back, left upper)" -> "L4"
const shortLabel = (id) => label(id).replace(/\s*\(.*\)$/, "");
const isButton = (id) => !catalog[id]?.touch;
const isPcTarget = (to) => to.startsWith("Key:") || to.startsWith("Mouse:");
const isPadOutput = (o) => !!catalog[o];
const line = ({ lead, target }) => `${lead} → ${target}`;
const sentence = (from, a) => line(UI.describe(from, a, shortLabel));

function bindingFor(id, layer = editLayer) {
  return actionSet.bindings.find((b) => b.from === id && b.layer === layer)
    ?? (layer ? actionSet.bindings.find((b) => b.from === id && b.layer === 0) : undefined);
}

const inGame = () => scope?.mode === "game";
/** True when binding `b` (from the merged set) is the game's own change, not the profile's. */
const isOwn = (b) => !!b && inGame() && scope.data.bindings.some((g) => g.from === b.from && g.layer === b.layer);
const profileBinding = (id, layer) => scope?.data?.profile_actions.bindings.find((b) => b.from === id && b.layer === layer);
const comboText = () => (combo ? `Steam + ${combo}` : "Back to game");

// ---------- Rendering ----------

/** Gives the 3D view every button's state. */
function render() {
  if (!window.Controller3D) return;
  const actsAs = new Set();
  for (const id of held) {
    for (const a of bindingFor(id, liveLayer)?.activators ?? []) for (const o of a.outputs ?? []) if (isPadOutput(o)) actsAs.add(o);
  }
  const states = {};
  for (const id of Object.keys(catalog)) {
    const b = bindingFor(id);
    const touch = catalog[id].touch;
    states[id] = {
      pressed: held.has(id) && !touch,
      touched: held.has(id) && touch,
      actsAs: actsAs.has(id),
      selected: id === source || id === panel?.partner,
      bound: !!b,
      game: isOwn(b),
      label: (inGame() && b ? (isOwn(b) ? "This game: " : "Profile: ") : "") + (b ? b.activators.map((a) => sentence(id, a)).join("; ") : label(id)),
    };
  }
  window.Controller3D.update(states);
}

function promptFor() {
  const s = `<b>${shortLabel(source)}</b>`;
  const tail = "Press a controller button, a key (or a combo like Ctrl+Z), or pick a mouse button.";
  switch (panel.kind) {
    case "long": return `What should holding ${s} do? ${tail}`;
    case "double": return `What should a double tap of ${s} do? ${tail}`;
    case "toggle": return `What should ${s} switch on and off? ${tail}`;
    case "turbo": return `What should ${s} repeat while held? ${tail}`;
    case "chord": return panel.partner
      ? `What should ${s} + <b>${shortLabel(panel.partner)}</b> together do? ${tail}`
      : `Press the other button that goes with ${s}.`;
    case "macro": return `Build the macro ${s} plays, then save it.`;
    case "layer": return `Pick the layer ${s} switches to, then save.`;
    default: return scope
      ? `What should ${s} do${inGame() ? " in this game" : ""}? Pick it below with the D-pad and A, press a key, or click a button on the model. B cancels.`
      : `Step 2 of 2: what should ${s} do? ${tail}`;
  }
}

function renderPrompt() {
  const text = $("prompt-text");
  const picking = mode === "pickTarget" && (panel.capturesTarget || panel.kind === "macro");
  $("prompt").classList.toggle("active", mode !== "idle");
  // In game scope the target is picked with the D-pad and A (controller navigation), once the
  // button being changed is let go; without it every press would be taken as the target.
  $("prompt").classList.toggle("navigable", !!scope && mode === "pickTarget" && !waitRelease);
  $("remap-btn").hidden = mode !== "idle";
  $("remap-btn").disabled = scope?.mode === "none";
  $("cancel-btn").hidden = mode === "idle";
  $("mouse-targets").hidden = !!scope || !picking;
  $("game-targets").hidden = !scope || !picking;
  $("game-reset").hidden = !(inGame() && mode === "pickTarget" && isOwn(bindingFor(source)));
  panel.show(mode === "pickTarget");
  // Don't let remapped keys fire while we're listening for a target.
  invoke("set_output_paused", { paused: mode !== "idle" });
  if (mode === "idle") {
    text.textContent = !scope ? "Press any button to see it light up."
      : scope.mode === "none" ? "Nothing can be changed for this game here yet (see above)."
      : "Click a button on the model, or press A on Remap a button and then the button you want to change.";
  } else if (mode === "pickSource") {
    text.innerHTML = scope
      ? `Press (or click) the button you want to <b>change</b>${inGame() ? " in this game" : ""}${editLayer ? ` on layer ${editLayer}` : ""}. It does nothing else.`
      : `Step 1 of 2: press (or click) the button you want to <b>change</b>${editLayer ? ` on layer ${editLayer}` : ""}.`;
  } else {
    let now = "";
    if (inGame() && panel.kind === "press") {
      const b = bindingFor(source);
      now = ` Now: ${b ? b.activators.map((a) => esc(UI.describe(source, a, shortLabel).target)).join("; ") : "itself"}${isOwn(b) ? " (this game)" : ""}.`;
    }
    text.innerHTML = promptFor() + now;
  }
}

// Common keys as chips, so a key can be picked with the controller alone (game scope).
const KEYS = ["Space", "Enter", "Escape", "Tab", "ShiftLeft", "ControlLeft", "AltLeft", "Backspace", "KeyE", "KeyF", "KeyQ", "KeyR",
  "KeyG", "KeyC", "KeyV", "KeyM", "KeyI", "KeyJ", "Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "F5", "F9",
  "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"];
const MOUSE = [["Left", "Left click"], ["Right", "Right click"], ["Middle", "Middle click"], ["Back", "Back"], ["Forward", "Forward"],
  ["WheelUp", "Scroll up"], ["WheelDown", "Scroll down"]];

/** Game scope's target picker: controller buttons, mouse buttons and common keys as chips. */
function renderTargets() {
  const box = $("game-targets");
  box.innerHTML = "";
  const row = (name, chips) => {
    const r = document.createElement("div");
    r.className = "act-row";
    r.innerHTML = `<span>${name}</span>`;
    for (const [out, text] of chips) {
      const b = document.createElement("button");
      b.type = "button";
      b.className = "act-chip-btn";
      b.dataset.t = out;
      b.textContent = text;
      r.append(b);
    }
    box.append(r);
  };
  row("Controller button", Object.keys(catalog).filter((id) => isButton(id) && id !== "Steam").map((id) => [id, shortLabel(id)]));
  row("Mouse", MOUSE.map(([m, t]) => [`Mouse:${m}`, t]));
  row("Key", KEYS.map((k) => [`Key:${k}`, UI.keyName(k)]));
}

const removers = new WeakMap(); // list row -> [command, arguments] of its Remove button

function renderBindings() {
  const list = $("bindings");
  list.innerHTML = "";
  $("bindings-empty").hidden = actionSet.bindings.length + actionSet.chords.length > 0;
  const missing = (a) => (a.outputs ?? []).some(UI.isMissingSound);
  // In game scope rows say where they come from, only the game's own can be reset (to the
  // profile's), and the profile's can't be removed from here.
  const game = inGame(), locked = scope && scope.mode !== "full";
  // One row: "lead → target [Remove]"; `note` says why a dimmed row does nothing. `own`: in game
  // scope, true for the game's own change (false = the profile's).
  const row = (text, note, remove, own) => {
    const li = document.createElement("li");
    li.className = `${note ? "sentence pad-target" : "sentence"}${own ? " own" : ""}`;
    li.innerHTML = `<span class="from"></span><span class="arrow">→</span><span class="to"></span>`;
    li.firstChild.textContent = text.lead;
    li.children[2].textContent = text.target;
    if (game) li.insertAdjacentHTML("beforeend", `<span class="src">${own ? "This game" : "Profile"}</span>`);
    if (remove && (!locked || own)) li.insertAdjacentHTML("beforeend", `<button>${own ? "Reset to profile" : "Remove"}</button>`);
    li.title = line(text) + note + (game && !own ? ". From your profile: press or click the button to change it for this game." : "");
    removers.set(li, remove);
    list.append(li);
  };
  const layered = actionSet.bindings.some((b) => b.layer > 0) || actionSet.chords.some((c) => c.layer > 0);
  for (const layer of [0, 1, 2, 3]) {
    const binds = actionSet.bindings.filter((b) => b.layer === layer);
    const chords = actionSet.chords.filter((c) => c.layer === layer);
    if (!binds.length && !chords.length) continue;
    if (layered) {
      const h = document.createElement("li");
      h.className = "layer-head";
      h.textContent = layer ? `Layer ${layer}${liveLayer === layer ? " (on now)" : ""}` : "Base layer";
      list.append(h);
    }
    for (const b of binds) {
      const own = isOwn(b);
      b.activators.forEach((a, i) => {
        const pad = !padActive && (a.outputs ?? []).some(isPadOutput) && !(a.outputs ?? []).some(isPcTarget);
        const rest = b.activators.filter((_, j) => j !== i);
        row(UI.describe(b.from, a, shortLabel),
          missing(a) ? " (that sound was deleted, so this does nothing)" : pad ? " (turn on the virtual controller so games see this)" : "",
          // A game's change is reset as a whole (once, on its first row).
          own ? (i ? null : ["remove_action", { from: b.from, layer: b.layer }])
            : rest.length ? ["set_action", { binding: { from: b.from, layer: b.layer, activators: rest } }] : ["remove_action", { from: b.from, layer: b.layer }],
          own);
      });
    }
    for (const c of chords) {
      row(UI.describeChord(c, shortLabel), missing(c.action) ? " (that sound was deleted, so this does nothing)" : "",
        ["remove_chord", { buttons: c.buttons, layer: c.layer }], false);
    }
  }
}

/** Redraws the list and the 3D states. While the page is hidden that waits until it is shown. */
function refresh() {
  stale = pane.hidden;
  if (stale) return;
  renderBindings();
  render();
}

/** Runs a command that answers with the new binding set. False (and a toast) when it failed.
 *  In game scope button edits carry the game, so Rust saves them for that game only. */
async function change(cmd, args, failed) {
  const game = inGame() && (cmd === "set_action" || cmd === "remove_action");
  try {
    actionSet = await invoke(cmd, game ? { ...args, game: scope.id } : args);
    if (game) await loadScope(); // which buttons are the game's own now
    return true;
  } catch (e) {
    toast(`${failed}: ${e}`);
    return false;
  }
}

// ---------- Remap flow ----------

function setMode(next) {
  mode = next;
  if (next !== "pickTarget") {
    source = null;
    panel.reset();
    pendingMods = [];
  }
  renderPrompt();
  render();
  if (!scope || pane.hidden) return;
  // Controller users: the first output (the kinds of press are just above), or Remap a button.
  if (next === "pickTarget") {
    renderTargets();
    $("game-targets").querySelector("button")?.focus({ preventScroll: true });
  } else if (next === "idle") $("remap-btn").focus({ preventScroll: true });
}

function startRemap() {
  // Ignore anything already held when the button was clicked.
  waitRelease = buttonHeld;
  setMode("pickSource");
}

async function save(outputs) {
  const a = panel.build(outputs);
  const at = { from: source, layer: editLayer };
  let call, done;
  if (panel.kind === "chord") {
    const buttons = [source, panel.partner];
    call = ["set_chord", { chord: { buttons, layer: editLayer, window_ms: panel.chordMs, action: a } }];
    done = `Saved: ${line(UI.describeChord({ buttons, action: a }, shortLabel))}.`;
  } else if (panel.kind === "press" && a.on === "press" && outputs.length === 1 && outputs[0] === source && !(inGame() && profileBinding(source, editLayer))) {
    // Picking the button itself puts it back to normal (on this layer). In a game whose profile
    // remaps the button, it is saved as itself instead, so it works as itself in that game.
    call = ["remove_action", at];
    done = inGame() ? `${shortLabel(source)} does what the profile says in this game.` : `${shortLabel(source)} is back to normal.`;
  } else {
    // A new activator replaces the one with the same "when" (a new long press replaces the old
    // long press; plain, toggle, turbo, macro and layer all replace the plain press).
    const old = actionSet.bindings.find((b) => b.from === source && b.layer === editLayer)?.activators ?? [];
    call = ["set_action", { binding: { ...at, activators: [...old.filter((x) => (x.on ?? "press") !== a.on), a] } }];
    done = `Saved${inGame() ? " for this game" : ""}: ${sentence(source, a)}.`;
  }
  if (!(await change(...call, "Couldn't save"))) return;
  toast(done);
  renderBindings();
  setMode("idle");
}

/** A target was picked: a controller button, a key combo, a mouse button or a profile switch. */
function pickOutputs(outputs) {
  if (mode !== "pickTarget") return;
  outputs = outputs.slice(-4);
  if (panel.kind === "macro") {
    if (!outputs.some((o) => /^(Profile|Sound|Jingle|Sys|Url|Run):/.test(o))) panel.addTap(outputs);
  } else if (panel.capturesTarget) save(outputs);
}

function choose(id) {
  if (catalog[id]?.touch && mode !== "idle") {
    toast("Touch sensors can't be remapped here yet. Pick a button you press.");
    return;
  }
  if (scope && id === "Steam" && mode === "pickSource") {
    toast("Steam starts the Studio's button combos, so it can't be changed for a game.");
    return;
  }
  if (mode === "pickSource") {
    source = id;
    // Game scope: a click leaves nothing to wait for, so the picker can be navigated at once.
    waitRelease = scope ? buttonHeld : true;
    setMode("pickTarget");
  } else if (mode === "pickTarget") {
    waitRelease = true;
    if (panel.kind !== "chord" || panel.partner) pickOutputs([id]);
    else if (id !== source) {
      panel.partner = id;
      renderPrompt();
      render();
    }
  }
}

// ---------- Game scope ----------

/** Fetches the scoped game's remaps and shows what its buttons do. */
async function loadScope() {
  if (!scope) return;
  let data = null;
  if (scope.id) {
    try { data = await invoke("get_game_buttons", { game: scope.id }); } catch (e) { toast(String(e)); }
  }
  if (!scope) return; // ended meanwhile
  scope.data = data;
  if (data?.game_name) scope.name = data.game_name;
  scope.mode = !data ? "none" : !data.full ? "game" : data.playing ? "full" : "none";
  actionSet = inGame() ? data.merged : await invoke("get_actions");
  renderScope();
  refresh();
  renderPrompt();
}

/** Scopes the page to a game (`remote`: the Studio came in front of it with the combo). */
async function openScope(id, name, remote) {
  if (mode !== "idle") setMode("idle");
  scope = { id, name, remote, data: null, mode: "none" };
  if (window.FocusNav) window.FocusNav.force = true;
  try { combo = (await invoke("get_system_settings")).in_game_button ?? null; } catch {}
  Studio.show("remap-view");
  await loadScope();
  // From the game: straight to "press the button you want to change".
  if (remote && scope?.mode !== "none" && mode === "idle") startRemap();
  else if (scope && mode === "idle") $("remap-btn").focus({ preventScroll: true });
}

/** Back to the profile. */
async function endScope() {
  if (!scope) return;
  if (mode !== "idle") setMode("idle");
  scope = null;
  if (window.FocusNav) window.FocusNav.force = false;
  actionSet = await invoke("get_actions");
  renderScope();
  refresh();
  renderPrompt();
}

/** The banner over the model, and what game scope hides or adds around the page. */
function renderScope() {
  $("game-scope").hidden = !scope;
  // The sidebar's own game lines ("Changes here save to your profile") don't apply then.
  pane.classList.toggle("game-scoped", !!scope);
  pane.classList.toggle("game-own", inGame());
  $("game-reset-all").hidden = !inGame();
  $("game-key").hidden = !inGame();
  presets.el.hidden = !!scope; // ready-made layouts change the profile
  // Chords are the profile's (a game's remaps are per button).
  const chord = panel.el.querySelector('[data-kind="chord"]');
  if (chord) chord.hidden = !!scope;
  $("remap-title").textContent = scope ? "Buttons in this game" : "Remaps";
  if (!scope) return;
  const d = scope.data, name = scope.name || "this game";
  $("game-scope-title").textContent = scope.remote || d?.playing ? `Game mode: ${name}` : `Editing ${name}`;
  $("game-scope-sub").textContent =
    scope.mode === "game" ? `Changes here are for this game only; your profile${d.profile ? ` (${d.profile})` : ""} is unchanged.`
    : scope.mode === "full" ? "This game uses a full copy of a profile, so changes here go to that copy. Your profile is unchanged."
    : !d ? "This game isn't in your games list yet. Add its folder on the Games page (or Rescan) to give it its own buttons."
    : "This game uses a full copy of a profile. Turn Game mode on in it to change its buttons here.";
  $("game-scope-hint").textContent = scope.remote
    ? `${comboText()} or B goes back. Games in exclusive fullscreen minimise while you're here.`
    : "Done goes back to changing your profile.";
  $("game-back").hidden = !scope.remote;
  $("game-done").hidden = scope.remote;
  $("game-reset-all").disabled = !d?.bindings.length;
}

/** B on the controller (game scope): cancel, else back to the game. */
function back() {
  if (!scope || pane.hidden) return false;
  if (mode !== "idle") { setMode("idle"); return true; }
  if (scope.remote) { invoke("ingame_back").catch(() => {}); return true; }
  return false;
}

/** Steam + Y: the Studio came in front of a game (on), went back (off), or no game was on. */
function onRemote(v) {
  if (v.no_game) {
    Studio.show("games-view");
    toast(`Turn Game mode on in a game with Steam + View first, then press ${comboText()} there.`, 6000);
  } else if (v.on) openScope(v.game_id || "", v.game_name, true);
  else if (scope?.remote) endScope();
}

// ---------- Controller events ----------

// What the status chip shows now. Events arrive at up to 250 Hz and these rarely change, so
// nothing is built or written unless one did (every DOM write costs a layout).
let shownConn = null, shownVia = null, shownBat;

/** Sticks, triggers and gyro pose for the 3D view (only while the page is shown). */
function feed3d(state) {
  if (state.axes) window.Controller3D?.axes(state.axes);
  if (state.pose) window.Controller3D?.pose(state.pose);
}

function onController(state) {
  lastState = state;
  if (!pane.hidden) feed3d(state);
  if (state.connected !== shownConn || state.transport !== shownVia) {
    shownConn = state.connected;
    shownVia = state.transport;
    const text = state.connected ? `Connected via ${state.transport}` : "Controller not found. Turn it on, or plug it in." +
      (Studio.linux ? " If it is on, the udev rule may be missing: see Install > Linux in the README." : "");
    $("status-dot").classList.toggle("on", state.connected);
    $("status-text").textContent = text;
    $("status-text").parentElement.title = text; // the chip may shorten it on small windows
  }
  const bat = state.battery_percent;
  if (bat !== shownBat) {
    shownBat = bat;
    $("battery").hidden = bat == null;
    if (bat != null) $("battery").innerHTML = `<span class="icon" style="font-size:18px">${bat > 90 ? "battery_full" : bat > 50 ? "battery_5_bar" : bat > 20 ? "battery_3_bar" : "battery_1_bar"}</span>${bat}%`;
  }

  const now = state.buttons;
  let changed = now.length !== held.size;
  for (let i = 0; !changed && i < now.length; i++) changed = !held.has(now[i]);
  if (changed) {
    const pressed = now.find((id) => !held.has(id) && isButton(id));
    held = new Set(now);
    buttonHeld = now.some(isButton);
    // Game scope: presses with Steam held are combos, and the target is picked with the D-pad
    // and A (controller navigation), so only the button to change is taken from a press.
    const take = !scope || (mode === "pickSource" && !held.has("Steam"));
    if (mode !== "idle" && !waitRelease && pressed && take) return choose(pressed);
  }
  if (!buttonHeld && waitRelease) {
    waitRelease = false;
    if (scope && mode === "pickTarget") renderPrompt(); // the picker can be navigated now
  }
  // The 3D states depend on the held set only (other changes call render() themselves).
  if (changed) pane.hidden ? (stale = true) : render();
}

// ---------- Keyboard targets ----------

function onKey(e) {
  if (e.key === "Escape") {
    if (e.type === "keydown") setMode("idle");
    return;
  }
  if (mode !== "pickTarget") return;
  // Keys typed into the panel's own controls (wait boxes, sliders) are not targets.
  if (e.target.closest?.("input")) return;
  // Game scope: arrows, Enter and Space move around the picker and press its buttons.
  if (scope && ["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Enter", "Space"].includes(e.code) && !pendingMods.length) return;
  e.preventDefault();
  if (panel.kind === "macro" && panel.recording) {
    panel.record(e);
    return;
  }
  const mod = UI.MODIFIERS.has(e.code);
  let codes = pendingMods;
  if (e.type === "keydown") {
    if (e.repeat) return;
    if (mod) {
      if (!pendingMods.includes(e.code)) pendingMods.push(e.code);
      return;
    }
    codes = [...pendingMods, e.code];
  } else if (!mod || !pendingMods.includes(e.code)) return; // modifiers let go on their own are the target (e.g. just Shift)
  pendingMods = [];
  pickOutputs(codes.map((c) => `Key:${c}`));
}

// ---------- Virtual controller ----------

function onPadStatus(s) {
  $("pad-output").checked = s.enabled;
  $("pad-output").disabled = !s.available && !s.enabled; // it can always be turned off
  let text, cls = "";
  if (!s.available) {
    text = s.reason || "The virtual controller isn't available on this PC.";
    cls = "err";
  } else if (s.error) {
    text = `Couldn't start it: ${s.error}`;
    cls = "err";
  } else if (s.active) {
    text = "On for this profile. Games see a Steam Controller with your remaps, both trackpads, gyro and rumble. " +
      (Studio.linux
        ? "A game may show the real controller as well. The README has launch options that hide it."
        : "Games and Steam you start from now on see only this one, not the real controller as well. " +
          "Older SDL games are also told the Steam pad's button layout. Both go through your user environment variables and are removed when it's off.");
    cls = "ok";
  } else if (s.enabled) {
    text = "Waiting for the controller…";
  } else {
    text = "Off for this profile. Turn on so games see the controller with your remaps, without Steam.";
  }
  $("pad-status").textContent = text;
  $("pad-status").className = `pad-status ${cls}`;
  // Rows that only reach the virtual controller are dimmed while it is off.
  if (s.active !== padActive) {
    padActive = s.active;
    refresh();
  }
}

// ---------- Startup ----------

async function init() {
  // actions.js loads after this file: wait for the scripts to finish.
  if (document.readyState === "loading") await new Promise((r) => document.addEventListener("DOMContentLoaded", r, { once: true }));
  UI = window.ActionsUI;
  for (const b of await invoke("button_catalog")) catalog[b.id] = b;
  actionSet = await invoke("get_actions");
  // Sounds a binding can play: saved snippets (Haptic audio) and trackpad jingles. Without them the page still works.
  try { UI.setSounds(await invoke("list_snippets")); } catch {}
  try { UI.setJingles(await invoke("list_jingles")); } catch {}
  await listen("snippets-changed", (e) => { UI.setSounds(e.payload); refresh(); });

  panel = UI.createPanel({
    label: shortLabel,
    onKind: () => {
      pendingMods = [];
      renderPrompt();
      render();
    },
    onPick: pickOutputs,
    onSave: () => save([]),
  });
  $("prompt").append(panel.el);
  layerPicker = UI.createLayerPicker((layer) => {
    editLayer = layer;
    render();
    if (mode === "pickSource") renderPrompt();
  });
  $("bindings").before(layerPicker.el);
  presets = UI.createPresets({ label: shortLabel, onApplied: (set) => { actionSet = set; refresh(); } });
  $("game-reset").onclick = async () => {
    const from = source, layer = editLayer;
    if (!(await change("remove_action", { from, layer }, "Couldn't reset it"))) return;
    toast(`${shortLabel(from)} does what the profile says in this game again.`);
    setMode("idle");
  };
  let confirmAll = false;
  $("game-reset-all").onclick = async () => {
    if (!inGame()) return;
    if (!confirmAll) {
      confirmAll = true;
      $("game-reset-all").textContent = "Reset all? Press again";
      setTimeout(() => { confirmAll = false; $("game-reset-all").textContent = "Reset all for this game"; }, 4000);
      return;
    }
    confirmAll = false;
    $("game-reset-all").textContent = "Reset all for this game";
    try {
      await invoke("reset_game_buttons", { game: scope.id });
      toast("Every button does what the profile says in this game again.");
    } catch (e) {
      toast(`Couldn't reset: ${e}`);
    }
    await loadScope();
  };
  $("game-back").onclick = () => invoke("ingame_back").catch(() => {});
  $("game-done").onclick = endScope;
  $("game-targets").addEventListener("click", (e) => {
    const b = e.target.closest("button");
    if (b) pickOutputs([b.dataset.t]);
  });
  $("bindings-empty").after(presets.el);
  $("bindings-empty").innerHTML = "No remaps yet. Click <b>Remap a button</b>, press the button you want to change, then press what it should do. On the way you can pick a kind of press: long press, double tap, turbo, macro and more.";
  $("bindings").addEventListener("click", async (e) => {
    const call = e.target.tagName === "BUTTON" && removers.get(e.target.parentNode);
    if (!call) return;
    await change(...call, "Couldn't remove it");
    refresh();
  });

  const hook3d = () => {
    window.Controller3D.onPick = (id) => {
      if (scope?.mode === "none") return; // nothing can be changed for this game here (the banner says why)
      if (mode === "idle") startRemap();
      choose(id);
    };
    render();
  };
  if (window.Controller3D) hook3d();
  else window.addEventListener("controller3d-ready", hook3d, { once: true });
  const views = document.querySelectorAll(".view3d-buttons [data-view]");
  views.forEach((b) => b.addEventListener("click", () => {
    views.forEach((x) => x.classList.toggle("on", x === b));
    window.Controller3D?.view(b.dataset.view);
  }));
  $("remap-btn").onclick = startRemap;
  $("cancel-btn").onclick = () => setMode("idle");
  Studio.tab("remap-view", {
    onShow: () => {
      if (lastState) feed3d(lastState);
      if (stale) refresh();
    },
    // Leaving the page mid-remap cancels it, so key / mouse output is never left paused. Game
    // scope from the Games page ends too, so remaps made later go to the profile again.
    onHide: () => {
      if (mode !== "idle") setMode("idle");
      if (scope && !scope.remote) endScope();
    },
  });
  document.addEventListener("keydown", onKey);
  document.addEventListener("keyup", onKey);
  $("mouse-targets").addEventListener("click", (e) => {
    const b = e.target.closest("button");
    if (b) pickOutputs([b.dataset.t]);
  });
  if (Studio.linux) {
    $("pc-output").nextElementSibling.textContent = "Send key & mouse remaps to the PC";
    // Linux: key / mouse output needs /dev/uinput (the Studio's udev rule).
    if (!(await invoke("pc_output_available"))) {
      const note = document.createElement("div");
      note.className = "pad-status err";
      note.textContent = "Can't send keys or mouse: /dev/uinput isn't usable. Install the Studio's udev rule, then sign out and in.";
      $("pc-output").closest("label").after(note);
    }
  }
  $("pc-output").checked = await invoke("get_pc_output");
  $("pad-output").onchange = (e) => invoke("set_pad_enabled", { enabled: e.target.checked });
  onPadStatus(await invoke("get_pad_status"));
  await listen("pad-status", (e) => onPadStatus(e.payload));
  $("pc-output").onchange = (e) => invoke("set_pc_output", { enabled: e.target.checked });

  await listen("controller", (e) => onController(e.payload));
  // Switching profile (Profiles tab, Steam + D-pad, or a "switch profile" action) swaps the whole remap list.
  await listen("profile-changed", async () => {
    if (scope) await loadScope();
    else actionSet = await invoke("get_actions");
    refresh();
    presets.refresh(); // the undo backup is per profile
  });
  // A game's remaps or presets changed elsewhere (Games page), or it started or stopped.
  await listen("games-changed", () => { if (scope && mode === "idle") loadScope(); });
  if (window.FocusNav) window.FocusNav.onBack = back;
  await listen("ingame-remap", (e) => onRemote(e.payload));
  try { onRemote(await invoke("ingame_status")); } catch {}
  // The action engine's live layer (a layer button held or toggled on).
  await listen("actions-layer", (e) => {
    liveLayer = e.payload;
    layerPicker.setLive(liveLayer);
    refresh();
  });
  renderScope();
  renderPrompt();
  refresh();
}

// The Games page opens the page for one game ("Edit this game's buttons").
window.RemapUI = { openGame: (id, name) => openScope(id, name, false) };

init();
