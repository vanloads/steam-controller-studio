// Settings > Raw I/O: creator-only. Every raw byte between Studio, the real controller and games:
// controller reports in, Studio's writes to the controller (rumble, pad haptics, LED, ...), the
// virtual pad's reports to games, games' rumble / LED back, and on Windows in Xbox mode what
// XInputGetState returns. The page exists only when the Rust side says it is unlocked (a
// `developer` file in the app's config folder, or SCS_DEVELOPER=1); otherwise nothing is added.
// Rust side: app/src-tauri/src/features/raw_io/. Updates come ~30 times a second while this page
// is open, in batches.
(async () => {
  const { invoke, listen, $, esc } = Studio;
  let unlocked = false;
  try {
    unlocked = await invoke("raw_io_unlocked");
  } catch {
    unlocked = false;
  }
  if (!unlocked) return;

  const STREAMS = [
    ["controller_to_studio", "Controller to Studio"],
    ["studio_to_controller", "Studio to controller"],
    ["studio_to_game", "Studio to game"],
    ["game_to_studio", "Game to Studio"],
    ["xinput_readback", "Game reads (XInput)"],
  ];
  const SHORT = {
    controller_to_studio: "ctrl > studio",
    studio_to_controller: "studio > ctrl",
    studio_to_game: "studio > game",
    game_to_studio: "game > studio",
    xinput_readback: "xinput read",
  };
  /** Rows kept on the page (the ring in Rust keeps 50,000; Save writes all of those). */
  const KEEP = 5000;
  /** Rows drawn at once. */
  const SHOW = 300;

  Studio.css(`
  .rio-bar { display: flex; flex-wrap: wrap; gap: var(--sp-2) var(--sp-4); align-items: center; }
  .rio-bar .switch { margin: 0; }
  .rio-streams { display: flex; flex-wrap: wrap; gap: var(--sp-1) var(--sp-4); font-size: var(--fs-sm); }
  .rio-streams label { display: inline-flex; gap: var(--sp-1); align-items: center; font-variant-numeric: tabular-nums; }
  .rio-streams b { font-weight: 600; min-width: 56px; display: inline-block; text-align: right; }
  .rio-path { font: var(--fs-xs)/var(--lh-xs) Consolas, monospace; overflow-wrap: anywhere; user-select: text; }
  .rio-log { height: 46vh; min-height: 240px; overflow: auto; background: var(--bg); border: 1px solid var(--line); border-radius: var(--r-card); }
  .rio-table { width: 100%; border-collapse: collapse; font: var(--fs-xs)/var(--lh-xs) Consolas, monospace; user-select: text; }
  .rio-table th { position: sticky; top: 0; background: var(--bg); color: var(--text-help); font-weight: 500; text-align: left; }
  .rio-table th, .rio-table td { padding: 1px var(--sp-2); border-bottom: 1px solid var(--line); vertical-align: top; white-space: nowrap; }
  .rio-table td.hex { white-space: normal; word-break: break-all; min-width: 280px; }
  .rio-table td.dec { white-space: normal; min-width: 200px; }
  .rio-table td.num { text-align: right; font-variant-numeric: tabular-nums; }
  .rio-table tr.err td { color: var(--danger); }
  .rio-d-controller_to_studio { color: var(--text-help); }
  .rio-d-studio_to_controller { color: var(--accent); }
  .rio-d-game_to_studio { color: var(--mapped); }
  .rio-d-xinput_readback { color: var(--md-tertiary, var(--accent)); }
  .rio-latest { max-height: 30vh; overflow: auto; }
  `);

  const html = `
  <p class="dg-muted">Creator-only. Shows every raw byte between Studio, the controller and games. Capture is off until
  you start it. Save writes everything still held (up to 50,000 entries) to a file, one JSON object per line.</p>
  <section class="card">
    <div class="rio-bar">
      <button class="primary" id="rio-capture">Start capture</button>
      <button id="rio-pause">Pause view</button>
      <button id="rio-clear">Clear</button>
      <button id="rio-save">Save capture</button>
      <span class="dg-muted" id="rio-state">Not capturing.</span>
    </div>
    <div class="rio-path" id="rio-path"></div>
  </section>
  <section class="card">
    <h2>Streams</h2>
    <div class="rio-streams" id="rio-streams">
      ${STREAMS.map(([id, name]) => `<label><input type="checkbox" data-stream="${id}" checked> ${name} <b id="rio-rate-${id}">-</b>/s</label>`).join("")}
    </div>
    <div class="rio-bar">
      <label>Source <select id="rio-source"><option value="">All</option></select></label>
      <label>Contains <input type="text" id="rio-find" placeholder="decoded or hex text" size="24"></label>
      <span class="dg-muted" id="rio-counts"></span>
    </div>
  </section>
  <section class="card">
    <h2>Latest of each kind</h2>
    <div class="rio-latest"><table class="rio-table"><thead><tr><th>Time (s)</th><th>Stream</th><th>Source</th><th>Len</th><th>Decoded</th><th>Bytes</th></tr></thead>
      <tbody id="rio-latest"></tbody></table></div>
  </section>
  <section class="card">
    <h2>Live</h2>
    <div class="rio-log" id="rio-log"><table class="rio-table"><thead><tr><th>Time (s)</th><th>Stream</th><th>Source</th><th>Len</th><th>Decoded</th><th>Bytes</th></tr></thead>
      <tbody id="rio-rows"></tbody></table></div>
  </section>
  `;

  const pane = Studio.addTab({ id: "raw-io", title: "Raw I/O", html, onShow: () => setActive(true) });

  let active = false;
  let capturing = false;
  let paused = false;
  let rows = [];
  let skipped = 0;
  let dirty = false;
  const sources = new Set();
  const streamOn = Object.fromEntries(STREAMS.map(([id]) => [id, true]));

  function setActive(on) {
    if (on === active) return;
    active = on;
    invoke("raw_io_set_active", { active: on }).catch(() => {});
  }
  new MutationObserver(() => setActive(!pane.hidden)).observe(pane, { attributes: true, attributeFilter: ["hidden"] });
  window.addEventListener("beforeunload", () => setActive(false));

  const secs = (us) => (us / 1e6).toFixed(6);
  const row = (r) =>
    `<tr class="${r.err ? "err" : ""}"><td class="num">${secs(r.t_us)}</td><td class="rio-d-${r.dir}">${SHORT[r.dir] ?? r.dir}</td>` +
    `<td>${esc(r.source)}</td><td class="num">${r.len}</td><td class="dec">${esc(r.decoded)}${r.err ? ` (error: ${esc(r.err)})` : ""}</td>` +
    `<td class="hex">${r.hex}</td></tr>`;

  function visible(r) {
    if (!streamOn[r.dir]) return false;
    const src = $("rio-source").value;
    if (src && r.source !== src) return false;
    const q = $("rio-find").value.trim().toLowerCase();
    return !q || r.decoded.toLowerCase().includes(q) || r.hex.includes(q);
  }

  function draw() {
    dirty = false;
    const log = $("rio-log");
    const atBottom = log.scrollHeight - log.scrollTop - log.clientHeight < 40;
    const shown = [];
    for (let i = rows.length - 1; i >= 0 && shown.length < SHOW; i--) if (visible(rows[i])) shown.push(rows[i]);
    $("rio-rows").innerHTML = shown.reverse().map(row).join("");
    if (atBottom) log.scrollTop = log.scrollHeight;
    $("rio-counts").textContent = `${shown.length} shown of ${rows.length} on the page` + (skipped ? `; ${skipped} not sent to the page (still in the capture)` : "");
  }

  function addSources(list) {
    let added = false;
    for (const r of list) {
      if (!sources.has(r.source)) {
        sources.add(r.source);
        added = true;
      }
    }
    if (!added) return;
    const sel = $("rio-source");
    const cur = sel.value;
    sel.innerHTML = `<option value="">All</option>` + [...sources].sort().map((s) => `<option value="${esc(s)}">${esc(s)}</option>`).join("");
    sel.value = cur;
  }

  function showState(b) {
    capturing = b.capturing;
    $("rio-capture").textContent = capturing ? "Stop capture" : "Start capture";
    const mode = b.xbox ? "Virtual pad: Xbox (XInput readback on while capturing)." : "Virtual pad: Steam (SInput); games read the HID device directly, so only what Studio hands the driver is shown.";
    Studio.put($("rio-state"), `${capturing ? "Capturing" : "Not capturing"}. ${b.held} entries held. ${mode}`);
    for (const [id] of STREAMS) {
      const rate = (b.rates || []).find(([d]) => d === id);
      Studio.put($(`rio-rate-${id}`), rate ? rate[1].toFixed(0) : "-");
    }
  }

  listen("raw-io", (e) => {
    if (!active) return;
    const b = e.payload;
    showState(b);
    if (paused) return;
    if (b.rows.length || b.skipped) {
      rows.push(...b.rows);
      if (rows.length > KEEP) rows = rows.slice(rows.length - KEEP);
      skipped += b.skipped;
      addSources(b.rows);
      dirty = true;
    }
    addSources(b.latest);
    $("rio-latest").innerHTML = b.latest.filter(visible).map(row).join("");
    if (dirty) draw();
  });

  $("rio-capture").addEventListener("click", async () => {
    try {
      showState({ capturing: await invoke("raw_io_set_capture", { on: !capturing }), held: 0, xbox: false, rates: [] });
    } catch (e) {
      Studio.toast(String(e));
    }
  });
  $("rio-pause").addEventListener("click", () => {
    paused = !paused;
    $("rio-pause").textContent = paused ? "Resume view" : "Pause view";
  });
  $("rio-clear").addEventListener("click", async () => {
    rows = [];
    skipped = 0;
    draw();
    await invoke("raw_io_clear").catch((e) => Studio.toast(String(e)));
  });
  $("rio-save").addEventListener("click", async () => {
    try {
      const path = await invoke("raw_io_save");
      $("rio-path").textContent = `Saved: ${path}`;
    } catch (e) {
      Studio.toast(String(e));
    }
  });
  $("rio-streams").addEventListener("change", (e) => {
    const id = e.target.dataset.stream;
    if (id) streamOn[id] = e.target.checked;
    draw();
  });
  $("rio-source").addEventListener("change", draw);
  $("rio-find").addEventListener("input", draw);
})();
