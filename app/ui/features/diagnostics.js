// Settings > Diagnostics: live view of what the controller reports (connection, report rate,
// wireless link, battery, raw sticks, triggers, trackpads, motion sensors) plus a stick range
// check. Buttons are not listed here: the 3D view on the Controller page lights them up (touch included).
// Rust side: app/src-tauri/src/features/diagnostics.rs. Events flow only while this page is open.
(() => {
  const { invoke, listen, $, cssVar } = Studio;

  Studio.css(`
  .dg-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 280px), 1fr)); gap: var(--page-gap); }
  .dg-kv { display: grid; grid-template-columns: auto minmax(0, 1fr); gap: var(--sp-1) var(--sp-3); font-size: var(--fs-sm); line-height: var(--lh-sm); margin: 0; }
  .dg-kv dt { color: var(--text-help); }
  .dg-kv dd { margin: 0; font-variant-numeric: tabular-nums; }
  .dg-big { font-size: var(--fs-display); line-height: 28px; font-weight: 600; font-variant-numeric: tabular-nums; overflow-wrap: anywhere; }
  .dg-ok { color: var(--mapped); }
  .dg-bad { color: var(--danger); }
  .dg-canvas-row { display: flex; gap: var(--sp-4); flex-wrap: wrap; justify-content: space-around; }
  .dg-canvas-row figure { margin: 0; text-align: center; }
  .dg-canvas-row figcaption { color: var(--text-help); font-size: var(--fs-xs); line-height: var(--lh-xs); margin-top: var(--sp-2); font-variant-numeric: tabular-nums; }
  .dg-canvas-row canvas { background: var(--bg); border: 1px solid var(--line); border-radius: var(--r-card); display: block; }
  .dg-bar { height: 12px; background: var(--bg); border: 1px solid var(--line); border-radius: var(--r-chip); overflow: hidden; }
  .dg-bar > div { height: 100%; width: 0; background: var(--accent); }
  .dg-bar-row { display: grid; grid-template-columns: 110px minmax(0, 1fr) 64px; gap: var(--sp-3); align-items: center; font-size: var(--fs-sm); line-height: var(--lh-sm); }
  .dg-bar-row span:last-child { text-align: right; font-variant-numeric: tabular-nums; }
  .dg-bytes { display: grid; grid-template-columns: repeat(auto-fill, minmax(52px, 1fr)); gap: var(--sp-1); font: var(--fs-xs)/var(--lh-xs) Consolas, monospace; }
  .dg-byte { border: 1px solid var(--line); border-radius: var(--r-chip); padding: var(--sp-1); text-align: center; transition: background 0.4s; }
  .dg-byte i { display: block; font-style: normal; color: var(--text-help); }
  .dg-byte b { font-weight: 600; font-size: var(--fs-sm); }
  .dg-byte.varies { border-color: var(--accent); }
  .dg-byte.changed { background: var(--accent-soft); }
  .dg-table { width: 100%; border-collapse: collapse; font-size: var(--fs-sm); line-height: var(--lh-sm); font-variant-numeric: tabular-nums; }
  .dg-table th, .dg-table td { padding: var(--sp-1) var(--sp-2); text-align: right; border-bottom: 1px solid var(--line); }
  .dg-table th:first-child, .dg-table td:first-child { text-align: left; }
  .dg-table th { color: var(--text-help); font-weight: 500; }
  .dg-head .switch { margin: 0; }
  .dg-lq { display: grid; grid-template-columns: minmax(0, 1fr) auto; gap: var(--sp-3); align-items: center; font-size: var(--fs-sm); }
  .dg-lq > span { font-variant-numeric: tabular-nums; min-width: 92px; text-align: right; }
  .dg-lq-hist { display: flex; align-items: flex-end; gap: 1px; height: 28px; }
  .dg-lq-hist i { flex: 1; min-width: 2px; max-width: 6px; background: var(--mapped); border-radius: 1px 1px 0 0; }
  .dg-lq-hist i.fair { background: var(--accent); }
  .dg-lq-hist i.poor { background: var(--danger); }
  `);

  const html = `
  <p class="dg-muted">Raw readings, about 30 updates per second while this page is open. Mostly useful when something
  seems wrong, or for working out what the controller sends.</p>
  <div class="dg-grid">
    <section class="card">
      <h2>Connection</h2>
      <div class="dg-big" id="dg-conn">Not connected</div>
      <dl class="dg-kv">
        <dt>Connected by</dt><dd id="dg-transport">-</dd>
        <dt>Updates per second</dt><dd id="dg-rate">-</dd>
        <dt>Longest pause</dt><dd id="dg-gap">-</dd>
        <dt>Other reports</dt><dd id="dg-others">-</dd>
      </dl>
    </section>
    <section class="card">
      <h2>Battery</h2>
      <div class="dg-big" id="dg-batt-level">-</div>
      <div class="dg-bar"><div id="dg-batt-bar"></div></div>
      <dl class="dg-kv">
        <dt>Status</dt><dd id="dg-batt-state">-</dd>
        <dt>Battery voltage</dt><dd id="dg-batt-mv">-</dd>
        <dt>System voltage</dt><dd id="dg-sys-mv">-</dd>
        <dt>Charger voltage</dt><dd id="dg-in-mv">-</dd>
        <dt>Battery current</dt><dd id="dg-cur">-</dd>
        <dt>Charger current</dt><dd id="dg-in-cur">-</dd>
        <dt>Temperature (raw)</dt><dd id="dg-temp">-</dd>
      </dl>
      <div class="dg-muted" id="dg-batt-age">The controller sends battery news every few seconds.</div>
    </section>
    <section class="card">
      <h2>Wireless link</h2>
      <div class="dg-big" id="dg-link">-</div>
      <div class="dg-lq" title="Packets the puck delivered, compared with a clean link (about 264 a second)">
        <div class="dg-bar"><div id="dg-lq-bar"></div></div><span id="dg-lq-label">-</span></div>
      <div class="dg-lq-hist" id="dg-lq-hist" title="Link quality over the last 30 seconds"></div>
      <dl class="dg-kv">
        <dt>Received by the puck</dt><dd id="dg-link-packets">-</dd>
        <dt>Last connect event</dt><dd id="dg-wireless">none seen</dd>
      </dl>
      <div class="dg-muted">Raw link report (0x7B). Bytes that have changed since Reset have a blue edge and show their lowest..highest value; a flash means it just changed. Walk away from the puck and watch which ones move.</div>
      <div class="dg-bytes" id="dg-link-bytes"></div>
    </section>
  </div>

  <section class="card">
    <h2>Sticks and trackpads</h2>
    <div class="dg-canvas-row">
      <figure><canvas id="dg-ls" width="160" height="160"></canvas><figcaption id="dg-ls-t">Left stick</figcaption></figure>
      <figure><canvas id="dg-rs" width="160" height="160"></canvas><figcaption id="dg-rs-t">Right stick</figcaption></figure>
      <figure><canvas id="dg-lp" width="160" height="160"></canvas><figcaption id="dg-lp-t">Left trackpad</figcaption></figure>
      <figure><canvas id="dg-rp" width="160" height="160"></canvas><figcaption id="dg-rp-t">Right trackpad</figcaption></figure>
    </div>
    <div class="dg-muted">The dashed box shows the furthest each stick has gone since you pressed Reset. Trackpad dots grow with pressure.</div>
  </section>

  <div class="row-2">
    <section class="card">
      <h2>Triggers and pad pressure</h2>
      ${[["lt", "Left trigger"], ["rt", "Right trigger"], ["lpp", "Left pad press"], ["rpp", "Right pad press"]].map(([id, name]) =>
        `<div class="dg-bar-row"><span>${name}</span><div class="dg-bar"><div id="dg-${id}"></div></div><span id="dg-${id}-v">0</span></div>`).join("\n")}
    </section>
    <section class="card">
      <div class="dg-head">
        <h2>Motion sensors</h2>
        <label class="switch"><input type="checkbox" id="dg-imu"> Show motion sensors</label>
      </div>
      <table class="dg-table">
        <tr><th></th><th>X</th><th>Y</th><th>Z</th></tr>
        <tr><td>Tilt (g)</td><td id="dg-ax">-</td><td id="dg-ay">-</td><td id="dg-az">-</td></tr>
        <tr><td>Turn (raw)</td><td id="dg-gx">-</td><td id="dg-gy">-</td><td id="dg-gz">-</td></tr>
      </table>
      <div class="dg-muted">The controller only sends motion data while this is on. Lying still, tilt should add up to about 1 g and turn should sit near 0.</div>
    </section>
  </div>

  <section class="card">
    <div class="dg-head"><h2>Stick check</h2><button id="dg-reset">Reset</button></div>
    <div class="dg-muted">Press Reset, roll each stick round its edge a few times and let go. Min and max should get close to the ends of the range (about -32768 and 32767) and each stick should settle near 0.</div>
    <table class="dg-table" id="dg-ranges"></table>
  </section>
  `;

  const pane = Studio.addTab({ id: "diagnostics", title: "Diagnostics", html, onShow: activate });

  // The stick check's rows: [key in the snapshot's ranges, name, value now].
  const AXES = [
    ["lx", "Left stick left/right", (s) => s.left_stick[0]], ["ly", "Left stick down/up", (s) => s.left_stick[1]],
    ["rx", "Right stick left/right", (s) => s.right_stick[0]], ["ry", "Right stick down/up", (s) => s.right_stick[1]],
    ["lt", "Left trigger", (s) => s.triggers[0]], ["rt", "Right trigger", (s) => s.triggers[1]],
    ["lpx", "Left pad left/right", (s) => s.left_pad.x], ["lpy", "Left pad down/up", (s) => s.left_pad.y], ["lpp", "Left pad pressure", (s) => s.left_pad.pressure],
    ["rpx", "Right pad left/right", (s) => s.right_pad.x], ["rpy", "Right pad down/up", (s) => s.right_pad.y], ["rpp", "Right pad pressure", (s) => s.right_pad.pressure],
  ];
  const FULL = 32767;
  let active = false;
  let lastLinkRaw = [];
  let maxPressure = 1; // trackpad pressure scale is unknown: bars scale to the largest seen

  // Snapshots arrive 30 times a second and mostly repeat: only write what changed.
  const text = (id, value) => Studio.put($(id), String(value));
  const shown = {};
  const setHtml = (id, markup) => { if (shown[id] !== markup) $(id).innerHTML = shown[id] = markup; };

  function setActive(on) {
    if (on === active) return;
    active = on;
    invoke("set_diagnostics_active", { active: on }).catch(() => {});
  }

  async function activate() {
    setActive(true);
    try {
      render(await invoke("get_diagnostics"));
    } catch (e) {
      $("dg-conn").textContent = String(e);
    }
  }

  // Off again as soon as the pane is hidden, however that happens.
  new MutationObserver(() => setActive(!pane.hidden)).observe(pane, { attributes: true, attributeFilter: ["hidden"] });
  window.addEventListener("beforeunload", () => setActive(false));

  // ---- drawing ----

  function drawStick(canvas, x, y, ranges, kx, ky) {
    const ctx = canvas.getContext("2d");
    const w = canvas.width, c = w / 2, r = w / 2 - 8;
    ctx.clearRect(0, 0, w, canvas.height);
    ctx.strokeStyle = cssVar("--line");
    ctx.lineWidth = 1;
    ctx.beginPath(); ctx.arc(c, c, r, 0, Math.PI * 2); ctx.stroke();
    ctx.beginPath(); ctx.moveTo(c - r, c); ctx.lineTo(c + r, c); ctx.moveTo(c, c - r); ctx.lineTo(c, c + r); ctx.stroke();
    // Range seen since reset. Y is up-positive; the canvas is down-positive.
    const rx = ranges[kx], ry = ranges[ky];
    if (rx && ry) {
      ctx.setLineDash([4, 3]);
      ctx.strokeStyle = cssVar("--mapped");
      const x0 = c + (rx.min / FULL) * r, x1 = c + (rx.max / FULL) * r;
      const y0 = c - (ry.max / FULL) * r, y1 = c - (ry.min / FULL) * r;
      ctx.strokeRect(x0, y0, x1 - x0, y1 - y0);
      ctx.setLineDash([]);
    }
    ctx.fillStyle = cssVar("--pressed");
    ctx.beginPath(); ctx.arc(c + (x / FULL) * r, c - (y / FULL) * r, 7, 0, Math.PI * 2); ctx.fill();
  }

  function drawPad(canvas, pad, touching) {
    const ctx = canvas.getContext("2d");
    const w = canvas.width, m = 8, s = w - 2 * m;
    ctx.clearRect(0, 0, w, canvas.height);
    ctx.strokeStyle = cssVar("--line");
    ctx.strokeRect(m, m, s, s);
    if (!touching) return;
    const px = m + ((pad.x + FULL) / (2 * FULL)) * s;
    const py = m + ((FULL - pad.y) / (2 * FULL)) * s;
    const rad = 5 + 14 * Math.min(1, pad.pressure / maxPressure);
    ctx.fillStyle = cssVar("--accent");
    ctx.beginPath(); ctx.arc(px, py, rad, 0, Math.PI * 2); ctx.fill();
  }

  function bar(id, v, max) {
    $(id).style.width = `${Math.max(0, Math.min(100, (v / max) * 100)).toFixed(1)}%`;
    text(`${id}-v`, v);
  }

  // ---- render one snapshot ----

  function render(s) {
    Studio.put($("dg-conn"), s.connected ? "Connected" : "Not connected", `dg-big ${s.connected ? "dg-ok" : "dg-bad"}`);
    text("dg-transport", s.transport ?? "-");
    text("dg-rate", s.report_rate_hz != null ? s.report_rate_hz.toFixed(0) : "-");
    text("dg-gap", s.longest_gap_ms != null ? `${s.longest_gap_ms.toFixed(1)} ms` : "-");
    text("dg-others", s.other_reports.length ? s.other_reports.map(([id, n]) => `${id} x${n}`).join(", ") : "-");

    const b = s.battery;
    if (b) {
      text("dg-batt-level", `${b.level_percent}%`);
      $("dg-batt-bar").style.width = `${b.level_percent}%`;
      $("dg-batt-bar").style.background = b.level_percent < 15 ? cssVar("--danger") : cssVar("--mapped");
      text("dg-batt-state", b.charge_state_label);
      text("dg-batt-mv", `${(b.battery_mv / 1000).toFixed(2)} V`);
      text("dg-sys-mv", `${(b.system_mv / 1000).toFixed(2)} V`);
      text("dg-in-mv", b.input_mv > 1000 ? `${(b.input_mv / 1000).toFixed(2)} V` : "not plugged in");
      text("dg-cur", `${b.current_ma} mA`);
      text("dg-in-cur", `${b.input_current_ma} mA`);
      text("dg-temp", `${b.temperature_raw} (unit unknown)`);
      text("dg-batt-age", `Updated ${b.age_s} s ago.`);
    }

    const l = s.link;
    if (l && l.age_ms < 3000) {
      const pct = s.report_rate_hz ? Math.min(100, (l.packets_per_s / s.report_rate_hz) * 100) : null;
      text("dg-link", `${l.packets_per_s.toFixed(0)} packets per second`);
      text("dg-link-packets", `${l.packets} in the last ${l.window_ms} ms` + (pct != null ? ` (${pct.toFixed(0)}% of what the PC got)` : ""));
      renderBytes(l.raw, l.byte_ranges);
      renderQuality(l.quality_pct, l.history ?? []);
    } else {
      renderQuality(null, []);
      text("dg-link", s.transport?.startsWith("Puck") ? "Waiting for link report" : "Only for the wireless puck");
    }
    if (s.wireless) text("dg-wireless", `${s.wireless.event} (${s.wireless.age_s} s ago)`);

    maxPressure = Math.max(maxPressure, s.left_pad.pressure, s.right_pad.pressure);
    const held = new Set(s.buttons);
    drawStick($("dg-ls"), s.left_stick[0], s.left_stick[1], s.ranges, "lx", "ly");
    drawStick($("dg-rs"), s.right_stick[0], s.right_stick[1], s.ranges, "rx", "ry");
    drawPad($("dg-lp"), s.left_pad, held.has("LeftPadTouch") || s.left_pad.pressure > 0);
    drawPad($("dg-rp"), s.right_pad, held.has("RightPadTouch") || s.right_pad.pressure > 0);
    text("dg-ls-t", `Left stick ${s.left_stick[0]}, ${s.left_stick[1]}`);
    text("dg-rs-t", `Right stick ${s.right_stick[0]}, ${s.right_stick[1]}`);
    text("dg-lp-t", `Left pad ${s.left_pad.x}, ${s.left_pad.y}`);
    text("dg-rp-t", `Right pad ${s.right_pad.x}, ${s.right_pad.y}`);
    bar("dg-lt", s.triggers[0], FULL);
    bar("dg-rt", s.triggers[1], FULL);
    bar("dg-lpp", s.left_pad.pressure, maxPressure);
    bar("dg-rpp", s.right_pad.pressure, maxPressure);

    $("dg-imu").checked = s.imu_on;
    const imuLive = s.imu_on && (s.accel.some((v) => v !== 0) || s.gyro.some((v) => v !== 0));
    ["x", "y", "z"].forEach((k, i) => {
      // Accel: 16384 per g (verified: magnitude at rest is ~16380).
      text(`dg-a${k}`, imuLive ? (s.accel[i] / 16384).toFixed(2) : "-");
      text(`dg-g${k}`, imuLive ? s.gyro[i] : "-");
    });

    setHtml("dg-ranges", "<tr><th>Axis</th><th>Now</th><th>Min</th><th>Max</th></tr>" + AXES.map(([k, name, now]) =>
      `<tr><td>${name}</td><td>${now(s)}</td><td>${s.ranges[k]?.min ?? "-"}</td><td>${s.ranges[k]?.max ?? "-"}</td></tr>`).join(""));
  }

  // Link quality: packets delivered vs a clean link. 95%+ good, 80%+ fair, below that poor.
  const grade = (p) => (p >= 95 ? "good" : p >= 80 ? "fair" : "poor");
  function renderQuality(pct, history) {
    const bar = $("dg-lq-bar");
    if (pct == null) {
      bar.style.width = "0";
      text("dg-lq-label", "-");
      setHtml("dg-lq-hist", "");
      return;
    }
    const g = grade(pct);
    bar.style.width = `${pct.toFixed(1)}%`;
    bar.style.background = cssVar(g === "good" ? "--mapped" : g === "fair" ? "--accent" : "--danger");
    text("dg-lq-label", `${pct.toFixed(0)}% ${g}`);
    setHtml("dg-lq-hist", history.map((p) =>
      `<i class="${grade(p)}" style="height:${Math.max(2, p * 0.28).toFixed(1)}px"></i>`).join(""));
  }

  function renderBytes(raw, ranges) {
    const box = $("dg-link-bytes");
    if (box.children.length !== raw.length) {
      box.innerHTML = raw.map((_, i) => `<div class="dg-byte"><i>${i}</i><b></b><i></i></div>`).join("");
    }
    raw.forEach((v, i) => {
      const el = box.children[i];
      Studio.put(el.children[1], v.toString(16).toUpperCase().padStart(2, "0"));
      const r = ranges[i];
      const varies = r && r[0] !== r[1];
      Studio.put(el.children[2], varies ? `${r[0]}..${r[1]}` : `${v}`);
      el.classList.toggle("varies", !!varies);
      el.classList.toggle("changed", lastLinkRaw.length === raw.length && lastLinkRaw[i] !== v);
    });
    lastLinkRaw = raw;
  }

  $("dg-imu").addEventListener("change", (e) => {
    invoke("set_diagnostics_imu", { on: e.target.checked }).catch(() => {});
  });
  $("dg-reset").addEventListener("click", () => {
    lastLinkRaw = [];
    maxPressure = 1;
    invoke("reset_diagnostics_ranges").catch(() => {});
  });

  listen("diagnostics", (e) => {
    if (active) render(e.payload);
  });
})();
