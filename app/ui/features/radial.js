// The on-screen overlay drawn over games. It has no page of its own: the radial menu is the
// Controller > Radial menu sub-page, and the profile pop-up is a card on the Profiles page. The
// overlay window exists while either is on (settings.enabled = toast || radial button).
// Rust side: app/src-tauri/src/features/overlay.rs (get/set_overlay_settings, preview_overlay).
// The overlay window itself is ui/overlay/ (overlay.html, overlay.js, overlay.css).
//
// This file also forwards the main window's dynamic colours (--md-* set by theme.js) to the
// overlay window, so both use the same palette.
(() => {
  const { invoke, listen } = Studio;
  const { emitTo } = window.__TAURI__.event;
  const THEME_KEY = "studio.overlay.vars";

  // ---------- theme forwarding ----------
  function themeVars() {
    const vars = {};
    const inline = document.documentElement.style;
    for (let i = 0; i < inline.length; i++) {
      const k = inline[i];
      if (k.startsWith("--md-")) vars[k] = inline.getPropertyValue(k).trim();
    }
    return vars;
  }
  function sendTheme() {
    const vars = themeVars();
    if (!Object.keys(vars).length) return;
    try { localStorage.setItem(THEME_KEY, JSON.stringify(vars)); } catch {}
    emitTo("overlay", "overlay-theme", { vars }).catch(() => {});
  }
  window.addEventListener("studio:theme", sendTheme);
  listen("overlay-ready", sendTheme);

  // ---------- pages ----------
  const MAX_SLICES = 8;
  // A saved icon the subset icon font doesn't have would show as its name in letters: draw "help".
  const icon = (n) => (!window.ICON_NAMES || window.ICON_NAMES.has(n) ? n : "help");
  const ICONS = [
    "swords", "shield", "healing", "backpack", "map", "explore", "inventory_2", "build", "handyman",
    "bolt", "local_fire_department", "water_drop", "ac_unit", "visibility", "photo_camera", "videocam",
    "mic", "volume_up", "pause", "play_arrow", "save", "restart_alt", "home", "settings", "star",
    "favorite", "flag", "chat", "group", "sports_esports", "directions_car", "flight", "rocket_launch",
    "pets", "music_note", "lightbulb", "switch_account", "looks_one", "looks_two", "looks_3", "looks_4",
  ];
  const MOUSE = [
    ["Mouse:Left", "Left click"], ["Mouse:Right", "Right click"], ["Mouse:Middle", "Middle click"],
    ["Mouse:Back", "Mouse back"], ["Mouse:Forward", "Mouse forward"],
    ["Mouse:WheelUp", "Scroll up"], ["Mouse:WheelDown", "Scroll down"],
  ];

  const css = `
  /* Help text (.ov-help), status lines and the row icon buttons are shared (style.css). */
  .ov-row { display: flex; flex-wrap: wrap; gap: var(--sp-3) var(--sp-4); align-items: flex-end; }
  /* Stacked field: label above its control (same as Gyro and Trackpads). */
  .ov-row > .ov-field { display: grid; gap: var(--sp-2); font: 500 var(--fs-md)/var(--lh-md) var(--md-font); color: var(--text-label); }
  .ov-slices { display: grid; gap: var(--sp-2); }
  .ov-slice {
    display: grid; grid-template-columns: 40px 24px minmax(90px, 1fr) minmax(120px, 1.2fr) minmax(150px, 1.3fr) auto;
    gap: var(--sp-2); align-items: center; padding: var(--sp-2) var(--sp-3);
    background: var(--tag-bg); border-radius: var(--r-chip);
  }
  @media (max-width: 1100px) { .ov-slice { grid-template-columns: 40px 24px 1fr 1fr; } .ov-slice .ov-act, .ov-slice .ov-tools { grid-column: span 2; } }
  .ov-slice .ov-pos { font: 600 var(--fs-xs)/var(--lh-xs) var(--md-font); color: var(--text-help); text-align: center; }
  .ov-slice .ov-ico { width: 40px; height: 40px; display: grid; place-items: center; border-radius: var(--r-card);
    background: var(--md-secondary-container); color: var(--md-on-secondary-container); }
  .ov-slice input, .ov-slice select { width: 100%; min-width: 0; box-sizing: border-box; }
  .ov-act { display: flex; gap: var(--sp-2); align-items: center; }
  .ov-act .icon-btn { flex: none; }
  .ov-editor { grid-column: 1 / -1; display: grid; gap: var(--sp-2); padding: var(--sp-2) 0 var(--sp-1); }
  .ov-editor .act-panel { max-height: none; }
  .ov-editor .act-row input { width: auto; flex: 1 1 200px; }
  .ov-act select { flex: 1; }
  .ov-act.wait select { box-shadow: inset 0 0 0 1px var(--md-primary); }
  .ov-tools { display: flex; gap: var(--sp-1); justify-content: flex-end; }
  .ov-capture { color: var(--accent); font-size: var(--fs-sm); line-height: var(--lh-sm); display: flex; gap: var(--sp-2); align-items: center; }
  .ov-mini { width: 168px; height: 168px; flex: none; }
  .ov-mini path { fill: var(--md-surface-container-highest); stroke: var(--md-surface-container); stroke-width: 2; }
  .ov-mini path.on { fill: var(--md-primary); }
  .ov-mini circle { fill: var(--md-primary-container); }
  .ov-mini text { font: 20px "Material Symbols Rounded"; fill: var(--md-on-surface); text-anchor: middle; dominant-baseline: central; }
  /* No choices yet: the empty wheel with a hint. */
  .ov-mini path.ring { stroke: var(--md-outline); stroke-width: 1.5; stroke-dasharray: 4 4; }
  .ov-mini text.hint { font: 500 11px/1 var(--md-font); fill: var(--text-help); }
  /* Icon picker: a field like a select that opens a grid of icons (popover like the 3D view's camera one). */
  .ov-icon-wrap { position: relative; min-width: 0; }
  .ov-slice .ov-icon-pick { width: 100%; height: 40px; padding: 0 8px 0 12px; justify-content: space-between; gap: var(--sp-2);
    border-radius: var(--md-shape-xs); border: 1px solid var(--md-outline); background: transparent; color: var(--md-on-surface);
    font: 400 14px/20px var(--md-font); letter-spacing: normal; }
  .ov-icon-pick .ov-icon-name { overflow: hidden; text-overflow: ellipsis; }
  .ov-icon-pick .icon { font-size: 20px; color: var(--text-help); }
  .ov-slice .ov-icon-pick[aria-expanded="true"] { border: 2px solid var(--md-primary); padding: 0 7px 0 11px; }
  .ov-icon-pop { position: absolute; top: calc(100% + 4px); right: 0; z-index: 20; padding: 12px; display: grid;
    grid-template-columns: repeat(8, 36px); gap: 4px; border-radius: var(--md-shape-lg, 16px);
    background: var(--md-surface-container, #211f26); color: var(--md-on-surface, #e6e0e9);
    box-shadow: var(--md-elev-2, 0 2px 6px rgba(0,0,0,.35)); transform-origin: top right; animation: ov-icon-pop-in 160ms cubic-bezier(.2,0,0,1); }
  @keyframes ov-icon-pop-in { from { opacity: 0; transform: scale(.94) translateY(-6px); } }
  .ov-icon-pop button { width: 36px; height: 36px; padding: 0; border-radius: var(--md-shape-full); background: transparent; color: inherit; }
  .ov-icon-pop button .icon { font-size: 22px; }
  .ov-icon-pop button.on { background: var(--md-primary); color: var(--md-on-primary); }
  [data-look="steam"] .ov-slice .ov-icon-pick { border: none; border-radius: 3px; background: #0e1116; color: var(--st-text);
    box-shadow: inset 0 0 0 1px rgba(255, 255, 255, 0.08), inset 0 1px 3px rgba(0, 0, 0, 0.4); }
  [data-look="steam"] .ov-slice .ov-icon-pick[aria-expanded="true"] { padding: 0 8px 0 12px; box-shadow: var(--st-focus); }
  [data-look="steam"] .ov-icon-pop { border-radius: 4px; background: var(--st-panel, #23262e); color: var(--st-text-2, #dcdedf); box-shadow: 0 12px 32px rgba(0,0,0,.55); }
  [data-look="steam"] .ov-icon-pop button { border-radius: 3px; background: transparent; }
  [data-look="steam"] .ov-icon-pop button:hover { background: #4b5361; }
  [data-look="steam"] .ov-icon-pop button.on { background: var(--st-blue, #1a9fff); color: #fff; }
  .ov-radial-top { display: flex; gap: var(--sp-5); align-items: center; flex-wrap: wrap; }
  .ov-radial-top .ov-fields { display: grid; gap: var(--sp-3); flex: 1; min-width: 260px; }
  .ov-row > .ov-help { align-self: center; }
  .ov-note { display: flex; gap: var(--sp-2); align-items: flex-start; }
  .ov-note .icon { font-size: 18px; color: var(--text-help); }
  .ov-switches { display: grid; gap: 0; }
  .ov-scope-row { align-items: center; }
  `;
  document.head.append(Object.assign(document.createElement("style"), { textContent: css }));

  // Both parts are drawn by the same overlay window, so they share this note.
  const WHERE = `It shows on your main monitor, over games in a <b>window</b> or <b>borderless / windowed
    fullscreen</b>; games in exclusive fullscreen hide it (pick "borderless" in the game's video settings).
    Your mouse clicks go straight through it.`;

  const pane = Studio.addTab({
    id: "radial",
    title: "Radial menu",
    html: `
      <div class="card">
        <h2>Radial menu</h2>
        <div class="ov-radial-top">
          <svg class="ov-mini" id="ov-mini" viewBox="-84 -84 168 168"></svg>
          <div class="ov-fields">
            <p class="ov-help">Hold a button to open a menu on screen, point with the stick at what you want, and let go.
            Pick a button your game doesn't use (the back buttons L4, L5, R4 and R5 work well). While the menu is open,
            that button and the stick or trackpad you point with don't reach your remaps or the virtual controller;
            a game that reads the controller directly still sees them. Your mouse clicks go straight through the menu.</p>
            <p class="ov-help ov-note"><span class="icon">info</span><span>It shows on your main monitor, over games in a
            <b>window</b> or <b>borderless / windowed fullscreen</b> only. A game in exclusive fullscreen hides it (the choices
            still work); pick "borderless" in the game's video settings.</span></p>
            <div class="ov-row">
              <label class="ov-field">Hold this button to open
                <select id="ov-button"><option value="">Nothing (menu off)</option></select></label>
              <div class="ov-field">Point with
                <div class="seg" id="ov-source">
                  <button data-src="right_stick">Right stick</button>
                  <button data-src="right_pad">Right trackpad</button>
                </div></div>
            </div>
            <div class="ov-row">
              <div class="ov-field">Opening animation
                <div class="seg" id="ov-anim">
                  <button data-anim="fast">Fast</button>
                  <button data-anim="smooth">Smooth</button>
                  <button data-anim="off">Off</button>
                </div></div>
              <button class="ghost" id="ov-try-radial"><span class="icon">donut_large</span>Preview on screen</button>
              <span class="ov-help" id="ov-latency" hidden></span>
            </div>
          </div>
        </div>
        <div class="ov-switches">
          <label class="switch"><span><b>Tick when the choice changes</b><br>
            <span class="ov-help">A light tick on the right trackpad, at your haptics strength.</span></span><input type="checkbox" id="ov-tick"></label>
          <label class="switch"><span><b>Flick to pick</b><br>
            <span class="ov-help">Push the stick all the way onto a choice and hold it a moment to pick it without letting go of the button.</span></span><input type="checkbox" id="ov-flick"></label>
        </div>
        <div class="ov-row ov-scope-row" id="ov-scope-row" hidden>
          <div class="ov-field">Choices for
            <div class="seg" id="ov-scope">
              <button data-scope="everywhere">Everywhere</button>
              <button data-scope="profile">This profile</button>
              <button data-scope="game" hidden>This game</button>
            </div></div>
          <span class="ov-help" id="ov-scope-help"></span>
          <button class="ghost" id="ov-scope-own" hidden></button>
        </div>
        <div class="ov-slices" id="ov-slices"></div>
        <div class="ov-row"><button id="ov-add"><span class="icon">add</span>Add a choice</button>
          <span class="ov-help">Up to ${MAX_SLICES}. The first one is at the top; the rest go clockwise.</span></div>
        <div id="ov-status" class="ov-status"></div>
      </div>`,
    onShow: load,
    // Leaving the page (or hiding the window) cancels a key capture or an open editor, so the
    // controller's keys are never left paused.
    onHide: leave,
  });

  // Profiles page: the pop-up shown when you switch profile.
  const toastCard = document.createElement("div");
  toastCard.className = "card";
  toastCard.innerHTML = `
    <label class="switch"><span><b>Show the profile name on screen when you switch</b><br>
      <span class="ov-help">${WHERE}</span></span><input type="checkbox" id="ov-toast"></label>
    <div class="ov-row"><button class="ghost" id="ov-try-toast"><span class="icon">notifications</span>Show it now</button>
      <span id="ov-toast-status" class="ov-status"></span></div>`;
  document.querySelector("#profiles-view .feature-page")?.append(toastCard);

  const q = (sel) => pane.querySelector(sel) ?? toastCard.querySelector(sel);
  let settings = null;
  let buttons = [];
  // Wheels (Rust: get_radial_wheels): the global one ("everywhere") and, if they have their
  // own, the profile's and the game's. `settings.slices` holds the one being edited.
  let wheels = null; // { in_use, profile: { scope, label, own, slices }, game: {...} | null }
  let scope = "everywhere";
  let globalSlices = [];
  let capture = null; // slice index waiting for a key
  let captureKind = "key"; // "key" (one key) or "combo" (modifiers + a key)
  let pendingMods = []; // modifiers held while capturing a combo
  let editor = null; // { i, kind: "url" | "run" | "macro" }: the slice's inline editor
  let iconPick = null; // slice index whose icon picker is open
  let macroPanel = null; // ActionsUI panel (macro only) while the macro editor is open
  let saveTimer = 0; // truthy once an edit was queued (preview() then flushes it)
  let profileNames = []; // the four profiles' names (list_profiles), for "Switch profile"
  const saver = Studio.debounced(async () => {
    try { await persist(); status("Saved"); } catch (e) { status(String(e), "err"); }
  }, 500);

  const esc = Studio.esc;

  function status(text, kind = "", where = "#ov-status") {
    const el = q(where);
    el.textContent = text;
    el.className = `ov-status ${kind}`;
  }

  function keyLabel(code) {
    const arrows = { ArrowUp: "↑", ArrowDown: "↓", ArrowLeft: "←", ArrowRight: "→" };
    if (arrows[code]) return `${arrows[code]} arrow`;
    return code.replace(/^Key(?=.$)/, "").replace(/^Digit/, "").replace(/^Numpad(?=\d)/, "Num ").replace(/(Left|Right)$/, " ($1)");
  }

  // ---------- rendering ----------

  const UI = window.ActionsUI;
  const keyText = (code) => UI?.keyName(code) ?? keyLabel(code);

  /** The select's value for a slice's action (actions with their own editor use their kind). */
  function selectValue(a) {
    if (a.startsWith("Key:")) return "key";
    if (a === "Combo") return "combo";
    if (a === "Macro") return "macro";
    if (a.startsWith("Url:")) return "url";
    if (a.startsWith("Run:")) return "run";
    return a;
  }

  function actionSelect(s, i) {
    const a = s.action || "";
    const v = selectValue(a);
    const opt = (val, t) => `<option value="${esc(val)}"${val === v ? " selected" : ""}>${esc(t)}</option>`;
    const keyOpt = a.startsWith("Key:") ? `Key: ${keyLabel(a.slice(4))}` : "Press a key…";
    const comboOpt = a === "Combo" && s.combo?.length ? `Keys: ${s.combo.map((o) => (o.startsWith("Key:") ? keyText(o.slice(4)) : o)).join("+")}` : "Key combo…";
    const macroOpt = a === "Macro" && s.macro?.length ? `Macro (${s.macro.length} step${s.macro.length === 1 ? "" : "s"})` : "Macro…";
    const urlOpt = a.startsWith("Url:") ? `Website: ${UI.shortcutText(a).replace(/^open /, "")}` : "Website…";
    const runOpt = a.startsWith("Run:") ? `Program: ${UI.shortcutText(a).replace(/^start /, "")}` : "Program…";
    const sys = UI?.system?.actions ?? [];
    const sysGroups = (UI?.SYS_GROUPS ?? []).map(([g, name]) => {
      const list = sys.filter((x) => x.group === g);
      return list.length ? `<optgroup label="${esc(name)}">${list.map((x) => opt(x.id, x.label)).join("")}</optgroup>` : "";
    }).join("");
    // A shortcut this PC doesn't have (profile from another OS), or a deleted sound: still shown.
    const orphan = (a.startsWith("Sys:") && !sys.some((x) => x.id === a)) || (/^(Sound|Jingle):/.test(a) && UI?.isMissingSound(a))
      ? opt(a, a.startsWith("Sys:") ? UI.shortcutText(a) : a.startsWith("Jingle:") ? "Missing trackpad jingle" : "Missing sound (deleted)") : "";
    const sounds = (UI?.sounds ?? []).map((x) => opt(`Sound:${x.id}`, `Sound: ${x.name}`)).join("") + (UI?.jingles ?? []).map((x) => opt(`Jingle:${x.id}`, `Trackpad jingle: ${x.name}`)).join("");
    const editable = ["combo", "macro", "url", "run"].includes(v);
    return `<div class="ov-act${capture === i ? " wait" : ""}"><select data-f="action" data-i="${i}" title="What happens when you pick it">
      <option value="">Nothing</option>
      ${orphan}
      <option value="key"${v === "key" ? " selected" : ""}>${esc(keyOpt)}</option>
      <option value="combo"${v === "combo" ? " selected" : ""}>${esc(comboOpt)}</option>
      <option value="macro"${v === "macro" ? " selected" : ""}>${esc(macroOpt)}</option>
      <optgroup label="Mouse">${MOUSE.map(([val, t]) => opt(val, t)).join("")}</optgroup>
      <optgroup label="Switch profile">${[1, 2, 3, 4].map((n) => opt(`Profile:${n}`, profileNames[n - 1] || `Profile ${n}`)).join("")}</optgroup>
      <optgroup label="Game mode">${opt("GameMode", "Game mode on / off")}${opt("Preset:next", "Next game preset")}${opt("Preset:prev", "Previous game preset")}</optgroup>
      ${sounds ? `<optgroup label="Play a sound">${sounds}</optgroup>` : ""}
      ${sysGroups}
      <optgroup label="Apps"><option value="url"${v === "url" ? " selected" : ""}>${esc(urlOpt)}</option><option value="run"${v === "run" ? " selected" : ""}>${esc(runOpt)}</option></optgroup>
    </select>${editable ? `<button class="icon-btn" data-edit="${v}" data-i="${i}" title="Change it"><span class="icon">edit</span></button>` : ""}</div>`;
  }

  /** The slice's icon: a select-like button that opens a grid of icons (the stored value is the icon's name). */
  function iconField(s, i) {
    const open = iconPick === i;
    const name = s.icon ? s.icon.replace(/_/g, " ") : "No icon";
    const list = s.icon && !ICONS.includes(s.icon) ? [s.icon, ...ICONS] : ICONS;
    const pop = open ? `<div class="ov-icon-pop" role="dialog" aria-label="Icons">${list.map((n) =>
      `<button type="button" data-icon="${esc(n)}" data-i="${i}" title="${esc(n.replace(/_/g, " "))}"${n === s.icon ? ` class="on" aria-pressed="true"` : ""}><span class="icon">${esc(icon(n))}</span></button>`).join("")}</div>` : "";
    return `<span class="ov-icon-wrap"><button type="button" class="ov-icon-pick" data-pick-icon="${i}" title="Icon" aria-haspopup="dialog" aria-expanded="${open}">` +
      `<span class="ov-icon-name">${esc(name)}</span><span class="icon">expand_more</span></button>${pop}</span>`;
  }

  function closeIconPick(focus) {
    if (iconPick == null) return;
    const i = iconPick;
    iconPick = null;
    render();
    if (focus) q(`[data-pick-icon="${i}"]`)?.focus();
  }

  /** The inline editor under slice `i` (website, program or macro). */
  function editorRow(i) {
    const s = settings.slices[i];
    const box = document.createElement("div");
    box.className = "ov-editor";
    const done = (id) => { s.action = id; s.combo = []; s.macro = []; closeEditor(); save(); };
    if (editor.kind === "url") box.append(UI.websiteRow(done, s.action.startsWith("Url:") ? s.action.slice(4) : ""));
    else if (editor.kind === "run") box.append(UI.programRow(done, s.action.startsWith("Run:") ? s.action : null));
    else if (editor.kind === "macro") {
      macroPanel ??= UI.createPanel({
        only: "macro",
        label: (id) => buttons.find((b) => b.id === id)?.label ?? id,
        onSave: () => {
          // The slice being edited now: `settings` is replaced on every save, and this panel
          // outlives the editor it was first made for.
          const cur = editor && settings.slices[editor.i];
          const steps = macroPanel.steps;
          if (!steps.length || !cur) return;
          cur.action = "Macro"; cur.macro = steps; cur.combo = [];
          closeEditor();
          save();
        },
      });
      macroPanel.show(true);
      box.append(macroPanel.el);
      box.append(Object.assign(document.createElement("div"), { className: "ov-help", textContent: "Keys and mouse buttons only. Press keys to add them, or record them with their timing." }));
    }
    const cancel = document.createElement("div");
    cancel.innerHTML = `<button class="text" data-close-editor>Cancel</button>`;
    box.append(cancel);
    return box;
  }

  function openEditor(i, kind) {
    if (capture != null) endCapture();
    editor = { i, kind };
    if (kind === "macro") {
      macroPanel?.reset();
      const s = settings.slices[i];
      queueMicrotask(() => { if (macroPanel) macroPanel.steps = s.action === "Macro" ? s.macro ?? [] : []; });
      invoke("set_output_paused", { paused: true, keysOnly: true }).catch(() => {});
    }
    render();
  }

  /** The page was left or the window hidden: drop a pending key capture or open editor. */
  function leave() {
    if (capture != null) endCapture();
    if (editor) closeEditor();
  }
  document.addEventListener("visibilitychange", () => { if (document.hidden && !pane.hidden) leave(); });

  function closeEditor() {
    if (editor?.kind === "macro") invoke("set_output_paused", { paused: false, keysOnly: true }).catch(() => {});
    macroPanel?.show(false);
    editor = null;
    render();
  }

  function render() {
    if (!settings) return;
    if (iconPick != null && !settings.slices[iconPick]) iconPick = null;
    q("#ov-toast").checked = settings.toast;
    const sel = q("#ov-button");
    sel.innerHTML = `<option value="">Nothing (menu off)</option>` +
      buttons.map((b) => `<option value="${esc(b.id)}">${esc(b.label)}</option>`).join("");
    sel.value = settings.radial_button || "";
    pane.querySelectorAll("#ov-source button").forEach((b) => b.classList.toggle("on", b.dataset.src === settings.radial_source));
    pane.querySelectorAll("#ov-anim button").forEach((b) => b.classList.toggle("on", b.dataset.anim === (settings.animation || "fast")));
    q("#ov-tick").checked = settings.tick !== false;
    q("#ov-flick").checked = !!settings.flick;
    q("#ov-flick").closest("label").hidden = settings.radial_source === "right_pad";
    renderScope();
    const editing = scope === "everywhere" || wheels?.[scope]?.own;
    q("#ov-slices").hidden = !editing;
    q("#ov-add").closest(".ov-row").hidden = !editing;

    q("#ov-slices").innerHTML = settings.slices.map((s, i) => `
      <div class="ov-slice">
        <span class="ov-ico"><span class="icon">${esc(s.icon ? icon(s.icon) : "radio_button_unchecked")}</span></span>
        <span class="ov-pos">${i + 1}</span>
        <input type="text" data-f="label" data-i="${i}" maxlength="24" placeholder="Name" value="${esc(s.label)}">
        ${iconField(s, i)}
        ${actionSelect(s, i)}
        <span class="ov-tools">
          <button class="icon-btn" data-move="-1" data-i="${i}" title="Move earlier"${i === 0 ? " disabled" : ""}><span class="icon">arrow_upward</span></button>
          <button class="icon-btn" data-move="1" data-i="${i}" title="Move later"${i === settings.slices.length - 1 ? " disabled" : ""}><span class="icon">arrow_downward</span></button>
          <button class="icon-btn" data-del="${i}" title="Remove"><span class="icon">delete</span></button>
        </span>
        ${capture === i ? `<div class="ov-capture" style="grid-column: 1 / -1">${captureKind === "combo" ? "Press the keys together on your keyboard (for example Ctrl+Shift+Z)…" : "Press a key on your keyboard…"} <button class="text" data-cancel>Cancel</button></div>` : ""}
      </div>`).join("") || `<p class="ov-help">No choices yet. Add one to use the menu.</p>`;
    if (editor && settings.slices[editor.i]) q("#ov-slices").children[editor.i].append(editorRow(editor.i));
    else editor = null;
    q("#ov-add").disabled = settings.slices.length >= MAX_SLICES;
    renderMini();
  }

  function renderMini() {
    // Like the wheel itself: choices that do nothing yet are left out (overlay.rs).
    const slices = settings.slices.filter((s) => s.action);
    const n = slices.length;
    const svg = q("#ov-mini");
    if (!n) {
      const hint = settings.slices.length ? "Pick an action" : "No choices yet";
      svg.innerHTML = `<path class="ring" d="M0 -80A80 80 0 1 1 0 80A80 80 0 1 1 0 -80Z"/><circle r="26"/><text class="hint" y="-53">${hint}</text>`;
      return;
    }
    const pt = (r, d) => [r * Math.sin((d * Math.PI) / 180), -r * Math.cos((d * Math.PI) / 180)];
    const w = 360 / n;
    svg.innerHTML = slices.map((s, i) => {
      let d;
      if (n === 1) d = "M0 -80A80 80 0 1 1 0 80A80 80 0 1 1 0 -80Z";
      else {
        const [x0, y0] = pt(80, i * w - w / 2), [x1, y1] = pt(80, i * w + w / 2);
        d = `M0 0L${x0} ${y0}A80 80 0 ${w > 180 ? 1 : 0} 1 ${x1} ${y1}Z`;
      }
      const [tx, ty] = n === 1 ? [0, -52] : pt(54, i * w);
      return `<path d="${d}"/><text x="${tx}" y="${ty}">${esc(s.icon ? icon(s.icon) : "circle")}</text>`;
    }).join("") + `<circle r="26"/>`;
  }

  // ---------- wheels: everywhere / this profile / this game ----------

  function renderScope() {
    const row = q("#ov-scope-row");
    row.hidden = !wheels;
    if (!wheels) return;
    if (scope === "game" && !wheels.game) scope = "everywhere";
    pane.querySelector('#ov-scope [data-scope="game"]').hidden = !wheels.game;
    pane.querySelectorAll("#ov-scope button").forEach((b) => {
      b.classList.toggle("on", b.dataset.scope === scope);
      b.title = b.dataset.scope === "everywhere" ? "Used wherever no profile or game has its own" : wheels[b.dataset.scope]?.label ?? "";
    });
    const w = wheels[scope];
    const inUse = wheels.in_use === scope;
    const help = q("#ov-scope-help"), own = q("#ov-scope-own");
    own.hidden = scope === "everywhere";
    if (scope === "everywhere") {
      help.textContent = inUse ? "In use now." : `Not in use now: ${wheels[wheels.in_use]?.label ?? "another wheel"} has its own choices.`;
    } else if (w?.own) {
      help.textContent = `${w.label} has its own choices${inUse ? " (in use now)" : ""}.`;
      own.textContent = "Use the Everywhere choices again";
    } else {
      help.textContent = `${w?.label ?? ""} uses the ${scope === "game" ? "profile's" : "Everywhere"} choices.`;
      own.textContent = "Give it its own choices";
    }
  }

  /** "On screen in about 40 ms": from the button press (or Preview) to the menu being painted. */
  async function showLatency() {
    let v = null;
    try { v = await invoke("radial_latency"); } catch {}
    const el = q("#ov-latency");
    el.hidden = !v;
    if (v) {
      el.textContent = `Opens on screen in about ${Math.round(v.median_ms)} ms`;
      el.title = `Last ${v.samples} opens: last ${v.last_ms} ms, slowest ${v.max_ms} ms (from the controller's report to the menu being drawn)`;
    }
  }

  async function loadWheels() {
    try { wheels = await invoke("get_radial_wheels"); } catch { wheels = null; }
    if (!wheels) scope = "everywhere";
  }

  function useScope(next) {
    if (capture != null) endCapture();
    if (editor) closeEditor();
    if (scope === "everywhere") globalSlices = settings.slices;
    scope = next;
    settings.slices = scope === "everywhere" ? globalSlices : (wheels?.[scope]?.slices ?? []).map((x) => ({ ...x }));
    render();
  }

  async function setOwn(on) {
    try {
      const from = scope === "game" && wheels.profile.own ? wheels.profile.slices : globalSlices;
      wheels = await invoke("set_radial_wheel", { scope, slices: on ? from.map((x) => ({ ...x })) : null });
      settings.slices = on ? wheels[scope].slices : [];
      status(on ? "It has its own choices now; change them below." : "Saved");
    } catch (e) {
      status(String(e), "err");
    }
    render();
  }

  // ---------- saving ----------

  // The window is only kept open while something uses it. The global wheel always goes with
  // the settings; a profile's or game's own wheel is saved next to it.
  const withEnabled = () => ({
    ...settings,
    slices: scope === "everywhere" ? settings.slices : globalSlices,
    enabled: settings.toast || !!settings.radial_button,
  });

  /** Saves the settings (and the edited profile / game wheel); returns the cleaned-up slices. */
  async function persist() {
    const saved = await invoke("set_overlay_settings", { settings: withEnabled() });
    if (scope === "everywhere") {
      globalSlices = saved?.slices ?? settings.slices;
      return saved;
    }
    globalSlices = saved?.slices ?? globalSlices;
    wheels = await invoke("set_radial_wheel", { scope, slices: settings.slices });
    return { ...saved, slices: wheels?.[scope]?.slices ?? settings.slices };
  }

  async function save(where) {
    saver.cancel();
    try {
      const before = JSON.stringify(settings.slices.map((s) => s.action));
      settings = await persist();
      const after = JSON.stringify(settings.slices.map((s) => s.action));
      status(before !== after ? "Sorry, that key can't be sent yet. Try another one." : "Saved", before !== after ? "err" : "", where);
    } catch (e) {
      status(String(e), "err", where);
    }
    render();
  }

  function saveSoon() {
    saveTimer = 1;
    saver.call();
  }

  const setProfileNames = (view) => { profileNames = (view?.profiles ?? []).map((p) => p.name); };

  async function load() {
    try {
      [settings, buttons] = await Promise.all([invoke("get_overlay_settings"), buttons.length ? buttons : invoke("button_catalog"), UI?.loadSystem(), loadWheels(),
        invoke("list_profiles").then(setProfileNames, () => {})]);
      // Files from before the split had one "Show the overlay" switch over both parts.
      if (!settings.enabled) { settings.toast = false; settings.radial_button = null; }
      globalSlices = settings.slices;
      showLatency();
      if (scope !== "everywhere" && wheels?.[scope]) settings.slices = (wheels[scope].slices ?? []).map((x) => ({ ...x }));
      status("");
    } catch (e) {
      status(String(e), "err");
    }
    render();
  }

  // ---------- key capture ----------

  function startCapture(i, kind = "key") {
    if (editor) closeEditor();
    capture = i;
    captureKind = kind;
    pendingMods = [];
    document.activeElement?.blur(); // so Space/Enter are captured, not "clicked"
    invoke("set_output_paused", { paused: true, keysOnly: true }).catch(() => {});
    render();
  }
  function endCapture() {
    capture = null;
    invoke("set_output_paused", { paused: false, keysOnly: true }).catch(() => {});
    render();
  }
  function captured(action, combo = []) {
    const s = settings.slices[capture];
    s.action = action;
    s.combo = combo;
    s.macro = [];
    capture = null;
    invoke("set_output_paused", { paused: false, keysOnly: true }).catch(() => {});
    pendingMods = [];
    save();
  }
  const MODS = UI?.MODIFIERS ?? new Set(["ControlLeft", "ControlRight", "ShiftLeft", "ShiftRight", "AltLeft", "AltRight", "MetaLeft", "MetaRight"]);
  document.addEventListener("keydown", (e) => {
    if (capture == null || pane.hidden) return;
    e.preventDefault();
    e.stopPropagation();
    if (e.repeat) return;
    if (e.code === "Escape") return endCapture();
    if (captureKind !== "combo") return captured(`Key:${e.code}`);
    if (MODS.has(e.code)) { if (!pendingMods.includes(e.code)) pendingMods.push(e.code); return; }
    captured("Combo", [...pendingMods, e.code].slice(-4).map((c) => `Key:${c}`));
  }, true);
  document.addEventListener("keyup", (e) => {
    if (capture == null || pane.hidden || captureKind !== "combo") return;
    e.preventDefault();
    // Modifiers pressed and let go on their own are the combo (e.g. Ctrl+Shift).
    if (MODS.has(e.code) && pendingMods.includes(e.code)) captured("Combo", pendingMods.slice(-4).map((c) => `Key:${c}`));
  }, true);

  // Macro editor: keys typed outside its own inputs become taps (with the modifiers held), or
  // recorded steps while recording.
  const heldMods = (e) => [["ctrlKey", "ControlLeft"], ["shiftKey", "ShiftLeft"], ["altKey", "AltLeft"], ["metaKey", "MetaLeft"]]
    .filter(([k, code]) => e[k] && code !== e.code).map(([, code]) => `Key:${code}`);
  const onMacroKey = (e) => {
    if (editor?.kind !== "macro" || !macroPanel || pane.hidden || e.target.closest?.("input, select")) return;
    if (e.code === "Escape") return;
    e.preventDefault();
    if (macroPanel.recording) return macroPanel.record(e);
    if (e.type !== "keydown" || e.repeat || MODS.has(e.code)) return;
    macroPanel.addTap([...heldMods(e), `Key:${e.code}`]);
  };
  document.addEventListener("keydown", onMacroKey);
  document.addEventListener("keyup", onMacroKey);

  // ---------- events ----------

  // Icon picker: closes on a click outside it or Escape (arrow keys / D-pad move through the
  // grid with the app's spatial focus, shell/focusnav.js).
  document.addEventListener("pointerdown", (e) => {
    if (iconPick != null && !e.target.closest?.(".ov-icon-wrap")) closeIconPick(false);
  });
  pane.addEventListener("keydown", (e) => {
    if (iconPick != null && e.key === "Escape") { e.preventDefault(); closeIconPick(true); }
  });

  pane.addEventListener("change", (e) => {
    const t = e.target;
    if (!settings) return;
    if (t.id === "ov-button") { settings.radial_button = t.value || null; return save(); }
    if (t.id === "ov-tick") { settings.tick = t.checked; return save(); }
    if (t.id === "ov-flick") { settings.flick = t.checked; return save(); }
    if (t.dataset.f === "action") {
      const i = Number(t.dataset.i);
      if (t.value === "key" || t.value === "combo") return startCapture(i, t.value);
      if (["url", "run", "macro"].includes(t.value)) return openEditor(i, t.value);
      if (editor) { editor = null; macroPanel?.show(false); invoke("set_output_paused", { paused: false, keysOnly: true }).catch(() => {}); }
      Object.assign(settings.slices[i], { action: t.value, combo: [], macro: [] });
      return save();
    }
  });

  pane.addEventListener("input", (e) => {
    const t = e.target;
    if (!settings || !t.dataset.f || t.dataset.f === "action" || !t.dataset.i) return;
    const s = settings.slices[Number(t.dataset.i)];
    s[t.dataset.f] = t.value;
    saveSoon();
  });

  pane.addEventListener("click", async (e) => {
    const b = e.target.closest("button");
    if (!b || !settings) return;
    if (b.dataset.src) {
      settings.radial_source = b.dataset.src;
      return save();
    }
    if (b.dataset.anim) {
      settings.animation = b.dataset.anim;
      return save();
    }
    if (b.dataset.pickIcon != null) {
      if (capture != null) endCapture();
      const i = Number(b.dataset.pickIcon);
      if (iconPick === i) return closeIconPick(true);
      iconPick = i;
      render();
      (pane.querySelector(".ov-icon-pop .on") ?? pane.querySelector(".ov-icon-pop button"))?.focus();
      return;
    }
    if (b.dataset.icon != null) {
      settings.slices[Number(b.dataset.i)].icon = b.dataset.icon;
      closeIconPick(true);
      return save();
    }
    if (b.dataset.scope) return useScope(b.dataset.scope);
    if (b.id === "ov-scope-own") return setOwn(!wheels?.[scope]?.own);
    if (b.id === "ov-add") {
      if (capture != null) endCapture();
      settings.slices.push({ label: "", icon: ICONS[settings.slices.length % ICONS.length], action: "" });
      return save();
    }
    if (b.dataset.del != null) {
      iconPick = null;
      if (capture != null) endCapture();
      if (editor) closeEditor();
      settings.slices.splice(Number(b.dataset.del), 1);
      return save();
    }
    if (b.dataset.move) {
      iconPick = null;
      if (editor) closeEditor();
      const i = Number(b.dataset.i), j = i + Number(b.dataset.move);
      const list = settings.slices;
      if (j < 0 || j >= list.length) return;
      [list[i], list[j]] = [list[j], list[i]];
      return save();
    }
    if (b.hasAttribute("data-cancel")) return endCapture();
    if (b.hasAttribute("data-close-editor")) return closeEditor();
    if (b.dataset.edit) {
      const i = Number(b.dataset.i);
      if (b.dataset.edit === "combo") return startCapture(i, "combo");
      return openEditor(i, b.dataset.edit);
    }
    if (b.id === "ov-try-radial") preview("radial");
  });

  async function preview(what) {
    const where = what === "toast" ? "#ov-toast-status" : "#ov-status";
    if (saveTimer) { saver.cancel(); await invoke("set_overlay_settings", { settings: withEnabled() }).catch(() => {}); }
    sendTheme();
    try {
      await invoke("preview_overlay", { what });
      status("", "", where);
      if (what === "radial") showLatency();
    } catch (err) {
      status(what === "toast" && !settings.toast ? "Turn the pop-up on first." : String(err), "err", where);
    }
  }

  toastCard.addEventListener("change", (e) => {
    if (e.target.id !== "ov-toast" || !settings) return;
    settings.toast = e.target.checked;
    save("#ov-toast-status");
  });
  toastCard.addEventListener("click", (e) => {
    if (e.target.closest("#ov-try-toast") && settings) preview("toast");
  });
  listen("snippets-changed", () => { if (settings && capture == null && !editor) render(); });
  // Another profile or game: other wheels (reloaded when the page is shown again).
  // Also fires for renames: the "Switch profile" choices use the profiles' names.
  listen("profile-changed", async (e) => {
    setProfileNames(e.payload);
    if (!settings || pane.hidden || capture != null || editor) return;
    await load();
  });
  load();
})();
