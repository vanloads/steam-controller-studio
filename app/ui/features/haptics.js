// Haptics tab: every vibration the Studio plays (trackpad clicks and ticks, zone ticks, button
// clicks), Steam-style intensity, and the controller's master strength. Settings are per profile.
// Rust side: app/src-tauri/src/features/haptics.rs. Tab id "haptics" -> pane "haptics-view".
(() => {
  const { invoke, $ } = Studio;

  Studio.css(`
  /* Help text, status, tags (.hx-badge), chips, sliders (.hx-range) and action rows are shared (style.css). */
  .hx-block { display: grid; gap: var(--card-gap); align-content: start; }
  .hx-block h3 { margin: 0; }
  .hx-block h4 { margin: var(--sp-2) 0 0; font: 700 var(--fs-md)/var(--lh-md) var(--md-font); color: var(--text-label); }
  .hx-group { margin: var(--sp-1) 0 var(--sp-2); }
  /* A label with its drop-down: the shared form row (label left, control right). */
  .hx-row { display: flex; gap: var(--sp-2) var(--sp-4); align-items: center; justify-content: space-between; flex-wrap: wrap;
    min-height: 48px; font-size: var(--fs-md); line-height: var(--lh-md); color: var(--text-label); }
  .hx-row select { width: min(260px, 100%); }
  .hx-off { opacity: 0.5; }
  `);

  const pane = Studio.addTab({
    id: "haptics",
    title: "Haptics",
    html: `
      <p class="prof-saving" id="hx-profile"></p>
      <div class="card hx-block">
        <p class="hx-help">The little clicks and ticks you feel under your thumbs. The <b>Stock</b> settings are
        meant to feel like Steam's own: a click when you press a trackpad and a softer one when you let go,
        light ticks as you move the pointer or scroll, and a tick when your thumb reaches a new arrow-key zone.
        If Steam is also running and you feel everything twice, turn haptics off here or in Steam.
        While haptic audio is playing, these stay quiet.</p>
        <label class="switch"><span>Haptics on</span><input type="checkbox" id="hx-on"></label>
        <div class="hx-actions">
          <button id="hx-stock">Stock (match Steam)</button>
          <span id="hx-badge" class="hx-badge"></span>
        </div>
        <div id="hx-status" class="hx-status"></div>
      </div>

      <div class="card hx-block" id="hx-global"></div>

      <div class="row-2">
        <section class="card hx-block" id="hx-pad-0"></section>
        <section class="card hx-block" id="hx-pad-1"></section>
      </div>

      <div class="card hx-block">
        <h3>Button clicks</h3>
        <p class="hx-help">A short click in your hand when you press one of the buttons you pick below. Left-hand
          buttons click on the left pad, right-hand buttons on the right. Steam does this only for bindings you
          set it on, so it's off in Stock.</p>
        <label class="switch"><span><b>Button clicks on</b></span>
          <input type="checkbox" data-p="buttons.enabled"></label>
        <div id="hx-btn-body" class="hx-block"></div>
      </div>

      <div class="card hx-block">
        <h3>Controller strength</h3>
        <p class="hx-help">The controller's own overall strength, for everything it plays (also Steam's haptics and
        rumble). Its normal setting is -3 dB. This one is not per profile: it is remembered and set again whenever
        the controller connects.</p>
        <label class="hx-range">
          <span class="control-label">Strength</span><span id="hx-master-val">not read yet</span>
          <input type="range" id="hx-master" min="-24" max="6" step="1" value="-3">
        </label>
        <div class="hx-actions">
          <button id="hx-master-test">Test</button>
          <button id="hx-master-reset">Stop overriding</button>
        </div>
      </div>`,
    onShow,
  });

  let info = null; // { settings, stock, buttons, master_db }
  const saver = Studio.debounced(saveNow, 200);
  let masterTimer = null;

  const LEVELS = [["off", "Off"], ["low", "Low"], ["medium", "Medium"], ["high", "High"]];
  const ZONES = [["off", "Off"], ["grid", "Grid"], ["ring", "Ring"]];
  const PAD_UNITS = 65534; // one full swipe across a pad, raw units
  const dbText = (v) => (v === 0 ? "0 dB" : `${v > 0 ? "+" : ""}${v} dB`);
  // How a slider's value reads, by the last part of its path; the rest are strengths in dB.
  const FORMATS = {
    tick_spacing: (v) => `${Math.round(PAD_UNITS / v)} per swipe`,
    min_tick_gap_ms: (v) => `${v} ms`,
    grid_n: (v) => `${v} × ${v}`,
    ring_n: String,
  };
  const valueText = (path) => (FORMATS[path.split(".").pop()] ?? dbText)(get(path));

  // Settings by path ("left.press_db").
  const get = (path) => Studio.getPath(info.settings, path);
  const set = (path, v) => Studio.setPath(info.settings, path, v);

  function status(msg, err = false) {
    const el = $("hx-status");
    el.textContent = msg ?? "";
    el.classList.toggle("err", err);
  }

  async function saveNow() {
    saver.cancel();
    try {
      info.settings = await invoke("set_haptics", { settings: info.settings });
      renderBadge();
    } catch (e) {
      status(`Couldn't save: ${e}`, true);
    }
  }

  async function test(kind, side) {
    try {
      if (info) await saveNow();
      await invoke("test_haptic", { kind, side });
      status("");
    } catch (e) {
      status(String(e), true);
    }
  }

  // ---------- small builders ----------
  const seg = (path, options, value) =>
    `<div class="seg">${options
      .map(([v, l]) => `<button data-seg="${path}" data-v="${v}" class="${value === v ? "on" : ""}">${l}</button>`)
      .join("")}</div>`;
  const sw = (path, label) =>
    `<label class="switch"><span>${label}</span><input type="checkbox" data-p="${path}" ${get(path) ? "checked" : ""}></label>`;
  const range = (path, label, min, max, step) =>
    `<label class="hx-range"><span class="control-label">${label}</span><span data-out="${path}">${valueText(path)}</span>
      <input type="range" data-p="${path}" data-num="1" min="${min}" max="${max}" step="${step}" value="${get(path)}"></label>`;
  const testBtn = (kind, side, label) => `<button data-test="${kind}" data-side="${side}">${label}</button>`;

  // ---------- rendering ----------
  function renderBadge() {
    $("hx-badge").textContent = JSON.stringify(info.settings) === JSON.stringify(info.stock) ? "Stock" : "Custom";
    $("hx-on").checked = info.settings.enabled;
  }

  function renderGlobal() {
    const s = info.settings;
    $("hx-global").innerHTML = `
      <h3>Intensity</h3>
      <p class="hx-help">Like Steam's "Haptic Intensity". Applies to both trackpads unless a pad below picks its own.</p>
      ${seg("intensity", LEVELS, s.intensity)}
      <details>
        <summary class="hx-help">More</summary>
        <div class="hx-block" style="margin-top:12px">
          <div class="hx-row">Click waveform
            <select data-p="click_wave"><option value="tick">Short (tested)</option><option value="click">Valve "click" (untested)</option></select>
            Tick waveform
            <select data-p="tick_wave"><option value="tick">Short (tested)</option><option value="click">Valve "click" (untested)</option></select>
          </div>
          ${range("min_tick_gap_ms", "Shortest time between ticks", 10, 200, 5)}
        </div>
      </details>`;
    $("hx-global").querySelector('[data-p="click_wave"]').value = s.click_wave;
    $("hx-global").querySelector('[data-p="tick_wave"]').value = s.tick_wave;
  }

  function renderPad(side) {
    const k = side === 0 ? "left" : "right";
    const p = info.settings[k];
    const own = p.intensity ?? "";
    const z = p.zones;
    const el = $(`hx-pad-${side}`);
    el.innerHTML = `
      <h3>${side === 0 ? "Left" : "Right"} trackpad</h3>
      <div class="hx-row">Intensity
        <select data-p="${k}.intensity" data-opt="1">
          <option value="">Same as above</option>${LEVELS.map(([v, l]) => `<option value="${v}">${l}</option>`).join("")}
        </select></div>
      <h4>Clicks</h4>
      ${sw(`${k}.press`, "Click when I press the pad")}
      ${p.press ? range(`${k}.press_db`, "Press strength", -24, 6, 1) : ""}
      ${sw(`${k}.release`, "Click when I let go")}
      ${p.release ? range(`${k}.release_db`, "Let-go strength", -24, 6, 1) : ""}
      <div class="hx-actions">${testBtn("press", side, "Test press")}${testBtn("release", side, "Test let go")}</div>
      <p class="hx-help">How hard you press before it clicks is set on the Trackpads tab; the click is felt at that point.</p>
      <h4>Ticks</h4>
      ${sw(`${k}.mouse_ticks`, "While moving the mouse pointer")}
      ${p.mouse_ticks ? range(`${k}.tick_spacing`, "Tick spacing", 1000, 16000, 250) : ""}
      ${p.mouse_ticks ? sw(`${k}.glide_ticks`, "Keep ticking while a trackball flick glides") : ""}
      ${sw(`${k}.scroll_ticks`, "One per scroll-wheel notch")}
      ${sw(`${k}.zone_ticks`, "When the thumb reaches a new arrow-key or key-grid zone")}
      ${range(`${k}.tick_db`, "Tick strength", -24, 6, 1)}
      <div class="hx-actions">${testBtn("tick", side, "Test tick")}</div>
      <h4>Extra zones</h4>
      <p class="hx-help">Feel a grid or pie slices on this pad, whatever it is set to do.</p>
      ${seg(`${k}.zones.mode`, ZONES, z.mode)}
      ${z.mode === "grid" ? range(`${k}.zones.grid_n`, "Squares per side", 2, 6, 1) : ""}
      ${z.mode === "ring" ? range(`${k}.zones.ring_n`, "Slices", 3, 16, 1) : ""}
      ${z.mode !== "off" ? range(`${k}.zones.strength_db`, "Zone strength", -24, 6, 1) + `<div class="hx-actions">${testBtn("zone", side, "Test zone tick")}</div>` : ""}`;
    el.querySelector(`[data-p="${k}.intensity"]`).value = own;
    el.classList.toggle("hx-off", !info.settings.enabled || (p.intensity ?? info.settings.intensity) === "off");
  }

  function renderButtons() {
    const b = info.settings.buttons;
    pane.querySelector('[data-p="buttons.enabled"]').checked = b.enabled;
    const chips = (side) =>
      info.buttons
        .filter((x) => x.side === side)
        .map((x) => `<button data-btn="${x.id}" class="${b.ids.includes(x.id) ? "on" : ""}">${x.label}</button>`)
        .join("");
    const body = $("hx-btn-body");
    body.classList.toggle("hx-off", !b.enabled);
    body.innerHTML = `
      <div><div class="hx-group">Left hand</div><div class="hx-chips">${chips(0)}</div>
      <div class="hx-group">Right hand</div><div class="hx-chips">${chips(1)}</div></div>
      ${range("buttons.db", "Strength", -24, 6, 1)}
      ${sw("buttons.on_release", "Also click when I let go (a bit softer)")}
      <div class="hx-actions">${testBtn("buttons", 0, "Test left")}${testBtn("buttons", 1, "Test right")}</div>`;
  }

  function renderAll() {
    renderBadge();
    renderGlobal();
    renderPad(0);
    renderPad(1);
    renderButtons();
  }

  // Which parts to redraw after a change at `path` (switches that show/hide sliders need it).
  function rerender(path) {
    if (path.startsWith("left.")) renderPad(0);
    else if (path.startsWith("right.")) renderPad(1);
    else if (path.startsWith("buttons.")) renderButtons();
    else renderAll();
  }

  // ---------- events ----------
  pane.addEventListener("input", (e) => {
    const t = e.target;
    if (!info) return;
    if (t.id === "hx-on") {
      info.settings.enabled = t.checked;
      renderAll();
      saver.call();
      return;
    }
    const path = t.dataset?.p;
    if (!path) return;
    if (t.type === "checkbox") set(path, t.checked);
    else if (t.dataset.num) set(path, Number(t.value));
    else if (t.dataset.opt) set(path, t.value || null);
    else set(path, t.value);
    const out = pane.querySelector(`[data-out="${path}"]`);
    if (out && t.type === "range") {
      // Keep the slider under the pointer: only update its label while dragging.
      out.textContent = valueText(path);
      renderBadge();
    } else {
      rerender(path);
    }
    saver.call();
  });

  pane.addEventListener("click", (e) => {
    if (!info) return;
    const s = e.target.closest("[data-seg]");
    if (s) {
      set(s.dataset.seg, s.dataset.v);
      rerender(s.dataset.seg);
      saver.call();
      return;
    }
    const b = e.target.closest("[data-btn]");
    if (b) {
      const list = info.settings.buttons.ids;
      const i = list.indexOf(b.dataset.btn);
      if (i >= 0) list.splice(i, 1);
      else list.push(b.dataset.btn);
      renderButtons();
      renderBadge();
      saver.call();
      return;
    }
    const t = e.target.closest("[data-test]");
    if (t) test(t.dataset.test, Number(t.dataset.side));
  });

  $("hx-stock").addEventListener("click", async () => {
    if (!info) return;
    info.settings = structuredClone(info.stock);
    renderAll();
    await saveNow();
    status("Back to Stock for this profile.");
  });

  function renderMaster(db) {
    $("hx-master").value = db ?? -3;
    $("hx-master-val").textContent = db == null ? "not read yet" : dbText(db);
  }

  $("hx-master").addEventListener("input", (e) => {
    e.stopPropagation();
    const db = Number(e.target.value);
    $("hx-master-val").textContent = dbText(db);
    clearTimeout(masterTimer);
    masterTimer = setTimeout(async () => {
      try {
        await invoke("set_haptic_master", { db });
        status("");
      } catch (err) {
        status(`Couldn't change strength: ${err}`, true);
      }
    }, 200);
  });
  $("hx-master-test").addEventListener("click", () => test("master", 0));
  $("hx-master-reset").addEventListener("click", async () => {
    await invoke("forget_haptic_master");
    status("Okay. The controller keeps its current strength and it won't be set again on connect.");
  });

  // Settings are saved per profile: on a switch, an edit not saved yet is dropped and the new ones are shown.
  Studio.profileScope($("hx-profile"), async () => {
    if (!info) return;
    saver.cancel();
    try {
      info = await invoke("get_haptics");
      renderAll();
    } catch (err) {
      status(String(err), true);
    }
  });

  async function onShow() {
    try {
      info = await invoke("get_haptics");
      renderAll();
      status("");
    } catch (e) {
      status(`Couldn't load settings: ${e}`, true);
      return;
    }
    try {
      renderMaster(await invoke("get_haptic_master"));
    } catch {
      renderMaster(info.master_db);
      status("Connect the controller to read or change its overall strength.");
    }
  }
})();
