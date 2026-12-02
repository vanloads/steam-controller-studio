// Profiles page: four named sets of remaps, LED colour, gyro, trackpad and stick settings.
// Switch here or with Steam + D-pad. Sub-pages (core.js MAP): Light (lighting.js) and Import
// from Steam (steam_import.js); radial.js adds the "pop-up on switch" card to this page.
// Rust side: app/src-tauri/src/features/profiles.rs. Also adds the "Profile: ..." pill in the
// top bar and a line in the Controller page's sidebar saying which profile edits are saved to.
// The "Switch automatically" card (per-game profiles) and the "Game mode" card (game folders,
// Game / Desktop profiles, Steam + View) talk to features/autoprofile.rs.
(() => {
  const { invoke, listen } = Studio;
  const ARROW_SIGNS = ["↑", "→", "↓", "←"];
  let view = null; // { active, profiles: [{ index, name, color, remaps, summary }], channel_max }

  const css = document.createElement("style");
  css.textContent = `
    /* Tags (.prof-chip), swatches, help text, form rows, small buttons and the "Saving to ..." line are shared (style.css). */
    .prof-list { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 200px), 1fr)); gap: var(--page-gap); }
    /* A column, so the "Use this profile" button sits at the bottom of every card in a row. */
    .prof-card { display: flex; flex-direction: column; gap: var(--card-gap); min-width: 0; }
    .prof-card .prof-use { margin-top: auto; }
    .prof-card.active { border-color: var(--accent); box-shadow: 0 0 0 1px var(--accent), 0 0 24px var(--accent-soft); }
    .prof-badge { font: 600 var(--fs-xs)/var(--lh-xs) var(--md-font); letter-spacing: 0.1px; color: var(--accent); }
    .prof-badge.off { color: var(--text-help); font-weight: 400; }
    /* A one-line textarea that grows, so long names wrap instead of being cut off. */
    .prof-name { width: calc(100% + 9px); box-sizing: border-box; font: 700 var(--fs-h3)/24px var(--md-font); color: var(--text);
      background: transparent; border: 1px solid transparent; border-radius: var(--r-field); padding: var(--sp-1) var(--sp-2); margin-left: -9px;
      resize: none; overflow: hidden; field-sizing: content; min-height: 34px; height: auto; overflow-wrap: anywhere; }
    .prof-name:hover { border-color: var(--line); }
    .prof-name:focus { outline: none; border-color: var(--accent); background: var(--bg); }
    .prof-row { display: flex; align-items: center; gap: var(--sp-2) var(--sp-3); flex-wrap: wrap; color: var(--text-help); font-size: var(--fs-sm); line-height: var(--lh-sm); }
    .prof-swatch.none { background: repeating-linear-gradient(45deg, var(--panel), var(--panel) 4px, var(--line) 4px, var(--line) 8px); }
    .prof-row button.link { height: auto; background: none; border: none; padding: 0; color: var(--text-help); text-decoration: underline; font-size: var(--fs-sm); }
    .prof-keys { line-height: 28px; }
    .prof-keys kbd { display: inline-block; padding: 0 6px; border: 1px solid var(--btn-edge); border-bottom-width: 2px; border-radius: var(--r-chip);
      background: var(--btn); color: var(--text); font: 500 var(--fs-xs)/20px var(--md-font); }
    .prof-pill { padding: 4px 10px; border-radius: var(--r-chip); font-size: var(--fs-xs);
      background: var(--panel); border: 1px solid var(--line); color: var(--text); display: inline-flex; align-items: center; gap: var(--sp-2); }
    .prof-pill .prof-dot { width: 8px; height: 8px; border-radius: 50%; background: var(--muted); }
    .prof-side { color: var(--text-help); font-size: var(--fs-sm); line-height: var(--lh-sm); margin: calc(-1 * var(--sp-1)) 0 var(--sp-3); }
    .prof-side b { color: var(--text); }
    .prof-card.active .prof-chip { background: var(--md-secondary-container, var(--panel)); color: var(--md-on-secondary-container, var(--text)); }
    .side > .prof-saving { margin: calc(-1 * var(--sp-1)) 0 var(--sp-3); }
    /* "Switch automatically" (per-game profiles) */
    .auto-card { display: grid; gap: var(--card-gap); }
    .auto-card h2 { margin: 0; }
    .auto-rules { display: grid; gap: var(--sp-2); margin: 0; padding: 0; list-style: none; }
    .auto-rule { display: grid; grid-template-columns: minmax(0, 1fr) auto minmax(120px, 200px) auto; gap: var(--sp-2); align-items: center; }
    .auto-rule input[type=text] { min-width: 0; width: 100%; box-sizing: border-box; }
    .auto-rule .auto-arrow { color: var(--text-help); font-size: var(--fs-sm); }
    .auto-rule.hit input[type=text] { box-shadow: inset 0 0 0 1px var(--md-primary); }
    .auto-pick { display: flex; flex-wrap: wrap; gap: var(--sp-2); }
    .auto-pick:empty { display: none; }
    .auto-pick button { max-width: 100%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    /* Game / Desktop chip on the Controller page: a small button. */
    .game-mode-chip { height: var(--ctl-h-sm); padding: 0 var(--sp-3); margin: calc(-1 * var(--sp-1)) 0 var(--sp-3); font-size: var(--fs-sm); max-width: 100%; }
    .game-mode-chip .icon { font-size: 18px; }
    .game-mode-chip.game { background: var(--md-tertiary-container, var(--accent-soft)); color: var(--md-on-tertiary-container, var(--text)); }
    .game-mode-chip[hidden] { display: none; }
    @media (max-width: 560px) { .auto-rule { grid-template-columns: minmax(0, 1fr) minmax(100px, 1fr) auto; } .auto-rule .auto-arrow { display: none; } }
  `;
  document.head.append(css);

  const pane = Studio.addTab({
    id: "profiles",
    title: "Profiles",
    onShow: refresh,
    html: `
      <div class="card">
        <div>Each profile has its own button remaps, light colour, gyro, trackpad and stick settings. Pick one below,
          or switch any time from the controller: hold <b>Steam</b> and press a direction on the D-pad.
          The light changes and the controller gives a small click so you know it worked.</div>
        <div class="prof-keys" id="profiles-keys"></div>
        <div class="prof-keys">Changes you make under <b>Controller</b>, <b>Sticks</b>, <b>Trackpads</b> and <b>Gyro</b>
          are saved to the profile in use. Gyro and stick calibration belong to the controller, so every profile shares them.
          Click a name to rename it.</div>
      </div>
      <div class="prof-list" id="profiles-list"></div>
      <div class="play-status" id="profiles-status"></div>
      <div class="card auto-card" id="game-link">
        <h2>Games</h2>
        <div class="auto-hint">Game folders, the default game layout, per-game presets and automatic Game mode
          are on the <b>Games</b> page. The four profiles here are for the desktop.</div>
        <div class="auto-actions"><button type="button" id="game-open"><span class="icon">sports_esports</span>Open Games</button></div>
      </div>
      <div class="card auto-card" id="auto-card">
        <label class="switch"><input type="checkbox" id="auto-on"><span><h2>Switch automatically</h2></span></label>
        <div class="auto-hint">When a program's window comes to the front, use the profile you picked for it.
          If you switch profile yourself, your choice stays until another program comes to the front.</div>
        <ul class="auto-rules" id="auto-rules"></ul>
        <div class="auto-hint" id="auto-empty">No programs yet. Add the game you're playing, or pick from the open windows.</div>
        <div class="auto-actions">
          <button type="button" id="auto-front"><span class="icon">timer</span>Add the program in front</button>
          <button type="button" id="auto-list"><span class="icon">select_window</span>Pick from open windows</button>
          <button type="button" id="auto-add"><span class="icon">add</span>Type a name</button>
        </div>
        <div class="auto-pick" id="auto-pick"></div>
        <div class="auto-fallback"><span>When no program matches</span><select id="auto-fallback"></select></div>
        <div class="auto-hint">A name like <b>RocketLeague.exe</b> (or just <b>rocketleague</b>) matches that program anywhere.
          A path like <b>D:\\Games\\*</b> matches every program in that folder. <b>*</b> and <b>?</b> are wildcards; the first match wins.</div>
        <div class="play-status" id="auto-status"></div>
      </div>`,
  });
  const $ = (id) => pane.querySelector(`#${id}`);

  // Top-bar pill and Controller-page sidebar line.
  const pill = document.createElement("button");
  pill.className = "prof-pill";
  pill.title = "Profile in use. Click to see all profiles.";
  pill.innerHTML = `<span class="prof-dot"></span><span class="prof-pill-name"></span>`;
  pill.onclick = () => Studio.show("profiles-view");
  document.getElementById("status")?.before(pill);
  const sideLine = document.createElement("p");
  sideLine.className = "prof-side";
  document.querySelector("#remap-view .side h2")?.after(sideLine);
  const modeChip = document.createElement("button");
  modeChip.type = "button";
  modeChip.className = "game-mode-chip";
  modeChip.hidden = true;
  modeChip.onclick = async () => {
    try { await invoke("toggle_game_mode"); } catch (e) { toast(String(e)); }
  };
  sideLine.after(modeChip);

  const max = () => view?.channel_max ?? 200;
  const hex = (c) => "#" + [c.r, c.g, c.b]
    .map((v) => Math.min(255, Math.round((v / max()) * 255)).toString(16).padStart(2, "0")).join("");
  const fromHex = (h) => {
    const s = (i) => Math.round((parseInt(h.slice(i, i + 2), 16) / 255) * max());
    return { r: s(1), g: s(3), b: s(5), w: 0 };
  };
  const shortcut = (i) => `Steam + D-pad ${ARROW_SIGNS[i]}`;

  const escapeHtml = Studio.esc;

  function status(text, kind = "") {
    const el = $("profiles-status");
    el.textContent = text;
    el.className = `play-status ${kind}`;
  }

  const toast = Studio.toast;

  function renderChrome() {
    const p = view.profiles[view.active];
    const g = view.game;
    pill.querySelector(".prof-pill-name").textContent = g ? `Game: ${g.game_name}` : `Profile: ${p.name}`;
    pill.title = g ? `Game mode: ${g.game_name}, ${g.preset_name}. Click to see your games.` : `Profile in use: ${p.name}. Click to see all profiles.`;
    pill.onclick = () => Studio.show(g ? "games-view" : "profiles-view");
    pill.querySelector(".prof-dot").style.background = p.color ? hex(p.color) : "";
    const full = g && !g.overlay; // a game's full preset is open: edits go there
    sideLine.innerHTML = full ? "Saving to <b></b>" : "Saving to profile <b></b>";
    sideLine.querySelector("b").textContent = full ? `${g.game_name} · ${g.preset_name}` : p.name;
    $("profiles-keys").innerHTML = view.profiles
      .map((q, i) => `<kbd>Steam</kbd> + <kbd>${ARROW_SIGNS[i]}</kbd> ${escapeHtml(q.name)}`)
      .join("&nbsp;&nbsp;·&nbsp;&nbsp;");
  }

  function render() {
    if (!view) return;
    renderChrome();
    renderAuto();
    renderModeChip();
    const list = $("profiles-list");
    // Don't rebuild under the user's cursor while a name is being typed.
    const focused = document.activeElement;
    if (focused && list.contains(focused) && focused.classList.contains("prof-name")) return;
    list.innerHTML = "";
    for (const p of view.profiles) {
      const active = p.index === view.active && !view.game;
      const card = document.createElement("div");
      card.className = `card prof-card${active ? " active" : ""}`;
      card.innerHTML = `
        <span class="prof-badge${active ? "" : " off"}"></span>
        <textarea class="prof-name" rows="1" maxlength="40" spellcheck="false" title="Click to rename"></textarea>
        <div class="prof-row">
          <label class="prof-swatch" title="Pick the light colour for this profile"><input type="color"></label>
          <span class="prof-color-text"></span>
          <button class="link prof-clear" hidden>remove colour</button>
        </div>
        <div class="prof-row prof-count"></div>
        <div class="prof-summary"></div>
        <button class="prof-use"></button>`;
      card.querySelector(".prof-badge").textContent = shortcut(p.index);

      const name = card.querySelector(".prof-name");
      name.value = p.name;
      name.addEventListener("keydown", (e) => {
        if (e.key === "Enter") { e.preventDefault(); name.blur(); }
        if (e.key === "Escape") { name.value = p.name; name.blur(); }
      });
      name.addEventListener("blur", async () => {
        const v = name.value.replace(/\s+/g, " ").trim();
        if (!v || v === p.name) { name.value = p.name; return; }
        try {
          view = await invoke("rename_profile", { index: p.index, name: v });
          status("Name saved", "ok");
        } catch (e) {
          status(String(e), "err");
        }
        render();
      });

      const sw = card.querySelector(".prof-swatch");
      const picker = sw.querySelector("input");
      const clear = card.querySelector(".prof-clear");
      const colorText = card.querySelector(".prof-color-text");
      if (p.color) {
        sw.style.background = hex(p.color);
        picker.value = hex(p.color);
        colorText.textContent = "Light colour";
        clear.hidden = false;
      } else {
        sw.classList.add("none");
        colorText.textContent = "No colour of its own (uses the default light)";
      }
      // Preview while picking, save when the picker closes.
      picker.addEventListener("input", () => { sw.classList.remove("none"); sw.style.background = picker.value; });
      picker.addEventListener("change", () => setColor(p.index, fromHex(picker.value)));
      clear.onclick = () => setColor(p.index, null);

      const n = p.remaps;
      card.querySelector(".prof-count").textContent = n === 0 ? "No remaps yet" : n === 1 ? "1 remap" : `${n} remaps`;
      const summary = card.querySelector(".prof-summary");
      for (const line of p.summary ?? []) {
        const chip = document.createElement("span");
        chip.className = "prof-chip";
        chip.textContent = line;
        summary.append(chip);
      }

      const use = card.querySelector(".prof-use");
      use.textContent = active ? "In use" : "Use this profile";
      use.disabled = active;
      if (!active) use.classList.add("primary");
      use.onclick = () => activate(p.index);
      list.append(card);
    }
  }

  async function setColor(index, color) {
    try {
      view = await invoke("set_profile_color", { index, color });
      status(color ? "Colour saved" : "Colour removed", "ok");
    } catch (e) {
      status(String(e), "err");
    }
    render();
  }

  async function activate(index) {
    try {
      view = await invoke("activate_profile", { index });
      status(`Now using ${view.profiles[index].name}`, "ok");
    } catch (e) {
      status(String(e), "err");
    }
    render();
  }

  async function refresh() {
    try {
      view = await invoke("list_profiles");
      render();
    } catch (e) {
      status(String(e), "err");
    }
  }

  // ---------- Switch automatically (per-game profiles) ----------

  let auto = null; // { config: { enabled, rules: [{ pattern, profile, enabled }], fallback }, last }
  const autoSaver = Studio.debounced(async () => {
    try {
      const res = await invoke("set_autoprofile", { config: auto.config });
      // Keep what's being typed; take the cleaned list otherwise.
      const typing = $("auto-rules").contains(document.activeElement);
      auto = typing ? { ...res, config: { ...res.config, rules: auto.config.rules } } : res;
      renderAuto();
    } catch (e) {
      autoStatus(String(e), "err");
    }
  });
  const profileName = (i) => view?.profiles?.[i]?.name ?? `Profile ${i + 1}`;

  function autoStatus(text, kind = "") {
    const el = $("auto-status");
    el.textContent = text;
    el.className = `play-status ${kind}`;
  }

  function profileOptions(sel, current, extra) {
    sel.innerHTML = "";
    if (extra) sel.append(new Option(extra, ""));
    for (let i = 0; i < 4; i++) sel.append(new Option(profileName(i), String(i)));
    sel.value = current == null ? "" : String(current);
  }

  function renderAuto() {
    if (!auto) return;
    const c = auto.config;
    $("auto-on").checked = c.enabled;
    const list = $("auto-rules");
    const focused = document.activeElement;
    if (!(focused && list.contains(focused) && focused.tagName === "INPUT")) {
      list.innerHTML = "";
      c.rules.forEach((r, i) => {
        const li = document.createElement("li");
        li.className = "auto-rule";
        li.innerHTML = `<input type="text" spellcheck="false" placeholder="Program name or path" aria-label="Program">
          <span class="auto-arrow">uses</span><select aria-label="Profile"></select>
          <button type="button" title="Remove"><span class="icon">close</span></button>`;
        const input = li.querySelector("input");
        input.value = r.pattern;
        input.oninput = () => { r.pattern = input.value; saveAuto(600); };
        input.onblur = () => saveAuto(0);
        const sel = li.querySelector("select");
        profileOptions(sel, r.profile);
        sel.onchange = () => { r.profile = Number(sel.value); saveAuto(0); };
        li.querySelector("button").onclick = () => { c.rules.splice(i, 1); saveAuto(0); renderAuto(); };
        if (auto.last?.rule && auto.last.rule === r.pattern) li.classList.add("hit");
        list.append(li);
      });
    }
    $("auto-empty").hidden = c.rules.length > 0;
    profileOptions($("auto-fallback"), c.fallback, "Stay on the current profile");
    for (const o of [...$("auto-fallback").options].slice(1)) o.text = `Go back to ${o.text}`;
    if (auto.last && !$("auto-status").dataset.busy) {
      const l = auto.last;
      const kind = l.why?.kind;
      if (kind === "rule" || kind === "fallback") {
        autoStatus(`Last switch: ${profileName(l.profile)}, because ${l.app} came to the front${l.rule ? "" : " (no program matched)"}.`, "ok");
      }
    }
  }

  async function saveAuto(delay) {
    autoSaver.call(delay);
  }

  function addRule(pattern) {
    const c = auto.config;
    const name = pattern.trim();
    if (name && c.rules.some((r) => r.pattern.toLowerCase() === name.toLowerCase())) {
      autoStatus(`${name} is already in the list.`, "");
      return;
    }
    c.rules.push({ pattern: name, profile: view?.active ?? 0, enabled: true });
    if (!c.enabled && name) c.enabled = true;
    renderAuto();
    if (name) saveAuto(0);
    else $("auto-rules").lastElementChild?.querySelector("input")?.focus();
  }

  async function addFront() {
    const btn = $("auto-front");
    btn.disabled = true;
    const status = $("auto-status");
    status.dataset.busy = "1";
    try {
      for (let n = 5; n > 0; n--) {
        autoStatus(`Switch to the game or program now… ${n}`);
        await new Promise((r) => setTimeout(r, 1000));
      }
      const app = await invoke("autoprofile_foreground");
      if (!app) {
        autoStatus("The Studio was still in front. Click again, then switch to the program within 5 seconds.", "err");
      } else {
        addRule(app.name);
        autoStatus(`Added ${app.name}${app.title ? ` (${app.title})` : ""}. Pick its profile above.`, "ok");
      }
    } catch (e) {
      autoStatus(String(e), "err");
    } finally {
      delete status.dataset.busy;
      btn.disabled = false;
    }
  }

  async function listWindows() {
    const box = $("auto-pick");
    if (box.childElementCount) { box.innerHTML = ""; return; }
    try {
      const apps = await invoke("autoprofile_windows");
      if (!apps.length) { autoStatus("No other program has a window open.", ""); return; }
      for (const a of apps) {
        const b = document.createElement("button");
        b.type = "button";
        b.textContent = a.title ? `${a.name}: ${a.title}` : a.name;
        b.title = a.path;
        b.onclick = () => { addRule(a.name); box.innerHTML = ""; };
        box.append(b);
      }
    } catch (e) {
      autoStatus(String(e), "err");
    }
  }

  // ---------- Game / Desktop chip on the Controller page ----------

  function renderModeChip() {
    const g = view?.game;
    modeChip.hidden = !view;
    modeChip.classList.toggle("game", !!g);
    modeChip.innerHTML = `<span class="icon">${g ? "sports_esports" : "desktop_windows"}</span><span></span>`;
    modeChip.querySelector("span:last-child").textContent = g ? `Game mode: ${g.game_name}` : "Desktop mode";
    modeChip.title = g ? "Game mode. Click (or press Steam + View) for Desktop mode." : "Desktop mode. Click (or press Steam + View) for Game mode.";
  }

  async function initAuto() {
    try {
      auto = await invoke("get_autoprofile");
    } catch (e) {
      autoStatus(String(e), "err");
      return;
    }
    $("game-open").onclick = () => Studio.show("games-view");
    $("auto-on").onchange = (e) => { auto.config.enabled = e.target.checked; saveAuto(0); };
    $("auto-fallback").onchange = (e) => { auto.config.fallback = e.target.value === "" ? null : Number(e.target.value); saveAuto(0); };
    $("auto-front").onclick = addFront;
    $("auto-list").onclick = listWindows;
    $("auto-add").onclick = () => addRule("");
    renderAuto();
    listen("autoprofile-switched", (e) => {
      auto.last = e.payload;
      renderAuto();
    });
  }
  initAuto();

  listen("profile-changed", (e) => {
    const before = view?.active;
    view = e.payload;
    render();
    if (before != null && before !== view.active) toast(`Switched to ${view.profiles[view.active].name}`);
  });
  refresh();
})();
