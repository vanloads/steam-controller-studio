// Trackpads tab: make each trackpad a mouse, a scroll wheel, arrow keys, a grid of keys, or a
// joystick on the virtual controller (games).
// Rust side: app/src-tauri/src/features/trackpad.rs (get/set_trackpad_settings, get_trackpad_live).
(() => {
  const { invoke, listen, $, esc } = Studio;

  const MODES = [
    ["off", "Off"],
    ["mouse", "Mouse"],
    ["scroll", "Scroll wheel"],
    ["dpad", "Arrow keys"],
    ["grid", "Key grid"],
    ["joystick", "Joystick"],
  ];
  const MODE_HELP = {
    off: "This pad does nothing extra. The controller works as usual.",
    mouse: "Slide your finger to move the mouse pointer. Press the pad to click.",
    scroll: "Slide up and down (or draw circles) to scroll, like a mouse wheel. Press the pad to click.",
    dpad: "Press the top, bottom, left or right edge to send arrow keys (or any keys you pick).",
    grid: "The pad is split into 9 squares. Each square sends its own key.",
    joystick: "For games: the pad works as a stick on the virtual controller. It never moves the mouse.",
  };
  const STICK_PRESS = [
    ["auto", "the stick click (L3 / R3)"],
    ["A", "A"], ["B", "B"], ["X", "X"], ["Y", "Y"],
    ["Lb", "LB"], ["Rb", "RB"],
    ["", "nothing"],
  ];
  const DPAD_NAMES = ["Up", "Down", "Left", "Right"];
  const DPAD_PRESETS = {
    "Arrow keys": ["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"],
    WASD: ["KeyW", "KeyS", "KeyA", "KeyD"],
  };
  const GRID_PRESETS = {
    "1 to 9": [1, 2, 3, 4, 5, 6, 7, 8, 9].map((n) => `Digit${n}`),
    "Number pad": [7, 8, 9, 4, 5, 6, 1, 2, 3].map((n) => `Numpad${n}`),
    "F1 to F9": [1, 2, 3, 4, 5, 6, 7, 8, 9].map((n) => `F${n}`),
  };
  const CLICK_SLOT = 1 << 15;

  Studio.css(`
  /* Header rows, help text, sliders (.tp-range), small buttons and status lines are shared (style.css). */
  .tp-pads { align-items: start; }
  /* Six modes don't fit one row in a half-width card: two even rows of three instead of one lone option. */
  .seg.tp-modes { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); }
  .seg.tp-modes button { padding: 0 var(--sp-2); }
  .tp-body { display: grid; grid-template-columns: 150px minmax(0, 1fr); gap: var(--sp-4); align-items: start; }
  @media (min-width: 1101px) and (max-width: 1240px) { .tp-body { grid-template-columns: minmax(0, 1fr); } }
  .tp-preview { position: relative; width: 150px; height: 150px; }
  .tp-preview svg { width: 100%; height: 100%; display: block; }
  .tp-preview .surface { fill: var(--panel-2); stroke: var(--line); stroke-width: 0.03; }
  .tp-preview.touch .surface { stroke: var(--accent); }
  .tp-preview.click .surface { fill: var(--accent-soft); }
  .tp-preview .guide { fill: none; stroke: var(--line); stroke-width: 0.02; stroke-dasharray: 0.05 0.05; }
  .tp-preview .zone { fill: transparent; }
  .tp-preview .zone.on { fill: var(--pressed-soft); }
  .tp-preview .finger { fill: var(--pressed); opacity: 0; transition: opacity 0.1s; }
  .tp-preview.touch .finger { opacity: 1; }
  .tp-preview .ring { fill: none; stroke: var(--md-outline-variant, var(--line)); stroke-width: 0.02; }
  .tp-preview .stick { fill: var(--md-primary, var(--accent)); opacity: 0; transition: opacity 0.1s; }
  .tp-preview.stick-on .stick { opacity: 0.9; }
  .tp-settings { display: grid; gap: var(--sp-3); min-width: 0; }
  /* A label that comes with a drop-down sits above it (the shared stacked field). */
  .tp-settings label.tp-check { display: grid; grid-template-columns: minmax(0, 1fr); gap: var(--sp-2);
    font: 500 var(--fs-md)/var(--lh-md) var(--md-font); color: var(--text-label); }
  .tp-settings label.tp-check select { width: 100%; min-width: 0; }
  .tp-settings label.tp-check > button { justify-self: start; }
  .tp-keys { display: grid; gap: var(--sp-2); }
  .tp-keys.grid { grid-template-columns: repeat(3, minmax(0, 1fr)); }
  .tp-keys.dpad { grid-template-columns: repeat(3, minmax(0, 1fr)); grid-template-areas: ". u ." "l . r" ". d ."; }
  .tp-keys button { padding: 0 var(--sp-1); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .tp-keys button.wait { background: var(--accent-soft); }
  .tp-keys button.empty { color: var(--text-help); }
  .tp-presets { display: flex; flex-wrap: wrap; gap: var(--sp-2); align-items: center; }
  .tp-capture { color: var(--accent); font-size: var(--fs-sm); line-height: var(--lh-sm); display: flex; flex-wrap: wrap; gap: var(--sp-2); align-items: center; }
  `);

  const pane = Studio.addTab({
    id: "trackpad",
    title: "Trackpads",
    html: `
      <p class="prof-saving" id="tp-profile"></p>
      <div class="card">
        <p class="tp-help">Choose what each trackpad does. Mouse, scroll and keys work on your PC.
        In games, Games > In games turns the pads into sticks on the virtual controller. While a pad is set to
        anything but "Off", the controller's own built-in mouse is switched off so the two don't fight.
        Changes are saved straight away.</p>
        <div id="tp-status" class="tp-status"></div>
      </div>
      <div class="row-2 tp-pads">
        <section class="card" id="tp-left"></section>
        <section class="card" id="tp-right"></section>
      </div>`,
    onShow,
    // Leaving the page (or hiding the window) cancels a key capture: keys never stay paused.
    onHide: () => { if (capture) endCapture(); },
  });

  let settings = null; // { left: PadSettings, right: PadSettings }
  // The virtual controller is off for this profile (Joystick mode then reaches no game).
  let padOff = false;
  function onPad(s) {
    const off = !s?.enabled;
    if (off === padOff) return;
    padOff = off;
    if (settings && (settings.left.mode === "joystick" || settings.right.mode === "joystick")) render();
  }
  invoke("get_pad_status").then(onPad).catch(() => {});
  listen("pad-status", (e) => onPad(e.payload));
  let live = null;
  let capture = null; // { side, list: "dpad_keys" | "grid_keys", index }

  // ---------- helpers ----------

  function keyLabel(id) {
    if (!id) return "none";
    if (id.startsWith("Mouse:")) return { Left: "Left click", Right: "Right click", Middle: "Middle click" }[id.slice(6)] ?? id.slice(6);
    const code = id.replace(/^Key:/, "");
    const arrows = { ArrowUp: "↑", ArrowDown: "↓", ArrowLeft: "←", ArrowRight: "→" };
    if (arrows[code]) return `${arrows[code]} arrow`;
    return code
      .replace(/^Key(?=.$)/, "")
      .replace(/^Digit/, "")
      .replace(/^Numpad(?=\d)/, "Num ")
      .replace(/(Left|Right)$/, " ($1)");
  }

  const status = Studio.statusLine($("tp-status"), "tp-status");

  function range(key, label, min, max, step, fmt) {
    return `<label class="tp-range"><span>${label}</span><span data-out="${key}"></span>
      <input type="range" data-k="${key}" min="${min}" max="${max}" step="${step}" data-fmt="${fmt}"></label>`;
  }
  function check(key, label) {
    return `<label class="switch"><span>${label}</span><input type="checkbox" data-k="${key}"></label>`;
  }
  const FORMATS = {
    x: (v) => `${Number(v).toFixed(1)}×`,
    pct: (v) => `${Math.round(v * 100)}%`,
  };

  const PRESS_MOUSE = [
    ["Mouse:Left", "a left click"],
    ["Mouse:Right", "a right click"],
    ["Mouse:Middle", "a middle click"],
    ["Mouse:Back", "Back (mouse side button)"],
    ["Mouse:Forward", "Forward (mouse side button)"],
    ["", "nothing"],
  ];

  // A "Pressing the pad does" drop-down: the fixed choices, or "a key…" picked by pressing it.
  // `field` is the setting ("press" or "stick_press"), `attr` marks the drop-down for the input handler.
  function pressSelect(side, field, attr, choices, cur, isKey) {
    const opts = choices.map(([v, n]) => `<option value="${v}" ${v === cur ? "selected" : ""}>${n}</option>`).join("");
    const waiting = capture?.side === side && capture.list === field;
    return `<label class="tp-check">Pressing the pad does
        <select ${attr}>${opts}<option value="key" ${isKey ? "selected" : ""}>a key…</option></select>
        ${isKey || waiting ? `<button data-list="${field}" data-i="0" class="${waiting ? "wait" : ""}">${waiting ? "press a key…" : esc(keyLabel(cur))}</button>` : ""}
      </label>${waiting ? captureHint(side) : ""}`;
  }

  // What pressing the pad down does on the PC (every mode but Joystick).
  function pressPicker(p, side) {
    if ((p.mode === "dpad" || p.mode === "grid") && p.activation === "click") {
      return `<p class="tp-help">Pressing the pad picks the key here. Set "Works when" to "I just touch the pad"
        to give the press its own action.</p>`;
    }
    const cur = p.press ?? "Mouse:Left";
    return pressSelect(side, "press", "data-press", PRESS_MOUSE, cur, cur.startsWith("Key:"));
  }

  // How hard a press has to be (every mode).
  const CLICK_PRESSURE = `<label class="tp-check">Click when I press
    <select data-k="click_pressure">
      <option value="light">lightly</option>
      <option value="medium">medium (default)</option>
      <option value="firm">firmly (the controller's own click)</option>
    </select></label>`;

  const ACTIVATION = `<label class="tp-check">Works when
    <select data-k="activation">
      <option value="click">I press the pad down</option>
      <option value="touch">I just touch the pad</option>
    </select></label>`;

  // ---------- rendering ----------

  function previewSvg(p) {
    let guides = "";
    let zones = "";
    if (p.mode === "grid") {
      for (let i = 0; i < 9; i++) {
        const x = -1 + (i % 3) * (2 / 3), y = -1 + Math.floor(i / 3) * (2 / 3);
        zones += `<rect class="zone" data-zone="${1 << i}" x="${x}" y="${y}" width="0.667" height="0.667"/>`;
      }
      guides = `<path class="guide" d="M-0.333 -1V1M0.333 -1V1M-1 -0.333H1M-1 0.333H1"/>`;
    } else if (p.mode === "dpad") {
      // Wedges for up/down/left/right (screen y is down).
      const w = { 1: "M0 0L-1 -1L1 -1Z", 2: "M0 0L-1 1L1 1Z", 4: "M0 0L-1 -1L-1 1Z", 8: "M0 0L1 -1L1 1Z" };
      for (const [bit, d] of Object.entries(w)) zones += `<path class="zone" data-zone="${bit}" d="${d}"/>`;
      guides = p.eight_way
        ? `<path class="guide" d="M-0.92 -0.38L0.92 0.38M-0.92 0.38L0.92 -0.38M-0.38 -0.92L0.38 0.92M0.38 -0.92L-0.38 0.92"/>`
        : `<path class="guide" d="M-1 -1L1 1M-1 1L1 -1"/>`;
      guides += `<circle class="guide" r="${p.dead_zone}"/>`;
    } else if (p.mode === "scroll" && p.circular) {
      guides = `<circle class="guide" r="0.3"/><circle class="guide" r="0.75"/>`;
    } else if (p.mode === "joystick" && p.stick_style !== "camera") {
      guides = `<circle class="ring" r="${p.stick_inner}"/><circle class="ring" r="${p.stick_outer}"/>`;
    } else if (p.mode === "joystick") {
      guides = `<circle class="ring" r="0.5"/>`;
    } else if (p.mode === "scroll") {
      guides = `<path class="guide" d="M0 -0.8V0.8M-0.15 -0.6L0 -0.8L0.15 -0.6M-0.15 0.6L0 0.8L0.15 0.6"/>`;
    }
    return `<svg viewBox="-1.05 -1.05 2.1 2.1">
      <defs><clipPath id="tp-clip-${p.side}"><rect x="-1" y="-1" width="2" height="2" rx="0.35"/></clipPath></defs>
      <rect class="surface" x="-1" y="-1" width="2" height="2" rx="0.35"/>
      <g clip-path="url(#tp-clip-${p.side})">${zones}${guides}</g>
      <circle class="finger" r="0.1" cx="0" cy="0"/>
      <circle class="stick" r="0.07" cx="0" cy="0"/>
    </svg>`;
  }

  const STEADY = check("steady_click", "Hold the pointer still while clicking, so clicks land where you aimed");
  const LIFT = check("lift_guard", "Ignore the slide when you lift your thumb (slow moves wait 20 ms)");

  // The sliders and switches of a mode (shared with Games > In games, so both pages offer the same).
  function tuning(p) {
    switch (p.mode) {
      case "mouse":
        return `
          ${range("sensitivity", "Speed", 0.1, 5, 0.1, "x")}
          ${range("acceleration", "Faster when you swipe quickly", 0, 1, 0.05, "pct")}
          ${LIFT}
          ${check("trackball", "Keep gliding after a flick (like a trackball)")}
          ${p.trackball ? range("friction", "How quickly the glide slows down", 0, 1, 0.05, "pct") : ""}`;
      case "scroll":
        return `
          ${range("scroll_speed", "Scroll speed", 0.25, 4, 0.25, "x")}
          ${check("circular", "Scroll by drawing circles (clockwise scrolls down)")}
          ${check("invert_scroll", "Reverse the direction")}`;
      case "joystick":
        return p.stick_style === "camera"
          ? `${range("camera_speed", "Speed", 0.1, 5, 0.1, "x")}
             ${range("camera_glide", "Keeps turning after you lift", 0, 1, 0.05, "pct")}
             ${range("camera_min", "Smallest tilt while moving", 0, 0.5, 0.01, "pct")}
             ${range("edge_spin", "Edge acts like a joystick: speed toward your thumb (0 = off)", 0, 1, 0.05, "pct")}
             ${LIFT}`
          : `${range("stick_inner", "Middle area that does nothing", 0, 0.5, 0.01, "pct")}
             ${range("stick_outer", "Fully pushed from", 0.4, 1, 0.01, "pct")}`;
      default:
        return "";
    }
  }
  Studio.trackpadTuning = { tuning, STEADY, CLICK_PRESSURE, FORMATS };

  function modeSettings(p, side) {
    switch (p.mode) {
      case "mouse":
        return `
          ${tuning(p)}
          ${pressPicker(p, side)}
          ${CLICK_PRESSURE}
          ${STEADY}`;
      case "scroll":
        return `
          ${tuning(p)}
          ${pressPicker(p, side)}
          ${CLICK_PRESSURE}`;
      case "dpad":
        return `
          ${ACTIVATION}
          ${CLICK_PRESSURE}
          ${pressPicker(p, side)}
          ${check("eight_way", "Allow diagonals (presses two keys at once)")}
          ${range("dead_zone", "Middle area that does nothing", 0, 0.8, 0.05, "pct")}
          <div class="tp-sub">Keys (click one, then press the key you want)</div>
          <div class="tp-keys dpad">${p.dpad_keys
            .map((k, i) => `<button data-list="dpad_keys" data-i="${i}" data-bit="${1 << i}"
              style="grid-area:${"udlr"[i]}" class="${k ? "" : "empty"}" title="${DPAD_NAMES[i]}">${esc(keyLabel(k))}</button>`)
            .join("")}</div>
          ${presets(DPAD_PRESETS, "dpad_keys")}
          ${captureHint(side, "dpad_keys")}`;
      case "grid":
        return `
          ${ACTIVATION}
          ${CLICK_PRESSURE}
          ${pressPicker(p, side)}
          <div class="tp-sub">Keys (click a square, then press the key you want)</div>
          <div class="tp-keys grid">${p.grid_keys
            .map((k, i) => `<button data-list="grid_keys" data-i="${i}" data-bit="${1 << i}" class="${k ? "" : "empty"}">${esc(keyLabel(k))}</button>`)
            .join("")}</div>
          ${presets(GRID_PRESETS, "grid_keys")}
          ${captureHint(side, "grid_keys")}`;
      case "joystick":
        return joystickSettings(p, side);
      default:
        return "";
    }
  }

  // Which stick, how it moves, what the press does. `stick: "auto"` = the stick on the pad's side.
  function joystickSettings(p, side) {
    const stick = p.stick === "auto" ? side : p.stick;
    const camera = p.stick_style === "camera";
    const cur = p.stick_press ?? "auto";
    return `
      ${padOff ? `<div class="tp-warn banner">Games only see this while the virtual controller is on for this profile.
        <button data-act="pad-on">Turn it on</button></div>` : ""}
      <label class="tp-check">Drives the
        <select data-stick>
          <option value="left" ${stick === "left" ? "selected" : ""}>left stick</option>
          <option value="right" ${stick === "right" ? "selected" : ""}>right stick</option>
        </select></label>
      <div class="seg tp-seg">
        <button data-style="absolute" class="${camera ? "" : "on"}">Absolute</button>
        <button data-style="camera" class="${camera ? "on" : ""}">Camera</button>
      </div>
      <p class="tp-help">${camera
        ? "Swipe to turn: the faster you swipe, the further the stick tilts. It eases back to the middle when you stop. Good for third-person cameras."
        : "Where your thumb is on the pad is where the stick points. Lift your thumb and the stick goes back to the middle."}</p>
      ${tuning(p)}
      ${pressSelect(side, "stick_press", "data-stickpress", STICK_PRESS, cur, cur.startsWith("Key:") || cur.startsWith("Mouse:"))}
      ${CLICK_PRESSURE}`;
  }

  function presets(map, list) {
    return `<div class="tp-presets"><span class="tp-sub">Quick set:</span>${Object.keys(map)
      .map((n) => `<button data-preset="${esc(n)}" data-list="${list}">${esc(n)}</button>`)
      .join("")}</div>`;
  }

  function captureHint(side, list) {
    if (!capture || capture.side !== side) return "";
    if (list && capture.list !== list) return "";
    return `<div class="tp-capture">Press a key on your keyboard…
      <button data-act="clear">No key</button><button data-act="cancel">Cancel</button></div>`;
  }

  function renderPad(side) {
    const p = settings[side];
    const card = pane.querySelector(`#tp-${side}`);
    card.innerHTML = `
      <div class="tp-head"><h3>${side === "left" ? "Left" : "Right"} trackpad</h3><span class="tp-live"></span></div>
      <div class="seg tp-modes">${MODES.filter(([m]) => m !== "joystick" || inGame || p.mode === m)
        .map(([m, n]) => `<button data-mode="${m}" class="${p.mode === m ? "on" : ""}">${n}</button>`).join("")}</div>
      <p class="tp-help">${p.mode === "joystick" && !inGame
        ? "Joystick only works in games: set it under Games > In games. In this desktop profile the pad does nothing."
        : MODE_HELP[p.mode]}</p>
      ${overlayGame ? `<p class="tp-help"><b>${esc(overlayGame)} is in front:</b> the pad changes from Games > In games apply on top of this right now.</p>` : ""}
      <div class="tp-body">
        <div class="tp-preview">${previewSvg({ ...p, side })}</div>
        <div class="tp-settings">${modeSettings(p, side)}</div>
      </div>`;
    if (capture?.side === side) {
      card.querySelector(`.tp-keys button[data-list="${capture.list}"][data-i="${capture.index}"]`)?.classList.add("wait");
    }
    for (const el of card.querySelectorAll("[data-k]")) {
      const k = el.dataset.k;
      if (el.type === "checkbox") el.checked = !!p[k];
      else el.value = p[k];
      showValue(card, el);
    }
    paintLive(side);
  }

  function showValue(card, el) {
    const out = card.querySelector(`[data-out="${el.dataset.k}"]`);
    if (out) out.textContent = FORMATS[el.dataset.fmt](el.value);
  }

  function render() {
    renderPad("left");
    renderPad("right");
  }

  function paintLive(side) {
    const card = pane.querySelector(`#tp-${side}`);
    const prev = card?.querySelector(".tp-preview");
    if (!prev) return;
    const l = live?.[side];
    const touch = !!(live?.connected && l?.touch);
    prev.classList.toggle("touch", touch);
    prev.classList.toggle("click", !!(live?.connected && l?.click));
    const f = prev.querySelector(".finger");
    if (touch) {
      f.setAttribute("cx", l.x.toFixed(3));
      f.setAttribute("cy", (-l.y).toFixed(3)); // pad +y is up, screen +y is down
    }
    const st = prev.querySelector(".stick");
    const isStick = settings?.[side]?.mode === "joystick" && !!live?.connected;
    prev.classList.toggle("stick-on", isStick);
    if (st && isStick) {
      st.setAttribute("cx", (l?.stick?.[0] ?? 0).toFixed(3));
      st.setAttribute("cy", (-(l?.stick?.[1] ?? 0)).toFixed(3));
    }
    const active = live?.connected ? l?.active ?? 0 : 0;
    prev.querySelectorAll(".zone").forEach((z) => z.classList.toggle("on", (active & Number(z.dataset.zone)) !== 0));
    card.querySelectorAll(".tp-keys button").forEach((b) => b.classList.toggle("on", (active & Number(b.dataset.bit)) !== 0));
    const mode = settings?.[side]?.mode;
    Studio.put(card.querySelector(".tp-live"), !live?.connected
      ? "controller not connected"
      : (mode === "mouse" || mode === "joystick") && active & CLICK_SLOT
        ? "clicking"
        : touch
          ? "touching"
          : "");
  }

  // ---------- saving ----------

  const saver = Studio.debounced(async () => {
    try {
      settings = await invoke("set_trackpad_settings", { settings });
      status("Saved");
    } catch (e) {
      status(String(e), "err");
    }
  }, 0);

  // ---------- key capture ----------

  function startCapture(side, list, index) {
    capture = { side, list, index };
    document.activeElement?.blur(); // so Space/Enter are captured, not "clicked"
    invoke("set_output_paused", { paused: true, keysOnly: true }).catch(() => {});
    render();
  }

  function endCapture() {
    capture = null;
    invoke("set_output_paused", { paused: false, keysOnly: true }).catch(() => {});
    render();
  }

  async function assign(id) {
    const { side, list, index } = capture;
    const single = list === "press" || list === "stick_press"; // one key, not a slot in a list of keys
    if (single) settings[side][list] = id;
    else settings[side][list][index] = id;
    capture = null;
    invoke("set_output_paused", { paused: false, keysOnly: true }).catch(() => {});
    try {
      settings = await invoke("set_trackpad_settings", { settings });
      const now = single ? settings[side][list] : settings[side][list][index];
      if (id && !now) status("Sorry, that key can't be sent yet. Try another one.", "err");
      else status("Saved");
    } catch (e) {
      status(String(e), "err");
    }
    render();
  }

  document.addEventListener(
    "keydown",
    (e) => {
      if (!capture || pane.hidden) return;
      e.preventDefault();
      e.stopPropagation();
      if (e.repeat) return;
      if (e.code === "Escape") endCapture();
      else assign(`Key:${e.code}`);
    },
    true,
  );

  // ---------- events ----------

  pane.addEventListener("click", (e) => {
    const card = e.target.closest(".card[id^='tp-']");
    if (!card || !settings) return;
    const side = card.id.slice(3);
    const p = settings[side];
    const b = e.target.closest("button");
    if (!b) return;
    if (b.dataset.mode) {
      if (capture) endCapture();
      p.mode = b.dataset.mode;
      renderPad(side);
      saver.call();
    } else if (b.dataset.style) {
      p.stick_style = b.dataset.style;
      renderPad(side);
      saver.call();
    } else if (b.dataset.act === "pad-on") {
      invoke("set_pad_enabled", { enabled: true }).catch((err) => status(String(err), "err"));
    } else if (b.dataset.preset) {
      const map = b.dataset.list === "dpad_keys" ? DPAD_PRESETS : GRID_PRESETS;
      p[b.dataset.list] = map[b.dataset.preset].map((c) => `Key:${c}`);
      renderPad(side);
      saver.call();
    } else if (b.dataset.list && b.dataset.i != null) {
      startCapture(side, b.dataset.list, Number(b.dataset.i));
    } else if (b.dataset.act === "clear") {
      assign("");
    } else if (b.dataset.act === "cancel") {
      endCapture();
    }
  });

  pane.addEventListener("input", (e) => {
    const el = e.target;
    const card = el.closest(".card[id^='tp-']");
    if (!card || !settings) return;
    const side = card.id.slice(3);
    const press = el.dataset.press != null ? "press" : el.dataset.stickpress != null ? "stick_press" : null;
    if (press) {
      if (el.value === "key") return startCapture(side, press, 0);
      settings[side][press] = el.value;
      renderPad(side);
      return saver.call();
    }
    if (el.dataset.stick != null) {
      settings[side].stick = el.value;
      return saver.call();
    }
    const k = el.dataset.k;
    if (!k) return;
    if (el.type === "checkbox") settings[side][k] = el.checked;
    else if (el.type === "range") settings[side][k] = Number(el.value);
    else settings[side][k] = el.value;
    if (el.type === "range") {
      showValue(card, el);
      saver.call(150);
    } else {
      renderPad(side); // some choices show or hide other settings
      saver.call();
    }
  });

  // ---------- live preview (polled 20 times a second while the page is on screen) ----------

  const startPolling = Studio.poll(pane, async () => {
    try {
      live = await invoke("get_trackpad_live");
    } catch {
      live = null;
    }
    paintLive("left");
    paintLive("right");
  }, 50);

  // ---------- profile: settings are saved per profile ----------
  // Joystick is offered while a game's full preset is open (inGame); in a game with the profile + game
  // changes (overlayGame), edits here save to the profile and the Games page's pad changes apply on top.
  let inGame = false;
  let overlayGame = null;
  Studio.profileScope($("tp-profile"), async () => {
    saver.cancel();
    if (capture) endCapture();
    if (!settings) return;
    try {
      settings = await invoke("get_trackpad_settings");
      render();
    } catch (err) {
      status(String(err), "err");
    }
  }, (v) => {
    overlayGame = v.game?.overlay ? v.game.game_name : null;
    inGame = !!v.game && !v.game.overlay;
  });

  async function onShow() {
    try {
      settings = await invoke("get_trackpad_settings");
      status("");
      render();
    } catch (e) {
      status(`Couldn't load trackpad settings: ${e}`, "err");
      return;
    }
    startPolling();
  }
})();
