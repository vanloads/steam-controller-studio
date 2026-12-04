// Games page (Library > Games): game folders, the games found in them, the game changes used in
// every game ("In games": laid on top of the active profile) and optional per-game presets.
// Rust side: app/src-tauri/src/features/games.rs (library, game changes, presets, icons,
// export/import) and autoprofile.rs (game folders, Game mode, Desktop profile).
// A preset is either "game changes" of its own (edited right here) or an older full copy of a
// profile (Edit opens the normal editor pages on it, with a banner saying so).
// Steam Input conflicts (features/steam_input.rs): a one-time prompt when Steam Input for generic
// controllers is on, and a "who handles it" choice on games that force Steam Input on.
(() => {
  const { invoke, listen } = Studio;

  const css = `
  /* Chips, badges, banners, empty states, small buttons, swatches and form rows are shared (style.css). */
  .gm-head { display: grid; gap: var(--card-gap); }
  /* "Show hidden" sits at the right edge like the other switches, a little apart from "Add a game". */
  .gm-toolbar .gm-actions > .switch { margin-left: var(--sp-2); }
  .gm-row { display: flex; flex-wrap: wrap; gap: var(--sp-2) var(--sp-4); align-items: center; }
  .gm-row > label.gm-sel { flex: 1 1 100%; }
  .gm-now { font-size: var(--fs-md); line-height: var(--lh-md); overflow-wrap: anywhere; }
  .gm-now b { color: var(--md-primary, var(--accent)); }
  .gm-list { display: grid; gap: var(--sp-1); margin: 0; padding: 0; list-style: none; }
  .gm-list li { display: grid; grid-template-columns: minmax(0, 1fr) auto; gap: var(--sp-2); align-items: center; min-height: 40px;
    padding: var(--sp-1) var(--sp-1) var(--sp-1) var(--sp-3); border-radius: var(--r-chip); background: var(--tag-bg); }
  .gm-list li > span { overflow-wrap: anywhere; font-size: var(--fs-md); line-height: var(--lh-md); }
  .gm-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(min(100%, 168px), 1fr)); gap: var(--sp-3); }
  .gm-tile { display: grid; grid-template-rows: auto auto auto; gap: var(--sp-2); padding: var(--sp-3); text-align: left; min-width: 0; height: auto;
    border-radius: var(--r-card); background: var(--tag-bg); color: var(--text-label);
    box-shadow: none; cursor: pointer; font: inherit; white-space: normal; align-content: start; justify-content: stretch; align-items: start; }
  .gm-tile.sel { box-shadow: inset 0 0 0 2px var(--md-primary, var(--accent)); }
  .gm-tile.dim { opacity: 0.55; }
  .gm-tile-top { display: flex; align-items: flex-start; justify-content: space-between; gap: var(--sp-2); min-width: 0; }
  .gm-icon { width: 48px; height: 48px; border-radius: var(--r-card); flex: none; object-fit: contain; image-rendering: auto; }
  .gm-icon.fallback { display: grid; place-items: center; font-weight: 700; font-size: 20px;
    background: var(--tag-bg); color: var(--text-label); }
  .gm-name { font: 600 var(--fs-md)/var(--lh-md) var(--md-font); overflow: hidden; display: -webkit-box; -webkit-line-clamp: 2; -webkit-box-orient: vertical; overflow-wrap: anywhere; }
  .gm-tile .gm-sub { font-size: var(--fs-xs); line-height: var(--lh-xs); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .gm-detail { display: grid; gap: var(--card-gap); }
  .gm-detail-head { display: grid; grid-template-columns: 56px minmax(0, 1fr); gap: var(--sp-3); align-items: center; }
  .gm-detail-head .gm-icon { width: 56px; height: 56px; }
  .gm-detail-head h3 { margin: 0; overflow-wrap: anywhere; }
  .gm-path { font-size: var(--fs-xs); line-height: var(--lh-xs); overflow-wrap: anywhere; }
  .gm-presets { display: grid; gap: var(--sp-1); margin: 0; padding: 0; list-style: none; }
  .gm-preset { display: grid; grid-template-columns: auto minmax(0, 1fr) auto; gap: var(--sp-2) var(--sp-3); align-items: center; min-height: 48px;
    padding: var(--sp-2) var(--sp-2) var(--sp-2) var(--sp-3); border-radius: var(--r-chip); background: var(--tag-bg); }
  .gm-preset.on { box-shadow: inset 0 0 0 1px var(--md-primary, var(--accent)); }
  .gm-preset input[type=radio] { margin: 0; width: 16px; height: 16px; accent-color: var(--md-primary); }
  .gm-pname { min-width: 0; display: flex; flex-wrap: wrap; gap: var(--sp-1) var(--sp-2); align-items: center; }
  .gm-pname span.t { overflow-wrap: anywhere; font-size: var(--fs-md); line-height: var(--lh-md); }
  .gm-pname input[type=text] { min-width: 0; width: 100%; box-sizing: border-box; }
  .gm-pbtns { display: flex; flex-wrap: wrap; gap: var(--sp-1); justify-content: flex-end; align-items: center; }
  .gm-new select { width: min(280px, 100%); }
  .gm-import { display: grid; gap: var(--sp-3); padding: var(--sp-3) var(--sp-4); border-radius: var(--r-card); background: var(--tag-bg); overflow-wrap: anywhere; }
  .gm-admin { display: flex; gap: var(--sp-2); align-items: flex-start; color: var(--md-on-surface); padding: var(--sp-2) var(--sp-3);
    border-radius: var(--r-chip); background: color-mix(in srgb, #f5a524 18%, transparent); }
  .gm-admin .icon { color: #f5a524; font-size: 18px; }
  .gm-ov { display: grid; gap: var(--sp-3); }
  .gm-ov-pad { display: grid; gap: var(--sp-2); padding: var(--sp-3); border-radius: var(--r-chip); background: var(--tag-bg); }
  .gm-ov-pad h3 { margin: 0; font-size: var(--fs-md); }
  .gm-ov-row { display: flex; flex-wrap: wrap; gap: var(--sp-2) var(--sp-3); align-items: center; }
  .gm-ov-row label { display: flex; flex-wrap: wrap; align-items: center; gap: var(--sp-2); min-width: 0; font-size: var(--fs-md); }
  .gm-ov-row select { width: auto; max-width: 100%; min-width: 0; }
  .gm-ov-tune { margin-top: var(--sp-2); }
  .gm-ov-pads { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 280px), 1fr)); gap: var(--sp-3); }
  .gm-si { display: grid; gap: var(--sp-2); padding: var(--sp-3); border-radius: var(--r-chip); background: var(--tag-bg); }
  .gm-si p { margin: 0; overflow-wrap: anywhere; }
  .gm-si h3 { display: flex; align-items: center; gap: var(--sp-2); margin: 0; font-size: var(--fs-md); }
  .gm-si-dialog { width: min(520px, calc(100vw - 32px)); padding: 0; border: none;
    border-radius: var(--md-shape-xl); background: var(--md-surface-container-high); color: var(--md-on-surface); }
  .gm-si-dialog::backdrop { background: color-mix(in srgb, var(--md-scrim) 45%, transparent); }
  .gm-si-dialog form { display: grid; gap: var(--sp-3); padding: var(--sp-5); }
  .gm-si-dialog h3 { margin: 0; font: 400 24px/32px var(--md-font); }
  .gm-si-dialog p { margin: 0; overflow-wrap: anywhere; }
  li.gm-ov-inline { list-style: none; padding: var(--sp-2) 0 var(--sp-2) var(--sp-5, 24px); }
  @media (max-width: 640px) {
    .gm-preset { grid-template-columns: auto minmax(0, 1fr); }
    .gm-pbtns { grid-column: 1 / -1; justify-content: flex-start; }
  }
  `;
  document.head.append(Object.assign(document.createElement("style"), { textContent: css }));

  const pane = Studio.addTab({
    id: "games",
    title: "Games",
    onShow: () => { refresh(); loadSteam(); },
    html: `
      <div class="card gm-head">
        <h2>Game mode</h2>
        <p class="gm-hint">Open a game from your folders, then press <b>Steam + View</b> to switch the trackpads to joysticks.
          Press again to switch back. Game mode also ends when the game closes. Your profile stays in use the whole time
          (buttons, haptics, gyro, sticks, light); only the game changes below are added. While it's on,
          <b>Steam + RB / LB</b> picks the game's next / previous preset.</p>
        <label class="switch"><input type="checkbox" id="gm-auto"><span>Switch automatically</span></label>
        <p class="gm-hint">Checks every half second which program is in front, and turns Game mode on for games from your
          folders and off when you leave them. Off by default.</p>
        <div class="gm-row" id="gm-desktop-row">
          <label class="gm-sel">When it leaves a game, use <select id="gm-desktop"></select></label>
        </div>
        <div class="gm-now" id="gm-now"></div>
        <div class="play-status gm-status" id="gm-status"></div>
      </div>

      <div class="card gm-head">
        <h2>In games</h2>
        <p class="gm-hint" id="gm-ov-intro"></p>
        <div class="gm-ov" id="gm-ov"></div>
        <div class="gm-actions"><button id="gm-ov-reset"><span class="icon">restart_alt</span>Back to the standard changes</button></div>
      </div>

      <div class="card gm-head">
        <h2>Game folders</h2>
        <ul class="gm-list" id="gm-folders"></ul>
        <div class="gm-actions">
          <button id="gm-add-folder" class="primary"><span class="icon">create_new_folder</span>Add a game folder</button>
          <button id="gm-rescan"><span class="icon">refresh</span>Rescan</button>
        </div>
        <p class="gm-hint"><b>Privacy:</b> the Studio looks at the program in front only when you press Steam + View, or
          every half second if you turn on Switch automatically. While Game mode is on, it only watches whether that game
          is still running. It keeps no history. Your folders are only searched when you add one or press Rescan.
          To spot Steam Input conflicts it reads Steam's settings on this PC when it starts and when you open this page;
          it never changes them and nothing leaves your PC.</p>
      </div>

      <div class="card gm-head">
        <div class="gm-toolbar">
          <h2>Your games</h2>
          <div class="gm-actions">
            <button id="gm-add-exe"><span class="icon">add</span>Add a game</button>
            <label class="switch"><input type="checkbox" id="gm-show-hidden"><span>Show hidden</span></label>
          </div>
        </div>
        <div class="gm-grid" id="gm-grid"></div>
      </div>

      <div class="card gm-detail" id="gm-detail" hidden></div>`,
  });
  const $ = (id) => pane.querySelector(`#${id}`);

  let games = null; // GamesView: { games, overrides, folders, profile, playing, editing }
  let auto = null; // AutoView from autoprofile (config.game: folders, always, never, desktop_profile; now)
  let profiles = null; // ProfilesView (desktop profile names, game context)
  let selected = null; // game id shown in the detail card
  let renaming = null; // preset id being renamed
  let confirmDelete = null;
  let openOv = null; // overlay preset id whose game changes are open for editing
  let importing = null; // { game, launches, macros }: a picked preset that starts programs or has macros, waiting for an answer
  const icons = new Map(); // game id -> data URL or null (no icon)
  let steam = null; // SteamInputStatus: read from Steam's settings at start and when the page opens
  const forced = (id) => steam?.forced.find((f) => f.game_id === id);

  const esc = Studio.esc;
  const max = () => profiles?.channel_max ?? 200;
  const hex = (c) => "#" + [c.r, c.g, c.b].map((v) => Math.min(255, Math.round((v / max()) * 255)).toString(16).padStart(2, "0")).join("");
  const fromHex = (h) => {
    const s = (i) => Math.round((parseInt(h.slice(i, i + 2), 16) / 255) * max());
    return { r: s(1), g: s(3), b: s(5), w: 0 };
  };

  function status(text, kind = "") {
    const el = $("gm-status");
    el.textContent = text;
    el.className = `play-status gm-status ${kind}`;
  }
  async function run(fn, ok) {
    try {
      const r = await fn();
      if (ok) status(ok, "ok");
      return r;
    } catch (e) {
      status(String(e), "err");
      return undefined;
    }
  }

  // ---------- rendering ----------

  function render() {
    if (!games || !auto) return;
    const g = auto.config.game;
    $("gm-auto").checked = g.auto_switch;
    $("gm-desktop-row").style.display = g.auto_switch ? "" : "none";
    const sel = $("gm-desktop");
    sel.innerHTML = "";
    sel.append(new Option("the profile I was using", ""));
    (profiles?.profiles ?? []).forEach((p) => sel.append(new Option(p.name, String(p.index))));
    sel.value = g.desktop_profile == null ? "" : String(g.desktop_profile);

    const now = $("gm-now");
    const on = profiles?.game;
    if (on) {
      now.innerHTML = "Game mode: <b></b>";
      now.querySelector("b").textContent = `on for ${on.game_name}${on.preset_id ? ` · ${on.preset_name}` : ""}`;
    } else if (!g.folders.length && !g.always.length) now.textContent = "Game mode: off. Add your games folder to get started.";
    else now.textContent = "Game mode: off";

    const intro = $("gm-ov-intro");
    intro.innerHTML = "Your profile (<b></b>) is used, with these game changes:";
    intro.querySelector("b").textContent = games.profile || "the profile in use";
    ovEditor($("gm-ov"), games.overrides, (o) => act(() => invoke("set_overrides", { game: null, preset: null, overrides: o }), "Saved. Games use this from now on."));

    const fl = $("gm-folders");
    fl.innerHTML = "";
    g.folders.forEach((f, i) => {
      const li = document.createElement("li");
      li.innerHTML = `<span></span><button title="Remove this folder"><span class="icon">close</span></button>`;
      li.querySelector("span").textContent = f;
      li.querySelector("button").onclick = () => removeFolder(i);
      fl.append(li);
    });
    $("gm-rescan").hidden = !g.folders.length;

    renderGrid();
    renderDetail();
  }

  // ---------- game changes editor ("In games" and each "game changes" preset) ----------

  const OV_MODES = [["", "Keep my profile's"], ["joystick", "Joystick"], ["mouse", "Mouse"], ["scroll", "Scroll wheel"], ["off", "Off"]];
  const OV_PRESS = [
    ["L3", "L3 (left stick click)"], ["R3", "R3 (right stick click)"], ["A", "A"], ["B", "B"], ["X", "X"], ["Y", "Y"],
    ["Lb", "LB"], ["Rb", "RB"], ["Mouse:Left", "Left mouse click"], ["Mouse:Right", "Right mouse click"], ["", "Nothing"],
  ];
  const OV_CONTROLLER = [["auto", "Automatic (recommended)"], ["steam", "Steam controller"], ["xbox", "Xbox controller"]];
  // Files saved before the choice: Xbox mode on = Xbox, off = Automatic (as the app reads them).
  const choice = (o) => o.controller ?? (o.xinput ? "xbox" : "auto");
  const opts = (list, cur) => list.map(([v, n]) => `<option value="${esc(v)}" ${v === cur ? "selected" : ""}>${esc(n)}</option>`).join("");

  // A pad's sliders and switches (the Trackpads page's own, `Studio.trackpadTuning`). A value the game
  // doesn't set comes from the profile's pad, as in the app (else the default).
  const TUNE_DEFAULTS = {
    sensitivity: 1, acceleration: 0, trackball: false, friction: 0.5, steady_click: true, lift_guard: true, click_pressure: "medium",
    scroll_speed: 1, circular: false, invert_scroll: false,
    stick_inner: 0.12, stick_outer: 0.75, camera_speed: 1, camera_glide: 0.3, camera_min: 0.15, edge_spin: 0.5,
  };
  let profilePads = null;

  /** Draws the game changes `o` into `box`; `save(newO)` is called after every change. */
  function ovEditor(box, o, save) {
    const T = Studio.trackpadTuning;
    const eff = (side) => {
      const p = o[side];
      const e = { mode: p.mode, stick_style: p.stick_style };
      for (const k of Object.keys(TUNE_DEFAULTS)) e[k] = p[k] ?? profilePads?.[side]?.[k] ?? TUNE_DEFAULTS[k];
      return e;
    };
    const tune = (side, mode) =>
      T && mode && mode !== "off"
        ? `<div class="tp-settings gm-ov-tune">${T.tuning(eff(side))}${mode === "mouse" ? T.STEADY : ""}${T.CLICK_PRESSURE}</div>`
        : "";
    const pad = (side) => {
      const p = o[side];
      const mode = p.mode ?? "";
      const stick = p.stick === "auto" ? side : p.stick;
      const joy = mode === "joystick";
      const press = OV_PRESS.some(([v]) => v === p.press) ? p.press : "";
      return `<div class="gm-ov-pad" data-side="${side}">
        <h3>${side === "left" ? "Left" : "Right"} trackpad</h3>
        <div class="gm-ov-row"><label>Works as <select data-ov="mode">${opts(OV_MODES, mode)}</select></label></div>
        ${joy ? `<div class="gm-ov-row">
          <label>Drives the <select data-ov="stick">${opts([["left", "left stick"], ["right", "right stick"]], stick)}</select></label>
          <label>Style <select data-ov="style">${opts([["absolute", "Absolute (thumb position)"], ["camera", "Camera (swipe speed)"]], p.stick_style)}</select></label>
        </div>` : ""}
        ${mode ? `<div class="gm-ov-row"><label>Pressing it does <select data-ov="press">${opts(joy ? OV_PRESS : OV_PRESS.filter(([v]) => v === "" || v.startsWith("Mouse:")), press)}</select></label></div>` : ""}
        ${tune(side, mode)}
      </div>`;
    };
    box.innerHTML = `
      <label class="switch"><input type="checkbox" data-ov="pad" ${o.virtual_pad !== false ? "checked" : ""}><span>Virtual controller on</span></label>
      <div class="gm-ov-row"><label>Controller games see <select data-ov="controller">${opts(OV_CONTROLLER, choice(o))}</select></label></div>
      <p class="hint">${choice(o) === "auto"
        ? "Automatic: when Game mode starts for a game in your list, Studio looks for engine files next to it (such as UnityPlayer.dll, data.win, nw.dll, SDL3.dll or Unreal's Engine folder) and reads their version numbers to pick the controller the game can see; other games get the Steam controller. Nothing is sent anywhere. Pick Steam or Xbox to choose yourself; then nothing is read."
        : choice(o) === "xbox"
          ? "Xbox controller: for games that read Xbox controllers alone, such as Rocket League with Steam Input off. Most other games don't see it."
          : "Steam controller: what most games read, through SDL or Windows.Gaming.Input."}
        Turning Game mode on swaps the controller, so a game that is already running sees a second one. If it acts up, restart the game with Game mode on.</p>
      <p class="hint">Don't use these in games whose rules or anti-cheat forbid virtual controllers.</p>
      <div class="gm-ov-pads">${pad("left")}${pad("right")}</div>`;
    const showOut = (el) => {
      const out = el.closest("[data-side]").querySelector(`[data-out="${el.dataset.k}"]`);
      if (out && T) out.textContent = T.FORMATS[el.dataset.fmt](el.value);
    };
    for (const el of box.querySelectorAll(".gm-ov-tune [data-k]")) {
      const v = eff(el.closest("[data-side]").dataset.side)[el.dataset.k];
      if (el.type === "checkbox") el.checked = !!v;
      else el.value = v;
      showOut(el);
    }
    // The profile's pads, for the values a game doesn't set (drawn again once they arrive or change).
    invoke("get_trackpad_settings").then((s) => {
      const changed = JSON.stringify(s) !== JSON.stringify(profilePads);
      profilePads = s;
      if (changed && box.isConnected) ovEditor(box, o, save);
    }).catch(() => {});
    box.oninput = (e) => {
      if (e.target.type === "range" && e.target.dataset.k) showOut(e.target);
    };
    box.onchange = (e) => {
      const t = e.target;
      if (t.dataset.k) {
        const n = structuredClone(o);
        const p = n[t.closest("[data-side]").dataset.side];
        p[t.dataset.k] = t.type === "checkbox" ? t.checked : t.type === "range" ? Number(t.value) : t.value;
        return save(n);
      }
      const k = t.dataset.ov;
      if (!k) return;
      const n = structuredClone(o);
      if (k === "pad") n.virtual_pad = t.checked;
      else if (k === "controller") n.controller = t.value;
      else {
        const p = n[t.closest("[data-side]").dataset.side];
        if (k === "mode") p.mode = t.value || null;
        if (k === "stick") p.stick = t.value;
        if (k === "style") p.stick_style = t.value;
        if (k === "press") p.press = t.value;
      }
      save(n);
    };
  }

  function iconEl(game, cls = "gm-icon") {
    const url = icons.get(game.id);
    if (url) return `<img class="${cls}" src="${url}" alt="">`;
    const letter = esc((game.name.match(/[\p{L}\p{N}]/u) ?? ["?"])[0].toUpperCase());
    return `<span class="${cls} fallback" aria-hidden="true">${letter}</span>`;
  }

  function loadIcon(id) {
    if (icons.has(id)) return;
    icons.set(id, null);
    invoke("game_icon", { id }).then((url) => {
      if (!url) return;
      icons.set(id, url);
      pane.querySelectorAll(`[data-icon="${id}"]`).forEach((el) => (el.outerHTML = `<img class="${el.className.replace(" fallback", "")}" data-icon="${id}" src="${url}" alt="">`));
    }).catch(() => {});
  }

  function presetName(game) {
    const p = game.presets.find((x) => x.id === game.active_preset);
    return p ? p.name : "Profile + game changes";
  }

  function renderGrid() {
    const grid = $("gm-grid");
    const showHidden = $("gm-show-hidden").checked;
    const list = games.games.filter((x) => showHidden || !x.hidden);
    grid.innerHTML = "";
    if (!auto.config.game.folders.length && !games.games.length) {
      grid.innerHTML = `<div class="gm-empty" style="grid-column:1/-1"><span class="icon">folder_open</span>
        <div>Add your games folder to get started.</div>
        <button class="primary" data-act="add-folder"><span class="icon">create_new_folder</span>Add a game folder</button></div>`;
      return;
    }
    if (!list.length) {
      grid.innerHTML = `<div class="gm-empty" style="grid-column:1/-1"><span class="icon">search_off</span>
        <div>No games found in your folders yet. Press <b>Rescan</b>, or add one by hand.</div></div>`;
      return;
    }
    for (const x of list) {
      const b = document.createElement("button");
      b.type = "button";
      b.className = `gm-tile${x.id === selected ? " sel" : ""}${x.hidden || x.not_a_game || x.missing ? " dim" : ""}`;
      b.dataset.game = x.id;
      const badge = x.running ? `<span class="gm-badge run">Running now</span>`
        : games.editing?.[0] === x.id ? `<span class="gm-badge edit">Editing</span>`
        : x.not_a_game ? `<span class="gm-badge mute">Not a game</span>` : x.hidden ? `<span class="gm-badge mute">Hidden</span>`
        : siOpen(x) ? `<span class="gm-badge" title="Forces Steam Input on: choose who handles the controller">Steam Input</span>` : "";
      b.innerHTML = `<div class="gm-tile-top"><span data-icon="${x.id}" class="gm-icon${icons.get(x.id) ? "" : " fallback"}"></span>${badge}</div>
        <div class="gm-name"></div><div class="gm-sub"></div>`;
      b.querySelector("[data-icon]").outerHTML = iconEl(x).replace(/^<(img|span) class="/, `<$1 data-icon="${x.id}" class="`);
      b.querySelector(".gm-name").textContent = x.name;
      b.querySelector(".gm-sub").textContent = x.missing ? "Not found in its folder" : !x.exe ? "Choose program" : presetName(x);
      b.title = `${x.name}\n${x.exe}`;
      grid.append(b);
      loadIcon(x.id);
    }
  }

  function renderDetail() {
    const box = $("gm-detail");
    const x = games.games.find((g) => g.id === selected);
    box.hidden = !x;
    if (!x) return;
    const editing = games.editing;
    const rows = [{ id: null, name: "Profile + game changes", kind: "base" }, ...x.presets].map((p) => {
      const on = (x.active_preset ?? null) === p.id;
      const isEdit = editing && editing[0] === x.id && (editing[1] ?? null) === p.id;
      const full = p.kind === "full";
      const name = renaming === p.id && p.id != null
        ? `<input type="text" maxlength="60" value="${esc(p.name)}" data-rename="${p.id}" aria-label="Preset name">`
        : `<span class="t">${esc(p.name)}</span>${full ? `<span class="gm-badge mute" title="An older full copy of a profile: it replaces your profile while in use">Full copy</span>` : ""}${isEdit ? `<span class="gm-badge edit">Editing</span>` : ""}`;
      const common = `<button class="ic" data-rename-start="${p.id}" title="Rename"><span class="icon">drive_file_rename_outline</span></button>
           <button class="ic" data-dup="${p.id}" title="Duplicate"><span class="icon">content_copy</span></button>
           <button class="ic" data-export="${p.id}" title="Export as a file"><span class="icon">ios_share</span></button>
           <button class="${confirmDelete === p.id ? "" : "ic"}" data-del="${p.id}" title="Delete">${confirmDelete === p.id ? "Delete? Click again" : `<span class="icon">delete</span>`}</button>`;
      const btns = p.id == null
        ? `<button data-act="to-ov">Change the game changes</button>`
        : full
          ? `<label class="gm-swatch" title="Light colour" style="${p.color ? `background:${hex(p.color)}` : ""}"><input type="color" data-color="${p.id}" value="${p.color ? hex(p.color) : "#00ff4c"}"></label>
             <button data-edit="${p.id}"><span class="icon">edit</span>Edit</button>${common}`
          : `<button data-ov-open="${p.id}"><span class="icon">edit</span>${openOv === p.id ? "Close" : "Change"}</button>${common}`;
      const inline = !full && p.id != null && openOv === p.id ? `<li class="gm-ov-inline"><div class="gm-ov" data-ov-host="${p.id}"></div></li>` : "";
      return `<li class="gm-preset${on ? " on" : ""}">
        <input type="radio" name="gm-active" ${on ? "checked" : ""} data-use="${p.id ?? ""}" aria-label="Use ${esc(p.name)}">
        <div class="gm-pname">${name}</div><div class="gm-pbtns">${btns}</div></li>${inline}`;
    }).join("");
    const others = games.games.flatMap((g) => g.presets.map((p) => [`${g.id}/${p.id}`, `${g.name}: ${p.name}`]));
    box.innerHTML = `
      <div class="gm-detail-head">${iconEl(x)}<div><h3></h3><div class="gm-path"></div></div></div>
      <p class="help">The selected one is used when this game comes to the front. Presets are optional: each one is your profile
        with this game's own game changes.</p>
      ${siBox(x)}
      <p class="gm-hint" data-detected hidden></p>
      ${x.runs_as_admin ? `<p class="gm-hint gm-admin"><span class="icon">block</span>Runs as administrator: turn that off in the game's Properties → Compatibility for mouse/keys to work.</p>` : ""}
      <ul class="gm-presets">${rows}</ul>
      <div class="gm-new">
        <button data-new="profile"><span class="icon">add</span>New preset</button>
        ${others.length ? `<select data-copy aria-label="Copy a preset"><option value="">Copy a preset from…</option>${others.map(([v, n]) => `<option value="${esc(v)}">${esc(n)}</option>`).join("")}</select>` : ""}
        <button data-act="import"><span class="icon">file_open</span>Import</button>
      </div>
      ${importing?.game === x.id ? `<div class="gm-import">${Studio.launchList(importing.launches, "preset", importing.keep, importing.macros)}
        <div class="gm-new"><button data-act="import-ok"><span class="icon">file_open</span>Import</button>
        <button class="ghost" data-act="import-cancel">Cancel</button></div></div>` : ""}
      <div class="gm-actions">
        <button data-act="buttons"><span class="icon">stadia_controller</span>Edit this game's buttons</button>
        <button data-act="exe" class="${x.exe ? "" : "primary"}"><span class="icon">swap_horiz</span>${x.exe ? "Change program" : "Choose program"}</button>
        <button data-act="hide">${x.hidden ? "Show in the list" : "Hide"}</button>
        <button data-act="never">${x.not_a_game ? "It is a game" : "Not a game"}</button>
        ${x.folder ? "" : `<button data-act="remove">Remove</button>`}
      </div>`;
    box.querySelector("h3").textContent = x.name;
    box.querySelector(".gm-path").textContent = x.exe || "No program chosen yet: the Studio couldn't tell which one is the game.";
    box.querySelector("[data-rename]")?.focus();
    // What "Controller games see: Automatic" finds for this game (looks at its engine files
    // only while Automatic is chosen, and only now that its page is open).
    const det = box.querySelector("[data-detected]");
    if (choice(games.overrides) === "auto") {
      invoke("game_detected", { id: x.id }).then((d) => {
        if (!d || !det.isConnected) return;
        det.textContent = `${d.engine}${d.version ? ` ${d.version}` : ""} (found ${d.file}) · reads controllers through ${d.reads} · with "Controller games see: Automatic" it gets the ${d.controller === "xbox" ? "Xbox" : "Steam"} controller.`;
        det.hidden = false;
      }).catch(() => {});
    }
    const host = box.querySelector("[data-ov-host]");
    if (host) {
      const preset = host.dataset.ovHost;
      invoke("get_overrides", { game: x.id, preset }).then((o) =>
        ovEditor(host, o, (n) => act(() => invoke("set_overrides", { game: x.id, preset, overrides: n }), "Saved."))).catch((e) => status(String(e), "err"));
    }
  }

  // ---------- Steam Input conflicts ----------

  // A forced game with no answer yet, and Steam Input still on for it in Steam.
  const siOpen = (x) => { const f = forced(x.id); return f && !f.steam_input_off_by_user && x.steam_input === "unset"; };

  function siBox(x) {
    const f = forced(x.id);
    if (!f || (f.steam_input_off_by_user && x.steam_input !== "steam")) return "";
    const path = `<p class="gm-hint">${esc(steam.game_path)}.</p>`;
    const steamBtn = `<button data-si="steam">Let Steam handle it</button>`;
    const studioBtn = `<button data-si="studio">Use Studio</button>`;
    let body;
    if (x.steam_input === "steam") {
      body = `<p>Steam handles this game. While Game mode is on for it, the Studio sends no keys or mouse and unplugs its
        virtual controller, so input isn't doubled.</p><div class="gm-actions">${studioBtn}</div>`;
    } else if (x.steam_input === "studio") {
      body = `<p>To use the Studio in this game, turn Steam Input off for it in Steam (one switch, only for this game):</p>
        ${path}<div class="gm-actions">${steamBtn}</div>`;
    } else {
      body = `<p>This game turns Steam Input on by itself, so Steam and the Studio would both read the controller and
        input would be doubled. Who should handle it?</p>
        <div class="gm-actions">${steamBtn}${studioBtn}</div>
        <p class="gm-hint"><b>Let Steam handle it</b>: the Studio stops sending its keys and mouse in this game.
          <b>Use Studio</b>: you turn Steam Input off for this game in Steam.</p>`;
    }
    return `<div class="gm-si"><h3><span class="icon">sports_esports</span>Steam Input</h3>${body}</div>`;
  }

  // One-time prompt when Steam Input for generic controllers is on (Steam would read the
  // Studio's virtual controller too). "Got it" is remembered; closing it any other way isn't.
  let prompted = false;
  function steamPrompt() {
    if (!steam?.prompt || prompted) return;
    prompted = true;
    const dlg = document.createElement("dialog");
    dlg.className = "gm-si-dialog";
    dlg.setAttribute("aria-label", "Steam Input for generic controllers");
    dlg.innerHTML = `<form method="dialog">
      <h3>Turn this off in Steam</h3>
      <p>Steam Input for generic controllers is on, so Steam also reads the Studio's virtual controller and games can get
        every press twice. Turn it off in Steam:</p>
      <p><b></b></p>
      <p class="gm-hint">The Studio only reads Steam's settings; it never changes them.</p>
      <div class="gm-actions"><button class="primary" value="ok"><span class="icon">check</span>Got it</button></div>
    </form>`;
    dlg.querySelector("b").textContent = steam.menu_path;
    dlg.addEventListener("close", () => {
      if (dlg.returnValue === "ok") invoke("dismiss_steam_input_prompt").catch(() => {});
      dlg.remove();
    });
    document.body.append(dlg);
    dlg.showModal();
  }

  async function loadSteam() {
    try {
      steam = await invoke("steam_input_status");
    } catch {
      return;
    }
    steamPrompt();
    if (games && auto) { renderGrid(); renderDetail(); }
  }

  // ---------- actions ----------

  async function saveAuto(config) {
    auto = await invoke("set_autoprofile", { config });
  }

  async function addFolder() {
    const dir = await run(() => invoke("pick_game_path", { folder: true }));
    if (!dir) return;
    const g = auto.config.game;
    const norm = (p) => p.toLowerCase().replace(/[\\/]+$/, "");
    if (g.folders.some((f) => norm(f) === norm(dir))) return status("That folder is already in the list.");
    g.folders.push(dir);
    await run(() => saveAuto(auto.config));
    status(`Looking for games in ${dir}…`);
    games = await run(() => invoke("rescan_games"), `Programs in ${dir} now count as games.`) ?? games;
    render();
  }

  async function removeFolder(i) {
    auto.config.game.folders.splice(i, 1);
    await run(() => saveAuto(auto.config), "Folder removed.");
    games = (await run(() => invoke("rescan_games"))) ?? games;
    render();
  }

  async function setNever(x, never) {
    const g = auto.config.game;
    const same = (p) => p.toLowerCase() === x.exe.toLowerCase();
    g.never = g.never.filter((p) => !same(p));
    if (never) g.never.push(x.exe);
    await run(() => saveAuto(auto.config), never ? `${x.name} won't count as a game.` : `${x.name} counts as a game again.`);
    games = await invoke("get_games");
    render();
  }

  async function act(fn, ok) {
    const r = await run(fn, ok);
    if (r) games = r;
    render();
  }

  pane.addEventListener("click", async (e) => {
    const t = e.target.closest("button, [data-game]");
    if (!t || !games) return;
    const x = games.games.find((g) => g.id === selected);
    const d = t.dataset;
    if (d.game) {
      selected = selected === d.game ? null : d.game;
      renaming = confirmDelete = null;
      render();
      if (selected) $("gm-detail").scrollIntoView({ block: "nearest", behavior: "smooth" });
    } else if (d.act === "add-folder") addFolder();
    else if (d.edit && x) {
      await act(() => invoke("edit_preset", { game: x.id, preset: d.edit }));
      Studio.show("remap-view");
    } else if (d.ovOpen) {
      openOv = openOv === d.ovOpen ? null : d.ovOpen;
      renderDetail();
    } else if (d.act === "to-ov") {
      $("gm-ov").scrollIntoView({ block: "center", behavior: "smooth" });
    } else if (d.renameStart) {
      renaming = d.renameStart;
      renderDetail();
    } else if (d.dup && x) {
      const p = x.presets.find((q) => q.id === d.dup);
      act(() => invoke("create_preset", { game: x.id, name: `${p.name} copy`.slice(0, 60), from: `${x.id}/${p.id}` }), "Preset copied.");
    } else if (d.export && x) {
      const path = await run(() => invoke("export_preset", { game: x.id, preset: d.export }));
      if (path) status(`Saved ${path}`, "ok");
    } else if (d.del && x) {
      if (confirmDelete !== d.del) { confirmDelete = d.del; renderDetail(); return; }
      confirmDelete = null;
      act(() => invoke("delete_preset", { game: x.id, preset: d.del }), "Preset deleted.");
    } else if (d.new && x) {
      const n = x.presets.length + 1;
      openOv = null;
      const r = await run(() => invoke("create_preset", { game: x.id, name: `Preset ${n}`, from: d.new }), "Preset made and selected. Change its game changes below.");
      if (r) { games = r; openOv = games.games.find((g) => g.id === x.id)?.active_preset ?? null; }
      render();
    } else if (d.act === "import" && x) {
      const r = await run(() => invoke("import_preset", { game: x.id }));
      if (r?.view) { importing = null; games = r.view; status("Preset imported.", "ok"); render(); }
      else if (r) { importing = { game: x.id, launches: r.launches, macros: r.macros }; renderDetail(); }
    } else if ((d.act === "import-ok" || d.act === "import-cancel") && x) {
      const keepLaunches = Studio.keepLaunches($("gm-detail"));
      const ok = d.act === "import-ok";
      importing = null;
      const r = await run(() => invoke("finish_preset_import", { import: ok, keepLaunches }));
      if (r) { games = r; status(keepLaunches ? "Preset imported with its program launches." : "Preset imported.", "ok"); }
      render();
    } else if (d.act === "exe" && x) {
      const exe = await run(() => invoke("pick_game_path", { folder: false }));
      if (exe) act(() => invoke("set_game_exe", { id: x.id, exe }), "Program changed.");
    } else if (d.act === "buttons" && x) window.RemapUI?.openGame(x.id, x.name);
    else if (d.act === "hide" && x) act(() => invoke("set_game_hidden", { id: x.id, hidden: !x.hidden }));
    else if (d.act === "never" && x) setNever(x, !x.not_a_game);
    else if (d.si && x) act(() => invoke("set_steam_input_choice", { id: x.id, choice: d.si }), d.si === "steam"
      ? "Steam handles this game: the Studio stays out of it while Game mode is on for it." : "The Studio handles this game.");
    else if (d.act === "remove" && x) { selected = null; act(() => invoke("remove_game", { id: x.id }), "Removed."); }
  });

  pane.addEventListener("change", (e) => {
    const t = e.target;
    const x = games?.games.find((g) => g.id === selected);
    if (t.dataset.keepLaunches != null && importing) importing.keep = t.checked; // survives a re-render
    else if (t.dataset.use != null && x) act(() => invoke("set_active_preset", { game: x.id, preset: t.dataset.use || null }));
    else if (t.dataset.color && x) act(() => invoke("set_preset_color", { game: x.id, preset: t.dataset.color, color: fromHex(t.value) }));
    else if (t.dataset.copy != null && t.value && x) {
      const from = t.value;
      act(() => invoke("create_preset", { game: x.id, name: `Preset ${x.presets.length + 1}`, from }), "Preset copied.");
    }
  });

  pane.addEventListener("keydown", (e) => {
    const t = e.target;
    if (!t.dataset.rename) return;
    if (e.key === "Escape") { renaming = null; renderDetail(); }
    if (e.key === "Enter") t.blur();
  });
  pane.addEventListener("focusout", (e) => {
    const t = e.target;
    if (!t.dataset?.rename || renaming !== t.dataset.rename) return;
    const x = games.games.find((g) => g.id === selected);
    renaming = null;
    const name = t.value.trim();
    if (!name || !x) return renderDetail();
    act(() => invoke("rename_preset", { game: x.id, preset: t.dataset.rename, name }), "Name saved.");
  });

  $("gm-auto").onchange = async (e) => { auto.config.game.auto_switch = e.target.checked; await run(() => saveAuto(auto.config), e.target.checked ? "Switch automatically is on." : "Switch automatically is off: Steam + View only."); render(); };
  $("gm-desktop").onchange = async (e) => { auto.config.game.desktop_profile = e.target.value === "" ? null : Number(e.target.value); await run(() => saveAuto(auto.config), "Saved."); };
  $("gm-add-folder").onclick = addFolder;
  $("gm-rescan").onclick = () => act(() => invoke("rescan_games"), "Rescanned your game folders.");
  $("gm-show-hidden").onchange = renderGrid;
  $("gm-add-exe").onclick = async () => {
    const exe = await run(() => invoke("pick_game_path", { folder: false }));
    if (exe) act(() => invoke("set_game_exe", { id: null, exe }), "Game added.");
  };
  let resetArmed = false;
  $("gm-ov-reset").onclick = async (e) => {
    const b = e.currentTarget;
    if (!resetArmed) {
      resetArmed = true;
      b.textContent = "Back to the standard changes? Click again";
      setTimeout(() => { resetArmed = false; b.innerHTML = `<span class="icon">restart_alt</span>Back to the standard changes`; }, 4000);
      return;
    }
    resetArmed = false;
    b.innerHTML = `<span class="icon">restart_alt</span>Back to the standard changes`;
    act(() => invoke("reset_overrides"), "Standard game changes: virtual controller, left pad = left stick (L3), right pad = camera stick (left click).");
  };

  // ---------- "Editing: ..." banner on the editor pages ----------

  const banners = [];
  function addBanner(target, where = "prepend") {
    if (!target) return;
    const b = document.createElement("div");
    b.className = "gm-ctx";
    b.hidden = true;
    b.innerHTML = `<span class="icon">sports_esports</span><span class="t"></span><button type="button">Back to Games</button>`;
    b.querySelector("button").onclick = () => Studio.show("games-view");
    target[where](b);
    banners.push(b);
  }
  function placeBanners() {
    addBanner(document.querySelector("#remap-view .side"));
    for (const id of ["trackpad-view", "tuning-view", "gyro-view", "haptics-view"]) addBanner(document.querySelector(`#${id} .feature-page`) ?? document.getElementById(id));
  }
  function paintBanners() {
    const g = profiles?.game;
    for (const b of banners) {
      b.hidden = !g;
      if (g) b.querySelector(".t").textContent = g.overlay
        ? `In game: ${g.game_name} · ${g.preset_name}. Changes here save to your profile; the game changes from Games apply on top.`
        : `Editing: ${g.game_name} · Preset "${g.preset_name}"`;
    }
  }

  // ---------- data ----------

  async function refresh() {
    try {
      [games, auto, profiles] = await Promise.all([invoke("get_games"), invoke("get_autoprofile"), invoke("list_profiles")]);
    } catch (e) {
      status(String(e), "err");
      return;
    }
    render();
    paintBanners();
  }

  listen("games-changed", (e) => { games = e.payload; render(); });
  listen("gamemode-detected", async (e) => {
    if (!auto) return;
    auto.now = e.payload;
    games = await invoke("get_games").catch(() => games);
    render();
  });
  listen("profile-changed", async (e) => {
    profiles = e.payload;
    paintBanners();
    if (!pane.hidden) refresh();
  });
  // Editor panes made at runtime exist once every feature script has run.
  // Steam's settings are read once at start (the first-run prompt) and again when the page opens.
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", () => { placeBanners(); refresh(); loadSteam(); });
  else setTimeout(() => { placeBanners(); refresh(); loadSteam(); }, 0);
})();
