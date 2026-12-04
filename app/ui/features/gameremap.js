// Games > Game buttons: what each button does in one game, and changing it for that game only.
// Changes go into the game's own game changes (a preset "This game's buttons", made on the first
// change); the profile is never changed here. Opened by Steam + Y in a game (the Studio comes to
// the front holding the game's controller, and controller navigation is on until you go back),
// from a game's card on the Games page, or as a sub-page.
// Controller flow: "Press the button you want to change" (the next press picks it and does
// nothing else), then pick what it should do from the lists with the D-pad and A. B cancels, and
// at the top of the page goes back to the game. Mouse and keyboard work throughout.
// Reuses the "What kind of press?" panel and the sentences from actions.js (window.ActionsUI).
// Rust side: features/games/buttons.rs (the game's remaps), features/ingame.rs (Steam + Y).
(() => {
  const { invoke, listen, esc, toast } = Studio;
  Studio.css(`
    .gr-head { display: flex; gap: var(--sp-3); align-items: flex-start; justify-content: space-between; flex-wrap: wrap; }
    .gr-head > div { display: grid; gap: var(--sp-1); min-width: 0; }
    .gr-pick { display: flex; align-items: center; gap: var(--sp-2); font-size: var(--fs-md); }
    .gr-prompt { margin: 0; }
    .gr-picker { display: grid; gap: var(--sp-3); }
    .gr-picker .act-panel { order: 0; max-height: none; }
    .gr-targets { display: grid; gap: var(--sp-3); }
    .gr-list-head { display: flex; align-items: center; justify-content: space-between; gap: var(--sp-2); flex-wrap: wrap; }
    .gr-list { list-style: none; margin: 0; padding: 0; display: grid; gap: var(--sp-1); }
    .gr-row { display: flex; align-items: center; gap: var(--sp-2); }
    .gr-change { flex: 1; min-width: 0; display: grid; grid-template-columns: minmax(84px, 9em) minmax(0, 1fr) auto; align-items: center;
      gap: var(--sp-3); text-align: left; height: auto; min-height: var(--ctl-h-sm); padding: var(--sp-2) var(--sp-3);
      background: transparent; color: inherit; border-radius: var(--md-shape-sm); }
    .gr-change:hover { background: color-mix(in srgb, var(--md-on-surface) 6%, transparent); }
    .gr-btn { font-weight: 600; }
    .gr-does { overflow: hidden; text-overflow: ellipsis; }
    .gr-row:not(.own) .gr-does { color: var(--text-help); }
    .gr-src { font-size: var(--fs-sm); color: var(--text-help); white-space: nowrap; }
    .gr-row.own .gr-src { color: var(--md-primary); }
    .gr-row.sel .gr-change { background: var(--md-secondary-container); color: var(--md-on-secondary-container); }
  `);

  const pane = Studio.addTab({
    id: "gameremap",
    title: "Game buttons",
    html: `
      <section class="card">
        <div class="gr-head">
          <div><h2 id="gr-title">Game buttons</h2><p class="hint" id="gr-scope"></p></div>
          <button class="primary" id="gr-back" hidden><span class="icon">sports_esports</span>Back to game</button>
        </div>
        <label class="gr-pick" id="gr-pick">Game <select id="gr-game" aria-label="Game"></select></label>
        <p class="hint" id="gr-note" hidden></p>
        <p class="hint" id="gr-how"></p>
        <div class="prompt gr-prompt" id="gr-prompt">
          <div class="prompt-text" id="gr-prompt-text"></div>
          <div class="prompt-actions">
            <button class="primary" id="gr-capture">Press the button you want to change</button>
            <button class="ghost" id="gr-cancel" hidden>Cancel</button>
          </div>
        </div>
        <div class="gr-picker" id="gr-picker" hidden>
          <div id="gr-panel"></div>
          <div class="gr-targets" id="gr-targets"></div>
          <div class="act-actions">
            <button id="gr-same">Same as the profile</button>
            <button class="ghost" id="gr-close">Cancel</button>
          </div>
        </div>
      </section>
      <section class="card">
        <div class="gr-list-head"><h2>Buttons in this game</h2><button id="gr-reset-all">Reset all for this game</button></div>
        <ul class="gr-list" id="gr-list"></ul>
      </section>`,
    onShow: () => { load(); },
    onHide: () => { if (mode !== "idle") setMode("idle"); },
  });
  const $ = (id) => pane.querySelector(`#${id}`);

  let UI = null;                // window.ActionsUI
  let catalog = {};             // id -> { label, touch }
  let games = [];               // [{ id, name }] for the game list
  let gameId = null;            // the game shown
  let data = null;              // GameButtons from Rust
  let remote = false;           // the Studio came in front of this game with Steam + Y
  let combo = "Y";              // Steam + this button (Settings), null = off
  let mode = "idle";            // idle -> press (waiting for the button) -> pick -> idle
  let source = null;            // the button being changed
  let held = [];                // controller buttons down in the last report
  let waitRelease = false;      // ignore presses until everything held at the start is let go
  let panel = null;             // ActionsUI panel ("What kind of press?")
  let pendingMods = [];         // modifier keys held while picking a key
  let confirmAll = false;

  const label = (id) => catalog[id]?.label ?? id;
  const shortLabel = (id) => label(id).replace(/\s*\(.*\)$/, "");
  // Buttons that can be changed here: real presses, not touches, and not Steam (it starts the combos).
  const changeable = (id) => catalog[id] && !catalog[id].touch && id !== "Steam";
  const own = (id) => data?.bindings.find((b) => b.from === id && b.layer === 0);
  const fromProfile = (id) => data?.profile_actions.bindings.find((b) => b.from === id && b.layer === 0);
  const words = (b, id) => b ? b.activators.map((a) => { const t = UI.describe(id, a, shortLabel); return t.lead === shortLabel(id) ? t.target : `${t.lead} → ${t.target}`; }).join("; ") : "As itself";
  const comboText = () => (combo ? `Steam + ${combo}` : "the in-game button (off in Settings)");

  // Common keys as chips, so a key can be picked with the controller alone.
  const KEYS = ["Space", "Enter", "Escape", "Tab", "ShiftLeft", "ControlLeft", "AltLeft", "Backspace", "KeyE", "KeyF", "KeyQ", "KeyR",
    "KeyG", "KeyC", "KeyV", "KeyM", "KeyI", "KeyJ", "Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "F5", "F9",
    "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"];
  const MOUSE = [["Left", "Left click"], ["Right", "Right click"], ["Middle", "Middle click"], ["Back", "Back"], ["Forward", "Forward"],
    ["WheelUp", "Scroll up"], ["WheelDown", "Scroll down"]];

  // ---------- data ----------

  async function load() {
    if (!UI) return;
    try { combo = (await invoke("get_system_settings")).in_game_button ?? null; } catch {}
    try {
      const v = await invoke("get_games");
      games = v.games.filter((g) => !g.hidden || g.id === gameId).map((g) => ({ id: g.id, name: g.name, running: g.running }));
      // Brought here from a game that isn't in the list: no other game is picked for it.
      if (!remote && (!gameId || !games.some((g) => g.id === gameId))) gameId = (games.find((g) => g.running) ?? games[0])?.id ?? null;
    } catch { games = []; }
    data = null;
    if (gameId) {
      try { data = await invoke("get_game_buttons", { game: gameId }); } catch (e) { toast(String(e)); }
    }
    render();
  }

  async function change(cmd, args, done) {
    try {
      data = await invoke(cmd, { game: gameId, ...args });
      if (done) toast(done);
    } catch (e) {
      toast(`Couldn't save: ${e}`);
    }
    render();
  }

  // ---------- rendering ----------

  function render() {
    const name = data?.game_name ?? games.find((g) => g.id === gameId)?.name;
    $("gr-title").textContent = name ? `${name}: buttons` : "Game buttons";
    $("gr-back").hidden = !remote;
    $("gr-pick").hidden = remote || !games.length;
    $("gr-game").innerHTML = games.map((g) => `<option value="${esc(g.id)}" ${g.id === gameId ? "selected" : ""}>${esc(g.name)}${g.running ? " (Game mode on)" : ""}</option>`).join("");
    $("gr-scope").textContent = name
      ? `Editing ${name}: only this game. Your profile${data?.profile ? ` (${data.profile})` : ""} is unchanged.`
      : "No games in your list yet. Add your games folder on the Games page.";
    $("gr-how").textContent = remote
      ? `The game doesn't get the controller while you're here. Press ${comboText()} again, Back to game, or B to go back. Games in exclusive fullscreen minimise while the Studio is in front and come back when you return.`
      : `In a game with Game mode on (Steam + View), press ${comboText()} to come here and change its buttons with the controller.`;
    const note = $("gr-note");
    note.hidden = !(remote && !gameId) && !data?.full;
    note.textContent = data?.full
      ? "This game uses a full copy of a profile. Change its buttons on the Controller page while it is on."
      : "This game isn't in your games list yet. Add its folder on the Games page (or Rescan) to give it its own buttons.";
    const can = !!data && !data.full;
    $("gr-capture").disabled = !can;
    $("gr-reset-all").disabled = !can || !data.bindings.length;
    $("gr-reset-all").textContent = confirmAll ? "Reset all? Press again" : "Reset all for this game";
    renderPrompt();
    renderList();
  }

  function renderPrompt() {
    $("gr-prompt").classList.toggle("active", mode === "press");
    $("gr-capture").hidden = mode !== "idle";
    $("gr-cancel").hidden = mode !== "press";
    $("gr-picker").hidden = mode !== "pick";
    panel?.show(mode === "pick");
    const text = $("gr-prompt-text");
    if (mode === "press") text.textContent = `Press the button you want to change.${remote ? " It won't do anything else." : ""}`;
    else if (mode === "pick") {
      const now = words(own(source) ?? fromProfile(source), source);
      text.innerHTML = `What should <b>${esc(shortLabel(source))}</b> do in this game? Now: ${esc(now)}.`;
    } else text.textContent = data && !data.full ? "Pick a button below, or press one on the controller." : "";
    // Remapped keys must not fire while a button is being picked or changed.
    invoke("set_output_paused", { paused: mode !== "idle" }).catch(() => {});
  }

  function renderList() {
    const list = $("gr-list");
    list.innerHTML = "";
    if (!data) return;
    for (const id of Object.keys(catalog).filter(changeable)) {
      const mine = own(id);
      const li = document.createElement("li");
      li.className = `gr-row${mine ? " own" : ""}${id === source ? " sel" : ""}`;
      li.innerHTML = `<button class="gr-change" data-from="${esc(id)}" ${data.full ? "disabled" : ""}><span class="gr-btn"></span><span class="gr-does"></span><span class="gr-src"></span></button>
        ${mine ? `<button class="ghost" data-reset="${esc(id)}" title="Back to what the profile does">Reset to profile</button>` : ""}`;
      li.querySelector(".gr-btn").textContent = shortLabel(id);
      li.querySelector(".gr-does").textContent = words(mine ?? fromProfile(id), id);
      li.querySelector(".gr-src").textContent = mine ? "This game" : fromProfile(id) ? "Profile" : "";
      li.title = mine ? `Profile: ${words(fromProfile(id), id)}` : "";
      list.append(li);
    }
  }

  function renderTargets() {
    const box = $("gr-targets");
    box.innerHTML = "";
    const row = (name, chips) => {
      const r = document.createElement("div");
      r.className = "act-row";
      r.innerHTML = `<span>${name}</span>`;
      for (const [out, text] of chips) {
        const b = document.createElement("button");
        b.type = "button";
        b.className = "act-chip-btn";
        b.dataset.out = out;
        b.textContent = text;
        r.append(b);
      }
      box.append(r);
    };
    row("Controller button", Object.keys(catalog).filter(changeable).map((id) => [id, shortLabel(id)]));
    row("Mouse", MOUSE.map(([m, t]) => [`Mouse:${m}`, t]));
    row("Key", KEYS.map((k) => [`Key:${k}`, UI.keyName(k)]));
    const hint = document.createElement("div");
    hint.className = "act-hint";
    hint.textContent = "Or press a key (or a combo like Ctrl+Z) on the keyboard.";
    box.append(hint);
  }

  // ---------- the flow ----------

  function setMode(next) {
    mode = next;
    if (next === "idle") {
      source = null;
      panel?.reset();
      pendingMods = [];
    }
    if (next === "press") waitRelease = held.some(changeable);
    renderPrompt();
    renderList();
    if (next === "pick") {
      renderTargets();
      // Controller users start on the first output (the kinds of press are just above).
      pane.querySelector("#gr-targets button")?.focus();
    }
    if (next === "idle") $("gr-capture").focus({ preventScroll: true });
  }

  function choose(id) {
    if (!changeable(id) || !data || data.full) return;
    source = id;
    setMode("pick");
  }

  // A plain press of the button itself: what it does with no remap at all.
  const isSelf = (a, id) => (a.on ?? "press") === "press" && (a.style ?? "hold") === "hold" && !a.macro?.length && a.outputs?.length === 1 && a.outputs[0] === id;

  async function save(outputs) {
    const a = panel.build(outputs);
    // A new kind of press replaces the one with the same "when"; the others stay. It starts from
    // what the button does in this game now (its own change, else the profile's).
    const old = (own(source) ?? fromProfile(source))?.activators ?? [];
    const acts = [...old.filter((x) => (x.on ?? "press") !== a.on), a];
    const name = shortLabel(source);
    const from = source;
    setMode("idle");
    if (acts.length === 1 && isSelf(acts[0], from) && !fromProfile(from)) {
      return change("reset_game_button", { from, layer: 0 }, `${name} works as itself in this game.`);
    }
    await change("set_game_button", { binding: { from, layer: 0, activators: acts } }, `Saved for this game: ${name} → ${UI.describe(from, a, shortLabel).target}.`);
  }

  function pickOutputs(outputs) {
    if (mode !== "pick") return;
    outputs = outputs.slice(-4);
    if (panel.kind === "macro") {
      if (!outputs.some((o) => /^(Profile|Sound|Jingle|Sys|Url|Run):/.test(o))) panel.addTap(outputs);
    } else if (panel.capturesTarget) save(outputs);
  }

  function back() {
    if (mode !== "idle") { setMode("idle"); return true; }
    if (remote) { invoke("ingame_back").catch(() => {}); return true; }
    return false;
  }

  // ---------- input ----------

  function onController(state) {
    const now = state.buttons ?? [];
    const fresh = now.filter((b) => !held.includes(b));
    held = now;
    if (pane.hidden || mode !== "press") return;
    if (waitRelease) { if (!now.some(changeable)) waitRelease = false; return; }
    const pressed = fresh.find(changeable);
    if (pressed) choose(pressed);
  }

  function onKey(e) {
    if (pane.hidden) return;
    if (e.key === "Escape") {
      if (e.type === "keydown" && mode !== "idle") { e.preventDefault(); setMode("idle"); }
      return;
    }
    if (mode !== "pick" || e.target.closest?.("input, select, textarea")) return;
    // Arrows, Enter and Space move around and press the lists; other keys are targets.
    if (["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Enter", "Space"].includes(e.code) && !pendingMods.length) return;
    e.preventDefault();
    if (panel.kind === "macro" && panel.recording) { panel.record(e); return; }
    const mod = UI.MODIFIERS.has(e.code);
    let codes = pendingMods;
    if (e.type === "keydown") {
      if (e.repeat) return;
      if (mod) { if (!pendingMods.includes(e.code)) pendingMods.push(e.code); return; }
      codes = [...pendingMods, e.code];
    } else if (!mod || !pendingMods.includes(e.code)) return;
    pendingMods = [];
    pickOutputs(codes.map((c) => `Key:${c}`));
  }

  // ---------- start ----------

  async function init() {
    if (document.readyState === "loading") await new Promise((r) => document.addEventListener("DOMContentLoaded", r, { once: true }));
    UI = window.ActionsUI;
    for (const b of await invoke("button_catalog")) catalog[b.id] = b;
    panel = UI.createPanel({
      label: shortLabel,
      kinds: ["press", "long", "double", "toggle", "turbo", "macro", "layer"],
      onKind: () => { pendingMods = []; },
      onPick: pickOutputs,
      onSave: () => save([]),
    });
    $("gr-panel").append(panel.el);

    $("gr-game").onchange = (e) => { gameId = e.target.value; setMode("idle"); load(); };
    $("gr-capture").onclick = () => setMode("press");
    $("gr-cancel").onclick = () => setMode("idle");
    $("gr-close").onclick = () => setMode("idle");
    $("gr-back").onclick = () => invoke("ingame_back").catch(() => {});
    $("gr-same").onclick = () => {
      const from = source;
      setMode("idle");
      change("reset_game_button", { from, layer: 0 }, `${shortLabel(from)} does what the profile says again.`);
    };
    $("gr-reset-all").onclick = () => {
      if (!confirmAll) { confirmAll = true; render(); setTimeout(() => { confirmAll = false; if (!pane.hidden) render(); }, 4000); return; }
      confirmAll = false;
      change("reset_game_buttons", {}, "Every button does what the profile says again in this game.");
    };
    $("gr-list").addEventListener("click", (e) => {
      const r = e.target.closest("[data-reset]");
      if (r) return change("reset_game_button", { from: r.dataset.reset, layer: 0 }, `${shortLabel(r.dataset.reset)} does what the profile says again.`);
      const c = e.target.closest("[data-from]");
      if (c) choose(c.dataset.from);
    });
    $("gr-targets").addEventListener("click", (e) => {
      const b = e.target.closest("[data-out]");
      if (b) pickOutputs([b.dataset.out]);
    });
    document.addEventListener("keydown", onKey);
    document.addEventListener("keyup", onKey);
    if (window.FocusNav) window.FocusNav.onBack = () => !pane.hidden && back();

    await listen("controller", (e) => onController(e.payload));
    await listen("games-changed", () => { if (!pane.hidden && mode === "idle") load(); });
    await listen("profile-changed", () => { if (!pane.hidden && mode === "idle") load(); });
    await listen("ingame-remap", (e) => onRemote(e.payload));
    onRemote(await invoke("ingame_status"));
  }

  /** Steam + Y: the Studio came in front of a game (on), went back (off), or no game was on. */
  function onRemote(v) {
    if (v.no_game) {
      Studio.show("games-view");
      toast(`Turn Game mode on in a game with Steam + View first, then press ${comboText()} there.`, 6000);
      return;
    }
    const was = remote;
    remote = !!v.on;
    if (window.FocusNav) window.FocusNav.force = remote;
    if (remote) {
      gameId = v.game_id || null;
      if (mode !== "idle") setMode("idle");
      Studio.show("gameremap-view");
      load().then(() => $("gr-capture").focus());
    } else if (was) {
      if (mode !== "idle") setMode("idle");
      if (!pane.hidden) render();
    }
  }

  // The Games page opens it for one game.
  window.GameRemap = {
    open(id) {
      gameId = id;
      Studio.show("gameremap-view");
    },
  };

  init();
})();
