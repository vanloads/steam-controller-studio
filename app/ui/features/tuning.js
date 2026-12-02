// Sticks page (pane id tuning-view): stick dead zones / curves / speed / invert + calibration, and trigger modes
// (normal, hair trigger, on/off). Rust side: app/src-tauri/src/features/tuning.rs.
(() => {
  const { invoke, $, cssVar } = Studio;

  Studio.css(`
  /* Header rows, help text (.tn-hint), switch lists (.tn-checks), small buttons and status lines are shared (style.css). */
  .tn-top .switch { flex: 1 1 320px; }
  .tn-viz { display: flex; gap: var(--sp-4); align-items: flex-start; flex-wrap: wrap; }
  .tn-viz canvas { background: var(--panel-2); border-radius: var(--r-card); box-shadow: inset 0 0 0 1px var(--line); }
  .tn-legend { color: var(--text-help); font-size: var(--fs-xs); line-height: var(--lh-xs); display: grid; gap: var(--sp-2); }
  .tn-legend i { display: inline-block; width: 8px; height: 8px; border-radius: 50%; margin-right: var(--sp-2); vertical-align: 0; }
  .tn-s { display: grid; gap: var(--sp-1); }
  .tn-s .control-label { margin: 0; }
  .tn-presets { display: flex; gap: var(--sp-2); flex-wrap: wrap; margin-bottom: var(--sp-1); }
  .tn-bars { display: grid; gap: var(--sp-1); }
  .tn-bar { position: relative; height: 16px; background: var(--panel-2); box-shadow: inset 0 0 0 1px var(--line); border-radius: var(--r-chip); overflow: hidden; }
  .tn-bar > b { position: absolute; left: 0; top: 0; bottom: 0; width: 0; max-width: 100%; }
  .tn-bar.raw > b { background: var(--muted); opacity: 0.6; }
  .tn-bar.out > b { background: var(--accent); }
  .tn-bar > em { position: absolute; top: 0; bottom: 0; width: 2px; background: var(--pressed); }
  .tn-barlabel { display: flex; justify-content: space-between; font-size: var(--fs-xs); line-height: var(--lh-xs); color: var(--text-help); }
  .tn-wizard { border-color: var(--accent); }
  .tn-wizard .tn-step { font-size: var(--fs-lg); }
  .tn-wizard .tn-step b { color: var(--pressed); }
  .tn-progress { height: 8px; background: var(--panel-2); border-radius: var(--r-chip); overflow: hidden; }
  .tn-progress > b { display: block; height: 100%; width: 0; background: var(--accent); transition: width 0.1s linear; }
  `);

  const STICKS = [
    { key: "left_stick", name: "Left stick", raw: ["lx", "ly"] },
    { key: "right_stick", name: "Right stick", raw: ["rx", "ry"] },
  ];
  const TRIGGERS = [
    { key: "left_trigger", name: "Left trigger", raw: "lt" },
    { key: "right_trigger", name: "Right trigger", raw: "rt" },
  ];
  const PRESETS = [
    { name: "Even", curve: 1.0, hint: "straight line" },
    { name: "Precise centre", curve: 2.0, hint: "slow near the middle" },
    { name: "Quick start", curve: 0.6, hint: "fast off the centre" },
  ];

  // ---------- markup ----------
  const pct = (v) => `${Math.round(v * 100)}%`;
  const slider = (path, label, hint, min, max, step, fmt = "pct") => `
    <div class="tn-s" data-row="${path}">
      <div class="control-label">${label} <span id="tn-v-${path.replace(".", "-")}"></span></div>
      <input type="range" data-path="${path}" data-fmt="${fmt}" min="${min}" max="${max}" step="${step}">
      <div class="tn-hint">${hint}</div>
    </div>`;

  const stickCard = (s) => `
    <section class="card" id="tn-${s.key}">
      <div class="tn-head"><h3>${s.name}</h3>
        <div class="tn-actions">
          <button data-reset="${s.key}" title="Back to the starting values (keeps calibration)">Reset</button>
        </div>
      </div>
      <div class="tn-viz">
        <canvas id="tn-c-${s.key}" width="200" height="200"></canvas>
        <div class="tn-legend">
          <span><i style="background:var(--muted)"></i>Where your stick is</span>
          <span><i style="background:var(--accent)"></i>What games see</span>
          <span><i style="border:1px dashed var(--pressed)"></i>Dead zone and edge zone</span>
          <canvas id="tn-g-${s.key}" width="150" height="110" title="Response: how far you push (across) vs how far games see (up)"></canvas>
          <span>Response: push (across) vs output (up)</span>
        </div>
      </div>
      ${slider(`${s.key}.dead_zone`, "Centre dead zone", "Ignore small movements near the middle. Raise it if the character drifts on its own.", 0, 0.5, 0.005)}
      ${slider(`${s.key}.anti_dead_zone`, "Skip the game's dead zone", "Games often ignore the first part of the stick too. This makes them react as soon as you move. Keep at 0% unless movement feels late.", 0, 0.5, 0.005)}
      ${slider(`${s.key}.outer_dead_zone`, "Edge zone", "Pushing into the outer edge counts as fully pushed, so you always reach full speed.", 0, 0.3, 0.005)}
      <div class="tn-s">
        <div class="control-label">Response <span id="tn-v-${s.key}-curve"></span></div>
        <div class="tn-presets" data-presets="${s.key}">
          ${PRESETS.map((p) => `<button data-curve="${p.curve}" title="${p.hint}">${p.name}</button>`).join("")}
        </div>
        <input type="range" data-path="${s.key}.curve" data-fmt="curve" min="0.3" max="3" step="0.05">
        <div class="tn-hint">Right = finer aiming near the middle; left = faster off the centre.</div>
      </div>
      ${slider(`${s.key}.sensitivity`, "Speed", "Above 100% reaches full speed before the stick is all the way out.", 0.5, 2, 0.05)}
      <div class="tn-checks">
        <label class="switch"><span>Flip left/right</span><input type="checkbox" data-path="${s.key}.invert_x"></label>
        <label class="switch"><span>Flip up/down</span><input type="checkbox" data-path="${s.key}.invert_y"></label>
      </div>
      <div class="tn-hint" id="tn-cal-${s.key}"></div>
    </section>`;

  const triggerCard = (t) => `
    <section class="card" id="tn-${t.key}">
      <div class="tn-head"><h3>${t.name}</h3>
        <div class="tn-actions">
          <select class="tn-mode" data-mode="${t.key}">
            <option value="normal">Normal (gradual)</option>
            <option value="hair">Hair trigger</option>
            <option value="digital">On / off</option>
          </select>
          <button data-reset="${t.key}">Reset</button>
        </div>
      </div>
      <div class="tn-hint" id="tn-mh-${t.key}"></div>
      <div class="tn-bars">
        <div class="tn-barlabel"><span>Your pull</span><span id="tn-rv-${t.key}"></span></div>
        <div class="tn-bar raw" id="tn-rb-${t.key}"><b></b><em data-mark="a"></em><em data-mark="b"></em></div>
        <div class="tn-barlabel"><span>What games see</span><span id="tn-ov-${t.key}"></span></div>
        <div class="tn-bar out" id="tn-ob-${t.key}"><b></b></div>
      </div>
      ${slider(`${t.key}.start`, "Ignore light pulls", "Pulls lighter than this count as not pressed.", 0, 0.5, 0.005)}
      ${slider(`${t.key}.end`, "Full press at", "Pulled this far already counts as all the way.", 0.3, 1, 0.005)}
      ${slider(`${t.key}.curve`, "Response", "Right = finer control on light pulls; left = ramps up faster.", 0.3, 3, 0.05, "curve")}
      ${slider(`${t.key}.threshold`, "Switch point", "How far you pull before it switches on.", 0.05, 0.95, 0.01)}
      ${slider(`${t.key}.hair_step`, "Hair trigger distance", "How far it has to move in, or let up, to switch. Smaller = faster repeat shots.", 0.01, 0.3, 0.005)}
    </section>`;

  const html = `
    <p class="prof-saving" id="tn-profile"></p>
    <section class="card">
      <div class="tn-top">
        <label class="switch"><span>Use these settings for the virtual controller</span><input type="checkbox" id="tn-enabled" data-path="enabled"></label>
      </div>
      <div class="tn-hint">Changes apply instantly and are saved. Turn this off to send the sticks and triggers to games exactly as they are.</div>
      <span class="tn-live" id="tn-live"></span>
      <div class="tn-actions">
        <button class="primary" id="tn-cal-start">Calibrate sticks</button>
        <button id="tn-cal-clear">Forget calibration</button>
      </div>
      <div class="tn-status" id="tn-status"></div>
    </section>
    <section class="card tn-wizard" id="tn-wizard" hidden>
      <div class="tn-step" id="tn-w-step"></div>
      <div class="tn-progress"><b id="tn-w-bar"></b></div>
      <div class="tn-hint" id="tn-w-info"></div>
      <div class="tn-actions">
        <button class="primary" id="tn-w-next"></button>
        <button id="tn-w-cancel">Cancel</button>
      </div>
    </section>
    <h2>Sticks</h2>
    <div class="row-2">${STICKS.map(stickCard).join("")}</div>
    <h2>Triggers</h2>
    <div class="row-2">${TRIGGERS.map(triggerCard).join("")}</div>`;

  const pane = Studio.addTab({ id: "tuning", title: "Tuning", html, onShow: load });

  // ---------- settings ----------
  let cfg = null;
  let defaults = null;
  let live = null;

  const status = Studio.statusLine($("tn-status"), "tn-status");

  let saveSeq = 0;
  let saveSeqAt = 0; // the save() call the pending timer belongs to
  const saver = Studio.debounced(async () => {
    const seq = saveSeqAt;
    try {
      const clean = await invoke("set_tuning", { tuning: cfg });
      // Take what the backend clamped, unless something changed meanwhile.
      if (seq !== saveSeq) return;
      cfg = clean;
      refreshControls();
      status("Saved", "ok");
    } catch (e) {
      status(String(e), "err");
    }
  }, 150);
  function save() {
    saveSeqAt = ++saveSeq;
    saver.call();
  }

  function refreshControls() {
    if (!cfg) return;
    pane.querySelectorAll("input[type=range][data-path]").forEach((el) => {
      const v = Studio.getPath(cfg, el.dataset.path);
      if (document.activeElement !== el) el.value = v;
      const lab = $(`tn-v-${el.dataset.path.replace(".", "-")}`);
      if (lab) lab.textContent = el.dataset.fmt === "pct" ? pct(v) : Number(v).toFixed(2);
    });
    pane.querySelectorAll("input[type=checkbox][data-path]").forEach((el) => (el.checked = !!Studio.getPath(cfg, el.dataset.path)));
    for (const s of STICKS) {
      const c = cfg[s.key].curve;
      pane.querySelectorAll(`[data-presets="${s.key}"] button`).forEach((b) => b.classList.toggle("on", Math.abs(Number(b.dataset.curve) - c) < 0.01));
      const cal = cfg[s.key].cal;
      const isDefault = cal.center_x === 0 && cal.center_y === 0 && cal.min_x === -32768 && cal.max_x === 32767 && cal.min_y === -32768 && cal.max_y === 32767;
      $(`tn-cal-${s.key}`).textContent = isDefault
        ? "Not calibrated (using the full range). Calibrate if the stick doesn't reach full speed or sits off-centre."
        : `Calibrated: centre ${pct(cal.center_x / 32767)} / ${pct(cal.center_y / 32767)} off, edges measured.`;
    }
    for (const t of TRIGGERS) {
      const mode = cfg[t.key].mode;
      pane.querySelector(`[data-mode="${t.key}"]`).value = mode;
      const show = { start: true, end: mode === "normal", curve: mode === "normal", threshold: mode === "digital", hair_step: mode === "hair" };
      for (const [k, on] of Object.entries(show)) pane.querySelector(`[data-row="${t.key}.${k}"]`).hidden = !on;
      $(`tn-mh-${t.key}`).textContent = {
        normal: "Gradual, like a gas pedal. Best for driving.",
        hair: "Counts as fully pressed the moment you start pulling, and lets go the moment you ease off, even halfway down. Best for fast shooting.",
        digital: "Either fully on or off, like a button. Some games prefer this.",
      }[mode];
    }
    drawAll();
  }

  pane.addEventListener("input", (e) => {
    const el = e.target;
    if (!cfg || !el.dataset.path) return;
    Studio.setPath(cfg, el.dataset.path, el.type === "checkbox" ? el.checked : Number(el.value));
    refreshControls();
    save();
  });
  pane.addEventListener("change", (e) => {
    const el = e.target;
    if (!cfg || !el.dataset.mode) return;
    cfg[el.dataset.mode].mode = el.value;
    refreshControls();
    save();
  });
  pane.addEventListener("click", (e) => {
    const b = e.target.closest("button");
    if (!b || !cfg) return;
    if (b.dataset.curve) {
      const key = b.closest("[data-presets]").dataset.presets;
      cfg[key].curve = Number(b.dataset.curve);
      refreshControls();
      save();
    } else if (b.dataset.reset) {
      const key = b.dataset.reset;
      const keep = cfg[key].cal;
      cfg[key] = structuredClone(defaults[key]);
      if (keep) cfg[key].cal = keep;
      refreshControls();
      save();
      status(`Reset ${key.replace("_", " ")}`, "ok");
    }
  });

  $("tn-cal-clear").addEventListener("click", () => {
    if (!cfg) return;
    for (const s of STICKS) cfg[s.key].cal = structuredClone(defaults[s.key].cal);
    refreshControls();
    save();
    status("Calibration forgotten", "ok");
  });

  // ---------- maths (mirror of tuning.rs, for drawing only) ----------
  function calAxis(v, c, lo, hi) {
    const d = v - c;
    const span = d >= 0 ? hi - c : c - lo;
    return span <= 0 ? 0 : Math.max(-1, Math.min(1, d / span));
  }
  function shape(t, m) {
    const inner = t.dead_zone;
    const outer = Math.max(1 - t.outer_dead_zone, inner + 0.05);
    if (!(m > inner)) return 0;
    let x = Math.max(0, Math.min(1, (m - inner) / (outer - inner)));
    x = Math.min(x ** t.curve * t.sensitivity, 1);
    if (!(x > 0)) return 0;
    return t.anti_dead_zone + (1 - t.anti_dead_zone) * x;
  }

  // ---------- drawing ----------
  function drawStick(s) {
    const cv = $(`tn-c-${s.key}`);
    const g = cv.getContext("2d");
    const W = cv.width, R = W / 2 - 12, C = W / 2;
    const t = cfg[s.key];
    g.clearRect(0, 0, W, W);
    // Frame: full range circle + crosshair.
    g.strokeStyle = cssVar("--line");
    g.lineWidth = 1;
    g.beginPath(); g.arc(C, C, R, 0, Math.PI * 2); g.stroke();
    g.beginPath(); g.moveTo(C - R, C); g.lineTo(C + R, C); g.moveTo(C, C - R); g.lineTo(C, C + R); g.stroke();
    // Dead zone (around the calibrated centre) and edge zone.
    const cx = C + (t.cal.center_x / 32767) * R, cy = C - (t.cal.center_y / 32767) * R;
    g.setLineDash([4, 4]);
    g.strokeStyle = cssVar("--pressed");
    g.fillStyle = cssVar("--pressed-soft");
    g.beginPath(); g.arc(cx, cy, Math.max(1, t.dead_zone * R), 0, Math.PI * 2); g.fill(); g.stroke();
    g.beginPath(); g.arc(cx, cy, (1 - t.outer_dead_zone) * R, 0, Math.PI * 2); g.stroke();
    g.setLineDash([]);
    if (!live) return;
    const [kx, ky] = s.raw;
    const dot = (x, y, fill, r) => { g.fillStyle = fill; g.beginPath(); g.arc(C + x * R, C - y * R, r, 0, Math.PI * 2); g.fill(); };
    const rawX = live.raw[kx] / 32767, rawY = live.raw[ky] / 32767;
    const outX = live.out[kx] / 32767, outY = live.out[ky] / 32767;
    g.strokeStyle = cssVar("--muted");
    g.beginPath(); g.moveTo(C + rawX * R, C - rawY * R); g.lineTo(C + outX * R, C - outY * R); g.stroke();
    dot(rawX, rawY, cssVar("--muted"), 6);
    dot(outX, outY, cssVar("--accent"), 6);
  }

  function drawCurve(s) {
    const cv = $(`tn-g-${s.key}`);
    const g = cv.getContext("2d");
    const W = cv.width, H = cv.height, P = 8;
    const t = cfg[s.key];
    g.clearRect(0, 0, W, H);
    g.fillStyle = cssVar("--panel-2");
    g.fillRect(0, 0, W, H);
    g.strokeStyle = cssVar("--line");
    g.strokeRect(P, P, W - 2 * P, H - 2 * P);
    g.setLineDash([3, 3]);
    g.beginPath(); g.moveTo(P, H - P); g.lineTo(W - P, P); g.stroke();
    g.setLineDash([]);
    g.strokeStyle = cssVar("--accent");
    g.lineWidth = 2;
    g.beginPath();
    for (let i = 0; i <= 100; i++) {
      const m = i / 100, o = shape(t, m);
      const x = P + m * (W - 2 * P), y = H - P - o * (H - 2 * P);
      i ? g.lineTo(x, y) : g.moveTo(x, y);
    }
    g.stroke();
    g.lineWidth = 1;
    if (live) {
      const c = t.cal, [kx, ky] = s.raw;
      const m = Math.min(1, Math.hypot(calAxis(live.raw[kx], c.center_x, c.min_x, c.max_x), calAxis(live.raw[ky], c.center_y, c.min_y, c.max_y)));
      const o = shape(t, m);
      g.fillStyle = cssVar("--pressed");
      g.beginPath(); g.arc(P + m * (W - 2 * P), H - P - o * (H - 2 * P), 4, 0, Math.PI * 2); g.fill();
    }
  }

  function drawTrigger(t) {
    const tt = cfg[t.key];
    const rawBar = $(`tn-rb-${t.key}`), outBar = $(`tn-ob-${t.key}`);
    const [a, b] = rawBar.querySelectorAll("em");
    const marks = tt.mode === "normal" ? [tt.start, tt.end] : tt.mode === "digital" ? [tt.threshold, null] : [tt.start, null];
    a.style.left = `calc(${marks[0] * 100}% - 1px)`;
    b.hidden = marks[1] == null;
    if (marks[1] != null) b.style.left = `calc(${marks[1] * 100}% - 1px)`;
    const r = live ? Math.max(0, live.raw[t.raw]) / 32767 : 0;
    const o = live ? Math.max(0, live.out[t.raw]) / 32767 : 0;
    rawBar.querySelector("b").style.width = `${r * 100}%`;
    outBar.querySelector("b").style.width = `${o * 100}%`;
    Studio.put($(`tn-rv-${t.key}`), live ? pct(r) : "–");
    Studio.put($(`tn-ov-${t.key}`), live ? pct(o) : "–");
  }

  function drawAll() {
    if (!cfg) return;
    STICKS.forEach((s) => { drawStick(s); drawCurve(s); });
    TRIGGERS.forEach(drawTrigger);
  }

  // ---------- live polling (30 Hz while the page is on screen) ----------
  function liveText() {
    const tp = live?.trackpad ?? [false, false];
    const from = tp[0] && tp[1] ? " (both sticks from the trackpads right now)" : tp[0] ? " (left stick from a trackpad right now)" : tp[1] ? " (right stick from a trackpad right now)" : "";
    if (!live) Studio.put($("tn-live"), "No live preview. Connect the controller and turn on the virtual controller to see your sticks here.", "tn-live");
    else if (live.from_pad) Studio.put($("tn-live"), `Live: showing exactly what games get${from}`, "tn-live ok");
    else Studio.put($("tn-live"), "Preview (the virtual controller is off, so games don't see this yet)", "tn-live");
  }
  const startPolling = Studio.poll(pane, async () => {
    try {
      live = await invoke("get_tuning_live");
    } catch {
      live = null;
    }
    liveText();
    wizardSample();
    drawAll();
  }, 33);

  // ---------- calibration wizard ----------
  // Step 1: hands off, average the resting position. Step 2: roll both sticks around the edge,
  // keep the furthest point per direction. Then save as each stick's calibration.
  const CENTER_MS = 2000, EDGE_MS = 8000, SECTORS = 16, MIN_SPAN = 4000;
  let wiz = null;

  function wizShow(step, info, next, progress) {
    $("tn-wizard").hidden = false;
    $("tn-w-step").innerHTML = step;
    $("tn-w-info").textContent = info;
    $("tn-w-next").textContent = next || "";
    $("tn-w-next").hidden = !next;
    $("tn-w-bar").style.width = `${Math.round((progress || 0) * 100)}%`;
  }
  function wizEnd(msg, kind) {
    wiz = null;
    $("tn-wizard").hidden = true;
    if (msg) status(msg, kind);
  }

  $("tn-cal-start").addEventListener("click", () => {
    if (!live) {
      status("No live data. Connect the controller (and turn on the virtual controller) first.", "err");
      return;
    }
    wiz = { phase: "ready" };
    wizShow("Step 1 of 2: <b>Let go of both sticks</b> and put the controller down.", "Press Start, then don't touch the sticks for 2 seconds.", "Start", 0);
  });
  $("tn-w-cancel").addEventListener("click", () => wizEnd("Calibration cancelled"));
  $("tn-w-next").addEventListener("click", () => {
    if (!wiz) return;
    if (wiz.phase === "ready") {
      wiz = { phase: "center", t0: performance.now(), sums: STICKS.map(() => ({ x: 0, y: 0, n: 0, pts: [] })) };
      wizShow("Step 1 of 2: <b>Hands off...</b>", "Measuring the resting position.", null, 0);
    } else if (wiz.phase === "edges-ready") {
      wiz.phase = "edges";
      wiz.t0 = performance.now();
    } else if (wiz.phase === "edges") {
      finishEdges();
    }
  });

  function wizardSample() {
    if (!wiz || !live) return;
    const now = performance.now();
    if (wiz.phase === "center") {
      STICKS.forEach((s, i) => {
        const a = wiz.sums[i], x = live.raw[s.raw[0]], y = live.raw[s.raw[1]];
        a.x += x; a.y += y; a.n++; a.pts.push([x, y]);
      });
      const p = (now - wiz.t0) / CENTER_MS;
      $("tn-w-bar").style.width = `${Math.min(100, p * 100)}%`;
      if (p >= 1) {
        wiz.centers = wiz.sums.map((a) => {
          const cx = Math.round(a.x / Math.max(1, a.n)), cy = Math.round(a.y / Math.max(1, a.n));
          const wobble = Math.max(0, ...a.pts.map(([x, y]) => Math.hypot(x - cx, y - cy))) / 32767;
          return { cx, cy, wobble };
        });
        wiz.edges = wiz.centers.map((c) => ({ min_x: c.cx, max_x: c.cx, min_y: c.cy, max_y: c.cy, sectors: new Set() }));
        wiz.phase = "edges-ready";
        const wob = wiz.centers.map((c, i) => `${STICKS[i].name}: wobbles ${pct(c.wobble)} at rest`).join(". ");
        wizShow("Step 2 of 2: <b>Roll both sticks slowly around the edge</b>, pushed all the way out, 2 or 3 full circles.",
          `${wob}. Press Start, then roll. It finishes by itself after 8 seconds, or press Done.`, "Start", 0);
      }
    } else if (wiz.phase === "edges") {
      STICKS.forEach((s, i) => {
        const e = wiz.edges[i], c = wiz.centers[i], x = live.raw[s.raw[0]], y = live.raw[s.raw[1]];
        e.min_x = Math.min(e.min_x, x); e.max_x = Math.max(e.max_x, x);
        e.min_y = Math.min(e.min_y, y); e.max_y = Math.max(e.max_y, y);
        const dx = x - c.cx, dy = y - c.cy;
        if (Math.hypot(dx, dy) > 0.6 * 32767) e.sectors.add(Math.floor(((Math.atan2(dy, dx) + Math.PI) / (2 * Math.PI)) * SECTORS) % SECTORS);
      });
      const p = (now - wiz.t0) / EDGE_MS;
      const cover = wiz.edges.map((e) => e.sectors.size);
      wizShow("Step 2 of 2: <b>Keep rolling around the edge...</b>",
        STICKS.map((s, i) => `${s.name}: ${Math.round((cover[i] / SECTORS) * 100)}% of the circle`).join(" · "), "Done", Math.min(1, p));
      if (p >= 1) finishEdges();
    }
  }

  function finishEdges() {
    const results = [];
    STICKS.forEach((s, i) => {
      const c = wiz.centers[i], e = wiz.edges[i];
      const ok = e.max_x - c.cx >= MIN_SPAN && c.cx - e.min_x >= MIN_SPAN && e.max_y - c.cy >= MIN_SPAN && c.cy - e.min_y >= MIN_SPAN;
      if (ok) {
        cfg[s.key].cal = { center_x: c.cx, center_y: c.cy, min_x: e.min_x, max_x: e.max_x, min_y: e.min_y, max_y: e.max_y };
        results.push(`${s.name} calibrated`);
      } else {
        results.push(`${s.name} skipped (it didn't reach the edges)`);
      }
    });
    refreshControls();
    save();
    wizEnd(results.join(". ") + ".", results.some((r) => r.includes("skipped")) ? "err" : "ok");
  }

  // Settings are saved per profile: on a switch, an edit not saved
  // yet is dropped and the new profile's settings are shown.
  Studio.profileScope($("tn-profile"), async () => {
    saver.cancel();
    saveSeq++;
    if (!cfg) return;
    try {
      cfg = await invoke("get_tuning");
      refreshControls();
    } catch (err) {
      status(String(err), "err");
    }
  });

  // ---------- load ----------
  async function load() {
    try {
      [cfg, defaults] = await Promise.all([invoke("get_tuning"), invoke("get_tuning_defaults")]);
      refreshControls();
    } catch (e) {
      status(String(e), "err");
    }
    liveText();
    startPolling();
  }
})();
