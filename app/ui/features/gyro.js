// Gyro page: move the mouse by moving the controller. Rust side: app/src-tauri/src/features/gyro.rs.
(() => {
  const { invoke, $ } = Studio;

  Studio.css(`
    /* Header row, help text (.gy-help), tags (.gy-pill), switch lists (.gy-checks) and status lines are shared (style.css). */
    #gyro-view .gy-head .switch { flex: 1 1 320px; }
    #gyro-view .gy-pill { justify-self: start; }
    #gyro-view .gy-pill.on { color: var(--md-success); background: color-mix(in srgb, var(--md-success) 14%, transparent); }
    #gyro-view .gy-pill.warn { color: var(--pressed); background: color-mix(in srgb, var(--pressed) 14%, transparent); }
    /* Stacked field: label above its drop-down or slider (same as Trackpads). */
    #gyro-view label.gy-field { display: grid; gap: var(--sp-2); font: 500 var(--fs-md)/var(--lh-md) var(--md-font); color: var(--text-label); }
    #gyro-view label.gy-field b { color: var(--md-primary); font-weight: 600; }
    #gyro-view .gy-meter { display: grid; grid-template-columns: 150px minmax(0, 1fr) 72px; align-items: center; gap: var(--sp-3); font-size: var(--fs-sm); line-height: var(--lh-sm); }
    #gyro-view .gy-track { position: relative; height: 10px; background: var(--panel-2); box-shadow: inset 0 0 0 1px var(--line); border-radius: var(--r-chip); overflow: hidden; }
    #gyro-view .gy-track::after { content: ""; position: absolute; left: 50%; top: 0; bottom: 0; width: 1px; background: var(--line); }
    #gyro-view .gy-fill { position: absolute; top: 0; bottom: 0; background: var(--accent); }
    #gyro-view .gy-num { text-align: right; font-variant-numeric: tabular-nums; color: var(--text-help); }
    #gyro-view .gy-arrow { display: flex; align-items: center; gap: var(--sp-4); }
    #gyro-view .gy-dial { width: 64px; height: 64px; border-radius: 50%; box-shadow: inset 0 0 0 1px var(--line); background: var(--panel-2); position: relative; flex: none; }
    #gyro-view .gy-dot { position: absolute; width: 10px; height: 10px; margin: -5px 0 0 -5px; border-radius: 50%; background: var(--pressed); left: 50%; top: 50%; }
    #gyro-view .gy-progress { height: 8px; background: var(--panel-2); border-radius: var(--r-chip); overflow: hidden; }
    #gyro-view .gy-progress > div { height: 100%; width: 0; background: var(--mapped); transition: width 0.1s linear; }
    #gyro-view .gy-row { display: flex; gap: var(--sp-2) var(--sp-3); align-items: center; flex-wrap: wrap; }
    @media (max-width: 1100px) { #gyro-view .gy-meter { grid-template-columns: 120px minmax(0, 1fr) 64px; } }
  `);

  const html = `
    <p class="prof-saving" id="gyro-profile"></p>
    <section class="card">
      <div class="gy-head">
        <label class="switch"><input type="checkbox" id="gyro-enabled"><span>Move the mouse by moving the controller</span></label>
      </div>
      <p class="gy-help">While this is on, the controller's own trackpad mouse is switched off so the two don't fight.</p>
      <span class="gy-pill" id="gyro-pill">Off</span>
    </section>

    <div class="row-2">
      <section class="card">
        <h2>When it moves the mouse</h2>
        <label class="gy-field"><span>Mode</span>
          <select id="gyro-activation">
            <option value="hold">Only while I hold or touch a button</option>
            <option value="toggle">Press a button to switch on and off</option>
            <option value="always">All the time</option>
          </select>
        </label>
        <label class="gy-field" id="gyro-button-field"><span>Button</span><select id="gyro-button"></select></label>
        <label class="gy-field"><span>Pause button (hold it to lift and re-centre, like lifting a mouse)</span>
          <select id="gyro-ratchet"></select>
        </label>
      </section>

      <section class="card">
        <h2>How it feels</h2>
        <label class="gy-field"><span>Speed: turn <b id="gyro-sens-val"></b> to cross the whole screen</span>
          <input type="range" id="gyro-sens" min="10" max="180" step="1">
        </label>
        <label class="gy-field"><span>Left and right comes from</span>
          <select id="gyro-horizontal">
            <option value="yaw">Turning it left/right (like aiming a torch)</option>
            <option value="roll">Leaning it left/right (like a steering wheel)</option>
            <option value="both">Either one</option>
          </select>
        </label>
        <label class="gy-field"><span>Ignore tiny shakes: <b id="gyro-dead-val"></b></span>
          <input type="range" id="gyro-dead" min="0" max="5" step="0.1">
        </label>
        <label class="gy-field"><span>Smooth slow, careful movement: <b id="gyro-smooth-val"></b></span>
          <input type="range" id="gyro-smooth" min="0" max="20" step="0.5">
        </label>
      </section>
    </div>

    <section class="card">
      <h2>Check the directions</h2>
      <p class="gy-help">Pick up the controller and turn it slowly to the right, then tilt the front up.
        The dot should go right, then up. If it goes the wrong way, tick the matching box.</p>
      <div class="gy-arrow">
        <div class="gy-dial"><div class="gy-dot" id="gyro-dot"></div></div>
        <div style="flex:1; min-width:0; display:grid; gap:var(--sp-2)">
          <div class="gy-meter"><span>Turn (right is +)</span><div class="gy-track"><div class="gy-fill" id="gyro-m-yaw"></div></div><span class="gy-num" id="gyro-n-yaw"></span></div>
          <div class="gy-meter"><span>Tilt front (up is +)</span><div class="gy-track"><div class="gy-fill" id="gyro-m-pitch"></div></div><span class="gy-num" id="gyro-n-pitch"></span></div>
          <div class="gy-meter"><span>Lean (right is +)</span><div class="gy-track"><div class="gy-fill" id="gyro-m-roll"></div></div><span class="gy-num" id="gyro-n-roll"></span></div>
        </div>
      </div>
      <div class="gy-checks">
        <label class="switch"><input type="checkbox" id="gyro-inv-x"><span>Flip left/right</span></label>
        <label class="switch"><input type="checkbox" id="gyro-inv-y"><span>Flip up/down</span></label>
        <label class="switch" id="gyro-inv-roll-wrap"><input type="checkbox" id="gyro-inv-roll"><span>Flip leaning only</span></label>
      </div>
      <p class="gy-help" id="gyro-sensor-note"></p>
    </section>

    <section class="card">
      <h2>Stop drifting</h2>
      <p class="gy-help">If the cursor creeps on its own, put the controller down on a table, let go, and press the button.
        It takes about 3 seconds.</p>
      <div class="gy-row">
        <button id="gyro-cal" class="primary">Calibrate</button>
        <button id="gyro-cal-clear">Forget calibration</button>
        <span class="play-status" id="gyro-cal-status"></span>
      </div>
      <div class="gy-progress"><div id="gyro-cal-bar"></div></div>
    </section>
  `;

  const pane = Studio.addTab({ id: "gyro", title: "Gyro", html, onShow: show });

  let settings = null;
  let buttons = [];
  const screenPx = () => Math.round((window.screen.width || 1920) * (window.devicePixelRatio || 1));
  const degFromPpd = (ppd) => Math.round(Math.min(180, Math.max(10, screenPx() / ppd)));
  // Settings field -> its control. Two more are converted by hand: the speed slider (degrees to cross
  // the screen, saved as pixels_per_degree) and the pause button ("" in the list = null).
  const FIELDS = {
    enabled: "gyro-enabled", activation: "gyro-activation", activation_button: "gyro-button", horizontal: "gyro-horizontal",
    deadband_dps: "gyro-dead", smoothing_dps: "gyro-smooth", invert_x: "gyro-inv-x", invert_y: "gyro-inv-y", invert_roll: "gyro-inv-roll",
  };
  const calSay = (text, cls = "play-status") => {
    $("gyro-cal-status").textContent = text;
    $("gyro-cal-status").className = cls;
  };

  function render() {
    for (const [k, id] of Object.entries(FIELDS)) $(id)[$(id).type === "checkbox" ? "checked" : "value"] = settings[k];
    $("gyro-ratchet").value = settings.ratchet_button ?? "";
    $("gyro-sens").value = degFromPpd(settings.pixels_per_degree);
    labels();
  }

  function labels() {
    $("gyro-button-field").hidden = settings.activation === "always";
    $("gyro-inv-roll-wrap").hidden = settings.horizontal === "yaw";
    $("gyro-sens-val").textContent = `${$("gyro-sens").value}°`;
    const d = Number($("gyro-dead").value);
    $("gyro-dead-val").textContent = d === 0 ? "off" : d < 1 ? "a little" : d < 2.5 ? "some" : "a lot";
    const m = Number($("gyro-smooth").value);
    $("gyro-smooth-val").textContent = m === 0 ? "off" : m < 4 ? "a little" : m < 10 ? "some" : "a lot";
    $("gyro-cal-clear").disabled = !settings.calibrated;
  }

  // Read the form into settings and save (debounced while dragging sliders).
  const saver = Studio.debounced(async () => {
    try {
      settings = await invoke("set_gyro_settings", { settings });
    } catch (e) {
      calSay(String(e), "play-status err");
    }
  }, 150);
  function changed() {
    if (!settings) return;
    settings = { ...settings };
    for (const [k, id] of Object.entries(FIELDS)) {
      const el = $(id);
      settings[k] = el.type === "checkbox" ? el.checked : el.type === "range" ? Number(el.value) : el.value;
    }
    settings.ratchet_button = $("gyro-ratchet").value || null;
    settings.pixels_per_degree = screenPx() / Number($("gyro-sens").value);
    labels();
    saver.call();
  }
  pane.addEventListener("input", changed);
  pane.addEventListener("change", (e) => { if (e.target.tagName !== "BUTTON") changed(); });

  // ---- live readout, polled 20 times a second only while the page is on screen
  const FULL = 180; // deg/s at the end of a meter
  function meter(name, v) {
    const f = $(`gyro-m-${name}`);
    const p = Math.max(-1, Math.min(1, v / FULL)) * 50;
    f.style.left = `${p < 0 ? 50 + p : 50}%`;
    f.style.width = `${Math.abs(p)}%`;
    Studio.put($(`gyro-n-${name}`), `${v >= 0 ? "+" : ""}${v.toFixed(1)}°/s`);
  }

  // Calibration state -> [status text, status class, progress bar width].
  const CAL = {
    running: ["Measuring… keep it still", "play-status"],
    done: ["Done. Drift removed and saved.", "play-status ok", "100%"],
    moved: ["The controller moved. Put it down, let go, and try again.", "play-status err", "0"],
    no_data: ["No motion data from the controller. Is it connected and awake?", "play-status err", "0"],
  };
  let lastCal = null;
  function calStatus(c) {
    const st = $("gyro-cal-status");
    const [text, cls, width] = CAL[c.state] ?? [];
    if (text) Studio.put(st, text, cls);
    else if (!st.textContent) calSay(settings?.calibrated ? "Calibrated." : "Not calibrated yet.");
    $("gyro-cal-bar").style.width = c.state === "running" ? `${Math.round(c.progress * 100)}%` : width ?? (settings?.calibrated ? "100%" : "0");
    if (lastCal === "running" && c.state === "done") invoke("get_gyro_settings").then((s) => { settings = s; labels(); });
    lastCal = c.state;
  }

  const startPolling = Studio.poll(pane, async () => {
    try {
      const l = await invoke("get_gyro_live");
      meter("yaw", -l.axes.yaw); // shown as + = right
      meter("pitch", l.axes.pitch);
      meter("roll", -l.axes.roll);
      const [h, v] = l.screen;
      const k = 26 / FULL;
      const cl = (x) => Math.max(-26, Math.min(26, x * k));
      $("gyro-dot").style.transform = `translate(${cl(h)}px, ${cl(v)}px)`;
      const [text, cls] = !settings?.enabled ? ["Off", ""]
        : !l.sensor ? ["Waiting for controller", " warn"]
        : l.active ? ["Moving the mouse", " on"]
        : [settings.activation === "toggle" ? "Ready: press the button" : "Ready: hold the button", ""];
      Studio.put($("gyro-pill"), text, "gy-pill" + cls);
      Studio.put($("gyro-sensor-note"), l.sensor ? "" : "Waiting for motion data from the controller…");
      calStatus(l.calibration);
    } catch (e) {
      $("gyro-sensor-note").textContent = String(e);
    }
  }, 50);

  $("gyro-cal").addEventListener("click", async () => {
    $("gyro-cal-status").textContent = "";
    try { await invoke("start_gyro_calibration"); } catch (e) { $("gyro-cal-status").textContent = String(e); }
  });
  $("gyro-cal-clear").addEventListener("click", async () => {
    try {
      settings = await invoke("clear_gyro_calibration");
      calSay("Calibration cleared.");
      labels();
    } catch (e) { $("gyro-cal-status").textContent = String(e); }
  });

  async function load() {
    try {
      if (!buttons.length) {
        buttons = await invoke("button_catalog");
        const opts = buttons.map((b) => `<option value="${b.id}">${b.label}</option>`).join("");
        $("gyro-button").innerHTML = opts;
        $("gyro-ratchet").innerHTML = `<option value="">None</option>` + opts;
      }
      settings = await invoke("get_gyro_settings");
      render();
    } catch (e) {
      $("gyro-sensor-note").textContent = String(e);
    }
  }
  // Settings are saved per profile: on a switch, drop an edit that was about to save into the old
  // profile, then show the new one's.
  Studio.profileScope($("gyro-profile"), () => {
    saver.cancel();
    if (settings) load();
  });

  async function show() {
    await load();
    startPolling();
  }
})();
