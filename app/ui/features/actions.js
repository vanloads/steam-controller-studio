// Button actions, UI side (window.ActionsUI): the "What kind of press?" panel with its macro
// editor, the layer picker, the ready-made "Window control" layout, and the sentences that
// describe a binding. remap.js owns the remap flow (pick source, pick target, save) and
// radial.js the radial menu; both build their pieces from here. Binding targets are strings:
// a pad button id, `Key:<code>`, `Mouse:<name>`, `Sys:<name>`, `Url:<url>`, `Run:<program>` or
// `Run:["<program>", "<arg>", ...]`, `Sound:<id>`, `Jingle:<id>`, `Layer:<n>`, `Profile:<n>`.
// Rust side: features/actions (engine and model), remap.rs (store), shortcuts.rs (OS shortcuts).
window.ActionsUI = (() => {
  const { invoke, esc, toast } = Studio;
  // The four profiles' names (list_profiles), so "switch to profile" reads like the rest of the app.
  let profileNames = [];
  const setProfileNames = (view) => { profileNames = (view?.profiles ?? []).map((p) => p.name); };
  const profileName = (n) => (profileNames[n - 1] ? `profile “${profileNames[n - 1]}”` : `profile ${n}`);
  invoke("list_profiles").then(setProfileNames, () => {});
  Studio.listen("profile-changed", (e) => setProfileNames(e.payload));
  document.head.append(Object.assign(document.createElement("style"), { textContent: `
  .act-panel { width: 100%; order: 2; display: grid; grid-template-columns: minmax(0, 1fr); gap: var(--sp-3); max-height: 46vh; overflow: auto; padding: var(--sp-1); }
  .act-panel > * { min-width: 0; }
  .act-title { font: 500 var(--fs-xs)/var(--lh-xs) var(--md-font); letter-spacing: 0.5px; color: var(--text-help); }
  .act-kinds { display: flex; flex-wrap: wrap; gap: var(--sp-2); }
  .act-kinds button, .act-chip-btn {
    height: var(--ctl-h-sm); padding: 0 var(--sp-3); border-radius: var(--md-shape-sm); font-size: var(--fs-md);
    background: transparent; color: inherit; border: 1px solid var(--md-outline); max-width: 100%;
  }
  .act-chip-btn { white-space: nowrap; }
  .act-chip-label { overflow: hidden; text-overflow: ellipsis; min-width: 0; }
  .act-kinds button .icon { font-size: 18px; }
  .act-kinds button.on { background: var(--md-secondary-container); color: var(--md-on-secondary-container); border-color: transparent; }
  .act-opts { display: grid; gap: var(--sp-3); padding: var(--sp-3); border-radius: var(--md-shape-lg);
    background: color-mix(in srgb, var(--md-surface) 30%, transparent); }
  .act-opts:empty { display: none; }
  .act-row { display: flex; align-items: center; gap: var(--sp-2) var(--sp-3); flex-wrap: wrap; font-size: var(--fs-md); min-width: 0; }
  .act-row > span:first-child { font-weight: 500; }
  .act-row input[type=range] { flex: 1 1 140px; min-width: 0; }
  .act-row .seg button { height: var(--ctl-h-sm); padding: 0 var(--sp-3); font-size: var(--fs-md); color: inherit; }
  .act-val { min-width: 64px; font-weight: 500; }
  .act-hint { font-size: var(--fs-sm); line-height: var(--lh-sm); color: var(--text-help); }
  .act-steps { display: flex; flex-wrap: wrap; gap: var(--sp-2); min-height: var(--ctl-h-sm); align-items: center; }
  .act-step { display: inline-flex; align-items: center; gap: var(--sp-1); height: var(--ctl-h-sm); padding: 0 var(--sp-1) 0 var(--sp-3); font-size: var(--fs-md);
    border-radius: var(--md-shape-sm); background: var(--md-surface-container-high); color: var(--md-on-surface); }
  .act-step.wait { background: var(--md-surface-container); color: var(--md-on-surface-variant); }
  .act-step input { width: 56px; height: 24px; border: 1px solid var(--md-outline-variant); border-radius: var(--md-shape-xs);
    background: transparent; color: inherit; font: inherit; padding: 0 4px; }
  .act-step button { height: 24px; width: 24px; padding: 0; background: transparent; color: inherit; }
  .act-step button .icon { font-size: 16px; }
  .act-rec.on { background: var(--md-error-container); color: var(--md-on-surface); border-color: transparent; }
  .act-actions { display: flex; gap: var(--sp-2); flex-wrap: wrap; }
  .actions-layer-pick { display: grid; gap: var(--sp-2); margin: var(--sp-1) 0 var(--sp-2); }
  .actions-layer-pick .seg { display: flex; }
  .actions-layer-pick .seg button { flex: 1; padding: 0 var(--sp-2); font-size: var(--fs-sm); }
  .actions-layer-pick .seg button.live::after { content: ""; width: 6px; height: 6px; border-radius: 50%; background: var(--md-success); margin-left: 4px; }
  .bindings .layer-head { min-height: 0; background: none; padding: 12px 4px 2px; font: 500 13px/18px var(--md-font);
    color: var(--md-on-surface-variant); border-radius: 0 !important; }
  .bindings li.sentence .from { font: 400 14px/20px var(--md-font); }
  .bindings li.sentence .to { font-size: 14px; }
  .act-presets { display: grid; gap: var(--sp-2); margin: var(--sp-3) 0 var(--sp-1); }
  .act-presets .act-actions button { height: var(--ctl-h-sm); }
  .act-dialog { width: min(640px, calc(100vw - 32px)); max-height: calc(100vh - 48px); padding: 0; border: none;
    border-radius: var(--md-shape-xl); background: var(--md-surface-container-high); color: var(--md-on-surface); }
  .act-dialog::backdrop { background: color-mix(in srgb, var(--md-scrim) 45%, transparent); }
  .act-dialog form { display: grid; gap: var(--sp-3); padding: var(--sp-5); }
  .act-dialog h3 { margin: 0; font: 400 24px/32px var(--md-font); }
  .act-dialog .seg button { height: var(--ctl-h-sm); padding: 0 var(--sp-3); font-size: var(--fs-md); }
  .act-map { width: 100%; border-collapse: collapse; font-size: 13px; line-height: 18px; }
  .act-map td { padding: 6px 8px; border-top: 1px solid var(--md-outline-variant); vertical-align: top; }
  .act-map td:first-child { font-weight: 500; white-space: nowrap; }
  .act-map td.keys { white-space: nowrap; color: var(--md-on-surface-variant); }
  .act-map kbd { font: 500 12px/18px var(--md-font); padding: 0 6px; border-radius: var(--md-shape-xs);
    background: var(--md-surface-container-highest); }
  .act-map-scroll { max-height: 40vh; overflow: auto; border-radius: var(--md-shape-sm); }
  .act-warn { padding: 10px 14px; border-radius: var(--md-shape-lg); font-size: 13px; line-height: 18px;
    background: color-mix(in srgb, var(--md-error) 14%, transparent); }
  .act-warn ul { margin: 6px 0 0; padding-left: 18px; }
  .act-dialog .act-actions { justify-content: flex-end; }
  .act-sys { border-radius: var(--md-shape-lg); background: color-mix(in srgb, var(--md-surface) 30%, transparent); }
  .act-sys > summary { display: flex; align-items: center; gap: var(--sp-2); padding: var(--sp-2) var(--sp-3); cursor: pointer;
    font: 500 var(--fs-md)/var(--lh-md) var(--md-font); list-style: none; }
  .act-sys > summary::-webkit-details-marker { display: none; }
  .act-sys > summary::after { content: "expand_more"; font-family: "Material Symbols Rounded"; margin-left: auto; font-size: 20px; }
  .act-sys[open] > summary::after { content: "expand_less"; }
  .act-sys > summary .icon { font-size: 20px; }
  .act-sys-body { display: grid; gap: var(--sp-3); padding: 0 var(--sp-3) var(--sp-3); }
  .act-sys-body input[type=text] { flex: 1 1 160px; min-width: 0; }
  .act-fav { display: inline-flex; align-items: center; height: var(--ctl-h-sm); border-radius: var(--md-shape-sm);
    background: var(--md-surface-container-high); color: var(--md-on-surface); max-width: 100%; }
  .act-fav > button { height: 100%; background: transparent; color: inherit; padding: 0 var(--sp-2); min-width: 0; display: inline-flex; align-items: center; gap: var(--sp-1); }
  .act-fav > button:first-child { padding-left: var(--sp-3); }
  .act-fav .icon { font-size: 16px; }
  ` }));

  // ---------- Words ----------
  const MOD_NAMES = {
    ControlLeft: "Ctrl", ControlRight: "Right Ctrl", ShiftLeft: "Shift", ShiftRight: "Right Shift",
    AltLeft: "Alt", AltRight: "Right Alt",
    MetaLeft: Studio.linux ? "Super" : "Win", MetaRight: Studio.linux ? "Right Super" : "Right Win",
  };
  const MODIFIERS = new Set(Object.keys(MOD_NAMES));
  const MOUSE_NAMES = {
    Left: "left click", Right: "right click", Middle: "middle click", Back: "mouse back",
    Forward: "mouse forward", WheelUp: "scroll up", WheelDown: "scroll down",
  };

  // Saved sound snippets ([{id, name}], features/snippets.rs) and trackpad jingles
  // ([{id, name}], features/jingles.rs), set by remap.js. Outputs `Sound:<id>` / `Jingle:<id>`.
  let soundList = [];
  let jingleList = [];
  const panels = new Set(); // every panel's render(): the lists below are drawn in all of them
  const repaint = () => panels.forEach((r) => r());
  function setSounds(list) { soundList = list ?? []; repaint(); }
  function setJingles(list) { jingleList = list ?? []; repaint(); }
  const soundName = (o) => o.startsWith("Sound:") ? soundList.find((x) => x.id === o.slice(6))?.name
    : o.startsWith("Jingle:") ? jingleList.find((x) => x.id === o.slice(7))?.name : undefined;
  /** True when an output plays a snippet or jingle that no longer exists. */
  const isMissingSound = (o) => (o.startsWith("Sound:") || o.startsWith("Jingle:")) && soundName(o) === undefined;

  // OS shortcuts (features/shortcuts.rs). The catalog lists what this OS / desktop has.
  let sysCatalog = null; // { os, desktop, actions: [{ id, label, icon, group, keys }] }
  let favourites = []; // [{ name, url }]
  let sysLoading = null;
  function loadSystem() {
    sysLoading ??= (async () => {
      try { sysCatalog = await invoke("system_actions"); } catch { sysCatalog = null; }
      try { favourites = (await invoke("get_web_favourites"))?.sites ?? []; } catch { favourites = []; }
      repaint();
    })();
    return sysLoading;
  }
  const sysInfo = (id) => sysCatalog?.actions?.find((a) => a.id === id);
  const SYS_GROUPS = [["window", "Window"], ["session", "Screen"], ["media", "Media"], ["launch", "Open"]];
  const isShortcut = (o) => /^(Sys|Url|Run):/.test(o);
  const urlHost = (u) => u.replace(/^https?:\/\//i, "").split(/[/?#]/)[0].replace(/^www\./i, "");
  /** `Run:` payload -> [program, ...args]. */
  function runArgv(o) {
    const v = o.slice(4);
    if (v.trimStart().startsWith("[")) { try { return JSON.parse(v); } catch { return [v]; } }
    return [v];
  }
  const baseName = (p) => String(p ?? "").split(/[\\/]/).pop();
  /** "Snap window left", "Open example.com", "Start tool.exe". */
  function shortcutText(o) {
    if (o.startsWith("Sys:")) return sysInfo(o)?.label?.toLowerCase() ?? `system shortcut “${o.slice(4)}” (not on this PC)`;
    if (o.startsWith("Url:")) return `open ${urlHost(o.slice(4))}`;
    const [prog, ...args] = runArgv(o);
    return `start ${baseName(prog)}${args.length ? ` (${args.length} argument${args.length === 1 ? "" : "s"})` : ""}`;
  }
  /** Arguments typed in one line; "double quotes" keep spaces. */
  function splitArgs(line) {
    const out = [];
    const re = /"([^"]*)"|(\S+)/g;
    let m;
    while ((m = re.exec(line))) out.push(m[1] ?? m[2]);
    return out;
  }
  const runId = (prog, args) => args.length || prog.trimStart().startsWith("[") ? `Run:${JSON.stringify([prog, ...args])}` : `Run:${prog}`;

  async function saveFavourites(list) {
    try { favourites = (await invoke("set_web_favourites", { favourites: { sites: list } }))?.sites ?? list; } catch { favourites = list; }
    repaint();
  }

  /** "Website" row: an address field, "Open it", a star to keep it, and the favourites. */
  function websiteRow(onPick, current = "") {
    const box = el(`<div class="act-row"><span>Website</span>
      <input type="text" inputmode="url" placeholder="https://" spellcheck="false" aria-label="Website address">
      <button type="button" class="act-chip-btn act-go"><span class="icon">open_in_new</span>Open it</button>
      <button type="button" class="icon-btn act-star" title="Add to favourites"><span class="icon">star</span></button></div>`);
    const input = box.querySelector("input"), go = box.querySelector(".act-go"), star = box.querySelector(".act-star");
    input.value = current;
    const url = () => {
      let u = input.value.trim();
      if (u && !/^[a-z][a-z0-9+.-]*:/i.test(u)) u = `https://${u}`;
      return /^https?:\/\/[^\s/?#@]/i.test(u) ? u : null;
    };
    const check = () => {
      const u = url();
      go.disabled = !u;
      star.disabled = !u || favourites.length >= 12 || favourites.some((f) => f.url === u);
    };
    input.oninput = check;
    input.onkeydown = (e) => { if (e.key === "Enter" && url()) { e.preventDefault(); onPick(`Url:${url()}`); } };
    go.onclick = () => url() && onPick(`Url:${url()}`);
    star.onclick = () => url() && saveFavourites([...favourites, { name: "", url: url() }]);
    check();
    const wrap = el(`<div class="act-sys-site"></div>`);
    wrap.append(box);
    if (favourites.length) {
      const favs = el(`<div class="act-row"><span>Favourites</span></div>`);
      favourites.forEach((f, i) => {
        const fav = el(`<span class="act-fav"><button type="button"><span class="icon">public</span><span class="act-chip-label"></span></button><button type="button" title="Remove from favourites"><span class="icon">close</span></button></span>`);
        fav.querySelector(".act-chip-label").textContent = f.name || urlHost(f.url);
        fav.firstElementChild.title = f.url;
        fav.firstElementChild.onclick = () => onPick(`Url:${f.url}`);
        fav.lastElementChild.onclick = () => saveFavourites(favourites.filter((_, j) => j !== i));
        favs.append(fav);
      });
      wrap.append(favs);
    }
    return wrap;
  }

  /** "Program" row: a path (typed or picked), optional arguments, "Use it". */
  function programRow(onPick, current = null) {
    const box = el(`<div class="act-row"><span>Program</span>
      <input type="text" class="act-prog" placeholder="${Studio.linux ? "/usr/bin/program" : "C:\\Program Files\\…\\program.exe"}" spellcheck="false" aria-label="Program">
      <button type="button" class="act-chip-btn act-browse"><span class="icon">folder_open</span>Browse…</button>
      <input type="text" class="act-args" placeholder="Arguments (optional)" spellcheck="false" aria-label="Arguments">
      <button type="button" class="act-chip-btn act-use"><span class="icon">play_arrow</span>Use it</button></div>`);
    const prog = box.querySelector(".act-prog"), args = box.querySelector(".act-args"), use = box.querySelector(".act-use");
    if (current) {
      const [p, ...a] = runArgv(current);
      prog.value = p ?? "";
      args.value = a.map((x) => (/\s/.test(x) ? `"${x}"` : x)).join(" ");
    }
    const check = () => (use.disabled = !prog.value.trim());
    prog.oninput = check;
    box.querySelector(".act-browse").onclick = async () => {
      try {
        const p = await invoke("pick_game_path", { folder: false });
        if (p) { prog.value = p; check(); }
      } catch {}
    };
    use.onclick = () => prog.value.trim() && onPick(runId(prog.value.trim(), splitArgs(args.value)));
    check();
    return box;
  }

  /** A chip button: an icon and a label that is cut short when it doesn't fit. */
  function chip(icon, text, title, onclick) {
    const b = el(`<button type="button" class="act-chip-btn"><span class="icon"></span><span class="act-chip-label"></span></button>`);
    b.firstChild.textContent = icon;
    b.lastChild.textContent = text;
    if (title) b.title = title;
    b.onclick = onclick;
    return b;
  }
  /** A row of the panel: its name, then the chips. */
  function chipRow(name, chips) {
    const row = el(`<div class="act-row"><span>${name}</span></div>`);
    row.append(...chips);
    return row;
  }

  let sysOpen = false; // the "System & apps" group stays open across re-renders
  /** The "System & apps" group: system actions with icons, a website and a program. */
  function shortcutPicker(onPick) {
    loadSystem();
    const root = el(`<details class="act-sys"><summary><span class="icon">apps</span>System &amp; apps</summary><div class="act-sys-body"></div></details>`);
    root.open = sysOpen;
    root.addEventListener("toggle", () => (sysOpen = root.open));
    const body = root.querySelector(".act-sys-body");
    const meta = sysCatalog?.os === "linux" ? "Super" : "Windows key";
    for (const [g, name] of SYS_GROUPS) {
      const list = (sysCatalog?.actions ?? []).filter((a) => a.group === g);
      if (list.length) body.append(chipRow(name, list.map((a) => chip(a.icon, a.label, a.keys ? `Sends ${a.keys}` : a.label, () => onPick(a.id)))));
    }
    if (sysCatalog?.actions?.some((a) => a.keys.includes("Super") || a.keys.includes("Win"))) {
      const whose = sysCatalog.os === "linux" ? `your desktop's own key combinations (${sysCatalog.desktop === "kde" ? "KDE Plasma" : "GNOME"} defaults)` : "Windows' own key combinations";
      body.append(el(`<div class="act-hint">Shortcuts with the ${meta} send ${whose}; hover one to see which.</div>`));
    }
    body.append(websiteRow(onPick), programRow(onPick));
    return root;
  }

  function keyName(code) {
    if (MOD_NAMES[code]) return MOD_NAMES[code];
    if (/^Key.$/.test(code)) return code.slice(3);
    if (/^Digit.$/.test(code)) return code.slice(5);
    if (code.startsWith("Arrow")) return `${code.slice(5)} arrow`;
    if (code.startsWith("Numpad")) return `Numpad ${code.slice(6)}`;
    if (code === "Backquote") return "`";
    return code.replace(/([a-z])([A-Z])/g, "$1 $2");
  }

  /** ["Key:ControlLeft","Key:KeyZ"] -> "Ctrl+Z"; ["X"] -> "X"; ["Key:Space"] -> "Space key". */
  function outputText(outputs, label) {
    const groups = [];
    let keys = [];
    const flush = () => {
      if (keys.length) groups.push(keys.length === 1 ? `${keyName(keys[0])} key` : keys.map(keyName).join("+"));
      keys = [];
    };
    for (const o of outputs) {
      if (o.startsWith("Key:")) { keys.push(o.slice(4)); continue; }
      flush();
      if (o.startsWith("Mouse:")) groups.push(MOUSE_NAMES[o.slice(6)] ?? o.slice(6));
      else if (o.startsWith("Layer:")) groups.push(`layer ${o.slice(6)}`);
      else if (o.startsWith("Profile:")) groups.push(`switch to ${profileName(Number(o.slice(8)))}`);
      else if (o.startsWith("Sound:")) groups.push(isMissingSound(o) ? "missing sound (deleted)" : `play sound “${soundName(o)}”`);
      else if (o.startsWith("Jingle:")) groups.push(isMissingSound(o) ? "missing trackpad jingle" : `play trackpad jingle “${soundName(o)}”`);
      else if (isShortcut(o)) groups.push(shortcutText(o));
      else groups.push(label(o));
    }
    flush();
    const text = groups.join(" and ");
    return text.charAt(0).toUpperCase() + text.slice(1);
  }

  function stepText(s, label) {
    if ("wait" in s) return `Wait ${s.wait} ms`;
    const [kind, o] = Object.entries(s)[0];
    const what = o.startsWith("Key:") ? keyName(o.slice(4)) : outputText([o], label);
    return { down: `Hold ${what}`, up: `Let go of ${what}`, tap: `Tap ${what}` }[kind] ?? what;
  }

  const secs = (ms) => `${Number((ms / 1000).toFixed(2))} s`;

  function actionText(a, label) {
    const outs = a.outputs ?? [];
    if (!a.macro?.length) return outputText(outs, label);
    const m = `a macro (${a.macro.length} step${a.macro.length === 1 ? "" : "s"})`;
    return outs.length ? `${outputText(outs, label)}, then ${m}` : m.charAt(0).toUpperCase() + m.slice(1);
  }

  /**
   * One activator as a sentence split in two: { lead, target }, shown as "lead → target".
   * e.g. { lead: "Hold L4 for 0.4 s", target: "Ctrl+Z" }.
   */
  function describe(from, a, label) {
    const b = label(from);
    const on = a.on ?? "press";
    const what = actionText(a, label);
    const isLayer = (a.outputs ?? []).length === 1 && a.outputs[0].startsWith("Layer:");
    let lead;
    switch (on) {
      case "long": lead = `Hold ${b} for ${secs(a.ms ?? 400)}`; break;
      case "double": lead = `Double-tap ${b}`; break;
      case "release": lead = `Let go of ${b}`; break;
      default: lead = b;
    }
    if (a.style === "latch") return { lead, target: `${what}, held until the layer turns off` };
    if (a.style === "toggle") {
      lead = on === "press" ? `Tap ${b} to switch on or off` : `${lead} to switch on or off`;
    } else if (a.style === "turbo") {
      lead = on === "press" ? `Hold ${b} for turbo` : `${lead}, turbo`;
      return { lead, target: `${what}, ${a.hz ?? 10} per second` };
    } else if (isLayer && on === "press") {
      return { lead: `Hold ${b}`, target: `Use ${what.toLowerCase()}` };
    }
    return { lead, target: what };
  }

  function describeChord(c, label) {
    return { lead: `${c.buttons.map(label).join(" + ")} together`, target: actionText(c.action, label) };
  }

  // ---------- The "What kind of press?" panel ----------
  const KINDS = [
    ["press", "Plain press", "radio_button_checked"],
    ["long", "Long press", "timer"],
    ["double", "Double tap", "ads_click"],
    ["toggle", "Toggle", "toggle_on"],
    ["turbo", "Turbo", "bolt"],
    ["chord", "Chord", "join_inner"],
    ["macro", "Macro", "playlist_play"],
    ["layer", "Layer", "layers"],
  ];

  function el(html) {
    const t = document.createElement("template");
    t.innerHTML = html.trim();
    return t.content.firstElementChild;
  }

  /** Fills a .seg box with one button per [value, text]; `pick(value)` runs on a click. */
  function fillSeg(box, choices, current, pick) {
    box.innerHTML = "";
    for (const [v, text] of choices) {
      const b = el(`<button type="button">${text}</button>`);
      b.classList.toggle("on", v === current);
      b.onclick = () => pick(v);
      box.append(b);
    }
  }

  /**
   * Builds the panel. `hooks`:
   *   label(id)       short button name
   *   only            show just this kind, without the kind buttons (the radial menu's macro editor)
   *   kinds           the kinds offered (ids from KINDS; default all)
   *   onKind(kind)    a kind was picked
   *   onPick(outputs) a chip was clicked: a profile, sound or shortcut (same as pressing a target)
   *   onSave()        "Save" clicked (macro and layer kinds)
   */
  function createPanel(hooks) {
    const st = {
      kind: "press", timing: "press", longMs: 400, doubleMs: 250, hz: 10, chordMs: 60,
      layer: 1, layerStyle: "hold", steps: [], recording: false, lastEventAt: 0, partner: null,
    };
    const root = el(`<div class="act-panel" hidden>
      <div class="act-title">What kind of press?</div>
      <div class="act-kinds"></div>
      <div class="act-opts"></div>
    </div>`);
    const kinds = root.querySelector(".act-kinds");
    const opts = root.querySelector(".act-opts");
    for (const [id, text, icon] of KINDS.filter(([k]) => !hooks.kinds || hooks.kinds.includes(k))) {
      const b = el(`<button type="button" data-kind="${id}"><span class="icon">${icon}</span>${text}</button>`);
      b.onclick = () => setKind(id);
      kinds.append(b);
    }
    if (hooks.only) {
      st.kind = hooks.only;
      kinds.hidden = true;
      root.querySelector(".act-title").hidden = true;
    }

    function setKind(k) {
      st.kind = k;
      if (k !== "macro") st.recording = false;
      render();
      hooks.onKind?.(k);
    }

    function slider(name, min, max, step, value, fmt, set) {
      const row = el(`<label class="act-row"><span>${name}</span><input type="range" min="${min}" max="${max}" step="${step}" value="${value}"><span class="act-val"></span></label>`);
      const input = row.querySelector("input");
      const val = row.querySelector(".act-val");
      val.textContent = fmt(value);
      input.oninput = () => { set(Number(input.value)); val.textContent = fmt(Number(input.value)); };
      return row;
    }

    function seg(name, choices, current, set) {
      const row = el(`<div class="act-row"><span>${name}</span><div class="seg"></div></div>`);
      fillSeg(row.lastChild, choices, current, (v) => { set(v); render(); });
      return row;
    }

    /** What a press can do besides a key or a button: switch profile (not in a chord), play a
     * saved snippet (grip motors) or a trackpad jingle, or a system shortcut. */
    function targetRows(profiles) {
      const pick = (id) => hooks.onPick([id]);
      if (profiles) {
        opts.append(chipRow("Or switch to profile", [1, 2, 3, 4].map((n) => {
          const b = el(`<button type="button" class="act-chip-btn"></button>`);
          b.textContent = profileNames[n - 1] || String(n);
          b.title = `Profile ${n}`;
          b.onclick = () => pick(`Profile:${n}`);
          return b;
        })));
      }
      opts.append(chipRow("Or play a sound", soundList.length
        ? soundList.map((x) => chip("graphic_eq", x.name, `Play “${x.name}” on the grip motors`, () => pick(`Sound:${x.id}`)))
        : [el(`<span class="act-hint">Save a snippet under Tune › Haptic audio first.</span>`)]));
      if (jingleList.length) opts.append(chipRow("Or play a trackpad jingle", jingleList.map((x) => chip("music_note", x.name, "", () => pick(`Jingle:${x.id}`)))));
      opts.append(shortcutPicker(pick));
    }

    function renderSteps(box) {
      box.innerHTML = "";
      if (!st.steps.length) {
        box.append(el(`<span class="act-hint">No steps yet.</span>`));
        return;
      }
      st.steps.forEach((s, i) => {
        const chip = el(`<span class="act-step${"wait" in s ? " wait" : ""}"></span>`);
        if ("wait" in s) {
          chip.append("Wait ");
          const n = el(`<input type="number" min="0" max="10000" step="10" value="${s.wait}" aria-label="Wait in milliseconds">`);
          n.onchange = () => { s.wait = Math.max(0, Math.min(10000, Math.round(Number(n.value) || 0))); n.value = s.wait; };
          chip.append(n, " ms");
        } else {
          chip.append(stepText(s, hooks.label));
        }
        const x = el(`<button type="button" title="Remove this step"><span class="icon">close</span></button>`);
        x.onclick = () => { st.steps.splice(i, 1); render(); };
        chip.append(x);
        box.append(chip);
      });
    }

    function render() {
      for (const b of kinds.children) b.classList.toggle("on", b.dataset.kind === st.kind);
      opts.innerHTML = "";
      const hint = (t) => opts.append(el(`<div class="act-hint">${t}</div>`));
      switch (st.kind) {
        case "press":
          opts.append(seg("Fire", [["press", "As soon as it's pressed"], ["release", "When it's let go"]], st.timing, (v) => (st.timing = v)));
          targetRows(true);
          break;
        case "long":
          opts.append(slider("Hold for", 200, 1500, 50, st.longMs, secs, (v) => (st.longMs = v)));
          hint("A short press still does what it did before (or its plain-press remap).");
          targetRows(true);
          break;
        case "double":
          opts.append(slider("Second tap within", 150, 500, 10, st.doubleMs, (v) => `${v} ms`, (v) => (st.doubleMs = v)));
          hint("A single press waits this long before it fires, to rule out a double tap.");
          targetRows(true);
          break;
        case "toggle":
          hint("Press once to hold it down, press again to let go.");
          break;
        case "turbo":
          opts.append(slider("Rate", 2, 30, 1, st.hz, (v) => `${v} per second`, (v) => (st.hz = v)));
          hint("Presses and lets go over and over while you hold the button.");
          break;
        case "chord":
          opts.append(slider("Press both within", 30, 200, 10, st.chordMs, (v) => `${v} ms`, (v) => (st.chordMs = v)));
          hint(st.partner
            ? `Together with <b>${hooks.label(st.partner)}</b>. Now press what the chord should do.`
            : "Press the other button of the chord on the controller.");
          if (st.partner) targetRows(false);
          break;
        case "macro": {
          hint("Press keys, mouse buttons or controller buttons to add them as taps, or record keys with their real timing.");
          const box = el(`<div class="act-steps"></div>`);
          renderSteps(box);
          opts.append(box);
          const row = el(`<div class="act-actions"></div>`);
          const rec = el(`<button type="button" class="act-chip-btn act-rec${st.recording ? " on" : ""}"><span class="icon">${st.recording ? "stop" : "fiber_manual_record"}</span>${st.recording ? "Stop recording" : "Record keys"}</button>`);
          rec.onclick = () => { st.recording = !st.recording; st.lastEventAt = 0; render(); };
          const wait = el(`<button type="button" class="act-chip-btn"><span class="icon">hourglass_empty</span>Add a wait</button>`);
          wait.onclick = () => { if (st.steps.length < 64) st.steps.push({ wait: 100 }); render(); };
          const clear = el(`<button type="button" class="act-chip-btn"><span class="icon">delete_sweep</span>Clear</button>`);
          clear.onclick = () => { st.steps = []; render(); };
          const save = el(`<button type="button" class="primary">Save macro</button>`);
          save.disabled = !st.steps.length;
          save.onclick = () => { st.recording = false; hooks.onSave(); };
          row.append(rec, wait, clear, save);
          opts.append(row);
          break;
        }
        case "layer": {
          opts.append(seg("Layer", [[1, "1"], [2, "2"], [3, "3"]], st.layer, (v) => (st.layer = v)));
          opts.append(seg("How", [["hold", "While held"], ["toggle", "Tap to switch on or off"]], st.layerStyle, (v) => (st.layerStyle = v)));
          hint("Pick the layer under Remaps to choose what buttons do while it's on. Buttons without a remap there keep their usual one.");
          const row = el(`<div class="act-actions"><button type="button" class="primary">Save</button></div>`);
          row.firstChild.onclick = () => hooks.onSave();
          opts.append(row);
          break;
        }
      }
    }

    /** Recording: every key down/up becomes a step, with the real gap as a wait (10 ms steps). */
    function record(e) {
      if (e.repeat || st.steps.length >= 63) return;
      const now = performance.now();
      if (st.lastEventAt) {
        const gap = Math.min(10000, Math.round((now - st.lastEventAt) / 10) * 10);
        if (gap >= 10) st.steps.push({ wait: gap });
      }
      st.lastEventAt = now;
      st.steps.push({ [e.type === "keydown" ? "down" : "up"]: `Key:${e.code}` });
      render();
    }

    /** A target picked while the macro kind is on: modifiers held around a tap of the last one. */
    function addTap(outputs) {
      if (st.steps.length + outputs.length * 2 > 64) return;
      const mods = outputs.slice(0, -1);
      mods.forEach((o) => st.steps.push({ down: o }));
      st.steps.push({ tap: outputs[outputs.length - 1] });
      [...mods].reverse().forEach((o) => st.steps.push({ up: o }));
      render();
    }

    /** The activator to save for `outputs` (the chord's action for the chord kind). */
    function build(outputs = []) {
      switch (st.kind) {
        case "press": return { on: st.timing, style: "hold", outputs };
        case "long": return { on: "long", style: "hold", outputs, ms: st.longMs };
        case "double": return { on: "double", style: "hold", outputs, ms: st.doubleMs };
        case "toggle": return { on: "press", style: "toggle", outputs };
        case "turbo": return { on: "press", style: "turbo", outputs, hz: st.hz };
        case "chord": return { on: "press", style: "hold", outputs };
        case "macro": return { on: "press", style: "hold", outputs: [], macro: st.steps.map((s) => ({ ...s })) };
        case "layer": return { on: "press", style: st.layerStyle, outputs: [`Layer:${st.layer}`] };
      }
    }

    function reset() {
      sysOpen = false; // a new remap starts with "System & apps" folded
      st.recording = false;
      st.kind = hooks.only ?? "press";
      st.timing = "press";
      st.steps = [];
      st.partner = null;
      render();
    }

    render();
    panels.add(render);
    return {
      el: root,
      get kind() { return st.kind; },
      get recording() { return st.recording; },
      get chordMs() { return st.chordMs; },
      get partner() { return st.partner; },
      get steps() { return st.steps.map((x) => ({ ...x })); },
      set steps(list) { st.steps = (list ?? []).map((x) => ({ ...x })); render(); },
      set partner(id) { st.partner = id; render(); },
      /** Kinds where the next key / button / mouse pick saves at once. */
      get capturesTarget() { return !["macro", "layer"].includes(st.kind) && !(st.kind === "chord" && !st.partner); },
      show(on) { root.hidden = !on; if (!on && st.recording) { st.recording = false; render(); } },
      build, reset, record, addTap,
    };
  }

  /** The "New remaps go on: Base / Layer 1..3" picker for the sidebar. */
  function createLayerPicker(onChange) {
    const root = el(`<div class="actions-layer-pick">
      <span class="control-label">New remaps go on</span>
      <div class="seg"></div>
    </div>`);
    const box = root.querySelector(".seg");
    let current = 0, live = 0;
    ["Base", "Layer 1", "Layer 2", "Layer 3"].forEach((n, i) => {
      const b = el(`<button type="button">${n}</button>`);
      b.onclick = () => { current = i; paint(); onChange(i); };
      box.append(b);
    });
    function paint() {
      [...box.children].forEach((b, i) => {
        b.classList.toggle("on", i === current);
        b.classList.toggle("live", i === live && i !== 0);
        b.title = i === live && i !== 0 ? "On right now" : "";
      });
    }
    paint();
    return {
      el: root,
      get value() { return current; },
      setLive(n) { live = n; paint(); },
    };
  }

  // ---------- Ready-made layouts ("Window control") ----------

  const kbd = (keys) => keys ? keys.split("+").map((k) => `<kbd>${esc(k)}</kbd>`).join("+") : "";

  /**
   * The "Ready-made layouts" block for the Controller page sidebar. `hooks`:
   *   label(id)      short button name
   *   onApplied(set) the new binding set after applying or undoing
   */
  function createPresets(hooks) {
    const root = el(`<div class="act-presets">
      <span class="control-label">Ready-made layouts</span>
      <div class="act-actions">
        <button type="button" class="act-chip-btn act-open"><span class="icon">select_window</span>Window control…</button>
        <button type="button" class="act-chip-btn act-undo" hidden><span class="icon">undo</span>Undo layout</button>
      </div>
    </div>`);
    const dlg = el(`<dialog class="act-dialog" aria-label="Window control layout"><form method="dialog">
      <h3>Window control</h3>
      <div class="act-hint">Hold a back button to turn the controller into a window manager: snap windows, switch
        virtual desktops, Alt+Tab, Task View. It uses Windows' own shortcuts, so it works in every app.
        Needs <b>Send key &amp; mouse remaps to Windows</b> on.</div>
      <div class="act-row"><span>Hold</span><div class="seg act-hold"></div></div>
      <div class="act-row"><span>On layer</span><div class="seg act-layer"></div></div>
      <div class="act-map-scroll"><table class="act-map"><tbody></tbody></table></div>
      <div class="act-warn" hidden></div>
      <div class="act-hint act-undo-hint">Your current remaps are saved first, so Undo layout puts them back exactly (it also undoes changes made after applying).</div>
      <div class="act-actions">
        <button type="button" class="ghost act-cancel">Cancel</button>
        <button type="button" class="primary act-apply">Apply</button>
      </div>
    </form></dialog>`);
    document.body.append(dlg);
    // Linux: desktops don't share Windows' window shortcuts, so there's no ready-made layout.
    if (Studio.linux) root.hidden = true;
    const undo = root.querySelector(".act-undo");
    let hold = "L4", layer = 1, preview = null;
    const line = ({ lead, target }) => `${lead} → ${target}`;

    function paint() {
      fillSeg(dlg.querySelector(".act-hold"), ["L4", "R4", "L5", "R5"].map((h) => [h, h]), hold, (v) => { hold = v; load(); });
      fillSeg(dlg.querySelector(".act-layer"), [[1, "1"], [2, "2"], [3, "3"]], layer, (v) => { layer = v; load(); });
      const body = dlg.querySelector("tbody");
      const warn = dlg.querySelector(".act-warn");
      dlg.querySelector(".act-apply").disabled = !preview;
      if (!preview) { body.innerHTML = ""; warn.hidden = true; return; }
      body.innerHTML = preview.preset.rows.map((r) => `<tr>
        <td>${esc({ press: hooks.label(r.button), hold: `Hold ${hooks.label(r.button)}`, long: `Hold ${hooks.label(r.button)} for ${secs(400)}` }[r.gesture] ?? hooks.label(r.button))}</td>
        <td>${esc(r.does)}</td><td class="keys">${kbd(r.keys)}</td></tr>`).join("");
      const lost = [
        ...preview.replaces.map((b) => b.activators.map((a) => line(describe(b.from, a, hooks.label))).join("; ")),
        ...preview.replaces_chords.map((c) => line(describeChord(c, hooks.label))),
      ];
      warn.hidden = false;
      warn.innerHTML = lost.length
        ? `This replaces every binding on layer ${layer}, and what ${esc(hooks.label(hold))} does on the base layer:<ul>${lost.map((t) => `<li>${esc(t)}</li>`).join("")}</ul>`
        : `This replaces bindings on layer ${layer} and what ${esc(hooks.label(hold))} does (both are free now). Your other remaps stay.`;
    }

    async function load() {
      try {
        preview = await invoke("window_preset", { hold, layer });
      } catch (e) {
        preview = null;
        toast(`Couldn't build the layout: ${e}`);
      }
      paint();
    }

    /** Undo shows while this profile has a backup from an earlier layout. */
    async function refreshUndo() {
      undo.hidden = !(await invoke("has_preset_backup").catch(() => false));
    }

    /** Runs a command that answers with the new binding set (apply, undo). */
    async function swap(cmd, args, done, failed) {
      try {
        const set = await invoke(cmd, args);
        dlg.close();
        hooks.onApplied(set);
        toast(done);
      } catch (e) {
        toast(`${failed}: ${e}`);
      }
      refreshUndo();
    }

    root.querySelector(".act-open").onclick = () => {
      preview = null;
      paint();
      dlg.showModal();
      load();
    };
    dlg.querySelector(".act-cancel").onclick = () => dlg.close();
    dlg.querySelector(".act-apply").onclick = () => swap("apply_window_preset", { hold, layer },
      `Window control is on ${hooks.label(hold)}. Hold it and press the D-pad to snap a window.`, "Couldn't apply it");
    undo.onclick = () => {
      if (confirm("Put back the remaps you had before the last ready-made layout? Changes made since then are undone too.")) swap("undo_preset", undefined, "Your earlier remaps are back.", "Couldn't undo");
    };
    refreshUndo();
    return { el: root, refresh: refreshUndo };
  }

  return {
    describe, describeChord, keyName, MODIFIERS, createPanel, createLayerPicker, createPresets, setSounds, setJingles, isMissingSound,
    loadSystem, shortcutText, websiteRow, programRow, SYS_GROUPS, get system() { return sysCatalog; },
    get sounds() { return soundList; }, get jingles() { return jingleList; },
  };
})();
